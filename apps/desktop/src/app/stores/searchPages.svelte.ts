// Everything that changes the list on screen without a new search: reading
// further pages, and bringing the listed rows up to date after an entry
// changed.
//
// A list keeps its order until the next search. Further rows come from an
// order the backend fixed once, and a change is picked up by reading the
// listed rows again by id, so no row jumps, repeats or goes missing while the
// user reads on. The recent listing also gets new copies at its top.

import { refreshSearchRows, searchClipboard, searchNext, searchRest } from '../lib/commands';
import { describeError, isNotFoundError } from '../lib/errors';
import { isTauri } from '../lib/tauri';
import type { SearchCursor, SearchPage, SearchResultDto } from '../lib/types';
import { isPaletteSessionCurrent, paletteSessionToken } from './paletteSession.svelte';
import { multiSelectState } from './searchMultiSelect.svelte';
import {
  type AppliedList,
  applyResults,
  MAX_LISTED_PINS,
  RESULT_PAGE_SIZE,
  runQuery,
  searchState,
  settledList,
  visiblePinnedCount,
} from './searchQuery.svelte';
import { settingsState } from './settings.svelte';

// Rows read each time the user nears the end of the list.
const PAGE_SIZE = 100;
// Rows re-read in one request; the backend takes up to 200.
const REFRESH_BATCH = 100;
// Rows away from the view re-read before the list is updated with them. Each
// update walks the whole list, so a long one is not updated per request.
const SWEEP_BATCH = 2000;

const isRecentListing = (list: AppliedList): boolean => list.request.query === '';
const isSectioned = (list: AppliedList): boolean => list.request.pinnedSection === true;

const historyRows = (): SearchResultDto[] => searchState.results.slice(visiblePinnedCount());

// Current rows by id; an id without one is gone from the list.
type CurrentRows = Map<string, SearchResultDto>;

const readRows = async (
  list: AppliedList,
  rows: readonly { id: string }[],
): Promise<CurrentRows> => {
  const current: CurrentRows = new Map();
  for (let at = 0; at < rows.length; at += REFRESH_BATCH) {
    const ids = rows.slice(at, at + REFRESH_BATCH).map((row) => row.id);
    // One at a time: other searches share the backend's connections.
    // oxlint-disable-next-line no-await-in-loop
    for (const row of await refreshSearchRows(list.request, ids)) current.set(row.id, row);
  }
  return current;
};

const withCurrentRows = (rows: SearchResultDto[], current: CurrentRows): SearchResultDto[] =>
  rows.flatMap((row) => {
    const now = current.get(row.id);
    // Why the row matched is settled by the search, not by this read.
    return now ? [{ ...now, score: row.score, rankReasons: row.rankReasons }] : [];
  });

const show = (list: AppliedList, pinned: SearchResultDto[], history: SearchResultDto[]): void =>
  applyResults([...pinned, ...history], list.request.query, isSectioned(list));

// --- Further pages ---

let cursor: { version: number; at: SearchCursor } | undefined;
// Version of the list a page is being read for.
let loading: number | undefined;

/// Whether more rows can be read past the ones listed.
export const canLoadMoreResults = (): boolean => searchState.more;

/// Whether the list ends before the matches do: too many entries match to
/// order them all, and the ones it could order are listed.
export const resultLimitReached = (): boolean => !searchState.more && searchState.truncated;

// `wanted` tells whether the list is still the one on screen: once the palette
// was hidden or searched for something else, the backend dropped the order on
// purpose and must not be asked for a new one.
const readPage = async (list: AppliedList, wanted: () => boolean): Promise<SearchPage> => {
  if (cursor?.version === list.version) {
    try {
      return await searchNext(cursor.at, PAGE_SIZE);
    } catch (err) {
      // The backend let go of this order: have it work out a new one, past the
      // rows already listed.
      if (!isNotFoundError(err) || !wanted()) throw err;
    }
  }
  const listed = historyRows().map((row) => row.id);
  return searchRest(list.request, listed, PAGE_SIZE);
};

/// Read the next rows and add them to the end of the list. Does nothing while
/// a page is on its way or a search is about to replace the list, and an
/// answer that arrives after the list was replaced is dropped.
export const loadMoreResults = async (): Promise<void> => {
  const list = settledList();
  if (!list || !searchState.more || loading === list.version) return;
  loading = list.version;
  searchState.pageFailed = false;
  const token = paletteSessionToken();
  const shown = (): boolean => isPaletteSessionCurrent(token);
  const wanted = (): boolean => shown() && settledList()?.version === list.version;
  let changesBefore = changes;
  try {
    const page = await readPage(list, wanted);
    let rows = page.results;
    // An entry changed while the page was read, which may have been before the
    // change: a row that has become secret since must not show its old text.
    while (wanted() && rows.length > 0 && changesBefore !== changes) {
      changesBefore = changes;
      // Each round answers for the changes up to its start.
      // oxlint-disable-next-line no-await-in-loop
      rows = withCurrentRows(rows, await readRows(list, rows));
    }
    if (!wanted()) return;
    const listed = new Set([...searchState.pinned, ...searchState.results].map((row) => row.id));
    const added = rows.filter((row) => !listed.has(row.id));
    cursor = page.next === null ? undefined : { version: list.version, at: page.next };
    searchState.more = page.next !== null;
    searchState.truncated = page.truncated;
    searchState.paged = true;
    show(list, searchState.pinned, [...historyRows(), ...added]);
  } catch {
    if (wanted()) searchState.pageFailed = true;
  } finally {
    if (loading === list.version) loading = undefined;
  }
};

// --- Changes to listed entries ---

// Bumped by every change, so a page read across one can be told.
let changes = 0;
// The list the pending work below belongs to; a new search answers all of it.
let pendingFor: number | undefined;
// The recent listing's first page has to be read again.
let topDue = false;
// Entries known to have changed, and rows that may have. The former are read
// first, then the rows in view, then the rest: a change that names no entry can
// be a deletion, so no row is left as it was for the user to scroll to.
const changed = new Set<string>();
const stale = new Set<string>();
let visible = { first: 0, end: 0 };
let catchingUp: Promise<void> | undefined;
// Shown while listed rows could not be brought up to date.
let catchUpError: string | undefined;

/// An entry changed: bring the list up to date. `ids` names the entries when
/// they are known; without it any listed row may have changed. Resolves once
/// the list is current, or could not be read.
export const refreshCurrent = async (ids?: readonly string[]): Promise<void> => {
  changes += 1;
  const list = settledList();
  const searchAgain =
    searchState.results.length === 0 || (list && isRecentListing(list) && !searchState.paged);
  if (!isTauri() || !list || searchAgain) {
    // Nothing on screen has an order to keep, or it is one page of the recent
    // listing: searching again shows the list as it is now.
    await runQuery(searchState.query);
    return;
  }
  forgetOtherLists(list);
  searchState.errorMessage = undefined;
  topDue = isRecentListing(list);
  if (ids) for (const id of ids) changed.add(id);
  else for (const row of [...searchState.pinned, ...searchState.results]) stale.add(row.id);
  await catchUp();
};

/// The rows in (or close to) view, as indices into the list.
export const noteVisibleRows = (first: number, end: number): void => {
  visible = { first, end };
  if (stale.size > 0) void catchUp();
};

const forgetOtherLists = (list: AppliedList): void => {
  if (pendingFor === list.version) return;
  pendingFor = list.version;
  topDue = false;
  changed.clear();
  stale.clear();
};

// One pass at a time, so an older answer never lands on top of a newer one.
// Work added while it runs is done before it ends.
const catchUp = (): Promise<void> => {
  catchingUp ??= runCatchUp();
  return catchingUp;
};

const catchUpFailed = (err: unknown): void => {
  // A search under way answers for the list itself.
  if (!settledList()) return;
  catchUpError = describeError(err);
  searchState.errorMessage = catchUpError;
};

const caughtUp = (): void => {
  if (catchUpError !== undefined && searchState.errorMessage === catchUpError) {
    searchState.errorMessage = undefined;
  }
  catchUpError = undefined;
};

const runCatchUp = async (): Promise<void> => {
  // Not before the caller has stored this promise.
  await Promise.resolve();
  try {
    for (;;) {
      const list = settledList();
      if (!list) return;
      forgetOtherLists(list);
      if (topDue) {
        // Sequential by design; see above.
        // oxlint-disable-next-line no-await-in-loop
        await refreshTop(list);
        continue;
      }
      const batch = nextBatch();
      if (batch.length === 0) {
        caughtUp();
        return;
      }
      // oxlint-disable-next-line no-await-in-loop
      await rereadRows(list, batch);
    }
  } catch (err) {
    // The rows stay marked, so the next change, scroll or action tries again.
    catchUpFailed(err);
  } finally {
    catchingUp = undefined;
  }
};

// The rows the next action would use.
const actedRows = (): string[] => {
  const selected = searchState.results[searchState.selectedIndex];
  return [...(selected ? [selected.id] : []), ...multiSelectState.selected];
};

/// Bring the selected rows up to date before an action uses them, ahead of any
/// others still waiting. Returns whether they are: one that could not be read
/// may be deleted, or hold something else than the list shows.
export const settleActedRows = async (): Promise<boolean> => {
  for (;;) {
    const due = actedRows().filter((id) => changed.has(id) || stale.has(id));
    if (due.length === 0) return true;
    const list = settledList();
    if (!list) return false;
    // Marks left from a list that was replaced since.
    if (pendingFor !== list.version) return true;
    try {
      // Until no change came in between.
      // oxlint-disable-next-line no-await-in-loop
      await rereadRows(list, due.slice(0, REFRESH_BATCH));
    } catch (err) {
      catchUpFailed(err);
      return false;
    }
    // The user typed on meanwhile, or the search for what is left failed.
    if (!settledList()) return false;
  }
};

const nextBatch = (): string[] => {
  if (changed.size > 0) {
    const rows = [...searchState.pinned, ...searchState.results];
    const listed = new Set(rows.map((row) => row.id));
    for (const id of changed) if (!listed.has(id)) changed.delete(id);
  }
  if (changed.size > 0) return [...changed].slice(0, REFRESH_BATCH);
  const near = searchState.results.slice(visible.first, visible.end).map((row) => row.id);
  // What the next action would use counts as in view, wherever it is.
  const first = [...new Set([...near, ...actedRows()])].filter((id) => stale.has(id));
  return first.length > 0 ? first.slice(0, REFRESH_BATCH) : [...stale].slice(0, SWEEP_BATCH);
};

const sameRows = (before: SearchResultDto[], after: SearchResultDto[]): boolean =>
  before.length === after.length &&
  before.every((row, i) => JSON.stringify(row) === JSON.stringify(after[i]));

const rereadRows = async (list: AppliedList, batch: string[]): Promise<void> => {
  const changesBefore = changes;
  const current = await readRows(
    list,
    batch.map((id) => ({ id })),
  );
  // Changed again since: this answer may be from before that, so ask once more
  // rather than drop a row that is back by now.
  if (settledList()?.version !== list.version || changesBefore !== changes) return;
  for (const id of batch) {
    changed.delete(id);
    stale.delete(id);
  }
  const asked = new Set(batch);
  const update = (rows: SearchResultDto[]): SearchResultDto[] =>
    rows.flatMap((row) => (asked.has(row.id) ? withCurrentRows([row], current) : [row]));
  const listed = [...searchState.pinned, ...historyRows()].filter((row) => asked.has(row.id));
  // Most rows a change may have touched turn out as they were.
  if (sameRows(listed, update(listed))) return;
  const history = update(historyRows());
  if (history.length === 0 && searchState.more) {
    // Every listed row is gone, but not every match: search again for those.
    await runQuery(searchState.query);
    return;
  }
  show(list, update(searchState.pinned), history);
};

const time = (row: SearchResultDto): number => Date.parse(row.createdAt);

// Read the first page of the recent listing again and lay it over the rows
// already there: new and re-copied entries come first, the rest follows as it
// was.
const refreshTop = async (list: AppliedList): Promise<void> => {
  const changesBefore = changes;
  const { results } = await searchClipboard({ ...list.request, limit: RESULT_PAGE_SIZE });
  // Changed again since: `topDue` stays, so the page is read once more.
  if (settledList()?.version !== list.version || changesBefore !== changes) return;
  topDue = false;
  const pinned = isSectioned(list) ? results.filter((row) => row.pinned) : [];
  const top = isSectioned(list) ? results.filter((row) => !row.pinned) : results;
  const placed = new Set([...pinned, ...top].map((row) => row.id));
  for (const id of placed) {
    changed.delete(id);
    stale.delete(id);
  }
  const before = historyRows();
  if (top.length < RESULT_PAGE_SIZE) {
    // That is the whole history now.
    searchState.more = false;
    searchState.truncated = false;
    show(list, pinned, top);
    return;
  }
  const last = top.at(-1);
  const byRecency = settingsState.settings?.recentOrder !== 'by_use_count';
  if (byRecency && last && before[0] && time(last) > time(before[0])) {
    // More than a page arrived at once, so rows are missing in between.
    await runQuery(searchState.query);
    return;
  }
  const rest = before.filter((row) => !placed.has(row.id));
  if (pinned.length < MAX_LISTED_PINS) {
    // An entry that left the pins goes back to its place in the history. Past
    // the rows read so far, a later page brings it. By use count its place
    // cannot be told and that page may be behind us, so it goes to the end of
    // the rows rather than missing.
    for (const row of searchState.pinned) {
      if (placed.has(row.id)) continue;
      const at = byRecency ? rest.findIndex((other) => time(other) < time(row)) : -1;
      if (at < 0 && byRecency && searchState.more) continue;
      rest.splice(at < 0 ? rest.length : at, 0, { ...row, pinned: false });
      // It may just as well have been deleted.
      changed.add(row.id);
    }
  }
  show(list, pinned, [...top, ...rest]);
};

/// Test-only reset, alongside `resetSearchRuntimeForTest`.
export const resetSearchPagesForTest = (): void => {
  cursor = undefined;
  loading = undefined;
  pendingFor = undefined;
  topDue = false;
  changed.clear();
  stale.clear();
  visible = { first: 0, end: 0 };
  catchingUp = undefined;
  catchUpError = undefined;
};
