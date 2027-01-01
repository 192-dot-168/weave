# zk

- `guest/`: the SP1 program. Runs `weave::predicate::check` and recursively verifies both parent proofs.
- `host/`: the SP1 prover behind `weave::prover::Prover`, plus a demo that simulates all 9 shards.

Run everything from `mvp/`. Needs SP1 6.10.0 (`cargo-prove` and the `succinct` toolchain) and `protoc`.

```sh
export PROTOC=$HOME/.sp1/protoc/bin/protoc PATH="$HOME/.sp1/bin:$PATH"
cargo test -p weave                                  # core logic, native, no proofs
cargo build --release -p weave-host
target/release/weave-host execute --layers 6         # guest in the SP1 executor; parent proofs NOT checked
zk/prove-lowmem.sh 2                                 # real recursive compressed proofs, one worker per stage
```

Real proving needs more than 14.5 GB of free RAM to be reliable: under that cap, a 2-layer run proved 5 of its 6 blocks and was then killed for memory.

`vendor/sp1-zkvm` is SP1's published crate with one change, in `src/syscalls/verify.rs`: the deferred-proof digest uses the Poseidon2 precompile, which cuts a block with two proven parents from 1.95M to 0.63M cycles.
