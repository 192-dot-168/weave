//! One strand's claim about one block, on real blocks.

#![allow(clippy::unwrap_used)]

use p3_field::PrimeCharacteristicRing;
use std::sync::LazyLock;
use std::time::Instant;
use weave_ledger::block::{Authority, Genesis, make};
use weave_ledger::field::Digest;
use weave_ledger::sig::Key;
use weave_ledger::strand::{ANY_CROSSING, Coin, Output, Payment, Signed, Strand};
use weave_ledger::{F, Pair, Side};
use weave_proof::prove::{Security, StepProver};
use weave_proof::witness::Witness;

static PROVER: LazyLock<StepProver> = LazyLock::new(|| StepProver::new(Security::TOY).unwrap());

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
        PROVER
            .verifier()
            .verify(&proof.proof, &proof.statement)
            .unwrap();
        let mut wrong = proof.statement.clone();
        wrong[5] += F::ONE;
        assert!(PROVER.verifier().verify(&proof.proof, &wrong).is_err());
    }
}
