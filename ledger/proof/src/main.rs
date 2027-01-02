use anyhow::{Context, Result, ensure};
use std::time::Instant;
use weave_ledger::Side;
use weave_proof::prove::{Prover, Security};
use weave_proof::sim::{Cheat, run};

fn main() -> Result<()> {
    let layers = match std::env::args().nth(1) {
        Some(n) => n.parse().context("usage: weave-proof [LAYERS]")?,
        None => 9,
    };
    let start = Instant::now();
    let prover = Prover::new(Security::FULL)?;
    println!(
        "Prover ready in {:.0?}. 9 nodes, 6 strands, 3 blocks a layer.",
        start.elapsed()
    );
    for (name, cheat) in [
        ("Honest authority", Cheat::No),
        ("Authority mints 5 coins in one block", Cheat::Mint),
        ("Authority steals a coin in one block", Cheat::Steal),
    ] {
        println!("\n{name}");
        let layers = if cheat == Cheat::No { layers } else { 6 };
        let r = run(&prover, layers, cheat)?;
        println!(
            "  {} blocks, {} payments, {} coins moved to another strand",
            r.blocks, r.payments, r.crossed
        );
        println!(
            "  {} proofs made, {:.0?} each; all nodes' checking took {:.1?}",
            r.proofs,
            r.proving / r.proofs.max(1) as u32,
            r.checking
        );
        for (side, strand, layer) in &r.unprovable {
            println!("  no proof possible: {side:?} {strand} at layer {layer}");
        }
        for (pair, layer, reason) in &r.refused {
            println!(
                "  node ({}, {}) stops at layer {layer}: {reason}",
                pair[Side::Left],
                pair[Side::Right]
            );
        }
        match cheat {
            Cheat::No => ensure!(
                r.refused.is_empty() && r.unprovable.is_empty(),
                "an honest block was refused"
            ),
            _ => ensure!(r.refused.len() == 9, "some node was fooled"),
        }
        println!(
            "  {}",
            if cheat == Cheat::No {
                "Every node accepted every block."
            } else {
                "No node was fooled."
            }
        );
    }
    Ok(())
}
