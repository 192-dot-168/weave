//! Blocks and their commitments.

use crate::hash::{Hash, domain_hash};
use crate::lattice::Coord;
use crate::state::Sig;
use crate::transaction::Transaction;
use borsh::{BorshDeserialize, BorshSerialize};

#[derive(BorshSerialize, BorshDeserialize, Clone, Debug, PartialEq, Eq)]
pub struct Header {
    pub coord: Coord,
    pub genesis: Hash,
    /// Block hashes of [p_L, p_R].
    pub parents: [Hash; 2],
    /// [`txs_commitment`] of the body.
    pub txs: Hash,
    /// Post-state commitment of `Left(l)`.
    pub left: Hash,
    /// Post-state commitment of `Right(r)`.
    pub right: Hash,
}

impl Header {
    /// The block commitment, which Omni signs (inv 5).
    pub fn hash(&self) -> Hash {
        domain_hash("header", self)
    }
}

#[derive(BorshSerialize, BorshDeserialize, Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub header: Header,
    pub transactions: Vec<Transaction>,
    /// Omni's signature over `header.hash()`.
    pub signature: Sig,
}

pub fn txs_commitment(transactions: &[Transaction]) -> Hash {
    domain_hash("txs", &transactions)
}
