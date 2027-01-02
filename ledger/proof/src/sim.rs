//! A whole network in one process: 6 strands, 3 blocks a layer, and a node for each of the 9 pairs
//! of strands. The authority can be told to cheat.
//!
//! [`run`] is the story. Each layer, the authority makes 3 blocks, a prover proves both strands of
//! each, and every node is given the blocks on its own strands and the proofs of those it crossed.

mod wallets;

use crate::circuit::witness::Witness;
use crate::prover::{History, Proof, Prover};
use anyhow::Result;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use wallets::Wallets;
use weave_ledger::block::{Authority, Block, Genesis, Header, make};
use weave_ledger::crypto::field::Digest;
use weave_ledger::lattice::{LATTICE, P, Pair, Side};
use weave_ledger::node::Node;
use weave_ledger::payment::Coin;
use weave_ledger::strand::{Strand, Trace};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cheat {
    No,
    /// Adds 5 coins to a strand out of nothing.
    Mint,
    /// Gives one coin on a strand to somebody else, without a signature.
    Steal,
}

/// The cheating happens in the block at this layer, on this left strand.
const CHEAT_AT: (u64, u32) = (2, 1);
/// By this layer every node must have noticed: it meets the cheated strand within one turn, and the
/// proof is due one turn after that.
pub const NOTICED_BY: u64 = CHEAT_AT.0 + 2 * P as u64 - 1;

#[derive(Default)]
pub struct Report {
    pub blocks: usize,
    pub payments: usize,
    /// Coins that moved to another strand.
    pub crossed: usize,
    pub proofs: usize,
    pub proving: Duration,
    pub checking: Duration,
    /// Strands that broke a rule, so that no proof could be made: (side, strand, layer).
    pub unprovable: Vec<(Side, u32, u64)>,
    /// The first block each node refused: (node, layer, reason).
    pub refused: Vec<(Pair<u32>, u64, String)>,
}

/// Everything in the simulation. Only the authority sees all strands.
struct Network<'a> {
    prover: &'a Prover,
    chain: Digest,
    authority: Authority,
    wallets: Wallets,
    /// Every strand's coins.
    strands: Pair<[Strand; P as usize]>,
    /// The latest block on every strand.
    tips: Pair<[Header; P as usize]>,
    /// Nodes that have not refused anything yet.
    nodes: Vec<(Pair<u32>, Node)>,
    /// One proof per block per strand: (side, strand, layer).
    proofs: HashMap<(Side, u32, u64), Arc<Proof>>,
    report: Report,
}

pub fn run(prover: &Prover, layers: u64, cheat: Cheat) -> Result<Report> {
    let mut network = Network::new(prover)?;
    for layer in 1..=layers {
        let mut blocks = Vec::new();
        for l in 0..P {
            let cheat = if (layer, l) == CHEAT_AT {
                cheat
            } else {
                Cheat::No
            };
            blocks.push(network.make_block(layer, l, cheat)?);
        }
        network.deliver(layer, &blocks);
    }
    Ok(network.report)
}

impl<'a> Network<'a> {
    fn new(prover: &'a Prover) -> Result<Self> {
        let mut wallets = Wallets::default();
        let authority = Authority::new(wallets.fresh_digest());
        let mut open = || Strand::new(&[wallets.coin(1_000), wallets.coin(2_000)]);
        let left = [open()?, open()?, open()?];
        let right = [open()?, open()?, open()?];
        let strands = Pair([left, right]);
        let genesis = Genesis::new(authority.address(), &strands);

        let mut nodes = Vec::new();
        for (l, r) in (0..P).flat_map(|l| (0..P).map(move |r| (l, r))) {
            let states = Pair([
                strands[Side::Left][l as usize].clone(),
                strands[Side::Right][r as usize].clone(),
            ]);
            let pair = Pair([l, r]);
            nodes.push((pair, Node::new(&genesis, pair, states)?));
        }
        let tips =
            Side::BOTH.map(|s| std::array::from_fn(|strand| *genesis.header(s, strand as u32)));
        Ok(Self {
            prover,
            chain: genesis.chain()?,
            authority,
            wallets,
            strands,
            tips: Pair(tips),
            nodes,
            proofs: HashMap::new(),
            report: Report::default(),
        })
    }

    /// Makes, signs and proves the block on left strand `l`.
    fn make_block(&mut self, layer: u64, l: u32, cheat: Cheat) -> Result<Block> {
        let strand = Pair([l, LATTICE.partner(layer, l)]);
        let parents = Pair(Side::BOTH.map(|s| self.tips[s][strand[s] as usize]));
        let mut coins = Pair(Side::BOTH.map(|s| self.strands[s][strand[s] as usize].clone()));

        let mut payments = Pair::default();
        for s in Side::BOTH {
            payments[s] = self
                .wallets
                .payments(&self.chain, &coins[s], s, strand, layer)?;
            self.report.payments += payments[s].len();
        }
        let (mut block, traces) = make(
            self.chain,
            &mut self.authority,
            Pair([&parents[Side::Left], &parents[Side::Right]]),
            &mut coins,
            payments,
        )?;
        self.report.blocks += 1;
        self.report.crossed += block.sent.0.iter().map(Vec::len).sum::<usize>();
        if cheat != Cheat::No {
            self.tamper(&mut block, &mut coins[Side::Left], cheat)?;
        }

        self.prove(&parents, &block.header, &traces)?;
        let [left, right] = coins.0;
        self.strands[Side::Left][strand[Side::Left] as usize] = left;
        self.strands[Side::Right][strand[Side::Right] as usize] = right;
        for s in Side::BOTH {
            self.tips[s][strand[s] as usize] = block.header;
        }
        Ok(block)
    }

    /// Changes the coins on the block's left strand, and signs a header that agrees.
    fn tamper(&mut self, block: &mut Block, strand: &mut Strand, cheat: Cheat) -> Result<()> {
        let thief = self.wallets.fresh_digest();
        let mut coins: Vec<Coin> = strand.coins().copied().collect();
        // A strand can't be built with a pot, so the pot becomes a coin. The total is the same.
        coins.push(Coin {
            id: self.wallets.fresh_digest(),
            owner: thief,
            amount: strand.pot(),
        });
        match cheat {
            Cheat::No => return Ok(()),
            Cheat::Mint => coins.push(Coin {
                id: thief,
                owner: thief,
                amount: 5,
            }),
            Cheat::Steal => coins[0].owner = thief,
        }
        *strand = Strand::new(&coins)?;
        block.header.root[Side::Left] = strand.root();
        block.header.total[Side::Left] = strand.total();
        block.signature = self.authority.sign(&block.header.id()?)?;
        Ok(())
    }

    /// Proves what the block did to each of its strands.
    fn prove(
        &mut self,
        parents: &Pair<Header>,
        header: &Header,
        traces: &Pair<Trace>,
    ) -> Result<()> {
        for s in Side::BOTH {
            let witness = Witness::new(self.chain, s, parents[s], *header, &traces[s])?;
            let key = (s, header.strand[s], header.layer);
            let start = Instant::now();
            if let Ok(proof) = self.prover.prove(&witness) {
                self.report.proving += start.elapsed();
                self.report.proofs += 1;
                self.proofs.insert(key, Arc::new(proof));
            } else {
                self.report.unprovable.push(key);
            }
        }
        Ok(())
    }

    /// Gives every node its blocks and proofs. A node that refuses something drops out.
    fn deliver(&mut self, layer: u64, blocks: &[Block]) {
        let start = Instant::now();
        for (pair, mut node) in std::mem::take(&mut self.nodes) {
            match self.follow(&mut node, pair, blocks) {
                Ok(()) => self.nodes.push((pair, node)),
                Err(error) => self.report.refused.push((pair, layer, error.to_string())),
            }
        }
        self.report.checking += start.elapsed();
    }

    fn follow(&self, node: &mut Node, pair: Pair<u32>, blocks: &[Block]) -> Result<()> {
        for block in blocks {
            if Side::BOTH
                .iter()
                .any(|&s| block.header.strand[s] == pair[s])
            {
                node.receive(block)?;
            }
        }
        for (side, strand, layer) in node.unproved() {
            // From the last crossing with this strand, one turn ago, or from genesis.
            let since = layer.saturating_sub(u64::from(P));
            let proofs: Option<Vec<_>> = (since + 1..=layer)
                .map(|t| self.proofs.get(&(side, strand, t)).cloned())
                .collect();
            // If one is missing, the node gets nothing, and will refuse the next crossing.
            if let Some(proofs) = proofs {
                node.accept(self.prover, side, strand, &History { proofs })?;
            }
        }
        Ok(())
    }
}
