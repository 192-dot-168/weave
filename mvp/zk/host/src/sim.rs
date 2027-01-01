//! All nine shards, with value moving between strands in every block.

use anyhow::{Context, Result};
use std::time::{Duration, Instant};
use weave::genesis::Genesis;
use weave::lattice::{Coord, P, Side, Strand};
use weave::node::{Node, Omni, Sealed};
use weave::prover::Prover;
use weave::state::{Pool, PublicKey, Utxo};
use weave::transaction::{Input, Output, Transaction};
use weave::{Hash, SigningKey};

/// Demo keys, not secrets.
fn key(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}

const USERS: u8 = 3;

/// Spends up to two coins of `from`: change stays, the rest crosses to the other strand.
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

/// Runs layers `1..=layers`. `on_block` sees each block once it is proven,
/// verified and delivered to every node on its strands.
pub fn simulate<V: Prover>(
    prover: &V,
    layers: u64,
    mut on_block: impl FnMut(&Sealed<V::Proof>, Duration) -> Result<()>,
) -> Result<()> {
    let omni = Omni::new(key(0xff));
    let allocations = [Side::Left, Side::Right]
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

    let mut nodes = Vec::new();
    for l in 0..P {
        for r in 0..P {
            let left = genesis.left[usize::from(l)].clone();
            let right = genesis.right[usize::from(r)].clone();
            let node = Node::new(prover, &genesis.header, l, r, left, right)?;
            nodes.push(((l, r), node));
        }
    }

    for t in 1..=layers {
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
            let mut block = author.propose(txs)?;
            block.signature = omni.sign(&block.header);
            let start = Instant::now();
            let sealed = author.seal(block)?;
            let elapsed = start.elapsed();
            for (shard, node) in &mut nodes {
                if *shard != (l, r) && (shard.0 == l || shard.1 == r) {
                    node.receive(&sealed)?;
                }
            }
            on_block(&sealed, elapsed)?;
        }
    }
    Ok(())
}
