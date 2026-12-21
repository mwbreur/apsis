import { expect } from '@playwright/test';
import { test, waitForConsole, installMockTauriBridge } from './helpers';

// Issue #68: governance UI must not imply enforcement that has not happened.
// Profiles are in-session drafts; the trusted resolver is the authoritative path.

async function openPolicyProfiles(page: import('@playwright/test').Page) {
  await waitForConsole(page);
  await page.locator('.topnav-item', { hasText: 'Policy Profiles' }).click();
  await expect(page.locator('.policy-profiles')).toBeVisible();
}

test('profiles are authored in-session and labeled as local drafts', async ({ page }) => {
  await openPolicyProfiles(page);
  // The drafting UI must say what it is — no implicit "enforced" framing.
  await expect(page.locator('.policy-profiles .muted.small').first()).toContainText('Local drafts only');
  await expect(page.locator('.profile-card')).toHaveCount(0);
  await page.locator('button', { hasText: 'Create Profile' }).click();
  await expect(page.locator('.profile-card')).toHaveCount(1);
});

test('empty source specs produce an inline error without calling the engine', async ({ page }) => {
  installMockTauriBridge(page);
  await openPolicyProfiles(page);
  await page.locator('button', { hasText: 'Resolve trusted policy' }).click();
  await expect(page.getByText('Add at least one source spec')).toBeVisible();
  const calls = await page.evaluate(() => (window as any).__E2E_CALLS__.map((c: any) => c.cmd ?? c));
  expect(calls).not.toContain('resolve_trusted_policy');
});

test('resolved trusted policy renders from the engine result', async ({ page }) => {
  installMockTauriBridge(page);
  await openPolicyProfiles(page);
  await page.locator('input[placeholder*="organization="]').fill('organization=acme/widget:policies/org.yaml@main');
  await page.locator('button', { hasText: 'Resolve trusted policy' }).click();
  const report = page.locator('.drift-report').first();
  await expect(report).toContainText('version 2026.12');
  await expect(report).toContainText('constraints applied: yes');
});

test('drift check output is explicitly labeled synthetic', async ({ page }) => {
  await openPolicyProfiles(page);
  await page.locator('button', { hasText: 'Create Profile' }).click();
  await page.locator('button', { hasText: 'Check Drift' }).first().click();
  const report = page.locator('.drift-report').last();
  await expect(report).toContainText('Synthetic check');
  await expect(report).toContainText('not engine-verified governance results');
});
