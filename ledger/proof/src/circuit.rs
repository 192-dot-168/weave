//! What a strand proof proves, as a circuit: "this strand moved from one block to the next, and
//! every rule in `weave_ledger::strand` was kept".
//!
//! A circuit is a fixed list of equations over "wires". The prover fills in the wires, and the
//! proof shows that all equations hold. Nothing can be skipped or looped over, which gives the
//! code its style:
//!
//! - Every block has room for 4 payments and 8 arriving coins. Unused room is switched off by a
//!   wire that is 0 or 1.
//! - "If" means computing both outcomes and choosing one.
//! - `g.input(..)`, `g.bit(..)`, `g.digest(..)` are values the prover picks freely. They mean
//!   nothing until something ties them down.
//!
//! Read [`build`] first. Then `circuit/payment.rs`, which has most of the rules.

pub mod gadget;
mod header;
mod payment;
mod signature;
pub mod witness;

use anyhow::Result;
use gadget::{Built, Gadget, Quad, Wire, Wires, quad};
use header::HeaderWires;
use p3_circuit::{StatementExport, StatementField, StatementSchema};
use p3_field::PrimeCharacteristicRing;
use weave_ledger::crypto::field::{self, Domain};
use weave_ledger::crypto::tree::{DEPTH, Path};
use weave_ledger::strand::{MAX_PAYMENTS, MAX_SENT};
use weave_ledger::{REWARD, Side};
use witness::{Witness, sum};

type G = Gadget<Witness>;

/// The block being proved, from this strand's point of view.
struct Block {
    chain: Wires,
    /// 0 for left, 1 for right.
    side: Wire,
    strand: Wire,
    /// The strand it crosses.
    crossing: Wire,
    layer: Wire,
}

/// The strand's coins, changed step by step as the block is worked through.
struct Coins {
    root: Wires,
    total: Wire,
    /// Digest of the coins sent across so far.
    sent: Wires,
}

pub fn build() -> Result<Built<Witness>> {
    let mut g = G::default();
    let old = HeaderWires::new(&mut g, |w| &w.old_elements)?;
    let new = HeaderWires::new(&mut g, |w| &w.new_elements)?;
    let block = next_on_strand(&mut g, &old, &new);

    let mut coins = Coins {
        root: old.root(&mut g, block.side),
        total: old.total(&mut g, block.side),
        sent: g.empty_list(),
    };
    for p in 0..MAX_PAYMENTS {
        payment::payment(&mut g, &block, &mut coins, p)?;
    }
    let received = receive(&mut g, &mut coins)?;
    matches_header(&mut g, &block, &coins, received, &new)?;

    let statement = statement(&mut g, &block, &old, &new);
    Ok(g.build(&statement)?)
}

/// What the verifier sees: `[state before, state after, 1]`, where the 1 counts blocks.
fn statement(
    g: &mut G,
    block: &Block,
    old: &HeaderWires,
    new: &HeaderWires,
) -> Vec<StatementExport> {
    let chain = block.chain;
    let mut statement = Vec::new();
    for id in [old.id, new.id] {
        statement.extend([block.side, block.strand].map(StatementExport::Base));
        statement.extend([id[0], id[1], chain[0], chain[1]].map(StatementExport::Extension));
    }
    let one = g.b.define_const(Quad::ONE);
    statement.push(StatementExport::Base(one));
    statement
}

/// The layout of one state, `[side, strand, block id, chain]`: 18 elements.
pub fn state_schema() -> Result<StatementSchema> {
    let mut fields = vec![StatementField::Base; 2];
    fields.extend(vec![StatementField::Extension { degree: 4 }; 4]);
    Ok(StatementSchema::try_new(fields)?)
}

/// `new` comes directly after `old` on the same strand.
fn next_on_strand(g: &mut G, old: &HeaderWires, new: &HeaderWires) -> Block {
    let chain = g.digest(|w| w.chain);
    let side = g.bit(|w| w.side == Side::Right);

    let [left, right] = new.strands(g, |w| &w.new);
    let strand = g.b.select(side, right, left);
    let crossing = g.b.select(side, left, right);
    let [left, right] = old.strands(g, |w| &w.old);
    let old_strand = g.b.select(side, right, left);
    g.same(old_strand, strand);

    let parent = new.parent(g, side);
    g.equal(parent, old.id);

    let layer = g.integer(|w| w.new.layer);
    g.same(layer, new.layer());
    let one = g.b.define_const(Quad::ONE);
    let rest = g.b.add(old.layer(), one);
    let rest = g.b.sub(rest, layer);
    g.cancels(rest, |w| {
        sum(&[(1, w.old.layer), (1, 1), (-1, w.new.layer)])
    });

    Block {
        chain,
        side,
        strand,
        crossing,
        layer,
    }
}

/// Adds the coins the other strand sent, and returns their digest.
fn receive(g: &mut G, coins: &mut Coins) -> Result<Wires> {
    let empty = [g.zero(); 2];
    let mut list = g.empty_list();
    for i in 0..MAX_SENT {
        let used = g.bit(move |w| w.received[i].used);
        let id = g.digest(move |w| w.received[i].coin.id);
        let owner = g.digest(move |w| w.received[i].coin.owner);
        let amount = g.integer(move |w| w.received[i].coin.amount);
        let leaf = coin_leaf(g, id, owner, amount)?;
        coins.root = replace_if(g, used, coins.root, (empty, leaf), move |w| {
            &w.received[i].path
        })?;
        coins.total = g.b.mul_add(used, amount, coins.total);
        list = g.append_if(used, list, leaf)?;
    }
    Ok(list)
}

/// The new header says exactly what the steps led to.
fn matches_header(
    g: &mut G,
    block: &Block,
    coins: &Coins,
    received: Wires,
    new: &HeaderWires,
) -> Result<()> {
    let root = new.root(g, block.side);
    g.equal(coins.root, root);
    let sent = new.sent(g, block.side);
    g.equal(coins.sent, sent);

    let one = g.b.define_const(Quad::ONE);
    let other_side = g.b.sub(one, block.side);
    let sent_to_us = new.sent(g, other_side);
    g.equal(received, sent_to_us);

    // old total - sent + received + reward = new total
    let total = g.integer(|w| w.new.total[w.side]);
    let stated = new.total(g, block.side);
    g.same(total, stated);
    let reward = g.b.define_const(quad(field::quad(REWARD)?));
    let rest = g.b.add(coins.total, reward);
    let rest = g.b.sub(rest, total);
    g.cancels(rest, Witness::total_sum);
    Ok(())
}

fn coin_leaf(g: &mut G, id: Wires, owner: Wires, amount: Wire) -> Result<Wires> {
    Ok(g.hash(Domain::Coin, &[id[0], id[1], owner[0], owner[1], amount])?)
}

/// If `flag`, one slot of the coin tree changes from `before` to `after`. Returns the new root.
/// Requires that the slot really held `before`.
fn replace_if(
    g: &mut G,
    flag: Wire,
    root: Wires,
    (before, after): (Wires, Wires),
    path: impl Fn(&Witness) -> &Path + Clone + Send + Sync + 'static,
) -> Result<Wires> {
    let p = path.clone();
    let slot: [Wire; DEPTH] = g.bits(move |w| u64::from(p(w).slot));
    let siblings: [Wires; DEPTH] = std::array::from_fn(|height| {
        let p = path.clone();
        g.digest(move |w| p(w).siblings[height])
    });
    let old = g.root(before, &slot, &siblings)?;
    g.equal_if(flag, old, root);
    let new = g.root(after, &slot, &siblings)?;
    Ok(g.choose(flag, new, root))
}
