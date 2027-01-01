//! Payments and the state of one strand. See `SPEC.md`, "Coins", "Payments" and "A block".

use crate::Side;
use crate::field::{Digest, Domain, F, MAX_INT, compress, hash, limbs, quad};
use crate::sig::Signature;
use crate::tree::{EMPTY, Path, Tree};
use anyhow::{Context, Result, ensure};
use p3_field::PrimeCharacteristicRing;
use std::collections::BTreeMap;

pub const MAX_INPUTS: usize = 2;
pub const MAX_OUTPUTS: usize = 4;
pub const MAX_PAYMENTS: usize = 4;
pub const MAX_SENT: usize = 8;
/// The crossing strand of a payment that sends nothing across.
pub const ANY_CROSSING: u32 = 0xFF_FFFF;

fn check_amount(amount: u64) -> Result<()> {
    ensure!(amount > 0 && amount < MAX_INT, "amount out of range");
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Coin {
    pub id: Digest,
    pub owner: Digest,
    pub amount: u64,
}

impl Coin {
    pub fn leaf(&self) -> Result<Digest> {
        check_amount(self.amount)?;
        let mut data = [self.id, self.owner].concat();
        data.extend(quad(self.amount)?);
        Ok(hash(Domain::Coin, &data))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Output {
    pub owner: Digest,
    pub amount: u64,
    pub crosses: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Payment {
    pub side: Side,
    pub strand: u32,
    pub crossing: u32,
    pub expiry: u64,
    pub fee: u64,
    pub inputs: Vec<Digest>,
    pub outputs: Vec<Output>,
}

impl Payment {
    /// The digest every spender signs. Fails if the payment is malformed.
    pub fn id(&self, chain: &Digest) -> Result<Digest> {
        ensure!(
            (1..=MAX_INPUTS).contains(&self.inputs.len()),
            "wrong number of inputs"
        );
        ensure!(
            (1..=MAX_OUTPUTS).contains(&self.outputs.len()),
            "wrong number of outputs"
        );
        for (i, input) in self.inputs.iter().enumerate() {
            ensure!(!self.inputs[..i].contains(input), "duplicate input");
        }
        ensure!(self.strand < ANY_CROSSING, "strand number out of range");
        ensure!(self.crossing <= ANY_CROSSING, "crossing out of range");
        ensure!(
            self.outputs.iter().any(|o| o.crosses) == (self.crossing != ANY_CROSSING),
            "a crossing strand is named exactly when an output crosses"
        );

        let mut data = chain.to_vec();
        data.extend([
            F::from_usize(self.side as usize),
            F::from_u32(self.strand),
            F::from_u32(self.crossing),
            F::ZERO,
        ]);
        data.extend(quad(self.expiry)?);
        data.extend(quad(self.fee)?);
        data.extend([F::ZERO; 4]);
        for i in 0..MAX_INPUTS {
            data.extend(self.inputs.get(i).copied().unwrap_or(EMPTY));
        }
        for i in 0..MAX_OUTPUTS {
            match self.outputs.get(i) {
                Some(o) => {
                    check_amount(o.amount)?;
                    data.extend(o.owner);
                    data.extend(limbs(o.amount)?);
                    data.push(if o.crosses { F::TWO } else { F::ONE });
                }
                None => data.extend([F::ZERO; 12]),
            }
        }
        Ok(hash(Domain::Payment, &data))
    }

    /// The id of the coin made by output `index`.
    pub fn coin_id(payment_id: &Digest, index: usize) -> Digest {
        let mut data = payment_id.to_vec();
        data.extend([F::from_usize(index), F::ZERO, F::ZERO, F::ZERO]);
        hash(Domain::CoinId, &data)
    }
}

/// A payment with `signatures[i]` by the owner of `inputs[i]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signed {
    pub payment: Payment,
    pub signatures: Vec<Signature>,
}

/// Where a block sits, as far as one strand cares.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub chain: Digest,
    pub layer: u64,
    pub side: Side,
    pub strand: u32,
    pub crossing: u32,
}

#[derive(Clone, Debug)]
pub struct Spend {
    pub coin: Coin,
    /// The path just before the coin was removed.
    pub path: Path,
    pub signature: Signature,
}

#[derive(Clone, Debug)]
pub struct Trace {
    pub payments: Vec<PaymentTrace>,
    /// Each with the path of its empty slot just before insertion.
    pub received: Vec<(Coin, Path)>,
}

#[derive(Clone, Debug)]
pub struct PaymentTrace {
    pub payment: Payment,
    pub id: Digest,
    pub spends: Vec<Spend>,
    /// One per output: the path of its slot if it stays, `None` if it crosses.
    pub kept: Vec<Option<Path>>,
}

#[derive(Clone)]
pub struct Strand {
    /// Coins by id, with their slots.
    coins: BTreeMap<Digest, (u32, Coin)>,
    tree: Tree,
    total: u64,
}

fn add(a: u64, b: u64) -> Result<u64> {
    a.checked_add(b)
        .filter(|&sum| sum < MAX_INT)
        .context("sum does not fit in 60 bits")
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

    pub fn root(&self) -> Digest {
        self.tree.root()
    }

    pub fn total(&self) -> u64 {
        self.total
    }

    /// Fees and rewards: what the total holds beyond the coins.
    pub fn pot(&self) -> u64 {
        self.total - self.coins().map(|c| c.amount).sum::<u64>()
    }

    pub fn coin(&self, id: &Digest) -> Option<&Coin> {
        self.coins.get(id).map(|(_, coin)| coin)
    }

    pub fn coins(&self) -> impl Iterator<Item = &Coin> {
        self.coins.values().map(|(_, coin)| coin)
    }

    /// Step 1 of a block. Returns the evidence and the coins sent across, in order.
    pub fn pay(
        &mut self,
        place: &Place,
        payments: &[Signed],
    ) -> Result<(Vec<PaymentTrace>, Vec<Coin>)> {
        ensure!(payments.len() <= MAX_PAYMENTS, "too many payments");
        let mut next = self.clone();
        let mut sent = Vec::new();
        let traces = payments
            .iter()
            .map(|signed| next.apply(place, signed, &mut sent))
            .collect::<Result<_>>()?;
        *self = next;
        Ok((traces, sent))
    }

    /// Steps 2 and 3.
    pub fn receive(&mut self, coins: &[Coin], reward: u64) -> Result<Vec<(Coin, Path)>> {
        ensure!(coins.len() <= MAX_SENT, "too many coins received");
        let mut next = self.clone();
        let mut received = Vec::with_capacity(coins.len());
        for coin in coins {
            received.push((*coin, next.insert(coin)?));
            next.total = add(next.total, coin.amount)?;
        }
        next.total = add(next.total, reward)?;
        *self = next;
        Ok(received)
    }

    /// Adds the coin to the tree, leaving the total alone.
    fn insert(&mut self, coin: &Coin) -> Result<Path> {
        ensure!(
            !self.coins.contains_key(&coin.id),
            "coin id already present"
        );
        let path = self.tree.insert(coin.leaf()?)?;
        self.coins.insert(coin.id, (path.slot, *coin));
        Ok(path)
    }

    /// May leave `self` half changed on error, so only `pay` calls it, on a clone.
    fn apply(
        &mut self,
        place: &Place,
        signed: &Signed,
        sent: &mut Vec<Coin>,
    ) -> Result<PaymentTrace> {
        let Signed {
            payment,
            signatures,
        } = signed;
        let id = payment.id(&place.chain)?;
        ensure!(payment.side == place.side, "wrong side");
        ensure!(payment.strand == place.strand, "wrong strand");
        ensure!(
            payment.crossing == ANY_CROSSING || payment.crossing == place.crossing,
            "wrong crossing"
        );
        ensure!(place.layer <= payment.expiry, "payment has expired");
        ensure!(
            signatures.len() == payment.inputs.len(),
            "one signature per input is needed"
        );

        let mut spends = Vec::with_capacity(signatures.len());
        let mut spent = 0;
        for (input, signature) in payment.inputs.iter().zip(signatures) {
            let (slot, coin) = self.coins.remove(input).context("unknown coin")?;
            ensure!(signature.verify(&coin.owner, &id), "bad signature");
            spent = add(spent, coin.amount)?;
            spends.push(Spend {
                coin,
                path: self.tree.set(slot, EMPTY),
                signature: signature.clone(),
            });
        }

        let mut paid = payment.fee;
        for output in &payment.outputs {
            paid = add(paid, output.amount)?;
        }
        ensure!(spent == paid, "payment does not balance");

        let mut kept = Vec::with_capacity(payment.outputs.len());
        for (index, output) in payment.outputs.iter().enumerate() {
            let coin = Coin {
                id: Payment::coin_id(&id, index),
                owner: output.owner,
                amount: output.amount,
            };
            if output.crosses {
                ensure!(sent.len() < MAX_SENT, "too many coins sent across");
                self.total -= coin.amount;
                sent.push(coin);
                kept.push(None);
            } else {
                kept.push(Some(self.insert(&coin)?));
            }
        }

        Ok(PaymentTrace {
            payment: payment.clone(),
            id,
            spends,
            kept,
        })
    }
}

/// The crossing list digest.
pub fn list_digest(coins: &[Coin]) -> Result<Digest> {
    ensure!(coins.len() <= MAX_SENT, "crossing list is too long");
    let mut h = EMPTY;
    h[0] = Domain::List.f();
    for coin in coins {
        h = compress(&h, &coin.leaf()?);
    }
    Ok(h)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::sig::Key;

    const CHAIN: Digest = [F::ONE; 8];
    const PLACE: Place = Place {
        chain: CHAIN,
        layer: 10,
        side: Side::Left,
        strand: 3,
        crossing: 5,
    };

    // A fresh key each time, so that tests never run out of leaves.
    fn key(who: u32) -> Key {
        Key::new([F::from_u32(who); 8])
    }

    fn coin(n: u32, who: u32, amount: u64) -> Coin {
        Coin {
            id: [F::from_u32(1000 + n); 8],
            owner: key(who).address(),
            amount,
        }
    }

    fn out(who: u32, amount: u64, crosses: bool) -> Output {
        Output {
            owner: key(who).address(),
            amount,
            crosses,
        }
    }

    fn payment(inputs: &[Digest], fee: u64, outputs: &[Output]) -> Payment {
        let crosses = outputs.iter().any(|o| o.crosses);
        Payment {
            side: PLACE.side,
            strand: PLACE.strand,
            crossing: if crosses {
                PLACE.crossing
            } else {
                ANY_CROSSING
            },
            expiry: PLACE.layer,
            fee,
            inputs: inputs.to_vec(),
            outputs: outputs.to_vec(),
        }
    }

    fn sign_on(chain: &Digest, who: u32, payment: Payment) -> Signed {
        // A malformed payment has no id; `pay` rejects it before looking at signatures.
        let id = payment.id(chain).unwrap_or(EMPTY);
        let signatures = payment
            .inputs
            .iter()
            .map(|_| key(who).sign(&id).unwrap())
            .collect();
        Signed {
            payment,
            signatures,
        }
    }

    fn sign(who: u32, payment: Payment) -> Signed {
        sign_on(&CHAIN, who, payment)
    }

    fn strand() -> Strand {
        Strand::new(&[coin(0, 1, 100), coin(1, 1, 50), coin(2, 2, 7)]).unwrap()
    }

    fn rejected(payments: &[Signed]) {
        let mut s = strand();
        let (root, total) = (s.root(), s.total());
        assert!(s.pay(&PLACE, payments).is_err());
        assert_eq!((s.root(), s.total(), s.pot()), (root, total, 0));
    }

    #[test]
    fn change_stays_crossing_leaves_and_the_fee_goes_to_the_pot() {
        let mut s = strand();
        let input = coin(0, 1, 100).id;
        let p = payment(&[input], 3, &[out(1, 60, false), out(2, 37, true)]);
        let old_root = s.root();
        let (traces, sent) = s.pay(&PLACE, &[sign(1, p)]).unwrap();

        let id = traces[0].id;
        let change = Payment::coin_id(&id, 0);
        assert_eq!(s.coin(&input), None);
        assert_eq!(s.coin(&change).unwrap().amount, 60);
        assert_eq!(s.coin(&Payment::coin_id(&id, 1)), None);
        assert_eq!(sent.len(), 1);
        assert_eq!((sent[0].id, sent[0].amount), (Payment::coin_id(&id, 1), 37));
        assert_eq!((s.total(), s.pot()), (157 - 37, 3));
        assert_ne!(s.root(), old_root);
        let remaining: Vec<Coin> = s.coins().copied().collect();
        let mut tree = Tree::new();
        // The change took the slot the spent coin left.
        for c in [*s.coin(&change).unwrap(), coin(1, 1, 50), coin(2, 2, 7)] {
            assert!(remaining.contains(&c));
            tree.insert(c.leaf().unwrap()).unwrap();
        }
        assert_eq!(s.root(), tree.root());
    }

    #[test]
    fn every_recorded_path_replays_from_the_old_root_to_the_new() {
        let mut s = strand();
        let mut root = s.root();
        let first = sign(
            1,
            payment(
                &[coin(0, 1, 100).id, coin(1, 1, 50).id],
                1,
                &[out(1, 90, false), out(2, 40, true), out(1, 19, false)],
            ),
        );
        let change = Payment::coin_id(&first.payment.id(&CHAIN).unwrap(), 0);
        let second = sign(1, payment(&[change], 0, &[out(2, 90, false)]));
        let (payments, sent) = s.pay(&PLACE, &[first, second]).unwrap();
        let received = s.receive(&[coin(9, 2, 11)], 5).unwrap();
        let trace = Trace { payments, received };

        let mut replay = |path: &Path, before: Digest, after: Digest| {
            assert_eq!(path.root(&before), root);
            root = path.root(&after);
        };
        for p in &trace.payments {
            for spend in &p.spends {
                assert!(spend.signature.verify(&spend.coin.owner, &p.id));
                replay(&spend.path, spend.coin.leaf().unwrap(), EMPTY);
            }
            assert_eq!(p.kept.len(), p.payment.outputs.len());
            for (i, (path, o)) in p.kept.iter().zip(&p.payment.outputs).enumerate() {
                assert_eq!(path.is_none(), o.crosses);
                if let Some(path) = path {
                    let new = Coin {
                        id: Payment::coin_id(&p.id, i),
                        owner: o.owner,
                        amount: o.amount,
                    };
                    replay(path, EMPTY, new.leaf().unwrap());
                }
            }
        }
        for (c, path) in &trace.received {
            replay(path, EMPTY, c.leaf().unwrap());
        }
        assert_eq!(root, s.root());
        assert_eq!(sent.len(), 1);
        assert_eq!(s.total(), 157 - 40 + 11 + 5);
        assert_eq!(s.pot(), 1 + 5);
    }

    #[test]
    fn bad_payments_change_nothing() {
        let a = coin(0, 1, 100).id;
        let good = payment(&[a], 1, &[out(2, 99, false)]);
        let crossing = payment(&[a], 1, &[out(2, 99, true)]);
        assert!(strand().pay(&PLACE, &[sign(1, good.clone())]).is_ok());
        assert!(strand().pay(&PLACE, &[sign(1, crossing.clone())]).is_ok());

        let with = |base: &Payment, change: fn(&mut Payment)| {
            let mut p = base.clone();
            change(&mut p);
            rejected(&[sign(1, p)]);
        };
        rejected(&[sign(2, good.clone())]);
        let mut tampered = sign(1, good.clone());
        tampered.payment.outputs[0].owner = key(3).address();
        rejected(&[tampered]);
        let mut unsigned = sign(1, good.clone());
        unsigned.signatures.clear();
        rejected(&[unsigned]);
        with(&good, |p| p.inputs[0][0] += F::ONE);
        with(&good, |p| {
            p.inputs.push(p.inputs[0]);
            p.outputs[0].amount = 199;
        });
        with(&good, |p| p.fee = 2);
        with(&good, |p| p.fee = 0);
        with(&good, |p| {
            p.outputs.push(Output {
                amount: 0,
                ..p.outputs[0]
            });
        });
        with(&good, |p| p.outputs[0].amount = MAX_INT);
        with(&good, |p| p.expiry -= 1);
        with(&good, |p| p.strand += 1);
        with(&good, |p| p.side = Side::Right);
        with(&good, |p| p.crossing = PLACE.crossing);
        with(&crossing, |p| p.crossing += 1);
        with(&crossing, |p| p.crossing = ANY_CROSSING);
        rejected(&[sign_on(&[F::TWO; 8], 1, good.clone())]);
        // The first payment is fine, and is undone with the second.
        rejected(&[
            sign(1, good),
            sign(1, payment(&[a], 0, &[out(2, 100, false)])),
        ]);
    }

    #[test]
    fn a_block_has_limits_on_payments_and_sent_coins() {
        let coins: Vec<Coin> = (0..5).map(|n| coin(n, 1, 4)).collect();
        let pays = |n: usize, outputs: &[Output]| -> Vec<Signed> {
            coins[..n]
                .iter()
                .map(|c| sign(1, payment(&[c.id], 4 - outputs.len() as u64, outputs)))
                .collect()
        };
        let mut s = Strand::new(&coins).unwrap();
        let root = s.root();
        assert!(s.pay(&PLACE, &pays(5, &[out(2, 1, false)])).is_err());
        assert!(s.pay(&PLACE, &pays(3, &[out(2, 1, true); 3])).is_err());
        assert_eq!((s.root(), s.total()), (root, 20));
        let (_, sent) = s.pay(&PLACE, &pays(4, &[out(2, 1, true); 2])).unwrap();
        assert_eq!(sent.len(), MAX_SENT);
        assert!(list_digest(&sent).is_ok());
        assert!(list_digest(&[sent[0]; MAX_SENT + 1]).is_err());
    }

    #[test]
    fn bad_coins_are_not_received() {
        let mut s = strand();
        let (root, total) = (s.root(), s.total());
        let new = coin(9, 2, 1);
        assert!(s.receive(&[new, coin(0, 2, 1)], 0).is_err());
        assert!(s.receive(&[new, new], 0).is_err());
        assert!(s.receive(&[coin(9, 2, 0)], 0).is_err());
        assert!(s.receive(&[new], MAX_INT - total - 1).is_err());
        assert_eq!((s.root(), s.total()), (root, total));
        assert!(Strand::new(&[new, new]).is_err());
    }
}
