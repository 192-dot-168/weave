//! All 9 shards over `NativeProver`, plus one rejection per invariant.

use anyhow::{Context, Result, ensure};
use std::cell::RefCell;
use weave::block::txs_commitment;
use weave::*;

/// `NativeProver` which records the witnesses it accepted, for tampering with.
#[derive(Default)]
struct Recorder(RefCell<Vec<Witness>>);

impl Prover for Recorder {
    type Proof = ();

    fn vk(&self) -> VkDigest {
        NativeProver.vk()
    }

    fn prove(&self, w: &Witness, parents: Option<[&(); 2]>) -> Result<(PublicValues, ())> {
        let out = NativeProver.prove(w, parents)?;
        self.0.borrow_mut().push(w.clone());
        Ok(out)
    }

    fn verify(&self, pv: &PublicValues, proof: &()) -> Result<()> {
        NativeProver.verify(pv, proof)
    }
}

const LAYERS: u64 = 9;
const SUPPLY: u128 = 6000;

fn omni() -> Omni {
    Omni::new(SigningKey::from_bytes(&[1; 32]))
}

fn users() -> [SigningKey; 2] {
    [2, 3].map(|b| SigningKey::from_bytes(&[b; 32]))
}

fn genesis() -> Result<Genesis> {
    let owner = PublicKey::from(&users()[0]);
    let allocations = [Side::Left, Side::Right]
        .into_iter()
        .flat_map(|side| (0..P).map(move |index| Strand { side, index }))
        .map(|strand| {
            let utxo = Utxo {
                owner,
                amount: 1000,
            };
            (strand, utxo)
        })
        .collect();
    Genesis::new(omni().public_key(), allocations)
}

fn nodes<'a>(prover: &'a Recorder, g: &Genesis) -> Result<Vec<Node<&'a Recorder>>> {
    let mut nodes = Vec::new();
    for l in 0..P {
        for r in 0..P {
            nodes.push(Node::new(
                prover,
                &g.header,
                l,
                r,
                g.left[usize::from(l)].clone(),
                g.right[usize::from(r)].clone(),
            )?);
        }
    }
    Ok(nodes)
}

/// Spends one output from each strand, moving 1 unit across and changing owner,
/// then spends the first new output again within the same block.
fn transfers(node: &Node<&Recorder>, genesis: &Hash, t: u64) -> Result<Vec<Transaction>> {
    let coord = node.next_coord().context("not its turn")?;
    let keys = users();
    let key_of = |owner: PublicKey| {
        keys.iter()
            .find(|k| PublicKey::from(*k) == owner)
            .context("unknown owner")
    };
    let (&a_id, a) = node.left_pool().iter().next().context("empty left pool")?;
    let (&b_id, b) = node
        .right_pool()
        .iter()
        .next()
        .context("empty right pool")?;
    let next_owner = PublicKey::from(&keys[(t % 2) as usize]);
    let out = |side, amount| Output {
        side,
        owner: next_owner,
        amount,
    };
    let delta = if a.amount > 1 { 1 } else { 0 };
    let mut first = Transaction {
        inputs: vec![
            Input {
                side: Side::Left,
                id: a_id,
            },
            Input {
                side: Side::Right,
                id: b_id,
            },
        ],
        outputs: vec![
            out(Side::Right, b.amount + delta),
            out(Side::Left, a.amount - delta),
        ],
        signatures: vec![],
    };
    first.sign(genesis, &coord, &[key_of(a.owner)?, key_of(b.owner)?]);

    let txid = first.sighash(genesis, &coord);
    let mut second = Transaction {
        inputs: vec![Input {
            side: Side::Right,
            id: Transaction::output_id(&txid, 0),
        }],
        outputs: vec![out(Side::Right, b.amount + delta)],
        signatures: vec![],
    };
    second.sign(genesis, &coord, &[key_of(next_owner)?]);
    Ok(vec![first, second])
}

/// Sums every strand's pool, checking that all nodes on a strand agree on it.
fn supply(nodes: &[Node<&Recorder>]) -> Result<u128> {
    let mut total = 0;
    for i in 0..3 {
        // nodes[3l + r]
        ensure!(nodes[3 * i].left_pool() == nodes[3 * i + 1].left_pool());
        ensure!(nodes[3 * i].left_pool() == nodes[3 * i + 2].left_pool());
        ensure!(nodes[i].right_pool() == nodes[3 + i].right_pool());
        ensure!(nodes[i].right_pool() == nodes[6 + i].right_pool());
        total += nodes[3 * i].left_pool().total() + nodes[i].right_pool().total();
    }
    Ok(total)
}

/// Runs `layers` layers, returning the sealed blocks in order.
fn run(nodes: &mut [Node<&Recorder>], g: &Genesis, layers: u64) -> Result<Vec<Sealed<()>>> {
    let h_g0 = g.header.commit();
    let mut chain = Vec::new();
    for t in 1..=layers {
        for author in 0..nodes.len() {
            let (l, r) = (author / 3, author % 3);
            if (l + r) as u64 % 3 != t % 3 {
                continue;
            }
            let mut block = nodes[author].propose(transfers(&nodes[author], &h_g0, t)?)?;
            block.signature = omni().sign(&block.header);
            let sealed = nodes[author].seal(block)?;
            for (i, node) in nodes.iter_mut().enumerate() {
                if i != author && (i / 3 == l || i % 3 == r) {
                    node.receive(&sealed)?;
                }
            }
            chain.push(sealed);
        }
        assert_eq!(supply(nodes)?, SUPPLY, "layer {t}");
    }
    Ok(chain)
}

#[test]
fn nine_shards_nine_layers() -> Result<()> {
    let (prover, g) = (Recorder::default(), genesis()?);
    let mut nodes = nodes(&prover, &g)?;
    let chain = run(&mut nodes, &g, LAYERS)?;
    assert_eq!(chain.len(), 27);
    // Value really crossed strands.
    assert_ne!(nodes[0].left_pool().total(), 1000);

    // Wire types round-trip.
    let witness = prover.0.borrow().last().cloned().context("no witness")?;
    assert_eq!(
        borsh::from_slice::<Witness>(&borsh::to_vec(&witness)?)?,
        witness
    );
    let sealed = chain.last().context("no block")?;
    assert_eq!(
        &borsh::from_slice::<Sealed<()>>(&borsh::to_vec(sealed)?)?,
        sealed
    );
    assert_eq!(borsh::from_slice::<Genesis>(&borsh::to_vec(&g)?)?, g);
    Ok(())
}

fn rejects<T>(result: Result<T>, expected: &str) {
    match result {
        Ok(_) => panic!("accepted, expected: {expected}"),
        Err(e) => {
            let message = format!("{e:#}");
            assert!(
                message.contains(expected),
                "got: {message}; expected: {expected}"
            );
        }
    }
}

fn accept(w: Witness) -> Result<PublicValues> {
    check(w, |_, _| Ok(()))
}

/// Re-commits and re-signs a tampered body, as a malicious Omni would.
fn resign(w: &mut Witness) {
    w.block.header.txs = txs_commitment(&w.block.transactions);
    w.block.signature = omni().sign(&w.block.header);
}

/// Changes the parent proofs' claims.
fn parents(w: &mut Witness, f: impl FnOnce(&mut [PublicValues; 2])) {
    match &mut w.parents {
        Parents::Blocks(pvs) => f(pvs),
        Parents::Genesis => panic!("no parent blocks"),
    }
}

#[test]
fn rejections() -> Result<()> {
    let (prover, g) = (Recorder::default(), genesis()?);
    let mut nodes = nodes(&prover, &g)?;
    let chain = run(&mut nodes, &g, 4)?;
    let good = prover.0.borrow().last().cloned().context("no witness")?;
    accept(good.clone())?;
    let coord = good.block.header.coord;
    let h_g0 = g.header.commit();

    let tampered = |f: &dyn Fn(&mut Witness)| {
        let mut w = good.clone();
        f(&mut w);
        accept(w)
    };
    rejects(
        tampered(&|w| w.block.header.coord.t += 1),
        "invalid lattice coordinate",
    );
    rejects(tampered(&|w| w.vk = [7; 8]), "parent vk mismatch");
    rejects(
        check(good.clone(), |_, _| anyhow::bail!("no such proof")),
        "parent proof rejected",
    );
    rejects(
        tampered(&|w| parents(w, |p| p[0].p_r[0] = Hash([9; 32]))),
        "broken diamond",
    );
    rejects(
        tampered(&|w| parents(w, |p| p[0].p_l[1] = Hash([9; 32]))),
        "broken cyclic closure",
    );
    rejects(
        tampered(&|w| w.block.signature = Sig::ZERO),
        "bad Omni signature",
    );
    rejects(
        tampered(&|w| {
            let utxo = Utxo {
                owner: PublicKey::from(&users()[0]),
                amount: 1,
            };
            w.left.insert(Hash([9; 32]), utxo);
        }),
        "wrong left pre-state",
    );
    rejects(
        tampered(&|w| {
            let again = w.block.transactions[0].clone();
            w.block.transactions.push(again);
            resign(w);
        }),
        "missing input",
    );
    rejects(
        tampered(&|w| {
            let tx = &mut w.block.transactions[0];
            let thief = SigningKey::from_bytes(&[8; 32]);
            tx.sign(&h_g0, &coord, &[&thief, &thief]);
            resign(w);
        }),
        "bad owner signature",
    );

    // Amount rules: re-signed by the rightful owners of the first transaction.
    let amounts = |a: u64, b: u64| -> Result<PublicValues> {
        let mut w = good.clone();
        w.block.transactions.truncate(1);
        let owners = w.block.transactions[0]
            .inputs
            .iter()
            .map(|i| {
                let pool = match i.side {
                    Side::Left => &w.left,
                    Side::Right => &w.right,
                };
                let owner = pool.get(&i.id).context("no utxo")?.owner;
                users()
                    .into_iter()
                    .find(|k| PublicKey::from(k) == owner)
                    .context("no key")
            })
            .collect::<Result<Vec<_>>>()?;
        let tx = &mut w.block.transactions[0];
        tx.outputs[0].amount = a;
        tx.outputs[1].amount = b;
        tx.sign(&h_g0, &coord, &owners.iter().collect::<Vec<_>>());
        resign(&mut w);
        accept(w)
    };
    rejects(amounts(0, 2000), "zero output amount");
    rejects(amounts(u64::MAX, 1), "output sum overflow");
    rejects(amounts(5000, 5000), "unbalanced transaction");

    // Node-level: the last block is not on the strands of the diagonally opposite shard.
    let last = chain.last().context("no block")?;
    let c = last.block.header.coord;
    let other = usize::from((c.l + 1) % P * P + (c.r + 1) % P);
    rejects(
        nodes[other].receive(last),
        "block is on neither of this node's strands",
    );
    let same = usize::from(c.l * P + c.r);
    rejects(nodes[same].receive(last), "does not extend the strand tip");
    let mut forged = last.clone();
    forged.public.vk = [7; 8];
    rejects(nodes[same].receive(&forged), "wrong vk");
    Ok(())
}
