// Cursor-based page accumulator for the repository and pull-request lists
// (issue #47). Pure functions only — no network, no Svelte runes: the UI hands
// fetched pages in and receives fresh state back. Keeping this pure makes
// duplicate-cursor rejection, error resilience, and late-append guards fully
// testable without a Tauri runtime.

/** One GraphQL cursor page as returned by the Rust backend. */
export interface CursorPage<T> {
  items: T[];
  endCursor: string | null;
  hasNextPage: boolean;
}

/** Accumulated state for one source (a repo list or a single repository's PRs). */
export interface PageState<T> {
  /** Identifies the source this accumulator belongs to, e.g. 'repos' or the
   * selected repository's `nameWithOwner`. Pages fetched for a different
   * source are rejected instead of overwriting the current view. */
  sourceKey: string;
  items: T[];
  endCursor: string | null;
  hasNextPage: boolean;
  /** Number of pages actually applied (0 before the first page lands). */
  pagesLoaded: number;
}

export interface PageAppendResult<T> {
  state: PageState<T>;
  /** false when the page was rejected: duplicate cursor or source changed. */
  applied: boolean;
  /** Why a page was rejected, if it was. */
  rejected?: 'duplicate-cursor' | 'source-changed';
}

export function createAccumulator<T>(sourceKey: string): PageState<T> {
  return { sourceKey, items: [], endCursor: null, hasNextPage: false, pagesLoaded: 0 };
}

/** Reset-on-source-change semantics: when the source changes (for example a
 * different repository is selected mid-pagination) the accumulator starts over
 * and never carries items or a cursor across sources. */
export function resetForSource<T>(sourceKey: string): PageState<T> {
  return createAccumulator(sourceKey);
}

/** Append one fetched page to the accumulator state. Rejections:
 * - `source-changed`: `currentSourceKey` was supplied and no longer matches
 *   the accumulator's source (a late page from a stale selection).
 * - `duplicate-cursor`: the page's endCursor equals the one already applied,
 *   meaning this exact page was fetched twice (double click, retry, or an
 *   in-flight duplicate). GitHub hands out a unique endCursor per page.
 * Rejected appends return the original state untouched; loaded pages survive. */
export function appendPage<T>(
  state: PageState<T>,
  page: CursorPage<T>,
  currentSourceKey?: string
): PageAppendResult<T> {
  if (currentSourceKey !== undefined && currentSourceKey !== state.sourceKey) {
    return { state, applied: false, rejected: 'source-changed' };
  }
  if (
    state.pagesLoaded > 0 &&
    page.endCursor !== null &&
    page.endCursor === state.endCursor
  ) {
    return { state, applied: false, rejected: 'duplicate-cursor' };
  }
  return {
    state: {
      sourceKey: state.sourceKey,
      items: [...state.items, ...page.items],
      endCursor: page.endCursor ?? state.endCursor,
      hasNextPage: page.hasNextPage,
      pagesLoaded: state.pagesLoaded + 1
    },
    applied: true
  };
}

/** Fetch the next page and fold it into the accumulator. An API error
 * mid-pagination keeps every already-loaded page intact: the returned state is
 * unchanged and the error is reported separately. A rejected append (duplicate
 * cursor or stale source) is not an error either — loaded pages stay untouched. */
export async function loadNextPage<T>(
  state: PageState<T>,
  fetchPage: (cursor: string | null) => Promise<CursorPage<T>>,
  currentSourceKey?: string
): Promise<{ state: PageState<T>; error: string | null }> {
  try {
    const page = await fetchPage(state.endCursor);
    const result = appendPage(state, page, currentSourceKey);
    return { state: result.state, error: null };
  } catch (err) {
    return { state, error: messageOf(err) };
  }
}

export function loadedCount<T>(state: PageState<T>): number {
  return state.items.length;
}

export function hasMore<T>(state: PageState<T>): boolean {
  return state.hasNextPage;
}

/** Display string for the list footer, e.g. "40 loaded — more available". */
export function loadSummary<T>(state: PageState<T>): string {
  const count = `${loadedCount(state)} loaded`;
  return hasMore(state) ? `${count} — more available` : count;
}

function messageOf(err: unknown): string {
  if (typeof err === 'string') return err;
  if (err && typeof err === 'object' && 'message' in err) {
    return String((err as { message: unknown }).message);
  }
  return String(err);
}