//! A whole network in one process: 6 strands, 3 blocks a layer, and one node for each of the
//! 9 pairs of strands. The authority can be told to cheat.

use crate::prove::{History, Proof, Prover};
use crate::witness::Witness;
use anyhow::{Context, Result};
use p3_field::PrimeCharacteristicRing;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use weave_ledger::block::{Authority, Block, Genesis, LATTICE, P, make};
use weave_ledger::field::Digest;
use weave_ledger::header::Header;
use weave_ledger::node::Node;
use weave_ledger::sig::Key;
use weave_ledger::strand::{ANY_CROSSING, Coin, Output, Payment, Signed, Strand};
use weave_ledger::{F, Pair, Side};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cheat {
    No,
    /// Adds 5 coins to a strand out of nothing.
    Mint,
    /// Gives one coin on a strand to somebody else, without a signature.
    Steal,
}

/// The cheating happens in this block, on its left strand.
const CHEAT_LAYER: u64 = 2;
const CHEAT_LEFT: u32 = 1;

#[derive(Default)]
pub struct Report {
    pub blocks: usize,
    pub payments: usize,
    pub crossed: usize,
    /// Claims the prover could not prove, as (side, strand, layer).
    pub unprovable: Vec<(Side, u32, u64)>,
    /// The first block each node refused, as (node, layer, reason).
    pub refused: Vec<(Pair<u32>, u64, String)>,
    pub proving: Duration,
    pub proofs: usize,
    pub checking: Duration,
}

/// Distinct digests for keys and opening coins.
struct Numbers(u32);

impl Numbers {
    fn next(&mut self) -> Digest {
        self.0 += 1;
        std::array::from_fn(|i| F::from_u32(8 * self.0 + i as u32))
    }
}

struct Wallets {
    numbers: Numbers,
    keys: HashMap<Digest, Key>,
}

impl Wallets {
    /// Every coin gets a key of its own.
    fn address(&mut self) -> Digest {
        let key = Key::new(self.numbers.next());
        let address = key.address();
        self.keys.insert(address, key);
        address
    }

    /// Spends the strand's first coin we can sign for: part is paid, the rest is change.
    fn pay(
        &mut self,
        chain: &Digest,
        strand: &Strand,
        at: (Side, u32, u32),
        layer: u64,
    ) -> Result<Option<Signed>> {
        let (side, number, crossing) = at;
        let mut ours = strand
            .coins()
            .filter(|c| c.amount > 10 && self.keys.contains_key(&c.owner));
        let Some(coin) = ours.next().copied() else {
            return Ok(None);
        };
        let crosses = !(layer + u64::from(number)).is_multiple_of(3);
        let paid = coin.amount / 3;
        let payment = Payment {
            side,
            strand: number,
            crossing: if crosses { crossing } else { ANY_CROSSING },
            expiry: layer + 3,
            fee: 1,
            inputs: vec![coin.id],
            outputs: vec![
                Output {
                    owner: self.address(),
                    amount: paid,
                    crosses,
                },
                Output {
                    owner: self.address(),
                    amount: coin.amount - paid - 1,
                    crosses: false,
                },
            ],
        };
        let key = self
            .keys
            .get_mut(&coin.owner)
            .context("no key for this coin")?;
        let signatures = vec![key.sign(&payment.id(chain)?)?];
        Ok(Some(Signed {
            payment,
            signatures,
        }))
    }
}

/// The same strand with its coins changed by `change`. Its pot becomes a coin, to keep the total.
fn forge(strand: &Strand, pot_id: Digest, change: impl FnOnce(&mut Vec<Coin>)) -> Result<Strand> {
    let mut coins: Vec<Coin> = strand.coins().copied().collect();
    change(&mut coins);
    coins.push(Coin {
        id: pot_id,
        owner: pot_id,
        amount: strand.pot(),
    });
    Strand::new(&coins)
}

pub fn run(prover: &Prover, layers: u64, cheat: Cheat) -> Result<Report> {
    let mut wallets = Wallets {
        numbers: Numbers(0),
        keys: HashMap::new(),
    };
    let mut authority = Authority::new(wallets.numbers.next());
    let mut open = |_| -> Result<Strand> {
        let coins = [1_000, 2_000].map(|amount| Coin {
            id: wallets.numbers.next(),
            owner: wallets.address(),
            amount,
        });
        Strand::new(&coins)
    };
    let mut strands = Pair([
        [open(0)?, open(1)?, open(2)?],
        [open(3)?, open(4)?, open(5)?],
    ]);
    let genesis = Genesis::new(authority.address(), &strands);
    let chain = genesis.chain()?;

    let mut nodes = Vec::new();
    for l in 0..P {
        for r in 0..P {
            let states = Pair([
                strands[Side::Left][l as usize].clone(),
                strands[Side::Right][r as usize].clone(),
            ]);
            nodes.push((Pair([l, r]), Node::new(&genesis, Pair([l, r]), states)?));
        }
    }

    let mut report = Report::default();
    let mut proofs: HashMap<(Side, u32, u64), Arc<Proof>> = HashMap::new();
    let mut ring = genesis.ring;
    for layer in 1..=layers {
        let mut blocks: Vec<Block> = Vec::new();
        for l in 0..P {
            let strand = Pair([l, LATTICE.crossing(layer, Side::Left, l)]);
            let below = |side: Side| *header_on(&ring, side, strand[side]);
            let parents = Pair([below(Side::Left), below(Side::Right)]);
            let mut pair = Pair(Side::BOTH.map(|s| strands[s][strand[s] as usize].clone()));
            let mut payments = Pair::<Vec<Signed>>::default();
            for s in Side::BOTH {
                payments[s].extend(wallets.pay(
                    &chain,
                    &pair[s],
                    (s, strand[s], strand[s.other()]),
                    layer,
                )?);
                report.payments += payments[s].len();
            }
            let over = Pair([&parents[Side::Left], &parents[Side::Right]]);
            let (mut block, traces) = make(chain, &mut authority, over, &mut pair, payments)?;
            report.crossed += block.sent.0.iter().map(Vec::len).sum::<usize>();

            if cheat != Cheat::No && (layer, l) == (CHEAT_LAYER, CHEAT_LEFT) {
                let (thief, pot) = (wallets.address(), wallets.numbers.next());
                pair[Side::Left] = forge(&pair[Side::Left], pot, |coins| match cheat {
                    Cheat::Mint => coins.push(Coin {
                        id: thief,
                        owner: thief,
                        amount: 5,
                    }),
                    _ => coins[0].owner = thief,
                })?;
                block.header.root[Side::Left] = pair[Side::Left].root();
                block.header.total[Side::Left] = pair[Side::Left].total();
                block.signature = authority.sign(&block.header.id()?)?;
            }

            for s in Side::BOTH {
                let witness = Witness::new(chain, s, parents[s], block.header, &traces[s])?;
                let start = Instant::now();
                match prover.prove(&witness) {
                    Ok(proof) => {
                        report.proving += start.elapsed();
                        report.proofs += 1;
                        proofs.insert((s, strand[s], layer), Arc::new(proof));
                    }
                    Err(_) => report.unprovable.push((s, strand[s], layer)),
                }
            }
            let [left, right] = pair.0;
            strands[Side::Left][strand[Side::Left] as usize] = left;
            strands[Side::Right][strand[Side::Right] as usize] = right;
            blocks.push(block);
            report.blocks += 1;
        }
        for (i, block) in blocks.iter().enumerate() {
            ring[i] = block.header;
        }

        let start = Instant::now();
        nodes.retain_mut(
            |(pair, node)| match follow(node, *pair, &blocks, prover, &proofs) {
                Ok(()) => true,
                Err(error) => {
                    report.refused.push((*pair, layer, error.to_string()));
                    false
                }
            },
        );
        report.checking += start.elapsed();
    }
    Ok(report)
}

fn header_on(ring: &[Header; P as usize], side: Side, strand: u32) -> &Header {
    // Every strand is on exactly one block of a ring.
    let found = ring.iter().position(|h| h.strand[side] == strand);
    &ring[found.unwrap_or_default()]
}

/// Gives a node its blocks of one layer, and the proofs that exist for the strands it met.
fn follow(
    node: &mut Node,
    own: Pair<u32>,
    blocks: &[Block],
    prover: &Prover,
    proofs: &HashMap<(Side, u32, u64), Arc<Proof>>,
) -> Result<()> {
    for block in blocks {
        if Side::BOTH.iter().any(|&s| block.header.strand[s] == own[s]) {
            node.receive(block)?;
        }
    }
    for (side, strand, layer) in node.unproved() {
        // Since the last crossing with this strand, one turn ago, or since genesis.
        let since = layer.saturating_sub(u64::from(P));
        let stretch = (since + 1..=layer).map(|t| proofs.get(&(side, strand, t)).cloned());
        if let Some(proofs) = stretch.collect() {
            node.accept(prover, side, strand, &History { proofs })?;
        }
    }
    Ok(())
}
