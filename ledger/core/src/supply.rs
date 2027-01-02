//! The supply check: do all coins in the network add up, as seen from just two strands?
//!
//! A node's own two strands cross every other strand once per turn, and every header states the
//! totals of both strands that meet there. So by walking `P` blocks back along its own two strands,
//! a node finds the latest total of all `2P`. They must add up to what should exist.
//!
//! This catches coins made from nothing anywhere. It can't catch theft, which doesn't change the
//! sum. That is what strand proofs are for.

use crate::block::Header;
use crate::crypto::field::Digest;
use crate::lattice::{Lattice, Side};
use anyhow::{Context, Result, ensure};
use std::collections::HashMap;

/// What decides how many coins should exist.
#[derive(Clone, Copy, Debug)]
pub struct Supply {
    /// Sum of all strands' totals at layer 0.
    pub genesis: u64,
    /// Earned by every strand at every layer from 1 on.
    pub reward: u64,
}

/// One strand, as last seen from the tip.
struct Seen {
    layer: u64,
    total: u64,
}

/// Checks the supply as seen from `tip`. `held` must have the headers on its two strands.
pub fn check_supply(
    lattice: Lattice,
    supply: Supply,
    tip: &Header,
    held: &HashMap<Digest, Header>,
) -> Result<()> {
    let mut found = 0;
    let mut expected = i128::from(supply.genesis);
    for strand in boundary(lattice, tip, held)? {
        found += i128::from(strand.total);
        // Strands are seen at different layers, so each has earned a different number of rewards.
        expected += i128::from(supply.reward) * i128::from(strand.layer);
    }
    ensure!(found == expected, "wrong supply: {:+}", found - expected);
    Ok(())
}

/// The latest state of each of the `2P` strands behind `tip`.
fn boundary(lattice: Lattice, tip: &Header, held: &HashMap<Digest, Header>) -> Result<Vec<Seen>> {
    ensure!(
        tip.layer + 1 >= u64::from(lattice.width),
        "the tip is too close to genesis to name every strand"
    );
    let mut seen = Vec::new();
    for side in Side::BOTH {
        // P blocks along one strand meet each strand of the other side once. The tip is the first
        // on both walks, so between them they also cover its own two strands.
        let mut header = tip;
        for step in 0..lattice.width {
            if step > 0 {
                header = parent(header, side, held)?;
            }
            let [l, r] = header.strand.0;
            ensure!(lattice.cross(header.layer, l, r), "strands do not cross");
            seen.push(Seen {
                layer: header.layer,
                total: header.total[side.other()],
            });
        }
    }
    Ok(seen)
}

/// The previous block on one of a block's strands.
fn parent<'a>(child: &Header, side: Side, held: &'a HashMap<Digest, Header>) -> Result<&'a Header> {
    let id = &child.parent[side];
    let parent = held.get(id).context("a header is missing")?;
    ensure!(parent.id()? == *id, "a header is stored under the wrong id");
    ensure!(
        parent.layer + 1 == child.layer,
        "a parent is not one layer below its child"
    );
    ensure!(
        parent.strand[side] == child.strand[side],
        "a parent is on another strand"
    );
    Ok(parent)
}

#[cfg(test)]
mod tests;
