//! The plumbing to Plonky3, which does the actual proving. Nothing here knows about strands.

use crate::circuit::gadget::{Built, Quad};
use anyhow::{Result, anyhow};
use p3_circuit::Traces;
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
use weave_ledger::F;

pub type Config = KoalaBearD4Poseidon2BinaryConfig;
pub type Verifier = CircuitVerifier<Config>;
pub type RawProof = BatchStarkProof<Config>;

pub const POSEIDON: Poseidon2Config = Poseidon2Config::KOALA_BEAR_D4_W16;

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

    pub fn config(self) -> Result<Config> {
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

    pub fn prove(&self, traces: &Traces<Quad>) -> Result<RawProof> {
        self.prepared
            .prove(traces)
            .map_err(|e| anyhow!("proving: {e}"))
    }
}

#[cfg(test)]
mod tests;
