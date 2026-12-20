// See https://svelte.dev/docs/kit/types#app.d.ts

// Build-time app version injected by vite.config.ts (`define`); the Tauri
// runtime (getVersion from @tauri-apps/api/app) overrides it in the desktop app.
declare const __APP_VERSION__: string;