#![allow(clippy::unwrap_used)]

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
