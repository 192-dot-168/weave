# Weave DAG Visualizer

Interactive Svelte 5 + SVG + Anime.js v5 visualizer styled after [`doc/img/dag.webp`](../doc/img/dag.webp), with a standalone Rust adapter ([`adapter/`](adapter/)) that pulls real data from Claude's `weave` crate without modifying his files or invoking SP1.

## Build the MVP adapter (one-time, offline)

```sh
cargo build --offline --release --manifest-path viz/adapter/Cargo.toml
```

`viz/adapter` is its own Cargo workspace linking directly to `weave = { path = "../../mvp" }`. It uses real `blake3` commitments, real `ed25519` signatures, and `NativeProver` (which runs `weave::predicate::check`), matching `mvp/zk/host/src/sim.rs` verbatim.

## Run the visualizer

```sh
cd viz
npm install
npm run dev
```

Click **Pull MVP** in the top bar to fetch 12 layers straight from `viz/adapter` via Vite's `/api/mvp?layers=N` dev middleware (badge switches from `SIM` to `MVP`).

Or export a JSONL dump manually (and optionally merge SP1 metrics from `weave-host` stdout):

```sh
viz/adapter/target/release/weave-viz-adapter --layers 12 --out /tmp/weave.jsonl
viz/adapter/target/release/weave-viz-adapter --layers 6 --metrics-log /tmp/weave-host.log --out /tmp/weave.jsonl
```

Then click **Load JSONL** or drag-and-drop the file onto the DAG.

## Build static assets

```sh
cd viz
npm run build
npm run preview
```

## Features

- **SVG diamond lattice matching `doc/img/dag.webp`**: crisp white 45° grid, vertical dashed meridian wrap lines spanning one cylinder circumference (`2P`), cyan lower boundary (`p_L` / `p_R` to `p_L^P = p_R^P`) with dotted cyan wrap continuations, red upper boundary to the antipode and outer wings, and a `"New Block"` callout arrow. Defaults to `P = 3 (MVP)`; switch to `6 (dag.webp)` to match the image's density.
- **Anime.js animations**:
  - Saros cyan/red cone draws smoothly via `svg.createDrawable` + `createTimeline` on vertex selection.
  - Vertical dashed meridian lines slide to the selected POV with `spring()`.
  - New blocks draw their parent edges and spring into place on `+ Block` (`N`) / `+ Layer` (`L`).
  - `Pulse` (`P`) animates certificate percolation down from the red upper boundary through the meridian crossings into the cyan lower boundary, converging on the selected block.
  - Inspector sections stagger in smoothly on vertex change.
- **Click any vertex** (including wrapped ghost copies) to inspect its header (`coord`, `hash`, `genesis`, clickable `p_L` / `p_R`, `txs`, `left`, `right`, Omni `signature`), `PublicValues` (`vk`, `p_L²`, `p_R²`, optional proof metrics), invariant checks (`inv 2, 3, 4, 9`), and transactions / genesis UTxOs.

## Keyboard shortcuts

`←` / `↑` walk to `p_L` · `→` walks to `p_R` · `↓` walks to child · `N` adds one block · `L` adds one layer · `P` triggers percolation pulse · `F` fits camera · `Esc` closes inspector.
