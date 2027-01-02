//! Everyone's keys, and made-up payments to keep the network busy.

use anyhow::{Context, Result};
use p3_field::PrimeCharacteristicRing;
use std::collections::HashMap;
use weave_ledger::crypto::field::Digest;
use weave_ledger::crypto::signature::Key;
use weave_ledger::payment::{ANY_CROSSING, Coin, Output, Payment, Signed};
use weave_ledger::strand::Strand;
use weave_ledger::{F, Pair, Side};

/// Every coin gets a key of its own, found by its address.
#[derive(Default)]
pub struct Wallets {
    keys: HashMap<Digest, Key>,
    counter: u32,
}

impl Wallets {
    /// A digest not used before. Not random: these are not real secrets.
    pub fn fresh_digest(&mut self) -> Digest {
        self.counter += 1;
        std::array::from_fn(|i| F::from_u32(8 * self.counter + i as u32))
    }

    fn fresh_address(&mut self) -> Digest {
        let key = Key::new(self.fresh_digest());
        let address = key.address();
        self.keys.insert(address, key);
        address
    }

    /// An opening coin.
    pub fn coin(&mut self, amount: u64) -> Coin {
        Coin {
            id: self.fresh_digest(),
            owner: self.fresh_address(),
            amount,
        }
    }

    /// At most one payment: a third of the strand's first big enough coin goes to a new address,
    /// usually on the other strand, and the rest is change.
    pub fn payments(
        &mut self,
        chain: &Digest,
        coins: &Strand,
        side: Side,
        strand: Pair<u32>,
        layer: u64,
    ) -> Result<Vec<Signed>> {
        let mut ours = coins
            .coins()
            .filter(|c| c.amount > 10 && self.keys.contains_key(&c.owner));
        let Some(&coin) = ours.next() else {
            return Ok(vec![]);
        };
        let crosses = !(layer + u64::from(strand[side])).is_multiple_of(3);
        let paid = coin.amount / 3;
        let fee = 1;
        let payment = Payment {
            side,
            strand: strand[side],
            crossing: if crosses {
                strand[side.other()]
            } else {
                ANY_CROSSING
            },
            expiry: layer + 3,
            fee,
            inputs: vec![coin.id],
            outputs: vec![
                Output {
                    owner: self.fresh_address(),
                    amount: paid,
                    crosses,
                },
                Output {
                    owner: self.fresh_address(),
                    amount: coin.amount - paid - fee,
                    crosses: false,
                },
            ],
        };
        let key = self.keys.get_mut(&coin.owner);
        let key = key.context("no key for this coin")?;
        let signatures = vec![key.sign(&payment.id(chain)?)?];
        Ok(vec![Signed {
            payment,
            signatures,
        }])
    }
}
