//! The proof system interface.

use crate::predicate::{PublicValues, VkDigest, Witness, check};
use anyhow::{Result, ensure};
use std::rc::Rc;
use std::sync::Arc;

pub trait Prover {
    type Proof: Clone;

    /// The real program verifying-key digest.
    fn vk(&self) -> VkDigest;

    /// Proves Π on `w`. `parents` are the proofs for [p_L, p_R], `None` at t = 1.
    fn prove(
        &self,
        w: &Witness,
        parents: Option<[&Self::Proof; 2]>,
    ) -> Result<(PublicValues, Self::Proof)>;

    /// Verifies `proof` from outside; MUST also check `pv.vk == self.vk()`.
    fn verify(&self, pv: &PublicValues, proof: &Self::Proof) -> Result<()>;
}

/// Lets several nodes share one prover.
macro_rules! forward_prover {
    ($($ptr:ty),*) => {$(
        impl<T: Prover + ?Sized> Prover for $ptr {
            type Proof = T::Proof;

            fn vk(&self) -> VkDigest {
                (**self).vk()
            }

            fn prove(
                &self,
                w: &Witness,
                parents: Option<[&Self::Proof; 2]>,
            ) -> Result<(PublicValues, Self::Proof)> {
                (**self).prove(w, parents)
            }

            fn verify(&self, pv: &PublicValues, proof: &Self::Proof) -> Result<()> {
                (**self).verify(pv, proof)
            }
        }
    )*};
}
forward_prover!(&T, Rc<T>, Arc<T>);

/// **INSECURE, for tests and development only.** Not a proof system: it runs
/// [`check`] natively, its proof is `()`, and `verify` accepts any claim made
/// under its vk.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NativeProver;

impl Prover for NativeProver {
    type Proof = ();

    fn vk(&self) -> VkDigest {
        [u32::from_le_bytes(*b"NATV"); 8]
    }

    fn prove(&self, w: &Witness, _parents: Option<[&(); 2]>) -> Result<(PublicValues, ())> {
        ensure!(w.vk == self.vk(), "wrong vk");
        Ok((check(w.clone(), |_, _| Ok(()))?, ()))
    }

    fn verify(&self, pv: &PublicValues, _proof: &()) -> Result<()> {
        ensure!(pv.vk == self.vk(), "wrong vk");
        Ok(())
    }
}
