//! A block: one left strand and one right strand, each moved forward by one layer.
//! See `SPEC.md`, "A block".

use crate::crypto::field::{Digest, Domain, F, hash, quad};
use crate::crypto::signature::{Key, Signature};
use crate::crypto::tree::EMPTY;
use crate::lattice::{LATTICE, P, Pair, Side};
use crate::payment::{Coin, Signed};
use crate::strand::{MAX_PAYMENTS, Place, Strand, Trace, sent_digest};
use crate::supply::Supply;
use crate::{REWARD, payment::ANY_CROSSING};
use anyhow::{Context, Result, ensure};
use p3_field::PrimeCharacteristicRing;

/// The authority signs every block, so its key is deeper than a wallet's: 1,024 signatures.
pub const AUTHORITY_DEPTH: usize = 10;
pub type Authority = Key<AUTHORITY_DEPTH>;

/// The public part of a block. Everything that differs between the two strands is a [`Pair`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    /// `t`
    pub layer: u64,
    /// `l` and `r`
    pub strand: Pair<u32>,
    /// The previous block on each strand.
    pub parent: Pair<Digest>,
    /// Each strand's coins after this block.
    pub root: Pair<Digest>,
    /// Each strand's total after this block.
    pub total: Pair<u64>,
    /// The coins each strand sends to the other.
    pub sent: Pair<Digest>,
    /// All the payments.
    pub body: Digest,
}

#[derive(Clone, Debug)]
pub struct Block {
    pub header: Header,
    pub payments: Pair<Vec<Signed>>,
    /// The coins each strand sends to the other.
    pub sent: Pair<Vec<Coin>>,
    pub signature: Signature<AUTHORITY_DEPTH>,
}

/// The first ring, layer 0. Block `l` is the one on left strand `l`.
#[derive(Clone, Debug)]
pub struct Genesis {
    pub authority: Digest,
    pub ring: [Header; P as usize],
}

/// Builds the block that follows `parents`, moving both strands forward.
/// On error the strands are unchanged.
pub fn make(
    chain: Digest,
    authority: &mut Authority,
    parents: Pair<&Header>,
    strands: &mut Pair<Strand>,
    payments: Pair<Vec<Signed>>,
) -> Result<(Block, Pair<Trace>)> {
    let layer = parents[Side::Left].layer + 1;
    let strand = Pair(Side::BOTH.map(|s| parents[s].strand[s]));
    let mut next = strands.clone();

    // Each strand pays, then takes what the other sent.
    let mut pay = |s: Side| next[s].pay(&place(chain, layer, strand, s), &payments[s]);
    let (left_paid, left_sent) = pay(Side::Left)?;
    let (right_paid, right_sent) = pay(Side::Right)?;
    let left_received = next[Side::Left].receive(&right_sent, REWARD)?;
    let right_received = next[Side::Right].receive(&left_sent, REWARD)?;

    let header = Header {
        layer,
        strand,
        parent: Pair([parents[Side::Left].id()?, parents[Side::Right].id()?]),
        root: Pair(Side::BOTH.map(|s| next[s].root())),
        total: Pair(Side::BOTH.map(|s| next[s].total())),
        sent: Pair([sent_digest(&left_sent)?, sent_digest(&right_sent)?]),
        body: body_digest(&chain, &payments)?,
    };
    header.check_position()?;
    ensure!(
        parents[Side::Right].layer + 1 == layer,
        "parents are on different layers"
    );
    let block = Block {
        header,
        payments,
        sent: Pair([left_sent, right_sent]),
        signature: authority.sign(&header.id()?)?,
    };
    *strands = next;
    let traces = Pair([
        Trace {
            payments: left_paid,
            received: left_received,
        },
        Trace {
            payments: right_paid,
            received: right_received,
        },
    ]);
    Ok((block, traces))
}

pub fn place(chain: Digest, layer: u64, strand: Pair<u32>, side: Side) -> Place {
    Place {
        chain,
        layer,
        side,
        strand: strand[side],
        crossing: strand[side.other()],
    }
}

impl Block {
    /// The header's digests match the payments and sent coins that came with it.
    pub fn check_contents(&self, chain: &Digest) -> Result<()> {
        ensure!(
            body_digest(chain, &self.payments)? == self.header.body,
            "body does not match the header"
        );
        for s in Side::BOTH {
            ensure!(
                sent_digest(&self.sent[s])? == self.header.sent[s],
                "sent coins do not match the header"
            );
        }
        Ok(())
    }
}

impl Header {
    /// The layout that is hashed, as in the spec.
    pub fn elements(&self) -> Result<[F; 72]> {
        let [l, r] = self.strand.0;
        ensure!(
            l < ANY_CROSSING && r < ANY_CROSSING,
            "strand number out of range"
        );
        let mut out = Vec::new();
        out.extend(quad(self.layer)?);
        out.extend([F::from_u32(l), F::from_u32(r), F::ZERO, F::ZERO]);
        out.extend(self.parent.0.as_flattened());
        out.extend(self.root.0.as_flattened());
        out.extend(quad(self.total[Side::Left])?);
        out.extend(quad(self.total[Side::Right])?);
        out.extend(self.sent.0.as_flattened());
        out.extend(self.body);
        out.try_into().ok().context("a header is not 72 elements")
    }

    /// The block's id. The authority signs it, and the next blocks name it as their parent.
    pub fn id(&self) -> Result<Digest> {
        Ok(hash(Domain::Header, &self.elements()?))
    }

    /// The block is at a real `(l, r, t)`.
    pub fn check_position(&self) -> Result<()> {
        let [l, r] = self.strand.0;
        ensure!(
            LATTICE.cross(self.layer, l, r),
            "strands {l} and {r} do not cross at layer {}",
            self.layer
        );
        Ok(())
    }

    /// One strand as of this block, in the form strand proofs use: `[side, strand, block id, chain]`.
    pub fn state(&self, side: Side, chain: &Digest) -> Result<Vec<F>> {
        let mut out = vec![F::from_usize(side as usize), F::from_u32(self.strand[side])];
        out.extend(self.id()?);
        out.extend(chain);
        Ok(out)
    }
}

fn body_digest(chain: &Digest, payments: &Pair<Vec<Signed>>) -> Result<Digest> {
    let mut ids = [[EMPTY; MAX_PAYMENTS]; 2];
    for side in Side::BOTH {
        ensure!(payments[side].len() <= MAX_PAYMENTS, "too many payments");
        for (i, signed) in payments[side].iter().enumerate() {
            ids[side as usize][i] = signed.payment.id(chain)?;
        }
    }
    Ok(hash(Domain::Body, ids.as_flattened().as_flattened()))
}

impl Genesis {
    /// Takes the strands' opening states, left and right, each in order of strand number.
    pub fn new(authority: Digest, strands: &Pair<[Strand; P as usize]>) -> Self {
        let ring = std::array::from_fn(|l| {
            let strand = Pair([l as u32, LATTICE.partner(0, l as u32)]);
            let at = |side: Side| &strands[side][strand[side] as usize];
            Header {
                layer: 0,
                strand,
                parent: Pair([EMPTY; 2]),
                root: Pair(Side::BOTH.map(|s| at(s).root())),
                total: Pair(Side::BOTH.map(|s| at(s).total())),
                sent: Pair([EMPTY; 2]),
                body: EMPTY,
            }
        });
        Self { authority, ring }
    }

    /// The digest that names this chain.
    pub fn chain(&self) -> Result<Digest> {
        let mut data = self.authority.to_vec();
        for header in &self.ring {
            data.extend(header.id()?);
        }
        Ok(hash(Domain::Genesis, &data))
    }

    /// The genesis block on this strand.
    pub fn header(&self, side: Side, strand: u32) -> &Header {
        let left = match side {
            Side::Left => strand,
            Side::Right => LATTICE.partner(0, strand),
        };
        &self.ring[left as usize]
    }

    pub fn supply(&self) -> Supply {
        Supply {
            genesis: self.ring.iter().flat_map(|h| h.total.0).sum(),
            reward: REWARD,
        }
    }
}
