import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../lib/tauri', async () => (await import('../test-helpers/moduleMocks')).tauriMock());

vi.mock('../lib/commands', async () =>
  (await import('../test-helpers/moduleMocks')).commandsMock(),
);

import {
  copyEntryFromPalette as copyEntryCmd,
  deleteEntry as deleteEntryCmd,
  getEntryPreview,
  pasteEntryFromPalette as pasteEntryCmd,
  pinEntry as pinEntryCmd,
  searchClipboard,
} from '../lib/commands';
import { isTauri } from '../lib/tauri';
import type { EntryPreviewDto, SearchResultDto } from '../lib/types';
import {
  confirmSelection,
  copySelection,
  deleteSelection,
  togglePinSelection,
} from './searchActions';
import { hydratePreview, previewState } from './searchPreview.svelte';
import {
  cancelPendingQuery,
  resetSearchRuntimeForTest,
  flushPendingQuery,
  resumePendingQuery,
  runQuery,
  scheduleQuery,
  searchState,
} from './searchQuery.svelte';
import {
  currentSelection,
  selectByIndex,
  selectFirst,
  selectLast,
  selectNext,
  selectPrev,
} from './searchSelection';

const sampleEntry = (id: string, preview = `value-${id}`) => ({
  id,
  kind: 'text' as const,
  preview,
  score: 0,
  createdAt: '2026-05-05T00:00:00Z',
  updatedAt: '2026-05-05T00:00:00Z',
  useCount: 0,
  pinned: false,
  sensitivity: 'Public' as const,
  rankReasons: ['Recent'] as const,
});

const resetState = () => {
  searchState.query = '';
  searchState.appliedQuery = '';
  searchState.results = [];
  searchState.selectedIndex = 0;
  searchState.loading = false;
  searchState.errorMessage = undefined;
  searchState.lastElapsedMs = undefined;
  previewState.entryId = undefined;
  previewState.preview = undefined;
  previewState.loading = false;
  previewState.errorMessage = undefined;
  // Reset the latest-only queue tickets so `flushPendingQuery`'s generation
  // gate doesn't inherit a prior test's failed/superseded search.
  resetSearchRuntimeForTest();
};

beforeEach(() => {
  vi.mocked(isTauri).mockReturnValue(true);
  resetState();
});

// The search box searches a keystroke typed after a quiet spell at once and
// parks the ones typed inside the throttle interval that follows. Type `first`,
// let its search land, then type `raw` inside the interval so it stays parked:
// the box shows `raw` while the list still belongs to `first`. Needs fake
// timers so the interval cannot elapse while the first search settles.
const typeInsideThrottle = async (first: string, raw: string): Promise<void> => {
  scheduleQuery(first);
  await vi.advanceTimersByTimeAsync(0);
  scheduleQuery(raw);
};

describe('flushPendingQuery', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('runs a parked throttled query, applies results, and reports ready', async () => {
    vi.mocked(searchClipboard)
      .mockResolvedValueOnce({
        results: [sampleEntry('stale')].map(toResult),
        totalCandidates: 1,
        searchElapsedMs: 1,
        summaryElapsedMs: 0,
        totalElapsedMs: 1,
      })
      .mockResolvedValue({
        results: [sampleEntry('fresh')].map(toResult),
        totalCandidates: 1,
        searchElapsedMs: 1,
        summaryElapsedMs: 0,
        totalElapsedMs: 1,
      });
    // The list still belongs to the previous keystroke while the latest one is
    // parked by the throttle.
    await typeInsideThrottle('needl', 'needle');
    expect(searchState.query).toBe('needle');
    expect(searchState.appliedQuery).toBe('needl');

    const ready = await flushPendingQuery();

    // The pending query ran immediately and its results are now applied, so an
    // action reading the selection after the flush sees the typed query's list.
    expect(ready).toBe(true);
    expect(searchClipboard).toHaveBeenCalledWith({
      query: 'needle',
      mode: 'Auto',
      limit: 50,
      requestId: expect.any(Number),
    });
    expect(searchState.appliedQuery).toBe('needle');
    expect(searchState.results.at(0)?.id).toBe('fresh');
  });

  it('reports not-ready when the pending search fails and leaves stale results', async () => {
    vi.mocked(searchClipboard).mockRejectedValue({
      code: 'storage_error',
      message: 'boom',
      recoverable: true,
    });
    searchState.results = [sampleEntry('stale')].map(toResult);
    searchState.appliedQuery = 'old';
    await typeInsideThrottle('needl', 'needle');

    const ready = await flushPendingQuery();

    // A failed search never advances `appliedQuery`, so the flush must report
    // not-ready and the caller must abort rather than act on the stale row.
    expect(ready).toBe(false);
    expect(searchState.appliedQuery).toBe('old');
  });

  it('is a noop and reports ready once a search has settled', async () => {
    vi.mocked(searchClipboard).mockResolvedValue({
      results: [sampleEntry('settled')].map(toResult),
      totalCandidates: 1,
      searchElapsedMs: 1,
      summaryElapsedMs: 0,
      totalElapsedMs: 1,
    });
    // A successful search advances the applied ticket to the latest request.
    await runQuery('needle');
    vi.mocked(searchClipboard).mockClear();

    const ready = await flushPendingQuery();

    expect(ready).toBe(true);
    // Nothing pending or stale, so the flush does not re-issue the search.
    expect(searchClipboard).not.toHaveBeenCalled();
  });

  it('retries the search on a later flush after an earlier failure', async () => {
    // First flush: the search fails, leaving the displayed list stale.
    vi.mocked(searchClipboard).mockRejectedValue({
      code: 'storage_error',
      message: 'boom',
      recoverable: true,
    });
    await typeInsideThrottle('needl', 'needle');
    expect(await flushPendingQuery()).toBe(false);

    // A failure must not permanently wedge actions: the next flush re-issues
    // the query (now nothing pending/running), and a success makes it ready.
    vi.mocked(searchClipboard).mockResolvedValue({
      results: [sampleEntry('recovered')].map(toResult),
      totalCandidates: 1,
      searchElapsedMs: 1,
      summaryElapsedMs: 0,
      totalElapsedMs: 1,
    });

    expect(await flushPendingQuery()).toBe(true);
    expect(searchState.appliedQuery).toBe('needle');
    expect(searchState.results.at(0)?.id).toBe('recovered');
  });

  it('makes confirmSelection abort when the pending search cannot settle', async () => {
    vi.mocked(searchClipboard).mockRejectedValue({
      code: 'storage_error',
      message: 'boom',
      recoverable: true,
    });
    searchState.results = [sampleEntry('stale')].map(toResult);
    searchState.selectedIndex = 0;
    searchState.appliedQuery = 'old';
    await typeInsideThrottle('needl', 'needle');

    await confirmSelection();

    // The stale row must never be pasted when the typed query's results are
    // unavailable.
    expect(pasteEntryCmd).not.toHaveBeenCalled();
  });
});

const searchReturning = (id: string) =>
  vi.mocked(searchClipboard).mockResolvedValue({
    results: [sampleEntry(id)].map(toResult),
    totalCandidates: 1,
    searchElapsedMs: 1,
    summaryElapsedMs: 0,
    totalElapsedMs: 1,
  });

// The palette was showing `old`'s results, the user typed `new` inside the
// throttle interval, and the palette hid (Escape / blur) before it ended: the
// parked search is cancelled but the typed query stays in the box.
const hideMidThrottle = async (): Promise<void> => {
  searchReturning('old-hit');
  await typeInsideThrottle('old', 'new');
  cancelPendingQuery();
};

describe('typing right before the palette hides', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('does not report the previous query results as ready', async () => {
    await hideMidThrottle();
    expect(searchState.query).toBe('new');
    expect(searchState.appliedQuery).toBe('old');
    searchReturning('new-hit');

    const ready = await flushPendingQuery();

    // The flush searches the typed query instead of acting on `old`'s list.
    expect(ready).toBe(true);
    expect(searchState.appliedQuery).toBe('new');
    expect(searchState.results.at(0)?.id).toBe('new-hit');
  });

  it('confirmSelection and deleteSelection act on the typed query, not the stale list', async () => {
    await hideMidThrottle();
    searchReturning('new-hit');

    await confirmSelection();
    expect(pasteEntryCmd).toHaveBeenCalledTimes(1);
    expect(pasteEntryCmd).toHaveBeenCalledWith('new-hit', undefined, undefined);

    await hideMidThrottle();
    searchReturning('new-hit');
    await deleteSelection();
    expect(deleteEntryCmd).toHaveBeenCalledTimes(1);
    expect(deleteEntryCmd).toHaveBeenCalledWith('new-hit');
    expect(deleteEntryCmd).not.toHaveBeenCalledWith('old-hit');
  });

  it('a failed re-search keeps actions blocked', async () => {
    await hideMidThrottle();
    vi.mocked(searchClipboard).mockRejectedValue({
      code: 'storage_error',
      message: 'boom',
      recoverable: true,
    });

    expect(await flushPendingQuery()).toBe(false);
    await confirmSelection();
    expect(pasteEntryCmd).not.toHaveBeenCalled();
  });

  it('resuming the palette searches the query left in the box', async () => {
    await hideMidThrottle();
    searchReturning('new-hit');

    await resumePendingQuery();

    expect(searchState.appliedQuery).toBe('new');
    expect(searchState.results.at(0)?.id).toBe('new-hit');
  });

  it('resuming supersedes an older search still in flight', async () => {
    // `A` is on screen, a search for `B` starts, the box goes back to `A`,
    // and the palette hides inside the throttle interval and reopens before
    // `B` returns: `B` must not land under the `A` in the box.
    searchReturning('a-hit');
    await runQuery('A');
    let resolveB: ((value: Awaited<ReturnType<typeof searchClipboard>>) => void) | undefined;
    vi.mocked(searchClipboard).mockReturnValueOnce(
      new Promise((resolve) => {
        resolveB = resolve;
      }),
    );
    scheduleQuery('B');
    scheduleQuery('A');
    cancelPendingQuery();
    searchReturning('a-again');

    const resumed = resumePendingQuery();
    resolveB?.({
      results: [sampleEntry('b-hit')].map(toResult),
      totalCandidates: 1,
      searchElapsedMs: 1,
      summaryElapsedMs: 0,
      totalElapsedMs: 1,
    });
    await resumed;

    expect(searchState.query).toBe('A');
    expect(searchState.appliedQuery).toBe('A');
    expect(searchState.results.at(0)?.id).toBe('a-again');
  });

  it('resuming with results already matching the box does not search again', async () => {
    searchReturning('hit');
    await runQuery('same');
    vi.mocked(searchClipboard).mockClear();

    await resumePendingQuery();

    expect(searchClipboard).not.toHaveBeenCalled();
  });

  it('a blank query in the box counts as applied once the recent list is shown', async () => {
    searchReturning('recent');
    await runQuery('   ');
    vi.mocked(searchClipboard).mockClear();

    expect(await flushPendingQuery()).toBe(true);
    await resumePendingQuery();
    expect(searchClipboard).not.toHaveBeenCalled();
  });
});

const searchReturningIds = (...ids: string[]) =>
  vi.mocked(searchClipboard).mockResolvedValue({
    results: ids.map((id) => toResult(sampleEntry(id))),
    totalCandidates: ids.length,
    searchElapsedMs: 1,
    summaryElapsedMs: 0,
    totalElapsedMs: 1,
  });

describe('showing the palette again', () => {
  it('a same-query refresh still follows the selected entry', async () => {
    searchReturningIds('a', 'b', 'c');
    await runQuery('');
    selectByIndex(1);
    // A capture lands on top: the cursor keeps pointing at `b`.
    searchReturningIds('new', 'a', 'b', 'c');
    await runQuery('');
    expect(searchState.selectedIndex).toBe(2);
  });

  it('a reopen search lands on the first row even for the same query', async () => {
    searchReturningIds('a', 'b', 'c');
    await runQuery('');
    selectByIndex(2);
    searchReturningIds('new', 'a', 'b', 'c');
    await runQuery('', { cursorToTop: true });
    expect(searchState.selectedIndex).toBe(0);
    expect(currentSelection()?.id).toBe('new');
  });

  it('a refresh that supersedes the reopen search still lands on the first row', async () => {
    searchReturningIds('a', 'b', 'c');
    await runQuery('');
    selectByIndex(2);
    let resolveReopen: ((value: Awaited<ReturnType<typeof searchClipboard>>) => void) | undefined;
    vi.mocked(searchClipboard).mockReturnValueOnce(
      new Promise((resolve) => {
        resolveReopen = resolve;
      }),
    );
    const reopen = runQuery('', { cursorToTop: true });
    searchReturningIds('new', 'a', 'b', 'c');
    const refresh = runQuery('');
    resolveReopen?.({
      results: ['a', 'b', 'c'].map((id) => toResult(sampleEntry(id))),
      totalCandidates: 3,
      searchElapsedMs: 1,
      summaryElapsedMs: 0,
      totalElapsedMs: 1,
    });
    await Promise.all([reopen, refresh]);
    expect(currentSelection()?.id).toBe('new');
  });

  it('moving the cursor before the reopen search lands keeps the picked row', async () => {
    searchReturningIds('a', 'b', 'c');
    await runQuery('');
    let resolveReopen: ((value: Awaited<ReturnType<typeof searchClipboard>>) => void) | undefined;
    vi.mocked(searchClipboard).mockReturnValueOnce(
      new Promise((resolve) => {
        resolveReopen = resolve;
      }),
    );
    const reopen = runQuery('', { cursorToTop: true });
    selectByIndex(1);
    resolveReopen?.({
      results: ['new', 'a', 'b', 'c'].map((id) => toResult(sampleEntry(id))),
      totalCandidates: 4,
      searchElapsedMs: 1,
      summaryElapsedMs: 0,
      totalElapsedMs: 1,
    });
    await reopen;
    expect(currentSelection()?.id).toBe('b');
  });

  it('only the reopen search resets the cursor; later refreshes follow it again', async () => {
    searchReturningIds('a', 'b');
    await runQuery('', { cursorToTop: true });
    selectByIndex(1);
    searchReturningIds('new', 'a', 'b');
    await runQuery('');
    expect(currentSelection()?.id).toBe('b');
  });

  it('a failed reopen search does not reset a later refresh', async () => {
    searchReturningIds('a', 'b');
    await runQuery('');
    vi.mocked(searchClipboard).mockRejectedValueOnce({
      code: 'storage_error',
      message: 'boom',
      recoverable: true,
    });
    await runQuery('', { cursorToTop: true });
    selectByIndex(1);
    searchReturningIds('new', 'a', 'b');
    await runQuery('');
    expect(currentSelection()?.id).toBe('b');
  });

  it('resuming moves the cursor to the first row', async () => {
    searchReturningIds('a', 'b', 'c');
    await runQuery('same');
    selectByIndex(2);
    vi.mocked(searchClipboard).mockClear();

    await resumePendingQuery();

    expect(searchClipboard).not.toHaveBeenCalled();
    expect(searchState.selectedIndex).toBe(0);
  });

  it('resuming a query that still has to run lands on its first row', async () => {
    searchReturningIds('a', 'b', 'c');
    await runQuery('same');
    selectByIndex(2);
    // A capture refresh was still in flight when the palette was shown again.
    let resolveRefresh: ((value: Awaited<ReturnType<typeof searchClipboard>>) => void) | undefined;
    vi.mocked(searchClipboard).mockReturnValueOnce(
      new Promise((resolve) => {
        resolveRefresh = resolve;
      }),
    );
    const refresh = runQuery('same');
    searchReturningIds('new', 'a', 'b', 'c');

    const resumed = resumePendingQuery();
    resolveRefresh?.({
      results: ['a', 'b', 'c'].map((id) => toResult(sampleEntry(id))),
      totalCandidates: 3,
      searchElapsedMs: 1,
      summaryElapsedMs: 0,
      totalElapsedMs: 1,
    });
    await Promise.all([refresh, resumed]);

    expect(currentSelection()?.id).toBe('new');
  });
});

describe('selection helpers', () => {
  beforeEach(() => {
    searchState.results = [sampleEntry('a'), sampleEntry('b'), sampleEntry('c')].map(toResult);
    searchState.selectedIndex = 0;
  });

  it('selectNext wraps to the start past the end', () => {
    selectNext();
    selectNext();
    expect(searchState.selectedIndex).toBe(2);
    selectNext();
    expect(searchState.selectedIndex).toBe(0);
  });

  it('selectPrev wraps to the end from the start', () => {
    selectPrev();
    expect(searchState.selectedIndex).toBe(2);
  });

  it('selectFirst and selectLast jump to the bounds', () => {
    selectLast();
    expect(searchState.selectedIndex).toBe(2);
    selectFirst();
    expect(searchState.selectedIndex).toBe(0);
  });

  it('selectByIndex ignores out-of-range targets', () => {
    selectByIndex(99);
    expect(searchState.selectedIndex).toBe(0);
    selectByIndex(-1);
    expect(searchState.selectedIndex).toBe(0);
    selectByIndex(2);
    expect(searchState.selectedIndex).toBe(2);
  });

  it('currentSelection returns the entry at the active index', () => {
    selectByIndex(1);
    expect(currentSelection()?.id).toBe('b');
  });

  it('selectNext on an empty list is a noop', () => {
    searchState.results = [];
    searchState.selectedIndex = 0;
    selectNext();
    selectPrev();
    selectLast();
    expect(searchState.selectedIndex).toBe(0);
  });
});

describe('action helpers', () => {
  beforeEach(() => {
    searchState.results = [sampleEntry('a'), { ...sampleEntry('b'), pinned: true }].map(toResult);
    searchState.selectedIndex = 0;
  });

  it('copySelection forwards the selected id to copyEntry', async () => {
    selectByIndex(1);
    await copySelection();
    expect(copyEntryCmd).toHaveBeenCalledWith('b', undefined);
  });

  it('action helpers are noops outside of Tauri', async () => {
    vi.mocked(isTauri).mockReturnValue(false);
    await confirmSelection();
    await copySelection();
    await togglePinSelection();
    await deleteSelection();
    expect(pasteEntryCmd).not.toHaveBeenCalled();
    expect(copyEntryCmd).not.toHaveBeenCalled();
    expect(pinEntryCmd).not.toHaveBeenCalled();
    expect(deleteEntryCmd).not.toHaveBeenCalled();
  });
});

describe('hydratePreview', () => {
  it('loads the selected entry preview and suppresses stale responses', async () => {
    let resolveA: ((value: EntryPreviewDto) => void) | undefined;
    vi.mocked(getEntryPreview)
      .mockReturnValueOnce(
        new Promise((resolve) => {
          resolveA = resolve;
        }),
      )
      .mockResolvedValueOnce({
        id: 'b',
        kind: 'text',
        title: null,
        previewText: 'preview b',
        body: { type: 'text', text: 'preview b' },
        metadata: {
          byteCount: 9,
          charCount: 9,
          lineCount: 1,
          truncated: false,
          sensitive: false,
          fullContentAvailable: true,
        },
      });

    const first = hydratePreview('a');
    const second = hydratePreview('b');
    expect(resolveA).toBeDefined();
    resolveA?.({
      id: 'a',
      kind: 'text',
      title: null,
      previewText: 'preview a',
      body: { type: 'text', text: 'preview a' },
      metadata: {
        byteCount: 9,
        charCount: 9,
        lineCount: 1,
        truncated: false,
        sensitive: false,
        fullContentAvailable: true,
      },
    });
    await Promise.all([first, second]);

    expect(previewState.entryId).toBe('b');
    expect(previewState.preview?.previewText).toBe('preview b');
  });
});

const toResult = (entry: ReturnType<typeof sampleEntry>): SearchResultDto => ({
  id: entry.id,
  kind: entry.kind,
  preview: entry.preview,
  score: entry.score,
  createdAt: entry.createdAt,
  pinned: entry.pinned,
  sensitivity: entry.sensitivity,
  rankReasons: [...entry.rankReasons],
  representationSummary: [],
});
