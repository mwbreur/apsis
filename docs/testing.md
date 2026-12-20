# Testing guide (GUI Console)

This document covers how to run the frontend test layers in `gui/`. It was
added for issue #56 (end-to-end desktop Console tests + accessibility gates).

## Layers

| Layer | Command | What it covers |
| --- | --- | --- |
| Unit tests | `npm test` (vitest) | Pure logic: pagination accumulators, listing filter/sort, review-history persistence/validation, selection races. No DOM, no browser. |
| Type/a11y lint | `npm run check` (svelte-check) | TypeScript + Svelte a11y warnings for `gui/src`. |
| Build | `npm run build` | Static adapter output into `gui/build/`. |
| End-to-end | `npm run test:e2e` (Playwright) | Real user flows against the **built** static frontend served by `vite preview`. |
| Accessibility gate | `npm run test:a11y` (Playwright + axe-core) | Zero-tolerance axe-core scan of rendered screens. |

## End-to-end tests (`gui/e2e/`)

The suite drives `gui/build` through `npx vite preview`, so **build first**
(`npm run build`); the Playwright config starts the preview server itself on
port 4173.

Two deterministic data modes are used — no real GitHub credentials anywhere:

1. **Demo mode** (`console-workflows.spec.ts`): outside Tauri the app signs in
   as `demo` with synthetic fixtures. Covers repository list loading, repo
   visibility filter / sort / debounced search, selecting a repo and loading
   its PRs, PR lifecycle filters (open/closed/merged/draft), review-history
   persistence across reload via localStorage (plus corrupted-store recovery),
   the settings dialog, and sidebar navigation.
2. **Mock GitHub API bridge** (`pagination-failures.spec.ts`): a fake
   `window.__TAURI_INTERNALS__` implements the Tauri invoke protocol against
   cursor-paginated fixtures, exercising the real pagination accumulators:
   repository Load-more (cursor pages), PR Load-more, PR sorting by changed
   files, and failure states (rate-limited repo list, unavailable PRs) with
   retry-recovery. Every mocked command is recorded so tests can assert the
   `after` cursor was actually sent.

Accessibility (`accessibility.spec.ts`) runs axe-core with **zero violations
allowed** over: the signed-in workspace, the settings dialog, the review
history screen, and the workspace with a PR detail pane open.

### Browser binaries / CI wiring

The specs skip gracefully (with a clear console marker) when the Chromium
binary is missing, so `npm run test:e2e` never hard-fails on a bare checkout.
CI should install the browser first:

```sh
cd gui
npm ci
npm run build
npx playwright install chromium   # or: npm run e2e:install
npm run test:e2e                  # includes the axe gate via accessibility.spec.ts
```

Playwright is configured to keep screenshots, videos and traces
(`retain-on-failure`) so regressions produce useful artifacts; the HTML report
is written to `playwright-report/` in CI (both artifact directories are
gitignored).

## Notes

- Tests select existing markup and the shipped `data-testid` attributes
  (`repos-loaded`, `prs-loaded`); no `gui/src` components were modified for
  testing.
- svelte-check currently reports three pre-existing a11y **warnings** about the
  sidebar `<a>` nav links (no `href`, no role, click-without-keyboard) in
  `gui/src/routes/+page.svelte`. They are warnings, not errors; converting them
  to proper keyboard-accessible controls is tracked as follow-up work.