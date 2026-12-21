/**
 * Shared helpers for the Console end-to-end suite (issue #56).
 *
 * Two data modes are used:
 *  - Demo mode: the static build detects it is outside Tauri and signs in as
 *    `demo` with deterministic synthetic fixtures. No credentials, no network.
 *  - Mock bridge: a fake `window.__TAURI_INTERNALS__` implements the Tauri
 *    invoke protocol against deterministic cursor-paginated fixtures, so the
 *    real pagination/failure code paths run in CI without GitHub credentials.
 */
import fs from 'node:fs';
import { chromium, test as baseTest, type Page } from '@playwright/test';

/** True when the Chromium binary for this Playwright version is present. */
export function chromiumAvailable(): boolean {
  try {
    const path = chromium.executablePath();
    return Boolean(path) && fs.existsSync(path);
  } catch {
    return false;
  }
}

export const BROWSER_SKIP_REASON =
  'Chromium browser binaries are not installed. Run `npx playwright install chromium` (CI runs this automatically).';

if (!chromiumAvailable()) {
  // Loud, greppable marker: the suite skips cleanly instead of failing.
  console.warn(`[e2e] ${BROWSER_SKIP_REASON}`);
}

/** Use in place of `test` so specs skip gracefully without browser binaries. */
export const test = chromiumAvailable() ? baseTest : baseTest.skip;

/** Minimal valid review-history entry shape (see gui/src/lib/reviewHistory.ts). */
export interface SeedReviewEntry {
  id: string;
  timestamp: number;
  action: 'review' | 'approve' | 'comment' | 'request-change' | 'status-update';
  prNumber: number;
  repo: string;
  user: string;
  details: string;
}

export const REVIEW_HISTORY_KEY = 'apsis-console:review-history';

/** Seed a versioned review-history document before the app boots. */
export function seedReviewHistory(page: Page, entries: SeedReviewEntry[]): void {
  page.addInitScript(
    ({ key, document }) => {
      window.localStorage.setItem(key, JSON.stringify(document));
    },
    { key: REVIEW_HISTORY_KEY, document: { version: 1, entries } }
  );
}

/** Seed a corrupted store to prove recovery (issue #48 validation path). */
export function seedCorruptReviewHistory(page: Page): void {
  page.addInitScript((key: string) => {
    window.localStorage.setItem(key, '{corrupted!!not-json');
  }, REVIEW_HISTORY_KEY);
}

/** Navigate and wait until the app has finished its first repository load. */
export async function waitForConsole(page: Page): Promise<void> {
  await page.goto('/');
  await page.locator('[data-testid="repos-loaded"]').waitFor({ state: 'visible', timeout: 15_000 });
}

// ---------------------------------------------------------------------------
// Mock Tauri bridge (deterministic "mock GitHub API", issue #56)
// ---------------------------------------------------------------------------

export interface MockBridgeOptions {
  /** Start with `list_repos` failing (rate-limit style) so failure states run. */
  failRepos?: boolean;
  /** Start with `list_prs` failing for every repository. */
  failPrs?: boolean;
}

/**
 * Install a fake `window.__TAURI_INTERNALS__` implementing the invoke protocol
 * against deterministic fixtures. Every call is recorded on `window.__E2E_CALLS__`
 * and failure toggles live on `window.__E2E_CONTROL__` so tests can flip a
 * failing command back to healthy (retry-recovery flows).
 */
export function installMockTauriBridge(page: Page, options: MockBridgeOptions = {}): void {
  page.addInitScript(
    (opts: MockBridgeOptions) => {
      const w = window as unknown as Record<string, any>;
      w.__E2E_CONTROL__ = { reposFail: Boolean(opts.failRepos), prsFail: Boolean(opts.failPrs) };
      w.__E2E_CALLS__ = [];
      w.__E2E_CALLBACKS__ = {};

      const H = 3_600_000; // one hour, ms
      const repo = (nameWithOwner: string, stars: number, ageHours: number) => ({
        nameWithOwner,
        name: nameWithOwner.split('/')[1],
        private: false,
        stars,
        updatedAt: new Date(Date.now() - ageHours * H).toISOString(),
        defaultBranch: 'main',
        description: `${nameWithOwner} (e2e fixture)`
      });
      const mkPr = (number: number, title: string, over: Record<string, unknown> = {}) => ({
        number,
        title,
        author: 'fixture-author',
        draft: false,
        state: 'OPEN',
        mergedAt: null,
        mergeable: true,
        labels: [],
        additions: 10,
        deletions: 2,
        changedFiles: 3,
        checks: 'success',
        createdAt: new Date(Date.now() - 48 * H).toISOString(),
        updatedAt: new Date(Date.now() - 2 * H).toISOString(),
        url: `https://github.com/e2e/demo-repo/pull/${number}`,
        headRef: `feature/${number}`,
        baseRef: 'main',
        ...over
      });

      // Cursor-paginated fixtures: repos 4+2, PRs of e2e/demo-repo 3+2.
      const REPO_P1 = [repo('e2e/demo-repo', 7, 1), repo('e2e/second-repo', 42, 5), repo('e2e/third-repo', 1, 9), repo('e2e/fourth-repo', 13, 30)];
      const REPO_P2 = [repo('e2e/fifth-repo', 99, 2), repo('e2e/sixth-repo', 4, 60)];
      // #7 and #8 differ on both updatedAt and changedFiles so the sort control
      // demonstrably reorders: updated-desc shows #7 first, files-desc shows #8.
      const PR_P1 = [
        mkPr(7, 'Newest update, fewest files', { updatedAt: new Date(Date.now() - 1 * H).toISOString(), changedFiles: 2 }),
        mkPr(8, 'Older update, most files', { updatedAt: new Date(Date.now() - 20 * H).toISOString(), changedFiles: 50 }),
        mkPr(9, 'Middle of the pack', { checks: 'failure', changedFiles: 10 })
      ];
      const PR_P2 = [mkPr(10, 'Second page first item'), mkPr(11, 'Second page last item')];

      w.__TAURI_INTERNALS__ = {
        invoke: async (cmd: string, args: Record<string, unknown> = {}) => {
          w.__E2E_CALLS__.push({ cmd, args });
          switch (cmd) {
            case 'has_token':
              return true;
            case 'whoami':
              return { login: 'e2e-user', avatarUrl: null };
            case 'has_llm_api_key':
              return false;
            case 'credential_status':
              return { kind: 'pat', scopes: [], repositories: [], valid: true };
            case 'list_repos': {
              if (w.__E2E_CONTROL__.reposFail) throw new Error('GitHub API rate limit exceeded (mock)');
              if (args.after === 'mock-cursor-repos-1') {
                return { items: REPO_P2, endCursor: null, hasNextPage: false };
              }
              return { items: REPO_P1, endCursor: 'mock-cursor-repos-1', hasNextPage: true };
            }
            case 'list_prs': {
              if (w.__E2E_CONTROL__.prsFail) throw new Error('Pull requests are unavailable right now (mock)');
              const owner = String(args.owner ?? '');
              const name = String(args.name ?? '');
              if (`${owner}/${name}` !== 'e2e/demo-repo') {
                return { items: [], endCursor: null, hasNextPage: false };
              }
              if (args.after === 'mock-cursor-prs-1') {
                return { items: PR_P2, endCursor: null, hasNextPage: false };
              }
              return { items: PR_P1, endCursor: 'mock-cursor-prs-1', hasNextPage: true };
            }
            case 'open_external':
              return undefined;
            case 'resolve_trusted_policy':
              return { version: '2026.12', constraints_applied: true, effective: {} };
            case 'dry_run':
            case 'test_llm_connection':
            case 'sweep':
              return { exitCode: 0, stdout: 'mock engine output', stderr: '' };
            default:
              throw new Error(`unmocked Tauri command: ${cmd}`);
          }
        },
        transformCallback(callback: (...args: unknown[]) => unknown) {
          const id = `mock-cb-${Math.random().toString(36).slice(2)}`;
          w.__E2E_CALLBACKS__[id] = callback;
          return id;
        },
        unregisterCallback(id: string) {
          delete w.__E2E_CALLBACKS__[id];
        }
      };
    },
    options
  );
}

/** Flip a mock-bridge failure toggle from the test side. */
export async function setMockControl(page: Page, key: 'reposFail' | 'prsFail', value: boolean): Promise<void> {
  await page.evaluate(
    ({ key, value }) => {
      (window as unknown as Record<string, any>).__E2E_CONTROL__[key] = value;
    },
    { key, value }
  );
}

/** Assert a Tauri command was invoked with the given partial args. */
export async function expectCommandCalled(page: Page, cmd: string, argsMatch: Record<string, unknown>): Promise<void> {
  const found = await page.evaluate(
    ({ cmd, argsMatch }) => {
      const calls = (window as unknown as Record<string, any>).__E2E_CALLS__ ?? [];
      return calls.some((call: { cmd: string; args: Record<string, unknown> }) => {
        if (call.cmd !== cmd) return false;
        return Object.entries(argsMatch).every(([key, value]) => call.args[key] === value);
      });
    },
    { cmd, argsMatch }
  );
  if (!found) {
    throw new Error(`expected Tauri command '${cmd}' with args ${JSON.stringify(argsMatch)} to have been called`);
  }
}