#![allow(clippy::unwrap_used)]

use super::*;

const LEAVES: u32 = 1 << KEY_DEPTH;

fn digest(n: u32) -> Digest {
    std::array::from_fn(|i| F::from_u32(n.wrapping_mul(0x9E37_79B9).wrapping_add(i as u32)))
}

fn checksum(d: &[u8; CHAINS]) -> u32 {
    d[MESSAGE_DIGITS..]
        .iter()
        .rev()
        .fold(0, |acc, &x| 4 * acc + u32::from(x))
}

#[test]
fn eight_leaves_sign_and_the_ninth_fails() {
    let mut key = Key::<KEY_DEPTH>::new(digest(1));
    let owner = key.address();
    for i in 0..LEAVES {
        let message = digest(100 + i);
        let sig = key.sign(&message).unwrap();
        assert_eq!(sig.leaf, i);
        assert!(sig.verify(&owner, &message));
    }
    assert!(key.sign(&digest(200)).is_err());
}

#[test]
fn any_change_breaks_the_signature() {
    let mut key = Key::<KEY_DEPTH>::new(digest(2));
    let owner = key.address();
    let message = digest(3);
    let sig = key.sign(&message).unwrap();
    assert!(sig.verify(&owner, &message));
    assert!(!sig.verify(&owner, &digest(4)));
    assert!(!sig.verify(&digest(5), &message));

    let broken = |change: fn(&mut Signature)| {
        let mut bad = sig.clone();
        change(&mut bad);
        assert!(!bad.verify(&owner, &message));
    };
    broken(|s| s.seed[0] += F::ONE);
    broken(|s| s.leaf = 1);
    broken(|s| s.chains[0][0] += F::ONE);
    broken(|s| s.chains[CHAINS - 1][3] += F::ONE);
    broken(|s| s.path[0][0] += F::ONE);
    broken(|s| s.path[KEY_DEPTH - 1][7] += F::ONE);

    let mut outside = sig.clone();
    outside.leaf = LEAVES;
    assert_eq!(outside.signer(&message), None);
}

#[test]
fn digits_recombine_and_carry_the_checksum() {
    let mut message = digest(6);
    message[0] = -F::ONE;
    message[1] = F::ZERO;
    let d = digits(&message);
    for (element, x) in d[..MESSAGE_DIGITS].as_chunks::<16>().0.iter().zip(message) {
        let n = element
            .iter()
            .rev()
            .fold(0, |acc, &x| 4 * acc + u32::from(x));
        assert_eq!(n, x.as_canonical_u32());
    }
    let sum: u32 = d[..MESSAGE_DIGITS].iter().map(|&x| 3 - u32::from(x)).sum();
    assert_eq!(checksum(&d), sum);
}

#[test]
fn raising_a_message_digit_lowers_the_checksum() {
    let message = digest(7);
    let d = digits(&message);
    let mut raised = 0;
    for i in 0..MESSAGE_DIGITS {
        if d[i] == 3 {
            continue;
        }
        let mut other = message;
        other[i / 16] += F::from_u32(1 << (2 * (i % 16)));
        // Skip the digits where adding would wrap around p.
        if other[i / 16].as_canonical_u32() < message[i / 16].as_canonical_u32() {
            continue;
        }
        let e = digits(&other);
        assert_eq!(e[i], d[i] + 1);
        assert!(checksum(&e) < checksum(&d));
        raised += 1;
    }
    assert!(raised > 0);
}
