// Query state for the command palette: the typed query, the result list,
// loading/error indicators, and the throttle that paces keystrokes before
// they hit the Tauri `search_clipboard` command. When the runtime
// is missing — e.g. plain `vite dev` — the store falls back to a local
// sample fixture so the UI remains demo-able.

import { cancelSearch, searchClipboard } from '../lib/commands';
import { describeError } from '../lib/errors';
import { messages } from '../lib/i18n/index.svelte';
import { isTauri } from '../lib/tauri';
import type { SearchFilters, SearchMode, SearchRequest, SearchResultDto } from '../lib/types';
import { currentFilters, filterChoice } from './searchFilters.svelte';
import { multiSelectState, reconcileMultiSelect } from './searchMultiSelect.svelte';
import { settingsState } from './settings.svelte';

const fallbackFixture = (): SearchResultDto[] => [
  {
    id: 'fixture-1',
    kind: 'text',
    preview: messages().palette.fallback,
    score: 0,
    createdAt: new Date().toISOString(),
    pinned: false,
    sensitivity: 'Public',
    rankReasons: ['Recent'],
    representationSummary: [],
  },
];

// The palette fetches results a page at a time: the first search for a query
// asks for one page, and each "show more" grows the limit by another page up to
// the backend's hard cap (`MAX_RESULT_LIMIT` in nagori-core, mirrored by the
// Tauri command's clamp). The backend has no offset, so a larger page re-runs
// the same search with a bigger limit. That also widens the backend's candidate
// pool, so the re-ranked list is not strictly the old one with rows appended;
// see `loadMoreResults` for how the cursor and focus cope with that.
export const RESULT_PAGE_SIZE = 50;
export const MAX_RESULT_LIMIT = 200;

type SearchState = {
  query: string;
  // The query that the entries currently in `results` were produced for. Unlike
  // `query` (which `scheduleQuery` updates on the keystroke, possibly before the
  // throttled search runs), this only changes when a result set is actually applied — so
  // consumers can tell a genuinely new search (scroll the list to the top) from
  // a same-query refresh such as a pin toggle, delete, or clipboard capture
  // (leave the scroll position alone) without racing the throttle.
  appliedQuery: string;
  // The rows on screen, in order. For the recent listing with no filters the
  // pinned entries are a section of their own (`pinned`), placed ahead of the
  // history only while `pinnedExpanded`: the first `pinnedPreviewRows()` of
  // them, or all of them once `pinnedShowAll`.
  results: SearchResultDto[];
  // Pinned entries of a sectioned recent listing; empty for any other list.
  pinned: SearchResultDto[];
  pinnedExpanded: boolean;
  pinnedShowAll: boolean;
  // How many pins lead `results` right now. Kept as state rather than derived
  // from the settings: the row count can change after the list was laid out,
  // and the pin / history boundary must follow the list on screen.
  pinnedShown: number;
  // The `limit` the on-screen `results` were requested with. A result set that
  // fills it may have more matches behind it, which is what the "show more"
  // footer keys off.
  resultLimit: number;
  selectedIndex: number;
  loading: boolean;
  errorMessage: string | undefined;
  lastElapsedMs: number | undefined;
  // The on-screen results came from the full-history search the empty state
  // offers when the fast search finds nothing.
  fullHistory: boolean;
  // Bumped whenever a result set for a different query or filter set is
  // applied. Background refreshes and paging keep it, so the palette can
  // announce a new result count without re-announcing every capture.
  resultScopeVersion: number;
};

export const searchState = $state<SearchState>({
  query: '',
  appliedQuery: '',
  results: [],
  pinned: [],
  pinnedExpanded: false,
  pinnedShowAll: false,
  pinnedShown: 0,
  resultLimit: RESULT_PAGE_SIZE,
  selectedIndex: 0,
  loading: false,
  errorMessage: undefined,
  lastElapsedMs: undefined,
  fullHistory: false,
  resultScopeVersion: 0,
});

// Latest-only search queue. The palette fires a backend search per throttled
// keystroke; on a large history a single search can outlast the throttle
// interval, so without coalescing a fast typist stacks several concurrent SQLite
// scans whose results are all discarded but one. We keep at most one search in
// flight and remember only the most recent request that arrived while it was
// running — intermediate keystrokes' searches never reach the backend. When a
// request queues behind a running search, that search is cancelled on the
// backend (by its ticket) so a slow query does not hold up the newer one. The
// `inflight` ticket still tags every run so a late response (e.g. one that
// resolves after the palette moved on) is dropped as defense-in-depth.
let inflight = 0;
let searchRunning = false;
let queuedSearch: { request: SearchRequest; resolve: () => void } | undefined;
// Ticket of the most recently *applied* result set. Advanced only when a
// search actually publishes its results (the freshest branch below), never on
// failure or supersede. `appliedTicket === inflight` therefore means "the
// latest search initiated — for whatever query *and* filters — succeeded and is
// what's on screen", which is the precise gate `flushPendingQuery` needs: a
// failed re-search (even one that keeps the same query string after a filter
// change) leaves `appliedTicket` behind `inflight`, so an action can tell the
// displayed list is stale rather than trusting a query-string match.
let appliedTicket = 0;
// Set by a search that must land with the cursor on the first row (see
// `nextSelectedIndex`) until a result set applies, the latest search fails, or
// the user moves the cursor.
let cursorToTopPending = false;

/// The user moved the cursor themselves, so a reopen search still on its way
/// must not pull it back to the top: the next Enter has to act on the row they
/// picked, which a same-query refresh follows by id like any other.
export const releaseCursorToTop = (): void => {
  cursorToTopPending = false;
};

// Pace keystrokes before they hit `searchClipboard` with a leading-edge
// throttle. A keystroke after a quiet spell searches at once, so the first
// character never waits; keystrokes that land inside the interval after a
// search started collapse into one trailing search for the latest text, fired
// when the interval ends. A trailing debounce instead held *every* keystroke
// back by its whole window, and with the backend answering in a few
// milliseconds that wait was most of the latency the user saw. The interval
// still bounds how often a fast typist or a held Backspace reaches the backend,
// and the latest-only queue below cancels any search that is overtaken anyway.
const SEARCH_THROTTLE_MS = 50;
// Armed for `SEARCH_THROTTLE_MS` after a keystroke's search starts. While it is
// armed, keystrokes park their text in `pendingQueryRaw` instead of searching.
let throttleTimer: ReturnType<typeof setTimeout> | undefined;
// Text typed inside the throttle interval that has not been searched yet.
let pendingQueryRaw: string | undefined;

const clearThrottle = (): void => {
  if (throttleTimer !== undefined) {
    clearTimeout(throttleTimer);
    throttleTimer = undefined;
  }
  pendingQueryRaw = undefined;
};

// Where the cursor lands when a result set replaces the one on screen. A new
// query starts from the top. A same-query refresh — a clipboard capture landing
// in the background, a pin toggle, a delete, a filter change — keeps the cursor
// on the entry the user had selected, following it by id when the refresh moves
// it (a new capture pushes everything down one row). Resetting to 0 there would
// silently swap the target of the next Enter for whatever is newest, which is
// how a background copy turned into pasting the wrong entry. When the selected
// entry left the list, stay at the same position (clamped) so the cursor lands
// on its neighbour instead of jumping back to the top.
//
// Showing the palette again is the exception: whatever was selected last time
// is no longer what the user is aiming at (entries copied in the meantime sit
// above it), so the result set the reopen applies starts at the top too.
// `cursorToTopPending` carries that over to whichever search applies next, so a
// capture refresh that supersedes the reopen's search still lands at the top.
const nextSelectedIndex = (nextResults: SearchResultDto[], nextQuery: string): number => {
  if (cursorToTopPending || nextQuery !== searchState.appliedQuery) return 0;
  const index = searchState.selectedIndex;
  const previous = searchState.results[index];
  if (previous === undefined) return 0;
  const anchored = nextResults.findIndex((r) => r.id === previous.id);
  if (anchored >= 0) return anchored;
  return Math.max(0, Math.min(index, nextResults.length - 1));
};

// An open pin section lists at most this many pins above the history until
// the user asks for the rest, so the newest history entries stay on screen
// however many entries are pinned.
export const PINNED_PREVIEW_ROWS = 3;

// Rows the section header and the history heading take from the list, plus
// the history rows that must stay in sight below the pins.
const PINNED_RESERVED_ROWS = 4;

/// Pins an open section lists before "show all": up to `PINNED_PREVIEW_ROWS`,
/// fewer when the palette shows few rows, so the selected history row is never
/// pushed out of sight. With no room at all the section opens folded.
export const pinnedPreviewRows = (): number => {
  const rows = settingsState.settings?.paletteRowCount ?? 12;
  return Math.max(0, Math.min(PINNED_PREVIEW_ROWS, rows - PINNED_RESERVED_ROWS));
};

// Whether the user wants the pin section open, as last chosen from its header.
// It lasts as long as the palette's webview (the app session) and survives
// reopening, pasting and clearing the search. Before any choice the section
// opens, so the first pin shows up where the user can see it. Openings made
// for the user (moving the cursor into the pins, a selected pin, a list with
// no history) never change it.
let pinnedPreference: boolean | undefined;

const pinnedPreferredOpen = (): boolean => (pinnedPreference ?? true) && pinnedPreviewRows() > 0;

/// Pins of an open section that are on screen above the history.
export const visiblePinnedCount = (): number =>
  searchState.pinnedExpanded ? searchState.pinnedShown : 0;

/// Index of the newest history row: the row a reopened palette and a fresh
/// listing select, so Enter keeps pasting the latest copy even with the pins
/// open above it. With no history rows it is the first row.
export const historyTopIndex = (): number => {
  const pins = visiblePinnedCount();
  return searchState.results.length > pins ? pins : 0;
};

// Publish a result set produced for `query`. The cursor is computed against the
// outgoing list before it is replaced, so no intermediate `selectedIndex = 0`
// is ever observable by effects.
//
// A `sectioned` response lists the pinned entries ahead of the history. A new
// listing or a reopened palette opens or folds the pin section as the user
// last chose (see `pinnedPreference`) and selects the newest history row. A
// same-query refresh keeps the section as it is on screen, follows the first
// pins to arrive into the preferred state, and opens it when the selected
// entry moved into it (the user just pinned it), so the cursor stays on that
// entry instead of the next Enter acting on whatever took its row. It also
// opens while the multi-selection holds a pin, which folding would silently
// drop from the selection. With no history to show it stays open, or the pins
// would be out of reach behind an empty list.
const applyResults = (incoming: SearchResultDto[], query: string, sectioned = false): void => {
  const pinned = sectioned ? incoming.filter((r) => r.pinned) : [];
  const history = sectioned ? incoming.filter((r) => !r.pinned) : incoming;
  const fresh = cursorToTopPending || query !== searchState.appliedQuery;
  const firstPins = searchState.pinned.length === 0;
  const selectedId = searchState.results[searchState.selectedIndex]?.id;
  const selectedPin = fresh ? -1 : pinned.findIndex((r) => r.id === selectedId);
  const lastMarkedPin = pinned.findLastIndex((r) => multiSelectState.selected.has(r.id));
  const expanded =
    pinned.length > 0 &&
    (history.length === 0 ||
      lastMarkedPin >= 0 ||
      selectedPin >= 0 ||
      (fresh || firstPins ? pinnedPreferredOpen() : searchState.pinnedExpanded));
  // Every pin a row the user is acting on needs stays reachable on screen.
  const showAll =
    history.length === 0 ||
    (!fresh && searchState.pinnedShowAll) ||
    Math.max(selectedPin, lastMarkedPin) >= pinnedPreviewRows();
  const shownPins = showAll ? pinned : pinned.slice(0, pinnedPreviewRows());
  const results = expanded ? [...shownPins, ...history] : history;
  // A fresh listing starts on the newest history row, and so does a cursor
  // that was outside the pins but would otherwise land on another entry among
  // them (the first listing, a section opening above it). It stays on a pin
  // only when the user moved it there or the entry it was on was just pinned.
  const historyTop = expanded && history.length > 0 ? shownPins.length : 0;
  const cursorInPins = !fresh && searchState.selectedIndex < visiblePinnedCount();
  const anchored = nextSelectedIndex(results, query);
  const strayIntoPins =
    !cursorInPins && anchored < historyTop && results[anchored]?.id !== selectedId;
  const selectedIndex = fresh || strayIntoPins ? historyTop : anchored;
  searchState.results = results;
  searchState.pinned = pinned;
  searchState.pinnedExpanded = expanded;
  searchState.pinnedShowAll = expanded && showAll;
  searchState.pinnedShown = expanded ? shownPins.length : 0;
  searchState.appliedQuery = query;
  searchState.selectedIndex = selectedIndex;
  cursorToTopPending = false;
  reconcileMultiSelect(results.map((r) => r.id));
};

/// Rows of the result set that are not part of an expanded pin section: the
/// page the backend `limit` was applied to.
export const historyResultCount = (): number => searchState.results.length - visiblePinnedCount();

/// Put every pin of an open section on screen, keeping the cursor on its row.
/// Returns whether any pins were hidden.
export const showAllPins = (): boolean => {
  if (!searchState.pinnedExpanded || searchState.pinnedShowAll) return false;
  const shown = visiblePinnedCount();
  const hidden = searchState.pinned.slice(shown);
  searchState.pinnedShowAll = true;
  searchState.pinnedShown = searchState.pinned.length;
  if (hidden.length === 0) return false;
  const index = searchState.selectedIndex;
  searchState.results = [
    ...searchState.results.slice(0, shown),
    ...hidden,
    ...searchState.results.slice(shown),
  ];
  if (index >= shown) searchState.selectedIndex = index + hidden.length;
  return true;
};

/// Open the pin section above the history, keeping the cursor on the row it
/// was on. `all` lists every pin rather than the first few. Returns whether
/// there was a folded section to open.
export const expandPinnedSection = (all = false): boolean => {
  if (searchState.pinnedExpanded || searchState.pinned.length === 0) return false;
  const shown =
    all || searchState.pinned.length <= pinnedPreviewRows()
      ? searchState.pinned
      : searchState.pinned.slice(0, pinnedPreviewRows());
  searchState.results = [...shown, ...searchState.results];
  searchState.selectedIndex += shown.length;
  searchState.pinnedExpanded = true;
  searchState.pinnedShowAll = shown.length === searchState.pinned.length;
  searchState.pinnedShown = shown.length;
  return true;
};

/// Whether the open pin section must stay open because the multi-selection
/// holds one of its pins: folding would drop the pin from the selection.
export const pinnedSectionHeld = (): boolean =>
  searchState.pinnedExpanded && searchState.pinned.some((r) => multiSelectState.selected.has(r.id));

/// Fold the pin section away. A cursor on a pin moves to the newest history
/// row; one in the history stays on its row. The section stays open while the
/// multi-selection holds a pin (see `pinnedSectionHeld`) and when there is no
/// history to fall back to.
export const collapsePinnedSection = (): void => {
  if (!searchState.pinnedExpanded || pinnedSectionHeld()) return;
  const count = visiblePinnedCount();
  const history = searchState.results.slice(count);
  if (history.length === 0) return;
  const index = searchState.selectedIndex;
  searchState.results = history;
  searchState.selectedIndex = Math.max(0, index - count);
  searchState.pinnedExpanded = false;
  searchState.pinnedShowAll = false;
  searchState.pinnedShown = 0;
  reconcileMultiSelect(history.map((r) => r.id));
};

/// The section header's open / fold toggle: the user's explicit choice, kept
/// for later listings and reopenings (see `pinnedPreference`).
export const togglePinnedSection = (): void => {
  const wasExpanded = searchState.pinnedExpanded;
  if (wasExpanded) collapsePinnedSection();
  // With no room for a preview, opening lists every pin.
  else expandPinnedSection(pinnedPreviewRows() === 0);
  // A press that could not fold the section (selected pins hold it open, or
  // there is no history) records nothing, so it cannot undo the user's
  // earlier choice.
  if (searchState.pinnedExpanded !== wasExpanded) pinnedPreference = searchState.pinnedExpanded;
};

/// Return the pin section to how a reopened palette shows it: open or folded
/// as the user last chose, with the first few pins, and the cursor on the
/// newest history row. A section held open by selected pins stays as it is.
const resetPinnedSectionForReopen = (): void => {
  if (pinnedSectionHeld()) {
    searchState.selectedIndex = historyTopIndex();
    return;
  }
  const history = searchState.results.slice(visiblePinnedCount());
  searchState.pinnedExpanded = false;
  searchState.pinnedShowAll = false;
  searchState.pinnedShown = 0;
  searchState.results = history;
  searchState.selectedIndex = 0;
  if (history.length === 0 || pinnedPreferredOpen()) {
    expandPinnedSection(history.length === 0);
    searchState.selectedIndex = historyTopIndex();
  }
  reconcileMultiSelect(searchState.results.map((r) => r.id));
};

// The expanded limit applies only to the query + filter combination it was
// requested for. Typing a new query or changing a filter starts a fresh result
// set at one page (and drops the expansion, so coming back to the old query
// starts at one page too), while same-scope refreshes (a capture landing, a pin
// toggle, a delete) keep the rows the user already paged in.
let expandedLimit: { scope: string; limit: number } | undefined;
// Scope of the result set on screen, recorded when a search applies, so paging
// always extends the list the footer was shown for rather than whatever the
// filters say by the time the button is pressed.
let appliedScope = '';
// The filter choice (see `filterChoice`) the result set on screen was
// searched under.
let appliedFilterChoice: string | undefined;

const limitScope = (query: string, filters: SearchFilters | undefined): string =>
  `${query}\0${JSON.stringify(filters ?? null)}`;

// The fast `Auto` search only substring-scans the newest entries (FTS and the
// CJK n-gram index cover the rest), so an older entry matched by an identifier
// fragment, a cut-off URL path or a single kana can be missed. The palette
// offers `Exact`, an unbounded substring scan of the whole history, both when
// that search comes back empty and below a list that does not hold the wanted
// entry. Like the expanded limit, the choice is scoped to the query + filter
// set it was made for: refreshes keep it, a new query drops it.
let fullHistoryScope: string | undefined;

const modeFor = (query: string): SearchMode => {
  if (fullHistoryScope === limitScope(query, currentFilters())) return 'Exact';
  fullHistoryScope = undefined;
  return 'Auto';
};

const limitFor = (query: string): number => {
  if (expandedLimit?.scope === limitScope(query, currentFilters())) return expandedLimit.limit;
  expandedLimit = undefined;
  return RESULT_PAGE_SIZE;
};

/// Whether the on-screen result set filled its limit and the backend could
/// still return more rows for it.
export const canLoadMoreResults = (): boolean =>
  historyResultCount() >= searchState.resultLimit && searchState.resultLimit < MAX_RESULT_LIMIT;

/// Whether the on-screen result set is truncated at the backend's hard cap, so
/// the only way to reach older matches is to narrow the search.
export const resultLimitReached = (): boolean => historyResultCount() >= MAX_RESULT_LIMIT;

/// Whether the on-screen result set was requested with more than one page.
export const resultsPaged = (): boolean => searchState.resultLimit > RESULT_PAGE_SIZE;

/// Grow the current result set by another page and re-run the search. A larger
/// limit also widens the backend's candidate pool, so the re-ranked list is not
/// strictly the old one with rows appended; the cursor follows the highlighted
/// entry by id like any same-query refresh. Ignored while a newer search is
/// pending or in flight: the footer then belongs to a list about to be replaced.
export const loadMoreResults = async (): Promise<void> => {
  if (!canLoadMoreResults()) return;
  if (pendingQueryRaw !== undefined || searchRunning || appliedTicket !== inflight) return;
  expandedLimit = {
    scope: appliedScope,
    limit: Math.min(searchState.resultLimit + RESULT_PAGE_SIZE, MAX_RESULT_LIMIT),
  };
  await runQuery(searchState.query);
};

/// Whether the result set on screen came from the fast search for a typed
/// query, so a full-history search could still find more — older entries the
/// bounded scan skipped, whether or not the fast search found anything.
export const canSearchFullHistory = (): boolean =>
  searchState.appliedQuery.trim() !== '' &&
  !searchState.fullHistory &&
  searchState.errorMessage === undefined;

/// Re-run the current query as an unbounded substring scan of the whole
/// history. Ignored unless the list on screen came from the fast search and no
/// newer search is pending.
export const searchFullHistory = async (): Promise<void> => {
  if (!canSearchFullHistory()) return;
  if (pendingQueryRaw !== undefined || searchRunning || appliedTicket !== inflight) return;
  fullHistoryScope = appliedScope;
  await runQuery(searchState.query);
};

const setQuery = (raw: string): void => {
  // Skip the assignment when nothing changed so downstream `$derived` /
  // `$effect` chains don't re-run on every keystroke that didn't actually
  // mutate the value (IME composition, repeated arrow keys, etc.).
  if (searchState.query !== raw) searchState.query = raw;
};

// Entry point for every search. Collapses a burst of overlapping requests to
// a single in-flight backend invoke plus at most one queued "latest". The
// returned promise resolves when this request's search settles, or — if it was
// superseded while queued — as soon as a newer request replaces it (its
// results would be stale, so there is nothing to await).
// A finished search may apply its results only if it is still the most recent
// request: its ticket has not been superseded by a later run and nothing newer
// is waiting in the queue.
const isFreshest = (ticket: number): boolean => ticket === inflight && queuedSearch === undefined;

// Awaiters of `searchesSettled`, resolved once no search runs or waits.
let settledWaiters: (() => void)[] = [];
const resolveSettledWaiters = (): void => {
  const waiters = settledWaiters;
  settledWaiters = [];
  for (const resolve of waiters) resolve();
};

/// Resolves once no search is running or queued, so the list on screen is the
/// one the latest request produced. A `runQuery` promise can settle earlier:
/// one replaced in the queue resolves without its results ever applying.
export const searchesSettled = (): Promise<void> => {
  if (!searchRunning && queuedSearch === undefined) return Promise.resolve();
  return new Promise((resolve) => {
    settledWaiters.push(resolve);
  });
};

const runSearch = (request: SearchRequest): Promise<void> => {
  if (searchRunning) {
    // Drop the previously queued request: only the newest pending one matters.
    // Resolve its awaiter so a caller blocked on it doesn't hang forever.
    queuedSearch?.resolve();
    const queued = new Promise<void>((resolve) => {
      queuedSearch = { request, resolve };
    });
    // The running search is `inflight`: only `executeSearch` advances it. Its
    // results are already stale, so stop it rather than wait for it. A cancel
    // that lands after it finished is ignored by the backend.
    cancelSearch(inflight).catch(() => undefined);
    return queued;
  }
  return executeSearch(request);
};

const executeSearch = async (request: SearchRequest): Promise<void> => {
  searchRunning = true;
  const ticket = ++inflight;
  searchState.loading = true;
  searchState.errorMessage = undefined;
  try {
    const filters = currentFilters();
    const choice = filterChoice();
    // Only the unfiltered recent listing splits the pins off. Under a filter
    // the list answers that filter alone, and a typed query ranks pins with
    // everything else.
    const pinnedSection = request.mode === 'Recent' && filters === undefined;
    const response = await searchClipboard({
      ...request,
      ...(filters !== undefined ? { filters } : {}),
      ...(pinnedSection ? { pinnedSection } : {}),
      requestId: ticket,
    });
    // Apply only when this is still the freshest request: the ticket must
    // match *and* no newer request must have been queued behind us while we
    // awaited. A queued request means the typed query already moved on, so
    // writing these now-stale results — even briefly — would let the user act
    // on the wrong list before the queued search overwrites it.
    if (isFreshest(ticket)) {
      applyResults(response.results, request.query, pinnedSection);
      searchState.resultLimit = request.limit ?? RESULT_PAGE_SIZE;
      // Widening to the full history replaces the result set for the same
      // query + filters, so it counts as a new result set too.
      const fullHistory = request.mode === 'Exact';
      const scope = limitScope(request.query, filters);
      if (scope !== appliedScope || fullHistory !== searchState.fullHistory) {
        searchState.resultScopeVersion += 1;
      }
      searchState.fullHistory = fullHistory;
      appliedScope = scope;
      appliedFilterChoice = choice;
      appliedTicket = ticket;
      searchState.lastElapsedMs = response.totalElapsedMs;
    }
  } catch (err) {
    if (isFreshest(ticket)) {
      searchState.errorMessage = describeError(err);
      // The list on screen stays as it was, so a later refresh of it must not
      // pull the cursor back to the top after the user moved it.
      cursorToTopPending = false;
    }
  } finally {
    searchRunning = false;
    const next = queuedSearch;
    queuedSearch = undefined;
    if (next !== undefined) {
      // Drain the queued latest request, then settle its awaiter. Loading
      // stays true across the coalesced run so the UI doesn't flicker.
      void executeSearch(next.request).then(next.resolve);
    } else {
      if (ticket === inflight) searchState.loading = false;
      resolveSettledWaiters();
    }
  }
};

export const refreshRecent = async (): Promise<void> => {
  if (!isTauri()) {
    applyResults(fallbackFixture(), '');
    return;
  }
  await runSearch({ query: '', mode: 'Recent', limit: limitFor('') });
};

// Start a search for `raw` and open a throttle interval behind it. When the
// interval ends with newer text parked, that text is searched and the interval
// re-opens, so a continuous burst searches about once per interval.
const searchAndThrottle = (raw: string): void => {
  void runQuery(raw);
  throttleTimer = setTimeout(() => {
    throttleTimer = undefined;
    const target = pendingQueryRaw;
    pendingQueryRaw = undefined;
    if (target !== undefined) searchAndThrottle(target);
  }, SEARCH_THROTTLE_MS);
};

/// Throttled entry point used by the search input. Mirrors the raw input into
/// `searchState.query` immediately so the box stays controlled, then searches
/// at once when no throttle interval is open, or parks the text for the search
/// that closes the interval. Callers that need synchronous behaviour (tests,
/// programmatic refresh after pin/delete) still call `runQuery` directly.
export const scheduleQuery = (raw: string): void => {
  setQuery(raw);
  if (throttleTimer !== undefined) {
    pendingQueryRaw = raw;
    return;
  }
  searchAndThrottle(raw);
};

/// Force the displayed results to reflect the *typed* query before an action
/// reads the selection. For the throttle interval — and while the search
/// for the latest keystroke is still in flight — `searchState.results` (and the
/// selection) still belong to the previous query, so a paste/copy/delete fired
/// in that window would act on a stale entry the user can no longer see in the
/// box. Flushing runs the pending query immediately and awaits the freshest
/// results so the action targets the list the user actually typed.
///
/// Returns whether it is now safe to act: `true` only when the latest search —
/// for the current query *and* filters — has actually applied its results. It
/// returns `false` when the flush could not settle: the search errored and left
/// the previous results in place, or it was superseded mid-flight (a newer
/// keystroke / filter change arrived, e.g. a fast double Enter or a concurrent
/// clipboard refresh), so its promise resolved before fresh results landed.
/// Callers must abort in that case rather than act on a stale row. A no-op
/// (`true`) when results are already settled, so the common "type, wait, act"
/// path adds no latency.
export const flushPendingQuery = async (): Promise<boolean> => {
  // Re-run the current query when the displayed list does not already reflect
  // it (see `resultsSettled`): a keystroke is parked by the throttle, a search
  // is mid-flight, the most recent search never applied (it failed or was
  // superseded), or the typed query was never searched at all (its parked
  // search was cancelled by a hide before it fired). The failure case is what stops a one-off search
  // failure from permanently wedging actions: each attempt re-issues the
  // search rather than giving up forever.
  if (!resultsSettled()) {
    await runQuery(searchState.query);
  }
  // Ready iff nothing is still pending/queued *and* the most recent search
  // actually published its results (`appliedTicket === inflight`). A plain
  // `appliedQuery === query` would wrongly pass when a filter-change re-search
  // (same query string) failed and left the old-filter list in place; gating on
  // the applied ticket catches every "results don't reflect current intent"
  // case — failure, supersede, and filter change alike.
  return resultsSettled();
};

/// The entry an action fired now means, when that is unambiguous: the
/// highlighted row of a list that already answers the query in the box, with
/// the cursor where the user left it. `undefined` while the box holds a query
/// whose results have not landed, or while a reopen is still pulling the
/// cursor to the top — there the action targets the incoming list's selection.
export const anchoredSelectionId = (): string | undefined => {
  if (cursorToTopPending || !typedQueryApplied() || !appliedFiltersCurrent()) return undefined;
  return searchState.results[searchState.selectedIndex]?.id;
};

/// Whether the result set on screen was produced for the filters now set: a
/// filter change keeps the query text, so the query alone cannot tell. The
/// choice is compared, not the resolved range, so a relative date preset that
/// rolls over at midnight still counts as the same filters.
const appliedFiltersCurrent = (): boolean => appliedFilterChoice === filterChoice();

/// Whether the result set on screen was produced for the query in the box.
/// A blank query is searched as the recent listing, which applies as `''`.
const typedQueryApplied = (): boolean =>
  (searchState.query.trim() === '' ? '' : searchState.query) === searchState.appliedQuery;

/// Whether the results on screen are final for the query in the box: nothing
/// is parked by the throttle, running, or queued, the latest search applied, and it was a
/// search for that query.
const resultsSettled = (): boolean =>
  pendingQueryRaw === undefined &&
  !searchRunning &&
  queuedSearch === undefined &&
  appliedTicket === inflight &&
  typedQueryApplied();

/// Bring the result set back in line with the query in the box when the
/// palette is shown again with its previous session kept. Hiding cancels a
/// throttled search but keeps what was typed, so a keystroke made right before
/// the hide would otherwise reappear above the previous query's results — and
/// a search for an older query still in flight would land on top of them.
/// Re-issuing the box's query makes it the latest request, which supersedes
/// any such search. The query and filters carry over; the cursor does not and
/// starts on the first row.
export const resumePendingQuery = async (): Promise<void> => {
  if (resultsSettled()) {
    // Lay the pins out as a fresh listing would (kept open while the kept
    // multi-selection holds one).
    resetPinnedSectionForReopen();
    return;
  }
  await runQuery(searchState.query, { cursorToTop: true });
};

/// Cancel any throttled query without running it. Use when the palette
/// closes so a stale keystroke doesn't fire after the user moves on.
export const cancelPendingQuery = (): void => {
  clearThrottle();
};

/// `cursorToTop` puts the cursor on the first row now and keeps it there when
/// the results land, even for a same-query refresh (the palette being shown
/// again).
export const runQuery = async (
  raw: string,
  options: { cursorToTop?: boolean } = {},
): Promise<void> => {
  // Any explicit run preempts a parked throttled one.
  pendingQueryRaw = undefined;
  if (options.cursorToTop === true) {
    searchState.selectedIndex = historyTopIndex();
    cursorToTopPending = true;
  }
  setQuery(raw);
  if (raw.trim() === '') {
    // The recent listing never widens, and leaving the query ends the wider
    // search: typing the same query again starts with the quick search.
    fullHistoryScope = undefined;
    await refreshRecent();
    return;
  }
  if (!isTauri()) {
    const lower = raw.toLowerCase();
    applyResults(
      fallbackFixture().filter((r) => r.preview.toLowerCase().includes(lower)),
      raw,
    );
    return;
  }
  await runSearch({ query: raw, mode: modeFor(raw), limit: limitFor(raw) });
};

export const refreshCurrent = async (): Promise<void> => {
  await runQuery(searchState.query);
};

/// Test-only reset of the module-private search runtime (the latest-only queue
/// tickets and throttle timer) so each test starts from a clean slate. Without
/// it the `appliedTicket`/`inflight` generation counters leak across tests and
/// make `flushPendingQuery`'s readiness gate depend on prior tests' searches.
/// Not for production use — `searchState` itself is reset separately.
export const resetSearchRuntimeForTest = (): void => {
  clearThrottle();
  inflight = 0;
  appliedTicket = 0;
  cursorToTopPending = false;
  searchRunning = false;
  queuedSearch = undefined;
  expandedLimit = undefined;
  fullHistoryScope = undefined;
  appliedScope = '';
  appliedFilterChoice = undefined;
  resolveSettledWaiters();
  searchState.pinned = [];
  searchState.pinnedExpanded = false;
  searchState.pinnedShowAll = false;
  searchState.pinnedShown = 0;
  pinnedPreference = undefined;
};
