//! Checking a signature inside the circuit. Mirrors `weave_ledger::crypto::signature`.

use super::gadget::{Gadget, Quad, Wire, Wires, quad};
use super::witness::Witness;
use anyhow::Result;
use p3_field::PrimeCharacteristicRing;
use weave_ledger::F;
use weave_ledger::crypto::field::Domain;
use weave_ledger::crypto::signature::{CHAINS, KEY_DEPTH, STEPS, Signature};

type G = Gadget<Witness>;

/// Reads the message as base-4 digits and their checksum, as a signature does.
/// For each chain, whether its digit is at most 0, 1 and 2: the steps the verifier must walk.
pub fn steps_to_walk(g: &mut G, message: Wires) -> Result<Vec<[Wire; STEPS]>> {
    let one = g.b.define_const(Quad::ONE);
    let mut pairs = Vec::with_capacity(CHAINS);
    for half in message {
        // 31 bits per element, each checked to be the canonical ones.
        let bits = g.b.decompose_to_bits::<F>(half, 124)?;
        let zero = g.zero();
        for element in bits.chunks(31) {
            for i in 0..16 {
                let high = element.get(2 * i + 1).copied().unwrap_or(zero);
                pairs.push((element[2 * i], high));
            }
        }
    }
    // The checksum: the sum of 3 - digit.
    let start = g.b.define_const(Quad::from_usize(STEPS * pairs.len()));
    let two = g.b.define_const(Quad::TWO);
    let mut rest = start;
    for &(low, high) in &pairs {
        rest = g.b.sub(rest, low);
        let double = g.b.mul(high, two);
        rest = g.b.sub(rest, double);
    }
    let bits = g.b.decompose_to_bits::<F>(rest, 10)?;
    pairs.extend(bits.chunks(2).map(|c| (c[0], c[1])));
    Ok(pairs
        .into_iter()
        .map(|(low, high)| {
            let at_most_1 = g.b.sub(one, high);
            let not_low = g.b.sub(one, low);
            let at_most_0 = g.b.mul(at_most_1, not_low);
            let both = g.b.mul(low, high);
            let at_most_2 = g.b.sub(one, both);
            [at_most_0, at_most_1, at_most_2]
        })
        .collect())
}

/// The address a signature is valid for.
pub fn signer(
    g: &mut G,
    walk: &[[Wire; STEPS]],
    signature: impl Fn(&Witness) -> &Signature + Clone + Send + Sync + 'static,
) -> Result<Wires> {
    let zero = g.zero();
    let s = signature.clone();
    let seed = g.input(move |w| quad(s(w).seed));
    let s = signature.clone();
    let leaf_bits: [Wire; KEY_DEPTH] = g.bits(move |w| u64::from(s(w).leaf));
    let leaf = g.weigh(zero, &leaf_bits, 0);
    let leaf_in_tweak = g.weigh(zero, &leaf_bits, 1);

    let mut key = vec![seed, leaf];
    for (c, active) in walk.iter().enumerate() {
        let s = signature.clone();
        let mut x = g.input(move |w| quad(s(w).chains[c]));
        for (step, &active) in active.iter().enumerate() {
            let place = g.constant([
                Domain::Chain.f(),
                F::ZERO,
                F::from_usize(c),
                F::from_usize(step),
            ]);
            let tweak = g.b.add(place, leaf_in_tweak);
            let next = g.compress([x, zero], [tweak, seed])?[0];
            x = g.b.select(active, next, x);
        }
        key.push(x);
    }
    let mut node = g.hash(Domain::OtsKey, &key)?;
    for (level, &right) in leaf_bits.iter().enumerate() {
        let s = signature.clone();
        let sibling = g.digest(move |w| s(w).path[level]);
        let (a, b) = g.order(right, node, sibling);
        node = g.hash(Domain::KeyNode, &[a[0], a[1], b[0], b[1]])?;
    }
    Ok(g.hash(Domain::Address, &[seed, node[0], node[1]])?)
}
