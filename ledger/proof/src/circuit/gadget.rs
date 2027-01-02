//! The small operations circuits are made of: bits, integers, hashes, choices.
//!
//! A wire carries a [`Quad`]: four field elements, which is half a digest or one integer. Plonky3
//! treats a quad as a single number (of an extension field). Adding works place by place.
//! Multiplying by a 0-or-1 wire, or by a constant that is 1 in one place and 0 elsewhere, does
//! what you would expect, and nothing here relies on any other multiplication.

use p3_circuit::ops::{
    Poseidon2Config, Poseidon2PermCall, generate_poseidon2_trace, generate_recompose_trace,
};
use p3_circuit::{
    Circuit, CircuitBuilder, CircuitBuilderError, ExprId, StatementExport, StatementSchema,
};
use p3_field::extension::BinomialExtensionField;
use p3_field::{BasedVectorSpace, PrimeCharacteristicRing};
use p3_koala_bear::default_koalabear_poseidon2_16;
use p3_poseidon2_circuit_air::KoalaBearD4Width16;
use weave_ledger::F;
use weave_ledger::crypto::field::{Digest, Domain};

/// Four field elements. The circuit computes on these.
pub type Quad = BinomialExtensionField<F, 4>;
pub type Wire = ExprId;
/// A digest is two quads.
pub type Wires = [Wire; 2];
type Result<T> = std::result::Result<T, CircuitBuilderError>;

pub fn quad(x: [F; 4]) -> Quad {
    Quad::from_basis_coefficients_fn(|i| x[i])
}

pub fn quads(d: &Digest) -> [Quad; 2] {
    std::array::from_fn(|i| quad(std::array::from_fn(|j| d[4 * i + j])))
}

/// `1` at place `i` of a quad.
fn unit(i: usize) -> Quad {
    Quad::from_basis_coefficients_fn(|j| F::from_bool(i == j))
}

type Fill<W> = Box<dyn Fn(&W) -> Quad + Send + Sync>;

/// Builds a circuit whose every input comes with the rule that computes it from a witness `W`.
pub struct Gadget<W> {
    pub b: CircuitBuilder<Quad>,
    fills: Vec<Fill<W>>,
}

/// A finished circuit.
pub struct Built<W> {
    pub circuit: Circuit<Quad>,
    pub schema: StatementSchema,
    fills: Vec<Fill<W>>,
}

impl<W> Built<W> {
    pub fn inputs(&self, witness: &W) -> Vec<Quad> {
        self.fills.iter().map(|f| f(witness)).collect()
    }
}

impl<W> Default for Gadget<W> {
    fn default() -> Self {
        let mut b = CircuitBuilder::new();
        b.enable_poseidon2_perm::<KoalaBearD4Width16, _>(
            generate_poseidon2_trace::<Quad, KoalaBearD4Width16>,
            default_koalabear_poseidon2_16(),
        );
        b.enable_recompose::<F>(generate_recompose_trace::<F, Quad>);
        Self {
            b,
            fills: Vec::new(),
        }
    }
}

impl<W> Gadget<W> {
    /// Finishes the circuit. `statement` is what the verifier gets to see.
    pub fn build(mut self, statement: &[StatementExport]) -> Result<Built<W>> {
        let schema = self.b.set_statement_exports::<F>(statement)?;
        Ok(Built {
            circuit: self.b.build()?,
            schema,
            fills: self.fills,
        })
    }

    /// An input the prover may choose freely. Nothing is known about it until it is constrained.
    pub fn input(&mut self, fill: impl Fn(&W) -> Quad + Send + Sync + 'static) -> Wire {
        self.fills.push(Box::new(fill));
        self.b.public_input()
    }

    pub fn digest(&mut self, fill: impl Fn(&W) -> Digest + Clone + Send + Sync + 'static) -> Wires {
        std::array::from_fn(|i| {
            let fill = fill.clone();
            self.input(move |w| quads(&fill(w))[i])
        })
    }

    /// An input that is 0 or 1.
    pub fn bit(&mut self, fill: impl Fn(&W) -> bool + Send + Sync + 'static) -> Wire {
        let x = self.input(move |w| Quad::from_bool(fill(w)));
        self.b.assert_bool(x);
        x
    }

    pub fn bits<const N: usize>(
        &mut self,
        fill: impl Fn(&W) -> u64 + Clone + Send + Sync + 'static,
    ) -> [Wire; N] {
        std::array::from_fn(|i| {
            let fill = fill.clone();
            self.bit(move |w| fill(w) >> i & 1 == 1)
        })
    }

    pub fn constant(&mut self, x: [F; 4]) -> Wire {
        self.b.define_const(quad(x))
    }

    pub fn zero(&mut self) -> Wire {
        self.b.define_const(Quad::ZERO)
    }

    /// `sum of bits[i] * 2^i`, at place `place` of a quad, added to `start`.
    pub fn weigh(&mut self, start: Wire, bits: &[Wire], place: usize) -> Wire {
        bits.iter().enumerate().fold(start, |acc, (i, &bit)| {
            let weight = self.b.define_const(unit(place) * F::from_u32(1 << i));
            self.b.mul_add(bit, weight, acc)
        })
    }

    /// An integer below 2^60, as its three limbs and a zero.
    pub fn integer(&mut self, fill: impl Fn(&W) -> u64 + Clone + Send + Sync + 'static) -> Wire {
        self.integer_and_bits(fill).0
    }

    pub fn integer_and_bits(
        &mut self,
        fill: impl Fn(&W) -> u64 + Clone + Send + Sync + 'static,
    ) -> (Wire, [Wire; 60]) {
        let bits = self.bits(fill);
        let zero = self.zero();
        let sum = bits
            .chunks(20)
            .enumerate()
            .fold(zero, |acc, (i, limb)| self.weigh(acc, limb, i));
        (sum, bits)
    }

    /// Requires that the integers added into `sum` (each with a sign) come to zero.
    ///
    /// Limbs are added separately, so zero may look like `[2^20, -1, 0]`: a carry has to move
    /// between them. `fill` gives the sum limb by limb, to work the carries out. Holds for fewer
    /// than 64 terms.
    pub fn cancels(
        &mut self,
        sum: Wire,
        fill: impl Fn(&W) -> [i64; 3] + Clone + Send + Sync + 'static,
    ) {
        // sum[0] = c0 * 2^20, sum[1] + c0 = c1 * 2^20, sum[2] + c1 = 0.
        let mut rest = sum;
        for i in 0..2 {
            let fill = fill.clone();
            let bits: [Wire; 7] = self.bits(move |w| {
                let v = fill(w);
                let c0 = v[0] >> 20;
                let c = if i == 0 { c0 } else { (v[1] + c0) >> 20 };
                // Out of range only for a sum that does not cancel; the circuit then rejects it.
                (c + 64) as u64
            });
            let offset = self.constant([-F::from_u32(64), F::ZERO, F::ZERO, F::ZERO]);
            let carry = self.weigh(offset, &bits, 0);
            let weight = self
                .b
                .define_const(unit(i) * F::from_u32(1 << 20) - unit(i + 1));
            let part = self.b.mul(carry, weight);
            rest = self.b.sub(rest, part);
        }
        self.b.assert_zero(rest);
    }

    /// `start` with `x` added at place `place`. `x` must be a plain number, zero in places 1 to 3.
    pub fn at(&mut self, x: Wire, place: usize, start: Wire) -> Wire {
        let unit = self.b.define_const(unit(place));
        self.b.mul_add(x, unit, start)
    }

    pub fn same(&mut self, a: Wire, b: Wire) {
        let diff = self.b.sub(a, b);
        self.b.assert_zero(diff);
    }

    /// `if flag { a == b }`
    pub fn equal_if(&mut self, flag: Wire, a: Wires, b: Wires) {
        for i in 0..2 {
            let diff = self.b.sub(a[i], b[i]);
            let gated = self.b.mul(flag, diff);
            self.b.assert_zero(gated);
        }
    }

    pub fn equal(&mut self, a: Wires, b: Wires) {
        for i in 0..2 {
            self.same(a[i], b[i]);
        }
    }

    /// `if flag { yes } else { no }`
    pub fn choose(&mut self, flag: Wire, yes: Wires, no: Wires) -> Wires {
        std::array::from_fn(|i| self.b.select(flag, yes[i], no[i]))
    }

    /// The ledger's compression function.
    ///
    /// All four inputs are given on a fresh row of the degree-4 table, which checks each of them
    /// against its wire. The degree-1 table would leave `b` unchecked.
    pub fn compress(&mut self, a: Wires, b: Wires) -> Result<Wires> {
        let (_, out) = self.b.add_poseidon2_perm(&Poseidon2PermCall {
            config: Poseidon2Config::KOALA_BEAR_D4_W16,
            new_start: true,
            inputs: vec![Some(a[0]), Some(a[1]), Some(b[0]), Some(b[1])],
            out_ctl: vec![true; 2],
            ..Default::default()
        })?;
        let mut sum = a;
        for (x, y) in sum.iter_mut().zip(out) {
            *x = self.b.add(*x, y.ok_or(CircuitBuilderError::MissingOutput)?);
        }
        Ok(sum)
    }

    /// `hash(domain, data)`, where `data` is whole quads.
    pub fn hash(&mut self, domain: Domain, data: &[Wire]) -> Result<Wires> {
        let zero = self.zero();
        let start = self.constant([domain.f(), F::from_usize(4 * data.len()), F::ZERO, F::ZERO]);
        data.chunks(2).try_fold([start, zero], |h, block| {
            self.compress(h, [block[0], block.get(1).copied().unwrap_or(zero)])
        })
    }

    /// The digest of no sent coins: where `sent_digest` starts.
    pub fn empty_list(&mut self) -> Wires {
        let start = self.constant([Domain::List.f(), F::ZERO, F::ZERO, F::ZERO]);
        [start, self.zero()]
    }

    /// `if flag`, the list with one more coin.
    pub fn append_if(&mut self, flag: Wire, list: Wires, leaf: Wires) -> Result<Wires> {
        let longer = self.compress(list, leaf)?;
        Ok(self.choose(flag, longer, list))
    }

    /// The root of a path. `slot` is the leaf's place, lowest bit first.
    pub fn root(&mut self, leaf: Wires, slot: &[Wire], siblings: &[Wires]) -> Result<Wires> {
        slot.iter()
            .zip(siblings)
            .try_fold(leaf, |node, (&right, &sibling)| {
                let (a, b) = self.order(right, node, sibling);
                self.compress(a, b)
            })
    }

    /// `(node, sibling)`, swapped if `right`.
    pub fn order(&mut self, right: Wire, node: Wires, sibling: Wires) -> (Wires, Wires) {
        let a = self.choose(right, sibling, node);
        let b = self.choose(right, node, sibling);
        (a, b)
    }
}
