//! Keys, signatures and per-strand UTxO pools.

use crate::hash::{Hash, domain_hash};
use crate::lattice::Strand;
use anyhow::{Context, Result};
use borsh::{BorshDeserialize, BorshSerialize};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use std::collections::BTreeMap;

#[derive(
    BorshSerialize, BorshDeserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash,
)]
pub struct PublicKey(pub [u8; 32]);

impl PublicKey {
    pub fn verify(&self, message: &Hash, sig: &Sig) -> Result<()> {
        VerifyingKey::from_bytes(&self.0)
            .context("malformed public key")?
            .verify_strict(&message.0, &Signature::from_bytes(&sig.0))
            .context("signature verification failed")
    }
}

impl From<&SigningKey> for PublicKey {
    fn from(key: &SigningKey) -> Self {
        Self(key.verifying_key().to_bytes())
    }
}

#[derive(BorshSerialize, BorshDeserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sig(pub [u8; 64]);

impl Sig {
    /// Placeholder for not-yet-signed data.
    pub const ZERO: Self = Self([0; 64]);

    pub fn sign(key: &SigningKey, message: &Hash) -> Self {
        Self(key.sign(&message.0).to_bytes())
    }
}

#[derive(BorshSerialize, BorshDeserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Utxo {
    pub owner: PublicKey,
    pub amount: u64,
}

/// One strand's UTxO set, id -> utxo. The commitment is flat and O(n) on purpose;
/// it is kept behind this type so that it can become a Merkle tree.
#[derive(BorshSerialize, BorshDeserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Pool(BTreeMap<Hash, Utxo>);

impl Pool {
    pub fn commit(&self, strand: Strand) -> Hash {
        domain_hash("pool", &(strand, &self.0))
    }

    pub fn get(&self, id: &Hash) -> Option<&Utxo> {
        self.0.get(id)
    }

    /// Returns `false`, leaving the pool unchanged, if `id` already exists.
    pub fn insert(&mut self, id: Hash, utxo: Utxo) -> bool {
        let vacant = !self.0.contains_key(&id);
        if vacant {
            self.0.insert(id, utxo);
        }
        vacant
    }

    pub fn remove(&mut self, id: &Hash) -> Option<Utxo> {
        self.0.remove(id)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&Hash, &Utxo)> {
        self.0.iter()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Sum of all amounts; `u128` cannot overflow here.
    pub fn total(&self) -> u128 {
        self.0.values().map(|u| u128::from(u.amount)).sum()
    }
}
