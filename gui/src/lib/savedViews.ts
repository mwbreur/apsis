import type { PrDto } from './api';

/** Saved-view presets for the PR list (issue #88), extracted from +page.svelte so
 * they can be tested without a Tauri runtime. Both functions are pure: views never
 * fetch, page, or mutate store state. That purity is also what keeps filter and
 * view switches instant — issue #86's bug was setPrFilter calling a loadPrs() stub
 * that pinned prsLoading true forever, leaving skeleton rows where the already-
 * loaded (client-side) collection should have rendered. */

export type SavedView = 'needs-attention' | 'failing-checks' | 'drafts' | 'recently-updated';

/** Filter the loaded collection by saved view. Composition order in +page.svelte
 * is lifecycle filter -> view -> sort -> pagination; views narrow further, they
 * never replace the lifecycle choice. `needs-attention` keys off state+checks only
 * (never `mergeable`, issue #46). `recently-updated` is a sort preset: it returns
 * the input unchanged so the caller can order by recency instead of the user's
 * sort selection (which would make the view's order depend on transient UI state).
 * `''` is the explicit no-view choice ("All views") and also passes the input
 * through unfiltered — a filtering view is only ever applied when selected, never
 * as a side effect of option auto-selection (#88). */
export function filterByView(prs: PrDto[], view: SavedView | ''): PrDto[] {
  switch (view) {
    case 'needs-attention':
      return prs.filter(
        (p) => p.state === 'OPEN' && (p.checks === 'failure' || p.checks === 'pending')
      );
    case 'failing-checks':
      return prs.filter((p) => p.checks === 'failure');
    case 'drafts':
      return prs.filter((p) => p.draft === true);
    default:
      return prs;
  }
}

/** Deterministic recent-first ordering for the `recently-updated` view: most
 * recently updated PR first, ties resolved by PR number descending. Explicitly
 * does NOT fall back to the user's sort column/direction (issue #88). */
export function sortByViewRecency(prs: PrDto[]): PrDto[] {
  return [...prs].sort(
    (a, b) => b.updatedAt.localeCompare(a.updatedAt) || b.number - a.number
  );
}
