//! The SP1 program: the compliance predicate, recursively verifying its parents (inv 1).

#![no_main]
sp1_zkvm::entrypoint!(main);

use sha2::{Digest, Sha256};
use sp1_zkvm::lib::verify::verify_sp1_proof;
use weave::predicate::{Witness, check};

pub fn main() {
    let witness: Witness = borsh::from_slice(&sp1_zkvm::io::read_vec()).expect("malformed witness");
    // The program cannot know its own vk, so it comes from the witness and is
    // exposed in the public values; the outside verifier pins it.
    let public = check(witness, |vk, parent| {
        let digest: [u8; 32] = Sha256::digest(borsh::to_vec(parent)?).into();
        verify_sp1_proof(vk, &digest);
        Ok(())
    })
    .expect("predicate rejected the block");
    sp1_zkvm::io::commit_slice(&borsh::to_vec(&public).expect("serialisation"));
}
