"""How deep must a payment be before a fork is unlikely to replace it?

Model: every spot draws about `tickets` lottery tickets, split by share of hash power. A block scores the luck of
its maker's ticket, -ln(hash). A fork of the thinnest kind replaces d blocks along ONE strand.
NOT modelled: network delay, withheld blocks, nodes on different strands preferring different forks.
"""
import math
import random

rnd = random.Random(7)


def best(rate):
    x = rnd.expovariate(rate)  # smallest of Poisson(rate) uniform hashes
    return -math.log(x) if x < 1 else 0.0


def depth(share, chance=1e-6, tickets=20, samples=150_000):
    gap = [best(tickets * share) - best(tickets * (1 - share)) for _ in range(samples)]
    m = min(sum(math.exp(i / 20 * x) for x in gap) / samples for i in range(1, 18))
    return math.ceil(math.log(chance) / math.log(m))


for share in (0.10, 0.20, 0.25, 0.33, 0.40):
    d = depth(share)
    print(f"attacker {share:.0%}: {d} layers ({d * 12 / 60:.0f} min at 12 s per layer) for under 1 in a million")
