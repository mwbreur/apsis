// The gui tsconfig has no node types; declare just what this config needs.
declare const process: { env: Record<string, string | undefined> };

import { defineConfig, devices } from '@playwright/test';

// End-to-end tests for the built static Console frontend (issue #56).
// The suite drives `gui/build` through `vite preview`, so run `npm run build`
// first (CI and `npm run test:e2e` users should keep the build fresh).
const PORT = 4173;

export default defineConfig({
  testDir: './e2e',
  fullyParallel: true,
  forbidOnly: !!process.env.CI,
  retries: process.env.CI ? 1 : 0,
  reporter: process.env.CI ? [['list'], ['html', { open: 'never' }]] : [['list']],
  use: {
    baseURL: `http://127.0.0.1:${PORT}`,
    // Issue #56 acceptance criteria: useful screenshots/logs on regression.
    trace: 'retain-on-failure',
    screenshot: 'only-on-failure',
    video: 'retain-on-failure'
  },
  projects: [
    {
      name: 'chromium',
      use: { ...devices['Desktop Chrome'], viewport: { width: 1280, height: 800 } }
    }
  ],
  webServer: {
    // Bind explicitly to IPv4: CI runners may resolve "localhost" to ::1
    // while Playwright probes 127.0.0.1, which timed out the health check.
    command: `npx vite preview --host 127.0.0.1 --port ${PORT} --strictPort`,
    url: `http://127.0.0.1:${PORT}`,
    reuseExistingServer: !process.env.CI,
    timeout: 60_000,
    stdout: 'pipe',
    stderr: 'pipe'
  }
});