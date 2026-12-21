import { describe, expect, it } from 'vitest';
import type { PrDto } from './api';
import { filterByView, sortByViewRecency } from './savedViews';

function pr(overrides: Partial<PrDto> & { number: number }): PrDto {
  return {
    title: `PR #${overrides.number}`,
    author: 'dev',
    draft: false,
    state: 'OPEN',
    mergedAt: null,
    additions: 1,
    deletions: 1,
    changedFiles: 1,
    mergeable: null,
    labels: [],
    checks: 'unknown',
    createdAt: '2026-01-01T00:00:00Z',
    updatedAt: '2026-01-02T00:00:00Z',
    url: 'https://example.test',
    headRef: 'feature',
    baseRef: 'main',
    ...overrides,
  };
}

describe('filterByView (issue #88)', () => {
  const mixed = [
    pr({ number: 1, checks: 'failure' }), // open, failing -> needs attention
    pr({ number: 2, checks: 'pending' }), // open, pending checks -> needs attention
    pr({ number: 3, checks: 'success' }), // clean open PR -> excluded
    pr({ number: 4, checks: 'failure', state: 'MERGED' }), // merged despite failing checks
    pr({ number: 5, checks: 'failure', state: 'CLOSED' }), // closed despite failing checks
    pr({ number: 6, checks: 'failure', draft: true }), // draft with failing checks
  ];

  it('needs-attention selects only open PRs with failing or pending checks', () => {
    const out = filterByView(mixed, 'needs-attention');
    expect(out.map((p) => p.number).sort()).toEqual([1, 2, 6]);
  });

  it('needs-attention excludes clean open PRs and non-open PRs with bad checks', () => {
    const out = filterByView(mixed, 'needs-attention');
    expect(out.some((p) => p.number === 3)).toBe(false); // success checks
    expect(out.some((p) => p.number === 4)).toBe(false); // merged
    expect(out.some((p) => p.number === 5)).toBe(false); // closed
  });

  it('failing-checks keeps its existing meaning: any PR with failing checks', () => {
    const out = filterByView(mixed, 'failing-checks');
    expect(out.map((p) => p.number).sort()).toEqual([1, 4, 5, 6]);
  });

  it('drafts keeps its existing meaning: only drafts', () => {
    const out = filterByView(mixed, 'drafts');
    expect(out.map((p) => p.number)).toEqual([6]);
  });

  it('recently-updated is a sort preset, not a filter — returns all inputs unchanged', () => {
    const out = filterByView(mixed, 'recently-updated');
    expect(out).toHaveLength(mixed.length);
  });

  it('empty input yields an empty result (empty-state contract)', () => {
    for (const view of ['needs-attention', 'failing-checks', 'drafts', 'recently-updated'] as const) {
      expect(filterByView([], view)).toEqual([]);
    }
  });

  it('views compose with the lifecycle filter: open-then-needs-attention is an intersection', () => {
    // Mirrors +page.svelte's composition order: filterPrs(lifecycle) first,
    // then the saved view narrows further.
    const openOnly = mixed.filter((p) => p.state === 'OPEN');
    const out = filterByView(openOnly, 'needs-attention');
    expect(out.map((p) => p.number).sort()).toEqual([1, 2, 6]);
  });

  it('filtering never mutates the loaded collection (issue #86 purity)', () => {
    const snapshot = mixed.map((p) => p.number);
    filterByView(mixed, 'needs-attention');
    expect(mixed.map((p) => p.number)).toEqual(snapshot);
  });
});

describe('sortByViewRecency (issue #88)', () => {
  it('orders most-recently-updated first', () => {
    const prs = [
      pr({ number: 1, updatedAt: '2026-01-01T00:00:00Z' }),
      pr({ number: 2, updatedAt: '2026-03-01T00:00:00Z' }),
      pr({ number: 3, updatedAt: '2026-02-01T00:00:00Z' }),
    ];
    expect(sortByViewRecency(prs).map((p) => p.number)).toEqual([2, 3, 1]);
  });

  it('breaks updatedAt ties by PR number descending (deterministic)', () => {
    const prs = [
      pr({ number: 10, updatedAt: '2026-02-01T00:00:00Z' }),
      pr({ number: 3, updatedAt: '2026-02-01T00:00:00Z' }),
    ];
    expect(sortByViewRecency(prs).map((p) => p.number)).toEqual([10, 3]);
  });

  it('does not depend on input order (stable for equal keys) and never mutates', () => {
    const a = pr({ number: 1, updatedAt: '2026-01-05T00:00:00Z' });
    const b = pr({ number: 2, updatedAt: '2026-01-05T00:00:00Z' });
    expect(sortByViewRecency([a, b]).map((p) => p.number)).toEqual([2, 1]);
    expect(sortByViewRecency([b, a]).map((p) => p.number)).toEqual([2, 1]);
    expect([a.number, b.number]).toEqual([1, 2]);
  });

  it('empty input yields an empty result', () => {
    expect(sortByViewRecency([])).toEqual([]);
  });
});
