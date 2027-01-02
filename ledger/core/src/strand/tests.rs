#![allow(clippy::unwrap_used)]

use super::*;
use crate::crypto::field::F;
use crate::crypto::signature::Key;
use crate::payment::Output;
use p3_field::PrimeCharacteristicRing;

const CHAIN: Digest = [F::ONE; 8];
const PLACE: Place = Place {
    chain: CHAIN,
    layer: 10,
    side: Side::Left,
    strand: 3,
    crossing: 5,
};

// A fresh key each time, so that tests never run out of leaves.
fn key(who: u32) -> Key {
    Key::new([F::from_u32(who); 8])
}

fn coin(n: u32, who: u32, amount: u64) -> Coin {
    Coin {
        id: [F::from_u32(1000 + n); 8],
        owner: key(who).address(),
        amount,
    }
}

fn out(who: u32, amount: u64, crosses: bool) -> Output {
    Output {
        owner: key(who).address(),
        amount,
        crosses,
    }
}

fn payment(inputs: &[Digest], fee: u64, outputs: &[Output]) -> Payment {
    let crosses = outputs.iter().any(|o| o.crosses);
    Payment {
        side: PLACE.side,
        strand: PLACE.strand,
        crossing: if crosses {
            PLACE.crossing
        } else {
            ANY_CROSSING
        },
        expiry: PLACE.layer,
        fee,
        inputs: inputs.to_vec(),
        outputs: outputs.to_vec(),
    }
}

fn sign_on(chain: &Digest, who: u32, payment: Payment) -> Signed {
    // A malformed payment has no id; `pay` rejects it before looking at signatures.
    let id = payment.id(chain).unwrap_or(EMPTY);
    let signatures = payment
        .inputs
        .iter()
        .map(|_| key(who).sign(&id).unwrap())
        .collect();
    Signed {
        payment,
        signatures,
    }
}

fn sign(who: u32, payment: Payment) -> Signed {
    sign_on(&CHAIN, who, payment)
}

fn strand() -> Strand {
    Strand::new(&[coin(0, 1, 100), coin(1, 1, 50), coin(2, 2, 7)]).unwrap()
}

fn rejected(payments: &[Signed]) {
    let mut s = strand();
    let (root, total) = (s.root(), s.total());
    assert!(s.pay(&PLACE, payments).is_err());
    assert_eq!((s.root(), s.total(), s.pot()), (root, total, 0));
}

#[test]
fn change_stays_crossing_leaves_and_the_fee_goes_to_the_pot() {
    let mut s = strand();
    let input = coin(0, 1, 100).id;
    let p = payment(&[input], 3, &[out(1, 60, false), out(2, 37, true)]);
    let old_root = s.root();
    let (traces, sent) = s.pay(&PLACE, &[sign(1, p)]).unwrap();

    let id = traces[0].id;
    let change = Payment::coin_id(&id, 0);
    assert_eq!(s.coin(&input), None);
    assert_eq!(s.coin(&change).unwrap().amount, 60);
    assert_eq!(s.coin(&Payment::coin_id(&id, 1)), None);
    assert_eq!(sent.len(), 1);
    assert_eq!((sent[0].id, sent[0].amount), (Payment::coin_id(&id, 1), 37));
    assert_eq!((s.total(), s.pot()), (157 - 37, 3));
    assert_ne!(s.root(), old_root);
    let remaining: Vec<Coin> = s.coins().copied().collect();
    let mut tree = Tree::new();
    // The change took the slot the spent coin left.
    for c in [*s.coin(&change).unwrap(), coin(1, 1, 50), coin(2, 2, 7)] {
        assert!(remaining.contains(&c));
        tree.insert(c.leaf().unwrap()).unwrap();
    }
    assert_eq!(s.root(), tree.root());
}

#[test]
fn every_recorded_path_replays_from_the_old_root_to_the_new() {
    let mut s = strand();
    let mut root = s.root();
    let first = sign(
        1,
        payment(
            &[coin(0, 1, 100).id, coin(1, 1, 50).id],
            1,
            &[out(1, 90, false), out(2, 40, true), out(1, 19, false)],
        ),
    );
    let change = Payment::coin_id(&first.payment.id(&CHAIN).unwrap(), 0);
    let second = sign(1, payment(&[change], 0, &[out(2, 90, false)]));
    let (payments, sent) = s.pay(&PLACE, &[first, second]).unwrap();
    let received = s.receive(&[coin(9, 2, 11)], 5).unwrap();
    let trace = Trace { payments, received };

    let mut replay = |path: &Path, before: Digest, after: Digest| {
        assert_eq!(path.root(&before), root);
        root = path.root(&after);
    };
    for p in &trace.payments {
        for spend in &p.spends {
            assert!(spend.signature.verify(&spend.coin.owner, &p.id));
            replay(&spend.path, spend.coin.leaf().unwrap(), EMPTY);
        }
        assert_eq!(p.kept.len(), p.payment.outputs.len());
        for (i, (path, o)) in p.kept.iter().zip(&p.payment.outputs).enumerate() {
            assert_eq!(path.is_none(), o.crosses);
            if let Some(path) = path {
                let new = Coin {
                    id: Payment::coin_id(&p.id, i),
                    owner: o.owner,
                    amount: o.amount,
                };
                replay(path, EMPTY, new.leaf().unwrap());
            }
        }
    }
    for (c, path) in &trace.received {
        replay(path, EMPTY, c.leaf().unwrap());
    }
    assert_eq!(root, s.root());
    assert_eq!(sent.len(), 1);
    assert_eq!(s.total(), 157 - 40 + 11 + 5);
    assert_eq!(s.pot(), 1 + 5);
}

#[test]
fn bad_payments_change_nothing() {
    let a = coin(0, 1, 100).id;
    let good = payment(&[a], 1, &[out(2, 99, false)]);
    let crossing = payment(&[a], 1, &[out(2, 99, true)]);
    assert!(strand().pay(&PLACE, &[sign(1, good.clone())]).is_ok());
    assert!(strand().pay(&PLACE, &[sign(1, crossing.clone())]).is_ok());

    let with = |base: &Payment, change: fn(&mut Payment)| {
        let mut p = base.clone();
        change(&mut p);
        rejected(&[sign(1, p)]);
    };
    rejected(&[sign(2, good.clone())]);
    let mut tampered = sign(1, good.clone());
    tampered.payment.outputs[0].owner = key(3).address();
    rejected(&[tampered]);
    let mut unsigned = sign(1, good.clone());
    unsigned.signatures.clear();
    rejected(&[unsigned]);
    with(&good, |p| p.inputs[0][0] += F::ONE);
    with(&good, |p| {
        p.inputs.push(p.inputs[0]);
        p.outputs[0].amount = 199;
    });
    with(&good, |p| p.fee = 2);
    with(&good, |p| p.fee = 0);
    with(&good, |p| {
        p.outputs.push(Output {
            amount: 0,
            ..p.outputs[0]
        });
    });
    with(&good, |p| p.outputs[0].amount = MAX_INT);
    with(&good, |p| p.expiry -= 1);
    with(&good, |p| p.strand += 1);
    with(&good, |p| p.side = Side::Right);
    with(&good, |p| p.crossing = PLACE.crossing);
    with(&crossing, |p| p.crossing += 1);
    with(&crossing, |p| p.crossing = ANY_CROSSING);
    rejected(&[sign_on(&[F::TWO; 8], 1, good.clone())]);
    // The first payment is fine, and is undone with the second.
    rejected(&[
        sign(1, good),
        sign(1, payment(&[a], 0, &[out(2, 100, false)])),
    ]);
}

#[test]
fn a_block_has_limits_on_payments_and_sent_coins() {
    let coins: Vec<Coin> = (0..5).map(|n| coin(n, 1, 4)).collect();
    let pays = |n: usize, outputs: &[Output]| -> Vec<Signed> {
        coins[..n]
            .iter()
            .map(|c| sign(1, payment(&[c.id], 4 - outputs.len() as u64, outputs)))
            .collect()
    };
    let mut s = Strand::new(&coins).unwrap();
    let root = s.root();
    assert!(s.pay(&PLACE, &pays(5, &[out(2, 1, false)])).is_err());
    assert!(s.pay(&PLACE, &pays(3, &[out(2, 1, true); 3])).is_err());
    assert_eq!((s.root(), s.total()), (root, 20));
    let (_, sent) = s.pay(&PLACE, &pays(4, &[out(2, 1, true); 2])).unwrap();
    assert_eq!(sent.len(), MAX_SENT);
    assert!(sent_digest(&sent).is_ok());
    assert!(sent_digest(&[sent[0]; MAX_SENT + 1]).is_err());
}

#[test]
fn bad_coins_are_not_received() {
    let mut s = strand();
    let (root, total) = (s.root(), s.total());
    let new = coin(9, 2, 1);
    assert!(s.receive(&[new, coin(0, 2, 1)], 0).is_err());
    assert!(s.receive(&[new, new], 0).is_err());
    assert!(s.receive(&[coin(9, 2, 0)], 0).is_err());
    assert!(s.receive(&[new], MAX_INT - total - 1).is_err());
    assert_eq!((s.root(), s.total()), (root, total));
    assert!(Strand::new(&[new, new]).is_err());
}
