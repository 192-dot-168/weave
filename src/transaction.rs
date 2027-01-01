//! UTxO transactions over a block's two strands (inv 7, 8, 9).

use crate::hash::{Hash, domain_hash};
use crate::lattice::{Coord, Side};
use crate::state::{Pool, PublicKey, Sig, Utxo};
use anyhow::{Context, Result, ensure};
use borsh::{BorshDeserialize, BorshSerialize};
use ed25519_dalek::SigningKey;

#[derive(BorshSerialize, BorshDeserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Input {
    /// Which of the block's two strands it spends from.
    pub side: Side,
    pub id: Hash,
}

#[derive(BorshSerialize, BorshDeserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Output {
    pub side: Side,
    pub owner: PublicKey,
    pub amount: u64,
}

#[derive(BorshSerialize, BorshDeserialize, Clone, Debug, PartialEq, Eq)]
pub struct Transaction {
    pub inputs: Vec<Input>,
    pub outputs: Vec<Output>,
    /// `signatures[i]` authorises `inputs[i]`.
    pub signatures: Vec<Sig>,
}

impl Transaction {
    /// The signed message and txid. Binds genesis, the concrete strands (l, r but not t),
    /// all inputs and all outputs (inv 8).
    pub fn sighash(&self, genesis: &Hash, coord: &Coord) -> Hash {
        domain_hash(
            "sighash",
            &(genesis, coord.l, coord.r, &self.inputs, &self.outputs),
        )
    }

    /// Id of the `index`th output of transaction `txid` (inv 7).
    pub fn output_id(txid: &Hash, index: u32) -> Hash {
        domain_hash("utxo", &(txid, index))
    }

    /// Replaces the signatures; `keys[i]` must own `inputs[i]`.
    pub fn sign(&mut self, genesis: &Hash, coord: &Coord, keys: &[&SigningKey]) {
        let message = self.sighash(genesis, coord);
        self.signatures = keys.iter().map(|k| Sig::sign(k, &message)).collect();
    }
}

/// Validates and applies `tx` to the pools of `Left(coord.l)` and `Right(coord.r)`.
/// On error the pools may be partially updated and must be discarded.
pub fn apply(
    tx: &Transaction,
    genesis: &Hash,
    coord: &Coord,
    left: &mut Pool,
    right: &mut Pool,
) -> Result<()> {
    ensure!(!tx.inputs.is_empty(), "transaction has no inputs");
    ensure!(!tx.outputs.is_empty(), "transaction has no outputs");
    ensure!(
        tx.signatures.len() == tx.inputs.len(),
        "signature count does not match input count"
    );
    let txid = tx.sighash(genesis, coord);

    let mut sum_in = 0u64;
    for (input, sig) in tx.inputs.iter().zip(&tx.signatures) {
        let pool = match input.side {
            Side::Left => &mut *left,
            Side::Right => &mut *right,
        };
        let utxo = pool
            .remove(&input.id)
            .context("missing input (unknown or already spent)")?;
        utxo.owner
            .verify(&txid, sig)
            .context("bad owner signature")?;
        sum_in = sum_in
            .checked_add(utxo.amount)
            .context("input sum overflow")?;
    }

    let mut sum_out = 0u64;
    for output in &tx.outputs {
        ensure!(output.amount > 0, "zero output amount");
        sum_out = sum_out
            .checked_add(output.amount)
            .context("output sum overflow")?;
    }
    ensure!(sum_in == sum_out, "unbalanced transaction");

    for (index, output) in (0u32..).zip(&tx.outputs) {
        let pool = match output.side {
            Side::Left => &mut *left,
            Side::Right => &mut *right,
        };
        let utxo = Utxo {
            owner: output.owner,
            amount: output.amount,
        };
        ensure!(
            pool.insert(Transaction::output_id(&txid, index), utxo),
            "output id already exists"
        );
    }
    Ok(())
}
