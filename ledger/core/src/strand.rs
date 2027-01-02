//! One strand's coins, and the rules for changing them. See `SPEC.md`, "A block".
//!
//! In each block a strand first makes its own payments ([`Strand::pay`]), then takes the coins
//! sent by the strand it crosses ([`Strand::receive`]). It never looks at the other strand's coins.
//!
//! Both steps also return a record of what they did, which is what a strand proof is made from.

use crate::Side;
use crate::crypto::field::{Digest, Domain, MAX_INT, compress};
use crate::crypto::signature::Signature;
use crate::crypto::tree::{EMPTY, Path, Tree};
use crate::payment::{ANY_CROSSING, Coin, Payment, Signed};
use anyhow::{Context, Result, ensure};
use std::collections::BTreeMap;

/// Limits per strand per block.
pub const MAX_PAYMENTS: usize = 4;
pub const MAX_SENT: usize = 8;

#[derive(Clone)]
pub struct Strand {
    /// Coins by id, each with its slot in the tree.
    coins: BTreeMap<Digest, (u32, Coin)>,
    tree: Tree,
    total: u64,
}

/// A block's position `(l, r, t)`, as seen from one of its two strands.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    /// The digest of the genesis, which names the whole chain.
    pub chain: Digest,
    pub layer: u64,
    pub side: Side,
    pub strand: u32,
    /// The strand it meets here.
    pub crossing: u32,
}

/// What one strand did in one block.
#[derive(Clone, Debug)]
pub struct Trace {
    pub payments: Vec<PaymentTrace>,
    /// Coins from the other strand, each with the path of the slot it took.
    pub received: Vec<(Coin, Path)>,
}

#[derive(Clone, Debug)]
pub struct PaymentTrace {
    pub payment: Payment,
    pub id: Digest,
    pub spends: Vec<Spend>,
    /// One per output: the path of the slot it took, or `None` if it crossed.
    pub kept: Vec<Option<Path>>,
}

#[derive(Clone, Debug)]
pub struct Spend {
    pub coin: Coin,
    /// The path of the slot it left.
    pub path: Path,
    pub signature: Signature,
}

impl Strand {
    pub fn new(coins: &[Coin]) -> Result<Self> {
        let mut strand = Self {
            coins: BTreeMap::new(),
            tree: Tree::new(),
            total: 0,
        };
        for coin in coins {
            strand.insert(coin)?;
            strand.total = add(strand.total, coin.amount)?;
        }
        Ok(strand)
    }

    /// Stands for all the coins. Goes in the block header.
    pub fn root(&self) -> Digest {
        self.tree.root()
    }

    /// The coins plus the pot. Goes in the block header, for everyone to add up.
    pub fn total(&self) -> u64 {
        self.total
    }

    /// Fees and rewards: what the total holds beyond the coins. Nothing can spend it yet.
    pub fn pot(&self) -> u64 {
        self.total - self.coins().map(|c| c.amount).sum::<u64>()
    }

    pub fn coin(&self, id: &Digest) -> Option<&Coin> {
        self.coins.get(id).map(|(_, coin)| coin)
    }

    pub fn coins(&self) -> impl Iterator<Item = &Coin> {
        self.coins.values().map(|(_, coin)| coin)
    }

    /// Step 1 of a block: makes the payments in order. Also returns the coins that leave for the
    /// other strand. On error nothing changes.
    pub fn pay(
        &mut self,
        place: &Place,
        payments: &[Signed],
    ) -> Result<(Vec<PaymentTrace>, Vec<Coin>)> {
        ensure!(payments.len() <= MAX_PAYMENTS, "too many payments");
        let mut next = self.clone();
        let mut traces = Vec::new();
        let mut sent = Vec::new();
        for signed in payments {
            traces.push(next.pay_one(place, signed, &mut sent)?);
        }
        ensure!(sent.len() <= MAX_SENT, "too many coins sent across");
        *self = next;
        Ok((traces, sent))
    }

    /// Step 2 of a block: takes the coins the other strand sent, and the reward.
    /// On error nothing changes.
    pub fn receive(&mut self, coins: &[Coin], reward: u64) -> Result<Vec<(Coin, Path)>> {
        ensure!(coins.len() <= MAX_SENT, "too many coins received");
        let mut next = self.clone();
        let mut received = Vec::new();
        for coin in coins {
            received.push((*coin, next.insert(coin)?));
            next.total = add(next.total, coin.amount)?;
        }
        next.total = add(next.total, reward)?;
        *self = next;
        Ok(received)
    }

    /// May leave `self` half changed on error, so only `pay` calls it, on a copy.
    fn pay_one(
        &mut self,
        place: &Place,
        signed: &Signed,
        sent: &mut Vec<Coin>,
    ) -> Result<PaymentTrace> {
        let payment = &signed.payment;
        let id = payment.id(&place.chain)?;
        check_place(payment, place)?;
        let spends = self.spend(signed, &id)?;
        check_balance(payment, &spends)?;
        let kept = self.create(payment, &id, sent)?;
        Ok(PaymentTrace {
            payment: payment.clone(),
            id,
            spends,
            kept,
        })
    }

    /// Takes out the coins a payment spends, if their owners signed.
    fn spend(&mut self, signed: &Signed, id: &Digest) -> Result<Vec<Spend>> {
        let inputs = &signed.payment.inputs;
        ensure!(
            signed.signatures.len() == inputs.len(),
            "one signature per input is needed"
        );
        let mut spends = Vec::new();
        for (input, signature) in inputs.iter().zip(&signed.signatures) {
            let (slot, coin) = self.coins.remove(input).context("unknown coin")?;
            ensure!(signature.verify(&coin.owner, id), "bad signature");
            spends.push(Spend {
                coin,
                path: self.tree.remove(slot),
                signature: signature.clone(),
            });
        }
        Ok(spends)
    }

    /// Makes a payment's new coins. Those that stay are added here, the rest go to `sent`.
    fn create(
        &mut self,
        payment: &Payment,
        id: &Digest,
        sent: &mut Vec<Coin>,
    ) -> Result<Vec<Option<Path>>> {
        let mut kept = Vec::new();
        for (index, output) in payment.outputs.iter().enumerate() {
            let coin = Coin {
                id: Payment::coin_id(id, index),
                owner: output.owner,
                amount: output.amount,
            };
            if output.crosses {
                self.total -= coin.amount;
                sent.push(coin);
                kept.push(None);
            } else {
                kept.push(Some(self.insert(&coin)?));
            }
        }
        Ok(kept)
    }

    /// Adds the coin but leaves the total alone.
    fn insert(&mut self, coin: &Coin) -> Result<Path> {
        ensure!(
            !self.coins.contains_key(&coin.id),
            "coin id already present"
        );
        let path = self.tree.insert(coin.leaf()?)?;
        self.coins.insert(coin.id, (path.slot, *coin));
        Ok(path)
    }
}

/// A payment is only valid on its own strand, at the crossing it names, until it expires.
fn check_place(payment: &Payment, place: &Place) -> Result<()> {
    ensure!(payment.side == place.side, "wrong side");
    ensure!(payment.strand == place.strand, "wrong strand");
    ensure!(
        payment.crossing == ANY_CROSSING || payment.crossing == place.crossing,
        "wrong crossing"
    );
    ensure!(place.layer <= payment.expiry, "payment has expired");
    Ok(())
}

/// What goes in comes out: inputs = outputs + fee.
fn check_balance(payment: &Payment, spends: &[Spend]) -> Result<()> {
    let mut spent = 0;
    for spend in spends {
        spent = add(spent, spend.coin.amount)?;
    }
    let mut paid = payment.fee;
    for output in &payment.outputs {
        paid = add(paid, output.amount)?;
    }
    ensure!(spent == paid, "payment does not balance");
    Ok(())
}

fn add(a: u64, b: u64) -> Result<u64> {
    a.checked_add(b)
        .filter(|&sum| sum < MAX_INT)
        .context("sum does not fit in 60 bits")
}

/// The digest of the coins a strand sends across. It goes in the header, so both strands' proofs
/// speak of the same coins.
pub fn sent_digest(coins: &[Coin]) -> Result<Digest> {
    ensure!(coins.len() <= MAX_SENT, "too many coins sent across");
    let mut h = EMPTY;
    h[0] = Domain::List.f();
    for coin in coins {
        h = compress(&h, &coin.leaf()?);
    }
    Ok(h)
}

#[cfg(test)]
mod tests;
