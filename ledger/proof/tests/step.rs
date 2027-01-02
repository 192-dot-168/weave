//! One strand's claim about one block, on real blocks.

#![allow(clippy::unwrap_used)]

use p3_field::PrimeCharacteristicRing;
use std::sync::LazyLock;
use std::time::Instant;
use weave_ledger::block::{Authority, Genesis, make};
use weave_ledger::crypto::field::Digest;
use weave_ledger::crypto::signature::Key;
use weave_ledger::payment::{ANY_CROSSING, Coin, Output, Payment, Signed};
use weave_ledger::strand::Strand;
use weave_ledger::{F, Pair, Side};
use weave_proof::circuit::witness::Witness;
use weave_proof::plonky::Security;
use weave_proof::prover::Prover;

static PROVER: LazyLock<Prover> = LazyLock::new(|| Prover::new(Security::TOY).unwrap());

fn digest(n: u32) -> Digest {
    std::array::from_fn(|i| F::from_u32(1000 * n + i as u32 + 1))
}

/// Both strands' witnesses for a block with change, a fee, a two-coin payment and crossings both ways.
fn busy() -> Pair<Witness> {
    let mut keys: Vec<Key> = (0..4).map(|i| Key::new(digest(100 + i))).collect();
    let coin = |n: u32, key: &Key, amount| Coin {
        id: digest(n),
        owner: key.address(),
        amount,
    };
    let left = [coin(1, &keys[0], 70), coin(2, &keys[1], 1 << 45)];
    let right = [coin(3, &keys[2], 500), coin(4, &keys[3], 600)];
    let strands = Pair([
        [
            Strand::new(&left).unwrap(),
            Strand::new(&[]).unwrap(),
            Strand::new(&[]).unwrap(),
        ],
        [
            Strand::new(&[]).unwrap(),
            Strand::new(&right).unwrap(),
            Strand::new(&[]).unwrap(),
        ],
    ]);
    let mut authority = Authority::new(digest(9));
    let genesis = Genesis::new(authority.address(), &strands);
    let chain = genesis.chain().unwrap();

    // At layer 1, left 0 meets right 1.
    let out = |who: &Key, amount, crosses| Output {
        owner: who.address(),
        amount,
        crosses,
    };
    let pay = |side, strand, crossing, fee, inputs: &[u32], outputs: Vec<Output>| Payment {
        side,
        strand,
        crossing,
        expiry: 1 << 41,
        fee,
        inputs: inputs.iter().map(|&n| digest(n)).collect(),
        outputs,
    };
    let (a, b, c) = (&keys[0], &keys[1], &keys[2]);
    let left = [
        (
            pay(
                Side::Left,
                0,
                1,
                5,
                &[1],
                vec![out(c, 25, true), out(a, 40, false)],
            ),
            vec![0],
        ),
        (
            pay(
                Side::Left,
                0,
                ANY_CROSSING,
                0,
                &[2],
                vec![out(a, 1 << 45, false)],
            ),
            vec![1],
        ),
    ];
    let right = [(
        pay(
            Side::Right,
            1,
            0,
            1,
            &[3, 4],
            vec![out(b, 1000, true), out(c, 99, false)],
        ),
        vec![2, 3],
    )];
    let mut sign = |(payment, who): (Payment, Vec<usize>)| {
        let id = payment.id(&chain).unwrap();
        let signatures = who.iter().map(|&k| keys[k].sign(&id).unwrap()).collect();
        Signed {
            payment,
            signatures,
        }
    };
    let payments = Pair([left.map(&mut sign).to_vec(), right.map(&mut sign).to_vec()]);

    let parents = Pair([&genesis.ring[0], &genesis.ring[2]]);
    let mut pair = Pair([
        strands[Side::Left][0].clone(),
        strands[Side::Right][1].clone(),
    ]);
    let (block, traces) = make(chain, &mut authority, parents, &mut pair, payments).unwrap();
    Pair(Side::BOTH.map(|s| Witness::new(chain, s, *parents[s], block.header, &traces[s]).unwrap()))
}

#[test]
fn an_honest_block_satisfies_both_claims() {
    let w = busy();
    for side in Side::BOTH {
        PROVER.check(&w[side]).unwrap();
    }
}

#[test]
fn an_honest_block_can_be_proved() {
    let w = busy();
    let start = Instant::now();
    LazyLock::force(&PROVER);
    println!("setup {:?}", start.elapsed());
    for side in Side::BOTH {
        let start = Instant::now();
        let proof = PROVER.prove(&w[side]).unwrap();
        println!("prove {:?}", start.elapsed());
        PROVER.verify_one(&proof).unwrap();
        for i in 0..proof.statement.len() {
            let mut wrong = proof.statement.clone();
            wrong[i] += F::ONE;
            assert!(
                PROVER
                    .verifier(0)
                    .unwrap()
                    .verify(&proof.proof, &wrong)
                    .is_err()
            );
        }
    }
}

/// Rewrites the new header so that it agrees with itself after a lie.
fn reheader(w: &mut Witness) {
    w.new_elements = w.new.elements().unwrap();
    w.old_elements = w.old.elements().unwrap();
}

/// Each lie on its own, in the strand's own half of the block or in what it receives.
#[test]
fn every_lie_is_refused() {
    type Lie = (&'static str, fn(&mut Witness));
    let lies: &[Lie] = &[
        ("another key signed", |w| {
            w.payments[0].inputs[0].signature = w.payments[1].inputs[0].signature.clone()
        }),
        ("signature chain changed", |w| {
            w.payments[0].inputs[0].signature.chains[132][0] += F::ONE
        }),
        ("signature from another leaf", |w| {
            w.payments[0].inputs[0].signature.leaf ^= 1
        }),
        ("richer input", |w| w.payments[0].inputs[0].coin.amount += 1),
        ("input owner swapped", |w| {
            w.payments[0].inputs[0].coin.owner = w.payments[1].inputs[0].coin.owner
        }),
        ("input never spent", |w| {
            w.payments[0].inputs[0].used = false
        }),
        ("input from another slot", |w| {
            w.payments[0].inputs[0].path.slot ^= 1
        }),
        ("payee swapped", |w| {
            w.payments[0].outputs[0].owner = w.payments[0].outputs[1].owner
        }),
        ("output crosses instead of staying", |w| {
            w.payments[0].outputs[1].stays = false;
            w.payments[0].outputs[1].crosses = true;
        }),
        ("output both stays and crosses", |w| {
            w.payments[0].outputs[1].crosses = true
        }),
        ("output dropped", |w| w.payments[0].outputs[1].stays = false),
        ("bigger output", |w| w.payments[0].outputs[1].amount += 1),
        ("worthless extra output", |w| {
            w.payments[0].outputs[2].stays = true
        }),
        ("smaller fee", |w| w.payments[0].fee -= 1),
        ("expiry moved", |w| w.payments[0].expiry += 1),
        ("crossing strand left open", |w| {
            w.payments[0].any_crossing = true
        }),
        ("payment left out", |w| {
            w.payments[0].inputs[0].used = false;
            w.payments[0]
                .outputs
                .iter_mut()
                .for_each(|o| (o.stays, o.crosses) = (false, false));
            w.payments[0].fee = 0;
        }),
        ("arriving coin ignored", |w| w.received[0].used = false),
        ("arriving coin richer", |w| w.received[0].coin.amount += 1),
        ("arriving coin taken", |w| {
            w.received[0].coin.owner[0] += F::ONE
        }),
        ("extra arriving coin", |w| {
            w.received[1] = w.received[0].clone();
            w.received[1].path.slot ^= 8;
        }),
        ("arriving coin over another", |w| {
            w.received[0].path.slot ^= 1
        }),
        ("total raised", |w| w.new.total[w.side] += 1),
        ("total lowered", |w| w.new.total[w.side] -= 1),
        ("old total raised", |w| w.old.total[w.side] += 1),
        ("coins replaced", |w| w.new.root[w.side][0] += F::ONE),
        ("old coins replaced", |w| w.old.root[w.side][0] += F::ONE),
        ("sent list changed", |w| w.new.sent[w.side][0] += F::ONE),
        ("arriving list changed", |w| {
            w.new.sent[w.side.other()][0] += F::ONE
        }),
        ("parent changed", |w| w.new.parent[w.side][7] += F::ONE),
        ("layer skipped", |w| w.new.layer += 1),
        ("moved to another strand", |w| w.new.strand[w.side] += 1),
        ("crossing another strand", |w| {
            w.new.strand[w.side.other()] += 1
        }),
        ("another chain", |w| w.chain[0] += F::ONE),
        ("the other side's claim", |w| w.side = w.side.other()),
    ];
    for w in busy().0 {
        PROVER.check(&w).unwrap();
        for (name, lie) in lies {
            let mut bad = w.clone();
            lie(&mut bad);
            reheader(&mut bad);
            assert!(PROVER.check(&bad).is_err(), "{:?} accepted: {name}", w.side);
        }
    }
}

/// The header may change freely where a strand's claim has nothing to say.
#[test]
fn the_other_strand_is_not_looked_at() {
    for mut w in busy().0 {
        let other = w.side.other();
        w.new.root[other][0] += F::ONE;
        w.new.total[other] += 1;
        w.new.body[0] += F::ONE;
        reheader(&mut w);
        PROVER.check(&w).unwrap();
    }
}
