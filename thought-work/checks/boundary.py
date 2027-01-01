"""Does a node's own pair of strands expose cheating it cannot see? No proofs, no ZK.

Every header carries one public unsigned total for each of its two strands. Run: python3 boundary.py
"""
import random

START = 100  # opening total of every strand


class Lattice:
    """Strands as a cyclic list of (side, id, last block). Each (R, L) pair crosses next."""

    def __init__(self, P, seed=0):
        self.rnd = random.Random(seed)
        self.par, self.hdr, self.on, self.chain, self.ext = {}, {}, {}, {}, {}
        self.n = self.ids = 0
        self.cut, self.bad = [], {}
        for _ in range(P):
            for side in "RL":
                s = self.strand()
                g = self.block([], {s: START})
                self.chain[s] = [g]
                self.cut.append((side, s, g))
        self.supply = 2 * P * START

    def strand(self):
        self.ids += 1
        self.chain[self.ids], self.ext[self.ids] = [], []
        return self.ids

    def block(self, parents, totals):
        self.n += 1
        self.par[self.n], self.hdr[self.n] = list(parents), dict(totals)
        return self.n

    def layer(self, rule=None):
        out = []
        for i in range(0, len(self.cut), 2):
            (_, r, pr), (_, l, pl) = self.cut[i], self.cut[i + 1]
            a, b = self.hdr[pl][l], self.hdr[pr][r]
            k = self.rnd.randint(-min(20, b), min(20, a))
            a, b = a - k, b + k
            if rule:
                a, b = rule(self.n + 1, l, r, a, b)
            x = self.block([pr, pl], {l: a, r: b})
            self.chain[l].append(x), self.chain[r].append(x)
            out += [("L", l, x), ("R", r, x)]
        self.cut = out[1:] + out[:1]

    def widen(self, gaps):
        out = []
        for i in range(0, len(self.cut), 2):
            R, L = self.cut[i], self.cut[i + 1]
            out.append(R)
            if i // 2 in gaps:
                nl, nr = self.strand(), self.strand()
                x = self.block([R[2], L[2]], {nl: 0, nr: 0})
                # A newborn strand takes over its neighbour's older headers.
                self.ext[nl] = self.ext[L[1]] + self.chain[L[1]]
                self.ext[nr] = self.ext[R[1]] + self.chain[R[1]]
                self.chain[nl], self.chain[nr] = [x], [x]
                out += [("L", nl, x), ("R", nr, x)]
            out.append(L)
        self.cut = out

    def past(self, b):
        seen, todo = set(), [b]
        while todo:
            x = todo.pop()
            if x not in seen:
                seen.add(x)
                todo += self.par[x]
        return seen

    def boundary(self, b):
        """Latest total of each strand, read ONLY from headers on b's own two strands."""
        totals = {}
        for s in self.hdr[b]:
            held = [x for x in self.ext[s] + self.chain[s] if x <= b]
            for x in reversed(held):
                for strand, v in self.hdr[x].items():
                    if strand not in totals or totals[strand][0] < x:
                        totals[strand] = (x, v)
        return totals

    def truth(self, b):
        past = self.past(b)
        return {s: max(x for x in c if x in past) for s, c in self.chain.items() if any(x in past for x in c)}


def coverage():
    print("1. Do a block's own two strands name the latest total of every strand behind it?")
    rnd = random.Random(4)
    checked = wrong = 0
    for seed in range(40):
        P = rnd.randint(2, 7)
        g = Lattice(P, seed)
        for _ in range(2 * P):
            g.layer()
        for _ in range(rnd.randint(0, 3)):
            k = len(g.cut) // 2
            g.widen({x for x in range(k) if rnd.random() < 0.35} or {0})
            for _ in range(rnd.choice([1, 2, len(g.cut) // 2, len(g.cut)])):
                g.layer()
        for _ in range(len(g.cut)):
            g.layer()
        for b in range(g.n, max(0, g.n - 120), -1):
            if len(g.hdr[b]) < 2 or not g.par[b]:
                continue
            want, got = g.truth(b), g.boundary(b)
            if len(want) < len(g.cut) and g.ids == len(g.cut):
                continue  # too close to genesis
            checked += 1
            wrong += {s: x for s, (x, _) in got.items() if s in want} != want or sum(v for _, v in got.values()) != g.supply
    print(f"   {checked} blocks over 40 random widening histories, {wrong} wrong\n")


def attack(name, P, rule_for, trials=60):
    """rule_for(target block number, rnd) -> header rewriting rule."""
    caught = total = false = 0
    for seed in range(trials):
        rnd = random.Random(1000 + seed)
        g = Lattice(P, seed)
        for _ in range(P + 1):
            g.layer()
        target = g.n + rnd.randint(1, P * P)
        rule = rule_for(target, rnd)
        while g.n < target + 3 * P * P:
            g.layer(rule)
        for b in range(target, g.n + 1):
            flag = sum(v for _, v in g.boundary(b).values()) != g.supply
            hit = target in g.past(b)
            total += hit
            caught += hit and flag
            false += flag and not hit
    print(f"   {name}: flagged by {caught}/{total} blocks built on it, false alarms {false}")


def cheating():
    print("2. One unseen block lies about its totals (P = 8)")
    attack("mint 1 unit          ", 8, lambda t, _: lambda n, l, r, a, b: (a + 1, b) if n == t else (a, b))
    attack("steal the other strand", 8, lambda t, _: lambda n, l, r, a, b: (a + b, 0) if n == t else (a, b))
    print("   (theft balances, so only that strand's own holders can see it; the loss cannot exceed its total)\n")


def forked_past(P=8, trials=150):
    print("3. Two versions of one block; its left child builds on one, its right child on the other (P = 8)")
    both = flagged = one_side = false = zero = 0
    for seed in range(trials):
        rnd = random.Random(seed)
        g = Lattice(P, seed)
        for _ in range(P + 1):
            g.layer()
        i = 2 * rnd.randrange(P)
        g.layer()
        # After a layer the cut reads R0 L1 R1 L2 ...; L1 and R1 left the same block.
        (_, l, v), (_, r, w) = g.cut[(i + 1) % (2 * P)], g.cut[(i + 2) % (2 * P)]
        assert v == w
        pair = g.hdr[v][l] + g.hdr[v][r]
        a2 = rnd.randint(0, pair)
        v2 = g.block(g.par[v], {l: a2, r: pair - a2})  # also balances on its own
        g.chain[r][-1] = v2
        g.cut[(i + 2) % (2 * P)] = ("R", r, v2)
        gain = g.hdr[v][l] + g.hdr[v2][r] - pair
        for _ in range(3 * P):
            g.layer()
        for b in range(v2 + 1, g.n + 1):
            past = g.past(b)
            flag = sum(x for _, x in g.boundary(b).values()) != g.supply
            if v in past and v2 in past:
                zero += gain == 0
                both += gain != 0
                flagged += gain != 0 and flag
            else:
                one_side += 1
                false += flag
    print(f"   {flagged}/{both} blocks that joined the two versions are flagged; {false}/{one_side} false alarms on blocks with one version")
    print(f"   ({zero} joins moved identical amounts, so no value was gained and nothing is flagged)\n")


def many_liars(P=8, trials=200):
    print("4. Several unseen blocks lie at once, sometimes cancelling each other out (P = 8)")
    right = checked = cancelled = 0
    for seed in range(trials):
        rnd = random.Random(seed)
        g = Lattice(P, seed)
        for _ in range(P + 1):
            g.layer()
        start, lies = g.n, {}
        targets = rnd.sample(range(start + 1, start + P * P), rnd.randint(2, 5))

        def rule(n, l, r, a, b):
            if n not in targets:
                return a, b
            d = rnd.choice([-5, 5]) if a >= 5 else 5
            lies[n] = d
            return a + d, b

        for _ in range(3 * P):
            g.layer(rule)
        for b in range(start + 1, g.n + 1):
            past = g.past(b)
            net = sum(d for n, d in lies.items() if n in past)
            seen = sum(x for _, x in g.boundary(b).values()) - g.supply
            checked += 1
            right += seen == net
            cancelled += net == 0 and any(n in past for n in lies)
    print(f"   boundary error equals the net lie behind the block in {right}/{checked} cases; lies cancelled out in {cancelled}")
    print("   (cancelling means one strand's total fell by what another gained: theft from a strand, not minting)\n")


if __name__ == "__main__":
    coverage()
    cheating()
    forked_past()
    many_liars()
