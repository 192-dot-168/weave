//! SP1 implementations of the core [`Prover`] trait, and the demo simulation.

pub mod sim;

use anyhow::{Context, Result, anyhow, ensure};
use sp1_sdk::blocking::{CpuProver, ProveRequest, Prover as _, ProverClient};
use sp1_sdk::{
    Elf, HashableKey, ProvingKey, SP1Proof, SP1ProofWithPublicValues, SP1ProvingKey, SP1Stdin,
    include_elf,
};
use std::cell::RefCell;
use weave::predicate::{PublicValues, VkDigest, Witness};
use weave::prover::Prover;

pub use sp1_sdk::SP1ProofWithPublicValues as Proof;

const ELF: Elf = include_elf!("weave-guest");

/// The CPU prover together with the guest program's keys.
struct Program {
    client: CpuProver,
    pk: SP1ProvingKey,
}

impl Program {
    fn new() -> Result<Self> {
        let client = ProverClient::builder().cpu().build();
        let pk = client.setup(ELF).map_err(|e| anyhow!("setup: {e}"))?;
        Ok(Self { client, pk })
    }

    fn vk(&self) -> VkDigest {
        self.pk.verifying_key().hash_u32()
    }
}

/// Real proofs: SP1 compressed proofs, parents verified recursively (inv 1).
pub struct Sp1Prover(Program);

impl Sp1Prover {
    pub fn new() -> Result<Self> {
        Program::new().map(Self)
    }
}

impl Prover for Sp1Prover {
    type Proof = SP1ProofWithPublicValues;

    fn vk(&self) -> VkDigest {
        self.0.vk()
    }

    fn prove(
        &self,
        w: &Witness,
        parents: Option<[&Self::Proof; 2]>,
    ) -> Result<(PublicValues, Self::Proof)> {
        let mut stdin = SP1Stdin::new();
        stdin.write_vec(borsh::to_vec(w)?);
        // In the order the guest verifies them: p_L, p_R.
        for parent in parents.into_iter().flatten() {
            let SP1Proof::Compressed(inner) = &parent.proof else {
                anyhow::bail!("parent proof is not compressed");
            };
            stdin.write_proof((**inner).clone(), self.0.pk.verifying_key().vk.clone());
        }
        let proof = self
            .0
            .client
            .prove(&self.0.pk, stdin)
            .compressed()
            .run()
            .map_err(|e| anyhow!("proving: {e}"))?;
        let public = borsh::from_slice(proof.public_values.as_slice())
            .context("malformed public values")?;
        Ok((public, proof))
    }

    fn verify(&self, pv: &PublicValues, proof: &Self::Proof) -> Result<()> {
        ensure!(pv.vk == self.vk(), "public values name a different program");
        ensure!(
            matches!(proof.proof, SP1Proof::Compressed(_)),
            "proof is not compressed"
        );
        ensure!(
            proof.public_values.as_slice() == borsh::to_vec(pv)?,
            "proof commits to different public values"
        );
        self.0
            .client
            .verify(proof, self.0.pk.verifying_key(), None)
            .map_err(|e| anyhow!("verification: {e}"))
    }
}

/// What one guest execution cost.
#[derive(Clone, Debug, Default)]
pub struct Cost {
    pub cycles: u64,
    /// Nonzero precompile and syscall counts, by name.
    pub syscalls: Vec<(String, u64)>,
}

/// **NOT a proof system.** Runs the real guest in the SP1 executor to check it
/// and count cycles. There are no parent proofs here, so deferred proof
/// verification is disabled and `verify` only checks the vk.
pub struct Sp1Executor {
    program: Program,
    last: RefCell<Cost>,
}

impl Sp1Executor {
    pub fn new() -> Result<Self> {
        Ok(Self {
            program: Program::new()?,
            last: RefCell::default(),
        })
    }

    /// Cost of the most recent execution.
    pub fn last_cost(&self) -> Cost {
        self.last.borrow().clone()
    }
}

impl Prover for Sp1Executor {
    type Proof = ();

    fn vk(&self) -> VkDigest {
        self.program.vk()
    }

    fn prove(&self, w: &Witness, _parents: Option<[&(); 2]>) -> Result<(PublicValues, ())> {
        let mut stdin = SP1Stdin::new();
        stdin.write_vec(borsh::to_vec(w)?);
        let (output, report) = self
            .program
            .client
            .execute(ELF, stdin)
            .deferred_proof_verification(false)
            .run()
            .map_err(|e| anyhow!("execution: {e}"))?;
        ensure!(
            report.exit_code == 0,
            "guest exited with code {}",
            report.exit_code
        );
        *self.last.borrow_mut() = Cost {
            cycles: report.total_instruction_count(),
            syscalls: report
                .syscall_counts
                .iter()
                .filter(|(_, n)| **n > 0)
                .map(|(code, n)| (format!("{code:?}"), *n))
                .collect(),
        };
        let public =
            borsh::from_slice(output.as_slice()).context("malformed public values")?;
        Ok((public, ()))
    }

    fn verify(&self, pv: &PublicValues, _proof: &()) -> Result<()> {
        ensure!(pv.vk == self.vk(), "public values name a different program");
        Ok(())
    }
}
