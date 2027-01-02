# Ledger MVP: exact formats

Design and reasons: `../thought-work/design.md`. This file says what the code must do, byte for byte.

**Scope: `P = 3` and proof of authority**, like the first MVP in `../mvp/`. One key, named in the genesis, signs every block. So there is no lottery, RANDAO, fork choice, finality or widening here.

## Field and hash

- `F` is KoalaBear, `p = 2^31 - 2^24 + 1`. A **digest** is 8 elements of `F`.
- `perm` is Plonky3's default Poseidon2 on 16 elements.
- **Compression**, the only primitive: `C(a, b)[i] = perm(a || b)[i] + a[i]` for `i < 8`. The added `a` is what makes it one-way: without it, anyone can run `perm` backwards.
- **Hash** of `n` elements under a domain: start from `h = [domain, n, 0, 0, 0, 0, 0, 0]`, pad the input with zeros to a multiple of 8, then `h = C(h, block)` for each block. At least one block is always absorbed.
- Integers below `2^60` are three 20-bit limbs, lowest first. This covers amounts, totals and layers. Anything else is rejected.
- **Everything is laid out in groups of 4 elements**, because the proofs work on 4 at a time. `[n]` below means a 60-bit integer's three limbs and a zero.

| Domain | Number | Domain | Number |
|---|---|---|---|
| `CHAIN` | 1 | `COIN` | 6 |
| `OTS_KEY` | 2 | `PAYMENT` | 7 |
| `KEY_NODE` | 3 | `COIN_ID` | 8 |
| `ADDRESS` | 4 | `LIST` | 9 |
| (unused) | 5 | `HEADER` | 10 |
| `BODY` | 11 | | |
| `GENESIS` | 15 | `KEYGEN` | 16 |

## Signatures

Winternitz one-time signatures, base 4, under a small Merkle tree.

- A **key** has `2^3 = 8` leaves, so it can sign 8 times. The authority's key works the same way but is deeper, since it signs every block: depth 10 allows 1,024 blocks. Signing two messages with one leaf can leak the key, so the signer counts leaves and refuses a ninth signature.
- **Message:** a digest. Each element is 16 base-4 digits, lowest first, from its canonical value (the 16th is 0 or 1): 128 digits. The checksum `sum(3 - digit)` adds 5 more, lowest first. So there are **133 chains**.
- **Secrets** come from one 8-element master digest. `seed` is the first 4 of `hash(KEYGEN, [master, 0xFFFFFF])`, and chain `c` of leaf `k` starts at the first 4 of `hash(KEYGEN, [master, k, c])`. Every signature uses a new leaf, even for the same message. A wallet must save how many leaves it has used.
- **Chain values** are 4 elements. Step `s` (0, 1, 2) of chain `c` of leaf `k`: `x' = first 4 of C([x, 0,0,0,0], [CHAIN, k, c, s, seed])`, where `seed` is the key's 4 public elements.
- A signature gives chain `c` at step `digit`; the verifier walks the other `3 - digit` steps.
- **Leaf** = `hash(OTS_KEY, [seed, k,0,0,0, all 133 chain ends])`.
- **Key tree node** = `hash(KEY_NODE, [left, right])`, one per level. Bit 0 of `k` says whether the leaf is a right child, and so on up.
- **Address** = `hash(ADDRESS, [seed, root])`. This is what owns a coin.
- **Signature** = `seed`, `k`, 133 chain values, 3 siblings.

## Coins

- A **coin** is `id` (digest), `owner` (address), `amount` (1 to `2^60 - 1`). Its leaf is `hash(COIN, [id, owner, [amount]])`.
- Each strand keeps its coins in a tree of depth **16**. Empty leaves are eight zeros. Nodes are `C(left, right)` with no domain: depth is fixed, so a node can't pass for a leaf. Bit `i` of a slot, lowest first, is 1 when the node at height `i` is a right child. Leaves come from `hash(COIN, ..)`.
- A new coin takes the lowest empty slot. The proof only requires the slot to have been empty.

## Payments

- Spends 1 or 2 coins, all on one strand. Creates 1 to 4. Pays a fee of 0 or more.
- **Payment id** = `hash(PAYMENT, ..)` of these 88 elements. Every spender signs it.

| Field | Elements |
|---|---|
| `chain`: the genesis digest | 8 |
| `side` (0 left, 1 right), `strand`, `crossing`, 0 | 4 |
| `[expiry]`, `[fee]`, zeros | 12 |
| 2 coin ids being spent, zeros if unused | 16 |
| 4 outputs: `owner`, then amount limbs and `kind` | 48 |

- `kind` is 0 for unused (and then the whole output is zero), 1 for staying on this strand, 2 for crossing.
- **Coin id** of output `i` = `hash(COIN_ID, [payment id, i,0,0,0])`.
- `sum(inputs) = sum(outputs) + fee`. The fee goes to the strand's pot.
- Valid in a block at layer `t` only if `t <= expiry`, and the block is the crossing of the two named strands. A payment with no crossing output names the crossing strand as `0xFFFFFF` and is valid at any crossing.

## A block

Order matters, and it is the same for each of the two strands:

1. Apply that strand's payments in order, to its own tree. Change is spendable at once.
2. Add the coins arriving from the other strand, in the order of the other strand's sent list.
3. Add the fixed reward to the strand's pot.

`new total = old total - sent + received + reward`. The reward is **1,000** per strand per layer, a placeholder. The pot is `total - sum of coins`; nothing can spend it yet.

A strand brings at most **4** payments to a block and sends at most **8** coins across.

**Sent list** digest: start from `[LIST, 0, 0, 0, 0, 0, 0, 0]`, then `h = C(h, coin leaf)` for each coin in order.

**Header**, in this order, every field as elements of `F`:

| Field | Elements |
|---|---|
| `[layer]` | 4 |
| `strand[Left]`, `strand[Right]`, 0, 0 | 4 |
| `parent[Left]`, `parent[Right]`: the previous block on each strand | 16 |
| `root[Left]`, `root[Right]` | 16 |
| `[total[Left]]`, `[total[Right]]` | 8 |
| `sent[Left]`, `sent[Right]`: sent list digests | 16 |
| `body` | 8 |

The **block id** is `hash(HEADER, those 72 elements)`. The authority signs it. `body` is `hash(BODY, [all payment ids on the left, then the right])`, zero-padded to 4 on each side.

## The lattice

- Width `P` is 3. Strands are numbered `0..P` on each side.
- At layer `t`, left `l` meets right `r` when `l + r = t (mod P)`.
- Consensus is assumed to allow only one block per `(l, r, t)`. The ledger doesn't check this.
- Layer 0 is the genesis ring: `P` headers with zero parents, sent lists and bodies. The genesis digest is `hash(GENESIS, [authority, the P block ids])`, with block `i` being the one on left strand `i`.

## Strand proof

For one side `s` and one block:

- **State** = `[s, strand number, block id, chain]`, 18 elements. `chain` is the genesis digest.
- **Statement** = `[state before, state after, 1]`. Merging two adjacent statements adds the counts.
- The proof opens both headers and shows: `parent[s]` of the new one is the old one's id, both name this strand, and root, total and sent lists follow the block rules above for side `s`, including each payment's strands and expiry, and that layers go up by one.
- It never looks at the other strand's coins, only at its sent list.

The proof does not open `body`. It shows that *some* validly signed payments lead to the new state, which is all that theft needs.

Checked outside the proof: parents' positions, that the body is published and matches, the supply sum, the authority's signature and the pairing of strands.

### How hashes are bound in the proof

`C(a, b)` uses Plonky3-recursion's degree-4 Poseidon2 table with all four input limbs given. Its degree-1 table must never be used here: it silently leaves inputs 8 to 15 unbound, so a prover could pick `b` freely. `proof/` has a test for this.
