//! The pinned genesis ring G_0 (inv 1).

use crate::hash::{Hash, domain_hash};
use crate::lattice::{Coord, P, Side, Strand};
use crate::state::{Pool, PublicKey, Utxo};
use anyhow::{Context, Result, ensure};
use borsh::{BorshDeserialize, BorshSerialize};

#[derive(BorshSerialize, BorshDeserialize, Clone, Debug, PartialEq, Eq)]
pub struct GenesisVertex {
    pub coord: Coord,
    /// Commitment to the pool of `Left(coord.l)`.
    pub left: Hash,
    /// Commitment to the pool of `Right(coord.r)`.
    pub right: Hash,
}

impl GenesisVertex {
    /// The vertex's block hash.
    pub fn hash(&self) -> Hash {
        domain_hash("genesis-vertex", self)
    }
}

#[derive(BorshSerialize, BorshDeserialize, Clone, Debug, PartialEq, Eq)]
pub struct GenesisHeader {
    /// The authority (inv 5).
    pub omni: PublicKey,
    /// Vertex i is (0, i, -i mod 3).
    pub vertices: [GenesisVertex; 3],
}

impl GenesisHeader {
    /// h_G0.
    pub fn commit(&self) -> Hash {
        domain_hash("genesis", self)
    }

    pub fn validate(&self) -> Result<()> {
        for (i, vertex) in (0..P).zip(&self.vertices) {
            let expected = Coord {
                t: 0,
                l: i,
                r: (P - i) % P,
            };
            ensure!(vertex.coord == expected, "bad genesis vertex coordinate");
        }
        Ok(())
    }

    /// The vertex at `coord`, which must be a layer-0 coordinate.
    pub fn vertex(&self, coord: &Coord) -> Result<&GenesisVertex> {
        self.vertices
            .iter()
            .find(|v| v.coord == *coord)
            .context("no genesis vertex at coordinate")
    }
}

/// The genesis header together with the full initial state.
#[derive(BorshSerialize, BorshDeserialize, Clone, Debug, PartialEq, Eq)]
pub struct Genesis {
    pub header: GenesisHeader,
    pub left: [Pool; 3],
    pub right: [Pool; 3],
}

impl Genesis {
    /// The id of `allocations[i]` is derived from (strand, i).
    /// Fails on a bad strand index, a zero amount or a total supply above `u64::MAX`.
    pub fn new(omni: PublicKey, allocations: Vec<(Strand, Utxo)>) -> Result<Self> {
        let mut left: [Pool; 3] = Default::default();
        let mut right: [Pool; 3] = Default::default();
        let mut supply = 0u64;
        for (index, (strand, utxo)) in (0u32..).zip(allocations) {
            ensure!(utxo.amount > 0, "zero genesis amount");
            supply = supply
                .checked_add(utxo.amount)
                .context("genesis supply overflow")?;
            let pools = match strand.side {
                Side::Left => &mut left,
                Side::Right => &mut right,
            };
            let pool = pools
                .get_mut(usize::from(strand.index))
                .context("bad genesis strand index")?;
            let id = domain_hash("genesis-utxo", &(strand, index));
            ensure!(pool.insert(id, utxo), "duplicate genesis id");
        }
        let vertices = std::array::from_fn(|i| {
            let l = i as u8;
            let r = (P - l) % P;
            let strand = |side, index| Strand { side, index };
            GenesisVertex {
                coord: Coord { t: 0, l, r },
                left: left[i].commit(strand(Side::Left, l)),
                right: right[usize::from(r)].commit(strand(Side::Right, r)),
            }
        });
        Ok(Self {
            header: GenesisHeader { omni, vertices },
            left,
            right,
        })
    }
}
