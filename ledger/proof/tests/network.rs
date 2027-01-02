//! The whole network, with proofs of no security so that it runs quickly.

#![allow(clippy::unwrap_used)]

use weave_proof::prove::{Prover, Security};
use weave_proof::sim::{Cheat, run};

#[test]
fn honest_blocks_pass_and_cheating_stops_every_node() {
    let prover = Prover::new(Security::TOY).unwrap();
    let honest = run(&prover, 7, Cheat::No).unwrap();
    assert!(honest.refused.is_empty(), "{:?}", honest.refused);
    assert!(honest.unprovable.is_empty());
    assert!(honest.payments > 20 && honest.crossed > 10);

    for cheat in [Cheat::Mint, Cheat::Steal] {
        let r = run(&prover, 6, cheat).unwrap();
        assert_eq!(r.refused.len(), 9, "{cheat:?}: {:?}", r.refused);
        assert_eq!(r.unprovable.len(), 1);
        let supply = r
            .refused
            .iter()
            .any(|(_, _, why)| why.contains("wrong supply: +5"));
        let overdue = r.refused.iter().any(|(_, _, why)| why.contains("overdue"));
        assert_eq!(supply, cheat == Cheat::Mint);
        assert!(overdue);
    }
}
