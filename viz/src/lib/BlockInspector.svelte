<script>
  import { animate, stagger } from 'animejs';
  import { isValidCoord, parentL, parentR, shortHex } from './weave.js';

  let { world, selected, version, onSelectCoord, onCopy, onClose } = $props();

  let bodyEl = $state(null);

  let P = $derived(world.P);
  let entry = $derived.by(() => {
    void version;
    if (!selected) return null;
    return world.get(selected.t, selected.l, selected.r);
  });
  let pL = $derived(selected ? parentL(selected, P) : null);
  let pR = $derived(selected ? parentR(selected, P) : null);
  let pL2 = $derived(pL ? parentL(pL, P) : null);
  let pR2 = $derived(pR ? parentR(pR, P) : null);

  let invariants = $derived.by(() => {
    void version;
    if (!selected || selected.t === 0 || !entry) return [];
    const list = [];
    list.push({
      label: `inv 2 · coord ∈ C_${P}`,
      ok: isValidCoord(selected.t, selected.l, selected.r, P),
    });

    if (selected.t >= 2 && entry.public && pL && pR) {
      const lE = world.get(pL.t, pL.l, pL.r);
      const rE = world.get(pR.t, pR.l, pR.r);
      if (lE?.public && rE?.public) {
        list.push({
          label: 'inv 3 · diamond closure',
          ok: lE.public.p_r[0] === rE.public.p_l[0],
        });
        if (selected.t >= 3 && P === 3) {
          list.push({
            label: 'inv 4 · cyclic closure (P=3)',
            ok: lE.public.p_l[1] === rE.public.p_r[1],
          });
        }
      }
    }

    let hasAll = entry.transactions.length > 0;
    let balanced = true;
    for (const tx of entry.transactions) {
      let sIn = 0;
      let sOut = 0;
      for (const i of tx.inputs) {
        if (typeof i.amount !== 'number') hasAll = false;
        else sIn += i.amount;
      }
      for (const o of tx.outputs) {
        if (typeof o.amount !== 'number') hasAll = false;
        else sOut += o.amount;
      }
      if (hasAll && sIn !== sOut) balanced = false;
    }
    if (hasAll) {
      list.push({ label: 'inv 9 · Σ inputs = Σ outputs', ok: balanced });
    }
    return list;
  });

  function txFlow(tx) {
    const inSides = [...new Set(tx.inputs.map((i) => i.side))];
    const outSides = [...new Set(tx.outputs.map((o) => o.side))];
    return `${inSides.map((s) => s[0]).join('+')} → ${outSides.map((s) => s[0]).join('+')}`;
  }

  function txBalance(tx) {
    const hasIn = tx.inputs.every((i) => typeof i.amount === 'number');
    const hasOut = tx.outputs.every((o) => typeof o.amount === 'number');
    if (!hasIn || !hasOut) return null;
    const sumIn = tx.inputs.reduce((a, i) => a + i.amount, 0);
    const sumOut = tx.outputs.reduce((a, o) => a + o.amount, 0);
    return { sumIn, sumOut, ok: sumIn === sumOut };
  }

  let txViews = $derived.by(() => {
    void version;
    if (!entry?.transactions) return [];
    return entry.transactions.map((tx, idx) => ({
      tx,
      idx,
      flow: txFlow(tx),
      bal: txBalance(tx),
    }));
  });

  function formatBytes(b) {
    if (b < 1024) return `${b} B`;
    if (b < 1024 * 1024) return `${(b / 1024).toFixed(1)} KB`;
    return `${(b / (1024 * 1024)).toFixed(2)} MB`;
  }

  // Subtle staggered entrance whenever the selected vertex changes.
  $effect(() => {
    const key = selected ? `${selected.t}:${selected.l}:${selected.r}` : '';
    if (!key || !bodyEl) return;
    const items = bodyEl.querySelectorAll('.anim-in');
    if (items.length === 0) return;
    const anim = animate(items, {
      opacity: [0, 1],
      translateY: [8, 0],
      duration: 260,
      delay: stagger(32),
      ease: 'outCubic',
    });
    return () => anim.cancel();
  });
</script>

<aside class="inspector">
  <div class="inspector-head">
    <span>
      {#if !selected}
        Block Inspector
      {:else if selected.t === 0}
        Genesis ({selected.t}, {selected.l}, {selected.r})
      {:else}
        Block ({selected.t}, {selected.l}, {selected.r})
      {/if}
    </span>
    <button class="icon-close" onclick={onClose} title="Close inspector (Esc)">×</button>
  </div>

  <div class="inspector-body" bind:this={bodyEl}>
    {#if !selected || !entry}
      <p class="empty-msg">
        Click any vertex in the DAG to inspect its header, proof values, and transactions.
      </p>
    {:else}
      <div class="hero anim-in">
        {#if selected.t === 0}
          <span class="badge badge-genesis">GENESIS</span>
        {:else}
          <span class="badge badge-block">BLOCK</span>
        {/if}
        <span class="hero-coord">(t={selected.t}, l={selected.l}, r={selected.r})</span>
        <div class="hero-sub">
          <span class="strand-tag"><span class="dot dot-left"></span>Left({selected.l})</span>
          <span class="strand-tag"><span class="dot dot-right"></span>Right({selected.r})</span>
          <span>shard ({selected.l}, {selected.r})</span>
        </div>
      </div>

      <section class="section anim-in">
        <div class="section-title">{selected.t === 0 ? 'Genesis Header' : 'Block Header'}</div>
        <div class="kv-table">
          <div class="kv-row">
            <div class="kv-key">hash</div>
            <div class="kv-val">
              <span title={entry.header.hash}>{shortHex(entry.header.hash, 10)}</span>
              <button class="copy-btn" onclick={() => onCopy(entry.header.hash, 'block hash')}>copy</button>
            </div>
          </div>

          <div class="kv-row">
            <div class="kv-key">genesis</div>
            <div class="kv-val">
              <span title={entry.header.genesis}>{shortHex(entry.header.genesis, 10)}</span>
              <button class="copy-btn" onclick={() => onCopy(entry.header.genesis, 'genesis h_G0')}>copy</button>
            </div>
          </div>

          {#if selected.t >= 1 && pL && pR}
            <div class="kv-row">
              <div class="kv-key">p_L</div>
              <div class="kv-val">
                <button class="link-btn red" onclick={() => onSelectCoord(pL, -1)}>
                  p_L ({pL.t}, {pL.l}, {pL.r})
                </button>
                <span class="na" title={entry.header.parents[0]}>{shortHex(entry.header.parents[0], 6)}</span>
              </div>
            </div>

            <div class="kv-row">
              <div class="kv-key">p_R</div>
              <div class="kv-val">
                <button class="link-btn" onclick={() => onSelectCoord(pR, 1)}>
                  p_R ({pR.t}, {pR.l}, {pR.r})
                </button>
                <span class="na" title={entry.header.parents[1]}>{shortHex(entry.header.parents[1], 6)}</span>
              </div>
            </div>

            <div class="kv-row">
              <div class="kv-key">txs</div>
              <div class="kv-val">
                <span title={entry.header.txs}>{shortHex(entry.header.txs, 10)}</span>
                <button class="copy-btn" onclick={() => onCopy(entry.header.txs, 'txs commitment')}>copy</button>
              </div>
            </div>
          {:else if entry.header.omni}
            <div class="kv-row">
              <div class="kv-key">omni</div>
              <div class="kv-val">
                <span title={entry.header.omni}>{shortHex(entry.header.omni, 10)}</span>
                <button class="copy-btn" onclick={() => onCopy(entry.header.omni, 'omni pubkey')}>copy</button>
              </div>
            </div>
          {/if}

          <div class="kv-row">
            <div class="kv-key">left</div>
            <div class="kv-val">
              <span title={entry.header.left}>{shortHex(entry.header.left, 10)}</span>
              <button class="copy-btn" onclick={() => onCopy(entry.header.left, `Left(${selected.l})`)}>copy</button>
            </div>
          </div>

          <div class="kv-row">
            <div class="kv-key">right</div>
            <div class="kv-val">
              <span title={entry.header.right}>{shortHex(entry.header.right, 10)}</span>
              <button class="copy-btn" onclick={() => onCopy(entry.header.right, `Right(${selected.r})`)}>copy</button>
            </div>
          </div>

          {#if entry.signature}
            <div class="kv-row">
              <div class="kv-key">signature</div>
              <div class="kv-val">
                <details class="expand-box">
                  <summary>Omni sig ({shortHex(entry.signature, 6)})</summary>
                  <pre>{entry.signature}</pre>
                </details>
              </div>
            </div>
          {/if}
        </div>
      </section>

      {#if entry.public}
        <section class="section anim-in">
          <div class="section-title">PublicValues (Π)</div>
          <div class="kv-table">
            <div class="kv-row">
              <div class="kv-key">vk</div>
              <div class="kv-val">
                <span title={entry.public.vk}>{shortHex(entry.public.vk, 10)}</span>
                <button class="copy-btn" onclick={() => onCopy(entry.public.vk, 'vk digest')}>copy</button>
              </div>
            </div>

            {#if entry.public.p_l?.length >= 2}
              <div class="kv-row">
                <div class="kv-key">p_L²</div>
                <div class="kv-val">
                  {#if pL2}
                    <button class="link-btn red" onclick={() => onSelectCoord(pL2, -2)}>
                      ({pL2.t}, {pL2.l}, {pL2.r})
                    </button>
                  {/if}
                  <span class="na" title={entry.public.p_l[1]}>{shortHex(entry.public.p_l[1], 6)}</span>
                </div>
              </div>
            {/if}

            {#if entry.public.p_r?.length >= 2}
              <div class="kv-row">
                <div class="kv-key">p_R²</div>
                <div class="kv-val">
                  {#if pR2}
                    <button class="link-btn" onclick={() => onSelectCoord(pR2, 2)}>
                      ({pR2.t}, {pR2.l}, {pR2.r})
                    </button>
                  {/if}
                  <span class="na" title={entry.public.p_r[1]}>{shortHex(entry.public.p_r[1], 6)}</span>
                </div>
              </div>
            {/if}

            {#if entry.metrics}
              <div class="kv-row">
                <div class="kv-key">proof</div>
                <div class="kv-val">
                  {[
                    entry.metrics.cycles != null ? `${entry.metrics.cycles.toLocaleString()} cycles` : null,
                    entry.metrics.prove_ms != null ? `prove ${entry.metrics.prove_ms} ms` : null,
                    entry.metrics.verify_ms != null ? `verify ${entry.metrics.verify_ms} ms` : null,
                    entry.metrics.proof_bytes != null ? `${formatBytes(entry.metrics.proof_bytes)}` : null,
                  ].filter(Boolean).join(' · ')}
                </div>
              </div>
            {/if}
          </div>
        </section>
      {/if}

      {#if invariants.length > 0}
        <section class="section anim-in">
          <div class="section-title">Invariants</div>
          <div class="kv-table">
            {#each invariants as inv}
              <div class="inv-row">
                <span>{inv.label}</span>
                <span class={inv.ok ? 'ok' : 'fail'}>{inv.ok ? 'OK' : 'FAIL'}</span>
              </div>
            {/each}
          </div>
        </section>
      {/if}

      {#if selected.t === 0}
        <section class="section anim-in">
          <div class="section-title">Genesis UTxOs ({(entry.allocations || []).length})</div>
          {#if !entry.allocations || entry.allocations.length === 0}
            <p class="empty-msg">No allocation details in this record.</p>
          {:else}
            <div class="tx-card">
              {#each entry.allocations as a}
                <div class="io-line">
                  <div class="io-left">
                    <span class="side-pill {a.side === 'Left' ? 'side-l' : 'side-r'}">{a.side[0]}</span>
                    <span class="io-dim" title={a.id}>{a.ownerLabel || shortHex(a.owner, 4)} · {shortHex(a.id, 5)}</span>
                  </div>
                  <span class="io-amt">{a.amount}</span>
                </div>
              {/each}
            </div>
          {/if}
        </section>
      {:else}
        <section class="section anim-in">
          <div class="section-title">
            Contents · {entry.transactions.length} Transaction{entry.transactions.length === 1 ? '' : 's'}
          </div>
          {#if txViews.length === 0}
            <p class="empty-msg">Empty block (0 transactions).</p>
          {:else}
            {#each txViews as { tx, idx, flow, bal } (idx)}
              <div class="tx-card">
                <div class="tx-head">
                  <span class="tx-idx">tx #{idx}</span>
                  <span class="tx-flow">{flow}</span>
                </div>

                {#if tx.txid}
                  <div class="kv-val">
                    <span class="kv-key">txid</span>
                    <span title={tx.txid}>{shortHex(tx.txid, 8)}</span>
                    <button class="copy-btn" onclick={() => onCopy(tx.txid, `tx #${idx} txid`)}>copy</button>
                  </div>
                {/if}

                <div class="tx-subhead">Inputs ({tx.inputs.length})</div>
                {#each tx.inputs as inp}
                  <div class="io-line">
                    <div class="io-left">
                      <span class="side-pill {inp.side === 'Left' ? 'side-l' : 'side-r'}">{inp.side[0]}</span>
                      <span class="io-dim" title={inp.id}>
                        {inp.ownerLabel ? `${inp.ownerLabel} · ` : ''}{shortHex(inp.id, 6)}
                      </span>
                    </div>
                    <span class={typeof inp.amount === 'number' ? 'io-amt' : 'na'}>
                      {typeof inp.amount === 'number' ? inp.amount : '—'}
                    </span>
                  </div>
                {/each}

                <div class="tx-subhead">Outputs ({tx.outputs.length})</div>
                {#each tx.outputs as out}
                  <div class="io-line">
                    <div class="io-left">
                      <span class="side-pill {out.side === 'Left' ? 'side-l' : 'side-r'}">{out.side[0]}</span>
                      <span class="io-dim" title={out.id ? `utxo: ${out.id}\nowner: ${out.owner}` : out.owner}>
                        {out.ownerLabel || shortHex(out.owner, 6)}
                      </span>
                    </div>
                    <span class={typeof out.amount === 'number' ? 'io-amt' : 'na'}>
                      {typeof out.amount === 'number' ? out.amount : '—'}
                    </span>
                  </div>
                {/each}

                {#if bal}
                  <div class="tx-sum">
                    <span>in {bal.sumIn} · out {bal.sumOut}</span>
                    <span class={bal.ok ? 'ok' : 'fail'}>{bal.ok ? 'balanced' : 'UNBALANCED'}</span>
                  </div>
                {/if}

                {#if tx.signatures?.length > 0}
                  <details class="expand-box">
                    <summary>{tx.signatures.length} owner signature{tx.signatures.length === 1 ? '' : 's'}</summary>
                    <pre>{tx.signatures.map((s, i) => `[${i}] ${s}`).join('\n')}</pre>
                  </details>
                {/if}
              </div>
            {/each}
          {/if}
        </section>
      {/if}
    {/if}
  </div>
</aside>

<style>
  .inspector {
    width: 390px;
    flex: 0 0 390px;
    display: flex;
    flex-direction: column;
    background: var(--bg-panel);
    border-left: 1px solid var(--border);
    min-height: 0;
  }

  .inspector-head {
    height: 36px;
    flex: 0 0 36px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 0 12px;
    border-bottom: 1px solid var(--border);
    font-weight: 600;
    font-size: 12px;
    letter-spacing: 0.02em;
  }

  .icon-close {
    width: 24px;
    height: 24px;
    border: none;
    background: transparent;
    color: var(--text-dim);
    font-size: 18px;
    line-height: 1;
    cursor: pointer;
    border-radius: 3px;
  }

  .icon-close:hover {
    background: var(--bg-hover);
    color: var(--text);
  }

  .inspector-body {
    flex: 1 1 auto;
    min-height: 0;
    overflow-y: auto;
    padding: 12px;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .empty-msg {
    margin: 0;
    color: var(--text-dim);
    line-height: 1.5;
  }

  .hero {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    padding-bottom: 10px;
    border-bottom: 1px solid var(--border);
  }

  .hero-coord {
    font-family: var(--mono);
    font-size: 15px;
    font-weight: 600;
  }

  .hero-sub {
    width: 100%;
    font-family: var(--mono);
    font-size: 11px;
    color: var(--text-dim);
    display: flex;
    gap: 10px;
    flex-wrap: wrap;
  }

  .badge {
    font-family: var(--mono);
    font-size: 10px;
    font-weight: 600;
    padding: 1px 5px;
    border-radius: 3px;
    letter-spacing: 0.05em;
  }

  .badge-genesis {
    color: var(--amber);
    border: 1px solid rgba(229, 169, 60, 0.4);
    background: rgba(229, 169, 60, 0.1);
  }

  .badge-block {
    color: var(--cyan);
    border: 1px solid rgba(0, 212, 230, 0.4);
    background: var(--cyan-dim);
  }

  .strand-tag {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }

  .dot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    display: inline-block;
  }

  .dot-left {
    background: var(--cyan);
  }

  .dot-right {
    background: var(--red);
  }

  .section {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .section-title {
    font-family: var(--mono);
    font-size: 10px;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.08em;
    color: var(--text-faint);
  }

  .kv-table {
    background: var(--bg-card);
    border: 1px solid var(--border);
    border-radius: 4px;
    overflow: hidden;
  }

  .kv-row {
    display: grid;
    grid-template-columns: 74px minmax(0, 1fr);
    gap: 8px;
    padding: 5px 8px;
    border-bottom: 1px solid var(--border);
    align-items: start;
  }

  .kv-row:last-child {
    border-bottom: none;
  }

  .kv-key {
    font-family: var(--mono);
    font-size: 11px;
    color: var(--text-faint);
    padding-top: 1px;
  }

  .kv-val {
    font-family: var(--mono);
    font-size: 11px;
    color: var(--text);
    word-break: break-all;
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    flex-wrap: wrap;
  }

  .link-btn {
    background: transparent;
    border: none;
    padding: 0;
    color: var(--cyan);
    font-family: var(--mono);
    font-size: 11px;
    cursor: pointer;
    text-align: left;
  }

  .link-btn:hover {
    text-decoration: underline;
  }

  .link-btn.red {
    color: var(--red);
  }

  .copy-btn {
    background: transparent;
    border: 1px solid var(--border);
    color: var(--text-faint);
    font-family: var(--mono);
    font-size: 9px;
    padding: 1px 4px;
    border-radius: 3px;
    cursor: pointer;
  }

  .copy-btn:hover {
    color: var(--text);
    border-color: var(--border-strong);
  }

  .inv-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-family: var(--mono);
    font-size: 11px;
    padding: 4px 8px;
    border-bottom: 1px solid var(--border);
  }

  .inv-row:last-child {
    border-bottom: none;
  }

  .ok {
    color: var(--green);
  }

  .fail {
    color: var(--red);
  }

  .na {
    color: var(--text-faint);
  }

  .tx-card {
    background: var(--bg-card);
    border: 1px solid var(--border);
    border-radius: 4px;
    padding: 8px;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .tx-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-family: var(--mono);
    font-size: 11px;
  }

  .tx-idx {
    font-weight: 600;
  }

  .tx-flow {
    font-size: 10px;
    color: var(--cyan);
    background: var(--cyan-dim);
    padding: 1px 5px;
    border-radius: 3px;
  }

  .tx-subhead {
    font-family: var(--mono);
    font-size: 10px;
    color: var(--text-faint);
    text-transform: uppercase;
    letter-spacing: 0.05em;
    margin-top: 2px;
  }

  .io-line {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 8px;
    font-family: var(--mono);
    font-size: 11px;
    padding: 2px 0;
    border-bottom: 1px dashed rgba(255, 255, 255, 0.06);
  }

  .io-line:last-child {
    border-bottom: none;
  }

  .io-left {
    display: flex;
    align-items: center;
    gap: 5px;
    min-width: 0;
    overflow: hidden;
  }

  .side-pill {
    font-size: 9px;
    padding: 0 4px;
    border-radius: 2px;
    flex: 0 0 auto;
  }

  .side-l {
    color: var(--cyan);
    border: 1px solid rgba(0, 212, 230, 0.4);
  }

  .side-r {
    color: var(--red);
    border: 1px solid rgba(230, 69, 69, 0.4);
  }

  .io-amt {
    font-weight: 600;
    flex: 0 0 auto;
  }

  .io-dim {
    color: var(--text-dim);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .tx-sum {
    font-family: var(--mono);
    font-size: 10px;
    color: var(--text-dim);
    display: flex;
    justify-content: space-between;
    padding-top: 3px;
    border-top: 1px solid var(--border);
  }

  details.expand-box {
    font-family: var(--mono);
    font-size: 10px;
    color: var(--text-dim);
    width: 100%;
  }

  details.expand-box summary {
    cursor: pointer;
    color: var(--text-faint);
    user-select: none;
  }

  details.expand-box summary:hover {
    color: var(--text);
  }

  details.expand-box pre {
    margin: 4px 0 0;
    padding: 5px 6px;
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: 3px;
    white-space: pre-wrap;
    word-break: break-all;
    color: var(--text-dim);
  }

  @media (max-width: 780px) {
    .inspector {
      position: absolute;
      top: 0;
      right: 0;
      bottom: 0;
      width: min(360px, 92vw);
      z-index: 30;
      box-shadow: -8px 0 28px rgba(0, 0, 0, 0.55);
    }
  }
</style>
