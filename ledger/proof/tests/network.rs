//! The whole network, with proofs of no security so that it runs quickly.

#![allow(clippy::unwrap_used)]

use std::sync::LazyLock;
use weave_ledger::Side;
use weave_proof::plonky::Security;
use weave_proof::prover::Prover;
use weave_proof::sim::{Cheat, NOTICED_BY, run};

static PROVER: LazyLock<Prover> = LazyLock::new(|| Prover::new(Security::TOY).unwrap());

#[test]
fn every_node_accepts_honest_blocks() {
    let r = run(&PROVER, 7, Cheat::No).unwrap();
    assert!(r.refused.is_empty(), "{:?}", r.refused);
    assert!(r.unprovable.is_empty());
    assert!(r.payments > 20 && r.crossed > 10);
}

#[test]
fn minting_fails_every_supply_check() {
    every_node_stops(Cheat::Mint, "wrong supply: +5");
}

#[test]
fn theft_leaves_a_proof_overdue() {
    every_node_stops(Cheat::Steal, "overdue");
}

/// Nodes on the cheated strand see the lie in the block itself. The rest must stop for `reason`.
fn every_node_stops(cheat: Cheat, reason: &str) {
    let r = run(&PROVER, NOTICED_BY, cheat).unwrap();
    assert_eq!(r.refused.len(), 9, "{:?}", r.refused);
    assert_eq!(r.unprovable, [(Side::Left, 1, 2)]);
    for (pair, _, error) in &r.refused {
        let expected = if pair[Side::Left] == 1 {
            "does not match the header"
        } else {
            reason
        };
        assert!(error.contains(expected), "{pair:?}: {error}");
    }
}
