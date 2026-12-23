import { svelte } from '@sveltejs/vite-plugin-svelte';
import { defineConfig } from 'vite';

// Production build of the palette rendering benchmark (`bench/`), served by
// `scripts/bench-palette.sh`. Never part of the app bundle.
export default defineConfig({
  root: 'bench',
  plugins: [svelte({ configFile: '../svelte.config.js' })],
  clearScreen: false,
  // One chunk is fine here: nothing downloads it.
  build: { target: 'es2024', outDir: 'dist', emptyOutDir: true, chunkSizeWarningLimit: 4096 },
  preview: { port: 1430, strictPort: true, host: '127.0.0.1' },
});
