/**
 * Durable review-history persistence and dashboard metric math (issue #48).
 *
 * The Console previously kept review history only in Svelte process state, so
 * it vanished on restart, and the Overview invented "passing/failing/pending"
 * from PR mergeability/star counts. This module owns:
 *
 *  - a versioned storage schema ({@link SCHEMA_VERSION}) written under
 *    {@link REVIEW_HISTORY_KEY} in localStorage (the same mechanism savedViews
 *    and llm settings already use), newest-first with a hard cap of
 *    {@link REVIEW_HISTORY_MAX_ENTRIES} entries,
 *  - strict entry validation so a corrupted store recovers to an empty history
 *    instead of crashing or rendering junk,
 *  - id-based de-duplication so repeated processing of the same event never
 *    inflates counts,
 *  - {@link computeDashboardMetrics}: totals, pass/block rates, per-day activity
 *    and a 7-day trend, all reconciled with the underlying entries.
 *
 * Only non-sensitive fields are persisted (repo, PR number, user, action,
 * timestamp, short details). No tokens, prompts, diffs or comment bodies.
 */

export type ReviewAction = 'review' | 'approve' | 'comment' | 'request-change' | 'status-update';

export interface ReviewEntry {
  id: string;
  /** Epoch milliseconds. */
  timestamp: number;
  action: ReviewAction;
  prNumber: number;
  repo: string;
  user: string;
  details: string;
}

export const REVIEW_HISTORY_KEY = 'apsis-console:review-history';
export const REVIEW_HISTORY_MAX_ENTRIES = 500;
export const SCHEMA_VERSION = 1;

const VALID_ACTIONS: readonly ReviewAction[] = [
  'review',
  'approve',
  'comment',
  'request-change',
  'status-update'
];

/** Minimal Storage-shaped interface so tests can inject a memory store. */
export interface ReviewStore {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

/** localStorage when available (Tauri webview / browser); null in node/tests. */
export function defaultStore(): ReviewStore | null {
  try {
    if (typeof localStorage === 'undefined') return null;
    return localStorage;
  } catch {
    return null;
  }
}

function isReviewEntry(value: unknown): value is ReviewEntry {
  if (value === null || typeof value !== 'object') return false;
  const e = value as Record<string, unknown>;
  return (
    typeof e.id === 'string' &&
    e.id.length > 0 &&
    typeof e.timestamp === 'number' &&
    Number.isFinite(e.timestamp) &&
    typeof e.action === 'string' &&
    VALID_ACTIONS.includes(e.action as ReviewAction) &&
    typeof e.prNumber === 'number' &&
    Number.isInteger(e.prNumber) &&
    typeof e.repo === 'string' &&
    typeof e.user === 'string' &&
    typeof e.details === 'string'
  );
}

/**
 * Validates an untrusted array, drops malformed entries, de-duplicates by id
 * (first occurrence wins — the list is newest-first) and enforces the 500-entry
 * cap. Used on load and on save so no path can grow the store past the cap.
 */
export function normalizeEntries(entries: unknown): ReviewEntry[] {
  if (!Array.isArray(entries)) return [];
  const seen = new Set<string>();
  const out: ReviewEntry[] = [];
  for (const candidate of entries) {
    if (!isReviewEntry(candidate)) continue;
    if (seen.has(candidate.id)) continue;
    seen.add(candidate.id);
    out.push(candidate);
    if (out.length >= REVIEW_HISTORY_MAX_ENTRIES) break;
  }
  return out;
}

/** Reads the persisted history. Corrupted or absent storage yields []. */
export function loadReviewHistory(store: ReviewStore | null = defaultStore()): ReviewEntry[] {
  if (!store) return [];
  try {
    const raw = store.getItem(REVIEW_HISTORY_KEY);
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    // Versioned document (current) or a bare array (legacy shape) both accepted.
    const entries = Array.isArray(parsed)
      ? parsed
      : parsed !== null && typeof parsed === 'object' && Array.isArray((parsed as { entries?: unknown }).entries)
        ? (parsed as { entries: unknown[] }).entries
        : null;
    if (entries === null) return [];
    return normalizeEntries(entries);
  } catch {
    // Corrupted store: recover with an empty history rather than crashing.
    return [];
  }
}

/** Persists the (already newest-first, capped) history. Returns false when the
 * store is unavailable or full — the session keeps working either way. */
export function saveReviewHistory(
  entries: ReviewEntry[],
  store: ReviewStore | null = defaultStore()
): boolean {
  if (!store) return false;
  try {
    const document = { version: SCHEMA_VERSION, entries: normalizeEntries(entries) };
    store.setItem(REVIEW_HISTORY_KEY, JSON.stringify(document));
    return true;
  } catch {
    return false;
  }
}

/**
 * Prepends a new entry (newest-first), de-duplicates by id and enforces the cap.
 * Re-recording the same event id is idempotent: it does not inflate the count.
 */
export function appendEntry(history: ReviewEntry[], entry: ReviewEntry): ReviewEntry[] {
  return normalizeEntries([entry, ...history]);
}

export interface DayActivity {
  /** UTC calendar date, YYYY-MM-DD. */
  date: string;
  total: number;
}

export type TrendDirection = 'up' | 'down' | 'flat';

export interface DashboardMetrics {
  /** Every persisted event. */
  total: number;
  /** Events that are an actual verdict: approve (pass) or request-change (block). */
  decisions: number;
  passing: number;
  blocking: number;
  /** review / comment / status-update events — activity, not verdicts. */
  other: number;
  /** passing / decisions; null when there are no decisions yet (unknown, not invented). */
  passRate: number | null;
  /** blocking / decisions; null when there are no decisions yet. */
  blockRate: number | null;
  /** Per-day counts for the trailing `windowDays` days (UTC), oldest → newest. */
  activityByDay: DayActivity[];
  /** Count in the trailing window vs the previous window of equal length. */
  trend: TrendDirection;
}

const DAY_MS = 86_400_000;

/**
 * Computes overview metrics from real persisted entries. Definitions are
 * documented on {@link DashboardMetrics}; every number reconciles with the
 * input list, and unavailable values stay null instead of being invented.
 */
export function computeDashboardMetrics(
  entries: ReviewEntry[],
  now: number = Date.now(),
  windowDays: number = 7
): DashboardMetrics {
  const valid = normalizeEntries(entries);
  let passing = 0;
  let blocking = 0;
  let other = 0;
  for (const entry of valid) {
    if (entry.action === 'approve') passing += 1;
    else if (entry.action === 'request-change') blocking += 1;
    else other += 1;
  }
  const decisions = passing + blocking;

  // Per-day buckets for the trailing window, oldest first.
  const todayUtc = new Date(now).toISOString().slice(0, 10);
  const days: DayActivity[] = [];
  const indexByDate = new Map<string, number>();
  const todayMs = Date.parse(`${todayUtc}T00:00:00Z`);
  for (let i = windowDays - 1; i >= 0; i -= 1) {
    const date = new Date(todayMs - i * DAY_MS).toISOString().slice(0, 10);
    indexByDate.set(date, days.length);
    days.push({ date, total: 0 });
  }
  let recent = 0;
  let previous = 0;
  const windowStart = now - windowDays * DAY_MS;
  for (const entry of valid) {
    const iso = new Date(entry.timestamp).toISOString();
    const date = iso.slice(0, 10);
    const slot = indexByDate.get(date);
    if (slot !== undefined) days[slot].total += 1;
    if (entry.timestamp >= windowStart) recent += 1;
    else if (entry.timestamp >= now - 2 * windowDays * DAY_MS) previous += 1;
  }

  return {
    total: valid.length,
    decisions,
    passing,
    blocking,
    other,
    passRate: decisions > 0 ? passing / decisions : null,
    blockRate: decisions > 0 ? blocking / decisions : null,
    activityByDay: days,
    trend: recent > previous ? 'up' : recent < previous ? 'down' : 'flat'
  };
}