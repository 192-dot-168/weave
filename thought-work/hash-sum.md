# The hash sum: catching a block signed in two versions

> **Shelved, 2 January 2027.** Consensus allows only one block per `(l, r, t)`, so this can't happen and the ledger doesn't check for it. Kept as a record of what goes wrong if consensus fails at that.

*2 January 2027. Simulated in `checks/forks.py`; not in the design or the ledger code.*

**The hole.** Each strand's proof covers one side of a block. Nothing makes the two strands prove the *same* block. So one spot can be signed twice, the left strand can follow one version and the right strand the other, and both proofs are honest.

**The fix.** Each strand carries a running sum of its blocks' hashes. Every block sits on one left and one right strand, so the left sums must add up to the right sums. Any node can check that with headers it already holds.

---

## 1. The attack

Victor pays Rita 100, from left strand `l` to right strand `r`. Mallory owns a coin of 100 on `r`, and makes the block where `l` and `r` cross. Mallory signs that spot twice:

| | Version A, shown to `l` | Version B, shown to `r` |
|---|---|---|
| Victor's 100 | Leaves `l` for Rita | Not mentioned |
| Mallory's 100 | Arrives on `l` from `r` | Not mentioned |
| Totals of `l` and `r` | Unchanged | Unchanged |

Strand `l` continues from A and strand `r` from B. Once later blocks join them:

| | Before | After |
|---|---|---|
| Victor | 100 on `l` | 0 |
| Rita | 0 | **0**: the coin never arrived on `r` |
| Mallory | 100 on `r` | **200**: 100 still on `r`, 100 more on `l` |

**Why today's checks miss it**

| Check | Why it passes |
|---|---|
| Supply | Both versions state the same totals. No block is ever off, even briefly |
| Proof of `l` | Everything on A's left side was signed for and balances |
| Proof of `r` | The same for B's right side |
| Lattice shape | It does break, but only in two places: two layers up, where the parents don't share a grandparent, and where `l` and `r` next meet. Of the `P²` pairs of strands a node can hold, 2 notice |

**The clumsier variant** uses two forks, one that gains 100 and one that loses 100. The supply check flags blocks that have only one of them behind them, about a tenth in the simulation. The single swap is better for the attacker in every way.

**What limits the take.** In each block, the smaller of:
- what honest people send across at that spot, and
- what Mallory can put up in matching amounts. This money is not spent, so the next swap can be twice as big.

## 2. What the attacker needs

| Resource | MVP (one authority) | Full design (lottery) |
|---|---|---|
| **The spot itself** | The authority's key | One winning ticket. Nothing yet stops it being used for two versions |
| **The block two layers up**, which visibly breaks the shape | Same key | That spot, plus every spot in the six layers above it, because honest miners check that far down: 29 wins in all |
| **Where `l` and `r` meet again**, every turn | Same key | That spot too, or an honest miner there refuses |
| **Matching money** on the other strand | Yes, and it comes back | Same |
| **A payment to rob** crossing there | Just wait for one | Same |
| **Control of who sees which version** | Holders of `l` must not compare notes with holders of `r` | Same, against a public network |
| **Computing power** | None beyond normal | The 29 wins |
| **Breaking any cryptography** | No | No |

**In the MVP this is one key and no cost.** In the full design, luck alone almost never gets there: at `P = 1,000`, a 25% attacker expects about 0.00000001 successes a year, and a 33% attacker 0.00003. That is as hard as a theft. This assumes miners check the shape of all the blocks beneath them, not only of their own parents.

But a theft has a second defence, the proof, and a fork has none. If miners cut corners, or the attacker briefly has most of the hash power, a swap could be **finalized**, and nobody outside those two places would ever know. The hash sum is that second defence.

## 3. The check

Each header gets one new field per strand, `past`:

    past(block, strand) = past(parent, strand) + E(parent id)

- `E` stretches a block id into a list of field elements, using the same hash under its own domain.
- It covers only *earlier* blocks, because a header can't contain its own hash.
- Genesis blocks count as zero.

At a crossing of its own two strands, a node already has the latest header of all `2P` strands. It checks:

    sum over left strands of  past + E(latest id)
      =  sum over right strands of  past + E(latest id)

The strand proof gets one more line: `past` was updated correctly. It already opens both headers.

**Why it works.** A block that both its strands agree on counts once on each side and cancels. Two versions leave `E(A) − E(B)`, which stays in the sum forever. So if the sums match and the proofs hold, every block was followed by both its strands, and every coin sent was received exactly once. This is the "headers match" that design section 13, point 3 assumes and nothing enforced.

**Lying about `past`** to hide the gap makes that strand's proof impossible, so it is caught like a theft, up to one turn later.

| Simulated, 120 runs each at `P` = 3, 5 and 8 | Blocks joining two versions | Supply check | Hash sum |
|---|---|---|---|
| Honest | 0 | 0 | 0 |
| One fork that gains value | 13,520 | 13,520 | 13,520 |
| Two forks that cancel | 14,781 | 1,400 | **14,781** |
| One swap | 13,520 | **0** | **13,520** |

There were no false alarms. **Every** pair of strands noticed the swap, at most `2P − 1` layers later: 5 layers at `P = 3`, or about 40 minutes at `P = 100`.

### How wide the sum must be

Sums are easier to cancel than hashes are to collide. An attacker making several forks at once can try many versions of each and search for a set that adds to zero (Wagner's generalized birthday attack). More spots make it cheaper. Work needed, as a power of 2, if one attacker makes an entire layer:

| Width `P` | 8 elements (a normal digest) | 16 | 32 | 48 | 64 |
|---|---|---|---|---|---|
| 3 | 85 | **167** | 333 | 498 | 663 |
| 100 | 38 | 69 | **131** | 193 | 255 |
| 1,000 | 33 | 55 | 100 | **145** | 190 |
| 10,000 | 31 | 47 | 80 | 113 | **146** |

- **An ordinary digest is not enough.** At `P = 100`, about 2^38 work is within reach of one good machine.
- **Use 16 elements for the MVP**, which adds 128 bytes to a header.
- **Use 64 later,** since the cylinder only grows. That adds 512 bytes, so headers more than double and so does the miner's boundary download.
- XOR would not work at any of these widths: cancelling it is simple linear algebra.

These figures cover that one search method. Nobody has reviewed them.

### What it doesn't catch

- **Two whole branches,** each consistent, shown to different people. Nothing joins them, so nothing is off. That takes finality, or in the MVP, trust in the authority.
- **Who did it.** The sum says that *some* spot has two versions. To find it, compare the strands' block lists. The two signed headers are then proof against their maker.
- **Hidden bodies.** That is a separate rule.

## 4. Incentives

`G` is the amount stolen. Reward amounts are still deferred, so this only says which way each person is pushed.

### Who loses

A minted coin dilutes everyone. **A swap hurts only the people robbed.** The supply stays right, so no other holder loses anything, and nobody else has a reason to look. That is why this can't be left to goodwill: the check has to be automatic, and free.

### Honest participants

| Who | Without the hash sum | With it |
|---|---|---|
| **Recipient** (Rita) | Sees nothing arrive. With Victor's copy of version A, can prove the fraud, but no rule makes anyone act on it | Waits for the check before handing over goods, and loses nothing |
| **Sender** (Victor) | Coin gone, and holds a signed block saying it was delivered | The joined branch is refused. On whichever version survives, the payment either happened in full or not at all |
| **Node** | No reason to suspect anything. May accept Mallory's extra coins | Checks for its own sake: coins on a refused branch are worthless. Costs `2P` additions and `2P` short hashes on headers it already has |
| **Miner** | Loses nothing by building on a fork | Loses the block's reward if others refuse the branch, so checking pays as long as most others check |
| **Staker** | Could finalize a theft unknowingly | Can refuse to vote. Nothing *punishes* voting for a bad sum yet (question 2 below) |
| **Prover** | Unaffected | Slightly more work per block. Not measured |

**Is anyone tempted to skip it?** The usual trap is that checking costs money and everyone hopes someone else does it. Here it costs almost nothing, and a node that skips it risks its own money. What remains is laziness, so it should be a rule of block validity, not an option.

**Can victims be bought off?** Not at a profit. Rita loses `G` and Mallory gains `G`, so silence costs Mallory the whole gain. Without the sum, though, Mallory needn't bother, since a complaint changes nothing.

### Malicious participants

| Who | Gain without it | Gain with it | What it costs them |
|---|---|---|---|
| **The MVP's authority** | `G` per block, repeatable, invisible to most nodes | Nothing from anyone who waits for the check. Can still stop the chain, but it always could by not signing | Its name: two signatures on one spot are proof |
| **A miner with a small share** | `G`, with negligible odds | Nothing | The rewards of every block on the refused branch |
| **A miner with a brief majority** | `G`, and it can be finalized | Nothing finalized, if stakers check | The same, plus the hash power |
| **Holders of `l` or `r`, bribed** | A cut for hiding the other version | Nothing: nodes that hold neither strand catch it | The bribe |
| **A colluding "victim"** | Nothing: the coin lost is their own | Nothing | |
| **A vandal** | Quiet corruption | Can sign two versions just to waste time. Miners keep one and drop the other | Nothing, today (question 1 below) |

**In short,** the attack pays when

    G × (chance of cashing out before anyone refuses)  >  rewards lost + name lost

Today, in the MVP, that chance is close to 1 and rewards lost are 0. With the sum, the chance is 0 against anyone who waits. Mallory can only cheat people who accept a payment early.

**How long to wait:** until your own check covers the payment, at most `2P − 1` layers, plus up to one turn for the proofs behind it. Call it three turns: 9 layers in the MVP, an hour at `P = 100`, and 10 hours at `P = 1,000`. That fits inside the three to five turns finality already takes.

## 5. Other fixes considered

| Idea | Why not |
|---|---|
| Each strand remembers its last block with every other strand, and proves it | Caught only when `l` and `r` meet, unless everyone compares all `P²` entries. The sum is that comparison, compressed |
| Have nodes gossip headers and look for two versions | Works only if someone honest sees both. Good for finding the culprit, not for safety |
| One proof covering both strands of a block | Ties the strands' proofs together, and soon proves the whole lattice |

## 6. Still to decide

1. **Should signing two versions cost something?** Two signed headers for one ticket could forfeit the maker's reward. Without that, forking to annoy people is free.
2. **Should stakers be slashed for voting for a checkpoint whose sums don't match?** The evidence is `2P` headers, which anyone can add up.
3. **Should whoever reports a fork be paid?** Probably not needed, since checking protects the checker.
4. **What does the MVP do when the alarm goes off?** With one authority there is no other branch, so every honest node stops for good. That is right, but final.
