//! The Weave ledger: what a strand is, what a block may do, and what a node checks.
//!
//! Read the files in this order:
//!
//! 1. [`lattice`]: which strands cross at which layer.
//! 2. [`payment`]: coins, and payments that move them.
//! 3. [`strand`]: one strand's coins, and the rules for changing them.
//! 4. [`block`]: a block, which moves one left and one right strand forward.
//! 5. [`supply`]: how two strands reveal the coins of the whole network.
//! 6. [`node`]: everything a node checks, in order.
//!
//! [`crypto`] holds the hash, the signatures and the coin tree. It can be taken on trust at first.
//! The exact bytes are in `ledger/SPEC.md`.

pub mod block;
pub mod crypto;
pub mod lattice;
pub mod node;
pub mod payment;
pub mod strand;
pub mod supply;

pub use crypto::field::{Digest, F};
pub use lattice::{Pair, Side};

/// Earned by every strand at every layer. A placeholder.
pub const REWARD: u64 = 1_000;
