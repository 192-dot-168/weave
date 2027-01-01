//! The compliance predicate Π (inv 1).

use crate::block::{Block, txs_commitment};
use crate::genesis::GenesisHeader;
use crate::hash::Hash;
use crate::lattice::{Coord, Side, Strand};
use crate::state::Pool;
use crate::transaction::apply;
use anyhow::{Context, Result, ensure};
use borsh::{BorshDeserialize, BorshSerialize};

/// Digest of the program verifying key.
pub type VkDigest = [u32; 8];

#[derive(BorshSerialize, BorshDeserialize, Clone, Debug, PartialEq, Eq)]
pub struct PublicValues {
    /// The program cannot know its own vk: whoever verifies a proof from outside
    /// MUST check this against the real program vk.
    pub vk: VkDigest,
    pub genesis: Hash,
    pub coord: Coord,
    pub block: Hash,
    /// Post-state commitment of `Left(l)`.
    pub left: Hash,
    /// Post-state commitment of `Right(r)`.
    pub right: Hash,
    /// [p_L(b), p_L²(b)], [`Hash::ZERO`] where t is too small.
    pub p_l: [Hash; 2],
    /// [p_R(b), p_R²(b)], [`Hash::ZERO`] where t is too small.
    pub p_r: [Hash; 2],
}

#[derive(BorshSerialize, BorshDeserialize, Clone, Debug, PartialEq, Eq)]
pub enum Parents {
    Genesis,
    /// [p_L, p_R].
    Blocks(Box<[PublicValues; 2]>),
}

#[derive(BorshSerialize, BorshDeserialize, Clone, Debug, PartialEq, Eq)]
pub struct Witness {
    pub vk: VkDigest,
    pub genesis: GenesisHeader,
    pub parents: Parents,
    pub block: Block,
    /// Pre-state of `Left(l)`.
    pub left: Pool,
    /// Pre-state of `Right(r)`.
    pub right: Pool,
}

/// What Π needs to know about a parent, whether a genesis vertex or a proven block.
struct Parent {
    hash: Hash,
    left: Hash,
    right: Hash,
}

/// Π. `verify_parent` must check that a recursive proof with these public values exists
/// under the given vk.
pub fn check(
    w: Witness,
    mut verify_parent: impl FnMut(&VkDigest, &PublicValues) -> Result<()>,
) -> Result<PublicValues> {
    let Witness {
        vk,
        genesis,
        parents,
        block,
        mut left,
        mut right,
    } = w;
    let header = &block.header;
    let coord = header.coord;

    // inv 1, 2
    genesis.validate()?;
    coord.validate()?;
    let h_g0 = genesis.commit();
    ensure!(header.genesis == h_g0, "genesis commitment mismatch");
    let (Some(at_l), Some(at_r)) = (coord.p_l(), coord.p_r()) else {
        anyhow::bail!("blocks start at t = 1");
    };

    // inv 1, 2: the parents, typed at p_L and p_R.
    let (p_l, p_r, proven) = match parents {
        Parents::Genesis => {
            ensure!(coord.t == 1, "not genesis");
            let parent = |at: &Coord| -> Result<Parent> {
                let v = genesis.vertex(at)?;
                Ok(Parent {
                    hash: v.hash(),
                    left: v.left,
                    right: v.right,
                })
            };
            (parent(&at_l)?, parent(&at_r)?, None)
        }
        Parents::Blocks(pvs) => {
            ensure!(coord.t >= 2, "needs genesis parents");
            for (pv, at) in pvs.iter().zip([at_l, at_r]) {
                ensure!(pv.vk == vk, "parent vk mismatch");
                ensure!(pv.genesis == h_g0, "parent genesis mismatch");
                verify_parent(&vk, pv).context("parent proof rejected")?;
                ensure!(pv.coord == at, "parent coordinate mismatch");
            }
            let parent = |pv: &PublicValues| Parent {
                hash: pv.block,
                left: pv.left,
                right: pv.right,
            };
            (parent(&pvs[0]), parent(&pvs[1]), Some(pvs))
        }
    };
    ensure!(
        header.parents == [p_l.hash, p_r.hash],
        "parent hash mismatch"
    );

    let mut ancestors_l = [p_l.hash, Hash::ZERO];
    let mut ancestors_r = [p_r.hash, Hash::ZERO];
    if let Some(pvs) = &proven {
        let [l, r] = &**pvs;
        // inv 3
        ensure!(l.p_r[0] == r.p_l[0], "broken diamond");
        // inv 4
        if coord.t >= 3 {
            ensure!(l.p_l[1] == r.p_r[1], "broken cyclic closure");
        }
        ancestors_l[1] = l.p_l[0];
        ancestors_r[1] = r.p_r[0];
    }

    // inv 5
    let block_hash = header.hash();
    genesis
        .omni
        .verify(&block_hash, &block.signature)
        .context("bad Omni signature")?;

    // inv 6: Left(l) comes from p_R, Right(r) from p_L.
    let on_left = Strand {
        side: Side::Left,
        index: coord.l,
    };
    let on_right = Strand {
        side: Side::Right,
        index: coord.r,
    };
    ensure!(left.commit(on_left) == p_r.left, "wrong left pre-state");
    ensure!(right.commit(on_right) == p_l.right, "wrong right pre-state");

    // inv 7-9
    ensure!(
        header.txs == txs_commitment(&block.transactions),
        "transaction commitment mismatch"
    );
    for tx in &block.transactions {
        apply(tx, &h_g0, &coord, &mut left, &mut right)?;
    }
    ensure!(left.commit(on_left) == header.left, "wrong left post-state");
    ensure!(
        right.commit(on_right) == header.right,
        "wrong right post-state"
    );

    Ok(PublicValues {
        vk,
        genesis: h_g0,
        coord,
        block: block_hash,
        left: header.left,
        right: header.right,
        p_l: ancestors_l,
        p_r: ancestors_r,
    })
}
