/**
 * Scroll-cap gate: the workspace must cap to the viewport so a long repository
 * list scrolls inside its own pane instead of stretching the window and
 * dragging the top bar off-screen. Regression test for `.shell` using
 * min-height (never caps) instead of a definite height — content then forced
 * the whole page taller than the viewport. Uses the mock Tauri bridge so the
 * repo/PR counts are deterministic (6 repositories across two pages).
 */
import { expect } from '@playwright/test';
import { installMockTauriBridge, test, waitForConsole } from './helpers';

/** Seed the persisted pane widths so fixture chrome cannot collapse the
 *  list pane at short heights (280px default wraps controls into many rows). */
function seedWideReposPane(page: import('@playwright/test').Page): void {
  page.addInitScript(() => {
    localStorage.setItem('apsis-pane-widths', JSON.stringify({ repos: 460, detail: 400 }));
  });
}

// Short-but-workable window: the six fixture repositories cannot fit without
// internal scrolling, which is exactly the regression this guards.
test.use({ viewport: { width: 960, height: 560 } });

test.describe('workspace layout (short viewport)', () => {
  test('the window itself never scrolls — panes cap to the viewport', async ({ page }) => {
    seedWideReposPane(page);
    installMockTauriBridge(page);
    await waitForConsole(page);

    // The regression: .shell min-height let tall content stretch the page,
    // so documentElement grew past the viewport and the top bar scrolled away.
    const overflow = await page.evaluate(() => ({
      docHeight: document.documentElement.scrollHeight,
      winHeight: window.innerHeight,
    }));
    expect(overflow.docHeight).toBeLessThanOrEqual(overflow.winHeight + 2);

    // Even an explicit scroll attempt must not move the window.
    await page.evaluate(() => window.scrollTo(0, 99_999));
    expect(await page.evaluate(() => window.scrollY)).toBe(0);
  });

  test('the repository list scrolls inside its own pane', async ({ page }) => {
    seedWideReposPane(page);
    installMockTauriBridge(page);
    await waitForConsole(page);

    // Load the full fixture set (4 + 2) so the list is guaranteed taller
    // than the pane at this viewport height.
    const loadMore = page.getByRole('button', { name: 'Load more repositories' });
    if (await loadMore.isVisible()) await loadMore.click();
    await expect(page.locator('[data-testid="repos-loaded"]')).toHaveText('6 loaded');

    const scroll = page.locator('.repo-scroll');
    await expect(scroll).toBeVisible();
    const overflowY = await scroll.evaluate((el) => getComputedStyle(el).overflowY);
    expect(overflowY).toBe('auto');

    // The pane must actually overflow (i.e. be scrollable), not clip or
    // stretch the page: content taller than the box, box shorter than page.
    const metrics = await scroll.evaluate((el) => ({
      client: el.clientHeight,
      scroll: el.scrollHeight,
      docHeight: document.documentElement.scrollHeight,
      winHeight: window.innerHeight,
    }));
    expect(metrics.scroll).toBeGreaterThan(metrics.client);
    expect(metrics.docHeight).toBeLessThanOrEqual(metrics.winHeight + 2);

    // Scrolling the pane reveals more of the list without moving the window.
    await scroll.evaluate((el) => { el.scrollTop = 99_999; });
    const moved = await scroll.evaluate((el) => ({ top: el.scrollTop, winY: window.scrollY }));
    expect(moved.top).toBeGreaterThan(0);
    expect(moved.winY).toBe(0);
  });
});