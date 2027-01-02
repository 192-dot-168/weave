//! Hash-based signatures. See `SPEC.md`, "Signatures".
//!
//! The secret is 133 starting values. Hashing each one 3 times gives 133 end values, which are the
//! public part. To sign, the message is read as 133 digits from 0 to 3, and each value is revealed
//! after that many hashes. Anyone can hash the rest of the way and compare the ends. A checksum in
//! the last 5 digits stops a forger from hashing a revealed value further.
//!
//! That is safe only once, so a key is a small Merkle tree of such one-time keys, its leaves.

use crate::crypto::field::{Digest, Domain, F, compress, hash};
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

/// Can sign `2^D` messages, each with a fresh leaf.
// No Clone or Debug: a copy would reuse leaves, and Debug could print the secret.
pub struct Key<const D: usize = KEY_DEPTH> {
    master: Digest,
    seed: Short,
    /// `levels[0]` is the leaves, and each level above is half as long. The last is the root alone.
    levels: Vec<Vec<Digest>>,
    /// The first unused leaf.
    next: u32,
}

impl<const D: usize> Key<D> {
    const LEAVES: u32 = 1 << D;

    pub fn new(master: Digest) -> Self {
        let seed = keygen(&master, &[F::from_u32(0xFF_FFFF)]);
        let leaf = |k| {
            let ends =
                std::array::from_fn(|c| walk(chain_start(&master, k, c), &seed, k, c, 0, STEPS));
            leaf_hash(&seed, k, &ends)
        };
        let mut levels: Vec<Vec<Digest>> = vec![(0..Self::LEAVES).map(leaf).collect()];
        for height in 0..D {
            let pairs = levels[height].chunks(2);
            let above = pairs.map(|pair| node_hash(&pair[0], &pair[1])).collect();
            levels.push(above);
        }
        Self {
            master,
            seed,
            levels,
            next: 0,
        }
    }

    /// What the owner gives out to be paid.
    pub fn address(&self) -> Digest {
        address(&self.seed, &self.levels[D][0])
    }

    pub fn sign(&mut self, message: &Digest) -> Result<Signature<D>> {
        ensure!(self.next < Self::LEAVES, "key has no unused leaves");
        let leaf = self.next;
        self.next += 1;
        let digits = digits(message);
        Ok(Signature {
            seed: self.seed,
            leaf,
            chains: std::array::from_fn(|c| {
                let start = chain_start(&self.master, leaf, c);
                walk(start, &self.seed, leaf, c, 0, usize::from(digits[c]))
            }),
            path: std::array::from_fn(|height| self.levels[height][(leaf as usize >> height) ^ 1]),
        })
    }
}

#[cfg(test)]
mod tests;
