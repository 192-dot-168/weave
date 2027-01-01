//! Domain-separated BLAKE3 over canonical borsh encodings.

use borsh::{BorshDeserialize, BorshSerialize};
use std::fmt;

#[derive(BorshSerialize, BorshDeserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Hash(pub [u8; 32]);

impl Hash {
    /// Sentinel for ancestors that would lie before genesis.
    pub const ZERO: Self = Self([0; 32]);
}

impl fmt::Debug for Hash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|b| write!(f, "{b:02x}"))
    }
}

pub fn domain_hash(domain: &str, v: &impl BorshSerialize) -> Hash {
    let mut hasher = blake3::Hasher::new_derive_key(&format!("weave-zk v0 {domain}"));
    // The hasher never fails as a writer, and the types hashed here have no fallible encoding.
    #[allow(clippy::expect_used)]
    v.serialize(&mut hasher)
        .expect("borsh serialization into a hasher");
    Hash(*hasher.finalize().as_bytes())
}
