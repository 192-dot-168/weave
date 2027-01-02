//! One payment inside the circuit. Mirrors `Strand::pay` in `weave_ledger::strand`.

use super::gadget::{Quad, Wire, Wires};
use super::signature::{signer, steps_to_walk};
use super::witness::sum;
use super::{Block, Coins, G, coin_leaf, replace_if};
use anyhow::Result;
use p3_field::{Field, PrimeCharacteristicRing};
use weave_ledger::F;
use weave_ledger::crypto::field::Domain;
use weave_ledger::payment::{ANY_CROSSING, MAX_INPUTS, MAX_OUTPUTS};

/// What the payment says. The prover may claim anything here, so the steps below pin it down:
/// the id binds all of it, and the owners signed the id.
struct Terms {
    expiry: Wire,
    fee: Wire,
    inputs: Vec<Input>,
    outputs: Vec<Output>,
    id: Wires,
}

struct Input {
    used: Wire,
    coin: Wires,
    owner: Wires,
    amount: Wire,
}

/// Unused if it neither stays nor crosses.
struct Output {
    stays: Wire,
    crosses: Wire,
    owner: Wires,
    amount: Wire,
}

/// Payment number `p` of the block. An unused one spends nothing, makes nothing and has no fee.
pub fn payment(g: &mut G, block: &Block, coins: &mut Coins, p: usize) -> Result<()> {
    let terms = terms(g, block, p)?;
    not_expired(g, block, &terms, p);
    let spent = spend(g, &terms, coins, p)?;
    let made = create(g, &terms, coins, p)?;

    // inputs = outputs + fee
    let rest = g.b.sub(spent, made);
    let rest = g.b.sub(rest, terms.fee);
    g.cancels(rest, move |w| w.payments[p].balance());
    Ok(())
}

/// Lays the payment out as `SPEC.md` does and hashes it.
fn terms(g: &mut G, block: &Block, p: usize) -> Result<Terms> {
    let zero = g.zero();
    let any = g.bit(move |w| w.payments[p].any_crossing);
    let any_strand = g.b.define_const(Quad::from_u32(ANY_CROSSING));
    let crossing = g.b.select(any, any_strand, block.crossing);
    // [side, strand, crossing, 0]: the payment is only good on this strand at this crossing.
    let place = g.at(block.strand, 1, block.side);
    let place = g.at(crossing, 2, place);
    let expiry = g.integer(move |w| w.payments[p].expiry);
    let fee = g.integer(move |w| w.payments[p].fee);
    let mut said = vec![block.chain[0], block.chain[1], place, expiry, fee, zero];

    let mut inputs = Vec::new();
    for i in 0..MAX_INPUTS {
        let input = Input {
            used: g.bit(move |w| w.payments[p].inputs[i].used),
            coin: g.digest(move |w| w.payments[p].inputs[i].coin.id),
            owner: g.digest(move |w| w.payments[p].inputs[i].coin.owner),
            amount: g.integer(move |w| w.payments[p].inputs[i].coin.amount),
        };
        said.extend(g.choose(input.used, input.coin, [zero, zero]));
        inputs.push(input);
    }
    let mut outputs = Vec::new();
    for i in 0..MAX_OUTPUTS {
        let output = output(g, any, p, i);
        // The last of the four places holds the kind: 0 unused, 1 stays, 2 crosses.
        let two = g.b.define_const(Quad::TWO);
        let kind = g.b.mul_add(output.crosses, two, output.stays);
        let amount_and_kind = g.at(kind, 3, output.amount);
        said.extend([output.owner[0], output.owner[1], amount_and_kind]);
        outputs.push(output);
    }
    Ok(Terms {
        expiry,
        fee,
        inputs,
        outputs,
        id: g.hash(Domain::Payment, &said)?,
    })
}

fn output(g: &mut G, any_crossing: Wire, p: usize, i: usize) -> Output {
    let stays = g.bit(move |w| w.payments[p].outputs[i].stays);
    let crosses = g.bit(move |w| w.payments[p].outputs[i].crosses);
    let owner = g.digest(move |w| w.payments[p].outputs[i].owner);
    let (amount, amount_bits) = g.integer_and_bits(move |w| w.payments[p].outputs[i].amount);

    // Not both.
    let used = g.b.add(stays, crosses);
    g.b.assert_bool(used);
    // Nothing crosses to a strand the payment doesn't name.
    let astray = g.b.mul(crosses, any_crossing);
    g.b.assert_zero(astray);
    // If used, the amount is above zero: the number of bits set has an inverse.
    let zero = g.zero();
    let one = g.b.define_const(Quad::ONE);
    let count = amount_bits.iter().fold(zero, |n, &bit| g.b.add(n, bit));
    let inverse = g.input(move |w| {
        let ones = w.payments[p].outputs[i].amount.count_ones();
        Quad::from(F::from_u32(ones).try_inverse().unwrap_or(F::ZERO))
    });
    let product = g.b.mul(count, inverse);
    let missing = g.b.sub(product, one);
    let wrong = g.b.mul(used, missing);
    g.b.assert_zero(wrong);

    Output {
        stays,
        crosses,
        owner,
        amount,
    }
}

/// `layer <= expiry`, shown by an integer `spare >= 0` with `layer + spare = expiry`.
fn not_expired(g: &mut G, block: &Block, terms: &Terms, p: usize) {
    let spare = g.integer(move |w| w.payments[p].expiry.saturating_sub(w.new.layer));
    let rest = g.b.sub(terms.expiry, block.layer);
    let rest = g.b.sub(rest, spare);
    g.cancels(rest, move |w| {
        let expiry = w.payments[p].expiry;
        let spare = expiry.saturating_sub(w.new.layer);
        sum(&[(1, expiry), (-1, w.new.layer), (-1, spare)])
    });
}

/// Each coin spent was on the strand, and its owner signed. Returns what they add up to.
fn spend(g: &mut G, terms: &Terms, coins: &mut Coins, p: usize) -> Result<Wire> {
    let empty = [g.zero(); 2];
    let walk = steps_to_walk(g, terms.id)?;
    let mut spent = g.zero();
    for (i, input) in terms.inputs.iter().enumerate() {
        let leaf = coin_leaf(g, input.coin, input.owner, input.amount)?;
        coins.root = replace_if(g, input.used, coins.root, (leaf, empty), move |w| {
            &w.payments[p].inputs[i].path
        })?;
        let signer = signer(g, &walk, move |w| &w.payments[p].inputs[i].signature)?;
        g.equal_if(input.used, signer, input.owner);
        spent = g.b.mul_add(input.used, input.amount, spent);
    }
    Ok(spent)
}

/// Adds the coins that stay, and lists those that cross. Returns what they add up to.
fn create(g: &mut G, terms: &Terms, coins: &mut Coins, p: usize) -> Result<Wire> {
    let empty = [g.zero(); 2];
    let mut made = g.zero();
    for (i, output) in terms.outputs.iter().enumerate() {
        let index = g.b.define_const(Quad::from_usize(i));
        let coin = g.hash(Domain::CoinId, &[terms.id[0], terms.id[1], index])?;
        let leaf = coin_leaf(g, coin, output.owner, output.amount)?;
        coins.root = replace_if(g, output.stays, coins.root, (empty, leaf), move |w| {
            &w.payments[p].outputs[i].path
        })?;
        coins.sent = g.append_if(output.crosses, coins.sent, leaf)?;

        let kept = g.b.mul(output.stays, output.amount);
        let gone = g.b.mul(output.crosses, output.amount);
        coins.total = g.b.sub(coins.total, gone);
        made = g.b.add(made, kept);
        made = g.b.add(made, gone);
    }
    Ok(made)
}
