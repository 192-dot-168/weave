//! Field elements, and the one hash everything uses.
//!
//! The hash is Poseidon2, which is slow to compute but cheap to prove. It works on field elements
//! rather than bytes, so everything hashed is first laid out as a list of them.

use anyhow::{Result, ensure};
use p3_field::{PrimeCharacteristicRing, PrimeField32};
use p3_koala_bear::{KoalaBear, Poseidon2KoalaBear, default_koalabear_poseidon2_16};
use p3_symmetric::Permutation;
use std::sync::LazyLock;

pub type F = KoalaBear;
pub type Digest = [F; 8];

/// What a hash is for, so that no two uses can be confused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Domain {
    Chain = 1,
    OtsKey = 2,
    KeyNode = 3,
    Address = 4,
    Coin = 6,
    Payment = 7,
    CoinId = 8,
    List = 9,
    Header = 10,
    Body = 11,
    Genesis = 15,
    KeyGen = 16,
}

impl Domain {
    pub fn f(self) -> F {
        F::from_u32(self as u32)
    }
}

static PERM: LazyLock<Poseidon2KoalaBear<16>> = LazyLock::new(default_koalabear_poseidon2_16);

/// `perm(a || b)[i] + a[i]`. Adding `a` back is what makes this one-way.
pub fn compress(a: &Digest, b: &Digest) -> Digest {
    let mut state = [F::ZERO; 16];
    state[..8].copy_from_slice(a);
    state[8..].copy_from_slice(b);
    PERM.permute_mut(&mut state);
    std::array::from_fn(|i| state[i] + a[i])
}

/// Hashes `data` under `domain`. The length is part of the hash.
pub fn hash(domain: Domain, data: &[F]) -> Digest {
    let mut h = [F::ZERO; 8];
    h[0] = domain.f();
    h[1] = F::from_usize(data.len());
    for i in 0..data.len().div_ceil(8).max(1) {
        let block = std::array::from_fn(|j| data.get(8 * i + j).copied().unwrap_or(F::ZERO));
        h = compress(&h, &block);
    }
    h
}

pub const LIMB_BITS: u32 = 20;
/// Integers in the ledger are below this.
pub const MAX_INT: u64 = 1 << (3 * LIMB_BITS);

/// Three 20-bit limbs, lowest first.
pub fn limbs(n: u64) -> Result<[F; 3]> {
    ensure!(n < MAX_INT, "integer does not fit in 60 bits");
    Ok(std::array::from_fn(|i| {
        F::from_u64((n >> (LIMB_BITS * i as u32)) & ((1 << LIMB_BITS) - 1))
    }))
}

/// An integer as a group of four: its limbs and a zero.
pub fn quad(n: u64) -> Result<[F; 4]> {
    let [a, b, c] = limbs(n)?;
    Ok([a, b, c, F::ZERO])
}

/// The first element of a digest in hex, for logs and tests.
pub fn short(d: &Digest) -> String {
    format!("{:08x}", d[0].as_canonical_u32())
}

#[cfg(test)]
mod tests;
