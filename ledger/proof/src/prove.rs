//! Turning claims into proofs, and merging proofs of adjacent stretches.

use crate::claim;
use crate::gadget::{Built, Quad};
use crate::witness::Witness;
use anyhow::{Result, anyhow};
use p3_circuit::StateTransitionLayout;
use p3_circuit::ops::Poseidon2Config;
use p3_circuit_prover::common::{NpoAirBuilder, NpoPreprocessor};
use p3_circuit_prover::{
    BatchStarkProof, BatchStarkProver, CircuitVerifier, ConstraintProfile, Poseidon2Preprocessor,
    PreparedCircuitProver, RecomposePreprocessor, StatementAirBuilder, StatementPreprocessor,
    StatementProver, TablePacking, poseidon2_air_builders, recompose_air_builders,
};
use p3_recursion::artifact::ArtifactLimits;
use p3_recursion::builtin_config::{
    FriConfigV1, KoalaBearD4Poseidon2BinaryConfig, SuiteIdV1, koala_bear_d4_poseidon2_binary,
};
use p3_recursion::{
    BatchOnly, FriRecursionBackend, ProveNextLayerParams, TrustedPreparedAggregation,
    TrustedPreparedInput, TrustedPreparedSource,
};
use weave_ledger::F;

type Config = KoalaBearD4Poseidon2BinaryConfig;
type Verifier = CircuitVerifier<Config>;
type Backend = FriRecursionBackend<16, 8>;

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

/// Proves single blocks.
pub struct StepProver {
    built: Built<Witness>,
    prepared: PreparedCircuitProver<Config>,
}

impl StepProver {
    pub fn new(security: Security) -> Result<Self> {
        let built = claim::build()?;
        let prep: Vec<Box<dyn NpoPreprocessor<F>>> = vec![
            Box::new(Poseidon2Preprocessor),
            Box::new(RecomposePreprocessor::new(true)),
            Box::new(StatementPreprocessor::new(built.schema.clone())),
        ];
        let mut airs: Vec<Box<dyn NpoAirBuilder<Config, 4>>> = poseidon2_air_builders();
        airs.extend(recompose_air_builders(1, true));
        airs.push(Box::new(StatementAirBuilder::<4>::new(
            built.schema.clone(),
        )));
        let packing = TablePacking::new(2, 4).with_min_trace_height(32);
        let mut prover = BatchStarkProver::new(security.config()?).with_table_packing(packing);
        prover.register_poseidon2_table::<4>(POSEIDON);
        prover.register_recompose_table::<4>(true);
        prover.register_table_prover(Box::new(StatementProver::<4>::new(built.schema.clone())));
        let prepared = prover
            .prepare_circuit::<Quad, 4>(&built.circuit, &prep, &airs, ConstraintProfile::Standard)
            .map_err(|e| anyhow!("preparing the step circuit: {e}"))?;
        Ok(Self { built, prepared })
    }

    pub fn verifier(&self) -> Verifier {
        self.prepared.verifier()
    }

    /// Runs the claim without proving it.
    pub fn check(&self, witness: &Witness) -> Result<()> {
        let mut runner = self.built.circuit.runner();
        runner
            .set_public_inputs(&self.built.inputs(witness))
            .map_err(|e| anyhow!("{e}"))?;
        runner
            .run()
            .map(drop)
            .map_err(|e| anyhow!("the claim is false: {e}"))
    }

    pub fn prove(&self, witness: &Witness) -> Result<Proof> {
        let mut runner = self.built.circuit.runner();
        runner
            .set_public_inputs(&self.built.inputs(witness))
            .map_err(|e| anyhow!("{e}"))?;
        let traces = runner
            .run()
            .map_err(|e| anyhow!("the claim is false: {e}"))?;
        let proof = self
            .prepared
            .prove(&traces)
            .map_err(|e| anyhow!("proving: {e}"))?;
        Ok(Proof {
            level: 0,
            statement: witness.statement()?,
            proof,
        })
    }
}
