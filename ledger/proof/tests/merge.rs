//! Merging one strand's proofs. Blocks are empty except for the fixed reward.

#![allow(clippy::unwrap_used)]

use p3_field::PrimeCharacteristicRing;
use std::time::Instant;
use weave_ledger::F;
use weave_ledger::block::{Genesis, Header};
use weave_ledger::lattice::LATTICE;
use weave_ledger::node::HistoryVerifier;
use weave_ledger::strand::{Strand, Trace, sent_digest};
use weave_ledger::{Pair, REWARD, Side};
use weave_proof::circuit::witness::Witness;
use weave_proof::plonky::Security;
use weave_proof::prover::{History, Prover};

/// Headers of left strand 0. What the crossing strands do is not this proof's business.
fn strand(layers: u64) -> (Genesis, Vec<Header>) {
    let empty = || std::array::from_fn(|_| Strand::new(&[]).unwrap());
    let genesis = Genesis::new([F::ONE; 8], &Pair([empty(), empty()]));
    let mut headers = vec![genesis.ring[0]];
    for layer in 1..=layers {
        let last = headers.last().unwrap();
        let mut next = *last;
        next.layer = layer;
        next.strand[Side::Right] = LATTICE.partner(layer, 0);
        next.parent[Side::Left] = last.id().unwrap();
        next.total[Side::Left] += REWARD;
        next.sent = Pair([sent_digest(&[]).unwrap(); 2]);
        headers.push(next);
    }
    (genesis, headers)
}

fn merging(security: Security, layers: u64) {
    let (genesis, headers) = strand(layers);
    let chain = genesis.chain().unwrap();
    let at = |t: u64| headers[t as usize].state(Side::Left, &chain).unwrap();
    let mut prover = Prover::new(security).unwrap();
    let mut history = History::default();
    let nothing = Trace {
        payments: vec![],
        received: vec![],
    };
    for t in 1..=layers {
        let (old, new) = (headers[t as usize - 1], headers[t as usize]);
        let witness = Witness::new(chain, Side::Left, old, new, &nothing).unwrap();
        let start = Instant::now();
        let proof = prover.prove(&witness).unwrap();
        let proved = start.elapsed();
        history.push(&mut prover, proof).unwrap();
        let levels: Vec<_> = history.proofs.iter().map(|p| p.level).collect();
        println!(
            "block {t}: prove {proved:.0?}, merge {:.0?}, levels {levels:?}",
            start.elapsed() - proved
        );
    }
    let start = Instant::now();
    prover
        .verify(&history, &at(0), &at(layers), layers)
        .unwrap();
    println!(
        "verify {:.0?}, {} proofs",
        start.elapsed(),
        history.proofs.len()
    );
    for p in &history.proofs {
        println!("level {}: {} KB", p.level, prover.size(p).unwrap() / 1024);
    }

    assert!(
        prover
            .verify(&history, &at(1), &at(layers), layers)
            .is_err()
    );
    assert!(
        prover
            .verify(&history, &at(0), &at(layers - 1), layers)
            .is_err()
    );
    assert!(
        prover
            .verify(&history, &at(0), &at(layers), layers + 1)
            .is_err()
    );
    // A proof can't be passed off as covering another stretch.
    let last = std::sync::Arc::get_mut(history.proofs.last_mut().unwrap()).unwrap();
    let n = last.statement.len();
    last.statement[n - 2] += F::ONE;
    assert!(prover.verify_one(last).is_err());
    history.proofs.remove(0);
    assert!(
        prover
            .verify(&history, &at(0), &at(layers), layers)
            .is_err()
    );
}

#[test]
fn proofs_merge_and_cover_exactly_their_stretch() {
    merging(Security::TOY, 7);
}

/// Real security settings. Run it in release mode.
#[test]
#[ignore = "slow without --release"]
fn proofs_merge_at_full_security() {
    merging(Security::FULL, 5);
}
