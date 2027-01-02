"""One spot signed in two versions: what exposes it, when, and how wide must the hash sum be?

Every strand claim is assumed to hold. In a fork, each version balances by itself; the left strand
continues from one and the right strand from the other. Explained in ../hash-sum.md.

The check: a header carries, for each of its strands, the sum of that strand's EARLIER block hashes.
(Not its own: a header can't contain its own hash.) The reader adds the last hash itself. Every block
is on one left and one right strand, so the left sums must equal the right sums.
Hashes are modelled as random 64-bit numbers. Run: python3 forks.py
"""
import math
import random

from boundary import Lattice

MOD = 2**64


def run(P, seed, forks):
    """forks: value gained by each fork. Returns rows per later block, and per-pair findings."""
    rnd = random.Random(seed)
    g = Lattice(P, seed)
    tag, before, at = {}, {}, {}  # block -> hash; (block, strand) -> sum of earlier hashes; block -> layer
    side = {s: x for x, s, _ in g.cut}
    for s, chain in g.chain.items():
        # Genesis blocks hold one strand each and are common knowledge, so they count for nothing.
        tag[chain[0]], before[chain[0], s], at[chain[0]] = 0, 0, 0
    depth = 0

    def layer():
        nonlocal depth
        last = {s: x for _, s, x in g.cut}
        n = g.n
        g.layer()
        depth += 1
        for b in range(n + 1, g.n + 1):
            tag[b], at[b] = rnd.getrandbits(64), depth
            for s in g.hdr[b]:
                before[b, s] = (before[last[s], s] + tag[last[s]]) % MOD

    for _ in range(P + 1):
        layer()
    twins, pairs = [], []
    for gain in forks:
        for _ in range(rnd.randint(1, 3)):
            layer()
        i = 2 * rnd.randrange(P)
        (_, l, v), (_, r, w) = g.cut[(i + 1) % (2 * P)], g.cut[(i + 2) % (2 * P)]
        assert v == w
        # The right strand's version gives it `gain` more, and its own left total that much less.
        twin = g.block(g.par[v], {l: g.hdr[v][l] - gain, r: g.hdr[v][r] + gain})
        tag[twin], at[twin] = rnd.getrandbits(64), depth
        for s in (l, r):
            before[twin, s] = before[v, s]
        g.chain[r][-1] = twin
        g.cut[(i + 2) % (2 * P)] = ("R", r, twin)
        twins.append((v, twin))
    start, forked_at = g.n, depth
    for _ in range(4 * P):
        layer()

    rows, shape, first = [], set(), {}
    for b in range(start + 1, g.n + 1):
        past, seen = g.past(b), g.boundary(b)
        forked = any(v in past and t in past for v, t in twins)
        supply = sum(v for _, v in seen.values()) != g.supply
        sums = {"L": 0, "R": 0}
        for s, (x, _) in seen.items():
            sums[side[s]] += before[x, s] + tag[x]
        off = (sums["L"] - sums["R"]) % MOD != 0
        rows.append((forked, supply, off))
        # What the holder of exactly this block's two strands can tell from the lattice's shape.
        l, r = sorted(g.hdr[b], key=side.get)
        pr, pl = g.par[b]
        meet = [[x for x in g.chain[s] if x < b and o in g.hdr[x]][-1:] for s, o in ((l, r), (r, l))]
        if g.par[pl][0] != g.par[pr][1] or meet[0] != meet[1]:
            shape.add((l, r))
        if off:
            first.setdefault((l, r), at[b] - forked_at)
    return rows, len(shape), first


def birthday(elements, forks):
    """log2 of the work to make the sums of `forks` simultaneous forks cancel: Wagner's k-list search.

    Each fork gives two lists, one per version. Using 2^k of them costs about 2^k * 2^(bits / (k + 1)).
    """
    bits = elements * math.log2(2**31 - 2**24 + 1)
    return min(k + bits / (k + 1) for k in range(1, int(math.log2(2 * forks)) + 1))


if __name__ == "__main__":
    print("1. Blocks whose past joins two versions of a spot, and what flags them (P = 3, 5, 8)")
    print(f"{'case':<34}{'forked pasts':>13}{'supply check':>14}{'hash sums':>11}{'false alarms':>14}")
    cases = [("honest", []), ("one fork that gains 5", [5]), ("two forks, +5 and -5", [5, -5]), ("one swap: same totals twice", [0])]
    for name, forks in cases:
        rows = [r for P in (3, 5, 8) for seed in range(40) for r in run(P, seed, forks)[0]]
        bad = [r for r in rows if r[0]]
        false = sum(a or b for f, a, b in rows if not f)
        print(f"{name:<34}{len(bad):>13}{sum(r[1] for r in bad):>14}{sum(r[2] for r in bad):>11}{false:>14}")

    print("\n2. One swap, seen by nodes holding one left and one right strand")
    print(f"{'P':<4}{'pairs':>6}{'notice from shape alone':>25}{'notice from sums':>18}{'slowest, in layers':>20}")
    for P in (3, 5, 8):
        out = [run(P, seed, [0])[1:] for seed in range(40)]
        shape, sums = {s for s, _ in out}, {len(f) for _, f in out}
        print(f"{P:<4}{P * P:>6}{str(sorted(shape)):>25}{str(sorted(sums)):>18}{max(max(f.values()) for _, f in out):>20}")

    print("\n3. Work to make forks cancel, as a power of 2, if one attacker makes a whole layer")
    widths = (8, 16, 32, 48, 64)
    print(f"{'P':<8}" + "".join(f"{n:>5} el." for n in widths))
    for P in (1, 3, 100, 1000, 10000):
        print(f"{P:<8}" + "".join(f"{birthday(n, P):>9.0f}" for n in widths))
