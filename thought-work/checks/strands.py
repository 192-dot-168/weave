"""Is one separate claim per strand enough to rule out theft, without re-running the whole block?

Each block is judged two ways:
  truth  - re-execute everything, seeing both strands and all payments
  local  - a claim about Left alone, a claim about Right alone, and public header checks
The claims are evaluated directly here. This tests WHAT must be proved, not a proof system.
"""
import copy
import random

OTHER = {"L": "R", "R": "L"}


def txid(tx):
    return ("tx", tx["side"], tuple(tx["spend"]), tuple(tx["outs"]))


def outputs(tx):
    return [((txid(tx), i), side, (owner, amt)) for i, (side, owner, amt) in enumerate(tx["outs"])]


def signed(tx, coin):
    return (coin[0], txid(tx)) in tx["sigs"]


def execute(pools, txs):
    """Full re-execution. Returns new pools, or None if any payment is invalid.

    Rule: a coin that crosses over can be spent from the NEXT block on, not in the one it arrives in.
    """
    pools, arriving = copy.deepcopy(pools), []
    for tx in txs:
        mine, total = pools[tx["side"]], 0
        for c in tx["spend"]:
            if c not in mine or not signed(tx, mine[c]):
                return None
            total += mine.pop(c)[1]
        if not tx["spend"] or any(a <= 0 for _, _, a in tx["outs"]) or total != sum(a for _, _, a in tx["outs"]):
            return None
        for cid, side, coin in outputs(tx):
            if side == tx["side"]:
                pools[side][cid] = coin
            else:
                arriving.append((side, cid, coin))
    for side, cid, coin in arriving:
        pools[side][cid] = coin
    return pools


def strand_claim(s, old, new, total_new, txs, sent, received):
    """Everything a proof for strand s must say. It never looks at the other strand's coins."""
    pool, out = dict(old), []
    for tx in (t for t in txs if t["side"] == s):
        value = 0
        for c in tx["spend"]:
            if c not in pool or not signed(tx, pool[c]):
                return False
            value += pool.pop(c)[1]
        if not tx["spend"] or any(a <= 0 for _, _, a in tx["outs"]) or value != sum(a for _, _, a in tx["outs"]):
            return False
        for cid, side, coin in outputs(tx):
            if side == s:
                pool[cid] = coin
            else:
                out.append((cid, coin))
    for cid, coin in received:
        if cid in pool:
            return False
        pool[cid] = coin
    return out == sent and pool == new and total_new == sum(a for _, a in new.values())


def header_ok(b, pools):
    before = sum(a for p in pools.values() for _, a in p.values())
    return min(b["total"].values()) >= 0 and sum(b["total"].values()) == before


def honest(pools, rnd):
    txs, work = [], copy.deepcopy(pools)
    for _ in range(rnd.randint(1, 4)):
        s = rnd.choice("LR")
        if not work[s]:
            continue
        spend = rnd.sample(sorted(work[s], key=repr), min(len(work[s]), rnd.randint(1, 2)))
        value = sum(work[s][c][1] for c in spend)
        k = rnd.randint(1, value)
        outs = [(rnd.choice("LR"), rnd.randint(0, 5), k)] + ([(s, rnd.randint(0, 5), value - k)] if value > k else [])
        tx = {"side": s, "spend": spend, "outs": outs, "sigs": set()}
        tx["sigs"] = {(work[s][c][0], txid(tx)) for c in spend}
        txs.append(tx)
        # Crossing coins stay out of `work`, so later payments here cannot spend them.
        work = {x: {c: v for c, v in p.items() if x == s or c in work[x]} for x, p in execute(work, [tx]).items()}
    return package(txs, execute(pools, txs) if txs else work)


def package(txs, new):
    cross = {s: [(cid, coin) for t in txs if t["side"] == s for cid, side, coin in outputs(t) if side != s] for s in "LR"}
    return {"txs": txs, "new": new, "cross": cross, "total": {s: sum(a for _, a in new[s].values()) for s in "LR"}}


def steal(b, rnd):
    s = rnd.choice([x for x in "LR" if b["new"][x]])
    c = rnd.choice(sorted(b["new"][s], key=repr))
    b["new"][s][c] = (99, b["new"][s][c][1])


def unsigned(b, rnd):
    rnd.choice(b["txs"])["sigs"] = set()


def redirect(b, rnd):
    s = rnd.choice("LR")
    if b["cross"][s]:
        cid, (o, a) = b["cross"][s][0]
        b["cross"][s][0] = (cid, (99, a))
        b["new"][OTHER[s]][cid] = (99, a)


def redirect_quietly(b, rnd):
    s = rnd.choice("LR")
    if b["cross"][s] and b["cross"][s][0][0] in b["new"][OTHER[s]]:
        cid, (o, a) = b["cross"][s][0]
        b["new"][OTHER[s]][cid] = (99, a)


def mint(b, rnd):
    s = rnd.choice("LR")
    b["new"][s][("fake", rnd.random())] = (99, 5)
    b["total"][s] += 5


def mint_and_rob(b, rnd):
    s = rnd.choice("LR")
    b["new"][s][("fake", rnd.random())] = (99, 1)
    b["total"][s] += 1
    b["total"][OTHER[s]] -= 1


def vanish(b, rnd):
    s = rnd.choice([x for x in "LR" if b["new"][x]])
    b["new"][s].pop(rnd.choice(sorted(b["new"][s], key=repr)))


def double_spend(b, rnd):
    b["txs"].append(copy.deepcopy(rnd.choice(b["txs"])))


def nothing(b, rnd):
    pass


if __name__ == "__main__":
    print(f"{'block':<18}{'tried':>7}{'really bad':>12}{'rejected':>10}{'wrong verdicts':>16}{'missed by totals alone':>25}")
    for attack in (nothing, steal, unsigned, redirect, redirect_quietly, mint, mint_and_rob, vanish, double_spend):
        tried = bad = rejected = wrong = totals_miss = 0
        for seed in range(4000):
            rnd = random.Random(seed)
            pools = {s: {(s, i): (rnd.randint(0, 5), rnd.randint(1, 50)) for i in range(rnd.randint(1, 5))} for s in "LR"}
            b = honest(pools, rnd)
            if not b["txs"]:
                continue
            attack(b, rnd)
            want = execute(pools, b["txs"])
            truth = want == b["new"] and b["total"] == {s: sum(a for _, a in want[s].values()) for s in "LR"}
            local = header_ok(b, pools) and all(
                strand_claim(s, pools[s], b["new"][s], b["total"][s], b["txs"], b["cross"][s], b["cross"][OTHER[s]]) for s in "LR"
            )
            tried += 1
            bad += not truth
            rejected += not local
            wrong += truth != local
            totals_miss += (not truth) and header_ok(b, pools)
        print(f"{attack.__name__:<18}{tried:>7}{bad:>12}{rejected:>10}{wrong:>16}{totals_miss:>25}")
