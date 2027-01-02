#![allow(clippy::unwrap_used)]

use super::*;

fn leaf(n: u32) -> Digest {
    std::array::from_fn(|i| F::from_u32(n + i as u32 + 1))
}

/// The root computed the plain way: every node of a full tree.
fn full_root(leaves: &BTreeMap<u32, Digest>) -> Digest {
    let mut level: Vec<Digest> = (0..SLOTS)
        .map(|slot| leaves.get(&slot).copied().unwrap_or(EMPTY))
        .collect();
    while level.len() > 1 {
        level = level
            .chunks(2)
            .map(|pair| compress(&pair[0], &pair[1]))
            .collect();
    }
    level[0]
}

#[test]
fn random_operations_match_a_full_recompute() {
    let mut tree = Tree::new();
    let mut seed = 1u64;
    let mut rand = |n: u32| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        (seed >> 33) as u32 % n
    };
    for step in 0..300 {
        let before = tree.root();
        let (path, old, new) = if rand(3) > 0 {
            (tree.insert(leaf(step)).unwrap(), EMPTY, leaf(step))
        } else {
            let slot = rand(40);
            let old = tree.leaves.get(&slot).copied().unwrap_or(EMPTY);
            (tree.remove(slot), old, EMPTY)
        };
        assert_eq!(path.root(&old), before);
        assert_eq!(path.root(&new), tree.root());
        if step % 30 == 0 {
            assert_eq!(tree.root(), full_root(&tree.leaves));
        }
    }
    for slot in 0..SLOTS {
        tree.leaves.remove(&slot);
    }
    assert_eq!(tree.root(), full_root(&BTreeMap::new()));
}

#[test]
fn insert_refills_the_lowest_freed_slot() {
    let mut tree = Tree::new();
    for i in 0..40 {
        assert_eq!(tree.insert(leaf(i)).unwrap().slot, i);
    }
    tree.remove(33);
    tree.remove(5);
    for slot in [5, 33, 40] {
        assert_eq!(tree.insert(leaf(slot)).unwrap().slot, slot);
    }
}

#[test]
fn the_empty_leaf_cannot_be_inserted() {
    let mut tree = Tree::new();
    assert!(tree.insert(EMPTY).is_err());
    assert!(tree.leaves.is_empty());
}

#[test]
fn a_full_tree_takes_no_more() {
    let mut tree = Tree::new();
    tree.leaves = (0..SLOTS).map(|slot| (slot, leaf(slot))).collect();
    assert!(tree.insert(leaf(1)).is_err());
}

#[test]
#[should_panic(expected = "outside the tree")]
fn a_slot_past_the_end_panics() {
    let _ = Tree::new().path(SLOTS);
}
