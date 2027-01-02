//! Merging two proofs of adjacent stretches into one.
//!
//! An extra: it keeps a strand's whole history down to a handful of proofs, for newcomers. Nodes
//! that are up to date only need one turn at a time, and `sim` never merges.

use crate::circuit;
use crate::plonky::{Config, POSEIDON};
use crate::prover::{History, Proof, Prover};
use anyhow::{Context, Result, anyhow, ensure};
use p3_circuit::StateTransitionLayout;
use p3_recursion::{
    BatchOnly, FriRecursionBackend, FriRecursionBackendForExt, ProveNextLayerParams,
    TrustedPreparedAggregation, TrustedPreparedInput, TrustedPreparedSource,
};
use std::sync::Arc;

/// The circuit that checks two proofs of one level, ready to prove.
pub type Merge = TrustedPreparedAggregation<
    'static,
    'static,
    Config,
    Config,
    BatchOnly,
    BatchOnly,
    FriRecursionBackendForExt<4, 16, 8>,
    4,
>;

/// Blocks one proof can cover: below 2^20.
const COUNT_BITS: u8 = 20;

impl Prover {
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
        let layout = StateTransitionLayout::try_new(circuit::state_schema()?, COUNT_BITS)?;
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
