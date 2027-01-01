"""What does an extra lateral dimension buy, and what does it cost?

D lateral dimensions, P spots along each, D+1 parents per block, D+1 strand directions.
Questions: how long until a block has everything behind it, and where are all strands' latest totals written?
"""
import itertools


def measure(D, P):
    dirs = [tuple(int(i == k) for i in range(D)) for k in range(D)] + [(0,) * D]
    N = P**D
    exits, seen_full = {}, None
    layer, depth = {(0,) * D}, 0
    while len(exits) < (D + 1) * N or seen_full is None:
        for x in layer:
            for k, e in enumerate(dirs):
                # position this strand had at depth 0 names the strand
                name = (k, tuple((a + depth * b) % P for a, b in zip(x, e)))
                exits.setdefault(name, (depth, x))
        if len(layer) == N and seen_full is None:
            seen_full = depth
        layer = {tuple((a - b) % P for a, b in zip(x, e)) for x in layer for e in dirs}
        depth += 1
    own = {(d, tuple((-d * b) % P for b in e)) for d in range(depth) for e in dirs}
    return N, seen_full, len(exits), sum(v in own for v in exits.values()), len(set(exits.values()))


print(f"{'dims':>4} {'P':>4} {'spots':>6} {'layers to see all':>18} {'strands':>8} {'found on own strands':>21} {'headers needed':>15}")
for D, P in ((1, 16), (1, 64), (1, 256), (2, 4), (2, 8), (2, 16), (3, 4), (3, 6)):
    n, full, strands, own, heads = measure(D, P)
    print(f"{D:>4} {P:>4} {n:>6} {full:>18} {strands:>8} {own:>21} {heads:>15}")
