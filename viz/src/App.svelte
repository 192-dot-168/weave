<script>
  import { animate } from 'animejs';
  import DagCanvas from './lib/DagCanvas.svelte';
  import BlockInspector from './lib/BlockInspector.svelte';
  import {
    MvpWorld,
    childAlongLeft,
    childAlongRight,
    parentL,
    parentR,
    parseDumpFile,
    parseDumpText,
    unrolledX,
  } from './lib/weave.js';

  function buildSim(P) {
    const w = new MvpWorld(P);
    const layers = P <= 3 ? 10 : P <= 6 ? 14 : 16;
    for (let i = 0; i < layers; i++) w.stepLayer();
    return w;
  }

  const initialWorld = buildSim(3);
  const initialLatest = initialWorld.latestCoord();

  let paramP = $state(3);
  let world = $state(initialWorld);
  let version = $state(0);

  let selected = $state(initialLatest);
  let selectedWorldX = $state(unrolledX(initialLatest.t, initialLatest.l, 3));

  let showMeridians = $state(true);
  let showSaros = $state(true);
  let showCoords = $state(false);
  let inspectorOpen = $state(true);
  let playing = $state(false);
  let dragOver = $state(false);

  let pulseNonce = $state(0);
  let fitNonce = $state(1);
  let lastAddedKey = $state(null);

  let toast = $state('');
  let toastEl = $state(null);
  let toastTimer = null;
  let fileInputEl = $state(null);
  let pullingMvp = $state(false);

  let totalBlocks = $derived.by(() => {
    void version;
    return world.blocks.size;
  });

  function showToast(msg) {
    toast = msg;
    clearTimeout(toastTimer);
    if (toastEl) {
      animate(toastEl, { opacity: [0, 1], translateY: [8, 0], duration: 180, ease: 'outCubic' });
    }
    toastTimer = setTimeout(() => {
      toast = '';
    }, 2200);
  }

  function resetSim(P = paramP) {
    playing = false;
    paramP = P;
    const next = buildSim(P);
    world = next;
    version += 1;
    const latest = next.latestCoord();
    selected = latest;
    selectedWorldX = unrolledX(latest.t, latest.l, P);
    lastAddedKey = null;
    fitNonce += 1;
  }

  function selectVertex(coord, preferredWorldX = null) {
    if (!coord) return;
    selected = { t: coord.t, l: coord.l, r: coord.r };
    if (typeof preferredWorldX === 'number') {
      selectedWorldX = preferredWorldX;
    } else {
      const base = unrolledX(coord.t, coord.l, world.P);
      const period = 2 * world.P;
      const k = Math.round((selectedWorldX - base) / period);
      selectedWorldX = base + k * period;
    }
    inspectorOpen = true;
  }

  function selectCoordWithOffset(coord, dxOffset = 0) {
    selectVertex(coord, selectedWorldX + dxOffset);
  }

  function stepOneBlock() {
    if (world.mode === 'real') {
      showToast('Reset to SIM mode to step locally');
      return;
    }
    const entry = world.stepBlock();
    version += 1;
    const c = entry.header.coord;
    lastAddedKey = `${c.t}:${c.l}:${c.r}`;
    selectVertex(c);
  }

  function stepOneLayer() {
    if (world.mode === 'real') {
      showToast('Reset to SIM mode to step locally');
      return;
    }
    const entry = world.stepLayer();
    version += 1;
    const c = entry.header.coord;
    lastAddedKey = `${c.t}:${c.l}:${c.r}`;
    selectVertex(c);
  }

  function triggerPulse() {
    if (!selected || selected.t === 0) {
      showToast('Select a block (t ≥ 1) to pulse percolation');
      return;
    }
    showSaros = true;
    pulseNonce += 1;
  }

  function copyText(text, label) {
    if (!navigator.clipboard) {
      showToast('Clipboard unavailable');
      return;
    }
    navigator.clipboard.writeText(text).then(
      () => showToast(`Copied ${label}`),
      () => showToast('Copy failed')
    );
  }

  function applyLoadedWorld(nextWorld, label) {
    world = nextWorld;
    paramP = nextWorld.P;
    version += 1;
    const latest = nextWorld.latestCoord();
    selected = latest;
    selectedWorldX = unrolledX(latest.t, latest.l, nextWorld.P);
    lastAddedKey = null;
    fitNonce += 1;
    showToast(label);
  }

  async function loadFile(file) {
    playing = false;
    try {
      const { world: nextWorld, count } = await parseDumpFile(file);
      applyLoadedWorld(nextWorld, `Loaded ${count} records from ${file.name}`);
    } catch (err) {
      showToast(`Load failed: ${err.message}`);
    }
  }

  async function pullMvp(layers = 12) {
    if (pullingMvp) return;
    playing = false;
    pullingMvp = true;
    try {
      const res = await fetch(`/api/mvp?layers=${layers}`);
      if (!res.ok) {
        let msg = `HTTP ${res.status}`;
        try {
          const data = await res.json();
          if (data?.error) msg = data.error;
        } catch {
          // ignore parse error
        }
        throw new Error(msg);
      }
      const text = await res.text();
      const { world: nextWorld, count } = await parseDumpText(text);
      applyLoadedWorld(nextWorld, `Pulled ${count} real weave records (${layers} layers)`);
    } catch (err) {
      showToast(`Pull MVP failed: ${err.message} (use npm run dev or Load JSONL)`);
    } finally {
      pullingMvp = false;
    }
  }

  // Auto-play timer with Svelte 5 $effect teardown.
  $effect(() => {
    if (!playing) return;
    if (world.mode === 'real') {
      playing = false;
      return;
    }
    const timer = setInterval(stepOneBlock, 520);
    return () => clearInterval(timer);
  });

  function onKeydown(e) {
    if (e.target && (e.target.tagName === 'INPUT' || e.target.tagName === 'SELECT')) return;
    const P = world.P;
    if (e.key === 'Escape') {
      inspectorOpen = false;
    } else if (e.key === 'f' || e.key === 'F') {
      fitNonce += 1;
    } else if (e.key === 'n' || e.key === 'N') {
      stepOneBlock();
    } else if (e.key === 'l' || e.key === 'L') {
      stepOneLayer();
    } else if (e.key === 'p' || e.key === 'P') {
      triggerPulse();
    } else if (e.key === 'ArrowLeft' && selected?.t > 0) {
      e.preventDefault();
      selectCoordWithOffset(parentL(selected, P), -1);
    } else if (e.key === 'ArrowRight' && selected?.t > 0) {
      e.preventDefault();
      selectCoordWithOffset(parentR(selected, P), 1);
    } else if (e.key === 'ArrowUp' && selected?.t > 0) {
      e.preventDefault();
      selectCoordWithOffset(parentL(selected, P), -1);
    } else if (e.key === 'ArrowDown' && selected) {
      e.preventDefault();
      const c1 = childAlongRight(selected, P);
      const c2 = childAlongLeft(selected, P);
      if (world.has(c1.t, c1.l, c1.r)) selectCoordWithOffset(c1, 1);
      else if (world.has(c2.t, c2.l, c2.r)) selectCoordWithOffset(c2, -1);
    }
  }
</script>

<svelte:window onkeydown={onKeydown} />

<div class="shell">
  <header class="topbar">
    <div class="brand">
      <span class="brand-mark" aria-hidden="true"></span>
      <span class="brand-title">Weave DAG</span>
      <span
        class="badge {world.mode === 'real' ? 'badge-real' : 'badge-sim'}"
        title={world.mode === 'real'
          ? world.source === 'weave-crate'
            ? 'Pulled live from the root weave crate (real BLAKE3, Ed25519, predicate::check)'
            : 'Loaded from JSON/JSONL export'
          : 'Simulated locally matching mvp/zk/host/src/sim.rs (deterministic stand-in hashes)'}
      >
        {world.mode === 'real' ? (world.source === 'weave-crate' ? 'MVP' : 'REAL') : 'SIM'}
      </span>
    </div>

    <div class="toolbar">
      <label class="ctrl" title="Lattice ring width P (MVP uses P=3)">
        <span class="ctrl-label">P</span>
        <select value={paramP} onchange={(e) => resetSim(Number(e.currentTarget.value))}>
          <option value={3}>3 (MVP)</option>
          <option value={6}>6 (dag.webp)</option>
          <option value={8}>8</option>
        </select>
      </label>

      <span class="sep"></span>

      <button class="btn" onclick={stepOneBlock} title="Append one block (N)">+ Block</button>
      <button class="btn" onclick={stepOneLayer} title="Append one layer of P blocks (L)">+ Layer</button>
      <button class={['btn', { active: playing }]} onclick={() => (playing = !playing)} title="Auto-step blocks">
        {playing ? 'Pause' : 'Play'}
      </button>
      <button class="btn btn-cyan" onclick={triggerPulse} title="Animate certificate percolation (P)">Pulse</button>
      <button class="btn" onclick={() => (fitNonce += 1)} title="Center & fit camera (F)">Fit</button>

      <span class="sep"></span>

      <button
        class="btn btn-mvp"
        disabled={pullingMvp}
        onclick={() => pullMvp(12)}
        title="Pull real blocks from Claude's weave crate via viz/adapter"
      >
        {pullingMvp ? 'Pulling…' : 'Pull MVP'}
      </button>
      <button class="btn" onclick={() => fileInputEl?.click()} title="Load JSON or JSONL block dump">
        Load JSONL
      </button>
      <input
        bind:this={fileInputEl}
        type="file"
        accept=".json,.jsonl,.ndjson,application/json,text/plain"
        hidden
        onchange={(e) => {
          const f = e.currentTarget.files?.[0];
          if (f) loadFile(f);
          e.currentTarget.value = '';
        }}
      />
      <button class="btn" onclick={() => resetSim(paramP)} title="Reset simulation">Reset</button>

      <span class="sep"></span>

      <button
        class={['btn', 'btn-icon', { active: showMeridians }]}
        onclick={() => (showMeridians = !showMeridians)}
        title="Toggle vertical dashed meridian lines"
      >
        ┆
      </button>
      <button
        class={['btn', 'btn-icon', { active: showSaros }]}
        onclick={() => (showSaros = !showSaros)}
        title="Toggle cyan/red Saros cone"
      >
        ◇
      </button>
      <button
        class={['btn', 'btn-icon', { active: showCoords }]}
        onclick={() => (showCoords = !showCoords)}
        title="Toggle vertex coordinates"
      >
        xy
      </button>
      <button
        class={['btn', 'btn-icon', { active: inspectorOpen }]}
        onclick={() => (inspectorOpen = !inspectorOpen)}
        title="Toggle block inspector"
      >
        ▤
      </button>
    </div>

    <div class="stat-pill">C_{world.P} · {totalBlocks} blocks</div>
  </header>

  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <main
    class="workspace"
    ondragover={(e) => { e.preventDefault(); dragOver = true; }}
    ondragleave={() => (dragOver = false)}
    ondrop={(e) => {
      e.preventDefault();
      dragOver = false;
      const f = e.dataTransfer?.files?.[0];
      if (f) loadFile(f);
    }}
  >
    <div class="stage">
      <DagCanvas
        {world}
        {version}
        {selected}
        {selectedWorldX}
        {showMeridians}
        {showSaros}
        {showCoords}
        {pulseNonce}
        {fitNonce}
        {lastAddedKey}
        onSelectVertex={selectVertex}
      />

      {#if dragOver}
        <div class="drop-overlay">
          <div class="drop-card">Drop JSON or JSONL block dump to load</div>
        </div>
      {/if}

      <div class="canvas-hud">
        <span class="hud-stats">t = 0..{world.maxT}</span>
        <span class="hud-hint">
          Drag pan · Scroll zoom · Click vertex · N block · L layer · P pulse · Arrows walk
        </span>
      </div>
    </div>

    {#if inspectorOpen}
      <BlockInspector
        {world}
        {selected}
        {version}
        onSelectCoord={selectCoordWithOffset}
        onCopy={copyText}
        onClose={() => (inspectorOpen = false)}
      />
    {/if}
  </main>

  {#if toast}
    <div class="toast" bind:this={toastEl}>{toast}</div>
  {/if}
</div>

<style>
  .shell {
    height: 100%;
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }

  .topbar {
    height: 44px;
    flex: 0 0 44px;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 0 12px;
    background: var(--bg-bar);
    border-bottom: 1px solid var(--border);
    overflow-x: auto;
    scrollbar-width: none;
  }

  .topbar::-webkit-scrollbar {
    display: none;
  }

  .brand {
    display: flex;
    align-items: center;
    gap: 8px;
    flex: 0 0 auto;
    margin-right: 4px;
  }

  .brand-mark {
    width: 11px;
    height: 11px;
    border: 1.5px solid var(--cyan);
    transform: rotate(45deg);
    display: inline-block;
    box-shadow: 0 0 0 1px var(--red) inset;
  }

  .brand-title {
    font-weight: 600;
    font-size: 13px;
    letter-spacing: 0.02em;
    white-space: nowrap;
  }

  .badge {
    font-family: var(--mono);
    font-size: 10px;
    font-weight: 600;
    padding: 1px 5px;
    border-radius: 3px;
    letter-spacing: 0.05em;
  }

  .badge-sim {
    color: var(--amber);
    border: 1px solid rgba(229, 169, 60, 0.45);
    background: rgba(229, 169, 60, 0.1);
  }

  .badge-real {
    color: var(--green);
    border: 1px solid rgba(66, 201, 133, 0.45);
    background: rgba(66, 201, 133, 0.1);
  }

  .toolbar {
    display: flex;
    align-items: center;
    gap: 5px;
    flex: 1 1 auto;
  }

  .sep {
    width: 1px;
    height: 18px;
    background: var(--border);
    margin: 0 3px;
    flex: 0 0 1px;
  }

  .ctrl {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    background: var(--bg-card);
    border: 1px solid var(--border);
    border-radius: 4px;
    padding: 0 6px;
    height: 26px;
    flex: 0 0 auto;
  }

  .ctrl-label {
    font-family: var(--mono);
    font-size: 11px;
    color: var(--text-faint);
  }

  .ctrl select {
    background: transparent;
    border: none;
    color: var(--text);
    font-family: var(--mono);
    font-size: 11px;
    outline: none;
    cursor: pointer;
  }

  .ctrl select option {
    background: var(--bg-card);
    color: var(--text);
  }

  .btn {
    height: 26px;
    padding: 0 9px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    background: var(--bg-card);
    border: 1px solid var(--border);
    border-radius: 4px;
    color: var(--text);
    font-size: 12px;
    cursor: pointer;
    white-space: nowrap;
    flex: 0 0 auto;
    transition: background 0.12s, border-color 0.12s;
  }

  .btn:hover {
    background: var(--bg-hover);
    border-color: var(--border-strong);
  }

  .btn.active {
    border-color: rgba(0, 212, 230, 0.55);
    color: var(--cyan);
    background: var(--cyan-dim);
  }

  .btn-cyan {
    border-color: rgba(0, 212, 230, 0.4);
    color: var(--cyan);
  }

  .btn-mvp {
    border-color: rgba(66, 201, 133, 0.45);
    color: var(--green);
  }

  .btn:disabled {
    opacity: 0.55;
    cursor: default;
  }

  .btn-icon {
    min-width: 28px;
    padding: 0 6px;
    font-family: var(--mono);
    font-size: 11px;
  }

  .stat-pill {
    flex: 0 0 auto;
    font-family: var(--mono);
    font-size: 11px;
    color: var(--text-dim);
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: 4px;
    padding: 3px 8px;
    white-space: nowrap;
  }

  .workspace {
    flex: 1 1 auto;
    min-height: 0;
    display: flex;
    position: relative;
  }

  .stage {
    flex: 1 1 auto;
    min-width: 0;
    display: flex;
    position: relative;
  }

  .drop-overlay {
    position: absolute;
    inset: 12px;
    border: 2px dashed var(--cyan);
    background: rgba(20, 20, 22, 0.82);
    border-radius: 8px;
    display: flex;
    align-items: center;
    justify-content: center;
    pointer-events: none;
    z-index: 20;
  }

  .drop-card {
    font-size: 14px;
    color: var(--cyan);
    font-weight: 500;
  }

  .canvas-hud {
    position: absolute;
    left: 12px;
    right: 12px;
    bottom: 10px;
    display: flex;
    justify-content: space-between;
    gap: 12px;
    pointer-events: none;
    font-family: var(--mono);
    font-size: 11px;
    color: var(--text-faint);
  }

  .hud-stats {
    color: var(--text-dim);
    background: rgba(20, 20, 22, 0.78);
    padding: 2px 6px;
    border-radius: 3px;
  }

  .hud-hint {
    background: rgba(20, 20, 22, 0.72);
    padding: 2px 6px;
    border-radius: 3px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .toast {
    position: fixed;
    bottom: 16px;
    left: 50%;
    transform: translateX(-50%);
    background: var(--bg-card);
    border: 1px solid var(--border-strong);
    color: var(--text);
    font-family: var(--mono);
    font-size: 11px;
    padding: 6px 12px;
    border-radius: 4px;
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.5);
    z-index: 40;
  }

  @media (max-width: 780px) {
    .hud-hint {
      display: none;
    }
  }
</style>
