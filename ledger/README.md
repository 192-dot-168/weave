# Weave ledger, MVP

`P = 3`, one authority signs every block. It shows two things working: **the supply check** catches coins made from nothing, and **strand proofs** catch theft. Why it's built this way: [`../thought-work/design.md`](../thought-work/design.md). Exact bytes: [`SPEC.md`](SPEC.md).

## The whole thing in six lines

1. Coins live on **strands**: 3 left, 3 right.
2. A **block** sits at `(l, r, t)`. It moves left strand `l` and right strand `r` forward by one layer.
3. In a block, each strand makes its payments, then takes the coins the other one sent.
4. The header states both strands' **totals**, in the open.
5. A **node** holds one strand of each side. Every other strand crosses them within 3 layers, so it can add up all totals: the supply check.
6. Theft doesn't change the sum, so each strand also gives a **proof** that it kept the rules, due one turn (3 layers) after it crosses you.

**Assumed, not checked:** consensus allows only one block at each `(l, r, t)`. Here, that means the authority never signs two.

## Where to read

Start with `core`. It is the whole ledger without proofs, and each file only uses the ones above it, apart from a few shared types.

| `core/src/` | |
|---|---|
| `lattice.rs` | Which strands cross at which layer |
| `payment.rs` | Coins and payments |
| `strand.rs` | One strand's coins, and the rules for changing them |
| `block.rs` | Headers, blocks, and making one |
| `supply.rs` | The supply check |
| `node.rs` | Everything a node checks. **If you read one file, read this** |
| `crypto/` | Hash, signatures, coin tree. Can be taken on trust at first |

| `proof/src/` | |
|---|---|
| `sim.rs` | A whole network, with an authority that can cheat |
| `prover.rs` | Making and checking strand proofs |
| `circuit.rs`, `circuit/` | What is proved: the rules of `strand.rs` again, as equations |
| `plonky.rs` | Plumbing to the proof library |
| `merge.rs` | Extra: squeezes a long history into a few proofs |
| `memory.rs` | Caps how much memory proving can use |

Each file's tests are next to it, in `<file>/tests.rs`.

## Running it

From this folder. The demo takes about half a minute: an honest network, one that mints, and one that steals.

```bash
./capped.sh cargo run --release
```

```bash
./capped.sh cargo test
```

`capped.sh` limits a build to 8 GB. Proving limits itself to 3 GB; set `WEAVE_PROVER_MEMORY_MB` to change that.

## Not built

Lottery, fork choice, finality, widening, spending the pots, networking, storage. A node that refuses a block stops for good.
