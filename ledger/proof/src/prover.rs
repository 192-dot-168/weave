//! Making and checking strand proofs.

use crate::circuit::{self, witness::Witness};
use crate::memory;
use crate::merge::Merge;
use crate::plonky::{CircuitProver, RawProof, Security, Verifier};
use anyhow::{Context, Result, anyhow, ensure};
use p3_field::PrimeField64;
use p3_recursion::artifact::{ArtifactLimits, PortableArtifactExport};
use std::sync::Arc;
use weave_ledger::F;
use weave_ledger::node::HistoryVerifier;

/// A proof that a stretch of one strand is sound.
pub struct Proof {
    /// What it proves: `[state before, state after, number of blocks]`. See `Header::state`.
    pub statement: Vec<F>,
    pub proof: RawProof,
    /// How many times it was merged: 0 for one block, and `2^level` blocks in general.
    pub level: usize,
}

/// Proofs of adjacent stretches of one strand, in order.
#[derive(Default)]
pub struct History {
    pub proofs: Vec<Arc<Proof>>,
}

/// Makes proofs. Checking them needs one too, because it holds the verifiers.
pub struct Prover {
    pub(crate) security: Security,
    step: CircuitProver<Witness>,
    /// `merges[k]` turns two proofs of level `k` into one of level `k + 1`.
    pub(crate) merges: Vec<Merge>,
}

impl Prover {
    /// Also caps this process's memory: see [`memory::limit`].
    pub fn new(security: Security) -> Result<Self> {
        memory::limit()?;
        Ok(Self {
            security,
            step: CircuitProver::new(circuit::build()?, security)?,
            merges: Vec::new(),
        })
    }

    /// Checks the rules for one block without making a proof.
    pub fn check(&self, witness: &Witness) -> Result<()> {
        self.step.run(witness).map(drop)
    }

    /// Proves one block on one strand. Fails if it broke a rule.
    pub fn prove(&self, witness: &Witness) -> Result<Proof> {
        let traces = self.step.run(witness)?;
        Ok(Proof {
            level: 0,
            statement: witness.statement()?,
            proof: self.step.prove(&traces)?,
        })
    }

    pub fn verify_one(&self, proof: &Proof) -> Result<()> {
        self.verifier(proof.level)?
            .verify(&proof.proof, &proof.statement)
            .map_err(|e| anyhow!("the proof does not verify: {e}"))
    }

    pub fn verifier(&self, level: usize) -> Result<Verifier> {
        if level == 0 {
            return Ok(self.step.verifier());
        }
        let merge = self.merges.get(level - 1);
        Ok(merge.context("no verifier for this level yet")?.verifier())
    }

    /// Bytes this proof takes on the wire.
    pub fn size(&self, proof: &Proof) -> Result<usize> {
        self.verifier(proof.level)?
            .encode_proof_artifact(&proof.proof, ArtifactLimits::default())
            .map(|bytes| bytes.len())
            .map_err(|e| anyhow!("encoding: {e}"))
    }
}

impl HistoryVerifier for Prover {
    type History = History;

    /// Each proof starts where the one before ended, from `from` to `to`, over `blocks` blocks.
    fn verify(&self, history: &History, from: &[F], to: &[F], blocks: u64) -> Result<()> {
        let mut at = from;
        let mut count = 0;
        for proof in &history.proofs {
            self.verify_one(proof)?;
            let size = from.len();
            ensure!(
                proof.statement.len() == 2 * size + 1,
                "the proof is about something else"
            );
            ensure!(proof.statement[..size] == *at, "the proofs do not join up");
            at = &proof.statement[size..2 * size];
            count += proof.statement[2 * size].as_canonical_u64();
        }
        ensure!(at == to, "the proofs end at another block");
        ensure!(
            count == blocks,
            "the proofs cover {count} blocks, not {blocks}"
        );
        Ok(())
    }
}
