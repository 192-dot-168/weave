//! Turning claims into proofs, and merging proofs of adjacent stretches.

use crate::claim;
use crate::gadget::{Built, Quad};
use crate::memory;
use crate::witness::Witness;
use anyhow::{Context, Result, anyhow, ensure};
use p3_circuit::ops::Poseidon2Config;
use p3_circuit::{StateTransitionLayout, Traces};
use p3_circuit_prover::common::{NpoAirBuilder, NpoPreprocessor};
use p3_circuit_prover::{
    BatchStarkProof, BatchStarkProver, CircuitVerifier, ConstraintProfile, Poseidon2Preprocessor,
    PreparedCircuitProver, RecomposePreprocessor, StatementAirBuilder, StatementPreprocessor,
    StatementProver, TablePacking, poseidon2_air_builders, recompose_air_builders,
};
use p3_field::PrimeField64;
use p3_recursion::artifact::{ArtifactLimits, PortableArtifactExport};
use p3_recursion::builtin_config::{
    FriConfigV1, KoalaBearD4Poseidon2BinaryConfig, SuiteIdV1, koala_bear_d4_poseidon2_binary,
};
use p3_recursion::{
    BatchOnly, FriRecursionBackend, FriRecursionBackendForExt, ProveNextLayerParams,
    TrustedPreparedAggregation, TrustedPreparedInput, TrustedPreparedSource,
};
use std::sync::Arc;
use weave_ledger::F;
use weave_ledger::header::HistoryVerifier;

type Config = KoalaBearD4Poseidon2BinaryConfig;
type Verifier = CircuitVerifier<Config>;
type Merge = TrustedPreparedAggregation<
    'static,
    'static,
    Config,
    Config,
    BatchOnly,
    BatchOnly,
    FriRecursionBackendForExt<4, 16, 8>,
    4,
>;

const POSEIDON: Poseidon2Config = Poseidon2Config::KOALA_BEAR_D4_W16;

/// How hard proofs are to forge.
#[derive(Clone, Copy, Debug)]
pub struct Security {
    pub log_blowup: u32,
    pub queries: u32,
    pub grinding: u32,
}

impl Security {
    /// Each query is worth `log_blowup / 2` bits by the proven bound: 56 * 1.5 + 16 = 100.
    pub const FULL: Self = Self {
        log_blowup: 3,
        queries: 56,
        grinding: 16,
    };
    /// Worthless, and quick enough for tests.
    pub const TOY: Self = Self {
        log_blowup: 3,
        queries: 2,
        grinding: 0,
    };

    fn config(self) -> Result<Config> {
        let Self {
            log_blowup,
            queries,
            grinding,
        } = self;
        let suite = SuiteIdV1::KoalaBearD4Poseidon2BinaryFri;
        let fri = FriConfigV1::new(suite, log_blowup, 0, 2, queries, 0, grinding, 0, 0, 0, 0);
        koala_bear_d4_poseidon2_binary(&fri, &ArtifactLimits::default().verifier)
            .map_err(|e| anyhow!("proof settings: {e:?}"))
    }
}

/// A proof that a stretch of one strand is sound.
pub struct Proof {
    /// How many times it was merged: it covers `2^level` blocks.
    pub level: usize,
    /// `[state before, state after, blocks]`
    pub statement: Vec<F>,
    pub proof: BatchStarkProof<Config>,
}

/// Proves runs of one circuit.
pub struct CircuitProver<W> {
    built: Built<W>,
    prepared: PreparedCircuitProver<Config>,
}

impl<W> CircuitProver<W> {
    pub fn new(built: Built<W>, security: Security) -> Result<Self> {
        let schema = &built.schema;
        let prep: Vec<Box<dyn NpoPreprocessor<F>>> = vec![
            Box::new(Poseidon2Preprocessor),
            Box::new(RecomposePreprocessor::new(true)),
            Box::new(StatementPreprocessor::new(schema.clone())),
        ];
        let mut airs: Vec<Box<dyn NpoAirBuilder<Config, 4>>> = poseidon2_air_builders();
        airs.extend(recompose_air_builders(1, true));
        airs.push(Box::new(StatementAirBuilder::<4>::new(schema.clone())));
        let packing = TablePacking::new(2, 4).with_min_trace_height(32);
        let mut prover = BatchStarkProver::new(security.config()?).with_table_packing(packing);
        prover.register_poseidon2_table::<4>(POSEIDON);
        prover.register_recompose_table::<4>(true);
        prover.register_table_prover(Box::new(StatementProver::<4>::new(schema.clone())));
        let prepared = prover
            .prepare_circuit::<Quad, 4>(&built.circuit, &prep, &airs, ConstraintProfile::Standard)
            .map_err(|e| anyhow!("preparing the circuit: {e}"))?;
        Ok(Self { built, prepared })
    }

    pub fn verifier(&self) -> Verifier {
        self.prepared.verifier()
    }

    /// Runs the circuit without proving it. Fails if any constraint does not hold.
    pub fn run(&self, witness: &W) -> Result<Traces<Quad>> {
        let mut runner = self.built.circuit.runner();
        runner
            .set_public_inputs(&self.built.inputs(witness))
            .map_err(|e| anyhow!("{e}"))?;
        runner.run().map_err(|e| anyhow!("the claim is false: {e}"))
    }

    pub fn prove(&self, traces: &Traces<Quad>) -> Result<BatchStarkProof<Config>> {
        self.prepared
            .prove(traces)
            .map_err(|e| anyhow!("proving: {e}"))
    }
}

/// Proves blocks and merges proofs. Everyone who checks proofs needs one too, for the verifiers.
pub struct Prover {
    security: Security,
    step: CircuitProver<Witness>,
    /// `merges[k]` turns two proofs of level `k` into one of level `k + 1`.
    merges: Vec<Merge>,
}

/// Blocks one proof can cover: below 2^20.
const COUNT_BITS: u8 = 20;

impl Prover {
    /// Also caps this process's memory: see [`memory::limit`].
    pub fn new(security: Security) -> Result<Self> {
        memory::limit()?;
        Ok(Self {
            security,
            step: CircuitProver::new(claim::build()?, security)?,
            merges: Vec::new(),
        })
    }

    /// Runs the claim about one block without proving it.
    pub fn check(&self, witness: &Witness) -> Result<()> {
        self.step.run(witness).map(drop)
    }

    /// Proves one block.
    pub fn prove(&self, witness: &Witness) -> Result<Proof> {
        let proof = self.step.prove(&self.step.run(witness)?)?;
        Ok(Proof {
            level: 0,
            statement: witness.statement()?,
            proof,
        })
    }

    pub fn verifier(&self, level: usize) -> Result<Verifier> {
        match level.checked_sub(1) {
            None => Ok(self.step.verifier()),
            Some(i) => Ok(self
                .merges
                .get(i)
                .context("no verifier for this level yet")?
                .verifier()),
        }
    }

    pub fn verify_one(&self, proof: &Proof) -> Result<()> {
        self.verifier(proof.level)?
            .verify(&proof.proof, &proof.statement)
            .map_err(|e| anyhow!("the proof does not verify: {e}"))
    }

    /// Bytes this proof takes on the wire.
    pub fn size(&self, proof: &Proof) -> Result<usize> {
        self.verifier(proof.level)?
            .encode_proof_artifact(&proof.proof, ArtifactLimits::default())
            .map(|bytes| bytes.len())
            .map_err(|e| anyhow!("encoding: {e}"))
    }

    /// One proof for two adjacent stretches of the same strand and level.
    pub fn merge(&mut self, left: &Proof, right: &Proof) -> Result<Proof> {
        ensure!(
            left.level == right.level,
            "only proofs of the same level merge"
        );
        let level = left.level;
        let [l, r] = [left, right].map(|p| TrustedPreparedInput::BatchStark {
            proof: &p.proof,
            statement: &p.statement,
        });
        if self.merges.len() == level {
            let merge = self.prepare(left, right)?;
            self.merges.push(merge);
        }
        let merge = self.merges.get(level).context("a lower level is missing")?;
        let output = merge.prove(l, r).map_err(|e| anyhow!("merging: {e}"))?;

        let half = (left.statement.len() - 1) / 2;
        let mut statement = left.statement[..half].to_vec();
        statement.extend_from_slice(&right.statement[half..2 * half]);
        statement.push(left.statement[2 * half] + right.statement[2 * half]);
        Ok(Proof {
            level: level + 1,
            statement,
            proof: output.0,
        })
    }

    fn prepare(&self, left: &Proof, right: &Proof) -> Result<Merge> {
        let verifier = self.verifier(left.level)?;
        let [l, r] = [left, right].map(|p| TrustedPreparedSource::BatchStark {
            verifier: verifier.clone(),
            proof: &p.proof,
            statement: &p.statement,
        });
        let layout = StateTransitionLayout::try_new(claim::state_schema()?, COUNT_BITS)?;
        let backend = FriRecursionBackend::<16, 8>::new(POSEIDON).for_extension_degree::<4>();
        let config = self.security.config()?;
        Merge::new_state_transition(
            l,
            r,
            config,
            backend,
            ProveNextLayerParams::default(),
            layout,
        )
        .map_err(|e| anyhow!("preparing merge level {}: {e}", left.level + 1))
    }
}

/// Proofs covering one strand from genesis, longest stretch first: at most one per level.
#[derive(Default)]
pub struct History {
    pub proofs: Vec<Arc<Proof>>,
}

impl History {
    /// Adds the proof of the next block, merging equal levels like a carry in binary.
    pub fn push(&mut self, prover: &mut Prover, next: Proof) -> Result<()> {
        let mut next = next;
        while let Some(last) = self.proofs.last().filter(|p| p.level == next.level) {
            next = prover.merge(last, &next)?;
            self.proofs.pop();
        }
        self.proofs.push(Arc::new(next));
        Ok(())
    }
}

impl HistoryVerifier for Prover {
    type History = History;

    /// Checks that the proofs lead from one state to another over exactly `blocks` blocks.
    fn verify(&self, history: &History, from: &[F], to: &[F], blocks: u64) -> Result<()> {
        let mut at = from;
        let mut count = 0;
        for proof in &history.proofs {
            let (ends, covered) = proof.statement.split_at(proof.statement.len() - 1);
            let (before, after) = ends.split_at(ends.len() / 2);
            ensure!(before == at, "the proofs do not join up");
            self.verify_one(proof)?;
            at = after;
            count += covered[0].as_canonical_u64();
        }
        ensure!(at == to, "the proofs end at another block");
        ensure!(
            count == blocks,
            "the proofs cover {count} blocks, not {blocks}"
        );
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::gadget::{Gadget, quads};
    use p3_circuit::StatementExport;
    use p3_field::PrimeCharacteristicRing;
    use weave_ledger::field::{Digest, compress};

    /// A prover who hashes something other than what the rest of the circuit says must be caught,
    /// whichever of the four input quads differs.
    #[test]
    fn every_hash_input_is_bound() {
        type W = (Digest, Digest);
        let mut g = Gadget::<W>::default();
        let a = g.digest(|w| w.0);
        let b = g.digest(|w| w.1);
        let out = g.compress(a, b).unwrap();
        let built = g.build(&out.map(StatementExport::Extension)).unwrap();
        let prover = CircuitProver::new(built, Security::TOY).unwrap();

        let real: W = ([F::from_u32(7); 8], [F::from_u32(8); 8]);
        let traces = prover.run(&real).unwrap();
        let statement = compress(&real.0, &real.1);
        let honest = prover.prove(&traces).unwrap();
        prover.verifier().verify(&honest, &statement).unwrap();

        for quad in 0..4 {
            let mut traces = prover.run(&real).unwrap();
            assert_eq!(
                traces.public_trace.values[quad],
                [quads(&real.0), quads(&real.1)].concat()[quad]
            );
            traces.public_trace.values[quad] += Quad::ONE;
            // The prover may notice by itself; if not, the verifier must.
            let forged =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| prover.prove(&traces)));
            if let Ok(Ok(proof)) = forged {
                assert!(
                    prover.verifier().verify(&proof, &statement).is_err(),
                    "input {quad} is unbound"
                );
                println!("input {quad}: refused by the verifier");
            } else {
                println!("input {quad}: refused by the prover");
            }
        }
    }
}
