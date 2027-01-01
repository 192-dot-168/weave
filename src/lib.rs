//! Weave ZK MVP core (`doc/zk/weave-zk.md`; "inv N" refers to its invariants).
//! Pure logic, compiled both natively and inside the zkVM guest.

pub mod block;
pub mod genesis;
pub mod hash;
pub mod lattice;
pub mod node;
pub mod predicate;
pub mod prover;
pub mod state;
pub mod transaction;

pub use block::{Block, Header};
pub use ed25519_dalek::SigningKey;
pub use genesis::{Genesis, GenesisHeader, GenesisVertex};
pub use hash::{Hash, domain_hash};
pub use lattice::{Coord, P, Side, Strand};
pub use node::{Node, Omni, Sealed};
pub use predicate::{Parents, PublicValues, VkDigest, Witness, check};
pub use prover::{NativeProver, Prover};
pub use state::{Pool, PublicKey, Sig, Utxo};
pub use transaction::{Input, Output, Transaction};
