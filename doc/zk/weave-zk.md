# Weave ZK

A MVP of the idea of the Weave protocol using SP1 and PoA, $P=3$ and inelastic. No boundary sums or MimbleWimble. DAG well-formedness is proved per block.

---
Invariants:
Let $C_3$ be the canonical helical cylinder lattice with vertices $(t, l, r) \in \mathbb{N} \times \mathbb{Z}_3 \times \mathbb{Z}_3$ satisfying $l + r \equiv t \pmod 3$, and parent maps $p_L(t,l,r) = (t-1, (l-1)\bmod 3, r)$ (along `Right(r)`) and $p_R(t,l,r) = (t-1, l, (r-1)\bmod 3)$ (along `Left(l)`).
1. Every block $b$ ($t \ge 1$) carries a Proof-Carrying Data proof of the compliance predicate $\Pi$; at $t = 1$ both parents equal the pinned genesis ring $G_0$, and at $t \ge 2$ both parents verify recursively under the **same** program verifying-key digest $\mathsf{vk}$ and genesis commitment $h_{G_0}$.
2. Every block has a valid coordinate $(t, l, r) \in C_3$, and for $t \ge 1$ has exactly two parents typed at $p_L(t,l,r)$ and $p_R(t,l,r)$.
3. For every $t \ge 2$, $p_L(p_R(b)) = p_R(p_L(b))$.
4. For every $t \ge 3$, $p_L^3(b) = p_R^3(b)$.
5. Every block at $(t, l, r)$ ($t \ge 1$) carries a valid signature over its block commitment from Omni (the authority)
6. A block at $(t, l, r)$ consumes **only** the committed post-state of `Left(l)` from $p_R(b)$ and `Right(r)` from $p_L(b)$, and commits updated post-states for those two strands alone.
7. Every transaction input exists in the block's active two-strand UTxO pool, is consumed **at most once**, and every created output receives a unique identifier (created **at most once**).
8. Every consumed UTxO carries a valid signature from its committed owner binding all inputs, outputs, and destination strands.
9. Output amounts are strictly positive without arithmetic overflow/underflow, and $\sum \text{inputs} = \sum \text{outputs}$ across the union of `Left(l)` and `Right(r)`.
10. A node for shard $(l, r)$ stores, receives, and queries **only** blocks on `Left(l)` and `Right(r)`—never global ledger state or blocks interior to its Saros—and still produces valid proofs.