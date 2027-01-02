//! Strand proofs: that no coin left a strand without its owner's signature.
//!
//! Read the files in this order:
//!
//! 1. [`sim`]: a whole network in one process, with an authority that can cheat. Shows how
//!    everything is used.
//! 2. [`prover`]: making and checking proofs.
//! 3. [`circuit`]: what exactly is proved.
//!
//! [`plonky`] is plumbing to the proof library, [`merge`] is an extra, and [`memory`] keeps
//! proving from starving the machine.

pub mod circuit;
pub mod memory;
pub mod merge;
pub mod plonky;
pub mod prover;
pub mod sim;
