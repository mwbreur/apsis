// Pure filter/sort logic for the console lists (issue #46).
//
// Kept free of Svelte/Tauri so it can be unit-tested under plain vitest and
// reused by +page.svelte. Two hard-won rules live here:
//
// 1. `mergeable` means clean-mergeability, NOT lifecycle. A mergeable OPEN PR
//    is open, never "merged". Only `state === 'MERGED'` (or a non-null
//    `mergedAt`) says a PR was merged.
// 2. Every sort key must be backed by a real field on the DTO. Repository
//    sorting therefore offers updated/oldest/stars/name only — repositories
//    have no check state and no changed-file count.

import type { PrDto, PrState, RepoDto } from './api';

export type PrFilter = 'open' | 'closed' | 'merged' | 'draft';
export type SortDir = 'asc' | 'desc';

/** Pull-request sort keys. `oldest`/`newest` are exact opposites on createdAt;
 * `updated`, `checks` and `files` honour the direction toggle. */
export type PrSortKey = 'updated' | 'oldest' | 'newest' | 'checks' | 'files';

/** Repository sort keys — only fields RepoDto actually carries. */
export type RepoSortKey = 'updated' | 'oldest' | 'stars' | 'name';

/** Normalised lifecycle state. `mergedAt` is treated as authoritative merged
 * evidence even if the state field is missing or stale. */
export function prStateOf(pr: PrDto): PrState {
  if (pr.state === 'MERGED' || pr.mergedAt !== null && pr.mergedAt !== undefined) {
    return 'MERGED';
  }
  if (pr.state === 'CLOSED') return 'CLOSED';
  return 'OPEN';
}

export function filterPrs(prs: PrDto[], filter: PrFilter): PrDto[] {
  switch (filter) {
    case 'open':
      // Open includes drafts, matching GitHub's own semantics; the `draft`
      // filter narrows to drafts only.
      return prs.filter((pr) => prStateOf(pr) === 'OPEN');
    case 'closed':
      return prs.filter((pr) => prStateOf(pr) === 'CLOSED');
    case 'merged':
      return prs.filter((pr) => prStateOf(pr) === 'MERGED');
    case 'draft':
      // Draft is an isDraft flag on open PRs — never inferred from mergeable.
      return prs.filter((pr) => pr.draft && prStateOf(pr) === 'OPEN');
  }
}

function time(value: string | null | undefined): number {
  const parsed = value ? new Date(value).getTime() : NaN;
  return Number.isFinite(parsed) ? parsed : 0;
}

/** Check-state severity rank for sorting: worst first in ascending order. */
const CHECK_RANK: Record<string, number> = {
  failure: 0,
  pending: 1,
  expected: 2,
  success: 3,
  neutral: 4,
  skipped: 5,
  unknown: 6,
};

function checkRank(pr: PrDto): number {
  return CHECK_RANK[pr.checks ?? 'unknown'] ?? CHECK_RANK.unknown;
}

/** Deterministic tie-breaker on PR number so equal keys never reorder between
 * runs (and so oldest/newest stay exact opposites). */
function byNumberDesc(a: PrDto, b: PrDto): number {
  return b.number - a.number;
}

export function comparePrs(a: PrDto, b: PrDto, key: PrSortKey, dir: SortDir): number {
  switch (key) {
    case 'oldest':
      // Fixed ascending createdAt, descending number tie-break.
      return time(a.createdAt) - time(b.createdAt) || byNumberDesc(a, b);
    case 'newest':
      // Exact opposite of `oldest`: descending createdAt, ascending number.
      return -(time(a.createdAt) - time(b.createdAt)) || a.number - b.number;
    case 'updated': {
      const primary = time(a.updatedAt) - time(b.updatedAt);
      const signed = dir === 'desc' ? -primary : primary;
      return signed || (dir === 'desc' ? byNumberDesc(a, b) : a.number - b.number);
    }
    case 'checks': {
      const primary = checkRank(a) - checkRank(b);
      const signed = dir === 'desc' ? -primary : primary;
      return signed || (dir === 'desc' ? byNumberDesc(a, b) : a.number - b.number);
    }
    case 'files': {
      const primary = (a.changedFiles ?? 0) - (b.changedFiles ?? 0);
      const signed = dir === 'desc' ? -primary : primary;
      return signed || (dir === 'desc' ? byNumberDesc(a, b) : a.number - b.number);
    }
  }
}

/** Stable sort: returns a new array; never mutates the input. */
export function sortPrs(prs: PrDto[], key: PrSortKey, dir: SortDir): PrDto[] {
  return [...prs].sort((a, b) => comparePrs(a, b, key, dir));
}

export function compareRepos(a: RepoDto, b: RepoDto, key: RepoSortKey, dir: SortDir): number {
  // Name is the deterministic tie-breaker for every repository key.
  const byName = a.nameWithOwner.localeCompare(b.nameWithOwner);
  switch (key) {
    case 'updated': {
      const primary = time(a.updatedAt) - time(b.updatedAt);
      return (dir === 'desc' ? -primary : primary) || byName;
    }
    case 'oldest':
      // Fixed ascending updatedAt (least recently updated first).
      return time(a.updatedAt) - time(b.updatedAt) || byName;
    case 'stars': {
      const primary = a.stars - b.stars;
      return (dir === 'desc' ? -primary : primary) || byName;
    }
    case 'name':
      return dir === 'desc' ? -byName : byName;
  }
}

export function sortRepos(repos: RepoDto[], key: RepoSortKey, dir: SortDir): RepoDto[] {
  return [...repos].sort((a, b) => compareRepos(a, b, key, dir));
}