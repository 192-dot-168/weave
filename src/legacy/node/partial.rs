use crate::block::{Block, Height};
use anyhow::{Context, Result, bail, ensure};
use blake3::Hash;
use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::{BTreeMap, VecDeque};

/// Stored metadata for a block tracked by a partial node.
#[derive(Clone, Debug)]
pub struct PartialBlock {
    pub block: Block,
    /// Outgoing child links along the right-to-left strand (where this block is `ancestry[1]`).
    pub left_children: FxHashSet<Hash>,
    /// Outgoing child links along the left-to-right strand (where this block is `ancestry[0]`).
    pub right_children: FxHashSet<Hash>,
    /// Upper intersection of the Saros diamond this block belongs to
    /// (for an intersection, the previous intersection it closes; `None` at the root).
    pub saros_top: Option<Hash>,
}

/// Boundary chains enclosing a single Saros diamond between two intersections.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SarosBoundary {
    /// Upper intersection block (`None` at the root).
    pub top: Option<Hash>,
    /// Blocks on the right-to-left strand from `top` down to `bottom` (exclusive, top-to-bottom).
    pub left: Vec<Hash>,
    /// Blocks on the left-to-right strand from `top` down to `bottom` (exclusive, top-to-bottom).
    pub right: Vec<Hash>,
    /// Lower intersection block closing this Saros.
    pub bottom: Hash,
}

/// Symmetric partial-node block store tracking two opposing strands and their intersections.
#[derive(Debug, Default)]
pub struct PartStore {
    roots: FxHashSet<Hash>,
    blocks: FxHashMap<Hash, PartialBlock>,
    /// Active tips on the right-to-left strand, grouped by height ascending.
    left_tips: BTreeMap<Height, FxHashSet<Hash>>,
    /// Active tips on the left-to-right strand, grouped by height ascending.
    right_tips: BTreeMap<Height, FxHashSet<Hash>>,
}

impl PartStore {
    pub fn new(intersection: Block) -> Result<Self> {
        let hash = intersection.hash()?;
        let height = intersection.header.height;

        let mut blocks = FxHashMap::default();
        blocks.insert(
            hash,
            PartialBlock {
                block: intersection,
                left_children: FxHashSet::default(),
                right_children: FxHashSet::default(),
                saros_top: None,
            },
        );

        let tips = BTreeMap::from([(height, FxHashSet::from_iter([hash]))]);
        Ok(Self {
            roots: FxHashSet::from_iter([hash]),
            blocks,
            left_tips: tips.clone(),
            right_tips: tips,
        })
    }

    /// Attaches a block to the partial store if it extends either strand or closes a Saros.
    ///
    /// Strand membership is inferred directly from which parents (`ancestry[0]`, `ancestry[1]`)
    /// exist in `self.blocks`:
    /// - `(false, true)` -> left strand (right-to-left)
    /// - `(true, false)` -> right strand (left-to-right)
    /// - `(true, true)` or `(false, false)` -> intersection (normal or root)
    pub fn attach(&mut self, block: Block) -> Result<()> {
        let hash = block.hash()?;
        ensure!(
            !self.blocks.contains_key(&hash),
            "Block {hash} already attached."
        );

        let [l, r] = block.header.ancestry;
        match (self.blocks.get(&l), self.blocks.get(&r)) {
            // Intersection block: right-flowing strand (l) meets left-flowing strand (r).
            (Some(lp), Some(rp)) => {
                ensure!(
                    l != r,
                    "Intersection ancestry must reference distinct left and right parents"
                );
                let l_has_left = self.blocks.contains_key(&lp.block.header.ancestry[0]);
                let l_has_right = self.blocks.contains_key(&lp.block.header.ancestry[1]);
                let r_has_left = self.blocks.contains_key(&rp.block.header.ancestry[0]);
                let r_has_right = self.blocks.contains_key(&rp.block.header.ancestry[1]);

                ensure!(
                    (l_has_left || !l_has_right) && (r_has_right || !r_has_left),
                    "Invalid parent strands for intersection attachment"
                );

                let left_saros = if l_has_left == l_has_right {
                    Some(l)
                } else {
                    lp.saros_top
                };
                let right_saros = if r_has_left == r_has_right {
                    Some(r)
                } else {
                    rp.saros_top
                };
                ensure!(
                    left_saros == right_saros,
                    "Intersection parents belong to different Saros diamonds"
                );

                let lp_height = lp.block.header.height;
                let rp_height = rp.block.header.height;

                if let Some(lp) = self.blocks.get_mut(&l) {
                    lp.right_children.insert(hash);
                }
                if let Some(rp) = self.blocks.get_mut(&r) {
                    rp.left_children.insert(hash);
                }

                if let Some(set) = self.right_tips.get_mut(&lp_height) {
                    set.remove(&l);
                    if set.is_empty() {
                        self.right_tips.remove(&lp.block.header.height);
                    }
                }
                self.right_tips
                    .entry(block.header.height)
                    .or_default()
                    .insert(hash);

                if let Some(set) = self.left_tips.get_mut(&rp.block.header.height) {
                    set.remove(&r);
                    if set.is_empty() {
                        self.left_tips.remove(&rp.block.header.height);
                    }
                }
                self.left_tips
                    .entry(block.header.height)
                    .or_default()
                    .insert(hash);

                self.blocks.insert(
                    hash,
                    PartialBlock {
                        block,
                        left_children: FxHashSet::default(),
                        right_children: FxHashSet::default(),
                        saros_top: left_saros,
                    },
                );
            }

            // Right-to-left strand extension (parent is `r = ancestry[1]`).
            (None, Some(rp)) => {
                let r_has_left = self.blocks.contains_key(&rp.block.header.ancestry[0]);
                let r_has_right = self.blocks.contains_key(&rp.block.header.ancestry[1]);
                ensure!(
                    r_has_right || !r_has_left,
                    "Parent chirality does not match stored strand"
                );

                let saros_top = if r_has_left == r_has_right {
                    Some(r)
                } else {
                    rp.saros_top
                };

                rp.left_children.insert(hash);

                if let Some(set) = self.left_tips.get_mut(&rp.block.header.height) {
                    set.remove(&r);
                    if set.is_empty() {
                        self.left_tips.remove(&rp.block.header.height);
                    }
                }
                self.left_tips
                    .entry(block.header.height)
                    .or_default()
                    .insert(hash);

                self.blocks.insert(
                    hash,
                    PartialBlock {
                        block,
                        left_children: FxHashSet::default(),
                        right_children: FxHashSet::default(),
                        saros_top,
                    },
                );
            }

            // Left-to-right strand extension (parent is `l = ancestry[0]`).
            (Some(lp), None) => {
                let l_has_left = self.blocks.contains_key(&lp.block.header.ancestry[0]);
                let l_has_right = self.blocks.contains_key(&lp.block.header.ancestry[1]);
                ensure!(
                    l_has_left || !l_has_right,
                    "Parent chirality does not match stored strand"
                );

                let saros_top = if l_has_left == l_has_right {
                    Some(l)
                } else {
                    lp.saros_top
                };
                let l_height = lp.block.header.height;
                let height = block.header.height;

                if let Some(lp) = self.blocks.get_mut(&l) {
                    lp.right_children.insert(hash);
                }

                if let Some(set) = self.right_tips.get_mut(&l_height) {
                    set.remove(&l);
                    if set.is_empty() {
                        self.right_tips.remove(&l_height);
                    }
                }
                self.right_tips.entry(height).or_default().insert(hash);

                self.blocks.insert(
                    hash,
                    PartialBlock {
                        block,
                        left_children: FxHashSet::default(),
                        right_children: FxHashSet::default(),
                        saros_top,
                    },
                );
            }
            (None, None) => {
                bail!("No blocks in ancestry are stored.");
            }
        }

        Ok(())
    }

    pub fn walk_up_strand<const IS_LEFT: bool>(
        &self,
        from: Hash,
    ) -> Result<impl Iterator<Item = Hash> + '_> {
        let entry = self.blocks.get(&from).context("Block not found")?;
        let has_l = self.blocks.contains_key(&entry.block.header.ancestry[0]);
        let has_r = self.blocks.contains_key(&entry.block.header.ancestry[1]);
        if IS_LEFT {
            ensure!(has_r || !has_l, "Block is not on the left strand");
        } else {
            ensure!(has_l || !has_r, "Block is not on the right strand");
        }

        Ok(std::iter::successors(Some(from), move |&hash| {
            let next = self
                .blocks
                .get(&self.blocks.get(&hash)?.block.header.ancestry[usize::from(IS_LEFT)])?;
            if IS_LEFT {
                self.blocks.contains_key(&next.block.header.ancestry[1])
                    || !self.blocks.contains_key(&next.block.header.ancestry[0])
            } else {
                self.blocks.contains_key(&next.block.header.ancestry[0])
                    || !self.blocks.contains_key(&next.block.header.ancestry[1])
            }
            .then_some(self.blocks.get(&hash)?.block.header.ancestry[usize::from(IS_LEFT)])
        })
        .skip(1))
    }

    /// Reconstructs both boundary chains of the Saros diamond closed by `intersection`,
    /// ordered top-to-bottom.
    pub fn saros_boundary(&self, intersection: Hash) -> Result<SarosBoundary> {
        let entry = self
            .blocks
            .get(&intersection)
            .context("Intersection block not found")?;
        let has_l = self.blocks.contains_key(&entry.block.header.ancestry[0]);
        let has_r = self.blocks.contains_key(&entry.block.header.ancestry[1]);
        ensure!(
            has_l == has_r,
            "Block {intersection} is not an intersection"
        );

        let top = entry.saros_top;
        let mut left: Vec<Hash> = self
            .walk_up_strand::<true>(intersection)?
            .take_while(|&h| Some(h) != top)
            .collect();
        left.reverse();

        let mut right: Vec<Hash> = self
            .walk_up_strand::<false>(intersection)?
            .take_while(|&h| Some(h) != top)
            .collect();
        right.reverse();

        Ok(SarosBoundary {
            top,
            left,
            right,
            bottom: intersection,
        })
    }

    /// Collapses history above a finalized intersection, turning it into the sole root.
    /// Returns the number of pruned blocks.
    pub fn prune_above(&mut self, finalized_intersection: Hash) -> Result<usize> {
        let entry = self
            .blocks
            .get(&finalized_intersection)
            .context("Finalized intersection not found")?;
        let has_l = self.blocks.contains_key(&entry.block.header.ancestry[0]);
        let has_r = self.blocks.contains_key(&entry.block.header.ancestry[1]);
        ensure!(has_l == has_r, "Can only prune above an intersection block");

        let mut keep = FxHashSet::default();
        let mut queue = VecDeque::from([finalized_intersection]);
        while let Some(hash) = queue.pop_front() {
            if !keep.insert(hash) {
                continue;
            }
            if let Some(node) = self.blocks.get(&hash) {
                for &child in node.left_children.iter().chain(&node.right_children) {
                    if !keep.contains(&child) {
                        queue.push_back(child);
                    }
                }
            }
        }

        let before = self.blocks.len();
        self.blocks.retain(|h, _| keep.contains(h));
        self.left_tips.retain(|_, set| {
            set.retain(|h| keep.contains(h));
            !set.is_empty()
        });
        self.right_tips.retain(|_, set| {
            set.retain(|h| keep.contains(h));
            !set.is_empty()
        });
        self.roots = FxHashSet::from_iter([finalized_intersection]);

        if let Some(root) = self.blocks.get_mut(&finalized_intersection) {
            root.saros_top = None;
        }

        Ok(before - self.blocks.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hash::zero_hash;

    fn make_block(height: Height, l: Hash, r: Hash, tag: u64) -> Block {
        let mut block = Block::default();
        block.header.height = height;
        block.header.ancestry = [l, r];
        block.header.timestamp = tag.into();
        block
    }

    fn ext_hash(seed: u8) -> Hash {
        blake3::hash(&[seed])
    }

    #[test]
    fn symmetric_diamond_chain_and_saros_boundary() -> Result<()> {
        let i0 = make_block(0, zero_hash(), zero_hash(), 0);
        let i0_hash = i0.hash()?;
        let mut store = PartStore::new(i0)?;

        // Build left and right columns of 3 blocks each (matching doc/img/partial.webp).
        let mut prev_l = i0_hash;
        let mut prev_r = i0_hash;
        let mut left_col = Vec::new();
        let mut right_col = Vec::new();

        for h in 1..=3 {
            let l_block = make_block(h, ext_hash(10 + h as u8), prev_l, h);
            let l_hash = l_block.hash()?;
            store.attach(l_block)?;
            left_col.push(l_hash);
            prev_l = l_hash;

            let r_block = make_block(h, prev_r, ext_hash(50 + h as u8), h);
            let r_hash = r_block.hash()?;
            store.attach(r_block)?;
            right_col.push(r_hash);
            prev_r = r_hash;
        }

        // Converge into intersection i1 (`ancestry = [right_tip, left_tip]`).
        let i1 = make_block(4, prev_r, prev_l, 4);
        let i1_hash = i1.hash()?;
        store.attach(i1)?;

        assert_eq!(
            store.left_tips,
            BTreeMap::from([(4, FxHashSet::from_iter([i1_hash]))])
        );
        assert_eq!(
            store.right_tips,
            BTreeMap::from([(4, FxHashSet::from_iter([i1_hash]))])
        );

        let saros = store.saros_boundary(i1_hash)?;
        assert_eq!(
            saros,
            SarosBoundary {
                top: Some(i0_hash),
                left: left_col,
                right: right_col,
                bottom: i1_hash,
            }
        );

        // Extend into the next diamond below i1.
        let next_l = make_block(5, ext_hash(90), i1_hash, 5);
        let next_l_hash = next_l.hash()?;
        store.attach(next_l)?;

        // Left tip advanced to next_l, while right tip remains at i1 asynchronously.
        assert_eq!(
            store.left_tips,
            BTreeMap::from([(5, FxHashSet::from_iter([next_l_hash]))])
        );
        assert_eq!(
            store.right_tips,
            BTreeMap::from([(4, FxHashSet::from_iter([i1_hash]))])
        );
        assert_eq!(
            store
                .blocks
                .get(&next_l_hash)
                .context("missing next_l")?
                .saros_top,
            Some(i1_hash)
        );

        // Walk up left from next_l covers i1 -> left_col[2..0] -> i0.
        let walked_left: Vec<Hash> = store.walk_up_strand::<true>(next_l_hash)?.collect();
        assert_eq!(walked_left.len(), 5);
        assert_eq!(walked_left.first().copied(), Some(i1_hash));
        assert_eq!(walked_left.last().copied(), Some(i0_hash));

        Ok(())
    }

    #[test]
    fn forks_on_both_strands_and_saros_isolation() -> Result<()> {
        let i0 = make_block(0, zero_hash(), zero_hash(), 0);
        let i0_hash = i0.hash()?;
        let mut store = PartStore::new(i0)?;

        // Fork on left strand.
        let l1_a = make_block(1, ext_hash(1), i0_hash, 1);
        let l1_b = make_block(1, ext_hash(2), i0_hash, 2);
        let l1_a_hash = l1_a.hash()?;
        let l1_b_hash = l1_b.hash()?;
        store.attach(l1_a)?;
        store.attach(l1_b)?;

        // Fork on right strand.
        let r1_a = make_block(1, i0_hash, ext_hash(3), 3);
        let r1_b = make_block(1, i0_hash, ext_hash(4), 4);
        let r1_a_hash = r1_a.hash()?;
        let r1_b_hash = r1_b.hash()?;
        store.attach(r1_a)?;
        store.attach(r1_b)?;

        assert_eq!(
            store.left_tips,
            BTreeMap::from([(1, FxHashSet::from_iter([l1_a_hash, l1_b_hash]))])
        );
        assert_eq!(
            store.right_tips,
            BTreeMap::from([(1, FxHashSet::from_iter([r1_a_hash, r1_b_hash]))])
        );

        // Canonical intersection picks branch `a` on both sides; dead fork `b` remains a tip.
        let i1 = make_block(2, r1_a_hash, l1_a_hash, 5);
        let i1_hash = i1.hash()?;
        store.attach(i1)?;

        assert_eq!(
            store.left_tips,
            BTreeMap::from([
                (1, FxHashSet::from_iter([l1_b_hash])),
                (2, FxHashSet::from_iter([i1_hash])),
            ])
        );
        assert_eq!(
            store.right_tips,
            BTreeMap::from([
                (1, FxHashSet::from_iter([r1_b_hash])),
                (2, FxHashSet::from_iter([i1_hash])),
            ])
        );

        // Saros boundary reconstructs only branch `a`, ignoring dead fork `b`.
        let saros = store.saros_boundary(i1_hash)?;
        assert_eq!(saros.left, vec![l1_a_hash]);
        assert_eq!(saros.right, vec![r1_a_hash]);

        // Start next Saros below i1 and ensure cross-Saros pairing (r2 from i1 + l1_b from i0) fails.
        let r2 = make_block(3, i1_hash, ext_hash(6), 6);
        let r2_hash = r2.hash()?;
        store.attach(r2)?;

        let invalid_cross_saros = make_block(4, r2_hash, l1_b_hash, 7);
        assert!(store.attach(invalid_cross_saros).is_err());

        Ok(())
    }

    #[test]
    fn rejects_interior_saros_block_and_mismatched_chirality() -> Result<()> {
        let i0 = make_block(0, zero_hash(), zero_hash(), 0);
        let i0_hash = i0.hash()?;
        let mut store = PartStore::new(i0)?;

        let l1 = make_block(1, ext_hash(1), i0_hash, 1);
        let r1 = make_block(1, i0_hash, ext_hash(2), 2);
        let l1_hash = l1.hash()?;
        let r1_hash = r1.hash()?;
        store.attach(l1)?;
        store.attach(r1)?;

        // Interior Saros block right below i0 has `[l1, r1]` (LeftStrand as l, RightStrand as r).
        let interior = make_block(2, l1_hash, r1_hash, 3);
        assert!(store.attach(interior).is_err());

        // Mismatched single-parent chirality (`l = l1` on LeftStrand, `r = ext`).
        let bad_right = make_block(2, l1_hash, ext_hash(9), 4);
        assert!(store.attach(bad_right).is_err());

        // Self-paired ancestry `[i0, i0]` is rejected.
        let self_paired = make_block(1, i0_hash, i0_hash, 5);
        assert!(store.attach(self_paired).is_err());

        Ok(())
    }

    #[test]
    fn prune_above_finality() -> Result<()> {
        let i0 = make_block(0, zero_hash(), zero_hash(), 0);
        let i0_hash = i0.hash()?;
        let mut store = PartStore::new(i0)?;

        let l1 = make_block(1, ext_hash(5), i0_hash, 1);
        let r1 = make_block(1, i0_hash, ext_hash(6), 2);
        let l1_hash = l1.hash()?;
        let r1_hash = r1.hash()?;
        store.attach(l1)?;
        store.attach(r1)?;

        let i1 = make_block(2, r1_hash, l1_hash, 3);
        let i1_hash = i1.hash()?;
        store.attach(i1)?;

        // Extend one step past i1, then prune above i1.
        let l2 = make_block(3, ext_hash(7), i1_hash, 4);
        let l2_hash = l2.hash()?;
        store.attach(l2)?;

        let pruned = store.prune_above(i1_hash)?;
        assert_eq!(pruned, 3); // i0, l1, r1
        assert_eq!(store.roots, FxHashSet::from_iter([i1_hash]));
        assert_eq!(
            store.blocks.get(&i1_hash).context("missing i1")?.saros_top,
            None
        );
        assert_eq!(
            store.walk_up_strand::<true>(l2_hash)?.collect::<Vec<_>>(),
            vec![i1_hash]
        );
        assert_eq!(store.walk_up_strand::<true>(i1_hash)?.count(), 0);

        Ok(())
    }
}
