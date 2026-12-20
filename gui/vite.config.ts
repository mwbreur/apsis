import { sveltekit } from '@sveltejs/kit/vite';
import adapter from '@sveltejs/adapter-static';
import { defineConfig } from 'vite';
import { readFileSync } from 'node:fs';

const pkg = JSON.parse(readFileSync(new URL('./package.json', import.meta.url), 'utf-8')) as { version: string };

// Fixed dev port matches tauri.conf.json devUrl so `cargo tauri dev` finds it.
// SvelteKit 3: config lives in the sveltekit() plugin (svelte.config.js is no longer read).
export default defineConfig({
  define: {
    // Build-time fallback version for the UI badge; the Tauri runtime
    // (getVersion) overrides it in the desktop app.
    __APP_VERSION__: JSON.stringify(pkg.version),
  },
  plugins: [
    sveltekit({
      // SPA: Tauri serves static assets, no Node server.
      adapter: adapter({ fallback: 'index.html' })
    })
  ],
  clearScreen: false,
  server: { port: 5173, strictPort: true },
  build: { target: 'esnext' }
});
