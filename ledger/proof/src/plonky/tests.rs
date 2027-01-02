#![allow(clippy::unwrap_used)]

use super::*;
use crate::circuit::gadget::{Gadget, quads};
use p3_circuit::StatementExport;
use p3_field::PrimeCharacteristicRing;
use weave_ledger::crypto::field::{Digest, compress};

/// A prover who hashes something other than what the rest of the circuit says must be caught,
/// whichever of the four input quads differs.
#[test]
fn every_hash_input_is_bound() {
    type W = (Digest, Digest);
    let mut g = Gadget::<W>::default();
    let a = g.digest(|w| w.0);
    let b = g.digest(|w| w.1);
    let out = g.compress(a, b).unwrap();
    let built = g.build(&out.map(StatementExport::Extension)).unwrap();
    let prover = CircuitProver::new(built, Security::TOY).unwrap();

    let real: W = ([F::from_u32(7); 8], [F::from_u32(8); 8]);
    let traces = prover.run(&real).unwrap();
    let statement = compress(&real.0, &real.1);
    let honest = prover.prove(&traces).unwrap();
    prover.verifier().verify(&honest, &statement).unwrap();

    for quad in 0..4 {
        let mut traces = prover.run(&real).unwrap();
        assert_eq!(
            traces.public_trace.values[quad],
            [quads(&real.0), quads(&real.1)].concat()[quad]
        );
        traces.public_trace.values[quad] += Quad::ONE;
        // The prover may notice by itself; if not, the verifier must.
        let forged =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| prover.prove(&traces)));
        if let Ok(Ok(proof)) = forged {
            assert!(
                prover.verifier().verify(&proof, &statement).is_err(),
                "input {quad} is unbound"
            );
            println!("input {quad}: refused by the verifier");
        } else {
            println!("input {quad}: refused by the prover");
        }
    }
}
