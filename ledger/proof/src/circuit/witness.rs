//! What the prover knows about one block on one strand, padded to the circuit's fixed size.
//!
//! This is the record that `Strand::pay` and `Strand::receive` left, rearranged. Nothing here is
//! trusted: if it is wrong, the circuit's equations don't hold.

use anyhow::{Context, Result, ensure};
use p3_field::PrimeCharacteristicRing;
use weave_ledger::block::Header;
use weave_ledger::crypto::field::LIMB_BITS;
use weave_ledger::crypto::signature::{CHAINS, KEY_DEPTH, Signature};
use weave_ledger::crypto::tree::{DEPTH, Path};
use weave_ledger::payment::{ANY_CROSSING, Coin, MAX_INPUTS, MAX_OUTPUTS};
use weave_ledger::strand::{MAX_PAYMENTS, MAX_SENT, PaymentTrace, Trace};
use weave_ledger::{Digest, F, REWARD, Side};

const ZERO: Digest = [F::ZERO; 8];
const NO_PATH: Path = Path {
    slot: 0,
    siblings: [ZERO; DEPTH],
};
const NO_COIN: Coin = Coin {
    id: ZERO,
    owner: ZERO,
    amount: 0,
};

/// A coin spent.
#[derive(Clone)]
pub struct Input {
    pub used: bool,
    pub coin: Coin,
    pub path: Path,
    pub signature: Signature,
}

/// A coin made. Unused if it neither stays nor crosses.
#[derive(Clone)]
pub struct Made {
    pub stays: bool,
    pub crosses: bool,
    pub owner: Digest,
    pub amount: u64,
    pub path: Path,
}

#[derive(Clone)]
pub struct Paid {
    pub any_crossing: bool,
    pub expiry: u64,
    pub fee: u64,
    pub inputs: [Input; MAX_INPUTS],
    pub outputs: [Made; MAX_OUTPUTS],
}

#[derive(Clone)]
pub struct Received {
    pub used: bool,
    pub coin: Coin,
    pub path: Path,
}

#[derive(Clone)]
pub struct Witness {
    pub chain: Digest,
    pub side: Side,
    /// The previous block on this strand, and the one being proved.
    pub old: Header,
    pub new: Header,
    pub old_elements: [F; 72],
    pub new_elements: [F; 72],
    pub payments: [Paid; MAX_PAYMENTS],
    pub received: [Received; MAX_SENT],
}

/// Exactly `N` items, with `none` in the unused places.
fn pad<T: Clone, const N: usize>(items: impl IntoIterator<Item = T>, none: T) -> Result<[T; N]> {
    let mut out: [T; N] = std::array::from_fn(|_| none.clone());
    for (i, item) in items.into_iter().enumerate() {
        *out.get_mut(i).context("too many items for the circuit")? = item;
    }
    Ok(out)
}

fn paid(trace: &PaymentTrace) -> Result<Paid> {
    let p = &trace.payment;
    ensure!(
        p.outputs.len() == trace.kept.len(),
        "a path per output is needed"
    );
    Ok(Paid {
        any_crossing: p.crossing == ANY_CROSSING,
        expiry: p.expiry,
        fee: p.fee,
        inputs: pad(
            trace.spends.iter().map(|s| Input {
                used: true,
                coin: s.coin,
                path: s.path.clone(),
                signature: s.signature.clone(),
            }),
            no_input(),
        )?,
        outputs: pad(
            p.outputs.iter().zip(&trace.kept).map(|(o, path)| Made {
                stays: !o.crosses,
                crosses: o.crosses,
                owner: o.owner,
                amount: o.amount,
                path: path.clone().unwrap_or(NO_PATH),
            }),
            NO_OUTPUT,
        )?,
    })
}

const NO_OUTPUT: Made = Made {
    stays: false,
    crosses: false,
    owner: ZERO,
    amount: 0,
    path: NO_PATH,
};

fn no_input() -> Input {
    Input {
        used: false,
        coin: NO_COIN,
        path: NO_PATH,
        signature: Signature {
            seed: [F::ZERO; 4],
            leaf: 0,
            chains: [[F::ZERO; 4]; CHAINS],
            path: [ZERO; KEY_DEPTH],
        },
    }
}

impl Witness {
    pub fn new(chain: Digest, side: Side, old: Header, new: Header, trace: &Trace) -> Result<Self> {
        let nothing = Paid {
            any_crossing: true,
            expiry: new.layer,
            fee: 0,
            inputs: std::array::from_fn(|_| no_input()),
            outputs: [NO_OUTPUT; MAX_OUTPUTS],
        };
        let payments = trace
            .payments
            .iter()
            .map(paid)
            .collect::<Result<Vec<_>>>()?;
        let received = trace.received.iter().map(|(coin, path)| Received {
            used: true,
            coin: *coin,
            path: path.clone(),
        });
        Ok(Self {
            chain,
            side,
            old_elements: old.elements()?,
            new_elements: new.elements()?,
            old,
            new,
            payments: pad(payments, nothing)?,
            received: pad(
                received,
                Received {
                    used: false,
                    coin: NO_COIN,
                    path: NO_PATH,
                },
            )?,
        })
    }

    /// `[state before, state after, 1]`
    pub fn statement(&self) -> Result<Vec<F>> {
        let mut out = self.old.state(self.side, &self.chain)?;
        out.extend(self.new.state(self.side, &self.chain)?);
        out.push(F::ONE);
        Ok(out)
    }

    /// old total - sent + received + reward - new total, limb by limb.
    pub fn total_sum(&self) -> [i64; 3] {
        let sent = self
            .payments
            .iter()
            .flat_map(|p| &p.outputs)
            .filter(|o| o.crosses);
        let got = self.received.iter().filter(|r| r.used);
        let mut terms = vec![
            (1, self.old.total[self.side]),
            (1, REWARD),
            (-1, self.new.total[self.side]),
        ];
        terms.extend(sent.map(|o| (-1, o.amount)));
        terms.extend(got.map(|r| (1, r.coin.amount)));
        sum(&terms)
    }
}

impl Paid {
    /// inputs - outputs - fee, limb by limb.
    pub fn balance(&self) -> [i64; 3] {
        let mut terms = vec![(-1, self.fee)];
        terms.extend(
            self.inputs
                .iter()
                .filter(|i| i.used)
                .map(|i| (1, i.coin.amount)),
        );
        terms.extend(
            self.outputs
                .iter()
                .filter(|o| o.stays || o.crosses)
                .map(|o| (-1, o.amount)),
        );
        sum(&terms)
    }
}

/// Adds up integers, each with a sign, keeping the three limbs separate.
pub fn sum(terms: &[(i64, u64)]) -> [i64; 3] {
    std::array::from_fn(|i| {
        let limb = |n: u64| (n >> (LIMB_BITS as usize * i) & ((1 << LIMB_BITS) - 1)) as i64;
        terms.iter().map(|&(sign, n)| sign * limb(n)).sum()
    })
}
