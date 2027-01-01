"""Two hidden forks that cancel out: does anything a node holds expose them?

Every strand claim is assumed to hold. A fork here is one block in two versions, each balanced by
itself, with the left strand continuing from one and the right strand from the other. One fork
duplicates value; a second destroys the same amount, so the supply sum comes out right.
Proposed check: each strand also carries the running sum of its blocks' hashes. Every block is on one
left and one right strand, so over any past the left sums must equal the right sums.
Hashes are modelled as random 64-bit numbers. Run: python3 forks.py
"""
import random

from boundary import Lattice


def run(P, seed, forks):
    """forks: amounts gained by each fork. Returns (past has a fork, supply off, sums off) per later block."""
    rnd = random.Random(seed)
    g = Lattice(P, seed)
    tag = {}  # block -> hash
    acc = {}  # (block, strand) -> running sum as of that block
    side = {s: x for x, s, _ in g.cut}

    def note(new):
        for b in new:
            tag.setdefault(b, rnd.getrandbits(64))
            for s in g.hdr[b]:
                before = [x for x in g.chain[s] if x < b and (x, s) in acc]
                acc[b, s] = ((acc[before[-1], s] if before else 0) + tag[b]) % 2**64

    def layer():
        n = g.n
        g.layer()
        note(range(n + 1, g.n + 1))

    # Genesis blocks hold one strand each and are common knowledge, so they count for nothing.
    for s, chain in g.chain.items():
        acc[chain[0], s] = 0
    for _ in range(P + 1):
        layer()
    twins = []
    for gain in forks:
        for _ in range(rnd.randint(1, 3)):
            layer()
        i = 2 * rnd.randrange(P)
        (_, l, v), (_, r, w) = g.cut[(i + 1) % (2 * P)], g.cut[(i + 2) % (2 * P)]
        assert v == w
        # The right strand's version gives it `gain` more, and its own left total that much less.
        twin = g.block(g.par[v], {l: g.hdr[v][l] - gain, r: g.hdr[v][r] + gain})
        tag[twin] = rnd.getrandbits(64)
        g.chain[r][-1] = twin
        g.cut[(i + 2) % (2 * P)] = ("R", r, twin)
        for s in (l, r):
            acc[twin, s] = (acc[v, s] - tag[v] + tag[twin]) % 2**64
        twins.append((v, twin))
    start = g.n
    for _ in range(3 * P):
        layer()
    out = []
    for b in range(start + 1, g.n + 1):
        past, seen = g.past(b), g.boundary(b)
        forked = any(v in past and t in past for v, t in twins)
        supply = sum(v for _, v in seen.values()) != g.supply
        sums = {"L": 0, "R": 0}
        for s, (x, _) in seen.items():
            sums[side[s]] += acc[x, s]
        out.append((forked, supply, (sums["L"] - sums["R"]) % 2**64 != 0))
    return out


if __name__ == "__main__":
    print(f"{'case':<32}{'forked pasts':>13}{'supply check':>14}{'hash sums':>11}{'false alarms':>14}")
    for name, forks in [("honest", []), ("one fork, gains 5", [5]), ("two forks, +5 and -5", [5, -5]), ("one fork, same amounts", [0])]:
        rows = [r for P in (3, 5, 8) for seed in range(40) for r in run(P, seed, forks)]
        bad = [r for r in rows if r[0]]
        false = sum(a or b for f, a, b in rows if not f)
        print(f"{name:<32}{len(bad):>13}{sum(r[1] for r in bad):>14}{sum(r[2] for r in bad):>11}{false:>14}")
