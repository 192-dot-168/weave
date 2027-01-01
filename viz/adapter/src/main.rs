//! Non-invasive adapter that links against the root `weave` crate and exports
//! real genesis vertices, headers, signatures, `PublicValues` (from `predicate::check`),
//! and transactions as JSONL for the Svelte DAG visualizer.
//!
//! Matches `mvp/zk/host/src/sim.rs` verbatim without touching Claude's files or running SP1.

use anyhow::{Context, Result, bail};
use std::collections::HashMap;
use std::env;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, BufWriter, Write};
use weave::genesis::Genesis;
use weave::lattice::{Coord, P, Side, Strand};
use weave::node::{Node, Omni};
use weave::prover::{NativeProver, Prover};
use weave::state::{Pool, PublicKey, Utxo};
use weave::transaction::{Input, Output, Transaction};
use weave::{Hash, SigningKey};

const USERS: u8 = 3;

/// Demo keys matching `mvp/zk/host/src/sim.rs` (not secrets).
fn key(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(&mut out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn owner_label(pk: &PublicKey) -> String {
    if *pk == PublicKey::from(&key(0xff)) {
        return "omni".to_string();
    }
    for seed in 0..USERS {
        if *pk == PublicKey::from(&key(seed)) {
            return format!("user-{seed}");
        }
    }
    let h = hex(&pk.0);
    format!("{}…{}", &h[..4], &h[h.len() - 4..])
}

fn side_name(side: Side) -> &'static str {
    match side {
        Side::Left => "Left",
        Side::Right => "Right",
    }
}

/// Spends up to two coins of `from`: change stays, the rest crosses to the other strand.
/// Mirrors `mvp/zk/host/src/sim.rs::transfer`.
fn transfer(pool: &Pool, from: Side, genesis: &Hash, coord: &Coord) -> Result<Transaction> {
    let coins: Vec<(Hash, Utxo)> = pool.iter().take(2).map(|(i, u)| (*i, *u)).collect();
    let keys: Vec<SigningKey> = coins
        .iter()
        .map(|(_, utxo)| {
            (0..USERS)
                .map(key)
                .find(|k| PublicKey::from(k) == utxo.owner)
                .context("coin with unknown owner")
        })
        .collect::<Result<_>>()?;
    let total: u64 = coins.iter().map(|(_, utxo)| utxo.amount).sum();
    let to = match from {
        Side::Left => Side::Right,
        Side::Right => Side::Left,
    };
    let owner = |i: u64| PublicKey::from(&key((i % u64::from(USERS)) as u8));
    let crossing = total.div_ceil(2);
    let mut outputs = vec![Output {
        side: to,
        owner: owner(coord.t + u64::from(coord.l)),
        amount: crossing,
    }];
    if total > crossing {
        outputs.push(Output {
            side: from,
            owner: owner(coord.t + u64::from(coord.r) + 1),
            amount: total - crossing,
        });
    }
    let mut tx = Transaction {
        inputs: coins
            .iter()
            .map(|(id, _)| Input {
                side: from,
                id: *id,
            })
            .collect(),
        outputs,
        signatures: Vec::new(),
    };
    tx.sign(genesis, coord, &keys.iter().collect::<Vec<_>>());
    Ok(tx)
}

#[derive(Default, Clone, Debug)]
struct Metrics {
    cycles: Option<u64>,
    prove_ms: Option<f64>,
    verify_ms: Option<f64>,
    proof_bytes: Option<u64>,
}

fn parse_duration_ms(token: &str) -> Option<f64> {
    if let Some(v) = token.strip_suffix("ms") {
        v.parse::<f64>().ok()
    } else if let Some(v) = token.strip_suffix("µs").or_else(|| token.strip_suffix("us")) {
        v.parse::<f64>().ok().map(|x| x / 1000.0)
    } else if let Some(v) = token.strip_suffix("ns") {
        v.parse::<f64>().ok().map(|x| x / 1_000_000.0)
    } else if let Some(v) = token.strip_suffix('s') {
        v.parse::<f64>().ok().map(|x| x * 1000.0)
    } else {
        None
    }
}

fn parse_coord_tuple(line: &str) -> Option<(u64, u8, u8)> {
    let start = line.find("(t=")?;
    let rest = &line[start + 1..];
    let end = rest.find(')')?;
    let inner = &rest[..end];
    let mut t = None;
    let mut l = None;
    let mut r = None;
    for part in inner.split(',') {
        let part = part.trim();
        if let Some(v) = part.strip_prefix("t=") {
            t = v.parse().ok();
        } else if let Some(v) = part.strip_prefix("l=") {
            l = v.parse().ok();
        } else if let Some(v) = part.strip_prefix("r=") {
            r = v.parse().ok();
        }
    }
    Some((t?, l?, r?))
}

/// Optional parser for `weave-host execute` / `weave-host prove` stdout logs.
fn parse_metrics_log(path: &str) -> Result<HashMap<(u64, u8, u8), Metrics>> {
    let text = fs::read_to_string(path).with_context(|| format!("reading metrics log {path}"))?;
    let mut map = HashMap::new();
    for line in text.lines() {
        let Some(coord) = parse_coord_tuple(line) else {
            continue;
        };
        let tokens: Vec<&str> = line.split_whitespace().collect();
        let entry = map.entry(coord).or_insert_with(Metrics::default);
        for w in tokens.windows(2) {
            match (w[0], w[1]) {
                (n, "cycles") => {
                    if let Ok(v) = n.parse::<u64>() {
                        entry.cycles = Some(v);
                    }
                }
                ("prove", dur) => {
                    if let Some(ms) = parse_duration_ms(dur) {
                        entry.prove_ms = Some((ms * 100.0).round() / 100.0);
                    }
                }
                ("verify", dur) => {
                    if let Some(ms) = parse_duration_ms(dur) {
                        entry.verify_ms = Some((ms * 100.0).round() / 100.0);
                    }
                }
                _ => {}
            }
        }
        for w in tokens.windows(3) {
            if w[0] == "proof" && w[2] == "bytes" {
                if let Ok(v) = w[1].parse::<u64>() {
                    entry.proof_bytes = Some(v);
                }
            }
        }
    }
    Ok(map)
}

fn write_metrics_json<W: Write>(out: &mut W, m: &Metrics) -> Result<()> {
    write!(out, ",\"metrics\":{{")?;
    let mut first = true;
    let mut sep = |out: &mut W| -> Result<()> {
        if !first {
            write!(out, ",")?;
        }
        first = false;
        Ok(())
    };
    if let Some(c) = m.cycles {
        sep(out)?;
        write!(out, "\"cycles\":{c}")?;
    }
    if let Some(p) = m.prove_ms {
        sep(out)?;
        write!(out, "\"prove_ms\":{p}")?;
    }
    if let Some(v) = m.verify_ms {
        sep(out)?;
        write!(out, "\"verify_ms\":{v}")?;
    }
    if let Some(b) = m.proof_bytes {
        sep(out)?;
        write!(out, "\"proof_bytes\":{b}")?;
    }
    write!(out, "}}")?;
    Ok(())
}

struct Args {
    layers: u64,
    out_path: Option<String>,
    metrics_log: Option<String>,
}

fn parse_args() -> Result<Args> {
    let mut layers = 10u64;
    let mut out_path = None;
    let mut metrics_log = None;
    let mut it = env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--layers" => {
                let v = it.next().context("missing value for --layers")?;
                layers = v.parse().context("invalid --layers integer")?;
            }
            "--out" => {
                out_path = Some(it.next().context("missing value for --out")?);
            }
            "--metrics-log" => {
                metrics_log = Some(it.next().context("missing value for --metrics-log")?);
            }
            "--help" | "-h" => {
                println!(
                    "usage: weave-viz-adapter [--layers N] [--out FILE] [--metrics-log FILE]"
                );
                std::process::exit(0);
            }
            other => bail!("unknown argument: {other}"),
        }
    }
    Ok(Args {
        layers,
        out_path,
        metrics_log,
    })
}

fn main() -> Result<()> {
    let args = parse_args()?;
    let metrics_map = match args.metrics_log.as_deref() {
        Some(path) => parse_metrics_log(path)?,
        None => HashMap::new(),
    };

    let omni = Omni::new(key(0xff));
    let allocations: Vec<(Strand, Utxo)> = [Side::Left, Side::Right]
        .into_iter()
        .flat_map(|side| (0..P).map(move |index| Strand { side, index }))
        .flat_map(|strand| {
            (0..2u8).map(move |i| {
                let owner = PublicKey::from(&key((strand.index + i) % USERS));
                (strand, Utxo { owner, amount: 1000 })
            })
        })
        .collect();
    let genesis = Genesis::new(omni.public_key(), allocations)?;
    let h_g0 = genesis.header.commit();
    let omni_hex = hex(&genesis.header.omni.0);
    let genesis_hex = hex(&h_g0.0);

    let mut nodes = Vec::new();
    for l in 0..P {
        for r in 0..P {
            let left = genesis.left[usize::from(l)].clone();
            let right = genesis.right[usize::from(r)].clone();
            let node = Node::new(NativeProver, &genesis.header, l, r, left, right)?;
            nodes.push(((l, r), node));
        }
    }

    let writer: Box<dyn Write> = match args.out_path {
        Some(path) => Box::new(fs::File::create(path)?),
        None => Box::new(io::stdout().lock()),
    };
    let mut out = BufWriter::new(writer);

    // 1. Meta record
    writeln!(
        out,
        "{{\"kind\":\"meta\",\"source\":\"weave-crate\",\"P\":{P},\"genesis\":{},\"omni\":{}}}",
        json_str(&genesis_hex),
        json_str(&omni_hex),
    )?;

    // 2. Genesis vertices (with initial UTxO allocations)
    for v in &genesis.header.vertices {
        write!(
            out,
            "{{\"kind\":\"genesis\",\"coord\":{{\"t\":0,\"l\":{},\"r\":{}}},\"hash\":{},\"genesis\":{},\"left\":{},\"right\":{},\"omni\":{},\"allocations\":[",
            v.coord.l,
            v.coord.r,
            json_str(&hex(&v.hash().0)),
            json_str(&genesis_hex),
            json_str(&hex(&v.left.0)),
            json_str(&hex(&v.right.0)),
            json_str(&omni_hex),
        )?;
        let mut first = true;
        for (side, pool) in [
            (Side::Left, &genesis.left[usize::from(v.coord.l)]),
            (Side::Right, &genesis.right[usize::from(v.coord.r)]),
        ] {
            for (id, utxo) in pool.iter() {
                if !first {
                    write!(out, ",")?;
                }
                first = false;
                write!(
                    out,
                    "{{\"side\":{},\"id\":{},\"owner\":{},\"ownerLabel\":{},\"amount\":{}}}",
                    json_str(side_name(side)),
                    json_str(&hex(&id.0)),
                    json_str(&hex(&utxo.owner.0)),
                    json_str(&owner_label(&utxo.owner)),
                    utxo.amount,
                )?;
            }
        }
        writeln!(out, "]}}")?;
    }

    // 3. Real weave blocks via NativeProver (`weave::predicate::check`)
    for t in 1..=args.layers {
        for l in 0..P {
            let r = ((t + u64::from(P) - u64::from(l)) % u64::from(P)) as u8;
            let coord = Coord::new(t, l, r)?;
            let (_, author) = nodes
                .iter_mut()
                .find(|(shard, _)| *shard == (l, r))
                .context("no such shard")?;

            let txs = vec![
                transfer(author.left_pool(), Side::Left, &h_g0, &coord)?,
                transfer(author.right_pool(), Side::Right, &h_g0, &coord)?,
            ];

            // Capture pre-state input UTxO metadata before sealing advances the pools.
            let mut resolved_inputs: Vec<Vec<(Side, Hash, Option<Utxo>)>> =
                Vec::with_capacity(txs.len());
            for tx in &txs {
                let mut ins = Vec::with_capacity(tx.inputs.len());
                for inp in &tx.inputs {
                    let pool = match inp.side {
                        Side::Left => author.left_pool(),
                        Side::Right => author.right_pool(),
                    };
                    ins.push((inp.side, inp.id, pool.get(&inp.id).copied()));
                }
                resolved_inputs.push(ins);
            }

            let mut block = author.propose(txs)?;
            block.signature = omni.sign(&block.header);
            let sealed = author.seal(block)?;
            NativeProver.verify(&sealed.public, &sealed.proof)?;

            for (shard, node) in &mut nodes {
                if *shard != (l, r) && (shard.0 == l || shard.1 == r) {
                    node.receive(&sealed)?;
                }
            }

            let h = &sealed.block.header;
            let pv = &sealed.public;
            write!(
                out,
                "{{\"block\":{{\"header\":{{\"coord\":{{\"t\":{},\"l\":{},\"r\":{}}},\"hash\":{},\"genesis\":{},\"parents\":[{},{}],\"txs\":{},\"left\":{},\"right\":{}}},\"signature\":{},\"transactions\":[",
                h.coord.t,
                h.coord.l,
                h.coord.r,
                json_str(&hex(&pv.block.0)),
                json_str(&hex(&h.genesis.0)),
                json_str(&hex(&h.parents[0].0)),
                json_str(&hex(&h.parents[1].0)),
                json_str(&hex(&h.txs.0)),
                json_str(&hex(&h.left.0)),
                json_str(&hex(&h.right.0)),
                json_str(&hex(&sealed.block.signature.0)),
            )?;

            for (ti, tx) in sealed.block.transactions.iter().enumerate() {
                if ti > 0 {
                    write!(out, ",")?;
                }
                let txid = tx.sighash(&h_g0, &h.coord);
                write!(out, "{{\"txid\":{},\"inputs\":[", json_str(&hex(&txid.0)))?;
                for (ii, (side, id, utxo)) in resolved_inputs[ti].iter().enumerate() {
                    if ii > 0 {
                        write!(out, ",")?;
                    }
                    match utxo {
                        Some(u) => write!(
                            out,
                            "{{\"side\":{},\"id\":{},\"owner\":{},\"ownerLabel\":{},\"amount\":{}}}",
                            json_str(side_name(*side)),
                            json_str(&hex(&id.0)),
                            json_str(&hex(&u.owner.0)),
                            json_str(&owner_label(&u.owner)),
                            u.amount,
                        )?,
                        None => write!(
                            out,
                            "{{\"side\":{},\"id\":{}}}",
                            json_str(side_name(*side)),
                            json_str(&hex(&id.0)),
                        )?,
                    }
                }
                write!(out, "],\"outputs\":[")?;
                for (oi, out_tx) in tx.outputs.iter().enumerate() {
                    if oi > 0 {
                        write!(out, ",")?;
                    }
                    let oid = Transaction::output_id(&txid, oi as u32);
                    write!(
                        out,
                        "{{\"side\":{},\"id\":{},\"owner\":{},\"ownerLabel\":{},\"amount\":{}}}",
                        json_str(side_name(out_tx.side)),
                        json_str(&hex(&oid.0)),
                        json_str(&hex(&out_tx.owner.0)),
                        json_str(&owner_label(&out_tx.owner)),
                        out_tx.amount,
                    )?;
                }
                write!(out, "],\"signatures\":[")?;
                for (si, sig) in tx.signatures.iter().enumerate() {
                    if si > 0 {
                        write!(out, ",")?;
                    }
                    write!(out, "{}", json_str(&hex(&sig.0)))?;
                }
                write!(out, "]}}")?;
            }

            write!(
                out,
                "]}},\"public\":{{\"vk\":[{},{},{},{},{},{},{},{}],\"genesis\":{},\"coord\":{{\"t\":{},\"l\":{},\"r\":{}}},\"block\":{},\"left\":{},\"right\":{},\"p_l\":[{},{}],\"p_r\":[{},{}]}}",
                pv.vk[0],
                pv.vk[1],
                pv.vk[2],
                pv.vk[3],
                pv.vk[4],
                pv.vk[5],
                pv.vk[6],
                pv.vk[7],
                json_str(&hex(&pv.genesis.0)),
                pv.coord.t,
                pv.coord.l,
                pv.coord.r,
                json_str(&hex(&pv.block.0)),
                json_str(&hex(&pv.left.0)),
                json_str(&hex(&pv.right.0)),
                json_str(&hex(&pv.p_l[0].0)),
                json_str(&hex(&pv.p_l[1].0)),
                json_str(&hex(&pv.p_r[0].0)),
                json_str(&hex(&pv.p_r[1].0)),
            )?;

            if let Some(m) = metrics_map.get(&(coord.t, coord.l, coord.r)) {
                write_metrics_json(&mut out, m)?;
            }
            writeln!(out, "}}")?;
        }
    }

    out.flush()?;
    Ok(())
}
