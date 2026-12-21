import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';

/**
 * Regression contract for issue #86: the PR lifecycle filter (Open/Closed/
 * Merged/Draft) must stay a pure client-side transform of the already-loaded
 * repo collection. The pre-fix setPrFilter called a no-op stub loadPrs() that
 * pinned app.prsLoading true on every filter change, so the list showed
 * skeleton rows forever outside demo mode. These assertions read the actual
 * component source so a reintroduced loader call fails the test immediately.
 */

const source = readFileSync(resolve('src/routes/+page.svelte'), 'utf8');

/** Extract a top-level `function name(...) { ... }` body from the component
 * by string slicing (the component's functions close at exactly two-space
 * indentation, so the first such line after the signature ends the body). */
function bodyOf(fn: string): string {
  const marker = `function ${fn}(`;
  const start = source.indexOf(marker);
  expect(start, `${marker} not found in +page.svelte`).toBeGreaterThan(-1);
  const end = source.indexOf('\n  }\n', start);
  expect(end, `closing line for ${fn} not found`).toBeGreaterThan(start);
  const body = source.slice(start, end + '\n  }\n'.length);
  // Strip comments: the contract is about code, not the prose explaining it.
  return body.replace(/\/\/.*$/gm, '').replace(/\/\*[\s\S]*?\*\//g, '');
}

describe('setPrFilter lifecycle filter (issue #86)', () => {
  it('does not call any loader (the dead-end stub is gone for good)', () => {
    const body = bodyOf('setPrFilter');
    expect(body).not.toMatch(/loadPrs|loadMore|refresh/i);
  });

  it('does not touch loading or error state (filtering is instant and local)', () => {
    const body = bodyOf('setPrFilter');
    expect(body).not.toMatch(/prsLoading|prsError|busy|\$state\./);
  });

  it('the removed no-op loader definition is not reintroduced', () => {
    expect(source).not.toMatch(/async function loadPrs/);
  });
});
