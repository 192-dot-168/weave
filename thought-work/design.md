# Weave: ledger design

*Draft 3, 1 January 2027. The MVP is being built in `../ledger/`; see its README for what works.*

**Goal:** throughput that grows with the network, run by ordinary machines. Runtime proofs cover only what the lattice can't guarantee: that no strand was robbed.

**The idea in one paragraph.** Blocks form a lattice wrapped around a cylinder. Every coin lives on one strand, and every block header states the public total of the two strands meeting there. Your own two strands cross all the others once per turn, so you already hold everyone's latest total. Add them up: if they don't equal the supply, someone cheated, even in a shard you can't see.

**How sure each part is**

| Part | Status |
|---|---|
| Minting and value-creating forks are caught | Held in every simulation. Not formally proved |
| The same while the cylinder widens | Held in simulation |
| Two versions of one block are caught, even if the totals match | Held in simulation. Not in the code yet ([hash-sum.md](hash-sum.md)) |
| Theft inside a strand is caught | The claim to prove is tested. The proof system is chosen (section 14) |
| Finality | Borrowed from Ethereum, adapted here. Not tested |
| Throughput and costs | Arithmetic only |

---

## 1. Terms

| Term | Meaning |
|---|---|
| **Ring** | One layer of blocks. Target: one every 12 seconds |
| **Width `P`** | Blocks per layer. There are `P` left strands and `P` right strands |
| **Strand** | A line of blocks spiralling one way around the cylinder |
| **Crossing** | A block: one left strand meeting one right strand. Each such pair meets every `P` layers |
| **Turn** | `P` layers |
| **Total** | All coins on a strand, as a public unsigned integer |
| **Boundary** | The last `P` blocks on each of a block's two strands: the cyan lines in `../doc/img/dag.webp` |
| **Supply `N`** | All coins in existence at a given layer, known to everyone in advance |

**A header contains** its position, its two parents' hashes, the body's hash, the winning ticket and the maker's signature. For each of its two strands, it also has a hash of the strand's coins and three public numbers: *total*, *staked* and *voted*. It also commits to two **crossing lists**: the coins moving left to right, and right to left.

## 2. Who guarantees what

| Guarantee | Comes from | Work for a node |
|---|---|---|
| Lattice shape, boundary coverage, conservation | A proof written once, at design time | None |
| Signatures, coins exist and are unspent, amounts | Checking your own two strands | Milliseconds per layer |
| No minting anywhere | Adding up your boundary | One sum |
| Both strands of a block followed the same version | Adding up hash sums on your boundary | One more sum |
| No theft in strands you don't hold | One proof per strand, checked as it crosses yours | Two blocks' proofs per layer |
| No deep reversals | Staked finality votes | One more sum |

## 3. The supply check

At every crossing, before rewards:

    left_before + right_before = left_after + right_after

Every strand behind a block leaves that block's past through its boundary. So a block is acceptable only if:

    sum of the 2P totals on its boundary = N

**A compromised shard can't dodge this.** You don't ask whether it ran a check. It can lie about its totals, but the lie ends up in the sum you do yourself.

**An alarm proves itself.** It is the `2P` headers that don't add up. Anyone can check their links and their sum.

| Simulated attack, in blocks the node never sees | Result |
|---|---|
| None: honest lattices, widened at random | 3,926 blocks checked, all correct |
| Mint one coin | Flagged by all 10,320 blocks built on it |
| Join two versions of one block | Flagged by all 23,550 blocks that joined them |
| Several lies at once | The error equals the net lie in all 38,400 cases |
| One strand takes another's coins | **Never flagged** |

There were no false alarms.

**The supply check misses one kind of fork:** two versions of a block that state the same totals. Both strand proofs pass too, and someone is robbed. The fix is a second boundary sum, over block hashes. The attack, its cost and the incentives are in [hash-sum.md](hash-sum.md).

**Why not MimbleWimble?** It needs a range proof per coin, because any hidden amount could be negative. Here a negative could only hide in the `2P` totals, and those are unsigned numbers you read yourself. `mwac.v2` removes amounts but needs proof that a sum holds exactly `n` coins, which a sum alone can't show. Counting per strand, in the open, avoids the question.

## 4. Closing the theft gap

Lies that cancel out pass the supply check, so one strand could rob another. In totals alone, a robbery and a payment look the same. Only the owners' signatures tell them apart, and you never see those for other strands. Without trusting a watcher, that takes **proof-carrying data**: each strand carries a proof of its own history.

**What one strand's proof says**, for each block on it:
1. Every coin that left the strand existed and was signed for by its owner.
2. Payments balance, and the coins sent across are exactly those in the crossing list.
3. The only coins added are change, payments that stay on this strand, the other crossing list and the fixed reward.
4. The strand's total equals the sum of its coins.
5. The same was true of the previous block on this strand.

Point 5 makes it recursive, but only **along one line**. A strand's proof never includes another strand's proof.

**Why nothing has to be merged.** Every strand crosses yours once per turn, and you check its proof when it does. After one turn you have checked them all. The regular lattice does the merging that a proof over the whole DAG would otherwise do.

**What stays out of the proof:** the lattice's shape, the supply check, the lottery, finality and the merging of strands. It needs to be short, not secret, so zero knowledge isn't required.

**Tested** in `checks/strands.py`: 4,000 blocks for each of eight attacks, including stealing, redirecting a payment, unsigned spends and mint-and-rob. The two strand claims plus the header check agreed with full re-execution every time. This tests *what* to prove, not a proof system.

**When the proof is due: one turn later,** when the same two strands meet again.
- Until then, direct checks are the defence: strand holders, and miners checking six layers down (section 7).
- An overdue proof makes the block invalid, like a missing body. Miners build on another fork.
- Anyone with the block's body can make the proof, so a vanished miner doesn't block it.
- Finality waits for proofs (section 8), so **a finalized block can't contain a theft**, even if nobody honest was watching. This needs the hash sum too: without it, two strands can each prove a different version of one block.

## 5. Roles

- **Node:** holds two strands of its choice: their coins, their recent blocks and their payment queues.
- **Miner:** a node that wins a spot and builds the block there, even on strands it doesn't hold.
- **Staker:** locks coins on a strand, holds that strand, and votes on finality.
- **Wallet:** holds keys and knows which strand each coin is on.

Only the `2P` strands need holders, not the `P²` pairs, so the nodes needed grow in line with throughput.

## 6. Payments

**A coin** is an owner, an amount and a random salt. Its id comes from the payment that created it, so ids never repeat. A strand stores its coins as a hash tree.

**A payment contains:**

| Part | Rule |
|---|---|
| Coins spent | One or more, **all on one strand** |
| Coins created | Each goes to that strand or to one named crossing strand. Amounts are above zero |
| Fee | Goes to the strand's pot |
| Expiry | The last layer where it is valid |
| Signatures | One per coin spent, covering everything above |
| Evidence | Where each coin sits in the tree. Not signed, so a node can refresh it |

**Two rules keep each strand's proof independent:**
- **Spend from one strand at a time.** To merge coins from two strands, move one across first.
- **A coin that crosses can be spent from the next block on.** Without this rule, my test wrongly rejected about a fifth of honest blocks.

**Life of a payment:**
1. The wallet sends it to nodes holding the coin's strand.
2. They check it, queue it and attach the evidence.
3. Whoever wins the strand's next spot collects the queues of both strands crossing there.
4. If that miner skips it, a different random miner gets the next chance one layer later.

If the recipient is paid **on the strand where the coin already is**, the payment doesn't wait for the cylinder. Only moving a coin to another strand does: up to one turn for a left and a right strand, and two crossings if both go the same way.

How pots pay miners, holders and provers is deferred with the game theory.

## 7. Making a block

**The lottery.** RandomX proof-of-work, tied to a recent random value, buys a ticket. The ticket's hash picks the spot, so nobody can aim. The luckiest ticket leads, and the others are backups. Winners know their spot in advance.

**The winner must:**
1. Check every block in the six layers beneath the spot: 27 blocks. A missing body counts as an invalid block.
2. Check that the parents share the same grandparent, and that both strands agree on their last meeting.
3. Fetch the boundary headers and do the supply check.
4. Build from the two strands' queues.

**Nobody shows up?** After a timeout, the spot gets a fixed empty block. It carries no payments and scores no luck, so the lattice never waits on one miner.

**Why six layers?** If no honest holder speaks up, a 25% attacker gets past a one-layer check 1 time in 16. Expected thefts per year at `P = 1,000`, with an attempt at every spot attackers win:

| Layers checked | 25% attacker | 33% attacker |
|---|---|---|
| 1 | 40 million | 90 million |
| 3 | 3,000 | 40,000 |
| 5 | 0.0006 | 0.2 |
| **6** | **0.00000004** | **0.00009** |

The depth needed rises slowly with `P`.

**RandomX details.** The random value goes in the hashed input, and the RandomX key changes on a slow schedule. Light checking needs 256 MB and about 16 ms per ticket in one published run, so 27 tickets take about 0.4 s. Miners don't recheck every boundary ticket; strand holders check each one as it arrives.

## 8. Forks and finality

**Picking a tip.** Prefer the fork with the most ticket luck along your own two strands. Depth for under a one-in-a-million reversal, in a model with no network delay or withheld blocks:

| Attacker's hash power | Layers | Time |
|---|---|---|
| 10% | 22 | 4 min |
| 25% | 79 | 16 min |
| 33% | 183 | 37 min |

**Locking it in.** Finality works as in Ethereum:
- A whole ring becomes a checkpoint, at most once per turn.
- Each staker votes once per checkpoint. Voting for two conflicting ones is slashed.
- A staker votes only after meeting every strand with a valid proof that covers the checkpoint.
- Two thirds of stake justifies a checkpoint. Justifying the next one finalizes it, and nodes never drop a finalized checkpoint.
- **The tally is a boundary sum**, just like the supply: add up *voted* and *staked* over all strands.
- A captured strand can fake votes only up to its own stake, so count that stake as the attacker's.

Waiting for proofs adds one to two turns, so expect three to five in all: 1 to 1.7 hours at `P = 100`, and 10 to 17 hours at `P = 1,000`.

**Stake rules,** copied from other chains:
- Stake stays on the strand where it was locked.
- Leaving takes 21 days, as on Cosmos, and it can still be slashed until then.
- Each strand limits how fast stake enters or leaves, as Ethereum does network-wide.
- Votes count against the stake recorded at the last finalized checkpoint.

**Newcomers** start from a recent finalized checkpoint. They can check totals at once, and each strand's whole history from its proof as it crosses theirs.

## 9. Width

- `P` only ever grows.
- It should grow when blocks are full and on time. Hash power alone doesn't count, because miners can't serve strands nobody holds.
- New strands are born in pairs between existing ones, with a total of zero. They take over their neighbours' older headers, which keeps every boundary complete.

**A strand nobody holds** is a stall: its payments wait while its spots get empty blocks. If every copy of its coins is lost, those coins are gone. Stakers holding their own strand are the protection.

## 10. Issuance

Amounts are deferred. The shape isn't, because the supply check needs everyone to know `N` without trusting blocks they can't see:

- Every strand earns the same fixed amount each layer, **even for empty blocks**. It waits in a pot on that strand, and the pot counts towards the total.
- **Nothing is ever burned.** Fees and slashed stake go to the pot.
- Part of a miner's pay must not depend on fees, or nobody would build on quiet strands.

## 11. What it costs

Assumes 400 payments per block, 2.5 KB per payment with evidence, and 400-byte headers.

| For | Cost | Grows with `P`? |
|---|---|---|
| Node: download | 2 MB per layer, about 1.3 Mbit/s | No |
| Node: signatures | 1,600 per layer, about 60 ms (27,000 per second, measured on your laptop) | No |
| Node: strand proofs | 4 per layer, about 1.2 MB at 300 KB each | No |
| Prover: one block | 800 signatures plus coin updates, due within one turn: 20 min at `P = 100` | No, and the deadline gets easier |
| Miner: blocks to check | 27 MB per win, spread over six layers | Slowly |
| Miner: boundary headers | 80 KB at `P = 100`, 800 KB at `P = 1,000` | **Yes** |

| Width | Payments per second | Longest wait for a crossing |
|---|---|---|
| 100 | 3,300 | 20 min |
| 1,000 | 33,000 | 3.3 hours |
| 10,000 | 330,000 | 33 hours |

**Can a laptop make the proofs?** Probably, but it's untested. leanVM reports proving about 1,900 hash-based signatures per second in about 4 GB on an M4 Max. At anything near that rate, a block takes seconds and has minutes. This needs hash-based signatures, which are 1 to 3 KB each instead of 64 bytes, so blocks would be larger than assumed above until they are proved.

**So it isn't unbounded.** Waiting grows with width, a winning miner's download grows with width, and one strand stays at about 33 payments per second. It scales independent payments, not one busy app.

## 12. Later: the hypercylinder

Add a dimension, and each layer becomes a surface instead of a ring. Blocks then have three parents and sit on three strands, and the Saros becomes a hyperdiamond.

| 256 spots per layer, simulated | Cylinder | Hypercylinder |
|---|---|---|
| Layers until a block has the whole network behind it | 255 | **30** |
| Strand totals found on your own strands | 512 of 512 | **93 of 768** |
| Headers needed for the supply check | 511 | 721 |

- **It fixes waiting.** At 10,000 spots, that wait drops from 33 hours to 40 minutes.
- **It breaks the simple boundary,** because two strands no longer always meet. The boundary becomes the hyperdiamond's surface: full blocks on your strands, headers only on the surface.
- **It doesn't fix** the miner's growing download or the speed of a single strand.
- It changes the block format, so treat it as a planned upgrade.

## 13. The whole argument

**Proved once, on paper:**
1. *Conservation:* in any past where every crossing conserves its totals, the strands leaving that past hold exactly the supply. State it for **any** past, so it covers widening, the hypercylinder and the fixed reward.
2. *Coverage:* on the cylinder, a block's two strands are that whole boundary, and they meet every other strand within a turn.
3. *Independence:* if every strand's claim holds and the headers match, the whole ledger is valid. "Match" means both strands of every block followed the same version, which the hash sum enforces.

**Proved at runtime:** one claim per strand, extended block by block (section 4).

**Checked by each node:** headers, the supply sum, the hash sum, and each strand's proof as it crosses.

Together these leave no unseen step to trust. They still assume the proof system is sound, and that less than a third of stake is dishonest for finality.

On the hypercylinder, strands no longer all meet, so point 2 fails. Proofs would have to be collected across the surface, or merged.

## 14. Settled for the MVP, and still open

| # | Question | Answer, 1 January 2027 |
|---|---|---|
| 1 | **Widening trigger:** what stops a captured shard from faking "full and on time"? | Nothing, and nobody is hurt by it. To be formalized with the game theory |
| 2 | **Stake limit:** how fast stake may enter or leave a strand | Later |
| 3 | **Votes:** how signatures are combined cheaply | Later |
| 4 | **Clock:** timeouts need agreement on the time within a few seconds | Later |
| 5 | **Random value:** which block supplies it, and how often | RANDAO: every maker reveals a secret it committed to in its ticket |
| 6 | **Proof system** | Plonky3-recursion. leanVM now only aggregates a fixed set of signatures, so a strand claim would mean writing our own guest. Plonky3-recursion already merges adjacent state transitions, which is what a strand proof is |
| 7 | **Signatures** | Hash-based, over the same hash the proofs use |
| 8 | Reward amounts, fee split, hyperdimensionality, game theory | Deferred |

**The MVP uses `P = 3` and proof of authority**, so it leaves out the lottery, RANDAO, fork choice, finality and widening. It exists to show the supply check and the strand proofs working. Its exact formats are in `../ledger/SPEC.md`.

---

## Appendix A. Cases

| Case | Outcome |
|---|---|
| Double spend on one strand | The coin is already gone. Holders and the next miner reject the block |
| Double spend across two forks | Joining them creates value, so the supply check fails |
| One spot signed in two versions with equal totals | Each strand's proof passes and so does the supply check. Only the hash sum is off |
| Minted coin in a captured shard | Every later block's supply check is off by that amount |
| Theft in a strand nobody honest watches | Its proof can't be made. The block becomes invalid when the proof falls due, and it is never finalized |
| Hidden block body | Treated as invalid. Miners build on another block |
| Spot with no miner | Empty block. Payments wait one layer |

## Appendix B. The MVP's ten invariants

| # | In this design |
|---|---|
| 1. Recursive proof per block | Narrowed to one proof per strand, along that strand only |
| 2. Valid position, two parents | Kept, checked directly |
| 3. Shared grandparent | Kept, checked directly |
| 4. Strands agree on their last meeting | Kept |
| 5. Omni signs every block | Replaced by the lottery and finality |
| 6. A block touches only its two strands | Kept |
| 7. Inputs exist and are spent once | Kept, checked by holders and miners |
| 8. Owners sign | Kept. A payment now names only the strands it uses |
| 9. Inputs equal outputs | Kept, and extended to strand totals |
| 10. A node sees only its two strands | Kept for full blocks. Miners also check blocks near their spot |

## Appendix C. Considered and rejected

| Idea | Why not |
|---|---|
| One recursive proof over the whole DAG | Proves things the lattice already guarantees, and makes miners wait for provers |
| No proofs at all | Theft would depend on someone honest watching each strand |
| Payments spending from two strands at once | Ties the two strands' proofs together |
| Sum certificates alone (`mwac.v2`) | A minted coin passed both of its checks in a toy test |
| Miners choosing their shard | Small attackers can aim at one spot |
| Nodes holding one strand | They would see only half the totals |
| Scoring forks by all work behind a block | Unseen blocks could lie about it |
| Shrinking the cylinder | Adds complexity for little gain |

## Appendix D. Rerunning the numbers

    python3 checks/boundary.py      # section 3
    python3 checks/forks.py         # hash-sum.md
    python3 checks/strands.py       # section 4
    python3 checks/settling.py      # section 8, reversal depths
    python3 checks/dimensions.py    # section 12

Sources: [leanVM](https://github.com/leanEthereum/leanVM), [Plonky3-recursion](https://github.com/Plonky3/Plonky3-recursion), [RandomX](https://github.com/tevador/RandomX), [Cosmos unbonding](https://docs.blockdaemon.com/docs/cosmos-specific-info), [Ethereum exit queue](https://docs.beaconcha.in/faqs/understanding-validator-queues).
