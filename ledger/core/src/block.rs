//! Making and checking blocks. See `SPEC.md`, "A block" and "The lattice".

use crate::field::{Digest, Domain, F, hash};
use crate::header::{Header, Lattice, Supply};
use crate::sig::{Key, Signature};
use crate::strand::{Coin, MAX_PAYMENTS, Place, Signed, Strand, Trace, list_digest};
use crate::tree::EMPTY;
use crate::{Pair, REWARD, Side};
use anyhow::{Result, ensure};

/// The cylinder's width in this MVP.
pub const P: u32 = 3;
pub const LATTICE: Lattice = Lattice { width: P };

/// The authority signs every block, so its key is deeper than a wallet's.
pub const AUTHORITY_DEPTH: usize = 10;
pub type Authority = Key<AUTHORITY_DEPTH>;

#[derive(Clone, Debug)]
pub struct Block {
    pub header: Header,
    pub payments: Pair<Vec<Signed>>,
    /// The coins each strand sends to the other.
    pub sent: Pair<Vec<Coin>>,
    pub signature: Signature<AUTHORITY_DEPTH>,
}

/// The first ring. Block `i` is the one on left strand `i`.
#[derive(Clone, Debug)]
pub struct Genesis {
    pub authority: Digest,
    pub ring: [Header; P as usize],
}

impl Genesis {
    /// Takes the strands' opening states, left and right, each in order of strand number.
    pub fn new(authority: Digest, strands: &Pair<[Strand; P as usize]>) -> Self {
        let ring = std::array::from_fn(|l| {
            let strand = Pair([l as u32, LATTICE.crossing(0, Side::Left, l as u32)]);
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

    pub fn supply(&self) -> Supply {
        let genesis = self.ring.iter().flat_map(|h| h.total.0).sum();
        Supply {
            genesis,
            reward: REWARD,
        }
    }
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

pub fn body_digest(chain: &Digest, payments: &Pair<Vec<Signed>>) -> Result<Digest> {
    let mut ids = [[EMPTY; MAX_PAYMENTS]; 2];
    for side in Side::BOTH {
        ensure!(payments[side].len() <= MAX_PAYMENTS, "too many payments");
        for (id, signed) in ids[side as usize].iter_mut().zip(&payments[side]) {
            *id = signed.payment.id(chain)?;
        }
    }
    Ok(hash(Domain::Body, ids.as_flattened().as_flattened()))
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
    let (header, sent, next, traces) = follow(chain, parents, strands, &payments)?;
    let signature = authority.sign(&header.id()?)?;
    *strands = next;
    Ok((
        Block {
            header,
            payments,
            sent,
            signature,
        },
        traces,
    ))
}

type Followed = (Header, Pair<Vec<Coin>>, Pair<Strand>, Pair<Trace>);

fn follow(
    chain: Digest,
    parents: Pair<&Header>,
    strands: &Pair<Strand>,
    payments: &Pair<Vec<Signed>>,
) -> Result<Followed> {
    let layer = parents[Side::Left].layer + 1;
    ensure!(
        parents[Side::Right].layer + 1 == layer,
        "parents are on different layers"
    );
    let strand = Pair(Side::BOTH.map(|s| parents[s].strand[s]));
    let mut next = Pair([strands[Side::Left].clone(), strands[Side::Right].clone()]);

    let mut pay = |s: Side| next[s].pay(&place(chain, layer, strand, s), &payments[s]);
    let (paid_left, sent_left) = pay(Side::Left)?;
    let (paid_right, sent_right) = pay(Side::Right)?;
    let received_left = next[Side::Left].receive(&sent_right, REWARD)?;
    let received_right = next[Side::Right].receive(&sent_left, REWARD)?;

    let header = Header {
        layer,
        strand,
        parent: Pair([parents[Side::Left].id()?, parents[Side::Right].id()?]),
        root: Pair(Side::BOTH.map(|s| next[s].root())),
        total: Pair(Side::BOTH.map(|s| next[s].total())),
        sent: Pair([list_digest(&sent_left)?, list_digest(&sent_right)?]),
        body: body_digest(&chain, payments)?,
    };
    LATTICE.check(&header)?;
    let traces = Pair([
        Trace {
            payments: paid_left,
            received: received_left,
        },
        Trace {
            payments: paid_right,
            received: received_right,
        },
    ]);
    Ok((header, Pair([sent_left, sent_right]), next, traces))
}
