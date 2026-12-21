/**
 * Accessibility gate (issue #56): axe-core scans of the rendered Console with
 * ZERO violations allowed. Runs against the built static frontend in demo mode,
 * covering the signed-in workspace, the settings dialog and the review-history
 * screen — the states real users land in. Skips cleanly (with a marker) when
 * Chromium binaries are not installed; CI installs them before running.
 */
import AxeBuilder from '@axe-core/playwright';
import { expect } from '@playwright/test';
import { seedReviewHistory, test, waitForConsole } from './helpers';

/** Run axe and fail with a readable report when any violation is found. */
async function expectNoAxeViolations(page: import('@playwright/test').Page, context: string): Promise<void> {
  const results = await new AxeBuilder({ page }).analyze();
  const report = results.violations.map(
    (violation) =>
      `${violation.id} (${violation.impact}): ${violation.help}\n` +
      violation.nodes.map((node) => `  - ${node.target.join(', ')}: ${node.failureSummary}`).join('\n')
  );
  expect(report, `axe-core violations in ${context}:\n${report.join('\n\n') || '(none)'}`).toEqual([]);
}

test.describe('Accessibility gate (axe-core, zero violations)', () => {
  test('signed-in workspace has no accessibility violations', async ({ page }) => {
    await waitForConsole(page);
    // Let lists and the overview dashboard settle before scanning.
    await expect(page.locator('.overview-dashboard')).toBeVisible();
    await expectNoAxeViolations(page, 'workspace (repositories + pull requests + overview)');
  });

  test('settings dialog has no accessibility violations', async ({ page }) => {
    await waitForConsole(page);
    await page.locator('.account').getByRole('button', { name: 'Settings' }).click();
    await expect(page.locator('[role="dialog"][aria-label="Settings"]')).toBeVisible();
    await expectNoAxeViolations(page, 'settings dialog');
  });

  test('review history screen has no accessibility violations', async ({ page }) => {
    seedReviewHistory(page, [
      {
        id: 'a11y-history-1',
        timestamp: Date.now() - 3_600_000,
        action: 'approve',
        prNumber: 42,
        repo: 'mwbreur/apsis',
        user: 'demo',
        details: 'LGTM'
      }
    ]);
    await waitForConsole(page);
    await page.locator('.topnav-item', { hasText: 'Review History' }).click();
    await expect(page.locator('.history-row')).toHaveCount(1);
    await expectNoAxeViolations(page, 'review history screen');
  });

  test('PR list with a selected detail pane has no accessibility violations', async ({ page }) => {
    await waitForConsole(page);
    // Open the detail pane (dry-run/settings-heavy area) via PR selection.
    await page.locator('.pr-list .pr').first().click();
    await expect(page.locator('aside.detail')).toBeVisible({ timeout: 15_000 });
    // Wait for the detail content (not the skeleton) before scanning.
    await expect(page.locator('aside.detail .detail-head h2')).toBeVisible({ timeout: 15_000 });
    await expectNoAxeViolations(page, 'workspace with PR detail pane');
  });
});