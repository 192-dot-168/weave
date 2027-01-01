use anyhow::{Context, Result, bail};
use std::time::Instant;
use weave::node::Sealed;
use weave::prover::Prover;
use weave_host::sim::simulate;
use weave_host::{Sp1Executor, Sp1Prover};

const USAGE: &str = "usage: weave-host <execute|prove> [--layers N]";

fn describe<P>(sealed: &Sealed<P>) -> String {
    let c = sealed.public.coord;
    format!(
        "(t={}, l={}, r={})  {} txs",
        c.t,
        c.l,
        c.r,
        sealed.block.transactions.len()
    )
}

fn main() -> Result<()> {
    sp1_sdk::utils::setup_logger();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let (command, layers) = match args.as_slice() {
        [command] => (*command, None),
        [command, "--layers", n] => (*command, Some(n.parse().context(USAGE)?)),
        _ => bail!(USAGE),
    };
    match command {
        "execute" => execute(layers.unwrap_or(6)),
        "prove" => prove(layers.unwrap_or(2)),
        _ => bail!(USAGE),
    }
}

fn execute(layers: u64) -> Result<()> {
    let executor = Sp1Executor::new()?;
    println!("EXECUTE MODE: NO PROOFS. The guest runs in the SP1 executor with deferred");
    println!("proof verification disabled, so parent proofs are NOT checked.");
    let mut total = 0;
    let mut syscalls = Vec::new();
    simulate(&executor, layers, |sealed, elapsed| {
        let cost = executor.last_cost();
        total += cost.cycles;
        println!(
            "{}  {} cycles  {elapsed:.2?}",
            describe(sealed),
            cost.cycles
        );
        syscalls = cost.syscalls;
        Ok(())
    })?;
    println!("total: {total} cycles over {} blocks", 3 * layers);
    println!("syscalls of the last block: {syscalls:?}");
    Ok(())
}

fn prove(layers: u64) -> Result<()> {
    let start = Instant::now();
    let prover = Sp1Prover::new()?;
    println!("setup: {:.2?}; vk {:08x?}", start.elapsed(), prover.vk());
    let start = Instant::now();
    simulate(&prover, layers, |sealed, proving| {
        let verifying = Instant::now();
        prover.verify(&sealed.public, &sealed.proof)?;
        let verifying = verifying.elapsed();
        let size = bincode::serialized_size(&sealed.proof)?;
        println!(
            "PROVEN {}  prove {proving:.2?}  verify {verifying:.2?}  proof {size} bytes",
            describe(sealed)
        );
        Ok(())
    })?;
    println!(
        "all {} compressed proofs verified in {:.2?}",
        3 * layers,
        start.elapsed()
    );
    Ok(())
}
