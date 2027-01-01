//! The helical cylinder lattice C_3 (inv 2).

use anyhow::{Result, ensure};
use borsh::{BorshDeserialize, BorshSerialize};

/// Ring width.
pub const P: u8 = 3;

/// A lattice vertex. Deserialised values are untrusted until [`Coord::validate`]d.
#[derive(BorshSerialize, BorshDeserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Coord {
    pub t: u64,
    pub l: u8,
    pub r: u8,
}

impl Coord {
    pub fn new(t: u64, l: u8, r: u8) -> Result<Self> {
        let coord = Self { t, l, r };
        coord.validate()?;
        Ok(coord)
    }

    /// l, r < P and l + r ≡ t (mod P).
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.l < P
                && self.r < P
                && u64::from(self.l + self.r) % u64::from(P) == self.t % u64::from(P),
            "invalid lattice coordinate"
        );
        Ok(())
    }

    /// p_L = (t-1, l-1, r), along `Right(r)`.
    pub fn p_l(&self) -> Option<Self> {
        Some(Self {
            t: self.t.checked_sub(1)?,
            l: (self.l % P + P - 1) % P,
            r: self.r,
        })
    }

    /// p_R = (t-1, l, r-1), along `Left(l)`.
    pub fn p_r(&self) -> Option<Self> {
        Some(Self {
            t: self.t.checked_sub(1)?,
            l: self.l,
            r: (self.r % P + P - 1) % P,
        })
    }
}

#[derive(
    BorshSerialize, BorshDeserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash,
)]
#[borsh(use_discriminant = false)]
pub enum Side {
    Left,
    Right,
}

#[derive(
    BorshSerialize, BorshDeserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash,
)]
pub struct Strand {
    pub side: Side,
    pub index: u8,
}
