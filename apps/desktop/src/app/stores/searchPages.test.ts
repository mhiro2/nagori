import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../lib/tauri', async () => (await import('../test-helpers/moduleMocks')).tauriMock());

vi.mock('../lib/commands', async () =>
  (await import('../test-helpers/moduleMocks')).commandsMock(),
);

import { refreshSearchRows, searchClipboard, searchNext, searchRest } from '../lib/commands';
import { isTauri } from '../lib/tauri';
import type {
  AppSettings,
  SearchCursor,
  SearchPage,
  SearchRequest,
  SearchResultDto,
} from '../lib/types';
import { sampleSearchResult } from '../test-helpers/fixtures';
import { endPaletteSession } from './paletteSession.svelte';
import { clearMultiSelect } from './searchMultiSelect.svelte';
import {
  canLoadMoreResults,
  loadMoreResults,
  noteVisibleRows,
  refreshCurrent,
  resetSearchPagesForTest,
  resultLimitReached,
  settleActedRows,
} from './searchPages.svelte';
import {
  resetSearchRuntimeForTest,
  RESULT_PAGE_SIZE,
  resumePendingQuery,
  runQuery,
  searchState,
} from './searchQuery.svelte';
import { selectNext } from './searchSelection';
import { settingsState } from './settings.svelte';

// A small stand-in for the backend: a history in recency order, and one
// continued search whose order is fixed when it starts.
let history: SearchResultDto[] = [];
let session: { id: number; order: string[] } | undefined;
let sessions = 0;
let clock = 0;

const entry = (id: string, overrides: Partial<SearchResultDto> = {}): SearchResultDto => {
  clock += 1000;
  return sampleSearchResult({
    id,
    preview: `needle ${id}`,
    createdAt: new Date(clock).toISOString(),
    ...overrides,
  });
};

// Oldest first in, newest first out.
const seed = (count: number): void => {
  history = [];
  for (let n = count - 1; n >= 0; n -= 1) history.unshift(entry(`e${n}`));
};
const change = (id: string, overrides: Partial<SearchResultDto>): void => {
  history = history.map((row) => (row.id === id ? { ...row, ...overrides } : row));
};
const remove = (id: string): void => {
  history = history.filter((row) => row.id !== id);
};

const listed = (request: SearchRequest, row: SearchResultDto): boolean =>
  request.pinnedSection !== true || !row.pinned;

const page = (request: SearchRequest, at: SearchCursor, count: number): SearchPage => {
  const order = session?.order ?? [];
  const ids = order.slice(at.offset, at.offset + count);
  const end = at.offset + ids.length;
  return {
    results: ids.flatMap((id) => history.filter((row) => row.id === id && listed(request, row))),
    next: end < order.length ? { session: at.session, offset: end } : null,
    truncated: false,
  };
};

const ids = (): string[] => searchState.results.map((row) => row.id);
const reread = (): string[] => vi.mocked(refreshSearchRows).mock.calls.flatMap((call) => call[1]);
const loadAll = async (): Promise<void> => {
  while (canLoadMoreResults()) {
    // Each page follows from the one before.
    // oxlint-disable-next-line no-await-in-loop
    await loadMoreResults();
  }
};

const openPaged = async (count: number): Promise<void> => {
  seed(count);
  await runQuery('');
  await loadAll();
  expect(searchState.paged).toBe(true);
};

const deferred = <T>(): {
  promise: Promise<T>;
  resolve: (value: T) => void;
  reject: (reason: unknown) => void;
} => {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((onResolve, onReject) => {
    resolve = onResolve;
    reject = onReject;
  });
  return { promise, resolve, reject };
};

beforeEach(() => {
  vi.mocked(isTauri).mockReturnValue(true);
  clock = Date.UTC(2026, 0, 1);
  session = undefined;
  let request: SearchRequest = { query: '' };
  vi.mocked(searchClipboard).mockImplementation(async (asked) => {
    const pins = asked.pinnedSection === true ? history.filter((row) => row.pinned) : [];
    const rows = history.filter((row) => listed(asked, row)).slice(0, asked.limit);
    return {
      results: [...pins, ...rows],
      totalCandidates: rows.length,
      searchElapsedMs: 0,
      summaryElapsedMs: 0,
      totalElapsedMs: 0,
    };
  });
  vi.mocked(searchRest).mockImplementation(async (asked, have, count) => {
    request = asked;
    sessions += 1;
    const known = new Set(have);
    session = {
      id: sessions,
      order: history.map((row) => row.id).filter((id) => !known.has(id)),
    };
    return page(request, { session: sessions, offset: 0 }, count);
  });
  vi.mocked(searchNext).mockImplementation(async (cursor, count) => {
    // A plain object, the way `CommandError` arrives.
    if (session?.id !== cursor.session) throw { code: 'not_found', message: 'gone' };
    return page(request, cursor, count);
  });
  vi.mocked(refreshSearchRows).mockImplementation(async (_request, asked) =>
    asked.flatMap((id) => history.filter((row) => row.id === id)),
  );
});

afterEach(() => {
  clearMultiSelect();
  resetSearchRuntimeForTest();
  resetSearchPagesForTest();
  searchState.query = '';
  searchState.appliedQuery = '';
  searchState.results = [];
  searchState.selectedIndex = 0;
  searchState.errorMessage = undefined;
  searchState.more = false;
  searchState.paged = false;
  searchState.truncated = false;
  searchState.pageFailed = false;
  vi.clearAllMocks();
});

describe('further pages', () => {
  it.each(['', 'needle'])('lists every match of %j once, in order', async (query) => {
    seed(437);
    await runQuery(query);
    expect(ids()).toHaveLength(RESULT_PAGE_SIZE);
    expect(searchRest).not.toHaveBeenCalled();

    await loadAll();
    expect(ids()).toEqual(history.map((row) => row.id));
    expect(searchRest).toHaveBeenCalledOnce();
    expect(resultLimitReached()).toBe(false);
  });

  it('has nothing to add to a page that did not fill up', async () => {
    seed(3);
    await runQuery('needle');
    expect(canLoadMoreResults()).toBe(false);
    await loadMoreResults();
    expect(searchRest).not.toHaveBeenCalled();
  });

  it('says when too many entries matched to list them all', async () => {
    seed(80);
    await runQuery('needle');
    vi.mocked(searchRest).mockResolvedValueOnce({ results: [], next: null, truncated: true });
    await loadMoreResults();
    expect(canLoadMoreResults()).toBe(false);
    expect(resultLimitReached()).toBe(true);
  });

  it('drops a page that arrives after the query changed', async () => {
    seed(200);
    await runQuery('needle');
    const late = deferred<SearchPage>();
    vi.mocked(searchRest).mockReturnValueOnce(late.promise);
    const loading = loadMoreResults();

    seed(4);
    await runQuery('other');
    late.resolve({ results: [entry('stray')], next: null, truncated: false });
    await loading;
    expect(ids()).toEqual(['e0', 'e1', 'e2', 'e3']);
    expect(searchState.paged).toBe(false);
  });

  it('keeps the list when a page fails, and reads the same page on retry', async () => {
    seed(400);
    await runQuery('needle');
    await loadMoreResults();
    const before = ids();
    vi.mocked(searchNext).mockRejectedValueOnce({ code: 'storage_error', message: 'busy' });
    await loadMoreResults();
    expect(searchState.pageFailed).toBe(true);
    expect(searchState.errorMessage).toBeUndefined();
    expect(ids()).toEqual(before);

    await loadAll();
    expect(searchState.pageFailed).toBe(false);
    expect(ids()).toEqual(history.map((row) => row.id));
  });

  it('starts over behind the listed rows when the backend dropped the order', async () => {
    seed(400);
    await runQuery('needle');
    await loadMoreResults();
    session = undefined;
    await loadAll();
    expect(searchRest).toHaveBeenCalledTimes(2);
    expect(ids()).toEqual(history.map((row) => row.id));
  });

  it('reads on instead of wrapping around at the last listed row', async () => {
    seed(120);
    await runQuery('needle');
    searchState.selectedIndex = RESULT_PAGE_SIZE - 1;
    selectNext();
    expect(searchState.selectedIndex).toBe(RESULT_PAGE_SIZE - 1);
    await vi.waitFor(() => expect(ids()).toHaveLength(120));
    selectNext();
    expect(searchState.selectedIndex).toBe(RESULT_PAGE_SIZE);
  });

  it('never shows the old text of an entry that changed while its page was read', async () => {
    seed(120);
    await runQuery('needle');
    const late = deferred<SearchPage>();
    const current = deferred<SearchResultDto[]>();
    vi.mocked(searchRest).mockReturnValueOnce(late.promise);
    const loading = loadMoreResults();
    const outdated = history.slice(RESULT_PAGE_SIZE);
    change('e60', { sensitivity: 'Secret', preview: '••••' });
    await refreshCurrent(['e60']);
    vi.mocked(refreshSearchRows).mockReturnValueOnce(current.promise);
    late.resolve({ results: outdated, next: null, truncated: false });
    await vi.waitFor(() => expect(refreshSearchRows).toHaveBeenCalled());
    expect(ids()).toHaveLength(RESULT_PAGE_SIZE);
    current.resolve(history.slice(RESULT_PAGE_SIZE));
    await loading;
    expect(ids()).toHaveLength(120);
    expect(searchState.results[60]?.preview).toBe('••••');
  });

  it('does not order the search anew once another one began', async () => {
    seed(400);
    await runQuery('needle');
    await loadMoreResults();
    const gone = deferred<SearchPage>();
    vi.mocked(searchNext).mockReturnValueOnce(gone.promise);
    const reading = loadMoreResults();
    await runQuery('other');
    gone.reject({ code: 'not_found', message: 'gone' });
    await reading;
    expect(searchRest).toHaveBeenCalledOnce();
    expect(searchState.pageFailed).toBe(false);
  });

  it('does not order the search anew once the palette was hidden', async () => {
    seed(400);
    await runQuery('needle');
    await loadMoreResults();
    const before = ids();
    session = undefined;
    const loading = loadMoreResults();
    endPaletteSession();
    await loading;
    expect(searchRest).toHaveBeenCalledOnce();
    expect(ids()).toEqual(before);
    expect(searchState.pageFailed).toBe(false);
  });
});

describe('a change under a search', () => {
  it('reads only the changed entry and keeps the order', async () => {
    seed(300);
    await runQuery('needle');
    await loadAll();
    const before = ids();
    const searches = vi.mocked(searchClipboard).mock.calls.length;

    // The new text no longer matches; the row stays until the next search.
    change('e200', { preview: 'rewritten', pinned: true });
    await refreshCurrent(['e200']);
    expect(reread()).toEqual(['e200']);
    expect(vi.mocked(searchClipboard).mock.calls).toHaveLength(searches);
    expect(ids()).toEqual(before);
    expect(searchState.results[200]).toMatchObject({ preview: 'rewritten', pinned: true });
  });

  it('drops a deleted entry and leaves the cursor on its neighbour', async () => {
    seed(300);
    await runQuery('needle');
    await loadAll();
    searchState.selectedIndex = 200;
    remove('e200');
    await refreshCurrent(['e200']);
    expect(ids()).not.toContain('e200');
    expect(searchState.results[searchState.selectedIndex]?.id).toBe('e201');
  });

  it('ignores an entry that is not listed', async () => {
    seed(80);
    await runQuery('needle');
    history.unshift(entry('new'));
    await refreshCurrent(['new']);
    expect(refreshSearchRows).not.toHaveBeenCalled();
    expect(ids()[0]).toBe('e0');
  });

  it('reads the rows near the viewport first when the entry is unknown', async () => {
    seed(3000);
    await runQuery('needle');
    await loadAll();
    noteVisibleRows(1000, 1060);
    remove('e1010');
    remove('e2500');
    await refreshCurrent();
    // 60 in view and the selected one.
    const first = vi.mocked(refreshSearchRows).mock.calls[0]?.[1];
    expect(first).toHaveLength(61);
    expect(first).toContain('e1010');

    // The rest followed without being scrolled to, each row read once.
    expect(ids()).toEqual(history.map((row) => row.id));
    expect(reread().filter((id) => id === 'e2000')).toHaveLength(1);
  });

  it('reads the selected rows before an action, and refuses it when it cannot', async () => {
    seed(300);
    await runQuery('needle');
    await loadAll();
    searchState.selectedIndex = 200;
    vi.mocked(refreshSearchRows).mockRejectedValueOnce(new Error('busy'));
    remove('e200');
    await refreshCurrent();
    expect(ids()).toContain('e200');
    expect(searchState.errorMessage).toBeDefined();

    vi.mocked(refreshSearchRows).mockRejectedValueOnce(new Error('busy'));
    expect(await settleActedRows()).toBe(false);
    expect(await settleActedRows()).toBe(true);
    expect(ids()).not.toContain('e200');
  });

  it('refuses an action when another query was typed while its row was read', async () => {
    seed(80);
    await runQuery('needle');
    const background = deferred<SearchResultDto[]>();
    const own = deferred<SearchResultDto[]>();
    vi.mocked(refreshSearchRows)
      .mockReturnValueOnce(background.promise)
      .mockReturnValueOnce(own.promise);
    const current = history.slice(0, RESULT_PAGE_SIZE);
    const refresh = refreshCurrent();
    await vi.waitFor(() => expect(refreshSearchRows).toHaveBeenCalledOnce());
    const acting = settleActedRows();
    background.resolve(current);
    await refresh;
    vi.mocked(searchClipboard).mockReturnValueOnce(new Promise(() => undefined));
    void runQuery('other');
    own.resolve(current.slice(0, 1));
    expect(await acting).toBe(false);
  });

  it('takes the error down once the rows could be read', async () => {
    seed(80);
    await runQuery('needle');
    vi.mocked(refreshSearchRows).mockRejectedValueOnce(new Error('busy'));
    await refreshCurrent();
    expect(searchState.errorMessage).toBeDefined();
    noteVisibleRows(0, 10);
    await vi.waitFor(() => expect(searchState.errorMessage).toBeUndefined());
  });

  it('ends on the latest state when changes overlap', async () => {
    seed(80);
    await runQuery('needle');
    const first = deferred<SearchResultDto[]>();
    vi.mocked(refreshSearchRows).mockReturnValueOnce(first.promise);
    change('e3', { preview: 'one' });
    const outdated = history.filter((row) => row.id === 'e3');
    const earlier = refreshCurrent(['e3']);
    await vi.waitFor(() => expect(refreshSearchRows).toHaveBeenCalledOnce());
    change('e3', { preview: 'two' });
    const later = refreshCurrent(['e3']);
    first.resolve(outdated);
    await Promise.all([earlier, later]);
    expect(searchState.results[3]?.preview).toBe('two');
  });

  it('keeps a row that left the filters and came back while it was read', async () => {
    seed(80);
    await runQuery('needle');
    const first = deferred<SearchResultDto[]>();
    vi.mocked(refreshSearchRows).mockReturnValueOnce(first.promise);
    const earlier = refreshCurrent(['e3']);
    await vi.waitFor(() => expect(refreshSearchRows).toHaveBeenCalledOnce());
    const later = refreshCurrent(['e3']);
    first.resolve([]);
    await Promise.all([earlier, later]);
    expect(ids()[3]).toBe('e3');
  });

  it('goes on to the remaining matches once every listed row is gone', async () => {
    seed(80);
    await runQuery('needle');
    const listedIds = ids();
    for (const id of listedIds) remove(id);
    await refreshCurrent(listedIds);
    expect(ids()).toEqual(history.map((row) => row.id));
    expect(ids()).toHaveLength(30);
  });

  it('is retried by the next change when the rows could not be read', async () => {
    seed(80);
    await runQuery('needle');
    vi.mocked(refreshSearchRows).mockRejectedValueOnce(new Error('busy'));
    remove('e3');
    await refreshCurrent(['e3']);
    expect(ids()).toContain('e3');
    await refreshCurrent([]);
    expect(ids()).not.toContain('e3');
  });
});

describe('a change under a paged recent listing', () => {
  it('puts new and re-copied entries on top without losing any row', async () => {
    await openPaged(400);
    history.unshift(entry('new'));
    const copied = history.find((row) => row.id === 'e300')!;
    remove('e300');
    history.unshift({ ...copied, createdAt: entry('clock').createdAt });
    await refreshCurrent(['new']);
    expect(ids()).toEqual(history.map((row) => row.id));
    // A request id would announce a new search and end the one being paged.
    expect(vi.mocked(searchClipboard).mock.lastCall?.[0].requestId).toBeUndefined();
  });

  it('starts afresh when more than a page arrived at once', async () => {
    await openPaged(300);
    for (let n = 0; n < 70; n += 1) history.unshift(entry(`burst${n}`));
    await refreshCurrent();
    expect(ids()).toEqual(history.slice(0, RESULT_PAGE_SIZE).map((row) => row.id));
    await loadAll();
    expect(ids()).toEqual(history.map((row) => row.id));
  });

  it('moves an entry into the pins and back to its place', async () => {
    await openPaged(300);
    const before = ids();
    change('e200', { pinned: true });
    await refreshCurrent(['e200']);
    expect(searchState.pinned.map((row) => row.id)).toEqual(['e200']);
    expect(ids().filter((id) => id === 'e200')).toHaveLength(1);

    change('e200', { pinned: false });
    await refreshCurrent(['e200']);
    expect(searchState.pinned).toEqual([]);
    expect(ids()).toEqual(before);
  });

  it('drops a row deleted while the first page was read again', async () => {
    await openPaged(300);
    const outdated = history.slice(0, RESULT_PAGE_SIZE);
    const top = deferred<Awaited<ReturnType<typeof searchClipboard>>>();
    vi.mocked(searchClipboard).mockReturnValueOnce(top.promise);
    const earlier = refreshCurrent(['e0']);
    await vi.waitFor(() => expect(searchClipboard).toHaveBeenCalledTimes(2));
    remove('e10');
    const later = refreshCurrent(['e10']);
    top.resolve({
      results: outdated,
      totalCandidates: 0,
      searchElapsedMs: 0,
      summaryElapsedMs: 0,
      totalElapsedMs: 0,
    });
    await Promise.all([earlier, later]);
    expect(ids()).toEqual(history.map((row) => row.id));
  });

  it('keeps an unpinned entry listed when its place cannot be told', async () => {
    seed(400);
    // Listed by use count, where the oldest entry can rank among the first.
    settingsState.settings = { recentOrder: 'by_use_count' } as AppSettings;
    change('e399', { pinned: true });
    await runQuery('');
    await loadMoreResults();
    change('e399', { pinned: false });
    await refreshCurrent(['e399']);
    expect(ids().at(-1)).toBe('e399');
    settingsState.settings = undefined;
  });

  it('shows what is left after the history shrank to one page', async () => {
    await openPaged(300);
    history = history.slice(0, 5);
    await refreshCurrent();
    expect(ids()).toEqual(['e0', 'e1', 'e2', 'e3', 'e4']);
    expect(canLoadMoreResults()).toBe(false);
  });
});

describe('opening the palette again', () => {
  it.each(['', 'needle'])('searches %j afresh', async (query) => {
    seed(300);
    await runQuery(query);
    await loadAll();
    history.unshift(entry('new'));
    await resumePendingQuery();
    expect(ids()).toEqual(history.slice(0, RESULT_PAGE_SIZE).map((row) => row.id));
    expect(searchState.selectedIndex).toBe(0);
  });
});
