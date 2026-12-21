/**
 * End-to-end user flows for the desktop Console against the built static
 * frontend (issue #56). These run in demo mode: outside Tauri the app signs in
 * as `demo` with deterministic synthetic fixtures, so no GitHub credentials or
 * network access are needed — the core workflows run in CI.
 *
 * Selectors rely on existing markup and the shipped `data-testid` attributes;
 * gui/src is intentionally not modified for this suite.
 */
import { expect } from '@playwright/test';
import { seedCorruptReviewHistory, seedReviewHistory, test, waitForConsole } from './helpers';

const DEMO_REPOS = ['mwbreur/apsis', 'mwbreur/ValkyrieSSH', 'mwbreur/omnyssh'] as const;

test.describe('Console workflows (demo mode)', () => {
  test('repository list loads the demo fixtures', async ({ page }) => {
    await waitForConsole(page);

    const repos = page.locator('.repo-list .repo');
    await expect(repos).toHaveCount(3);
    for (const name of DEMO_REPOS) {
      await expect(repos.filter({ hasText: name }).first()).toBeVisible();
    }
    // Demo fixtures are a single page: the loaded counter is honest and there
    // is no "load more" affordance.
    await expect(page.locator('[data-testid="repos-loaded"]')).toHaveText('3 loaded');
    await expect(page.getByRole('button', { name: 'Load more repositories' })).toHaveCount(0);
  });

  test('repository visibility filter narrows the list', async ({ page }) => {
    await waitForConsole(page);

    const visibility = page.locator('aside.repos select').first();
    await visibility.selectOption('private');
    // All demo repositories are public: the empty state must be shown.
    await expect(page.getByText('No repositories match that filter.')).toBeVisible();

    await visibility.selectOption('public');
    await expect(page.locator('.repo-list .repo')).toHaveCount(3);
  });

  test('repository sort control reorders by stars', async ({ page }) => {
    await waitForConsole(page);

    const sort = page.locator('aside.repos select').nth(1);
    await sort.selectOption('stars');
    // ValkyrieSSH carries the most stars (340) in the demo fixtures.
    await expect(page.locator('.repo-list .repo').first().locator('.repo-name')).toHaveText('mwbreur/ValkyrieSSH');
  });

  test('debounced repository search filters loaded repositories', async ({ page }) => {
    await waitForConsole(page);

    // The query is debounced (~250ms, issue #47); wait past the debounce.
    await page.locator('aside.repos input.search').fill('valkyr');
    await expect(page.locator('.repo-list .repo')).toHaveCount(1, { timeout: 5_000 });
    await expect(page.locator('.repo-list .repo').first().locator('.repo-name')).toHaveText('mwbreur/ValkyrieSSH');
  });

  test('selecting a repository loads its pull requests', async ({ page }) => {
    await waitForConsole(page);

    // Demo init auto-selects mwbreur/apsis; verify its PRs are listed first.
    await expect(page.locator('.pr-list .pr').filter({ hasText: '#42' })).toBeVisible();

    await page.locator('.repo-list .repo').filter({ hasText: 'mwbreur/ValkyrieSSH' }).click();
    await expect(page.locator('section.prs')).toContainText('mwbreur/ValkyrieSSH');
    await expect(page.locator('.pr-list .pr').filter({ hasText: '#118 Split-pane terminal resize handling' })).toBeVisible();
    await expect(page.locator('.pr-list .pr').filter({ hasText: '#117 Fix container logs' })).toBeVisible();
  });

  test('pull request filters show lifecycle states', async ({ page }) => {
    await waitForConsole(page);

    const stateFilter = page.locator('section.prs select').first();

    await stateFilter.selectOption('closed');
    await expect(page.locator('.pr-list .pr')).toHaveCount(1);
    await expect(page.locator('.pr-list .pr').first()).toContainText('#40');

    await stateFilter.selectOption('merged');
    await expect(page.locator('.pr-list .pr')).toHaveCount(1);
    await expect(page.locator('.pr-list .pr').first()).toContainText('#39');

    await stateFilter.selectOption('draft');
    await expect(page.locator('.pr-list .pr')).toHaveCount(1);
    await expect(page.locator('.pr-list .pr').first()).toContainText('#41');
    await expect(page.locator('.pr-list .pr').first().locator('.badge.draft')).toHaveText('draft');

    // Open includes drafts (GitHub semantics, issue #46).
    await stateFilter.selectOption('open');
    await expect(page.locator('.pr-list .pr')).toHaveCount(2);
    await expect(page.locator('.pr-list .pr').filter({ hasText: '#42' })).toBeVisible();
    await expect(page.locator('.pr-list .pr').filter({ hasText: '#41' })).toBeVisible();
  });

  test('review history persists across reload (localStorage)', async ({ page }) => {
    seedReviewHistory(page, [
      {
        id: 'e2e-history-1',
        timestamp: Date.now() - 3_600_000,
        action: 'approve',
        prNumber: 42,
        repo: 'mwbreur/apsis',
        user: 'demo',
        details: 'LGTM — checks green'
      },
      {
        id: 'e2e-history-2',
        timestamp: Date.now() - 7_200_000,
        action: 'request-change',
        prNumber: 41,
        repo: 'mwbreur/ValkyrieSSH',
        user: 'reviewer',
        details: 'Please fix the resize handling'
      }
    ]);

    await waitForConsole(page);

    // The persisted entries reconcile with the Overview dashboard (issue #48).
    await expect(page.locator('.overview-card.review-volume')).toContainText('2 recorded events');

    await page.locator('.topnav-item', { hasText: 'Review History' }).click();
    const rows = page.locator('.history-row');
    await expect(rows).toHaveCount(2);
    await expect(rows.filter({ hasText: 'mwbreur/apsis' })).toContainText('#42');
    await expect(rows.filter({ hasText: 'mwbreur/ValkyrieSSH' })).toContainText('request-change');

    // Reload: state is gone from memory, so the rows must come back from
    // localStorage — this is the persistence guarantee.
    await page.reload();
    await page.locator('[data-testid="repos-loaded"]').waitFor({ state: 'visible', timeout: 15_000 });
    await page.locator('.topnav-item', { hasText: 'Review History' }).click();
    await expect(page.locator('.history-row')).toHaveCount(2);
    await expect(page.locator('.history-row').filter({ hasText: '#42' })).toBeVisible();
  });

  test('corrupted review history recovers to the empty state', async ({ page }) => {
    seedCorruptReviewHistory(page);
    await waitForConsole(page);

    await page.locator('.topnav-item', { hasText: 'Review History' }).click();
    await expect(page.getByText('No review history yet.')).toBeVisible();
    // No crash banner: validation recovers silently (issue #48).
    await expect(page.locator('.banner.error')).toHaveCount(0);
  });

  test('settings screen renders and closes', async ({ page }) => {
    await waitForConsole(page);

    await page.locator('.account').getByRole('button', { name: 'Settings' }).click();
    const dialog = page.locator('[role="dialog"][aria-label="Settings"]');
    await expect(dialog).toBeVisible();
    await expect(dialog).toContainText('GitHub access');
    await expect(dialog.getByLabel('Server URL')).toBeVisible();
    await expect(dialog.getByLabel('Provider')).toBeVisible();
    await expect(dialog.getByRole('button', { name: 'Save settings' })).toBeVisible();

    await dialog.getByRole('button', { name: 'Close settings' }).click();
    await expect(dialog).toBeHidden();
  });

  test('navigation switches between console screens', async ({ page }) => {
    await waitForConsole(page);

    await page.locator('.topnav-item', { hasText: 'Policy Profiles' }).click();
    await expect(page.locator('section.policy-profiles')).toBeVisible();
    await expect(page.getByText('No policy profiles defined.')).toBeVisible();

    await page.locator('.topnav-item', { hasText: 'Overview' }).click();
    await expect(page.locator('.overview-dashboard')).toBeVisible();
  });
});