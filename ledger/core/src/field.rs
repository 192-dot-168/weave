//! Field elements, the compression function and the one hash built on it.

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
    Secret = 12,
    Ticket = 13,
    Mix = 14,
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

/// A digest as 32 bytes, for display and for files.
pub fn to_bytes(d: &Digest) -> [u8; 32] {
    let mut out = [0; 32];
    for (chunk, x) in out.as_chunks_mut::<4>().0.iter_mut().zip(d) {
        *chunk = x.as_canonical_u32().to_le_bytes();
    }
    out
}

/// The first four bytes of a digest, for logs.
pub fn short(d: &Digest) -> String {
    to_bytes(d)[..4]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use p3_field::PrimeField64;

    #[test]
    fn the_hash_separates_domains_lengths_and_padding() {
        let one = [F::ONE];
        let padded = [F::ONE, F::ZERO];
        assert_ne!(hash(Domain::Coin, &one), hash(Domain::Body, &one));
        assert_ne!(hash(Domain::Coin, &one), hash(Domain::Coin, &padded));
        assert_ne!(hash(Domain::Coin, &[]), hash(Domain::Coin, &[F::ZERO]));
        assert_ne!(
            compress(&[F::ONE; 8], &[F::ZERO; 8]),
            compress(&[F::ZERO; 8], &[F::ONE; 8])
        );
    }

    #[test]
    fn limbs_cover_exactly_sixty_bits() {
        let n = MAX_INT - 1;
        let back = limbs(n)
            .unwrap()
            .iter()
            .rev()
            .fold(0, |acc, x| (acc << 20) | x.as_canonical_u64());
        assert_eq!(back, n);
        assert!(limbs(MAX_INT).is_err());
    }
}
