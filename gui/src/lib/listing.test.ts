import { describe, expect, it } from 'vitest';
import type { PrDto, RepoDto } from './api';
import {
  comparePrs,
  compareRepos,
  filterPrs,
  prStateOf,
  sortPrs,
  sortRepos,
  type PrSortKey,
  type RepoSortKey,
} from './listing';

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

function repo(overrides: Partial<RepoDto> & { nameWithOwner: string }): RepoDto {
  return {
    name: overrides.nameWithOwner.split('/')[1] ?? overrides.nameWithOwner,
    private: false,
    stars: 0,
    updatedAt: '2026-01-01T00:00:00Z',
    defaultBranch: 'main',
    description: null,
    ...overrides,
  };
}

const SAMPLE: PrDto[] = [
  pr({ number: 1, state: 'OPEN', mergeable: true }), // mergeable but NOT merged (issue #46 regression)
  pr({ number: 2, state: 'CLOSED', mergeable: false }),
  pr({ number: 3, state: 'MERGED', mergedAt: '2026-02-01T00:00:00Z', mergeable: null }),
  pr({ number: 4, state: 'OPEN', draft: true }),
];

describe('prStateOf', () => {
  it('never reports a mergeable open PR as merged', () => {
    expect(prStateOf(pr({ number: 1, state: 'OPEN', mergeable: true }))).toBe('OPEN');
  });

  it('treats mergedAt as merged evidence even with a missing state', () => {
    const legacy = { ...pr({ number: 9 }), state: undefined as unknown as PrDto['state'] };
    expect(prStateOf({ ...legacy, mergedAt: '2026-02-01T00:00:00Z' })).toBe('MERGED');
  });

  it('maps closed and open states directly', () => {
    expect(prStateOf(pr({ number: 2, state: 'CLOSED' }))).toBe('CLOSED');
    expect(prStateOf(pr({ number: 4, state: 'OPEN' }))).toBe('OPEN');
  });
});

describe('filterPrs', () => {
  it('open returns only OPEN PRs (drafts included, like GitHub)', () => {
    expect(filterPrs(SAMPLE, 'open').map((p) => p.number)).toEqual([1, 4]);
  });

  it('closed returns only CLOSED PRs — never inferred from mergeable', () => {
    const result = filterPrs(SAMPLE, 'closed');
    expect(result.map((p) => p.number)).toEqual([2]);
    // The old bug: closed was pr.mergeable === null, which would also match
    // the mergeable-but-open PR #1... and merged was mergeable === true.
    expect(result.some((p) => p.mergeable === null && p.state !== 'CLOSED')).toBe(false);
  });

  it('merged returns only MERGED PRs — a mergeable open PR is never shown as merged', () => {
    const result = filterPrs(SAMPLE, 'merged');
    expect(result.map((p) => p.number)).toEqual([3]);
    expect(result.some((p) => p.state === 'OPEN')).toBe(false);
  });

  it('closed filter does not include PRs with unknown mergeability', () => {
    const unknownMergeable = pr({ number: 5, state: 'OPEN', mergeable: null });
    expect(filterPrs([unknownMergeable], 'closed')).toHaveLength(0);
    expect(filterPrs([unknownMergeable], 'merged')).toHaveLength(0);
    expect(filterPrs([unknownMergeable], 'open')).toHaveLength(1);
  });

  it('draft uses the isDraft flag on open PRs only', () => {
    const mergedDraft = pr({ number: 6, state: 'MERGED', draft: true, mergedAt: '2026-02-01T00:00:00Z' });
    expect(filterPrs([...SAMPLE, mergedDraft], 'draft').map((p) => p.number)).toEqual([4]);
  });
});

describe('sortPrs', () => {
  const dated = [
    pr({ number: 10, createdAt: '2026-03-01T00:00:00Z' }),
    pr({ number: 11, createdAt: '2026-01-01T00:00:00Z' }),
    pr({ number: 12, createdAt: '2026-02-01T00:00:00Z' }),
  ];

  it('oldest-first is ascending createdAt and newest-first is its exact opposite', () => {
    const oldest = sortPrs(dated, 'oldest', 'desc').map((p) => p.number);
    const newest = sortPrs(dated, 'newest', 'asc').map((p) => p.number);
    expect(oldest).toEqual([11, 12, 10]);
    expect(newest).toEqual([...oldest].reverse());
    // Direction toggles must not break the opposite-order guarantee.
    expect(sortPrs(dated, 'oldest', 'asc').map((p) => p.number)).toEqual(oldest);
    expect(sortPrs(dated, 'newest', 'desc').map((p) => p.number)).toEqual(newest);
  });

  it('equal createdAt falls back to a deterministic number tie-break, reversed between the two keys', () => {
    const tied = [
      pr({ number: 20, createdAt: '2026-01-01T00:00:00Z' }),
      pr({ number: 19, createdAt: '2026-01-01T00:00:00Z' }),
      pr({ number: 21, createdAt: '2026-01-01T00:00:00Z' }),
    ];
    expect(sortPrs(tied, 'oldest', 'desc').map((p) => p.number)).toEqual([21, 20, 19]);
    expect(sortPrs(tied, 'newest', 'desc').map((p) => p.number)).toEqual([19, 20, 21]);
  });

  it('updated honours the direction toggle on updatedAt', () => {
    const items = [
      pr({ number: 1, updatedAt: '2026-01-01T00:00:00Z' }),
      pr({ number: 2, updatedAt: '2026-01-05T00:00:00Z' }),
      pr({ number: 3, updatedAt: '2026-01-03T00:00:00Z' }),
    ];
    expect(sortPrs(items, 'updated', 'desc').map((p) => p.number)).toEqual([2, 3, 1]);
    expect(sortPrs(items, 'updated', 'asc').map((p) => p.number)).toEqual([1, 3, 2]);
  });

  it('checks ranks failures before pending before success', () => {
    const items = [
      pr({ number: 1, checks: 'success' }),
      pr({ number: 2, checks: 'failure' }),
      pr({ number: 3, checks: 'pending' }),
    ];
    expect(sortPrs(items, 'checks', 'asc').map((p) => p.number)).toEqual([2, 3, 1]);
    expect(sortPrs(items, 'checks', 'desc').map((p) => p.number)).toEqual([1, 3, 2]);
  });

  it('files sorts by changedFiles numerically in both directions', () => {
    const items = [
      pr({ number: 1, changedFiles: 5 }),
      pr({ number: 2, changedFiles: 1 }),
      pr({ number: 3, changedFiles: 9 }),
    ];
    expect(sortPrs(items, 'files', 'asc').map((p) => p.number)).toEqual([2, 1, 3]);
    expect(sortPrs(items, 'files', 'desc').map((p) => p.number)).toEqual([3, 1, 2]);
  });

  it('missing timestamps sort as zero without throwing', () => {
    const items = [pr({ number: 1, createdAt: '' }), pr({ number: 2, createdAt: '2026-01-01T00:00:00Z' })];
    expect(sortPrs(items, 'oldest', 'desc').map((p) => p.number)).toEqual([1, 2]);
  });

  it('does not mutate the input array', () => {
    const input = [...dated];
    sortPrs(input, 'oldest', 'desc');
    expect(input.map((p) => p.number)).toEqual([10, 11, 12]);
  });
});

describe('repository sorting', () => {
  const repos = [
    repo({ nameWithOwner: 'a/one', stars: 5, updatedAt: '2026-01-01T00:00:00Z' }),
    repo({ nameWithOwner: 'b/two', stars: 50, updatedAt: '2026-03-01T00:00:00Z' }),
    repo({ nameWithOwner: 'c/three', stars: 5, updatedAt: '2026-02-01T00:00:00Z' }),
  ];

  it('every offered key maps to a real RepoDto field (no checks/files fallbacks)', () => {
    const keys: RepoSortKey[] = ['updated', 'oldest', 'stars', 'name'];
    for (const key of keys) {
      const sorted = sortRepos(repos, key, 'desc');
      expect(sorted).toHaveLength(3);
    }
  });

  it('oldest is fixed ascending updatedAt regardless of direction', () => {
    expect(sortRepos(repos, 'oldest', 'desc').map((r) => r.nameWithOwner)).toEqual([
      'a/one',
      'c/three',
      'b/two',
    ]);
    expect(sortRepos(repos, 'oldest', 'asc').map((r) => r.nameWithOwner)).toEqual([
      'a/one',
      'c/three',
      'b/two',
    ]);
  });

  it('updated desc puts the most recently updated first', () => {
    expect(sortRepos(repos, 'updated', 'desc').map((r) => r.nameWithOwner)).toEqual([
      'b/two',
      'c/three',
      'a/one',
    ]);
  });

  it('stars sorts numerically and ties fall back to name', () => {
    expect(sortRepos(repos, 'stars', 'desc').map((r) => r.nameWithOwner)).toEqual([
      'b/two',
      'a/one',
      'c/three',
    ]);
  });

  it('name sorts alphabetically and reversed for desc', () => {
    expect(sortRepos(repos, 'name', 'asc').map((r) => r.nameWithOwner)).toEqual([
      'a/one',
      'b/two',
      'c/three',
    ]);
    expect(sortRepos(repos, 'name', 'desc').map((r) => r.nameWithOwner)).toEqual([
      'c/three',
      'b/two',
      'a/one',
    ]);
  });

  it('repo sorting is independent from PR sorting (separate comparators and tie-breakers)', () => {
    // Equal timestamps: PRs tie-break by number descending, repositories by
    // name ascending — separate state and separate comparators (issue #46).
    const p1 = pr({ number: 5, updatedAt: '2026-01-01T00:00:00Z' });
    const p2 = pr({ number: 3, updatedAt: '2026-01-01T00:00:00Z' });
    expect(comparePrs(p1, p2, 'updated', 'desc')).toBeLessThan(0); // #5 before #3

    const r1 = repo({ nameWithOwner: 'z/zzz', updatedAt: '2026-01-01T00:00:00Z' });
    const r2 = repo({ nameWithOwner: 'a/aaa', updatedAt: '2026-01-01T00:00:00Z' });
    expect(compareRepos(r2, r1, 'updated', 'desc')).toBeLessThan(0); // a/aaa before z/zzz
  });
});