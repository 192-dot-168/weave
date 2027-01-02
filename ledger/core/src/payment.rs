//! Coins, and the payments that move them. See `SPEC.md`, "Coins" and "Payments".

use crate::Side;
use crate::crypto::field::{Digest, Domain, F, MAX_INT, hash, limbs, quad};
use crate::crypto::signature::Signature;
use crate::crypto::tree::EMPTY;
use anyhow::{Result, ensure};
use p3_field::PrimeCharacteristicRing;

pub const MAX_INPUTS: usize = 2;
pub const MAX_OUTPUTS: usize = 4;
/// Named as the crossing strand by a payment that sends nothing across.
pub const ANY_CROSSING: u32 = 0xFF_FFFF;

/// Amounts are 1 to 2^60 - 1.
fn check_amount(amount: u64) -> Result<()> {
    ensure!(amount > 0 && amount < MAX_INT, "amount out of range");
    Ok(())
}

/// Money on a strand. The id comes from the payment that made the coin, so it never repeats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Coin {
    pub id: Digest,
    /// The address whose signature spends it.
    pub owner: Digest,
    pub amount: u64,
}

impl Coin {
    /// What the coin tree stores for this coin.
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
    /// Whether the new coin goes to the strand being crossed, or stays on the payer's strand.
    pub crosses: bool,
}

/// Spends coins that are all on one strand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Payment {
    /// The strand the coins are on.
    pub side: Side,
    pub strand: u32,
    /// The strand that gets the outputs that cross, or [`ANY_CROSSING`] if none do.
    pub crossing: u32,
    /// The last layer where the payment is valid.
    pub expiry: u64,
    /// Goes to the strand's pot.
    pub fee: u64,
    /// Ids of the coins spent.
    pub inputs: Vec<Digest>,
    pub outputs: Vec<Output>,
}

impl Payment {
    /// The digest every spender signs. Fails if the payment is malformed.
    pub fn id(&self, chain: &Digest) -> Result<Digest> {
        self.check_form()?;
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

    /// The rules that need nothing but the payment itself.
    fn check_form(&self) -> Result<()> {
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
        Ok(())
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
