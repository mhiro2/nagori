import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../lib/tauri', async () => (await import('../test-helpers/moduleMocks')).tauriMock());

vi.mock('../lib/commands', async () =>
  (await import('../test-helpers/moduleMocks')).commandsMock(),
);

import { cancelSearch, searchClipboard } from '../lib/commands';
import { isTauri } from '../lib/tauri';
import type { SearchResponse, SearchResultDto } from '../lib/types';
import { sampleSearchResult } from '../test-helpers/fixtures';
import { clearFilters, togglePinnedOnly } from './searchFilters.svelte';
import { clearMultiSelect, multiSelectState, toggleMultiSelect } from './searchMultiSelect.svelte';
import {
  canLoadMoreResults,
  canSearchFullHistory,
  cancelPendingQuery,
  collapsePinnedSection,
  expandPinnedSection,
  historyResultCount,
  PINNED_PREVIEW_ROWS,
  pinnedSectionHeld,
  resumePendingQuery,
  showAllPins,
  togglePinnedSection,
  visiblePinnedCount,
  loadMoreResults,
  MAX_RESULT_LIMIT,
  RESULT_PAGE_SIZE,
  refreshRecent,
  resetSearchRuntimeForTest,
  resultLimitReached,
  resultsPaged,
  runQuery,
  scheduleQuery,
  searchFullHistory,
  searchState,
} from './searchQuery.svelte';
import { selectNext, selectPrev } from './searchSelection';
import { settingsState } from './settings.svelte';

const result = (id: string): SearchResultDto => sampleSearchResult({ id, preview: `value-${id}` });

const response = (overrides: Partial<SearchResponse> = {}): SearchResponse => ({
  results: [],
  totalCandidates: 0,
  // Distinct values so a test asserting `lastElapsedMs` proves the UI reads
  // `totalElapsedMs` (12), not the search-only breakdown (5).
  searchElapsedMs: 5,
  summaryElapsedMs: 7,
  totalElapsedMs: 12,
  ...overrides,
});

const page = (count: number): SearchResultDto[] =>
  Array.from({ length: count }, (_, i) => result(`r${i}`));

// Answer every search with exactly as many rows as it asked for, the way a
// history larger than the cap would.
const fillEveryLimit = (): void => {
  vi.mocked(searchClipboard).mockImplementation(async (request) =>
    response({ results: page(request.limit ?? RESULT_PAGE_SIZE) }),
  );
};

// A promise whose resolution the test drives, so we can hold a backend search
// "in flight" and observe how concurrent requests coalesce around it.
const deferred = <T>(): { promise: Promise<T>; resolve: (value: T) => void } => {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((r) => {
    resolve = r;
  });
  return { promise, resolve };
};

beforeEach(() => {
  vi.useFakeTimers();
  vi.mocked(isTauri).mockReturnValue(true);
  searchState.query = '';
  searchState.appliedQuery = '';
  searchState.results = [];
  searchState.resultLimit = RESULT_PAGE_SIZE;
  searchState.selectedIndex = 0;
  searchState.loading = false;
  searchState.errorMessage = undefined;
  searchState.lastElapsedMs = undefined;
  searchState.fullHistory = false;
});

afterEach(() => {
  clearMultiSelect();
  vi.useRealTimers();
  resetSearchRuntimeForTest();
  clearFilters();
});

describe('refreshRecent', () => {
  it('falls back to a local fixture outside the Tauri runtime', async () => {
    vi.mocked(isTauri).mockReturnValue(false);
    await refreshRecent();
    expect(searchClipboard).not.toHaveBeenCalled();
    expect(searchState.results.map((r) => r.id)).toEqual(['fixture-1']);
    expect(searchState.selectedIndex).toBe(0);
  });

  it('hydrates results from recent search inside Tauri', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(response({ results: [result('a'), result('b')] }));
    // A cursor past the end of the incoming list is pulled back onto it.
    searchState.selectedIndex = 5;
    await refreshRecent();
    expect(searchClipboard).toHaveBeenCalledWith({
      query: '',
      mode: 'Recent',
      limit: 50,
      pinnedSection: true,
      requestId: expect.any(Number),
    });
    expect(searchState.results).toHaveLength(2);
    expect(searchState.results[0]?.id).toBe('a');
    expect(searchState.selectedIndex).toBe(0);
    expect(searchState.loading).toBe(false);
  });

  it('records the error and stops loading when recent search rejects', async () => {
    vi.mocked(searchClipboard).mockRejectedValue(new Error('disk gone'));
    await refreshRecent();
    expect(searchState.errorMessage).toBe('disk gone');
    expect(searchState.loading).toBe(false);
  });
});

describe('runQuery', () => {
  it('delegates to refreshRecent when the query trims to empty', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(response({ results: [result('only')] }));
    await runQuery('   ');
    expect(searchClipboard).toHaveBeenCalledWith({
      query: '',
      mode: 'Recent',
      limit: 50,
      pinnedSection: true,
      requestId: expect.any(Number),
    });
    expect(searchState.results[0]?.id).toBe('only');
    // The box keeps exactly what was typed; only the request is trimmed.
    expect(searchState.query).toBe('   ');
  });

  it('calls searchClipboard with the typed query inside Tauri', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(
      response({ results: [{ ...result('match'), score: 1, rankReasons: ['ExactMatch'] }] }),
    );
    await runQuery('match');
    expect(searchClipboard).toHaveBeenCalledWith({
      query: 'match',
      mode: 'Auto',
      limit: 50,
      requestId: expect.any(Number),
    });
    expect(searchState.results[0]?.id).toBe('match');
    expect(searchState.lastElapsedMs).toBe(12);
  });

  it('uses a local-fixture filter outside the Tauri runtime', async () => {
    vi.mocked(isTauri).mockReturnValue(false);
    await runQuery('zzzz-no-match');
    expect(searchClipboard).not.toHaveBeenCalled();
    // The fallback fixture's preview text should not contain that query.
    expect(searchState.results).toEqual([]);
  });

  it('surfaces a localized error when searchClipboard rejects', async () => {
    vi.mocked(searchClipboard).mockRejectedValue(new Error('search blew up'));
    await runQuery('boom');
    expect(searchState.errorMessage).toBe('search blew up');
  });
});

describe('selection across result sets', () => {
  it('keeps the selected entry when a same-query refresh inserts a newer row', async () => {
    // A background capture lands while row 'c' is selected: the refresh pushes
    // it down one slot, and the cursor must follow it rather than snap to the
    // new top entry that the next Enter would otherwise paste.
    searchState.appliedQuery = 'q';
    searchState.results = [result('a'), result('b'), result('c')];
    searchState.selectedIndex = 2;
    vi.mocked(searchClipboard).mockResolvedValue(
      response({ results: [result('new'), result('a'), result('b'), result('c')] }),
    );
    await runQuery('q');
    expect(searchState.selectedIndex).toBe(3);
    expect(searchState.results[searchState.selectedIndex]?.id).toBe('c');
  });

  it('keeps the selection on an empty-query refresh too', async () => {
    searchState.results = [result('a'), result('b')];
    searchState.selectedIndex = 1;
    vi.mocked(searchClipboard).mockResolvedValue(
      response({ results: [result('new'), result('a'), result('b')] }),
    );
    await refreshRecent();
    expect(searchState.results[searchState.selectedIndex]?.id).toBe('b');
  });

  it('stays at the same position when the selected entry left the list', async () => {
    searchState.appliedQuery = 'q';
    searchState.results = [result('a'), result('b'), result('c')];
    searchState.selectedIndex = 1;
    vi.mocked(searchClipboard).mockResolvedValue(response({ results: [result('a'), result('c')] }));
    await runQuery('q');
    expect(searchState.results[searchState.selectedIndex]?.id).toBe('c');
  });

  it('clamps to the last row when the selected tail entry left the list', async () => {
    searchState.appliedQuery = 'q';
    searchState.results = [result('a'), result('b')];
    searchState.selectedIndex = 1;
    vi.mocked(searchClipboard).mockResolvedValue(response({ results: [result('a')] }));
    await runQuery('q');
    expect(searchState.selectedIndex).toBe(0);
  });

  it('resets to the top when the query changes', async () => {
    searchState.appliedQuery = 'q';
    searchState.results = [result('a'), result('b')];
    searchState.selectedIndex = 1;
    vi.mocked(searchClipboard).mockResolvedValue(response({ results: [result('a'), result('b')] }));
    await runQuery('qq');
    expect(searchState.selectedIndex).toBe(0);
  });
});

describe('scheduleQuery + cancelPendingQuery', () => {
  it('mirrors the input into searchState.query immediately', () => {
    scheduleQuery('he');
    expect(searchState.query).toBe('he');
  });

  it('searches the first keystroke at once', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(response());
    scheduleQuery('h');
    expect(searchClipboard).toHaveBeenCalledTimes(1);
    expect(searchClipboard).toHaveBeenCalledWith({
      query: 'h',
      mode: 'Auto',
      limit: 50,
      requestId: expect.any(Number),
    });
  });

  it('collapses keystrokes inside the interval into one trailing search for the latest text', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(response());
    scheduleQuery('hel');
    scheduleQuery('hell');
    scheduleQuery('hello');
    expect(searchClipboard).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(49);
    expect(searchClipboard).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(searchClipboard).toHaveBeenCalledTimes(2);
    expect(searchClipboard).toHaveBeenLastCalledWith({
      query: 'hello',
      mode: 'Auto',
      limit: 50,
      requestId: expect.any(Number),
    });
    // Nothing was typed after the trailing search, so the interval it opened
    // ends without another one.
    await vi.advanceTimersByTimeAsync(200);
    expect(searchClipboard).toHaveBeenCalledTimes(2);
  });

  it('paces a continuous burst to about one search per interval', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(response());
    // A held key repeating every 20 ms for 200 ms.
    for (let i = 1; i <= 10; i += 1) {
      setTimeout(() => scheduleQuery('x'.repeat(i)), (i - 1) * 20);
    }
    await vi.advanceTimersByTimeAsync(400);
    const queries = vi.mocked(searchClipboard).mock.calls.map(([request]) => request.query);
    // The list keeps up during the burst instead of waiting for it to end,
    // without a search per keystroke.
    expect(queries.length).toBeGreaterThan(1);
    expect(queries.length).toBeLessThanOrEqual(5);
    expect(queries.at(-1)).toBe('x'.repeat(10));
  });

  it('searches at once again once a quiet interval has passed', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(response());
    scheduleQuery('a');
    await vi.advanceTimersByTimeAsync(200);
    scheduleQuery('ab');
    expect(searchClipboard).toHaveBeenCalledTimes(2);
    expect(searchClipboard).toHaveBeenLastCalledWith(expect.objectContaining({ query: 'ab' }));
  });

  it('cancelPendingQuery prevents a parked run from firing', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(response());
    scheduleQuery('dro');
    scheduleQuery('drop');
    cancelPendingQuery();
    await vi.advanceTimersByTimeAsync(200);
    expect(searchClipboard).toHaveBeenCalledTimes(1);
    expect(searchClipboard).toHaveBeenCalledWith(expect.objectContaining({ query: 'dro' }));
  });

  it('cancelPendingQuery closes the interval so the next keystroke searches at once', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(response());
    scheduleQuery('a');
    // Let the first search settle without letting the interval run out.
    await vi.advanceTimersByTimeAsync(0);
    cancelPendingQuery();
    scheduleQuery('b');
    expect(searchClipboard).toHaveBeenCalledTimes(2);
    expect(searchClipboard).toHaveBeenLastCalledWith(expect.objectContaining({ query: 'b' }));
  });

  it('runQuery preempts a parked throttled run', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(response());
    scheduleQuery('throttle');
    scheduleQuery('throttled');
    await runQuery('explicit');
    await vi.advanceTimersByTimeAsync(200);
    const queries = vi.mocked(searchClipboard).mock.calls.map(([request]) => request.query);
    expect(queries).toEqual(['throttle', 'explicit']);
  });
});

describe('latest-only search queue', () => {
  it('coalesces overlapping searches into the first plus the latest queued', async () => {
    const first = deferred<SearchResponse>();
    const latest = deferred<SearchResponse>();
    vi.mocked(searchClipboard)
      .mockReturnValueOnce(first.promise)
      .mockReturnValueOnce(latest.promise);

    const p1 = runQuery('a'); // runs immediately
    const p2 = runQuery('b'); // queued behind 'a'
    const p3 = runQuery('c'); // supersedes the queued 'b'

    // Only 'a' has reached the backend while it is still in flight.
    expect(searchClipboard).toHaveBeenCalledTimes(1);
    expect(searchClipboard).toHaveBeenNthCalledWith(1, {
      query: 'a',
      mode: 'Auto',
      limit: 50,
      requestId: expect.any(Number),
    });

    // 'b' was superseded before running, so its promise settles without a call.
    await p2;
    expect(searchClipboard).toHaveBeenCalledTimes(1);

    first.resolve(response({ results: [result('a')] }));
    await p1;

    // Finishing 'a' drains the queued latest ('c'); 'b' never runs, and the UI
    // stays in the loading state across the coalesced run.
    expect(searchClipboard).toHaveBeenCalledTimes(2);
    expect(searchClipboard).toHaveBeenNthCalledWith(2, {
      query: 'c',
      mode: 'Auto',
      limit: 50,
      requestId: expect.any(Number),
    });
    expect(searchState.loading).toBe(true);
    // 'a' resolved while 'c' was queued, so its now-stale results must not be
    // applied — the list stays empty until 'c' completes.
    expect(searchState.results).toHaveLength(0);
    expect(searchState.appliedQuery).toBe('');

    latest.resolve(response({ results: [result('c')] }));
    await p3;
    expect(searchState.results).toHaveLength(1);
    expect(searchState.results[0]?.id).toBe('c');
    expect(searchState.appliedQuery).toBe('c');
    expect(searchState.loading).toBe(false);
  });

  it('cancels the running search when a newer one queues behind it', async () => {
    let rejectRunning!: (err: unknown) => void;
    const running = new Promise<SearchResponse>((_, reject) => {
      rejectRunning = reject;
    });
    vi.mocked(searchClipboard)
      .mockReturnValueOnce(running)
      .mockResolvedValueOnce(response({ results: [result('new')] }));

    const p1 = runQuery('old');
    const runningId = vi.mocked(searchClipboard).mock.calls[0]?.[0].requestId;
    expect(runningId).toEqual(expect.any(Number));
    expect(cancelSearch).not.toHaveBeenCalled();

    const p2 = runQuery('new');
    expect(cancelSearch).toHaveBeenCalledExactlyOnceWith(runningId);

    // The backend answers a cancelled search with a `cancelled` error. It is
    // stale, so it must not surface as an error banner.
    rejectRunning({ code: 'cancelled', message: 'cancelled', recoverable: true });
    await Promise.all([p1, p2]);

    expect(searchClipboard).toHaveBeenCalledTimes(2);
    expect(vi.mocked(searchClipboard).mock.calls[1]?.[0].requestId).not.toBe(runningId);
    expect(searchState.errorMessage).toBeUndefined();
    expect(searchState.results[0]?.id).toBe('new');
  });

  it('applies only the latest query regardless of backend completion order', async () => {
    const older = deferred<SearchResponse>();
    const latest = deferred<SearchResponse>();
    vi.mocked(searchClipboard)
      .mockReturnValueOnce(older.promise)
      .mockReturnValueOnce(latest.promise);

    const p1 = runQuery('old'); // in flight
    const p2 = runQuery('new'); // queued behind 'old'

    // Resolve the queued search's backend response before the in-flight one to
    // model out-of-order completion. Serializing the invokes (plus the ticket
    // guard as defense-in-depth) guarantees the final state reflects 'new'.
    latest.resolve(response({ results: [result('fresh')] }));
    older.resolve(response({ results: [result('stale')] }));

    await Promise.all([p1, p2]);

    expect(searchState.results).toHaveLength(1);
    expect(searchState.results[0]?.id).toBe('fresh');
    expect(searchState.appliedQuery).toBe('new');
  });
});

describe('result paging', () => {
  it('offers more rows only when the page filled up', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(response({ results: page(3) }));
    await runQuery('foo');
    expect(canLoadMoreResults()).toBe(false);
    expect(resultLimitReached()).toBe(false);

    fillEveryLimit();
    await runQuery('foo');
    expect(searchState.resultLimit).toBe(RESULT_PAGE_SIZE);
    expect(canLoadMoreResults()).toBe(true);
  });

  it('grows the limit a page at a time up to the backend cap', async () => {
    fillEveryLimit();
    await runQuery('foo');
    const limits: number[] = [];
    for (const _ of [1, 2, 3]) {
      expect(canLoadMoreResults()).toBe(true);
      // Each page depends on the previous one having applied.
      // oxlint-disable-next-line no-await-in-loop
      await loadMoreResults();
      limits.push(vi.mocked(searchClipboard).mock.lastCall?.[0].limit ?? 0);
    }
    expect(canLoadMoreResults()).toBe(false);
    expect(limits).toEqual([100, 150, MAX_RESULT_LIMIT]);
    expect(searchState.results).toHaveLength(MAX_RESULT_LIMIT);
    expect(resultLimitReached()).toBe(true);
    expect(vi.mocked(searchClipboard).mock.lastCall?.[0]).toMatchObject({
      query: 'foo',
      mode: 'Auto',
    });
  });

  it('reports a paged list once more than one page was requested', async () => {
    fillEveryLimit();
    await runQuery('foo');
    expect(resultsPaged()).toBe(false);
    // The second page comes back short: nothing more to load, but still paged.
    vi.mocked(searchClipboard).mockResolvedValueOnce(response({ results: page(70) }));
    await loadMoreResults();
    expect(canLoadMoreResults()).toBe(false);
    expect(resultsPaged()).toBe(true);
  });

  it('pages the recent listing when the query is empty', async () => {
    fillEveryLimit();
    await refreshRecent();
    await loadMoreResults();
    expect(searchClipboard).toHaveBeenLastCalledWith({
      query: '',
      mode: 'Recent',
      limit: 100,
      pinnedSection: true,
      requestId: expect.any(Number),
    });
  });

  it('keeps the expanded limit across same-query refreshes', async () => {
    fillEveryLimit();
    await runQuery('foo');
    await loadMoreResults();
    // A capture landing or a pin toggle re-runs the same query.
    await runQuery('foo');
    expect(vi.mocked(searchClipboard).mock.lastCall?.[0].limit).toBe(100);
  });

  it('starts a new query or filter set back at one page', async () => {
    fillEveryLimit();
    await runQuery('foo');
    await loadMoreResults();

    await runQuery('bar');
    expect(vi.mocked(searchClipboard).mock.lastCall?.[0].limit).toBe(RESULT_PAGE_SIZE);

    await loadMoreResults();
    togglePinnedOnly();
    await runQuery('bar');
    expect(vi.mocked(searchClipboard).mock.lastCall?.[0].limit).toBe(RESULT_PAGE_SIZE);
  });

  it('starts back at one page when returning to a previously expanded query', async () => {
    fillEveryLimit();
    await runQuery('foo');
    await loadMoreResults();
    await runQuery('bar');
    await runQuery('foo');
    expect(vi.mocked(searchClipboard).mock.lastCall?.[0].limit).toBe(RESULT_PAGE_SIZE);
  });

  it('ignores Show more while a newer search is still in flight', async () => {
    fillEveryLimit();
    await runQuery('foo');
    await loadMoreResults();
    expect(searchState.resultLimit).toBe(100);

    // A filter change starts a replacement search; until it lands the footer
    // still describes the old list, and paging must not apply its expanded
    // limit to the new filter set.
    const held = deferred<SearchResponse>();
    vi.mocked(searchClipboard).mockReturnValueOnce(held.promise);
    togglePinnedOnly();
    const replacement = runQuery('foo');
    const callsBefore = vi.mocked(searchClipboard).mock.calls.length;
    await loadMoreResults();
    expect(vi.mocked(searchClipboard).mock.calls.length).toBe(callsBefore);
    expect(vi.mocked(searchClipboard).mock.lastCall?.[0].limit).toBe(RESULT_PAGE_SIZE);
    held.resolve(response({ results: page(RESULT_PAGE_SIZE) }));
    await replacement;
    expect(searchState.resultLimit).toBe(RESULT_PAGE_SIZE);
  });

  it('keeps the cursor on the highlighted entry when it survives the re-rank', async () => {
    fillEveryLimit();
    await runQuery('foo');
    searchState.selectedIndex = 42;
    await loadMoreResults();
    expect(searchState.results[searchState.selectedIndex]?.id).toBe('r42');
  });
});

describe('result scope version', () => {
  it('advances on a new query or filter set but not on refreshes or paging', async () => {
    fillEveryLimit();
    const start = searchState.resultScopeVersion;
    await runQuery('foo');
    expect(searchState.resultScopeVersion).toBe(start + 1);

    // A same-scope refresh (a capture landing) and paging keep the version, so
    // the palette does not re-announce the count on every background change.
    await runQuery('foo');
    await loadMoreResults();
    expect(searchState.resultScopeVersion).toBe(start + 1);

    togglePinnedOnly();
    await runQuery('foo');
    expect(searchState.resultScopeVersion).toBe(start + 2);
    await runQuery('bar');
    expect(searchState.resultScopeVersion).toBe(start + 3);
  });
});

const lastMode = () => vi.mocked(searchClipboard).mock.lastCall?.[0].mode;

describe('full-history search', () => {
  it('re-runs an empty quick search over the whole history, scoped to its query', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(response({ results: [] }));
    await runQuery('order_tot');
    expect(lastMode()).toBe('Auto');
    expect(canSearchFullHistory()).toBe(true);

    vi.mocked(searchClipboard).mockResolvedValue(response({ results: [result('old')] }));
    await searchFullHistory();
    expect(lastMode()).toBe('Exact');
    expect(searchState.fullHistory).toBe(true);
    expect(searchState.results.map((r) => r.id)).toEqual(['old']);

    // A same-scope refresh (a capture landing) keeps the wider search.
    await runQuery('order_tot');
    expect(lastMode()).toBe('Exact');

    // A new query goes back to the quick search, and so does returning to the
    // old one.
    await runQuery('order_total');
    expect(lastMode()).toBe('Auto');
    expect(searchState.fullHistory).toBe(false);
    await runQuery('order_tot');
    expect(lastMode()).toBe('Auto');
  });

  it('is offered below a non-empty quick result and widens it', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(response({ results: [result('recent')] }));
    await runQuery('foo');
    expect(canSearchFullHistory()).toBe(true);

    vi.mocked(searchClipboard).mockResolvedValue(
      response({ results: [result('recent'), result('old')] }),
    );
    await searchFullHistory();
    expect(lastMode()).toBe('Exact');
    expect(searchState.results.map((r) => r.id)).toEqual(['recent', 'old']);
    // Already widened: nothing further to offer.
    expect(canSearchFullHistory()).toBe(false);
    const calls = vi.mocked(searchClipboard).mock.calls.length;
    await searchFullHistory();
    expect(vi.mocked(searchClipboard).mock.calls.length).toBe(calls);
  });

  it('is not offered for the recent listing or a failed search', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(response({ results: [] }));
    await runQuery('');
    expect(canSearchFullHistory()).toBe(false);

    vi.mocked(searchClipboard).mockRejectedValue(new Error('backend gone'));
    await runQuery('bar');
    expect(canSearchFullHistory()).toBe(false);
  });

  it('returns to the quick search after the query is cleared and retyped', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(response({ results: [] }));
    await runQuery('foo');
    await searchFullHistory();
    expect(lastMode()).toBe('Exact');
    await runQuery('');
    await runQuery('foo');
    expect(lastMode()).toBe('Auto');
  });

  it('counts widening the same query as a new result set', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(response({ results: [] }));
    await runQuery('foo');
    const version = searchState.resultScopeVersion;
    vi.mocked(searchClipboard).mockResolvedValue(response({ results: [result('old')] }));
    await searchFullHistory();
    expect(searchState.resultScopeVersion).toBe(version + 1);
    // A refresh of the widened results stays silent.
    await runQuery('foo');
    expect(searchState.resultScopeVersion).toBe(version + 1);
  });

  it('drops the wider search when the filters change', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(response({ results: [] }));
    await runQuery('foo');
    await searchFullHistory();
    expect(lastMode()).toBe('Exact');
    togglePinnedOnly();
    await runQuery('foo');
    expect(lastMode()).toBe('Auto');
  });
});

const pin = (id: string): SearchResultDto =>
  sampleSearchResult({ id, preview: `pin-${id}`, pinned: true });
// A sectioned recent listing as the backend returns it: pins, then history.
const sectioned = (pins: string[], history: string[]): SearchResponse =>
  response({ results: [...pins.map(pin), ...history.map(result)] });
const ids = (): string[] => searchState.results.map((r) => r.id);

const selectedId = (): string | undefined => searchState.results[searchState.selectedIndex]?.id;

const withRowCount = (paletteRowCount: number) =>
  ({ paletteRowCount }) as NonNullable<typeof settingsState.settings>;

describe('pinned section', () => {
  it('opens above the history with the newest history row selected', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(sectioned(['p1', 'p2'], ['h1', 'h2']));
    await refreshRecent();
    expect(vi.mocked(searchClipboard).mock.calls[0]?.[0]).toMatchObject({ pinnedSection: true });
    expect(ids()).toEqual(['p1', 'p2', 'h1', 'h2']);
    expect(searchState.pinned.map((r) => r.id)).toEqual(['p1', 'p2']);
    expect(searchState.pinnedExpanded).toBe(true);
    expect(selectedId()).toBe('h1');
  });

  it('asks for a flat list under a filter or a typed query', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(response({ results: [pin('p1'), result('h1')] }));
    togglePinnedOnly();
    await refreshRecent();
    expect(vi.mocked(searchClipboard).mock.calls[0]?.[0].pinnedSection).toBeUndefined();
    expect(ids()).toEqual(['p1', 'h1']);
    expect(searchState.pinned).toEqual([]);
    clearFilters();

    await runQuery('h');
    expect(vi.mocked(searchClipboard).mock.calls[1]?.[0].pinnedSection).toBeUndefined();
    expect(ids()).toEqual(['p1', 'h1']);
  });

  it('lists the first few pins, then the rest on request or on arrow-up', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(
      sectioned(['p1', 'p2', 'p3', 'p4', 'p5'], ['h1', 'h2']),
    );
    await refreshRecent();
    expect(PINNED_PREVIEW_ROWS).toBe(3);
    expect(ids()).toEqual(['p1', 'p2', 'p3', 'h1', 'h2']);
    expect(visiblePinnedCount()).toBe(3);
    expect(selectedId()).toBe('h1');
    expect(historyResultCount()).toBe(2);

    // Arrow-up from the newest history row lists every pin and lands on the last.
    selectPrev();
    expect(ids()).toEqual(['p1', 'p2', 'p3', 'p4', 'p5', 'h1', 'h2']);
    expect(selectedId()).toBe('p5');
    expect(searchState.pinnedShowAll).toBe(true);
  });

  it('lists fewer pins when the palette shows few rows, folding them with no room', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(
      sectioned(['p1', 'p2', 'p3', 'p4'], ['h1', 'h2', 'h3']),
    );
    settingsState.settings = { paletteRowCount: 5 } as NonNullable<typeof settingsState.settings>;
    await refreshRecent();
    expect(ids()).toEqual(['p1', 'h1', 'h2', 'h3']);
    expect(selectedId()).toBe('h1');

    // Too few rows for any preview: the section opens folded, and arrow-up
    // still reaches every pin.
    settingsState.settings = { paletteRowCount: 4 } as NonNullable<typeof settingsState.settings>;
    await runQuery('', { cursorToTop: true });
    expect(searchState.pinnedExpanded).toBe(false);
    expect(selectedId()).toBe('h1');
    selectPrev();
    expect(ids()).toEqual(['p1', 'p2', 'p3', 'p4', 'h1', 'h2', 'h3']);
    expect(selectedId()).toBe('p4');
    settingsState.settings = undefined;
  });

  it.each([
    [7, 3],
    [7, 5],
    [5, 7],
  ])(
    'reopens on the newest history row after the row count changes from %i to %i',
    async (before, after) => {
      vi.mocked(searchClipboard).mockResolvedValue(
        sectioned(['p1', 'p2', 'p3', 'p4'], ['h1', 'h2', 'h3', 'h4']),
      );
      settingsState.settings = withRowCount(before);
      await refreshRecent();
      expect(selectedId()).toBe('h1');

      // The list on screen was laid out for the old row count; a kept reopen
      // must split it at the pins it actually holds.
      settingsState.settings = withRowCount(after);
      await resumePendingQuery();
      expect(selectedId()).toBe('h1');
      expect(ids().filter((id) => id.startsWith('h'))).toEqual(['h1', 'h2', 'h3', 'h4']);
      settingsState.settings = undefined;
    },
  );

  it('keeps the cursor on its row when the remaining pins are listed', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(sectioned(['p1', 'p2', 'p3', 'p4'], ['h1', 'h2']));
    await refreshRecent();
    selectNext();
    expect(showAllPins()).toBe(true);
    expect(selectedId()).toBe('h2');
    expect(showAllPins()).toBe(false);
  });

  it('keeps the header choice across refreshes, reopenings and a cleared query', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(sectioned(['p1'], ['h1']));
    await refreshRecent();
    togglePinnedSection();
    expect(searchState.pinnedExpanded).toBe(false);
    expect(ids()).toEqual(['h1']);

    await refreshRecent();
    expect(searchState.pinnedExpanded).toBe(false);
    await runQuery('', { cursorToTop: true });
    expect(searchState.pinnedExpanded).toBe(false);
    await runQuery('x');
    await runQuery('');
    expect(searchState.pinnedExpanded).toBe(false);
    await resumePendingQuery();
    expect(searchState.pinnedExpanded).toBe(false);

    togglePinnedSection();
    await runQuery('', { cursorToTop: true });
    expect(searchState.pinnedExpanded).toBe(true);
    expect(selectedId()).toBe('h1');
  });

  it('records nothing from a header press that could not fold the section', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(sectioned(['p1'], ['h1']));
    await refreshRecent();
    togglePinnedSection();
    expect(searchState.pinnedExpanded).toBe(false);
    // Only pins left: the section stays open and the press cannot fold it.
    vi.mocked(searchClipboard).mockResolvedValue(sectioned(['p1'], []));
    await refreshRecent();
    expect(searchState.pinnedExpanded).toBe(true);
    togglePinnedSection();
    expect(searchState.pinnedExpanded).toBe(true);
    // History is back: the earlier folded choice still applies.
    vi.mocked(searchClipboard).mockResolvedValue(sectioned(['p1'], ['h1']));
    await runQuery('', { cursorToTop: true });
    expect(searchState.pinnedExpanded).toBe(false);
  });

  it('opens the section with arrow-up from a folded first row and lands on the last pin', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(sectioned(['p1', 'p2'], ['h1', 'h2']));
    await refreshRecent();
    togglePinnedSection();
    selectPrev();
    expect(ids()).toEqual(['p1', 'p2', 'h1', 'h2']);
    expect(searchState.pinnedExpanded).toBe(true);
    expect(selectedId()).toBe('p2');
    // Once open, the first row wraps around to the last like any list.
    selectPrev();
    selectPrev();
    expect(selectedId()).toBe('h2');
  });

  it('does not let an opening made for the user override the folded choice', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(sectioned(['p1', 'p2'], ['h1', 'h2']));
    await refreshRecent();
    togglePinnedSection();
    selectPrev();
    expect(searchState.pinnedExpanded).toBe(true);
    await runQuery('', { cursorToTop: true });
    expect(searchState.pinnedExpanded).toBe(false);
    expect(selectedId()).toBe('h1');
  });

  it('keeps the cursor on its row when the section opens or folds', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(sectioned(['p1', 'p2'], ['h1', 'h2']));
    await refreshRecent();
    selectNext();
    collapsePinnedSection();
    expect(selectedId()).toBe('h2');
    expandPinnedSection();
    expect(selectedId()).toBe('h2');
  });

  it('moves a cursor on a pin to the newest history row when the section folds', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(sectioned(['p1', 'p2'], ['h1', 'h2']));
    await refreshRecent();
    selectPrev();
    toggleMultiSelect('h1');
    collapsePinnedSection();
    expect(selectedId()).toBe('h1');
    expect([...multiSelectState.selected]).toEqual(['h1']);
  });

  it('stays open while the multi-selection holds a pin', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(sectioned(['p1', 'p2'], ['h1', 'h2']));
    await refreshRecent();
    toggleMultiSelect('p2');
    toggleMultiSelect('h1');
    expect(pinnedSectionHeld()).toBe(true);
    collapsePinnedSection();
    expect(searchState.pinnedExpanded).toBe(true);
    expect([...multiSelectState.selected].toSorted()).toEqual(['h1', 'p2']);
    // Once the pin leaves the selection the section folds again.
    toggleMultiSelect('p2');
    expect(pinnedSectionHeld()).toBe(false);
    collapsePinnedSection();
    expect(searchState.pinnedExpanded).toBe(false);
  });

  it('still drops selected pins that a new search leaves out', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(sectioned(['p1'], ['h1']));
    await refreshRecent();
    toggleMultiSelect('p1');
    vi.mocked(searchClipboard).mockResolvedValue(response({ results: [result('h1')] }));
    await runQuery('h');
    expect(multiSelectState.selected.size).toBe(0);
  });

  it('opens the section to follow a selected entry that was just pinned', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(sectioned(['p0'], ['h1', 'h2']));
    await refreshRecent();
    togglePinnedSection();
    selectNext();
    vi.mocked(searchClipboard).mockResolvedValue(sectioned(['h2', 'p0'], ['h1']));
    await refreshRecent();
    expect(searchState.pinnedExpanded).toBe(true);
    expect(selectedId()).toBe('h2');
  });

  it('lists every pin when the one followed sits past the first few', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(sectioned(['p1', 'p2', 'p3'], ['h1', 'h2']));
    await refreshRecent();
    selectNext();
    vi.mocked(searchClipboard).mockResolvedValue(sectioned(['p1', 'p2', 'p3', 'h2'], ['h1']));
    await refreshRecent();
    expect(ids()).toEqual(['p1', 'p2', 'p3', 'h2', 'h1']);
    expect(selectedId()).toBe('h2');
  });

  it('shows the first pin in the preferred state, keeping the cursor on its row', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(sectioned([], ['h1', 'h2']));
    await refreshRecent();
    vi.mocked(searchClipboard).mockResolvedValue(sectioned(['h2'], ['h1']));
    await refreshRecent();
    expect(searchState.pinnedExpanded).toBe(true);
    expect(ids()).toEqual(['h2', 'h1']);
    expect(selectedId()).toBe('h1');
  });

  it('keeps multi-selected pins listed when the listing comes back', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(sectioned(['p1'], ['h1']));
    await refreshRecent();
    togglePinnedSection();
    vi.mocked(searchClipboard).mockResolvedValue(response({ results: [pin('p1'), result('h1')] }));
    await runQuery('x');
    toggleMultiSelect('p1');
    vi.mocked(searchClipboard).mockResolvedValue(sectioned(['p1'], ['h1']));
    await runQuery('');
    expect(searchState.pinnedExpanded).toBe(true);
    expect([...multiSelectState.selected]).toEqual(['p1']);
  });

  it('lays the pins out afresh on a kept reopen unless the multi-selection holds one', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(sectioned(['p1', 'p2', 'p3', 'p4'], ['h1', 'h2']));
    await refreshRecent();
    selectPrev();
    expect(selectedId()).toBe('p4');
    await resumePendingQuery();
    expect(ids()).toEqual(['p1', 'p2', 'p3', 'h1', 'h2']);
    expect(selectedId()).toBe('h1');

    toggleMultiSelect('p1');
    togglePinnedSection();
    expect(searchState.pinnedExpanded).toBe(true);
    await resumePendingQuery();
    expect(searchState.pinnedExpanded).toBe(true);
    expect(selectedId()).toBe('h1');
    expect([...multiSelectState.selected]).toEqual(['p1']);
  });

  it('shows the pins, first one selected, when there is no history to list', async () => {
    vi.mocked(searchClipboard).mockResolvedValue(sectioned(['p1', 'p2', 'p3', 'p4'], []));
    await refreshRecent();
    expect(ids()).toEqual(['p1', 'p2', 'p3', 'p4']);
    expect(searchState.pinnedExpanded).toBe(true);
    expect(selectedId()).toBe('p1');
    collapsePinnedSection();
    expect(searchState.pinnedExpanded).toBe(true);
  });

  it('counts only the history against the page limit', async () => {
    vi.mocked(searchClipboard).mockImplementation(async (request) =>
      sectioned(
        ['p1', 'p2'],
        page(request.limit ?? RESULT_PAGE_SIZE).map((r) => r.id),
      ),
    );
    await refreshRecent();
    expect(historyResultCount()).toBe(RESULT_PAGE_SIZE);
    expect(canLoadMoreResults()).toBe(true);
    expect(resultLimitReached()).toBe(false);
  });
});
