//! What one strand's proof says about one block. Each step mirrors `weave_ledger::strand`.

use crate::gadget::{Built, Gadget, Quad, Wire, Wires, quad};
use crate::witness::{Witness, sum};
use anyhow::Result;
use p3_circuit::{StatementExport, StatementField, StatementSchema};
use p3_field::{Field, PrimeCharacteristicRing};
use weave_ledger::field::Domain;
use weave_ledger::sig::{CHAINS, KEY_DEPTH, STEPS, Signature};
use weave_ledger::strand::{ANY_CROSSING, MAX_INPUTS, MAX_OUTPUTS, MAX_PAYMENTS, MAX_SENT};
use weave_ledger::tree::{DEPTH, Path};
use weave_ledger::{F, REWARD, Side};

type G = Gadget<Witness>;

/// A state is `[side, strand, block id, chain]`: 18 elements.
pub fn state_schema() -> Result<StatementSchema> {
    let mut fields = vec![StatementField::Base; 2];
    fields.extend(vec![StatementField::Extension { degree: 4 }; 4]);
    Ok(StatementSchema::try_new(fields)?)
}

const ZERO: F = F::ZERO;
const ONE: F = F::ONE;

/// A header's quads, by field.
struct HeaderWires {
    quads: Vec<Wire>,
    id: Wires,
}

impl HeaderWires {
    fn new(g: &mut G, elements: fn(&Witness) -> &[F; 72]) -> Result<Self> {
        let quads: Vec<_> = (0..18)
            .map(|i| g.input(move |w| quad(std::array::from_fn(|j| elements(w)[4 * i + j]))))
            .collect();
        let id = g.hash(Domain::Header, &quads)?;
        Ok(Self { quads, id })
    }

    fn layer(&self) -> Wire {
        self.quads[0]
    }

    fn strands(&self) -> Wire {
        self.quads[1]
    }

    /// The digest of `right`'s side, where the left one starts at quad `at`.
    fn digest(&self, g: &mut G, right: Wire, at: usize) -> Wires {
        let q = &self.quads;
        g.choose(right, [q[at + 2], q[at + 3]], [q[at], q[at + 1]])
    }

    fn parent(&self, g: &mut G, right: Wire) -> Wires {
        self.digest(g, right, 2)
    }

    fn root(&self, g: &mut G, right: Wire) -> Wires {
        self.digest(g, right, 6)
    }

    fn total(&self, g: &mut G, right: Wire) -> Wire {
        g.b.select(right, self.quads[11], self.quads[10])
    }

    fn sent(&self, g: &mut G, right: Wire) -> Wires {
        self.digest(g, right, 12)
    }
}

/// What every payment in the block shares.
struct Context {
    one: Wire,
    /// 1 at places 1 and 2 of a quad.
    at_1: Wire,
    at_2: Wire,
    chain: Wires,
    side: Wire,
    strand: Wire,
    other: Wire,
    layer: Wire,
}

/// The strand's coins and crossing list as the block is worked through.
struct Running {
    root: Wires,
    list: Wires,
    /// old total - sent + received, limb by limb.
    total: Wire,
}

fn path_wires(
    g: &mut G,
    path: impl Fn(&Witness) -> &Path + Clone + Send + Sync + 'static,
) -> ([Wire; DEPTH], Vec<Wires>) {
    let p = path.clone();
    let slot = g.bits(move |w| u64::from(p(w).slot));
    let siblings = (0..DEPTH)
        .map(|h| {
            let p = path.clone();
            g.digest(move |w| p(w).siblings[h])
        })
        .collect();
    (slot, siblings)
}

/// If `flag`, the leaf at a slot changes from `before` to `after`, and the root with it.
fn replace_if(
    g: &mut G,
    flag: Wire,
    root: Wires,
    (before, after): (Wires, Wires),
    path: impl Fn(&Witness) -> &Path + Clone + Send + Sync + 'static,
) -> Result<Wires> {
    let (slot, siblings) = path_wires(g, path);
    let old = g.root(before, &slot, &siblings)?;
    g.equal_if(flag, old, root);
    let new = g.root(after, &slot, &siblings)?;
    Ok(g.choose(flag, new, root))
}

fn coin_leaf(g: &mut G, id: Wires, owner: Wires, amount: Wire) -> Result<Wires> {
    Ok(g.hash(Domain::Coin, &[id[0], id[1], owner[0], owner[1], amount])?)
}

/// For each chain, whether its digit is at most 0, 1 and 2: the steps the verifier must walk.
fn steps_to_walk(g: &mut G, message: Wires) -> Result<Vec<[Wire; STEPS]>> {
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
fn signer(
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
                ZERO,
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

fn payment(g: &mut G, cx: &Context, at: &mut Running, p: usize) -> Result<()> {
    let zero = g.zero();
    let empty = [zero, zero];

    // What the payment says, and its id.
    let any = g.bit(move |w| w.payments[p].any_crossing);
    let any_strand = g.b.define_const(Quad::from_u32(ANY_CROSSING));
    let crossing = g.b.select(any, any_strand, cx.other);
    let place = g.b.mul_add(cx.strand, cx.at_1, cx.side);
    let place = g.b.mul_add(crossing, cx.at_2, place);
    let expiry = g.integer(move |w| w.payments[p].expiry);
    let fee = g.integer(move |w| w.payments[p].fee);
    let mut said = vec![cx.chain[0], cx.chain[1], place, expiry, fee, zero];

    let mut inputs = Vec::with_capacity(MAX_INPUTS);
    for i in 0..MAX_INPUTS {
        let used = g.bit(move |w| w.payments[p].inputs[i].used);
        let id = g.digest(move |w| w.payments[p].inputs[i].coin.id);
        let owner = g.digest(move |w| w.payments[p].inputs[i].coin.owner);
        let amount = g.integer(move |w| w.payments[p].inputs[i].coin.amount);
        said.extend(g.choose(used, id, empty));
        inputs.push((used, id, owner, amount));
    }
    let mut outputs = Vec::with_capacity(MAX_OUTPUTS);
    for i in 0..MAX_OUTPUTS {
        let stays = g.bit(move |w| w.payments[p].outputs[i].stays);
        let crosses = g.bit(move |w| w.payments[p].outputs[i].crosses);
        let owner = g.digest(move |w| w.payments[p].outputs[i].owner);
        let (amount, amount_bits) = g.integer_and_bits(move |w| w.payments[p].outputs[i].amount);
        // Stays, crosses, or is unused; and nothing crosses to an unnamed strand.
        let used = g.b.add(stays, crosses);
        g.b.assert_bool(used);
        let astray = g.b.mul(crosses, any);
        g.b.assert_zero(astray);
        // An output that is used is worth something: some bit of its amount is set.
        let count = amount_bits.iter().fold(zero, |n, &bit| g.b.add(n, bit));
        let inverse = g.input(move |w| {
            let ones = w.payments[p].outputs[i].amount.count_ones();
            Quad::from(F::from_u32(ones).try_inverse().unwrap_or(ZERO))
        });
        let worth = g.b.mul(count, inverse);
        let missing = g.b.sub(worth, cx.one);
        let gated = g.b.mul(used, missing);
        g.b.assert_zero(gated);

        let one = g.constant([ZERO, ZERO, ZERO, ONE]);
        let two = g.constant([ZERO, ZERO, ZERO, F::TWO]);
        let kind = g.b.mul_add(stays, one, amount);
        let kind = g.b.mul_add(crosses, two, kind);
        said.extend([owner[0], owner[1], kind]);
        outputs.push((stays, crosses, owner, amount));
    }
    let id = g.hash(Domain::Payment, &said)?;

    // layer <= expiry
    let spare = g.integer(move |w| w.payments[p].expiry.saturating_sub(w.new.layer));
    let late = g.b.sub(expiry, cx.layer);
    let late = g.b.sub(late, spare);
    g.cancels(late, move |w| {
        let expiry = w.payments[p].expiry;
        sum(&[
            (1, expiry),
            (-1, w.new.layer),
            (-1, expiry.saturating_sub(w.new.layer)),
        ])
    });

    // Spend.
    let walk = steps_to_walk(g, id)?;
    let mut balance = g.b.sub(zero, fee);
    for (i, (used, coin, owner, amount)) in inputs.into_iter().enumerate() {
        let leaf = coin_leaf(g, coin, owner, amount)?;
        at.root = replace_if(g, used, at.root, (leaf, empty), move |w| {
            &w.payments[p].inputs[i].path
        })?;
        let signer = signer(g, &walk, move |w| &w.payments[p].inputs[i].signature)?;
        g.equal_if(used, signer, owner);
        balance = g.b.mul_add(used, amount, balance);
    }

    // Create.
    for (i, (stays, crosses, owner, amount)) in outputs.into_iter().enumerate() {
        let index = g.b.define_const(Quad::from_usize(i));
        let coin = g.hash(Domain::CoinId, &[id[0], id[1], index])?;
        let leaf = coin_leaf(g, coin, owner, amount)?;
        at.root = replace_if(g, stays, at.root, (empty, leaf), move |w| {
            &w.payments[p].outputs[i].path
        })?;
        let longer = g.compress(at.list, leaf)?;
        at.list = g.choose(crosses, longer, at.list);
        let gone = g.b.mul(crosses, amount);
        at.total = g.b.sub(at.total, gone);
        let kept = g.b.mul(stays, amount);
        balance = g.b.sub(balance, gone);
        balance = g.b.sub(balance, kept);
    }
    g.cancels(balance, move |w| w.payments[p].balance());
    Ok(())
}

/// Adds the coins on the other strand's crossing list, and returns that list's digest.
fn receive(g: &mut G, at: &mut Running) -> Result<Wires> {
    let zero = g.zero();
    let start = g.constant([Domain::List.f(), ZERO, ZERO, ZERO]);
    let mut list = [start, zero];
    for i in 0..MAX_SENT {
        let used = g.bit(move |w| w.received[i].used);
        let id = g.digest(move |w| w.received[i].coin.id);
        let owner = g.digest(move |w| w.received[i].coin.owner);
        let amount = g.integer(move |w| w.received[i].coin.amount);
        let leaf = coin_leaf(g, id, owner, amount)?;
        at.root = replace_if(g, used, at.root, ([zero, zero], leaf), move |w| {
            &w.received[i].path
        })?;
        let longer = g.compress(list, leaf)?;
        list = g.choose(used, longer, list);
        at.total = g.b.mul_add(used, amount, at.total);
    }
    Ok(list)
}

pub fn build() -> Result<Built<Witness>> {
    let mut g = G::default();
    let zero = g.zero();
    let one = g.b.define_const(Quad::ONE);

    let chain = g.digest(|w: &Witness| w.chain);
    let side = g.bit(|w| w.side == Side::Right);
    let old = HeaderWires::new(&mut g, |w| &w.old_elements)?;
    let new = HeaderWires::new(&mut g, |w| &w.new_elements)?;

    // Both blocks are on the same strand, one directly after the other.
    let left: [Wire; 24] = g.bits(|w| u64::from(w.new.strand[Side::Left]));
    let right: [Wire; 24] = g.bits(|w| u64::from(w.new.strand[Side::Right]));
    let strands = g.weigh(zero, &left, 0);
    let strands = g.weigh(strands, &right, 1);
    same(&mut g, strands, new.strands());
    let (left, right) = (g.weigh(zero, &left, 0), g.weigh(zero, &right, 0));
    let strand = g.b.select(side, right, left);
    let other = g.b.select(side, left, right);
    let old_left: [Wire; 24] = g.bits(|w| u64::from(w.old.strand[Side::Left]));
    let old_right: [Wire; 24] = g.bits(|w| u64::from(w.old.strand[Side::Right]));
    let old_strands = g.weigh(zero, &old_left, 0);
    let old_strands = g.weigh(old_strands, &old_right, 1);
    same(&mut g, old_strands, old.strands());
    let (old_left, old_right) = (g.weigh(zero, &old_left, 0), g.weigh(zero, &old_right, 0));
    let old_strand = g.b.select(side, old_right, old_left);
    same(&mut g, old_strand, strand);
    let parent = new.parent(&mut g, side);
    g.equal(parent, old.id);

    let layer = g.integer(|w| w.new.layer);
    same(&mut g, layer, new.layer());
    let gap = g.b.add(old.layer(), one);
    let gap = g.b.sub(gap, layer);
    g.cancels(gap, |w| sum(&[(1, w.old.layer), (1, 1), (-1, w.new.layer)]));

    // The block's rules, in order.
    let start = g.constant([Domain::List.f(), ZERO, ZERO, ZERO]);
    let mut at = Running {
        root: old.root(&mut g, side),
        list: [start, zero],
        total: old.total(&mut g, side),
    };
    let at_1 = g.constant([ZERO, ONE, ZERO, ZERO]);
    let at_2 = g.constant([ZERO, ZERO, ONE, ZERO]);
    let cx = Context {
        one,
        at_1,
        at_2,
        chain,
        side,
        strand,
        other,
        layer,
    };
    for p in 0..MAX_PAYMENTS {
        payment(&mut g, &cx, &mut at, p)?;
    }
    let sent = new.sent(&mut g, side);
    g.equal(at.list, sent);
    let arriving = receive(&mut g, &mut at)?;
    let not_side = g.b.sub(one, side);
    let sent = new.sent(&mut g, not_side);
    g.equal(arriving, sent);
    let root = new.root(&mut g, side);
    g.equal(at.root, root);

    let total = g.integer(|w| w.new.total[w.side]);
    let said = new.total(&mut g, side);
    same(&mut g, total, said);
    let reward = g.b.define_const(quad(weave_ledger::field::quad(REWARD)?));
    let sum = g.b.add(at.total, reward);
    let sum = g.b.sub(sum, total);
    g.cancels(sum, Witness::total_sum);

    // The statement.
    let mut statement = Vec::new();
    for id in [old.id, new.id] {
        statement.extend([side, strand].map(StatementExport::Base));
        statement.extend([id[0], id[1], chain[0], chain[1]].map(StatementExport::Extension));
    }
    statement.push(StatementExport::Base(one));
    Ok(g.build(&statement)?)
}

fn same(g: &mut G, a: Wire, b: Wire) {
    let diff = g.b.sub(a, b);
    g.b.assert_zero(diff);
}
