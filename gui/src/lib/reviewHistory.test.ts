import { describe, expect, it } from 'vitest';
import {
  appendEntry,
  computeDashboardMetrics,
  loadReviewHistory,
  normalizeEntries,
  REVIEW_HISTORY_KEY,
  REVIEW_HISTORY_MAX_ENTRIES,
  SCHEMA_VERSION,
  saveReviewHistory,
  type ReviewEntry,
  type ReviewStore
} from './reviewHistory';

class MemoryStore implements ReviewStore {
  data = new Map<string, string>();
  getItem(key: string): string | null {
    return this.data.get(key) ?? null;
  }
  setItem(key: string, value: string): void {
    this.data.set(key, value);
  }
}

function entry(overrides: Partial<ReviewEntry> & { id: string }): ReviewEntry {
  return {
    timestamp: Date.parse('2026-12-20T12:00:00Z'),
    action: 'review',
    prNumber: 1,
    repo: 'mwbreur/apsis',
    user: 'dev',
    details: 'looked fine',
    ...overrides
  };
}

describe('loadReviewHistory persistence', () => {
  it('returns an empty history when nothing is stored', () => {
    expect(loadReviewHistory(new MemoryStore())).toEqual([]);
  });

  it('returns an empty history when storage is unavailable (no localStorage)', () => {
    expect(loadReviewHistory(null)).toEqual([]);
  });

  it('recovers to an empty history from corrupted JSON', () => {
    const store = new MemoryStore();
    store.setItem(REVIEW_HISTORY_KEY, '{not json');
    expect(loadReviewHistory(store)).toEqual([]);
  });

  it('drops malformed entries but keeps valid ones', () => {
    const store = new MemoryStore();
    store.setItem(
      REVIEW_HISTORY_KEY,
      JSON.stringify({
        version: SCHEMA_VERSION,
        entries: [
          entry({ id: 'a' }),
          { id: '', timestamp: 1 }, // empty id
          { id: 'b', timestamp: 'yesterday', action: 'approve' }, // bad timestamp
          { id: 'c', timestamp: 2, action: 'delete-repo' }, // unknown action
          entry({ id: 'd', action: 'approve' })
        ]
      })
    );
    expect(loadReviewHistory(store).map((e) => e.id)).toEqual(['a', 'd']);
  });

  it('round-trips newest-first and writes a versioned document', () => {
    const store = new MemoryStore();
    const entries = [entry({ id: 'new' }), entry({ id: 'old', timestamp: 1 })];
    expect(saveReviewHistory(entries, store)).toBe(true);
    const doc = JSON.parse(store.getItem(REVIEW_HISTORY_KEY)!);
    expect(doc.version).toBe(SCHEMA_VERSION);
    expect(loadReviewHistory(store).map((e) => e.id)).toEqual(['new', 'old']);
  });

  it('accepts a legacy bare-array document', () => {
    const store = new MemoryStore();
    store.setItem(REVIEW_HISTORY_KEY, JSON.stringify([entry({ id: 'legacy' })]));
    expect(loadReviewHistory(store).map((e) => e.id)).toEqual(['legacy']);
  });

  it('save returns false without throwing when the store is unavailable', () => {
    expect(saveReviewHistory([entry({ id: 'x' })], null)).toBe(false);
  });
});

describe('retention cap and ordering', () => {
  it('caps loaded history at 500 entries, keeping the newest', () => {
    const store = new MemoryStore();
    const many = Array.from({ length: 600 }, (_, i) => entry({ id: `e${i}`, timestamp: i }));
    store.setItem(REVIEW_HISTORY_KEY, JSON.stringify({ version: SCHEMA_VERSION, entries: many }));
    const loaded = loadReviewHistory(store);
    expect(loaded).toHaveLength(REVIEW_HISTORY_MAX_ENTRIES);
    // Newest-first input: the first 500 (newest) survive.
    expect(loaded[0].id).toBe('e0');
    expect(loaded.at(-1)!.id).toBe('e499');
  });

  it('appendEntry prepends newest-first and enforces the cap', () => {
    let history: ReviewEntry[] = [];
    for (let i = 0; i < 520; i += 1) {
      history = appendEntry(history, entry({ id: `r${i}`, timestamp: i }));
    }
    expect(history).toHaveLength(REVIEW_HISTORY_MAX_ENTRIES);
    expect(history[0].id).toBe('r519');
    expect(history.at(-1)!.id).toBe('r20'); // oldest three evicted
  });

  it('re-recording the same event id is idempotent (no inflated counts)', () => {
    const first = entry({ id: 'dup', timestamp: 100 });
    const again = entry({ id: 'dup', timestamp: 200, details: 'replayed' });
    const history = appendEntry(appendEntry([], first), again);
    expect(history).toHaveLength(1);
    expect(normalizeEntries([first, first]).map((e) => e.id)).toEqual(['dup']);
  });
});

describe('computeDashboardMetrics', () => {
  const now = Date.parse('2026-12-20T12:00:00Z');

  it('empty history yields zeros, null rates and a flat trend', () => {
    const metrics = computeDashboardMetrics([], now);
    expect(metrics.total).toBe(0);
    expect(metrics.decisions).toBe(0);
    expect(metrics.passRate).toBeNull();
    expect(metrics.blockRate).toBeNull();
    expect(metrics.trend).toBe('flat');
    expect(metrics.activityByDay).toHaveLength(7);
    expect(metrics.activityByDay.every((d) => d.total === 0)).toBe(true);
  });

  it('counts pass/block/other and rates reconcile with the entries', () => {
    const entries = [
      entry({ id: 'p1', action: 'approve' }),
      entry({ id: 'p2', action: 'approve' }),
      entry({ id: 'b1', action: 'request-change' }),
      entry({ id: 'r1', action: 'review' }),
      entry({ id: 'c1', action: 'comment' }),
      entry({ id: 's1', action: 'status-update' })
    ];
    const metrics = computeDashboardMetrics(entries, now);
    expect(metrics.total).toBe(6);
    expect(metrics.passing).toBe(2);
    expect(metrics.blocking).toBe(1);
    expect(metrics.other).toBe(3);
    expect(metrics.decisions).toBe(3);
    expect(metrics.passRate).toBeCloseTo(2 / 3);
    expect(metrics.blockRate).toBeCloseTo(1 / 3);
  });

  it('buckets activity by UTC day, oldest first, only within the window', () => {
    const entries = [
      entry({ id: 'today', timestamp: now }),
      entry({ id: 'today2', timestamp: now - 3_600_000 }),
      entry({ id: 'six-days-ago', timestamp: now - 6 * 86_400_000 }),
      entry({ id: 'old', timestamp: now - 30 * 86_400_000 }) // outside window
    ];
    const metrics = computeDashboardMetrics(entries, now);
    expect(metrics.total).toBe(4);
    const byDate = new Map(metrics.activityByDay.map((d) => [d.date, d.total]));
    expect(metrics.activityByDay[0].date < metrics.activityByDay.at(-1)!.date).toBe(true);
    expect(byDate.get('2026-12-14')).toBe(1); // six days ago (oldest bucket)
    expect(byDate.get('2026-12-20')).toBe(2); // today, newest bucket
  });

  it('trend compares the trailing window against the previous one', () => {
    const day = 86_400_000;
    const up = computeDashboardMetrics(
      [
        entry({ id: 'a', timestamp: now - day }),
        entry({ id: 'b', timestamp: now - 2 * day })
      ],
      now
    );
    expect(up.trend).toBe('up'); // recent=2, previous=0

    const down = computeDashboardMetrics(
      [entry({ id: 'a', timestamp: now - 10 * day }), entry({ id: 'b', timestamp: now - 11 * day })],
      now
    );
    expect(down.trend).toBe('down'); // recent=0, previous=2

    const singleRecent = computeDashboardMetrics([entry({ id: 'a', timestamp: now - day })], now);
    expect(singleRecent.trend).toBe('up'); // recent=1, previous=0

    const equal = computeDashboardMetrics(
      [entry({ id: 'a', timestamp: now - day }), entry({ id: 'b', timestamp: now - 9 * day })],
      now
    );
    expect(equal.trend).toBe('flat'); // recent=1, previous=1
  });
});