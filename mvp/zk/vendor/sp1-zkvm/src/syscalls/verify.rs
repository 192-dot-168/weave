#[cfg(target_os = "zkvm")]
use core::arch::asm;

cfg_if::cfg_if! {
    if #[cfg(target_os = "zkvm")] {
        use crate::syscalls::VERIFY_SP1_PROOF;
        use crate::zkvm::DEFERRED_PROOFS_DIGEST;
        use sp1_primitives::SP1Field;
        use slop_algebra::{AbstractField, PrimeField32};
        use sp1_lib::poseidon2::Poseidon2State;
    }
}

#[no_mangle]
#[allow(unused_variables)]
pub fn syscall_verify_sp1_proof(vk_digest: &[u64; 4], pv_digest: &[u64; 4]) {
    #[cfg(target_os = "zkvm")]
    {
        // Call syscall to verify the next proof at runtime
        unsafe {
            asm!(
                "ecall",
                in("t0") VERIFY_SP1_PROOF,
                in("a0") vk_digest.as_ptr(),
                in("a1") pv_digest.as_ptr(),
            );
        }

        // Update digest to p2_hash(prev_digest[0..8] || vkey_digest[0..8] || pv_digest[0..32])
        // First 8 elements are previous hash (initially zero)
        let deferred_proofs_digest;
        // SAFETY: we have sole access because zkvm is single threaded.
        unsafe {
            deferred_proofs_digest = DEFERRED_PROOFS_DIGEST.as_mut().unwrap();
        }

        #[cfg(not(target_endian = "little"))]
        compile_error!("expected target to be little endian");
        // SAFETY: Arrays are always laid out in the obvious way. Any possible element value is
        // always valid. The pointee types have the same size, and the target of each transmute has
        // finer alignment than the source.
        // Although not a safety invariant, note that the guest target is always little-endian,
        // which was just sanity-checked, so this will always have the expected behavior.
        let vk_digest_words =
            unsafe { core::mem::transmute::<&[u64; 4], &[u32; 8]>(vk_digest) };
        // The words come from an untrusted witness, and the precompile requires canonical elements.
        assert!(
            vk_digest_words.iter().all(|&word| word < SP1Field::ORDER_U32),
            "vk digest word is not a canonical KoalaBear element"
        );
        // Remaining 32 elements are pv_digest, one element per byte
        let pv_digest_words =
            unsafe { core::mem::transmute::<&[u64; 4], &[u8; 32]>(pv_digest) }.map(u32::from);

        // Same hash as `sp1_primitives::hash_deferred_proof` (an overwrite-mode sponge of rate 8
        // without padding), computed with the Poseidon2 precompile, which takes canonical u32s.
        let mut state = Poseidon2State::default();
        state.absorb_field_block_unchecked(
            &deferred_proofs_digest.map(|element| element.as_canonical_u32()),
        );
        state.absorb_field_block_unchecked(vk_digest_words);
        for block in pv_digest_words.as_chunks::<8>().0 {
            state.absorb_field_block_unchecked(block);
        }
        *deferred_proofs_digest = state.output().map(SP1Field::from_canonical_u32);
    }

    #[cfg(not(target_os = "zkvm"))]
    unreachable!()
}
