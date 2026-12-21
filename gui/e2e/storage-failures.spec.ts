import { expect } from '@playwright/test';
import { test, waitForConsole } from './helpers';

// Issue #72: restricted webviews, privacy modes and quota/security failures
// make localStorage throw. Storage must degrade persistence, never usability.

test('console startup succeeds when storage reads throw', async ({ page }) => {
  await page.addInitScript(() => {
    try { Object.defineProperty(window, 'localStorage', { value: undefined, configurable: false }); } catch { /* already blocked */ }
  });
  await page.goto('/');
  // Boot completes despite the dead storage layer (repos-loaded proves it).
  await page.locator('[data-testid="repos-loaded"]').waitFor({ state: 'visible', timeout: 15_000 });
  await expect(page.locator('.error-view, .fatal').first()).toHaveCount(0);
});

test('view selection works in-session and survives corruption when writes throw', async ({ page }) => {
  // Seed a corrupt value before app scripts run; subsequent writes will throw.
  await page.addInitScript(() => {
    try { localStorage.setItem('apsis-saved-views', 'not-a-real-view'); } catch { /* ignore */ }
    const origSet = Storage.prototype.setItem;
    Storage.prototype.setItem = function (key: string, value: string) {
      if (key === 'apsis-saved-views') throw new Error('storage blocked');
      return origSet.call(this, key, value);
    };
  });
  await waitForConsole(page);
  const viewSelect = page.locator('[data-testid="view-select"]');
  // Corrupt values are rejected and fall back to '' ("All views"): with storage
  // writes throwing, showing everything is the safe default — a view that
  // silently filtered (the old needs-attention default) would hide PRs.
  await expect(viewSelect).toHaveValue('');
  await viewSelect.selectOption('drafts');
  await expect(viewSelect).toHaveValue('drafts'); // in-session selection sticks despite write failure
  await expect(page.locator('.banner.error')).toHaveCount(0);
});

test('normal persistence still restores a valid saved view', async ({ page }) => {
  await page.addInitScript(() => {
    try { localStorage.setItem('apsis-saved-views', 'failing-checks'); } catch { /* ignore */ }
  });
  await waitForConsole(page);
  const viewSelect = page.locator('[data-testid="view-select"]');
  await expect(viewSelect).toHaveValue('failing-checks'); // valid stored value honored
});
