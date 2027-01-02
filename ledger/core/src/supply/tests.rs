#![allow(clippy::unwrap_used)]

use super::*;
use crate::{F, Pair};
use p3_field::PrimeCharacteristicRing;
use std::collections::HashSet;

const OPENING: u64 = 100;
const ZERO: Digest = [F::ZERO; 8];

struct Built {
    lattice: Lattice,
    supply: Supply,
    held: HashMap<Digest, Header>,
    /// Ids by layer, then by left strand.
    ids: Vec<Vec<Digest>>,
}

impl Built {
    fn check(&self, tip: &Digest) -> Result<()> {
        check_supply(self.lattice, self.supply, &self.held[tip], &self.held)
    }

    fn past(&self, tip: &Digest) -> HashSet<Digest> {
        let mut seen = HashSet::new();
        let mut todo = vec![*tip];
        while let Some(id) = todo.pop() {
            if let Some(header) = self.held.get(&id)
                && seen.insert(id)
            {
                todo.extend(header.parent.0);
            }
        }
        seen
    }
}

type Alter = (u64, u32, fn(&mut Pair<u64>));

/// An honest lattice, except that `alter` may rewrite the totals of the block at `(layer, left)`.
fn build(width: u32, reward: u64, alter: Option<Alter>) -> Built {
    let lattice = Lattice { width };
    let mut rnd = u64::from(width) * 31 + reward;
    let mut held: HashMap<Digest, Header> = HashMap::new();
    let mut ids: Vec<Vec<Digest>> = Vec::new();
    for layer in 0..=4 * u64::from(width) {
        let mut ring = Vec::new();
        for l in 0..width {
            let strand = Pair([l, lattice.partner(layer, l)]);
            let mut parent = Pair([ZERO; 2]);
            let mut total = Pair([OPENING; 2]);
            if let Some(below) = ids.last() {
                parent = Pair([below[l as usize], below[((l + width - 1) % width) as usize]]);
                let a = held[&parent[Side::Left]].total[Side::Left];
                let b = held[&parent[Side::Right]].total[Side::Right];
                rnd = rnd
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let left = (rnd >> 32) % (a + b + 1);
                total = Pair([left + reward, a + b - left + reward]);
            }
            if let Some((at, on, change)) = alter
                && (at, on) == (layer, l)
            {
                change(&mut total);
            }
            let header = Header {
                layer,
                strand,
                parent,
                root: Pair([ZERO; 2]),
                total,
                sent: Pair([ZERO; 2]),
                body: ZERO,
            };
            let id = header.id().unwrap();
            held.insert(id, header);
            ring.push(id);
        }
        ids.push(ring);
    }
    let supply = Supply {
        genesis: 2 * u64::from(width) * OPENING,
        reward,
    };
    Built {
        lattice,
        supply,
        held,
        ids,
    }
}

fn mint(total: &mut Pair<u64>) {
    total[Side::Left] += 1;
}

fn steal(total: &mut Pair<u64>) {
    let from = if total[Side::Left] > 0 {
        Side::Left
    } else {
        Side::Right
    };
    total[from] -= 1;
    total[from.other()] += 1;
}

#[test]
fn honest_lattices_pass() {
    for width in 1..=6 {
        for reward in [0, 3] {
            let built = build(width, reward, None);
            for (layer, ring) in built.ids.iter().enumerate() {
                for tip in ring {
                    let result = built.check(tip);
                    if layer as u64 + 1 >= u64::from(width) {
                        result.unwrap();
                    } else {
                        let error = result.unwrap_err().to_string();
                        assert!(error.contains("genesis"), "{error}");
                    }
                }
            }
        }
    }
}

#[test]
fn minting_is_caught_exactly_by_tips_with_it_in_their_past() {
    for width in 1..=6 {
        for reward in [0, 3] {
            for at in [1, u64::from(width), 2 * u64::from(width) + 1] {
                let built = build(width, reward, Some((at, width / 2, mint)));
                let minted = built.ids[at as usize][(width / 2) as usize];
                for tip in built.ids.iter().skip(width as usize - 1).flatten() {
                    let result = built.check(tip);
                    if built.past(tip).contains(&minted) {
                        let error = result.unwrap_err().to_string();
                        assert!(error.ends_with("+1"), "{error}");
                    } else {
                        result.unwrap();
                    }
                }
            }
        }
    }
}

#[test]
fn theft_is_not_caught() {
    for width in 1..=6 {
        let built = build(width, 3, Some((u64::from(width), 0, steal)));
        for tip in built.ids.iter().skip(width as usize - 1).flatten() {
            // On purpose: theft balances, and the strand proofs exist to catch it.
            built.check(tip).unwrap();
        }
    }
}

#[test]
fn a_shortfall_is_negative() {
    let built = build(3, 3, None);
    let tip = built.ids[5][0];
    let supply = Supply {
        genesis: built.supply.genesis + 2,
        ..built.supply
    };
    let error = check_supply(built.lattice, supply, &built.held[&tip], &built.held).unwrap_err();
    assert!(error.to_string().ends_with("-2"), "{error}");
}

#[test]
fn missing_misfiled_and_misplaced_headers_are_errors() {
    let mut built = build(4, 3, None);
    let tip_id = built.ids[10][0];
    let tip = built.held[&tip_id];
    let parent_id = tip.parent[Side::Left];
    let parent = built.held[&parent_id];
    let error = |built: &Built, tip: &Digest| built.check(tip).unwrap_err().to_string();

    built.held.remove(&parent_id);
    assert!(error(&built, &tip_id).contains("missing"));

    let mut other = parent;
    other.body[0] += F::ONE;
    built.held.insert(parent_id, other);
    assert!(error(&built, &tip_id).contains("wrong id"));
    built.held.insert(parent_id, parent);

    // A whole turn lower, so that only the layer is wrong.
    let mut low = parent;
    low.layer -= 4;
    let mut child = tip;
    child.parent[Side::Left] = low.id().unwrap();
    built.held.insert(low.id().unwrap(), low);
    built.held.insert(child.id().unwrap(), child);
    assert!(error(&built, &child.id().unwrap()).contains("layer"));
}

#[test]
fn strands_cross_once_a_turn() {
    for width in 1..=6 {
        let lattice = Lattice { width };
        for (l, r) in (0..width).flat_map(|l| (0..width).map(move |r| (l, r))) {
            let meets = (0..3 * u64::from(width)).filter(|&t| lattice.cross(t, l, r));
            assert_eq!(meets.count(), 3);
        }
        assert!(!lattice.cross(u64::from(width), width, 0));
        assert!(!lattice.cross(u64::from(width), 0, width));
    }
}

#[test]
fn every_field_changes_the_id() {
    let built = build(3, 3, None);
    let header = built.held[&built.ids[4][1]];
    let changes: [fn(&mut Header); 12] = [
        |h| h.layer += 1,
        |h| h.strand[Side::Left] += 1,
        |h| h.strand[Side::Right] += 1,
        |h| h.parent[Side::Left][7] += F::ONE,
        |h| h.parent[Side::Right][7] += F::ONE,
        |h| h.root[Side::Left][7] += F::ONE,
        |h| h.root[Side::Right][7] += F::ONE,
        |h| h.total[Side::Left] += 1,
        |h| h.total[Side::Right] += 1,
        |h| h.sent[Side::Left][7] += F::ONE,
        |h| h.sent[Side::Right][7] += F::ONE,
        |h| h.body[7] += F::ONE,
    ];
    let mut ids = HashSet::from([header.id().unwrap()]);
    for change in changes {
        let mut changed = header;
        change(&mut changed);
        assert!(ids.insert(changed.id().unwrap()));
    }
}
