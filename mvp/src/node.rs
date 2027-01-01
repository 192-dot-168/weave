//! A shard node, which only ever sees its own two strands (inv 10).

use crate::block::{Block, Header, txs_commitment};
use crate::genesis::GenesisHeader;
use crate::hash::Hash;
use crate::lattice::{Coord, P, Side, Strand};
use crate::predicate::{Parents, PublicValues, Witness};
use crate::prover::Prover;
use crate::state::{Pool, PublicKey, Sig, Utxo};
use crate::transaction::{Transaction, apply};
use anyhow::{Context, Result, ensure};
use borsh::{BorshDeserialize, BorshSerialize};
use ed25519_dalek::SigningKey;

/// A proven block, as it goes over the wire.
#[derive(BorshSerialize, BorshDeserialize, Clone, Debug, PartialEq, Eq)]
pub struct Sealed<P> {
    pub block: Block,
    pub public: PublicValues,
    pub proof: P,
}

/// The authority (inv 5).
#[derive(Clone)]
pub struct Omni(SigningKey);

impl Omni {
    pub fn new(key: SigningKey) -> Self {
        Self(key)
    }

    pub fn public_key(&self) -> PublicKey {
        PublicKey::from(&self.0)
    }

    pub fn sign(&self, header: &Header) -> Sig {
        Sig::sign(&self.0, &header.hash())
    }
}

/// The latest block of one strand.
struct Tip<Proof> {
    t: u64,
    hash: Hash,
    /// `None` while the tip is a genesis vertex.
    proven: Option<(PublicValues, Proof)>,
}

/// A node of shard (l, r): the two strand tips and the two pools.
pub struct Node<V: Prover> {
    prover: V,
    genesis: GenesisHeader,
    l: u8,
    r: u8,
    left: Pool,
    right: Pool,
    left_tip: Tip<V::Proof>,
    right_tip: Tip<V::Proof>,
}

impl<V: Prover> Node<V> {
    /// `left_pool` and `right_pool` are the genesis pools of `Left(l)` and `Right(r)`.
    pub fn new(
        prover: V,
        genesis: &GenesisHeader,
        l: u8,
        r: u8,
        left_pool: Pool,
        right_pool: Pool,
    ) -> Result<Self> {
        ensure!(l < P && r < P, "invalid shard");
        genesis.validate()?;
        // The genesis vertices on Left(l) and Right(r).
        let on_left = &genesis.vertices[usize::from(l)];
        let on_right = &genesis.vertices[usize::from((P - r) % P)];
        let node = Self {
            prover,
            genesis: genesis.clone(),
            l,
            r,
            left_tip: Tip {
                t: 0,
                hash: on_left.hash(),
                proven: None,
            },
            right_tip: Tip {
                t: 0,
                hash: on_right.hash(),
                proven: None,
            },
            left: left_pool,
            right: right_pool,
        };
        ensure!(
            node.left.commit(node.strand(Side::Left)) == on_left.left
                && node.right.commit(node.strand(Side::Right)) == on_right.right,
            "pools do not match genesis"
        );
        Ok(node)
    }

    pub fn left_pool(&self) -> &Pool {
        &self.left
    }

    pub fn right_pool(&self) -> &Pool {
        &self.right
    }

    fn strand(&self, side: Side) -> Strand {
        let index = match side {
            Side::Left => self.l,
            Side::Right => self.r,
        };
        Strand { side, index }
    }

    /// The next block this shard authors, or `None` if its strands have not caught up.
    pub fn next_coord(&self) -> Option<Coord> {
        if self.left_tip.t != self.right_tip.t {
            return None;
        }
        Coord::new(self.left_tip.t.checked_add(1)?, self.l, self.r).ok()
    }

    /// Builds the next block, unsigned.
    pub fn propose(&self, transactions: Vec<Transaction>) -> Result<Block> {
        let coord = self.next_coord().context("not this shard's turn")?;
        let genesis = self.genesis.commit();
        let (mut left, mut right) = (self.left.clone(), self.right.clone());
        for tx in &transactions {
            apply(tx, &genesis, &coord, &mut left, &mut right)?;
        }
        Ok(Block {
            header: Header {
                coord,
                genesis,
                // p_L lies along Right(r), p_R along Left(l).
                parents: [self.right_tip.hash, self.left_tip.hash],
                txs: txs_commitment(&transactions),
                left: left.commit(self.strand(Side::Left)),
                right: right.commit(self.strand(Side::Right)),
            },
            transactions,
            signature: Sig::ZERO,
        })
    }

    /// Proves an Omni-signed block and advances both strands to it.
    pub fn seal(&mut self, block: Block) -> Result<Sealed<V::Proof>> {
        let (parents, proofs) = match (&self.right_tip.proven, &self.left_tip.proven) {
            (Some((l, l_proof)), Some((r, r_proof))) => (
                Parents::Blocks(Box::new([l.clone(), r.clone()])),
                Some([l_proof, r_proof]),
            ),
            (None, None) => (Parents::Genesis, None),
            _ => anyhow::bail!("strands have not caught up"),
        };
        let witness = Witness {
            vk: self.prover.vk(),
            genesis: self.genesis.clone(),
            parents,
            block,
            left: self.left.clone(),
            right: self.right.clone(),
        };
        let (public, proof) = self.prover.prove(&witness, proofs)?;
        let sealed = Sealed {
            block: witness.block,
            public,
            proof,
        };
        // Π has accepted the block, so this replays it over both strands.
        self.receive(&sealed)?;
        Ok(sealed)
    }

    /// Accepts a proven block which directly extends one or both of this node's strands.
    pub fn receive(&mut self, sealed: &Sealed<V::Proof>) -> Result<()> {
        let Sealed {
            block,
            public,
            proof,
        } = sealed;
        let header = &block.header;
        let coord = header.coord;
        coord.validate()?;
        let on_left = coord.l == self.l;
        let on_right = coord.r == self.r;
        ensure!(
            on_left || on_right,
            "block is on neither of this node's strands"
        );

        ensure!(public.vk == self.prover.vk(), "wrong vk");
        self.prover.verify(public, proof).context("invalid proof")?;
        let genesis = self.genesis.commit();
        ensure!(
            header.genesis == genesis && public.genesis == genesis,
            "genesis commitment mismatch"
        );
        ensure!(
            public.coord == coord
                && public.block == header.hash()
                && public.left == header.left
                && public.right == header.right,
            "proof does not match block"
        );
        self.genesis
            .omni
            .verify(&public.block, &block.signature)
            .context("bad Omni signature")?;
        ensure!(
            header.txs == txs_commitment(&block.transactions),
            "transaction commitment mismatch"
        );
        let extends = |tip: &Tip<V::Proof>, parent: Hash| {
            tip.t.checked_add(1) == Some(coord.t) && tip.hash == parent
        };
        ensure!(
            (!on_left || extends(&self.left_tip, header.parents[1]))
                && (!on_right || extends(&self.right_tip, header.parents[0])),
            "block does not extend the strand tip"
        );

        let left = on_left
            .then(|| replay(&self.left, Side::Left, &genesis, block))
            .transpose()?;
        let right = on_right
            .then(|| replay(&self.right, Side::Right, &genesis, block))
            .transpose()?;
        ensure!(
            left.as_ref()
                .is_none_or(|p| p.commit(self.strand(Side::Left)) == header.left)
                && right
                    .as_ref()
                    .is_none_or(|p| p.commit(self.strand(Side::Right)) == header.right),
            "replayed state does not match header"
        );

        let tip = || Tip {
            t: coord.t,
            hash: public.block,
            proven: Some((public.clone(), proof.clone())),
        };
        if let Some(pool) = left {
            self.left = pool;
            self.left_tip = tip();
        }
        if let Some(pool) = right {
            self.right = pool;
            self.right_tip = tip();
        }
        Ok(())
    }
}

/// Applies one strand's side of an already proven block: validity was checked by Π,
/// and the other side's pool is not ours to see (inv 10).
fn replay(pool: &Pool, side: Side, genesis: &Hash, block: &Block) -> Result<Pool> {
    let mut pool = pool.clone();
    for tx in &block.transactions {
        for input in tx.inputs.iter().filter(|i| i.side == side) {
            pool.remove(&input.id).context("missing input in replay")?;
        }
        let txid = tx.sighash(genesis, &block.header.coord);
        for (index, output) in (0u32..).zip(&tx.outputs) {
            if output.side == side {
                let utxo = Utxo {
                    owner: output.owner,
                    amount: output.amount,
                };
                ensure!(
                    pool.insert(Transaction::output_id(&txid, index), utxo),
                    "output id already exists"
                );
            }
        }
    }
    Ok(pool)
}
