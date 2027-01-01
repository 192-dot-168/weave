//! Block headers, the lattice they sit in, and the supply check.

use crate::field::{Domain, hash, quad};
use crate::{Digest, F, Pair, Side};
use anyhow::{Context, Result, bail, ensure};
use p3_field::{PrimeCharacteristicRing, PrimeField32};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub layer: u64,
    pub strand: Pair<u32>,
    pub parent: Pair<Digest>,
    pub root: Pair<Digest>,
    pub total: Pair<u64>,
    pub sent: Pair<Digest>,
    pub body: Digest,
}

impl Header {
    /// The layout that is hashed, as in the spec.
    pub fn elements(&self) -> Result<[F; 72]> {
        let [l, r] = self.strand.0;
        ensure!(
            l < F::ORDER_U32 && r < F::ORDER_U32,
            "strand number does not fit in the field"
        );
        let mut out = Vec::with_capacity(72);
        out.extend(quad(self.layer)?);
        out.extend([F::from_u32(l), F::from_u32(r), F::ZERO, F::ZERO]);
        out.extend(self.parent.0.as_flattened());
        out.extend(self.root.0.as_flattened());
        for total in self.total.0 {
            out.extend(quad(total)?);
        }
        out.extend(self.sent.0.as_flattened());
        out.extend(self.body);
        out.try_into().ok().context("a header is not 72 elements")
    }

    pub fn id(&self) -> Result<Digest> {
        Ok(hash(Domain::Header, &self.elements()?))
    }
}

/// A place on a strand, as strand proofs name it: `[side, strand, block id, chain]`.
pub fn state(side: Side, header: &Header, chain: &Digest) -> Result<Vec<F>> {
    let mut out = vec![
        F::from_usize(side as usize),
        F::from_u32(header.strand[side]),
    ];
    out.extend(header.id()?);
    out.extend(chain);
    Ok(out)
}

/// Checks proofs that a strand is sound from one state to another.
pub trait HistoryVerifier {
    type History;
    fn verify(&self, history: &Self::History, from: &[F], to: &[F], blocks: u64) -> Result<()>;
}

/// The lattice's shape for a fixed width.
#[derive(Clone, Copy, Debug)]
pub struct Lattice {
    pub width: u32,
}

impl Lattice {
    /// The strand of the other side met at this layer. The rule is the same for both sides.
    pub fn crossing(&self, layer: u64, _side: Side, strand: u32) -> u32 {
        let width = u64::from(self.width);
        ((layer % width + width - u64::from(strand) % width) % width) as u32
    }

    pub fn check(&self, header: &Header) -> Result<()> {
        let [l, r] = header.strand.0;
        ensure!(
            l < self.width && r < self.width,
            "strand number out of range"
        );
        ensure!(
            r == self.crossing(header.layer, Side::Left, l),
            "strands {l} and {r} do not cross at layer {}",
            header.layer
        );
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Supply {
    /// Sum of all strands' totals at layer 0.
    pub genesis: u64,
    /// Earned by every strand at every layer from 1 on.
    pub reward: u64,
}

fn lookup<'a>(held: &'a HashMap<Digest, Header>, id: &Digest) -> Result<&'a Header> {
    let header = held.get(id).context("a header is missing")?;
    ensure!(header.id()? == *id, "a header is stored under the wrong id");
    Ok(header)
}

/// Adds up the latest total of each of the 2P strands, read from headers on `tip`'s own two strands.
pub fn check_supply(
    lattice: Lattice,
    supply: Supply,
    tip: &Digest,
    held: &HashMap<Digest, Header>,
) -> Result<()> {
    let tip = lookup(held, tip)?;
    lattice.check(tip)?;
    ensure!(
        tip.layer >= u64::from(lattice.width) - 1,
        "the tip is too close to genesis to name every strand"
    );
    let mut found: u128 = 0;
    let mut layers: u128 = 0;
    // P steps along one strand cross each strand of the other side once.
    // The tip is on both walks, so it names both of its own.
    for side in Side::BOTH {
        let mut header = tip;
        for step in 0..lattice.width {
            if step > 0 {
                let child = header;
                header = lookup(held, &child.parent[side])?;
                ensure!(
                    header.layer.checked_add(1) == Some(child.layer),
                    "a parent is not one layer below its child"
                );
                ensure!(
                    header.strand[side] == child.strand[side],
                    "a parent is on another strand"
                );
                lattice.check(header)?;
            }
            found += u128::from(header.total[side.other()]);
            layers += u128::from(header.layer);
        }
    }
    let expected = u128::from(supply.reward)
        .checked_mul(layers)
        .and_then(|rewards| rewards.checked_add(u128::from(supply.genesis)))
        .context("the expected supply overflows")?;
    if found > expected {
        bail!("wrong supply: +{}", found - expected);
    }
    if found < expected {
        bail!("wrong supply: -{}", expected - found);
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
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
            check_supply(self.lattice, self.supply, tip, &self.held)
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
                let strand = Pair([l, lattice.crossing(layer, Side::Left, l)]);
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
        let error = check_supply(built.lattice, supply, &tip, &built.held).unwrap_err();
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
    fn the_lattice_rejects_wrong_strands() {
        let lattice = Lattice { width: 4 };
        let built = build(4, 0, None);
        let header = built.held[&built.ids[6][1]];
        lattice.check(&header).unwrap();
        for strand in [Pair([1, 2]), Pair([5, 1]), Pair([1, 5])] {
            assert!(lattice.check(&Header { strand, ..header }).is_err());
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
}
