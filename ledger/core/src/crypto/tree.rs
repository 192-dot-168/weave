//! The coin tree: a Merkle tree with 2^16 slots. Its root stands for all coins on a strand.
//!
//! Kept simple, not fast: every question recomputes the nodes it needs from the occupied slots.

use crate::crypto::field::{Digest, F, compress};
use anyhow::{Context, Result, ensure};
use p3_field::PrimeCharacteristicRing;
use std::{collections::BTreeMap, sync::LazyLock};

pub const DEPTH: usize = 16;
/// The leaf of an unused slot.
pub const EMPTY: Digest = [F::ZERO; 8];
const SLOTS: u32 = 1 << DEPTH;

/// The root of an all-empty subtree of each height.
static EMPTIES: LazyLock<[Digest; DEPTH + 1]> = LazyLock::new(|| {
    let mut out = [EMPTY; DEPTH + 1];
    for h in 1..=DEPTH {
        out[h] = compress(&out[h - 1], &out[h - 1]);
    }
    out
});

/// A slot and the siblings on the way up from it, which link its leaf to the root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Path {
    pub slot: u32,
    /// From the leaf upwards.
    pub siblings: [Digest; DEPTH],
}

impl Path {
    /// The root, if this slot holds `leaf`.
    pub fn root(&self, leaf: &Digest) -> Digest {
        let mut node = *leaf;
        for (height, sibling) in self.siblings.iter().enumerate() {
            let is_right_child = self.slot >> height & 1 == 1;
            node = if is_right_child {
                compress(sibling, &node)
            } else {
                compress(&node, sibling)
            };
        }
        node
    }
}

#[derive(Clone, Default)]
pub struct Tree {
    /// The occupied slots.
    leaves: BTreeMap<u32, Digest>,
}

impl Tree {
    pub fn new() -> Self {
        Self::default()
    }

    /// The node at `height`, counting from the left. Height 0 is the leaves.
    fn node(&self, height: usize, index: u32) -> Digest {
        let slots = index << height..(index + 1) << height;
        if self.leaves.range(slots).next().is_none() {
            return EMPTIES[height];
        }
        if height == 0 {
            return self.leaves[&index];
        }
        compress(
            &self.node(height - 1, 2 * index),
            &self.node(height - 1, 2 * index + 1),
        )
    }

    pub fn root(&self) -> Digest {
        self.node(DEPTH, 0)
    }

    pub fn path(&self, slot: u32) -> Path {
        assert!(slot < SLOTS, "slot {slot} is outside the tree");
        Path {
            slot,
            siblings: std::array::from_fn(|height| self.node(height, (slot >> height) ^ 1)),
        }
    }

    /// Puts the leaf in the lowest empty slot. The path is good for both before and after.
    pub fn insert(&mut self, leaf: Digest) -> Result<Path> {
        ensure!(leaf != EMPTY, "cannot insert the empty leaf");
        let slot = (0..SLOTS)
            .find(|slot| !self.leaves.contains_key(slot))
            .context("the coin tree is full")?;
        self.leaves.insert(slot, leaf);
        Ok(self.path(slot))
    }

    /// Empties the slot. The path is good for both before and after.
    pub fn remove(&mut self, slot: u32) -> Path {
        self.leaves.remove(&slot);
        self.path(slot)
    }
}

#[cfg(test)]
mod tests;
