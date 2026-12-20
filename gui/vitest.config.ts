import { defineConfig } from 'vitest/config';

export default defineConfig({
  test: {
    environment: 'node',
    // e2e/ holds Playwright specs (run via `npm run test:e2e`); keep vitest off them.
    exclude: ['**/node_modules/**', '**/dist/**', 'e2e/**']
  }
});