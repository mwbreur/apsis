import { describe, expect, it } from 'vitest';
import {
  appendPage,
  createAccumulator,
  hasMore,
  loadNextPage,
  loadSummary,
  loadedCount,
  resetForSource,
  type CursorPage,
  type PageState
} from './pagination';

interface Item {
  id: string;
}

function item(id: string): Item {
  return { id };
}

function page(ids: string[], endCursor: string | null, hasNextPage: boolean): CursorPage<Item> {
  return { items: ids.map(item), endCursor, hasNextPage };
}

describe('appendPage', () => {
  it('accepts an empty first page and keeps the has-more flag', () => {
    const state = createAccumulator<Item>('repos');
    const result = appendPage(state, page([], 'c1', true));
    expect(result.applied).toBe(true);
    expect(result.state.items).toEqual([]);
    expect(result.state.pagesLoaded).toBe(1);
    expect(result.state.endCursor).toBe('c1');
    expect(hasMore(result.state)).toBe(true);
  });

  it('treats an empty last page as exhausted', () => {
    const state = appendPage(createAccumulator<Item>('repos'), page([], null, false)).state;
    expect(hasMore(state)).toBe(false);
    expect(loadedCount(state)).toBe(0);
  });

  it('appends pages in order and accumulates the loaded count', () => {
    let state = appendPage(createAccumulator<Item>('repos'), page(['a', 'b'], 'c1', true)).state;
    state = appendPage(state, page(['c'], 'c2', false)).state;
    expect(state.items.map((i) => i.id)).toEqual(['a', 'b', 'c']);
    expect(loadedCount(state)).toBe(3);
    expect(state.pagesLoaded).toBe(2);
    expect(hasMore(state)).toBe(false);
  });

  it('skips a duplicate cursor instead of appending the page twice', () => {
    const first = page(['a', 'b'], 'c1', true);
    let state = appendPage(createAccumulator<Item>('repos'), first).state;
    // Same page delivered again (double click / retry): rejected, items intact.
    const dup = appendPage(state, first);
    expect(dup.applied).toBe(false);
    expect(dup.rejected).toBe('duplicate-cursor');
    expect(dup.state).toBe(state);
    expect(loadedCount(dup.state)).toBe(2);
    // A genuinely new cursor still appends.
    state = appendPage(state, page(['c'], 'c2', false)).state;
    expect(state.items.map((i) => i.id)).toEqual(['a', 'b', 'c']);
  });

  it('never mutates the previous state', () => {
    const before = createAccumulator<Item>('repos');
    appendPage(before, page(['a'], 'c1', true));
    expect(before.items).toEqual([]);
    expect(before.pagesLoaded).toBe(0);
  });

  it('rejects a late page from a changed source without touching loaded items', () => {
    const state = appendPage(createAccumulator<Item>('o/old'), page(['a'], 'c1', true)).state;
    // The user selected a different repo while the first page was in flight.
    const late = appendPage(state, page(['b'], 'c2', false), 'o/new');
    expect(late.applied).toBe(false);
    expect(late.rejected).toBe('source-changed');
    expect(late.state).toBe(state);
    expect(late.state.items.map((i) => i.id)).toEqual(['a']);
    // Matching source key applies normally.
    const ok = appendPage(state, page(['b'], 'c2', false), 'o/old');
    expect(ok.applied).toBe(true);
  });

  it('resetForSource starts a fresh accumulator when the source changes', () => {
    const stale = appendPage(createAccumulator<Item>('o/old'), page(['a'], 'c1', true)).state;
    const fresh = resetForSource<Item>('o/new');
    expect(fresh.sourceKey).toBe('o/new');
    expect(fresh.items).toEqual([]);
    expect(fresh.endCursor).toBeNull();
    expect(hasMore(fresh)).toBe(false);
    // The stale state is still the old one — reset never mutates it in place.
    expect(stale.items.map((i) => i.id)).toEqual(['a']);
  });
});

describe('loadNextPage', () => {
  it('keeps already-loaded pages when the API errors mid-pagination', async () => {
    const state: PageState<Item> = appendPage(
      createAccumulator<Item>('o/r'),
      page(['a', 'b'], 'c1', true)
    ).state;

    const failed = await loadNextPage(state, async () => {
      throw new Error('rate limited');
    });
    expect(failed.error).toBe('rate limited');
    expect(failed.state).toBe(state);
    expect(loadedCount(failed.state)).toBe(2);

    // Retry with the same cursor succeeds and appends on top of what survived.
    const retried = await loadNextPage(failed.state, async () => page(['c'], 'c2', false));
    expect(retried.error).toBeNull();
    expect(retried.state.items.map((i) => i.id)).toEqual(['a', 'b', 'c']);
    expect(hasMore(retried.state)).toBe(false);
  });

  it('passes the accumulated endCursor to the fetcher and starts with null', async () => {
    const seen: (string | null)[] = [];
    let state = createAccumulator<Item>('repos');
    state = (await loadNextPage(state, async (cursor) => {
      seen.push(cursor);
      return page(['a'], 'c1', true);
    })).state;
    state = (await loadNextPage(state, async (cursor) => {
      seen.push(cursor);
      return page(['b'], 'c2', false);
    })).state;
    expect(seen).toEqual([null, 'c1']);
  });

  it('a rejected duplicate append is not reported as an error', async () => {
    const first = page(['a'], 'c1', true);
    let state = appendPage(createAccumulator<Item>('repos'), first).state;
    const result = await loadNextPage(state, async () => first);
    expect(result.error).toBeNull();
    expect(result.state).toBe(state);
    expect(loadedCount(result.state)).toBe(1);
  });

  it('a stale-source rejection is not reported as an error', async () => {
    const state = appendPage(createAccumulator<Item>('o/old'), page(['a'], 'c1', true)).state;
    const result = await loadNextPage(state, async () => page(['b'], 'c2', false), 'o/new');
    expect(result.error).toBeNull();
    expect(result.state.items.map((i) => i.id)).toEqual(['a']);
  });
});

describe('display values', () => {
  it('reports the loaded count and whether more results are available', () => {
    let state = appendPage(createAccumulator<Item>('repos'), page(['a', 'b'], 'c1', true)).state;
    expect(loadSummary(state)).toBe('2 loaded — more available');
    expect(hasMore(state)).toBe(true);

    state = appendPage(state, page(['c'], 'c2', false)).state;
    expect(loadSummary(state)).toBe('3 loaded');
    expect(hasMore(state)).toBe(false);
  });

  it('an empty first page with more available still says more is available', () => {
    const state = appendPage(createAccumulator<Item>('repos'), page([], 'c1', true)).state;
    expect(loadSummary(state)).toBe('0 loaded — more available');
  });
});