//! A block header inside the circuit.

use super::gadget::{Gadget, Wire, Wires, quad};
use super::witness::Witness;
use anyhow::Result;
use weave_ledger::block::Header;
use weave_ledger::crypto::field::Domain;
use weave_ledger::{F, Side};

/// The header's 72 elements as 18 groups of 4, in the order of `SPEC.md`:
///
/// | Groups | Field |
/// |---|---|
/// | 0 | layer |
/// | 1 | strand numbers |
/// | 2 to 5 | parents, left then right |
/// | 6 to 9 | roots |
/// | 10, 11 | totals |
/// | 12 to 15 | coins sent |
/// | 16, 17 | body |
pub struct HeaderWires {
    groups: Vec<Wire>,
    pub id: Wires,
}

impl HeaderWires {
    pub fn new(g: &mut Gadget<Witness>, elements: fn(&Witness) -> &[F; 72]) -> Result<Self> {
        let groups: Vec<_> = (0..18)
            .map(|i| g.input(move |w| quad(std::array::from_fn(|j| elements(w)[4 * i + j]))))
            .collect();
        let id = g.hash(Domain::Header, &groups)?;
        Ok(Self { groups, id })
    }

    pub fn layer(&self) -> Wire {
        self.groups[0]
    }

    /// The left and right strand numbers, as two separate numbers below 2^24.
    pub fn strands(&self, g: &mut Gadget<Witness>, header: fn(&Witness) -> &Header) -> [Wire; 2] {
        let zero = g.zero();
        let left: [Wire; 24] = g.bits(move |w| u64::from(header(w).strand[Side::Left]));
        let right: [Wire; 24] = g.bits(move |w| u64::from(header(w).strand[Side::Right]));
        let both = g.weigh(zero, &left, 0);
        let both = g.weigh(both, &right, 1);
        g.same(both, self.groups[1]);
        [g.weigh(zero, &left, 0), g.weigh(zero, &right, 0)]
    }

    // For the rest, `side` is a wire: 0 picks the left strand's value, 1 the right's.

    pub fn parent(&self, g: &mut Gadget<Witness>, side: Wire) -> Wires {
        self.digest(g, side, 2)
    }

    pub fn root(&self, g: &mut Gadget<Witness>, side: Wire) -> Wires {
        self.digest(g, side, 6)
    }

    pub fn total(&self, g: &mut Gadget<Witness>, side: Wire) -> Wire {
        g.b.select(side, self.groups[11], self.groups[10])
    }

    pub fn sent(&self, g: &mut Gadget<Witness>, side: Wire) -> Wires {
        self.digest(g, side, 12)
    }

    fn digest(&self, g: &mut Gadget<Witness>, side: Wire, at: usize) -> Wires {
        let q = &self.groups;
        g.choose(side, [q[at + 2], q[at + 3]], [q[at], q[at + 1]])
    }
}
