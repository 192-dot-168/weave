//! The lattice: `P` left strands and `P` right strands on a cylinder.
//!
//! A block sits at `(l, r, t)`: the crossing of left strand `l` and right strand `r` at layer `t`.
//! At every layer each left strand meets one right strand, by the rule `l + r = t (mod P)`.
//! So a given pair meets every `P` layers, which is called a turn.
//!
//! ```text
//!  layer 2:   (0,2)  (1,1)  (2,0)
//!  layer 1:   (0,1)  (1,0)  (2,2)
//!  layer 0:   (0,0)  (1,2)  (2,1)      the genesis ring
//! ```
//!
//! **Assumed, not checked here:** consensus allows only one block at each `(l, r, t)`. In this MVP
//! that means the authority never signs two.

use std::ops::{Index, IndexMut};

/// The cylinder's width in this MVP.
pub const P: u32 = 3;
pub const LATTICE: Lattice = Lattice { width: P };

/// The two ways a strand can run around the cylinder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Side {
    Left = 0,
    Right = 1,
}

impl Side {
    pub const BOTH: [Self; 2] = [Self::Left, Self::Right];

    pub fn other(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

/// One value for the left strand and one for the right. Read it with `pair[Side::Left]`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pair<T>(pub [T; 2]);

impl<T> Index<Side> for Pair<T> {
    type Output = T;
    fn index(&self, side: Side) -> &T {
        &self.0[side as usize]
    }
}

impl<T> IndexMut<Side> for Pair<T> {
    fn index_mut(&mut self, side: Side) -> &mut T {
        &mut self.0[side as usize]
    }
}

/// The lattice's shape. The width is a field only so that tests can try others.
#[derive(Clone, Copy, Debug)]
pub struct Lattice {
    pub width: u32,
}

impl Lattice {
    /// The strand of the other side that `strand` meets at this layer.
    /// `l + r = t` reads the same both ways, so `strand` may be on either side.
    pub fn partner(&self, layer: u64, strand: u32) -> u32 {
        let width = u64::from(self.width);
        ((layer % width + width - u64::from(strand)) % width) as u32
    }

    /// Whether left strand `l` and right strand `r` meet at this layer.
    pub fn cross(&self, layer: u64, l: u32, r: u32) -> bool {
        l < self.width && r < self.width && r == self.partner(layer, l)
    }
}
