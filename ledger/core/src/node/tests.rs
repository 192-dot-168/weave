#![allow(clippy::unwrap_used)]

use super::*;
use crate::block::{AUTHORITY_DEPTH, Authority, make};
use crate::crypto::signature::{Key, Signature};
use crate::payment::{ANY_CROSSING, Coin, Output, Payment, Signed};
use p3_field::PrimeCharacteristicRing;
use std::cell::RefCell;
use std::sync::{LazyLock, Mutex};

const LAYERS: u64 = 9;

// Shared, since making it is slow. The lock also keeps tests from reusing leaves.
static AUTHORITY: LazyLock<Mutex<Authority>> =
    LazyLock::new(|| Mutex::new(Key::new([F::from_u32(1); 8])));
static HONEST: LazyLock<Run> = LazyLock::new(|| simulate(|_, _, _| {}));

fn sign(header: &Header) -> Signature<AUTHORITY_DEPTH> {
    AUTHORITY
        .lock()
        .unwrap()
        .sign(&header.id().unwrap())
        .unwrap()
}

fn opening_coin(side: Side, strand: u32) -> Coin {
    Coin {
        id: [F::from_u32(100 * side as u32 + strand); 8],
        owner: Key::<3>::new([F::from_u32(2); 8]).address(),
        amount: 100,
    }
}

struct Run {
    genesis: Genesis,
    opening: Pair<[Strand; P as usize]>,
    /// Layer `t` is `rings[t - 1]`, each by left strand.
    rings: Vec<Vec<Block>>,
    /// The coin that crossed to right strand 1 was spent there, making this one.
    spent_on: Digest,
}

/// The honest network. `tamper` may change any block and its strands before others build on it.
fn simulate(tamper: impl Fn(u64, u32, (&mut Block, &mut Pair<Strand>))) -> Run {
    let opening =
        Pair(Side::BOTH.map(|s| [0, 1, 2].map(|n| Strand::new(&[opening_coin(s, n)]).unwrap())));
    let authority = AUTHORITY.lock().unwrap().address();
    let genesis = Genesis::new(authority, &opening);
    let chain = genesis.chain().unwrap();

    // Left 0 pays across to right 1 at layer 1, and the receiver spends it at layer 2.
    let mut alice = Key::<3>::new([F::from_u32(2); 8]);
    let mut bob = Key::<3>::new([F::from_u32(3); 8]);
    let pay = |key: &mut Key, side, strand, crossing, input, owner| {
        let payment = Payment {
            side,
            strand,
            crossing,
            expiry: LAYERS,
            fee: 1,
            inputs: vec![input],
            outputs: vec![Output {
                owner,
                amount: if side == Side::Left { 99 } else { 98 },
                crosses: crossing != ANY_CROSSING,
            }],
        };
        let id = payment.id(&chain).unwrap();
        let signatures = vec![key.sign(&id).unwrap()];
        let signed = Signed {
            payment,
            signatures,
        };
        (signed, Payment::coin_id(&id, 0))
    };
    let input = opening_coin(Side::Left, 0).id;
    let to = bob.address();
    let (first, crossed) = pay(&mut alice, Side::Left, 0, 1, input, to);
    let to = alice.address();
    let (second, spent_on) = pay(&mut bob, Side::Right, 1, ANY_CROSSING, crossed, to);

    let mut strands = opening.clone();
    let mut below = genesis.ring.to_vec();
    let mut rings = Vec::new();
    for layer in 1..=LAYERS {
        let mut ring = Vec::new();
        for l in 0..P {
            let r = LATTICE.partner(layer, l);
            let right = LATTICE.partner(layer - 1, r);
            let parents = Pair([&below[l as usize], &below[right as usize]]);
            let mut pair = Pair([
                strands[Side::Left][l as usize].clone(),
                strands[Side::Right][r as usize].clone(),
            ]);
            let mut payments = Pair::<Vec<Signed>>::default();
            if (layer, l) == (1, 0) {
                payments[Side::Left] = vec![first.clone()];
            }
            if (layer, r) == (2, 1) {
                payments[Side::Right] = vec![second.clone()];
            }
            let (mut block, _) = make(
                chain,
                &mut AUTHORITY.lock().unwrap(),
                parents,
                &mut pair,
                payments,
            )
            .unwrap();
            tamper(layer, l, (&mut block, &mut pair));
            block.signature = sign(&block.header);
            let [left, right] = pair.0;
            strands[Side::Left][l as usize] = left;
            strands[Side::Right][r as usize] = right;
            ring.push(block);
        }
        below = ring.iter().map(|b| b.header).collect();
        rings.push(ring);
    }
    Run {
        genesis,
        opening,
        rings,
        spent_on,
    }
}

impl Run {
    fn node(&self, l: u32, r: u32) -> Node {
        let states = Pair([
            self.opening[Side::Left][l as usize].clone(),
            self.opening[Side::Right][r as usize].clone(),
        ]);
        Node::new(&self.genesis, Pair([l, r]), states).unwrap()
    }

    fn block(&self, layer: u64, l: u32) -> &Block {
        &self.rings[layer as usize - 1][l as usize]
    }

    /// Gives the node its blocks in order, proving at once the strands `proves` allows.
    /// Stops at the first rejected block, returning its layer and the error.
    fn feed(
        &self,
        node: &mut Node,
        proves: impl Fn(Side, u32) -> bool,
    ) -> Result<(), (u64, String)> {
        let fake = Fake::default();
        for block in self.rings.iter().flatten() {
            let header = &block.header;
            if Side::BOTH
                .iter()
                .all(|&s| header.strand[s] != node.strand[s])
            {
                continue;
            }
            node.receive(block)
                .map_err(|e| (header.layer, e.to_string()))?;
            for (side, strand, _) in node.unproved() {
                if proves(side, strand) {
                    node.accept(&fake, side, strand, &true).unwrap();
                }
            }
        }
        Ok(())
    }
}

type Seen = (Vec<F>, Vec<F>, u64);

/// A history is whether it is sound. Records what it was asked to check.
#[derive(Default)]
struct Fake(RefCell<Vec<Seen>>);

impl HistoryVerifier for Fake {
    type History = bool;

    fn verify(&self, history: &bool, from: &[F], to: &[F], blocks: u64) -> Result<()> {
        ensure!(*history, "bad proof");
        self.0
            .borrow_mut()
            .push((from.to_vec(), to.to_vec(), blocks));
        Ok(())
    }
}

type Snapshot = (
    [(Digest, u64); 2],
    [Header; 2],
    Vec<(Side, u32, u64)>,
    usize,
);

fn snapshot(node: &Node) -> Snapshot {
    let strands = Side::BOTH.map(|s| (node.strand(s).root(), node.strand(s).total()));
    let tips = Side::BOTH.map(|s| *node.tip(s));
    (strands, tips, node.unproved(), node.headers.len())
}

/// Pins the byte formats: any change to a hash, a layout or a rule changes this.
#[test]
fn the_formats_have_not_changed() {
    let ids: Vec<String> = (0..P)
        .map(|l| crate::crypto::field::short(&HONEST.block(LAYERS, l).header.id().unwrap()))
        .collect();
    assert_eq!(ids, ["4ff14f3f", "15b7afe3", "55a93b67"]);
}

#[test]
fn every_node_accepts_an_honest_run() {
    let run = &*HONEST;
    for l in 0..P {
        for r in 0..P {
            let mut node = run.node(l, r);
            run.feed(&mut node, |_, _| true).unwrap();
            assert_eq!(node.tip(Side::Left).layer, LAYERS);
            assert_eq!(node.tip(Side::Right).layer, LAYERS);
            assert!(node.unproved().is_empty());
            if r == 1 {
                let coin = node.strand(Side::Right).coin(&run.spent_on);
                assert_eq!(coin.unwrap().amount, 98);
            }
        }
    }
}

#[test]
fn unseen_minting_fails_the_supply_check() {
    // Block (2, 2) at layer 1 is on neither of node (0, 0)'s strands.
    let run = simulate(|layer, l, (block, strands)| {
        if (layer, l) == (1, 2) {
            strands[Side::Left].receive(&[], 5).unwrap();
            block.header.total[Side::Left] += 5;
        }
    });
    let (layer, error) = run.feed(&mut run.node(0, 0), |_, _| true).unwrap_err();
    assert_eq!(layer, 3);
    assert!(error.contains("wrong supply: +5"), "{error}");
}

#[test]
fn unseen_theft_balances_but_has_no_proof() {
    let run = simulate(|layer, l, (block, strands)| {
        if (layer, l) == (1, 2) {
            let pot = strands[Side::Left].pot();
            let mut robbed = Strand::new(&[]).unwrap();
            robbed.receive(&[], pot).unwrap();
            strands[Side::Left] = robbed;
            strands[Side::Right].receive(&[], 100).unwrap();
            for s in Side::BOTH {
                block.header.root[s] = strands[s].root();
                block.header.total[s] = strands[s].total();
            }
        }
    });
    // No proof exists for the robbed strand, left 2.
    let mut node = run.node(0, 0);
    let (layer, error) = run
        .feed(&mut node, |side, strand| (side, strand) != (Side::Left, 2))
        .unwrap_err();
    // It first crossed right 0 at layer 2. The supply checks at 3 passed.
    assert_eq!(layer, 5);
    assert!(error.contains("overdue"), "{error}");
    assert_eq!(node.unproved(), [(Side::Left, 2, 2)]);
}

#[test]
fn bad_blocks_change_nothing() {
    let run = &*HONEST;
    let mut node = run.node(0, 0);
    let good = run.block(1, 0);
    let before = snapshot(&node);
    let rejected = |node: &mut Node, block: &Block, why: &str| {
        let error = node.receive(block).unwrap_err().to_string();
        assert!(error.contains(why), "{error}");
        assert_eq!(snapshot(node), before);
    };

    let mut bad = good.clone();
    bad.signature.chains[0][0] += F::ONE;
    rejected(&mut node, &bad, "authority");

    let mut bad = good.clone();
    bad.payments[Side::Left][0].payment.outputs[0].amount += 1;
    rejected(&mut node, &bad, "body");

    let mut bad = good.clone();
    bad.sent[Side::Left][0].amount += 1;
    rejected(&mut node, &bad, "sent coins");

    let mut bad = good.clone();
    bad.header.total[Side::Left] += 1;
    bad.signature = sign(&bad.header);
    rejected(&mut node, &bad, "strand does not match");

    rejected(&mut node, run.block(4, 0), "tip");
    rejected(&mut node, run.block(1, 2), "not on a strand");
    node.receive(good).unwrap();
}

#[test]
fn a_proof_carries_on_from_the_last_proved_crossing() {
    let run = &*HONEST;
    let chain = run.genesis.chain().unwrap();
    let fake = Fake::default();
    let mut node = run.node(0, 0);
    // Right 1 starts on the genesis block of left 2.
    let mut from = run.genesis.ring[2].state(Side::Right, &chain).unwrap();
    let mut since = 0;
    for layer in 1..=4 {
        // Left 0 crosses right `layer % 3`, and right 0 is crossed by left `layer % 3`.
        let l = layer as u32 % P;
        node.receive(run.block(layer, 0)).unwrap();
        if l != 0 {
            node.receive(run.block(layer, l)).unwrap();
        }
        if l == 1 {
            // Crossings with right 1, at layers 1 and 4.
            let header = run.block(layer, 0).header;
            assert!(node.accept(&fake, Side::Right, 1, &false).is_err());
            assert!(node.unproved().contains(&(Side::Right, 1, layer)));
            node.accept(&fake, Side::Right, 1, &true).unwrap();
            let to = header.state(Side::Right, &chain).unwrap();
            assert_eq!(
                fake.0.borrow().last(),
                Some(&(from, to.clone(), layer - since))
            );
            (from, since) = (to, layer);
            assert!(node.accept(&fake, Side::Right, 1, &true).is_err());
        }
        for (side, strand, _) in node.unproved() {
            node.accept(&fake, side, strand, &true).unwrap();
        }
    }
}

#[test]
fn opening_states_must_match_the_genesis() {
    let run = &*HONEST;
    let states = Pair([
        run.opening[Side::Left][1].clone(),
        run.opening[Side::Right][0].clone(),
    ]);
    assert!(Node::new(&run.genesis, Pair([0, 0]), states).is_err());
}
