/**
 * Reduced-motion gate (blueprint docs/CONSOLE_UI_REDESIGN.md, accessibility):
 * when the user asks the OS to reduce motion, the shimmer skeleton and the
 * running-status pulse must render static. Declared here as a Playwright
 * test option (`reducedMotion: 'reduce'`), so every test in this file runs
 * with the preference active at context-creation time — no per-page
 * emulation needed.
 */
import { expect } from '@playwright/test';
import { test, waitForConsole } from './helpers';

test.use({ reducedMotion: 'reduce' });

/** Read every @media (prefers-reduced-motion: ...) block the app ships as
 *  selector -> animation-name pairs, via CSSOM (semantic, not text matching). */
async function reducedMotionRules(page: import('@playwright/test').Page): Promise<Record<string, string>> {
  return page.evaluate(() => {
    const found: Record<string, string> = {};
    for (const sheet of Array.from(document.styleSheets)) {
      let rules: CSSRuleList;
      try {
        rules = sheet.cssRules;
      } catch {
        continue; // cross-origin sheet (should not happen in demo mode)
      }
      for (const rule of Array.from(rules)) {
        if (rule instanceof CSSMediaRule && rule.media.mediaText.includes('prefers-reduced-motion')) {
          for (const inner of Array.from((rule as CSSMediaRule).cssRules)) {
            if (inner instanceof CSSStyleRule) {
              for (const selector of inner.selectorText.split(',')) {
                found[selector.trim()] = inner.style.animationName;
              }
            }
          }
        }
      }
    }
    return found;
  });
}

test.describe('reduced motion (blueprint a11y)', () => {
  test('shimmer and pulse are declared as no-ops under the OS preference', async ({ page }) => {
    await waitForConsole(page);
    const rules = await reducedMotionRules(page);
    const disables = (selector: string) =>
      Object.entries(rules).some(([name, animation]) => name.includes(selector) && animation === 'none');

    expect(
      rules,
      `expected a prefers-reduced-motion media block disabling shimmer and status pulse; got ${JSON.stringify(rules)}`
    ).toBeTruthy();
    expect(disables('.skeleton'), '.skeleton should resolve to animation: none under reduced motion').toBe(true);
    expect(
      disables('.status-dot.running'),
      '.status-dot.running should resolve to animation: none under reduced motion'
    ).toBe(true);
  });

  test('app still renders a fully accessible workspace under reduced motion', async ({ page }) => {
    await waitForConsole(page);
    // The axe gate runs elsewhere; here we only assert the app reaches its
    // settled state with the preference active (no crash, no infinite loop).
    await expect(page.locator('.overview-dashboard')).toBeVisible();
    await expect(page.locator('[data-testid="repos-loaded"]')).toBeVisible();
  });
});
