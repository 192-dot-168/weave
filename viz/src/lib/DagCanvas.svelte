<script>
  import { animate, createTimeline, svg, spring } from 'animejs';
  import { coordFromTX, mod, unrolledX } from './weave.js';

  let {
    world,
    version,
    selected,
    selectedWorldX,
    showMeridians = true,
    showSaros = true,
    showCoords = false,
    pulseNonce = 0,
    fitNonce = 0,
    lastAddedKey = null,
    onSelectVertex,
  } = $props();

  const STEP = 44;

  let wrapEl = $state(null);
  let width = $state(960);
  let height = $state(640);

  // Camera in lattice units (worldX, t) and pixels-per-unit scale.
  let camX = $state(0);
  let camY = $state(5);
  let zoom = $state(1);

  // Pointer drag state (plain vars, no reactive churn during drag).
  let dragging = $state(false);
  let dragMoved = false;
  let downX = 0;
  let downY = 0;
  let lastX = 0;
  let lastY = 0;

  let hovered = $state(null); // { t, l, r, wx, screenX, screenY }
  let sarosGroupEl = $state(null);
  let meridianGroupEl = $state(null);
  let pulseGroupEl = $state(null);
  let calloutGroupEl = $state(null);
  let rippleEl = $state(null);
  let latticeGroupEl = $state(null);
  let prevMeridianX = null;

  let P = $derived(world.P);
  let maxT = $derived.by(() => {
    void version;
    return world.maxT;
  });

  // Derived SVG viewBox from camera.
  let vbW = $derived((width / zoom) || 960);
  let vbH = $derived((height / zoom) || 640);
  let vbX = $derived(camX * STEP - vbW * 0.5);
  let vbY = $derived(camY * STEP - vbH * 0.5);
  let viewBox = $derived(`${vbX} ${vbY} ${vbW} ${vbH}`);

  // Compute visible lattice bounds (with generous padding so panning stays silky).
  let xMin = $derived(Math.floor(vbX / STEP) - 2);
  let xMax = $derived(Math.ceil((vbX + vbW) / STEP) + 2);
  let tMin = $derived(Math.max(0, Math.floor(vbY / STEP) - 2));
  let tMax = $derived(Math.min(maxT, Math.ceil((vbY + vbH) / STEP) + 2));

  let merL = $derived(selectedWorldX - P);
  let merR = $derived(selectedWorldX + P);

  // Build visible lattice edges & vertices reactively.
  let latticeData = $derived.by(() => {
    void version;
    const edges = [];
    const nodes = [];
    const addedK = lastAddedKey;

    for (let t = tMin; t <= tMax; t++) {
      const tMod = mod(t, 2);
      let xStart = xMin;
      if (mod(xStart, 2) !== tMod) xStart += 1;

      for (let wx = xStart; wx <= xMax; wx += 2) {
        const c = coordFromTX(t, wx, P);
        if (!c) continue;
        const exists = world.has(c.t, c.l, c.r);
        if (!exists) continue;
        const key = `${c.t}:${c.l}:${c.r}`;
        const inCore = wx >= merL && wx <= merR;
        nodes.push({
          id: `${key}@${wx}`,
          key,
          t: c.t,
          l: c.l,
          r: c.r,
          wx,
          x: wx * STEP,
          y: c.t * STEP,
          inCore,
          isAdded: key === addedK,
          isSel: Boolean(selected && c.t === selected.t && c.l === selected.l && c.r === selected.r),
          isHov: Boolean(hovered && c.t === hovered.t && c.l === hovered.l && c.r === hovered.r),
        });
        if (t >= 1) {
          const x = wx * STEP;
          const y = c.t * STEP;
          edges.push({
            id: `eL-${key}@${wx}`,
            x1: x,
            y1: y,
            x2: (wx - 1) * STEP,
            y2: (t - 1) * STEP,
            t,
            inCore,
            isAdded: key === addedK,
          });
          edges.push({
            id: `eR-${key}@${wx}`,
            x1: x,
            y1: y,
            x2: (wx + 1) * STEP,
            y2: (t - 1) * STEP,
            t,
            inCore,
            isAdded: key === addedK,
          });
        }
      }
    }
    return { edges, nodes };
  });

  // Saros geometry matching `doc/img/dag.webp` precisely.
  let saros = $derived.by(() => {
    if (!selected) return null;
    const t = selected.t;
    const wx = selectedWorldX;
    const leftX = wx - P;
    const rightX = wx + P;
    const upSteps = Math.min(P, t);
    const crossT = t - P;
    const apexT = t - 2 * P;
    const stepsToApex = crossT >= 0 ? Math.min(P, crossT) : 0;

    // Outer wrapped red wings extend past the dashed meridian lines.
    const wingLeft = crossT >= 0 ? Math.min(crossT, Math.max(0, Math.ceil(leftX - xMin) + 2)) : 0;
    const wingRight = crossT >= 0 ? Math.min(crossT, Math.max(0, Math.ceil(xMax - rightX) + 2)) : 0;

    // Dotted cyan wrap continuations drop downward from the meridian crossings.
    const dropLeft = crossT >= 0 ? Math.max(0, Math.ceil(leftX - xMin) + 3) : 0;
    const dropRight = crossT >= 0 ? Math.max(0, Math.ceil(xMax - rightX) + 3) : 0;

    const pt = (lx, ty) => `${lx * STEP},${ty * STEP}`;

    return {
      key: `${t}:${selected.l}:${selected.r}@${wx}`,
      t,
      wx,
      leftX,
      rightX,
      crossT,
      apexT,
      hasCross: crossT >= 0,
      hasApex: apexT >= 0,
      cyanLeft: upSteps > 0 ? `M ${pt(wx, t)} L ${pt(wx - upSteps, t - upSteps)}` : null,
      cyanRight: upSteps > 0 ? `M ${pt(wx, t)} L ${pt(wx + upSteps, t - upSteps)}` : null,
      redInnerLeft: stepsToApex > 0 ? `M ${pt(leftX, crossT)} L ${pt(leftX + stepsToApex, crossT - stepsToApex)}` : null,
      redInnerRight: stepsToApex > 0 ? `M ${pt(rightX, crossT)} L ${pt(rightX - stepsToApex, crossT - stepsToApex)}` : null,
      redWingLeft: wingLeft > 0 ? `M ${pt(leftX, crossT)} L ${pt(leftX - wingLeft, crossT - wingLeft)}` : null,
      redWingRight: wingRight > 0 ? `M ${pt(rightX, crossT)} L ${pt(rightX + wingRight, crossT - wingRight)}` : null,
      cyanDotLeft: dropLeft > 0 ? `M ${pt(leftX, crossT)} L ${pt(leftX - dropLeft, crossT + dropLeft)}` : null,
      cyanDotRight: dropRight > 0 ? `M ${pt(rightX, crossT)} L ${pt(rightX + dropRight, crossT + dropRight)}` : null,
      // Downward-flowing paths for the certificate percolation pulse.
      pulseRedLeft: stepsToApex > 0 ? `M ${pt(leftX + stepsToApex, crossT - stepsToApex)} L ${pt(leftX, crossT)}` : null,
      pulseRedRight: stepsToApex > 0 ? `M ${pt(rightX - stepsToApex, crossT - stepsToApex)} L ${pt(rightX, crossT)}` : null,
      pulseCyanLeft: upSteps > 0 ? `M ${pt(wx - upSteps, t - upSteps)} L ${pt(wx, t)}` : null,
      pulseCyanRight: upSteps > 0 ? `M ${pt(wx + upSteps, t - upSteps)} L ${pt(wx, t)}` : null,
      calloutLabel: t === maxT && t > 0 ? 'New Block' : `(${t}, ${selected.l}, ${selected.r})`,
    };
  });

  // Track container size.
  $effect(() => {
    if (!wrapEl) return;
    const ro = new ResizeObserver((entries) => {
      const rect = entries[0]?.contentRect;
      if (rect && rect.width > 0 && rect.height > 0) {
        width = rect.width;
        height = rect.height;
      }
    });
    ro.observe(wrapEl);
    return () => ro.disconnect();
  });

  // Fit/center camera when `fitNonce` bumps.
  $effect(() => {
    void fitNonce;
    const focus = selected || world.latestCoord();
    const wx = selected ? selectedWorldX : unrolledX(focus.t, focus.l, P);
    const desiredW = Math.max(2 * P + 6, 12) * STEP;
    const desiredH = Math.max(Math.min(maxT + 2.6, 2.5 * P + 4.5), 10) * STEP;
    const nextZoom = Math.max(0.32, Math.min(1.45, Math.min((width * 0.88) / desiredW, (height * 0.84) / desiredH)));
    const targetCamX = wx;
    const targetCamY = focus.t - Math.min(maxT * 0.44, P * 1.15);

    const proxy = { x: camX, y: camY, z: zoom };
    const anim = animate(proxy, {
      x: targetCamX,
      y: targetCamY,
      z: nextZoom,
      duration: 420,
      ease: 'outCubic',
      onUpdate: () => {
        camX = proxy.x;
        camY = proxy.y;
        zoom = proxy.z;
      },
    });
    return () => anim.cancel();
  });

  // Gentle auto-follow when stepping below the lower viewport margin.
  $effect(() => {
    if (!lastAddedKey || !selected) return;
    const bottomT = (vbY + vbH) / STEP;
    if (selected.t > bottomT - 1.4) {
      const proxy = { y: camY };
      const anim = animate(proxy, {
        y: selected.t - Math.min(maxT * 0.35, P * 0.9),
        duration: 360,
        ease: 'outCubic',
        onUpdate: () => {
          camY = proxy.y;
        },
      });
      return () => anim.cancel();
    }
  });

  // Smooth spring slide for the vertical dashed meridian lines when POV shifts.
  $effect(() => {
    if (!showMeridians || !meridianGroupEl) return;
    const targetX = selectedWorldX * STEP;
    if (prevMeridianX === null || Math.abs(prevMeridianX - targetX) < 0.5) {
      meridianGroupEl.setAttribute('transform', `translate(${targetX}, 0)`);
      prevMeridianX = targetX;
      return;
    }
    const proxy = { x: prevMeridianX };
    prevMeridianX = targetX;
    const anim = animate(proxy, {
      x: targetX,
      ease: spring({ bounce: 0.14, duration: 420 }),
      onUpdate: () => {
        meridianGroupEl?.setAttribute('transform', `translate(${proxy.x}, 0)`);
      },
    });
    return () => anim.cancel();
  });

  // Crisp Anime.js draw-in timeline for the Saros cone on selection change.
  $effect(() => {
    if (!showSaros || !saros || !sarosGroupEl) return;
    void saros.key;

    const cyanLines = sarosGroupEl.querySelectorAll('.saros-cyan-solid');
    const redInner = sarosGroupEl.querySelectorAll('.saros-red-inner');
    const redWings = sarosGroupEl.querySelectorAll('.saros-red-wing');
    const dotted = sarosGroupEl.querySelectorAll('.saros-cyan-dotted');
    const markers = sarosGroupEl.querySelectorAll('.saros-marker');

    const tl = createTimeline({ defaults: { ease: 'outQuart' } });

    if (cyanLines.length > 0) {
      tl.add(svg.createDrawable(cyanLines), {
        draw: ['0 0', '0 1'],
        duration: 360,
      }, 0);
    }
    if (redInner.length > 0) {
      tl.add(svg.createDrawable(redInner), {
        draw: ['0 0', '0 1'],
        duration: 380,
      }, 150);
    }
    if (redWings.length > 0) {
      tl.add(svg.createDrawable(redWings), {
        draw: ['0 0', '0 1'],
        duration: 320,
      }, 210);
    }
    if (dotted.length > 0) {
      tl.add(dotted, {
        opacity: [0, 0.92],
        duration: 300,
      }, 220);
    }
    if (markers.length > 0) {
      tl.add(markers, {
        scale: [0.2, 1],
        opacity: [0, 1],
        duration: 340,
        ease: spring({ bounce: 0.3, duration: 360 }),
      }, 160);
    }
    if (calloutGroupEl) {
      tl.add(calloutGroupEl, {
        opacity: [0, 1],
        translateX: [-10, 0],
        translateY: [10, 0],
        duration: 300,
        ease: 'outCubic',
      }, 120);
    }

    return () => tl.revert();
  });

  // Subtle staggered draw when a new block arrives.
  $effect(() => {
    if (!lastAddedKey || !latticeGroupEl) return;
    const addedEdges = latticeGroupEl.querySelectorAll('.edge-added');
    const addedNodes = latticeGroupEl.querySelectorAll('.node-added');
    const tl = createTimeline();
    if (addedEdges.length > 0) {
      tl.add(svg.createDrawable(addedEdges), {
        draw: ['1 1', '0 1'],
        duration: 280,
        ease: 'outCubic',
      }, 0);
    }
    if (addedNodes.length > 0) {
      tl.add(addedNodes, {
        scale: [0.1, 1],
        duration: 340,
        ease: spring({ bounce: 0.42, duration: 380 }),
      }, 120);
    }
    return () => tl.revert();
  });

  // Certificate percolation pulse (red upper boundary -> meridian -> cyan lower boundary -> New Block).
  $effect(() => {
    if (pulseNonce === 0 || !pulseGroupEl || !saros) return;
    const upper = pulseGroupEl.querySelectorAll('.pulse-upper');
    const lower = pulseGroupEl.querySelectorAll('.pulse-lower');

    const tl = createTimeline({ defaults: { ease: 'inOutSine' } });
    if (upper.length > 0) {
      tl.add(svg.createDrawable(upper), {
        draw: ['0 0', '0 0.32', '0.72 1', '1 1'],
        opacity: [0, 1, 1, 0],
        duration: 620,
      }, 0);
    }
    if (lower.length > 0) {
      tl.add(svg.createDrawable(lower), {
        draw: ['0 0', '0 0.32', '0.72 1', '1 1'],
        opacity: [0, 1, 1, 0],
        duration: 620,
      }, upper.length > 0 ? 440 : 0);
    }
    if (rippleEl) {
      tl.add(rippleEl, {
        scale: [0.5, 3.2],
        opacity: [0.95, 0],
        duration: 580,
        ease: 'outQuart',
      }, upper.length > 0 ? 920 : 480);
    }
    return () => tl.revert();
  });

  // Staggered fade on initial mount / P switch.
  $effect(() => {
    void P;
    if (!latticeGroupEl) return;
    const anim = animate(latticeGroupEl, {
      opacity: [0, 1],
      duration: 360,
      ease: 'outQuad',
    });
    return () => anim.cancel();
  });

  // Pan & zoom handlers
  function onPointerDown(e) {
    if (e.button !== 0) return;
    // Let vertex clicks still fire cleanly if pointer doesn't drag.
    dragging = true;
    dragMoved = false;
    downX = lastX = e.clientX;
    downY = lastY = e.clientY;
  }

  function onPointerMove(e) {
    if (dragging) {
      const dx = e.clientX - lastX;
      const dy = e.clientY - lastY;
      lastX = e.clientX;
      lastY = e.clientY;
      if (Math.abs(e.clientX - downX) + Math.abs(e.clientY - downY) > 4) {
        dragMoved = true;
        hovered = null;
      }
      camX -= dx / (STEP * zoom);
      camY -= dy / (STEP * zoom);
    }
  }

  function onPointerUp() {
    dragging = false;
  }

  function onWheel(e) {
    e.preventDefault();
    const rect = wrapEl.getBoundingClientRect();
    const sx = e.clientX - rect.left;
    const sy = e.clientY - rect.top;
    const worldXBefore = (vbX + (sx / rect.width) * vbW) / STEP;
    const worldYBefore = (vbY + (sy / rect.height) * vbH) / STEP;

    const factor = e.deltaY < 0 ? 1.14 : 1 / 1.14;
    const nextZoom = Math.max(0.22, Math.min(2.8, zoom * factor));
    const nextVbW = width / nextZoom;
    const nextVbH = height / nextZoom;
    zoom = nextZoom;
    camX = worldXBefore - ((sx / rect.width) - 0.5) * (nextVbW / STEP);
    camY = worldYBefore - ((sy / rect.height) - 0.5) * (nextVbH / STEP);
  }

  function handleNodeClick(e, node) {
    e.stopPropagation();
    if (dragMoved) return;
    onSelectVertex({ t: node.t, l: node.l, r: node.r }, node.wx);
  }

  function handleNodeEnter(e, node) {
    if (dragging) return;
    const rect = wrapEl.getBoundingClientRect();
    hovered = {
      t: node.t,
      l: node.l,
      r: node.r,
      wx: node.wx,
      entry: world.get(node.t, node.l, node.r),
      sx: e.clientX - rect.left,
      sy: e.clientY - rect.top,
    };
  }

  function handleNodeMove(e) {
    if (!hovered || dragging) return;
    const rect = wrapEl.getBoundingClientRect();
    hovered = { ...hovered, sx: e.clientX - rect.left, sy: e.clientY - rect.top };
  }

  function diamondPoints(cx, cy, r) {
    return `${cx},${cy - r} ${cx + r},${cy} ${cx},${cy + r} ${cx - r},${cy}`;
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="canvas-wrap"
  bind:this={wrapEl}
  onpointerdown={onPointerDown}
  onpointermove={onPointerMove}
  onpointerup={onPointerUp}
  onpointercancel={onPointerUp}
  onpointerleave={() => { dragging = false; hovered = null; }}
  onwheel={onWheel}
>
  <svg
    class={['dag-svg', { dragging }]}
    viewBox={viewBox}
    preserveAspectRatio="xMidYMid meet"
    role="img"
    aria-label="Weave helical cylinder DAG lattice"
  >
    <!-- 1. Base white diamond lattice -->
    <g bind:this={latticeGroupEl} stroke-linecap="square">
      {#each latticeData.edges as edge (edge.id)}
        <line
          x1={edge.x1}
          y1={edge.y1}
          x2={edge.x2}
          y2={edge.y2}
          class={edge.isAdded ? 'edge-added' : ''}
          stroke={edge.inCore ? 'rgba(234,236,240,0.9)' : 'rgba(220,224,232,0.68)'}
          stroke-width={edge.inCore ? 1.4 : 1.15}
        />
      {/each}
    </g>

    <!-- 2. Vertical dashed meridian wrap lines (span exactly 2P = 1 circumference) -->
    {#if showMeridians && selected}
      <g bind:this={meridianGroupEl} class="meridians">
        <line
          x1={-P * STEP}
          y1={-STEP * 0.9}
          x2={-P * STEP}
          y2={(maxT + 1.5) * STEP}
          stroke="rgba(242,244,248,0.88)"
          stroke-width="1.4"
          stroke-dasharray="6 6"
        />
        <line
          x1={P * STEP}
          y1={-STEP * 0.9}
          x2={P * STEP}
          y2={(maxT + 1.5) * STEP}
          stroke="rgba(242,244,248,0.88)"
          stroke-width="1.4"
          stroke-dasharray="6 6"
        />
      </g>
    {/if}

    <!-- 3. Highlighted Saros light-cone (cyan lower V, red upper Λ, dotted cyan wraps) -->
    {#if showSaros && saros}
      {#key saros.key}
        <g bind:this={sarosGroupEl} fill="none" stroke-linecap="round">
          {#if saros.redInnerLeft}
            <path class="saros-red-inner" d={saros.redInnerLeft} stroke="var(--red)" stroke-width="2.1" />
          {/if}
          {#if saros.redInnerRight}
            <path class="saros-red-inner" d={saros.redInnerRight} stroke="var(--red)" stroke-width="2.1" />
          {/if}
          {#if saros.redWingLeft}
            <path class="saros-red-wing" d={saros.redWingLeft} stroke="var(--red)" stroke-width="1.85" />
          {/if}
          {#if saros.redWingRight}
            <path class="saros-red-wing" d={saros.redWingRight} stroke="var(--red)" stroke-width="1.85" />
          {/if}

          {#if saros.cyanLeft}
            <path class="saros-cyan-solid" d={saros.cyanLeft} stroke="var(--cyan)" stroke-width="2.4" />
          {/if}
          {#if saros.cyanRight}
            <path class="saros-cyan-solid" d={saros.cyanRight} stroke="var(--cyan)" stroke-width="2.4" />
          {/if}

          {#if saros.cyanDotLeft}
            <path
              class="saros-cyan-dotted"
              d={saros.cyanDotLeft}
              stroke="var(--cyan)"
              stroke-width="1.5"
              stroke-dasharray="3.2 4.4"
            />
          {/if}
          {#if saros.cyanDotRight}
            <path
              class="saros-cyan-dotted"
              d={saros.cyanDotRight}
              stroke="var(--cyan)"
              stroke-width="1.5"
              stroke-dasharray="3.2 4.4"
            />
          {/if}

          <!-- Crossing & apex markers -->
          {#if saros.hasCross}
            <polygon
              class="saros-marker"
              points={diamondPoints(saros.leftX * STEP, saros.crossT * STEP, 5)}
              fill="var(--cyan)"
              stroke="var(--red)"
              stroke-width="1.8"
              style="transform-box: fill-box; transform-origin: center;"
            />
            <polygon
              class="saros-marker"
              points={diamondPoints(saros.rightX * STEP, saros.crossT * STEP, 5)}
              fill="var(--cyan)"
              stroke="var(--red)"
              stroke-width="1.8"
              style="transform-box: fill-box; transform-origin: center;"
            />
          {/if}
          {#if saros.hasApex}
            <polygon
              class="saros-marker"
              points={diamondPoints(saros.wx * STEP, saros.apexT * STEP, 5)}
              fill="var(--bg)"
              stroke="var(--red)"
              stroke-width="2"
              style="transform-box: fill-box; transform-origin: center;"
            />
          {/if}
        </g>

        <!-- Certificate percolation pulse overlay -->
        <g bind:this={pulseGroupEl} fill="none" stroke-linecap="round" pointer-events="none">
          {#if saros.pulseRedLeft}
            <path class="pulse-upper" d={saros.pulseRedLeft} stroke="#ff9a9a" stroke-width="4.2" opacity="0" />
          {/if}
          {#if saros.pulseRedRight}
            <path class="pulse-upper" d={saros.pulseRedRight} stroke="#ff9a9a" stroke-width="4.2" opacity="0" />
          {/if}
          {#if saros.pulseCyanLeft}
            <path class="pulse-lower" d={saros.pulseCyanLeft} stroke="#9ff7ff" stroke-width="4.5" opacity="0" />
          {/if}
          {#if saros.pulseCyanRight}
            <path class="pulse-lower" d={saros.pulseCyanRight} stroke="#9ff7ff" stroke-width="4.5" opacity="0" />
          {/if}
          <polygon
            bind:this={rippleEl}
            points={diamondPoints(saros.wx * STEP, saros.t * STEP, 8)}
            fill="none"
            stroke="var(--cyan)"
            stroke-width="2.2"
            opacity="0"
            style="transform-box: fill-box; transform-origin: center;"
          />
        </g>
      {/key}
    {/if}

    <!-- 4. Interactive vertices -->
    <g>
      {#each latticeData.nodes as node (node.id)}
        <g
          class={['node-hit', { 'node-added': node.isAdded }]}
          style="transform-box: fill-box; transform-origin: center;"
          onclick={(e) => handleNodeClick(e, node)}
          onkeydown={(e) => { if (e.key === 'Enter' || e.key === ' ') handleNodeClick(e, node); }}
          onpointerenter={(e) => handleNodeEnter(e, node)}
          onpointermove={handleNodeMove}
          onpointerleave={() => { if (hovered?.wx === node.wx && hovered?.t === node.t) hovered = null; }}
          role="button"
          tabindex="-1"
          aria-label="Block ({node.t}, {node.l}, {node.r})"
        >
          <!-- Generous invisible click target -->
          <circle cx={node.x} cy={node.y} r="15" fill="transparent" />

          {#if node.t === 0}
            <polygon
              points={diamondPoints(node.x, node.y, node.isSel ? 7 : 4.6)}
              fill={node.isSel ? 'var(--amber)' : 'var(--bg)'}
              stroke="var(--amber)"
              stroke-width="1.8"
            />
          {:else if node.isSel}
            <polygon
              points={diamondPoints(node.x, node.y, 7.6)}
              fill="var(--bg)"
              stroke="var(--cyan)"
              stroke-width="2"
            />
            <polygon
              points={diamondPoints(node.x, node.y, 3.4)}
              fill="var(--cyan)"
              stroke="var(--cyan)"
              stroke-width="1"
            />
          {:else if node.isHov}
            <polygon
              points={diamondPoints(node.x, node.y, 6.2)}
              fill="rgba(255,255,255,0.22)"
              stroke="#fff"
              stroke-width="1.6"
            />
          {:else}
            <circle cx={node.x} cy={node.y} r="2.2" fill="rgba(234,236,240,0.88)" />
          {/if}

          {#if showCoords && node.inCore}
            <text
              x={node.x}
              y={node.y - 9}
              text-anchor="middle"
              font-family="var(--mono)"
              font-size="9.5"
              fill={node.isSel ? 'var(--cyan)' : 'rgba(182,188,200,0.9)'}
              pointer-events="none"
            >
              ({node.t},{node.l},{node.r})
            </text>
          {/if}
        </g>
      {/each}
    </g>

    <!-- 5. "New Block" / selected block arrow callout matching `doc/img/dag.webp` -->
    {#if saros}
      <g bind:this={calloutGroupEl} pointer-events="none">
        <defs>
          <marker id="callout-arrow" markerWidth="7" markerHeight="7" refX="5" refY="3.5" orient="auto">
            <polygon points="0 0, 7 3.5, 0 7" fill="rgba(242,244,248,0.94)" />
          </marker>
        </defs>
        <line
          x1={saros.wx * STEP - 48}
          y1={saros.t * STEP + 42}
          x2={saros.wx * STEP - 9}
          y2={saros.t * STEP + 9}
          stroke="rgba(242,244,248,0.94)"
          stroke-width="1.5"
          marker-end="url(#callout-arrow)"
        />
        <text
          x={saros.wx * STEP - 54}
          y={saros.t * STEP + 44}
          text-anchor="end"
          font-family="var(--sans)"
          font-size="13"
          fill={saros.t === 0 ? 'var(--amber)' : 'rgba(242,244,248,0.95)'}
        >
          {saros.calloutLabel}
        </text>
      </g>
    {/if}
  </svg>

  {#if hovered}
    <div
      class="hover-tip"
      style="transform: translate3d({Math.min(width - 190, Math.max(8, hovered.sx + 14))}px, {Math.max(8, hovered.sy - 48)}px, 0)"
    >
      <div>
        <span class={hovered.t === 0 ? 'tip-amber' : 'tip-cyan'}>
          {hovered.t === 0 ? 'GENESIS' : 'BLOCK'}
        </span>
        ({hovered.t}, {hovered.l}, {hovered.r})
      </div>
      {#if hovered.entry}
        <div class="tip-dim">
          {hovered.entry.header.hash.slice(0, 6)}…{hovered.entry.header.hash.slice(-6)} ·
          {hovered.t === 0
            ? `${(hovered.entry.allocations || []).length} allocs`
            : `${hovered.entry.transactions.length} txs`}
        </div>
      {/if}
    </div>
  {/if}
</div>

<style>
  .canvas-wrap {
    flex: 1 1 auto;
    min-width: 0;
    position: relative;
    background: var(--bg);
    overflow: hidden;
    user-select: none;
    touch-action: none;
  }

  .dag-svg {
    display: block;
    width: 100%;
    height: 100%;
    cursor: grab;
  }

  .dag-svg.dragging {
    cursor: grabbing;
  }

  .node-hit {
    cursor: pointer;
    outline: none;
  }

  .hover-tip {
    position: absolute;
    top: 0;
    left: 0;
    pointer-events: none;
    background: rgba(24, 25, 29, 0.94);
    border: 1px solid var(--border-strong);
    border-radius: 4px;
    padding: 5px 8px;
    font-family: var(--mono);
    font-size: 11px;
    line-height: 1.4;
    color: var(--text);
    white-space: nowrap;
    box-shadow: 0 6px 20px rgba(0, 0, 0, 0.45);
    z-index: 10;
  }

  .tip-dim {
    color: var(--text-dim);
  }

  .tip-cyan {
    color: var(--cyan);
  }

  .tip-amber {
    color: var(--amber);
  }
</style>
