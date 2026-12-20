/**
 * Cursor-pagination and failure-state coverage for the desktop Console
 * (issue #56). A fake `window.__TAURI_INTERNALS__` bridges the webview to a
 * deterministic mock GitHub API, so the real pagination accumulators, Load-more
 * buttons and error/retry paths run in CI without credentials.
 */
import { expect } from '@playwright/test';
import { expectCommandCalled, installMockTauriBridge, setMockControl, test, waitForConsole } from './helpers';

test.describe('Console pagination (mock GitHub API bridge)', () => {
  test('repository list loads and paginates via cursor pages', async ({ page }) => {
    installMockTauriBridge(page);
    await waitForConsole(page);

    // First page: 4 repositories, "more available" advertised.
    await expect(page.locator('[data-testid="repos-loaded"]')).toHaveText('4 loaded — more available');
    await expectCommandCalled(page, 'list_repos', {});

    const loadMore = page.getByRole('button', { name: 'Load more repositories' });
    await loadMore.click();

    // Second cursor page appended; the counter reflects both pages.
    await expect(page.locator('[data-testid="repos-loaded"]')).toHaveText('6 loaded');
    await expectCommandCalled(page, 'list_repos', { after: 'mock-cursor-repos-1' });
    await expect(page.locator('.repo-list .repo').filter({ hasText: 'e2e/fifth-repo' })).toBeVisible();
    // Exhausted: the Load more button is gone.
    await expect(loadMore).toHaveCount(0);
  });

  test('selecting a repository loads PRs and paginates them', async ({ page }) => {
    installMockTauriBridge(page);
    await waitForConsole(page);

    // Init auto-selects the first repository (e2e/demo-repo), whose first PR
    // page carries three items and a next cursor.
    await expect(page.locator('[data-testid="prs-loaded"]')).toHaveText('3 loaded — more available');
    await expect(page.locator('.pr-list .pr').filter({ hasText: '#7' })).toBeVisible();

    await page.getByRole('button', { name: 'Load more pull requests' }).click();
    await expectCommandCalled(page, 'list_prs', { after: 'mock-cursor-prs-1' });
    await expect(page.locator('.pr-list .pr').filter({ hasText: '#10' })).toBeVisible();
    // Cursor exhausted: the load-more affordance disappears.
    await expect(page.getByRole('button', { name: /Load more pull requests|Loading…/ })).toHaveCount(0);
    await expect(page.locator('.pr-list .pr').filter({ hasText: '#11' })).toBeVisible();
  });

  test('PR sort control reorders by changed files', async ({ page }) => {
    installMockTauriBridge(page);
    await waitForConsole(page);

    // Default "recently updated" desc puts #7 (updated 1h ago) first.
    await expect(page.locator('.pr-list .pr').first()).toContainText('#7');

    // Sorting by files (desc) must put #8 (50 files) ahead of #7 (2 files).
    const sort = page.locator('section.prs select').nth(1);
    await sort.selectOption('files');
    await expect(page.locator('.pr-list .pr').first()).toContainText('#8 Older update, most files');
  });

  test('repository load failure shows an error banner; retry recovers', async ({ page }) => {
    installMockTauriBridge(page, { failRepos: true });
    await page.goto('/');

    const banner = page.locator('.banner.error');
    await expect(banner).toBeVisible({ timeout: 15_000 });
    await expect(banner).toContainText('rate limit');

    // Heal the mock API, then use the banner's Retry affordance.
    await setMockControl(page, 'reposFail', false);
    await banner.getByRole('button', { name: 'Retry' }).click();
    await expect(page.locator('[data-testid="repos-loaded"]')).toHaveText('4 loaded — more available', { timeout: 15_000 });
    await expect(banner).toHaveCount(0);
  });

  test('PR load failure shows a panel error; retry recovers', async ({ page }) => {
    installMockTauriBridge(page, { failPrs: true });
    await waitForConsole(page);

    const banner = page.locator('section.prs .banner.error');
    await expect(banner).toBeVisible({ timeout: 15_000 });
    await expect(banner).toContainText('unavailable');

    await setMockControl(page, 'prsFail', false);
    await banner.getByRole('button', { name: 'Retry' }).click();
    await expect(page.locator('.pr-list .pr').filter({ hasText: '#7' })).toBeVisible({ timeout: 15_000 });
    await expect(banner).toHaveCount(0);
  });
});