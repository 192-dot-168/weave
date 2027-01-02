//! A node: holds one left and one right strand, and trusts nobody for the rest.
//!
//! | What it checks | Where |
//! |---|---|
//! | Everything that happens on its own two strands | [`Node::receive`], on every block |
//! | No coins made from nothing, anywhere | The supply check, each time its two strands cross |
//! | No theft on any other strand | [`Node::accept`], a proof from each strand it crosses |
//!
//! A strand's proof is due one turn after it crosses, when the two meet again.
//!
//! On an error a node is unchanged. There is no fork choice yet, so a bad block stops it for good.

use crate::REWARD;
use crate::block::{Block, Genesis, Header, place};
use crate::crypto::field::{Digest, F};
use crate::lattice::{LATTICE, P, Pair, Side};
use crate::strand::Strand;
use crate::supply::check_supply;
use anyhow::{Context, Result, ensure};
use std::collections::HashMap;

pub struct Node {
    genesis: Genesis,
    chain: Digest,
    /// `l` and `r`
    strand: Pair<u32>,
    /// The coins on them.
    states: Pair<Strand>,
    /// The latest block on each.
    tips: Pair<Header>,
    /// Every header seen, by id.
    headers: HashMap<Digest, Header>,
    /// The latest proved crossing with each foreign strand.
    proved: HashMap<(Side, u32), Header>,
    /// Crossings whose foreign strand still owes a proof. At most one per strand.
    unproved: HashMap<(Side, u32), Header>,
}

/// Checks a proof that one strand was sound from one state to another, over this many blocks.
/// The `proof` crate has the real one. Tests use a fake.
pub trait HistoryVerifier {
    type History;
    fn verify(&self, history: &Self::History, from: &[F], to: &[F], blocks: u64) -> Result<()>;
}

impl Node {
    /// Takes the opening states of the node's two strands.
    pub fn new(genesis: &Genesis, strand: Pair<u32>, states: Pair<Strand>) -> Result<Self> {
        ensure!(
            strand.0.iter().all(|&n| n < P),
            "strand number out of range"
        );
        let tips = Pair(Side::BOTH.map(|s| *genesis.header(s, strand[s])));
        for s in Side::BOTH {
            ensure!(
                states[s].root() == tips[s].root[s] && states[s].total() == tips[s].total[s],
                "opening state does not match the genesis"
            );
        }
        let mut headers = HashMap::new();
        for header in &genesis.ring {
            headers.insert(header.id()?, *header);
        }
        Ok(Self {
            genesis: genesis.clone(),
            chain: genesis.chain()?,
            strand,
            states,
            tips,
            headers,
            proved: HashMap::new(),
            unproved: HashMap::new(),
        })
    }

    pub fn strand(&self, side: Side) -> &Strand {
        &self.states[side]
    }

    pub fn tip(&self, side: Side) -> &Header {
        &self.tips[side]
    }

    /// Takes the next block on one or both of the node's strands.
    pub fn receive(&mut self, block: &Block) -> Result<()> {
        let header = block.header;
        header.check_position()?;
        let mut mine = Side::BOTH.to_vec();
        mine.retain(|&s| header.strand[s] == self.strand[s]);
        ensure!(!mine.is_empty(), "not on a strand of this node");

        self.check_signature(block)?;
        self.check_follows(&header, &mine)?;
        block.check_contents(&self.chain)?;
        let states = self.replay(block, &mine)?;
        if let [side] = mine[..] {
            self.check_nothing_overdue(&header, side.other())?;
        } else {
            self.check_shape(&header)?;
            self.check_supply(&header)?;
        }

        // Everything holds, so take the block.
        self.states = states;
        self.headers.insert(header.id()?, header);
        for &s in &mine {
            self.tips[s] = header;
        }
        if let [side] = mine[..] {
            let foreign = side.other();
            self.unproved
                .insert((foreign, header.strand[foreign]), header);
        }
        Ok(())
    }

    /// Takes a proof of what a foreign strand did up to its latest crossing with this node.
    /// It must carry on from the last proved crossing.
    pub fn accept<V: HistoryVerifier>(
        &mut self,
        verifier: &V,
        side: Side,
        strand: u32,
        history: &V::History,
    ) -> Result<()> {
        let key = (side, strand);
        let to = *self
            .unproved
            .get(&key)
            .context("no crossing awaits this proof")?;
        let from = self.proved.get(&key);
        let from = from.unwrap_or_else(|| self.genesis.header(side, strand));
        verifier.verify(
            history,
            &from.state(side, &self.chain)?,
            &to.state(side, &self.chain)?,
            to.layer - from.layer,
        )?;
        self.unproved.remove(&key);
        self.proved.insert(key, to);
        Ok(())
    }

    /// `(side, strand, layer)` of crossings whose foreign strand is not proved yet, oldest first.
    pub fn unproved(&self) -> Vec<(Side, u32, u64)> {
        let waiting = self.unproved.iter();
        let mut out: Vec<_> = waiting
            .map(|(&(side, strand), header)| (side, strand, header.layer))
            .collect();
        out.sort_by_key(|&(side, strand, layer)| (layer, side, strand));
        out
    }

    fn check_signature(&self, block: &Block) -> Result<()> {
        ensure!(
            block
                .signature
                .verify(&self.genesis.authority, &block.header.id()?),
            "not signed by the authority"
        );
        Ok(())
    }

    /// The block comes right after the latest one on each of the node's strands it is on.
    fn check_follows(&self, header: &Header, mine: &[Side]) -> Result<()> {
        for &s in mine {
            let tip = &self.tips[s];
            ensure!(
                header.parent[s] == tip.id()? && header.layer == tip.layer + 1,
                "does not follow the tip"
            );
        }
        Ok(())
    }

    /// Runs the block on the node's own strands, and returns their new states.
    fn replay(&self, block: &Block, mine: &[Side]) -> Result<Pair<Strand>> {
        let header = &block.header;
        let mut states = self.states.clone();
        for &s in mine {
            let at = place(self.chain, header.layer, header.strand, s);
            let (_, sent) = states[s].pay(&at, &block.payments[s])?;
            ensure!(sent == block.sent[s], "payments do not give the coins sent");
            states[s].receive(&block.sent[s.other()], REWARD)?;
            ensure!(
                states[s].root() == header.root[s] && states[s].total() == header.total[s],
                "strand does not match the header"
            );
        }
        Ok(states)
    }

    /// The foreign strand has proved its last crossing with us, one turn ago.
    fn check_nothing_overdue(&self, header: &Header, foreign: Side) -> Result<()> {
        ensure!(
            !self
                .unproved
                .contains_key(&(foreign, header.strand[foreign])),
            "the foreign strand's proof is overdue"
        );
        Ok(())
    }

    /// At a crossing of the node's own strands, paths through the lattice that should meet do.
    fn check_shape(&self, header: &Header) -> Result<()> {
        if header.layer >= 2 {
            let [left, right] = Side::BOTH.map(|s| self.headers.get(&header.parent[s]));
            let left = left.context("a header is missing")?;
            let right = right.context("a header is missing")?;
            ensure!(
                left.parent[Side::Right] == right.parent[Side::Left],
                "parents do not share a grandparent"
            );
        }
        if header.layer >= u64::from(P) {
            ensure!(
                self.turn_ago(header, Side::Left)? == self.turn_ago(header, Side::Right)?,
                "strands disagree on their last crossing"
            );
        }
        Ok(())
    }

    /// The id of the block `P` layers back along one strand.
    fn turn_ago(&self, header: &Header, side: Side) -> Result<Digest> {
        let mut id = header.parent[side];
        for _ in 1..P {
            id = self.headers.get(&id).context("a header is missing")?.parent[side];
        }
        Ok(id)
    }

    fn check_supply(&self, header: &Header) -> Result<()> {
        // Before this, two strands haven't met all the others yet.
        if header.layer + 1 < u64::from(P) {
            return Ok(());
        }
        check_supply(LATTICE, self.genesis.supply(), header, &self.headers)
    }
}

#[cfg(test)]
mod tests;
