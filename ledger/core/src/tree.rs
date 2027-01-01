//! The coin tree: fixed depth, stored sparsely.

use crate::field::{Digest, F, compress};
use anyhow::{Result, ensure};
use p3_field::PrimeCharacteristicRing;
use std::{collections::HashMap, sync::LazyLock};

pub const DEPTH: usize = 16;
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Path {
    pub slot: u32,
    /// From the leaf upwards.
    pub siblings: [Digest; DEPTH],
}

impl Path {
    /// The root implied by this leaf at this slot.
    pub fn root(&self, leaf: &Digest) -> Digest {
        self.siblings
            .iter()
            .enumerate()
            .fold(*leaf, |node, (h, sibling)| {
                if self.slot >> h & 1 == 1 {
                    compress(sibling, &node)
                } else {
                    compress(&node, sibling)
                }
            })
    }
}

#[derive(Clone, Copy)]
struct Node {
    digest: Digest,
    /// Occupied leaves below, to find the lowest empty slot.
    used: u32,
}

#[derive(Clone, Default)]
pub struct Tree {
    /// Keyed as a heap: the root is 1, the children of `k` are `2k` and `2k + 1`.
    /// All-empty subtrees are not stored.
    nodes: HashMap<u32, Node>,
}

fn leaf_key(slot: u32) -> u32 {
    assert!(slot < SLOTS, "slot {slot} is outside the tree");
    SLOTS | slot
}

impl Tree {
    pub fn new() -> Self {
        Self::default()
    }

    fn node(&self, key: u32, height: usize) -> Node {
        self.nodes.get(&key).copied().unwrap_or_else(|| Node {
            digest: EMPTIES[height],
            used: 0,
        })
    }

    fn put(&mut self, key: u32, node: Node) {
        if node.used == 0 {
            self.nodes.remove(&key);
        } else {
            self.nodes.insert(key, node);
        }
    }

    pub fn root(&self) -> Digest {
        self.node(1, DEPTH).digest
    }

    pub fn get(&self, slot: u32) -> Digest {
        self.node(leaf_key(slot), 0).digest
    }

    pub fn path(&self, slot: u32) -> Path {
        let key = leaf_key(slot);
        Path {
            slot,
            siblings: std::array::from_fn(|h| self.node((key >> h) ^ 1, h).digest),
        }
    }

    /// Replaces the leaf. The returned path holds both before and after.
    pub fn set(&mut self, slot: u32, leaf: Digest) -> Path {
        let path = self.path(slot);
        let mut key = leaf_key(slot);
        let used = u32::from(leaf != EMPTY);
        self.put(key, Node { digest: leaf, used });
        for height in 0..DEPTH {
            let left = self.node(key & !1, height);
            let right = self.node(key | 1, height);
            key >>= 1;
            let parent = Node {
                digest: compress(&left.digest, &right.digest),
                used: left.used + right.used,
            };
            self.put(key, parent);
        }
        path
    }

    /// Puts the leaf in the lowest empty slot.
    pub fn insert(&mut self, leaf: Digest) -> Result<Path> {
        ensure!(leaf != EMPTY, "cannot insert the empty leaf");
        ensure!(self.len() < SLOTS as usize, "the coin tree is full");
        let mut key = 1;
        for height in (0..DEPTH).rev() {
            key *= 2;
            if self.node(key, height).used == 1 << height {
                key += 1;
            }
        }
        Ok(self.set(key - SLOTS, leaf))
    }

    /// The number of occupied slots.
    pub fn len(&self) -> usize {
        self.node(1, DEPTH).used as usize
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn leaf(n: u32) -> Digest {
        std::array::from_fn(|i| F::from_u32(n + i as u32 + 1))
    }

    /// The root recomputed from nothing but the occupied leaves.
    fn model_root(leaves: &BTreeMap<u32, Digest>) -> Digest {
        let mut level = leaves.clone();
        for empty in &EMPTIES[..DEPTH] {
            let mut up = BTreeMap::new();
            for &i in level.keys() {
                let child = |j| level.get(&j).unwrap_or(empty);
                up.entry(i / 2)
                    .or_insert_with(|| compress(child(i & !1), child(i | 1)));
            }
            level = up;
        }
        level.get(&0).copied().unwrap_or(EMPTIES[DEPTH])
    }

    fn lowest_free(leaves: &BTreeMap<u32, Digest>) -> u32 {
        (0..SLOTS).find(|s| !leaves.contains_key(s)).unwrap()
    }

    #[test]
    fn random_operations_match_a_full_recompute() {
        let mut tree = Tree::new();
        let mut model = BTreeMap::new();
        let mut seed = 1u64;
        let mut rand = |n: u32| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            (seed >> 33) as u32 % n
        };
        for step in 0..600 {
            let op = rand(4);
            if op == 0 {
                let slot = lowest_free(&model);
                let path = tree.insert(leaf(step)).unwrap();
                assert_eq!(path.slot, slot);
                assert_eq!(path.root(&leaf(step)), tree.root());
                model.insert(slot, leaf(step));
            } else {
                let slot = if rand(8) == 0 {
                    SLOTS - 1 - rand(4)
                } else {
                    rand(24)
                };
                let new = if op == 1 { EMPTY } else { leaf(step) };
                let old = model.get(&slot).copied().unwrap_or(EMPTY);
                assert_eq!(tree.get(slot), old);
                assert_eq!(tree.path(slot).root(&old), tree.root());
                let before = tree.root();
                let path = tree.set(slot, new);
                assert_eq!(path.root(&old), before);
                assert_eq!(path.root(&new), tree.root());
                assert_eq!(path, tree.path(slot));
                if new == EMPTY {
                    model.remove(&slot);
                } else {
                    model.insert(slot, new);
                }
            }
            assert_eq!(tree.root(), model_root(&model));
            assert_eq!(tree.len(), model.len());
        }
        for &slot in model.keys() {
            tree.set(slot, EMPTY);
        }
        assert!(tree.is_empty());
        assert!(tree.nodes.is_empty());
        assert_eq!(tree.root(), Tree::new().root());
    }

    #[test]
    fn insert_refills_the_lowest_freed_slot() {
        let mut tree = Tree::new();
        for i in 0..40 {
            assert_eq!(tree.insert(leaf(i)).unwrap().slot, i);
        }
        tree.set(33, EMPTY);
        tree.set(5, EMPTY);
        for slot in [5, 33, 40] {
            assert_eq!(tree.insert(leaf(slot)).unwrap().slot, slot);
        }
    }

    #[test]
    fn the_empty_leaf_cannot_be_inserted() {
        let mut tree = Tree::new();
        assert!(tree.insert(EMPTY).is_err());
        assert!(tree.is_empty());
    }

    #[test]
    #[should_panic(expected = "outside the tree")]
    fn a_slot_past_the_end_panics() {
        let _ = Tree::new().get(SLOTS);
    }
}
