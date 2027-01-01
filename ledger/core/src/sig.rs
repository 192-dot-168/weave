//! Winternitz one-time signatures, base 4, under a small Merkle tree. See `SPEC.md`, "Signatures".

use crate::field::{Digest, Domain, F, compress, hash};
use anyhow::{Result, ensure};
use p3_field::{PrimeCharacteristicRing, PrimeField32};

const MESSAGE_DIGITS: usize = 128;
pub const CHAINS: usize = 133;
pub const STEPS: usize = 3;
/// Depth of a wallet's key.
pub const KEY_DEPTH: usize = 3;

/// A chain value or a seed.
pub type Short = [F; 4];

/// The base-4 digits of the message, then those of the checksum, lowest first.
pub fn digits(message: &Digest) -> [u8; CHAINS] {
    let mut out = [0; CHAINS];
    let (body, check) = out.split_at_mut(MESSAGE_DIGITS);
    for (element, x) in body.as_chunks_mut::<16>().0.iter_mut().zip(message) {
        let n = x.as_canonical_u32();
        for (i, d) in element.iter_mut().enumerate() {
            *d = ((n >> (2 * i)) & 3) as u8;
        }
    }
    let sum: u32 = body.iter().map(|&d| STEPS as u32 - u32::from(d)).sum();
    for (i, d) in check.iter_mut().enumerate() {
        *d = ((sum >> (2 * i)) & 3) as u8;
    }
    out
}

fn short(d: Digest) -> Short {
    std::array::from_fn(|i| d[i])
}

pub fn chain_step(x: &Short, seed: &Short, leaf: u32, chain: usize, step: usize) -> Short {
    let mut a = [F::ZERO; 8];
    a[..4].copy_from_slice(x);
    let mut b = [F::ZERO; 8];
    b[..4].copy_from_slice(&[
        Domain::Chain.f(),
        F::from_u32(leaf),
        F::from_usize(chain),
        F::from_usize(step),
    ]);
    b[4..].copy_from_slice(seed);
    short(compress(&a, &b))
}

/// Takes `x` from step `from` of its chain to step `to`.
fn walk(x: Short, seed: &Short, leaf: u32, chain: usize, from: usize, to: usize) -> Short {
    (from..to).fold(x, |x, step| chain_step(&x, seed, leaf, chain, step))
}

pub fn leaf_hash(seed: &Short, leaf: u32, ends: &[Short; CHAINS]) -> Digest {
    let mut data = seed.to_vec();
    data.extend_from_slice(&[F::from_u32(leaf), F::ZERO, F::ZERO, F::ZERO]);
    data.extend_from_slice(ends.as_flattened());
    hash(Domain::OtsKey, &data)
}

pub fn node_hash(left: &Digest, right: &Digest) -> Digest {
    hash(Domain::KeyNode, [*left, *right].as_flattened())
}

pub fn address(seed: &Short, root: &Digest) -> Digest {
    let mut data = seed.to_vec();
    data.extend_from_slice(root);
    hash(Domain::Address, &data)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signature<const D: usize = KEY_DEPTH> {
    pub seed: Short,
    pub leaf: u32,
    pub chains: [Short; CHAINS],
    pub path: [Digest; D],
}

impl<const D: usize> Signature<D> {
    /// The address this signature is valid for, if its leaf exists.
    pub fn signer(&self, message: &Digest) -> Option<Digest> {
        if self.leaf >> D != 0 {
            return None;
        }
        let d = digits(message);
        let ends = std::array::from_fn(|c| {
            let from = usize::from(d[c]);
            walk(self.chains[c], &self.seed, self.leaf, c, from, STEPS)
        });
        let mut node = leaf_hash(&self.seed, self.leaf, &ends);
        for (level, sibling) in self.path.iter().enumerate() {
            node = if (self.leaf >> level) & 1 == 0 {
                node_hash(&node, sibling)
            } else {
                node_hash(sibling, &node)
            };
        }
        Some(address(&self.seed, &node))
    }

    pub fn verify(&self, owner: &Digest, message: &Digest) -> bool {
        self.signer(message) == Some(*owner)
    }
}

fn keygen(master: &Digest, tail: &[F]) -> Short {
    let mut data = master.to_vec();
    data.extend_from_slice(tail);
    short(hash(Domain::KeyGen, &data))
}

fn chain_start(master: &Digest, leaf: u32, chain: usize) -> Short {
    keygen(master, &[F::from_u32(leaf), F::from_usize(chain)])
}

// No Clone or Debug: a copy would reuse leaves, and Debug could print the secret.
/// Can sign `2^D` messages.
pub struct Key<const D: usize = KEY_DEPTH> {
    master: Digest,
    seed: Short,
    /// A heap: the root is at 1, the children of `i` at `2i` and `2i + 1`, leaf `k` at `2^D + k`.
    nodes: Vec<Digest>,
    address: Digest,
    next: u32,
    last: Option<(Digest, u32)>,
}

impl<const D: usize> Key<D> {
    const LEAVES: u32 = 1 << D;

    pub fn new(master: Digest) -> Self {
        let seed = keygen(&master, &[F::from_u32(0xFF_FFFF)]);
        let mut nodes = vec![[F::ZERO; 8]; 2 << D];
        for k in 0..Self::LEAVES {
            let ends =
                std::array::from_fn(|c| walk(chain_start(&master, k, c), &seed, k, c, 0, STEPS));
            nodes[(Self::LEAVES + k) as usize] = leaf_hash(&seed, k, &ends);
        }
        for i in (1..1 << D).rev() {
            nodes[i] = node_hash(&nodes[2 * i], &nodes[2 * i + 1]);
        }
        let address = address(&seed, &nodes[1]);
        Self {
            master,
            seed,
            nodes,
            address,
            next: 0,
            last: None,
        }
    }

    pub fn address(&self) -> Digest {
        self.address
    }

    /// How many more distinct messages this key can sign.
    pub fn remaining(&self) -> u32 {
        Self::LEAVES - self.next
    }

    /// Signing the previous message again gives the same signature and uses no leaf.
    pub fn sign(&mut self, message: &Digest) -> Result<Signature<D>> {
        let leaf = match self.last {
            Some((last, leaf)) if last == *message => leaf,
            _ => {
                ensure!(self.next < Self::LEAVES, "key has no unused leaves");
                let leaf = self.next;
                self.next += 1;
                self.last = Some((*message, leaf));
                leaf
            }
        };
        let d = digits(message);
        let chains = std::array::from_fn(|c| {
            let start = chain_start(&self.master, leaf, c);
            walk(start, &self.seed, leaf, c, 0, usize::from(d[c]))
        });
        let path = std::array::from_fn(|level| {
            self.nodes[(((Self::LEAVES + leaf) >> level) ^ 1) as usize]
        });
        Ok(Signature {
            seed: self.seed,
            leaf,
            chains,
            path,
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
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
            assert_eq!(key.sign(&message).unwrap(), sig);
            assert_eq!(key.remaining(), LEAVES - i - 1);
        }
        assert!(key.sign(&digest(200)).is_err());
        // The previous message can still be signed again.
        assert_eq!(key.sign(&digest(107)).unwrap().leaf, 7);
        assert!(key.sign(&digest(106)).is_err());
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
}
