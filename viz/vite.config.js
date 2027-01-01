import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { execFile } from 'node:child_process';
import { existsSync } from 'node:fs';
import { resolve } from 'node:path';

const ADAPTER_BIN = resolve(import.meta.dirname, 'adapter/target/release/weave-viz-adapter');

function weaveAdapterPlugin() {
  return {
    name: 'weave-mvp-adapter',
    configureServer(server) {
      server.middlewares.use('/api/mvp', (req, res) => {
        if (!existsSync(ADAPTER_BIN)) {
          res.statusCode = 503;
          res.setHeader('Content-Type', 'application/json');
          res.end(
            JSON.stringify({
              error:
                'Adapter binary not built. Run: cargo build --offline --release --manifest-path viz/adapter/Cargo.toml',
            })
          );
          return;
        }
        const url = new URL(req.url || '/', 'http://127.0.0.1');
        const rawLayers = Number(url.searchParams.get('layers') ?? '12');
        const layers = Number.isFinite(rawLayers)
          ? Math.max(1, Math.min(200, Math.floor(rawLayers)))
          : 12;

        const args = ['--layers', String(layers)];
        execFile(ADAPTER_BIN, args, { maxBuffer: 32 * 1024 * 1024 }, (err, stdout, stderr) => {
          if (err) {
            res.statusCode = 500;
            res.setHeader('Content-Type', 'application/json');
            res.end(JSON.stringify({ error: stderr?.trim() || err.message }));
            return;
          }
          res.statusCode = 200;
          res.setHeader('Content-Type', 'application/x-ndjson; charset=utf-8');
          res.setHeader('Cache-Control', 'no-store');
          res.end(stdout);
        });
      });
    },
  };
}

export default defineConfig({
  plugins: [svelte(), weaveAdapterPlugin()],
  base: './',
});
