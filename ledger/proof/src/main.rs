//! The demo: an honest network, then one that mints, then one that steals.
//! Usage: `weave LAYERS`, for the honest run. The default is 9.

use anyhow::{Context, Result, ensure};
use std::time::Instant;
use weave_ledger::Side;
use weave_proof::plonky::Security;
use weave_proof::prover::Prover;
use weave_proof::sim::{Cheat, NOTICED_BY, Report, run};

fn main() -> Result<()> {
    let layers = match std::env::args().nth(1) {
        Some(n) => n.parse().context("usage: weave [LAYERS]")?,
        None => 9,
    };
    let start = Instant::now();
    let prover = Prover::new(Security::FULL)?;
    println!("Prover ready in {:.0?}.", start.elapsed());
    println!("9 nodes, 6 strands, 3 blocks a layer.");

    println!("\nHonest authority");
    let report = run(&prover, layers, Cheat::No)?;
    print(&report);
    ensure!(
        report.refused.is_empty() && report.unprovable.is_empty(),
        "an honest block was refused"
    );
    println!("  Every node accepted every block.");

    for (name, cheat) in [
        ("Authority mints 5 coins in one block", Cheat::Mint),
        ("Authority steals a coin in one block", Cheat::Steal),
    ] {
        println!("\n{name}");
        let report = run(&prover, NOTICED_BY, cheat)?;
        print(&report);
        ensure!(report.refused.len() == 9, "some node was fooled");
        println!("  Every node noticed and stopped.");
    }
    Ok(())
}

fn print(r: &Report) {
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
        let (l, r) = (pair[Side::Left], pair[Side::Right]);
        println!("  node ({l}, {r}) stops at layer {layer}: {reason}");
    }
}
