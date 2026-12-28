import { cleanup, fireEvent, render } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { tick } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, onTestFinished, vi } from 'vitest';

vi.mock('../lib/tauri', async () => {
  const { tauriMock } = await import('../test-helpers/moduleMocks');
  // No onReady: the palette tests drive refreshes themselves rather than
  // through subscription readiness.
  return tauriMock({ isTauri: vi.fn(() => false), subscribe: vi.fn(() => () => undefined) });
});

vi.mock('../lib/commands', async () => {
  const { commandsMock } = await import('../test-helpers/moduleMocks');
  return commandsMock({
    closePalette: vi.fn(async () => undefined),
    openSettingsWindow: vi.fn(async () => undefined),
    previewEntry: vi.fn(async () => undefined),
  });
});

vi.mock('../stores/searchActions', () => ({
  confirmSelection: vi.fn(async () => undefined),
  confirmClickedEntry: vi.fn(async () => undefined),
  confirmSelectionWithAlternateFormat: vi.fn(async () => undefined),
  copySelection: vi.fn(async () => undefined),
  copyEntryById: vi.fn(async () => undefined),
  copyEntryKeepingPalette: vi.fn(async () => true),
  copyMultiSelection: vi.fn(async () => undefined),
  pasteMultiSelection: vi.fn(async () => undefined),
  clearBulkActionError: vi.fn(),
  deleteMultiSelection: vi.fn(async () => undefined),
  togglePinSelection: vi.fn(async () => undefined),
  togglePinAt: vi.fn(async () => undefined),
  deleteSelection: vi.fn(async () => undefined),
  previewSelection: vi.fn(async () => undefined),
}));

vi.mock('../stores/capabilities.svelte', () => ({
  capabilitiesState: { capabilities: undefined, loaded: true },
  refreshCapabilities: vi.fn(async () => undefined),
  quickLookAvailable: vi.fn(() => true),
  // The action inspector (rendered by the palette) gates its AI actions on
  // this. Default false — matching the real helper when no capability
  // snapshot is loaded — so these tests exercise the quick-action path.
  aiActionsSupported: vi.fn(() => false),
  imageTextRecognitionSupported: vi.fn(() => false),
}));

vi.mock('../stores/searchPreview.svelte', () => ({
  hydratePreview: vi.fn(async () => undefined),
  clearPreviewCache: vi.fn(),
  resetPreview: vi.fn(),
  expandPreview: vi.fn(async () => undefined),
  previewState: {
    entryId: undefined,
    sensitivity: undefined,
    preview: undefined,
    loading: false,
    loadingVisible: false,
    errorMessage: undefined,
    expandedLoading: false,
    expandedErrorMessage: undefined,
  },
}));

vi.mock('../stores/searchPages.svelte', () => ({
  canLoadMoreResults: vi.fn(() => false),
  loadMoreResults: vi.fn(async () => undefined),
  noteVisibleRows: vi.fn(),
  refreshCurrent: vi.fn(async () => undefined),
  resultLimitReached: vi.fn(() => false),
}));

vi.mock('../stores/searchQuery.svelte', () => ({
  refreshRecent: vi.fn(async () => undefined),
  scheduleQuery: vi.fn(),
  runQuery: vi.fn(async () => undefined),
  resumePendingQuery: vi.fn(async () => undefined),
  searchesSettled: vi.fn(async () => undefined),
  cancelPendingQuery: vi.fn(),
  canSearchFullHistory: vi.fn(() => false),
  searchFullHistory: vi.fn(async () => undefined),
  togglePinnedSection: vi.fn(),
  pinnedSectionHeld: vi.fn(() => false),
  showAllPins: vi.fn(() => false),
  visiblePinnedCount: vi.fn(() => 0),
  MAX_LISTED_PINS: 200,
  searchState: {
    query: '',
    appliedQuery: '',
    results: [],
    pinned: [],
    pinnedExpanded: false,
    pinnedShowAll: false,
    resultLimit: 50,
    selectedIndex: 0,
    loading: false,
    errorMessage: undefined,
    lastElapsedMs: undefined,
    fullHistory: false,
    resultScopeVersion: 0,
  },
}));

vi.mock('../stores/searchSelection', () => ({
  currentSelection: vi.fn(() => undefined),
  selectByIndex: vi.fn(),
  selectFirst: vi.fn(),
  selectLast: vi.fn(),
  selectNext: vi.fn(),
  selectPrev: vi.fn(),
}));

vi.mock('../stores/settings.svelte', () => ({
  refreshSettings: vi.fn(async () => undefined),
  settingsState: {
    settings: undefined,
    permissions: [],
    loaded: true,
    errorMessage: undefined,
  },
  captureEnabled: () => true,
  aiEnabled: () => false,
  accessibilityState: () => undefined,
  accessibilityGranted: () => true,
}));

vi.mock('../stores/view.svelte', () => ({
  showSettings: vi.fn(),
  showPalette: vi.fn(),
  viewState: { current: 'palette' as const },
}));

import {
  alignPaletteToPointer,
  palettePlacedAtPointer,
  clearHistory,
  currentPaletteSession,
  dragPalette,
  closePalette,
  fitPaletteHeight,
  fitPaletteWidth,
  paletteRoom,
  setPaletteRegions,
  openSettingsWindow,
  previewEntriesCombined,
} from '../lib/commands';
import { type Edges, STAGE_INSETS } from '../lib/previewPlacement';
import { isTauri, subscribe, TAURI_EVENTS } from '../lib/tauri';
import type { EntryPreviewDto, PlatformCapabilities, SearchResultDto } from '../lib/types';
import { capabilitiesState, quickLookAvailable } from '../stores/capabilities.svelte';
import { captureSkippedState, recordCaptureSkip } from '../stores/captureSkipped.svelte';
import {
  combinedPreviewState,
  combineState,
  resetCombinedPreview,
  toggleCombineOrder,
} from '../stores/combine.svelte';
import { keepOpenState, releaseKeepOpen, setKeepOpen } from '../stores/paletteKeepOpen.svelte';
import {
  isPaletteSessionCurrent,
  paletteSessionToken,
  resetPaletteSessionForTest,
  runSessionEndingAction,
} from '../stores/paletteSession.svelte';
import {
  confirmClickedEntry,
  confirmSelection,
  confirmSelectionWithAlternateFormat,
  copyEntryKeepingPalette,
  copyMultiSelection,
  pasteMultiSelection,
  copySelection,
  deleteSelection,
  previewSelection,
  togglePinAt,
  togglePinSelection,
} from '../stores/searchActions';
import { clearFilters, filterState, setDatePreset } from '../stores/searchFilters.svelte';
import {
  clearMultiSelect,
  multiSelectState,
  toggleMultiSelect,
} from '../stores/searchMultiSelect.svelte';
import { refreshCurrent } from '../stores/searchPages.svelte';
import { hydratePreview, previewState, resetPreview } from '../stores/searchPreview.svelte';
import {
  canSearchFullHistory,
  resumePendingQuery,
  runQuery,
  searchesSettled,
  scheduleQuery,
  searchFullHistory,
  searchState,
  togglePinnedSection,
} from '../stores/searchQuery.svelte';
import {
  currentSelection,
  selectByIndex,
  selectFirst,
  selectLast,
  selectNext,
  selectPrev,
} from '../stores/searchSelection';
import { settingsState } from '../stores/settings.svelte';
import { showSettings } from '../stores/view.svelte';
import { sampleEntryPreview, sampleSearchResult } from '../test-helpers/fixtures';
import { resizeElement } from '../test-helpers/resize';
import Palette from './Palette.svelte';

const dispatch = (init: KeyboardEventInit): KeyboardEvent => {
  const event = new KeyboardEvent('keydown', { ...init, bubbles: true, cancelable: true });
  return event;
};

const resultRow = (id: string, snippet: string): SearchResultDto =>
  sampleSearchResult({
    id,
    preview: snippet,
    score: 1,
    createdAt: '2026-05-27T00:00:00Z',
    rankReasons: [],
  });

const textPreview = (id: string, body: string): EntryPreviewDto =>
  sampleEntryPreview({
    id,
    title: 'T',
    previewText: body,
    body: { type: 'text', text: body },
    metadata: { byteCount: body.length, charCount: body.length },
  });

const urlRow = (id: string, url: string): SearchResultDto =>
  sampleSearchResult({
    id,
    kind: 'url',
    preview: url,
    score: 1,
    createdAt: '2026-05-27T00:00:00Z',
    rankReasons: [],
  });

const urlPreview = (id: string, url: string): EntryPreviewDto =>
  sampleEntryPreview({
    id,
    kind: 'url',
    title: 'U',
    previewText: url,
    body: {
      type: 'url',
      url,
      domain: 'example.com',
      scheme: 'https',
      hostDisplay: 'example.com',
      pathAndQuery: '/',
    },
    metadata: { byteCount: url.length, charCount: url.length, domain: 'example.com' },
  });

// Keyboard range selection fixtures.
const rangeRows = (): SearchResultDto[] => [
  resultRow('a', 'alpha'),
  resultRow('b', 'bravo'),
  resultRow('c', 'charlie'),
  resultRow('d', 'delta'),
];
// Let the mocked cursor helpers track `searchState.selectedIndex` so the
// range follows the cursor the way the real store does.
const followCursor = (): void => {
  vi.mocked(currentSelection).mockImplementation(
    () => searchState.results[searchState.selectedIndex],
  );
  vi.mocked(selectByIndex).mockImplementation((index) => {
    searchState.selectedIndex = index;
  });
};
const selectedIds = (): string[] =>
  searchState.results.map((r) => r.id).filter((id) => multiSelectState.selected.has(id));

beforeEach(() => {
  resetPaletteSessionForTest();
  // Vitest clears call history before each test but keeps any `mockReturnValue`
  // implementation a prior test installed, so re-pin the defaults the
  // selection-dependent tests below override per-case.
  vi.mocked(currentSelection).mockReturnValue(undefined);
  vi.mocked(selectByIndex).mockReset();
  vi.mocked(selectNext).mockReset();
  vi.mocked(selectPrev).mockReset();
  clearMultiSelect();
  clearFilters();
  previewState.entryId = undefined;
  previewState.sensitivity = undefined;
  previewState.preview = undefined;
  previewState.loading = false;
  previewState.loadingVisible = false;
  previewState.errorMessage = undefined;
  searchState.results = [];
  searchState.selectedIndex = 0;
  searchState.query = '';
  searchState.loading = false;
  searchState.errorMessage = undefined;
  settingsState.settings = undefined;
  capabilitiesState.capabilities = undefined;
});

afterEach(cleanup);

// A palette set to open at the pointer, in the Tauri runtime.
const pointerPalette = (): HTMLElement => {
  vi.mocked(isTauri).mockReturnValue(true);
  vi.mocked(currentPaletteSession).mockResolvedValue(7);
  searchState.results = [resultRow('a', 'alpha')];
  settingsState.settings = {
    paletteRowCount: 8,
    palettePosition: 'pointer',
    paletteHotkeys: {},
  } as unknown as NonNullable<typeof settingsState.settings>;
  const { container } = render(Palette);
  return container;
};

// Lets a pointer placement's promise chain run to its end.
const settle = (): Promise<void> => new Promise((resolve) => setTimeout(resolve, 0));
// A press and the click it ends in, as a pointer makes them.
const pointerClick = async (row: HTMLElement): Promise<void> => {
  await fireEvent.mouseDown(row);
  await fireEvent.click(row, { detail: 1 });
};
const firstRow = (container: HTMLElement): HTMLElement =>
  container.querySelector<HTMLElement>('.result-item') as HTMLElement;

// Settings for the compact layout, with `open-preview` on ⌥E.
const compactSettings = (): void => {
  // The body of the first row has landed.
  const first = searchState.results[0];
  previewState.entryId = first?.id;
  previewState.sensitivity = first?.sensitivity;
  previewState.preview = first && sampleEntryPreview({ id: first.id });
  settingsState.settings = {
    paletteRowCount: 8,
    paletteLayout: 'compact',
    paletteHotkeys: { 'open-preview': 'Alt+e' },
  } as unknown as NonNullable<typeof settingsState.settings>;
};

// Lets the answers of mocked commands land and what follows from them render.
const settled = async (): Promise<void> => {
  await new Promise((resolve) => setTimeout(resolve, 0));
  await tick();
};
const togglePreview = async (): Promise<void> => {
  await fireEvent.keyDown(document.querySelector('[role="combobox"]')!, { key: 'e', altKey: true });
  await settled();
};
// The compact layout's preview.
const card = (): HTMLElement | null =>
  document.querySelector<HTMLElement>('[data-testid="floating-preview"]:not(.unplaced)');

// Settings holding only the given palette keys.
// Marks the whole body shown in the preview, as a pointer drag would.
const markPreview = (container: HTMLElement): void => {
  const body = container.querySelector('.preview-pane .body') as Element;
  window.getSelection()?.selectAllChildren(body);
  expect(window.getSelection()?.isCollapsed).toBe(false);
};
// Resolves to whether the browser may go on with the key.
const pressCopyChord = async (): Promise<boolean> =>
  await fireEvent.keyDown(document.body, { key: 'c', code: 'KeyC', metaKey: true });

const useSettings = (paletteHotkeys: Record<string, string>): void => {
  settingsState.settings = { paletteRowCount: 8, paletteHotkeys } as unknown as NonNullable<
    typeof settingsState.settings
  >;
};
const onPlatform = (platform: 'macos' | 'windows' | 'linuxWayland'): void => {
  capabilitiesState.capabilities = {
    platform,
    autoPaste: { status: 'available' },
  } as PlatformCapabilities;
};

describe('Palette', () => {
  it('clears both search and filters from an empty search without pasting', async () => {
    searchState.query = 'missing';
    setDatePreset('today');
    const user = userEvent.setup();
    const { getByRole, getByText } = render(Palette);
    expect(getByText('No entries match this search.')).toBeTruthy();
    const clear = getByRole('button', { name: 'Clear search and filters' });
    clear.focus();
    await user.keyboard('{Enter}');
    expect(filterState.datePreset).toBe('none');
    expect(runQuery).toHaveBeenCalledWith('');
    expect(confirmSelection).not.toHaveBeenCalled();
    expect(document.activeElement).toBe(getByRole('combobox'));
  });

  it('offers the full-history search from an empty quick search', async () => {
    searchState.query = 'order_tot';
    vi.mocked(canSearchFullHistory).mockReturnValue(true);
    const { getByRole } = render(Palette);
    await fireEvent.click(getByRole('button', { name: 'Search all history' }));
    expect(searchFullHistory).toHaveBeenCalledOnce();
    // The button unmounts while the wider search loads; focus waits in the
    // search box rather than dropping to the body.
    expect(document.activeElement).toBe(getByRole('combobox'));
    vi.mocked(canSearchFullHistory).mockReturnValue(false);
  });

  it('retries an empty failed search without clearing its conditions', async () => {
    searchState.query = 'keep this';
    searchState.errorMessage = 'Search unavailable';
    setDatePreset('today');
    const { getByRole } = render(Palette);
    await fireEvent.click(getByRole('button', { name: 'Try again' }));
    expect(runQuery).toHaveBeenCalledExactlyOnceWith('keep this');
    expect(filterState.datePreset).toBe('today');
    expect(searchState.query).toBe('keep this');
  });

  it('renders the palette frame with the search box', () => {
    const { container } = render(Palette);
    expect(container.querySelector('.palette')).toBeTruthy();
    expect(container.querySelector('input[type="text"]')).toBeTruthy();
  });

  it('forwards search input to scheduleQuery', async () => {
    const { container } = render(Palette);
    const input = container.querySelector('input[type="text"]');
    expect(input).toBeTruthy();
    if (input) {
      await fireEvent.input(input, { target: { value: 'q' } });
    }
    expect(scheduleQuery).toHaveBeenCalledWith('q');
  });

  it('activates a focused date filter with Enter without pasting', async () => {
    const user = userEvent.setup();
    const { getByRole } = render(Palette);
    await user.click(getByRole('button', { name: 'Filters' }));
    const filter = getByRole('button', { name: 'Today' });
    filter.focus();
    await user.keyboard('{Enter}');
    expect(filter.getAttribute('aria-pressed')).toBe('true');
    expect(runQuery).toHaveBeenCalledTimes(1);
    expect(confirmSelection).not.toHaveBeenCalled();
  });

  it('opens settings from the search field without pasting', async () => {
    const user = userEvent.setup();
    const { getByTestId } = render(Palette);
    getByTestId('palette-open-settings').focus();
    await user.keyboard('{Enter}');
    expect(showSettings).toHaveBeenCalledTimes(1);
    expect(confirmSelection).not.toHaveBeenCalled();
  });

  it('activates the focused capture control without pasting', async () => {
    const user = userEvent.setup();
    const { container } = render(Palette);
    const capture = container.querySelector<HTMLButtonElement>('.capture-chip')!;
    capture.focus();
    await user.keyboard('{Enter}');
    expect(capture.getAttribute('aria-pressed')).toBe('false');
    expect(confirmSelection).not.toHaveBeenCalled();
  });

  it('opens actions from a focused footer button without pasting', async () => {
    const user = userEvent.setup();
    const item = resultRow('a', 'alpha');
    searchState.results = [item];
    vi.mocked(currentSelection).mockReturnValue(item);
    const { getByTestId } = render(Palette);
    getByTestId('status-open-actions').focus();
    await user.keyboard('{Enter}');
    expect(getByTestId('action-inspector')).toBeTruthy();
    expect(confirmSelection).not.toHaveBeenCalled();
  });

  it('hands the focus back to the footer button when the menu closes', async () => {
    const user = userEvent.setup();
    const item = resultRow('a', 'alpha');
    searchState.results = [item];
    vi.mocked(currentSelection).mockReturnValue(item);
    const { getByTestId, queryByTestId } = render(Palette);
    getByTestId('status-open-actions').focus();
    await user.keyboard('{Enter}');
    await tick();
    expect(getByTestId('action-inspector').contains(document.activeElement)).toBe(true);
    await user.keyboard('{Escape}');
    await tick();
    expect(queryByTestId('action-inspector')).toBeNull();
    expect(document.activeElement).toBe(getByTestId('status-open-actions'));
    // So the next Enter reopens the menu rather than pasting the row.
    await user.keyboard('{Enter}');
    expect(getByTestId('action-inspector')).toBeTruthy();
    expect(confirmSelection).not.toHaveBeenCalled();
  });

  it('closes the action menu on a press outside it', async () => {
    const item = resultRow('a', 'alpha');
    searchState.results = [item];
    vi.mocked(currentSelection).mockReturnValue(item);
    const { getByTestId, queryByTestId, container } = render(Palette);
    await fireEvent.click(getByTestId('status-open-actions'));
    expect(getByTestId('action-inspector')).toBeTruthy();
    await fireEvent.pointerDown(getByTestId('action-inspector'));
    expect(getByTestId('action-inspector')).toBeTruthy();
    await fireEvent.pointerDown(container.querySelector('.search-box') ?? document.body);
    await tick();
    expect(queryByTestId('action-inspector')).toBeNull();
  });

  it.each(['{Enter}', ' '])('confirms the focused result with %s', async (key) => {
    const user = userEvent.setup();
    searchState.results = [resultRow('a', 'alpha'), resultRow('b', 'bravo')];
    vi.mocked(selectByIndex).mockImplementation((index) => {
      searchState.selectedIndex = index;
    });
    const { getAllByRole } = render(Palette);
    getAllByRole('option')[1]!.focus();
    expect(searchState.selectedIndex).toBe(1);
    await user.keyboard(key);
    expect(searchState.selectedIndex).toBe(1);
    expect(confirmSelection).toHaveBeenCalledTimes(1);
  });

  it('adds and takes out only the clicked row while rows are selected', async () => {
    searchState.results = [resultRow('a', 'alpha'), resultRow('b', 'bravo')];
    toggleMultiSelect('a');
    const { getAllByRole } = render(Palette);
    const row = (index: number) => getAllByRole('option')[index]!;
    await fireEvent.click(row(1), { detail: 1 });
    expect(selectByIndex).toHaveBeenLastCalledWith(1);
    expect([...multiSelectState.selected]).toEqual(['a', 'b']);
    await fireEvent.click(row(0), { detail: 1 });
    expect([...multiSelectState.selected]).toEqual(['b']);
    expect(copyMultiSelection).not.toHaveBeenCalled();
    expect(confirmClickedEntry).not.toHaveBeenCalled();
  });

  it('toggles once from the checkbox, without the row acting on the click too', async () => {
    searchState.results = [resultRow('a', 'alpha'), resultRow('b', 'bravo')];
    toggleMultiSelect('a');
    const { getAllByTestId } = render(Palette);
    await fireEvent.click(getAllByTestId('row-multi-toggle')[1]!, { detail: 1 });
    expect([...multiSelectState.selected]).toEqual(['a', 'b']);
  });

  it('does not paste with the click that takes out the last row', async () => {
    searchState.results = [resultRow('a', 'alpha'), resultRow('b', 'bravo')];
    toggleMultiSelect('a');
    const { getAllByRole } = render(Palette);
    const row = getAllByRole('option')[0]!;
    await fireEvent.click(row, { detail: 1 });
    expect(multiSelectState.selected.size).toBe(0);
    // The second press of a double click still belongs to it.
    await fireEvent.click(row, { detail: 2 });
    expect(multiSelectState.selected.size).toBe(0);
    expect(confirmClickedEntry).not.toHaveBeenCalled();
    // A click of its own pastes again.
    await fireEvent.click(row, { detail: 1 });
    expect(confirmClickedEntry).toHaveBeenCalledWith('a');
  });

  it('does not paste when the modifier is let go between two presses', async () => {
    searchState.results = [resultRow('a', 'alpha')];
    toggleMultiSelect('a');
    const { getAllByRole } = render(Palette);
    const row = getAllByRole('option')[0]!;
    await fireEvent.click(row, { detail: 1, metaKey: true });
    await fireEvent.click(row, { detail: 2 });
    expect(multiSelectState.selected.size).toBe(0);
    expect(confirmClickedEntry).not.toHaveBeenCalled();
  });

  it('does not paste with a press made while rows that then went were selected', async () => {
    searchState.results = [resultRow('a', 'alpha'), resultRow('b', 'bravo')];
    toggleMultiSelect('a');
    const { getAllByRole } = render(Palette);
    const row = getAllByRole('option')[1]!;
    await fireEvent.mouseDown(row);
    clearMultiSelect();
    await fireEvent.click(row, { detail: 1 });
    expect(confirmClickedEntry).not.toHaveBeenCalled();
    await pointerClick(row);
    expect(confirmClickedEntry).toHaveBeenCalledWith('b');
  });

  it.each(['{Enter}', ' '])(
    'keeps %s as the combined paste from a focused bulk result',
    async (key) => {
      const user = userEvent.setup();
      searchState.results = [resultRow('a', 'alpha'), resultRow('b', 'bravo')];
      toggleMultiSelect('a');
      toggleMultiSelect('b');
      const { getAllByRole } = render(Palette);
      getAllByRole('option')[1]!.focus();
      await user.keyboard(key);
      expect(pasteMultiSelection).toHaveBeenCalledTimes(1);
      expect(copyMultiSelection).not.toHaveBeenCalled();
      expect(confirmSelection).not.toHaveBeenCalled();
      expect(multiSelectState.selected.size).toBe(2);
    },
  );

  it('offers bulk copy and clear-selection buttons while rows are selected', async () => {
    const user = userEvent.setup();
    searchState.results = [resultRow('a', 'alpha'), resultRow('b', 'bravo')];
    toggleMultiSelect('a');
    toggleMultiSelect('b');
    const { getByRole, getByTestId, queryByTestId } = render(Palette);
    expect(getByTestId('status-selected-count').textContent).toContain('2 selected');

    getByTestId('status-copy-selection').focus();
    await user.keyboard('{Enter}');
    expect(copyMultiSelection).toHaveBeenCalledTimes(1);
    expect(confirmSelection).not.toHaveBeenCalled();

    await user.click(getByTestId('status-clear-selection'));
    expect(multiSelectState.selected.size).toBe(0);
    expect(queryByTestId('status-clear-selection')).toBeNull();
    // The bar unmounts with the selection; focus returns to the search box
    // rather than dropping to the body where Enter would paste.
    expect(document.activeElement).toBe(getByRole('combobox'));
  });

  it('keeps the focus off the body after copying the joined text by key', async () => {
    searchState.results = [resultRow('a', 'alpha')];
    toggleMultiSelect('a');
    vi.mocked(copyMultiSelection).mockImplementationOnce(async () => clearMultiSelect());
    const { getByRole, getByTestId } = render(Palette);
    const button = getByTestId('status-copy-selection');
    button.focus();
    await fireEvent.keyDown(button, { key: 'Enter', metaKey: true });
    await settle();
    expect(document.activeElement).toBe(getByRole('combobox'));
  });

  describe('keyboard range selection', () => {
    it('grows and shrinks from the focused row without touching the clipboard', async () => {
      followCursor();
      searchState.results = rangeRows();
      searchState.selectedIndex = 1;
      const { getAllByRole, getByTestId } = render(Palette);
      const row = getAllByRole('option')[1]!;
      await fireEvent.keyDown(row, { key: 'ArrowDown', shiftKey: true });
      await fireEvent.keyDown(row, { key: 'ArrowDown', shiftKey: true });
      await fireEvent.keyDown(row, { key: 'ArrowUp', shiftKey: true });
      expect(selectedIds()).toEqual(['b', 'c']);
      expect(searchState.selectedIndex).toBe(2);
      expect(copyMultiSelection).not.toHaveBeenCalled();
      expect(pasteMultiSelection).not.toHaveBeenCalled();
      expect(confirmSelection).not.toHaveBeenCalled();
      expect(getByTestId('status-paste-selection').textContent).toContain('Paste 2 items');
    });

    it('keeps a row selected before the range started', async () => {
      followCursor();
      searchState.results = rangeRows();
      searchState.selectedIndex = 1;
      toggleMultiSelect('a');
      const { getAllByRole } = render(Palette);
      const row = getAllByRole('option')[1]!;
      await fireEvent.keyDown(row, { key: 'ArrowDown', shiftKey: true });
      await fireEvent.keyDown(row, { key: 'ArrowDown', shiftKey: true });
      await fireEvent.keyDown(row, { key: 'ArrowUp', shiftKey: true });
      expect(selectedIds()).toEqual(['a', 'b', 'c']);
    });

    it('starts a new range after plain navigation instead of resuming the old one', async () => {
      followCursor();
      vi.mocked(selectNext).mockImplementation(() => {
        searchState.selectedIndex += 1;
      });
      vi.mocked(selectPrev).mockImplementation(() => {
        searchState.selectedIndex -= 1;
      });
      searchState.results = rangeRows();
      searchState.selectedIndex = 1;
      const { getAllByRole } = render(Palette);
      const row = getAllByRole('option')[1]!;
      await fireEvent.keyDown(row, { key: 'ArrowDown', shiftKey: true }); // b, c
      await fireEvent.keyDown(row, { key: 'ArrowDown' });
      await fireEvent.keyDown(row, { key: 'ArrowUp' }); // back on c
      await fireEvent.keyDown(row, { key: 'ArrowUp', shiftKey: true });
      expect(selectedIds()).toEqual(['b', 'c']);
    });

    it('adds a row from its checkbox without pasting it', async () => {
      searchState.results = rangeRows();
      const { getAllByTestId } = render(Palette);
      await fireEvent.click(getAllByTestId('row-multi-toggle')[2]!);
      expect(selectedIds()).toEqual(['c']);
      expect(confirmSelection).not.toHaveBeenCalled();
    });

    it('numbers the selected rows in the order they will be joined', async () => {
      searchState.results = [
        resultRow('a', 'alpha'),
        sampleSearchResult({ id: 'img', kind: 'image' }),
        resultRow('b', 'bravo'),
        resultRow('c', 'charlie'),
      ];
      const { getAllByTestId } = render(Palette);
      onTestFinished(() => {
        if (combineState.reversed) toggleCombineOrder();
      });
      // Picked out of order: the list order is what counts.
      for (const id of ['c', 'img', 'a', 'b']) toggleMultiSelect(id);
      const marks = (): (string | undefined)[] =>
        getAllByTestId('row-multi-toggle').map((box) => box.textContent?.trim());
      await tick();
      expect(marks()).toEqual(['1', '–', '2', '3']);
      toggleCombineOrder();
      await tick();
      expect(marks()).toEqual(['3', '–', '2', '1']);
    });

    it('shows the combined preview full width in a narrow standard palette', async () => {
      searchState.results = rangeRows();
      settingsState.settings = {
        paletteLayout: 'split',
        paletteRowCount: 8,
        paletteHotkeys: { 'open-preview': 'Alt+e' },
      } as unknown as NonNullable<typeof settingsState.settings>;
      const { container, getByRole } = render(Palette);
      resizeElement(container.querySelector('.palette') as HTMLElement, 480);
      await tick();
      toggleMultiSelect('a');
      await tick();
      expect(container.querySelector('[data-testid="combined-preview"]')).toBeNull();
      await fireEvent.keyDown(getByRole('combobox'), { key: 'e', altKey: true });
      await tick();
      expect(container.querySelector('[data-testid="combined-preview"]')).toBeTruthy();
    });

    it('does not pick rows hidden behind the expanded preview', async () => {
      followCursor();
      searchState.results = rangeRows();
      const { getByRole } = render(Palette);
      await fireEvent.keyDown(getByRole('combobox'), { key: 'e', metaKey: true });
      await fireEvent.keyDown(window, { key: 'ArrowDown', shiftKey: true });
      expect(multiSelectState.selected.size).toBe(0);
    });

    it('leaves Shift+arrows to text selection while the query holds text', async () => {
      followCursor();
      searchState.results = rangeRows();
      const { getByRole } = render(Palette);
      const input = getByRole('combobox') as HTMLInputElement;
      input.value = 'foo';
      const notCancelled = await fireEvent.keyDown(input, { key: 'ArrowDown', shiftKey: true });
      expect(notCancelled).toBe(true);
      expect(multiSelectState.selected.size).toBe(0);
    });

    it('extends from an empty search box', async () => {
      followCursor();
      searchState.results = rangeRows();
      const { getByRole } = render(Palette);
      await fireEvent.keyDown(getByRole('combobox'), { key: 'ArrowDown', shiftKey: true });
      expect(selectedIds()).toEqual(['a', 'b']);
    });

    it('fires a remap of Shift+ArrowDown even from a search box holding text', async () => {
      followCursor();
      searchState.results = rangeRows();
      settingsState.settings = {
        paletteHotkeys: { pin: 'Shift+ArrowDown' },
      } as unknown as NonNullable<typeof settingsState.settings>;
      const { getByRole } = render(Palette);
      const input = getByRole('combobox') as HTMLInputElement;
      input.value = 'foo';
      await fireEvent.keyDown(input, { key: 'ArrowDown', shiftKey: true });
      expect(togglePinSelection).toHaveBeenCalledTimes(1);
    });

    it('starts a new range after the palette is shown again', async () => {
      followCursor();
      searchState.results = rangeRows();
      searchState.selectedIndex = 1;
      const { getAllByRole } = render(Palette);
      const row = getAllByRole('option')[1]!;
      await fireEvent.keyDown(row, { key: 'ArrowUp', shiftKey: true }); // a, b — head a
      window.dispatchEvent(new Event('blur'));
      window.dispatchEvent(new Event('focus'));
      // Reopening resumed the same results with the cursor back on the head.
      searchState.selectedIndex = 0;
      await fireEvent.keyDown(row, { key: 'ArrowDown', shiftKey: true });
      expect(selectedIds()).toEqual(['a', 'b']);
    });

    it('stands down during IME composition', async () => {
      followCursor();
      searchState.results = rangeRows();
      const { getByRole } = render(Palette);
      await fireEvent.keyDown(getByRole('combobox'), {
        key: 'ArrowDown',
        shiftKey: true,
        isComposing: true,
      });
      expect(multiSelectState.selected.size).toBe(0);
    });

    it('yields the chord to a user remap', async () => {
      followCursor();
      searchState.results = rangeRows();
      settingsState.settings = {
        paletteHotkeys: { pin: 'Shift+ArrowDown' },
      } as unknown as NonNullable<typeof settingsState.settings>;
      const { getAllByRole } = render(Palette);
      await fireEvent.keyDown(getAllByRole('option')[0]!, { key: 'ArrowDown', shiftKey: true });
      expect(togglePinSelection).toHaveBeenCalledTimes(1);
      expect(multiSelectState.selected.size).toBe(0);
    });
  });

  it('exposes the search box as a combobox driving the labelled result list', () => {
    const item = resultRow('b', 'bravo');
    searchState.results = [resultRow('a', 'alpha'), item];
    vi.mocked(currentSelection).mockReturnValue(item);
    const { getByRole } = render(Palette);
    const combobox = getByRole('combobox', { name: 'Search clipboard history' });
    const listbox = getByRole('listbox', { name: 'Clipboard history' });
    expect(combobox.getAttribute('aria-controls')).toBe(listbox.id);
    expect(combobox.getAttribute('aria-expanded')).toBe('true');
    expect(combobox.getAttribute('aria-activedescendant')).toBe('result-option-b');
  });

  it('announces multi-selection changes through the polite live region', async () => {
    searchState.results = [resultRow('a', 'alpha'), resultRow('b', 'bravo')];
    const { getByTestId } = render(Palette);
    const announcer = getByTestId('palette-announcer');
    expect(announcer.getAttribute('role')).toBe('status');
    expect(announcer.textContent).toBe('');
    toggleMultiSelect('a');
    await tick();
    expect(announcer.textContent).toBe('1 selected');
    clearMultiSelect();
    await tick();
    expect(announcer.textContent).toBe('Selection cleared');
  });

  it('resumes a dismissed search on reopen with the query selected and kept filters noted', async () => {
    searchState.query = 'invoice';
    setDatePreset('today');
    const { getByRole, getByTestId } = render(Palette);
    const input = getByRole('combobox') as HTMLInputElement;
    input.value = 'invoice';
    input.blur();
    window.dispatchEvent(new Event('focus'));
    await tick();
    expect(document.activeElement).toBe(input);
    expect(input.selectionStart).toBe(0);
    expect(input.selectionEnd).toBe('invoice'.length);
    expect(filterState.datePreset).toBe('today');
    expect(getByTestId('filters-retained').textContent).toBe('Kept from last time');
    expect(runQuery).not.toHaveBeenCalled();
    // The kept session still re-checks that its results match the box.
    expect(resumePendingQuery).toHaveBeenCalled();
  });

  it('closes the action inspector when the palette hides', async () => {
    const item = resultRow('a', 'alpha');
    searchState.results = [item];
    vi.mocked(currentSelection).mockReturnValue(item);
    const { getByTestId, queryByTestId } = render(Palette);
    await fireEvent.click(getByTestId('status-open-actions'));
    expect(getByTestId('action-inspector')).toBeTruthy();
    window.dispatchEvent(new Event('blur'));
    await tick();
    expect(queryByTestId('action-inspector')).toBeNull();
  });

  it('forgets the previews when the palette hides and asks again on the next showing', async () => {
    const item = resultRow('a', 'alpha');
    searchState.results = [item];
    vi.mocked(currentSelection).mockReturnValue(item);
    render(Palette);
    await tick();
    const asked = vi.mocked(hydratePreview).mock.calls.length;
    window.dispatchEvent(new Event('blur'));
    await tick();
    expect(resetPreview).toHaveBeenCalled();
    // Hidden: the row still selected is not read again.
    expect(vi.mocked(hydratePreview).mock.calls.length).toBe(asked);
    window.dispatchEvent(new Event('focus'));
    await tick();
    expect(vi.mocked(hydratePreview).mock.calls.length).toBeGreaterThan(asked);
    expect(vi.mocked(hydratePreview).mock.calls.at(-1)?.[0]).toBe('a');
  });

  it('reads no preview before the app window first shows', async () => {
    const item = resultRow('a', 'alpha');
    searchState.results = [item];
    vi.mocked(currentSelection).mockReturnValue(item);
    vi.mocked(isTauri).mockReturnValue(true);
    const hasFocus = vi.spyOn(document, 'hasFocus').mockReturnValue(false);
    try {
      render(Palette);
      await tick();
      expect(hydratePreview).not.toHaveBeenCalled();
      window.dispatchEvent(new Event('focus'));
      await tick();
      expect(vi.mocked(hydratePreview).mock.calls.at(-1)?.[0]).toBe('a');
    } finally {
      hasFocus.mockRestore();
      vi.mocked(isTauri).mockReturnValue(false);
    }
  });

  it('starts a new paste on reopen after the last showing ended with a paste', async () => {
    searchState.query = 'invoice';
    setDatePreset('today');
    const { getByRole, queryByTestId } = render(Palette);
    await runSessionEndingAction(async () => undefined);
    window.dispatchEvent(new Event('focus'));
    await tick();
    expect(filterState.datePreset).toBe('none');
    expect(runQuery).toHaveBeenCalledWith('', { cursorToTop: true });
    expect(queryByTestId('filters-retained')).toBeNull();
    expect(document.activeElement).toBe(getByRole('combobox'));
  });

  it.each([
    ['resumed', false],
    ['fresh', true],
  ])('scrolls the list back to the newest entry on a %s reopen', async (_mode, endedWithAction) => {
    searchState.results = [resultRow('a', 'alpha'), resultRow('b', 'beta')];
    const { container } = render(Palette);
    const list = container.querySelector('.result-list') as HTMLElement;
    let scrollTop = 120;
    Object.defineProperty(list, 'scrollTop', {
      configurable: true,
      get: () => scrollTop,
      set: (value: number) => {
        scrollTop = value;
      },
    });
    if (endedWithAction) await runSessionEndingAction(async () => undefined);
    window.dispatchEvent(new Event('focus'));
    await tick();
    expect(scrollTop).toBe(0);
  });

  it('gives a narrow palette to the list', async () => {
    const item = resultRow('a', 'alpha');
    searchState.results = [item];
    vi.mocked(currentSelection).mockReturnValue(item);
    const { container, getByRole } = render(Palette);
    expect(container.querySelector('.preview-pane')).toBeTruthy();

    resizeElement(container.querySelector('.palette') as HTMLElement, 480);
    await tick();
    // The side preview steps aside; the expanded preview stays a toggle away.
    expect(container.querySelector('.preview-pane')).toBeNull();
    expect(getByRole('button', { name: 'Filters' })).toBeTruthy();
    await fireEvent.click(getByRole('button', { name: 'Toggle expanded preview' }));
    expect(container.querySelector('.preview-pane')).toBeTruthy();
  });

  it('sizes the window to show the configured number of rows', async () => {
    vi.mocked(isTauri).mockReturnValue(true);
    const heights = new Map([
      ['palette', 600],
      ['body', 400],
    ]);
    const offsetHeight = vi
      .spyOn(HTMLElement.prototype, 'offsetHeight', 'get')
      .mockImplementation(function (this: HTMLElement) {
        for (const [cls, height] of heights) if (this.classList.contains(cls)) return height;
        return 0;
      });
    try {
      settingsState.settings = {
        paletteRowCount: 12,
        paletteHotkeys: {},
      } as unknown as NonNullable<typeof settingsState.settings>;
      render(Palette);
      await tick();
      // 200px of search box, filters and status bar, plus 12 rows of 40px.
      expect(fitPaletteHeight).toHaveBeenLastCalledWith(200 + 12 * 40);
      // Every show asks again, so a window shrunk to fit a small screen grows
      // back once the palette opens on a larger one.
      vi.mocked(fitPaletteHeight).mockClear();
      window.dispatchEvent(new Event('focus'));
      expect(fitPaletteHeight).toHaveBeenCalledWith(200 + 12 * 40);
    } finally {
      offsetHeight.mockRestore();
      vi.mocked(isTauri).mockReturnValue(false);
    }
  });

  it('refreshes the active query when capture stores a new entry', () => {
    let handler: ((payload: { entryId?: string }) => void) | undefined;
    vi.mocked(subscribe).mockImplementation((event, next) => {
      if (event === TAURI_EVENTS.clipboardChanged) {
        handler = next;
      }
      return () => undefined;
    });

    render(Palette);
    handler?.({ entryId: 'entry-id' });
    expect(refreshCurrent).toHaveBeenLastCalledWith(['entry-id']);

    // A change made over IPC does not say which entry it was.
    handler?.({});
    expect(refreshCurrent).toHaveBeenLastCalledWith(undefined);
  });

  it('clears a capture-skip notice when a new capture stores an entry', () => {
    recordCaptureSkip({ kind: 'secret_blocked', reasons: [] });
    expect(captureSkippedState.notice).not.toBeNull();

    let handler: ((payload: { entryId: string }) => void) | undefined;
    vi.mocked(subscribe).mockImplementation((event, next) => {
      if (event === TAURI_EVENTS.clipboardChanged) {
        handler = next;
      }
      return () => undefined;
    });

    render(Palette);
    handler?.({ entryId: 'entry-id' });

    expect(captureSkippedState.notice).toBeNull();
  });

  it('backfills via onReady so emits during attach are not lost', () => {
    let onReady: (() => void) | undefined;
    vi.mocked(subscribe).mockImplementation((event, _next, ready) => {
      if (event === TAURI_EVENTS.clipboardChanged) {
        onReady = ready;
      }
      return () => undefined;
    });

    render(Palette);
    vi.mocked(refreshCurrent).mockClear();
    onReady?.();

    expect(refreshCurrent).toHaveBeenCalled();
  });

  // The keybinding contract is:
  //   ↓ → selectNext, ↑ → selectPrev, Home → selectFirst, End → selectLast,
  //   Enter → confirm, Cmd+Enter → copy, Cmd+P → toggle-pin,
  //   Cmd+Backspace → delete, Cmd+, → settings, Esc → close.
  // Each row asserts one binding to keep regressions easy to localise.
  const cases: Array<{
    name: string;
    init: KeyboardEventInit;
    spy: () => void;
  }> = [
    {
      name: 'ArrowDown selects next',
      init: { key: 'ArrowDown' },
      spy: () => expect(selectNext).toHaveBeenCalled(),
    },
    {
      name: 'ArrowUp selects prev',
      init: { key: 'ArrowUp' },
      spy: () => expect(selectPrev).toHaveBeenCalled(),
    },
    {
      name: 'Home selects first',
      init: { key: 'Home' },
      spy: () => expect(selectFirst).toHaveBeenCalled(),
    },
    {
      name: 'End selects last',
      init: { key: 'End' },
      spy: () => expect(selectLast).toHaveBeenCalled(),
    },
    {
      name: 'Enter confirms',
      init: { key: 'Enter' },
      spy: () => expect(confirmSelection).toHaveBeenCalled(),
    },
    {
      name: 'Cmd+Enter copies',
      init: { key: 'Enter', metaKey: true },
      spy: () => expect(copySelection).toHaveBeenCalled(),
    },
    {
      name: 'Cmd+Shift+Enter confirms with alternate format',
      init: { key: 'Enter', metaKey: true, shiftKey: true },
      spy: () => expect(confirmSelectionWithAlternateFormat).toHaveBeenCalled(),
    },
    {
      name: 'Cmd+P toggles pin',
      init: { key: 'p', metaKey: true },
      spy: () => expect(togglePinSelection).toHaveBeenCalled(),
    },
    {
      name: 'Cmd+Backspace deletes',
      init: { key: 'Backspace', metaKey: true },
      spy: () => expect(deleteSelection).toHaveBeenCalled(),
    },
    {
      name: 'Cmd+, opens settings',
      init: { key: ',', metaKey: true },
      spy: () => expect(showSettings).toHaveBeenCalled(),
    },
  ];

  for (const { name, init, spy } of cases) {
    it(name, async () => {
      const { container } = render(Palette);
      const input = container.querySelector('input[type="text"]');
      if (input) await fireEvent.keyDown(input, init);
      spy();
    });
  }

  it('suppresses Enter-to-paste while an expanded URL preview owns Enter', async () => {
    // Regression: a plain Enter in the expanded URL preview must open the URL
    // (handled inside PreviewPane) without *also* pasting the entry. PreviewPane
    // reports `enterOpensUrl`, and the palette stands its confirm binding down.
    const item = urlRow('u1', 'https://example.com/');
    vi.mocked(currentSelection).mockReturnValue(item);
    searchState.results = [item];
    previewState.entryId = 'u1';
    previewState.sensitivity = 'Public';
    previewState.preview = urlPreview('u1', 'https://example.com/');
    // Remap `open-preview` to ⌥E (its default is Cmd/Ctrl+E) so the test does
    // not depend on the host's primary modifier.
    settingsState.settings = {
      paletteRowCount: 8,
      paletteHotkeys: { 'open-preview': 'Alt+e' },
    } as unknown as NonNullable<typeof settingsState.settings>;

    const { container } = render(Palette);
    const input = container.querySelector('input[type="text"]');
    expect(input).toBeTruthy();
    // Expand the preview; PreviewPane mounts and reports `enterOpensUrl`.
    if (input) await fireEvent.keyDown(input, { key: 'e', altKey: true });
    await tick();
    // Plain Enter now belongs to the URL preview — the palette must not paste.
    if (input) await fireEvent.keyDown(input, { key: 'Enter' });
    expect(confirmSelection).not.toHaveBeenCalled();
  });

  // A confirm dialog owns the keyboard. The dialogs stop their own keydowns,
  // but a key can still reach the window listener when focus is not inside
  // one (e.g. the focused button disabled itself mid-request). Dispatching on
  // `window` directly models that: none of these may act on the entry behind.
  it('opens the pin section from its header at the first pin', async () => {
    searchState.results = [resultRow('h1', 'history')];
    searchState.pinned = [resultRow('p1', 'pin')];
    searchState.pinnedExpanded = false;
    vi.mocked(togglePinnedSection).mockImplementation(() => {
      searchState.pinnedExpanded = true;
    });
    const { getByTestId } = render(Palette);
    await fireEvent.click(getByTestId('pinned-section-toggle'));
    expect(togglePinnedSection).toHaveBeenCalledOnce();
    expect(selectFirst).toHaveBeenCalled();
    searchState.pinned = [];
    searchState.pinnedExpanded = false;
  });

  describe('opening at the pointer', () => {
    beforeEach(() => {
      // A placement a test left pending must not leak into the next one.
      vi.mocked(alignPaletteToPointer).mockReset().mockResolvedValue(true);
      vi.mocked(currentPaletteSession).mockReset().mockResolvedValue(7);
      vi.mocked(palettePlacedAtPointer).mockReset().mockResolvedValue(true);
    });
    afterEach(() => {
      vi.mocked(isTauri).mockReturnValue(false);
    });

    it('does not move the window once the user has started using it', async () => {
      pointerPalette();
      vi.mocked(alignPaletteToPointer).mockClear();
      window.dispatchEvent(new Event('focus'));
      // A key pressed before the rows are measured.
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'a' }));
      await tick();
      await tick();
      await Promise.resolve();
      expect(alignPaletteToPointer).not.toHaveBeenCalled();
    });

    it('drops a measurement from a showing that was replaced', async () => {
      pointerPalette();
      vi.mocked(alignPaletteToPointer).mockClear();
      const first = Promise.withResolvers<number | null>();
      vi.mocked(currentPaletteSession).mockReturnValueOnce(first.promise).mockResolvedValueOnce(8);
      window.dispatchEvent(new Event('focus'));
      // Shown again before the first showing learned its number.
      window.dispatchEvent(new Event('focus'));
      first.resolve(7);
      await vi.waitFor(() => expect(alignPaletteToPointer).toHaveBeenCalled());
      expect(vi.mocked(alignPaletteToPointer).mock.calls.every(([session]) => session === 8)).toBe(
        true,
      );
    });

    it('puts the highlighted row under the pointer once the rows are laid out', async () => {
      vi.mocked(isTauri).mockReturnValue(true);
      vi.mocked(currentPaletteSession).mockResolvedValue(7);
      searchState.results = [resultRow('a', 'alpha')];
      settingsState.settings = {
        paletteRowCount: 8,
        palettePosition: 'pointer',
        paletteHotkeys: {},
      } as unknown as NonNullable<typeof settingsState.settings>;
      const { container } = render(Palette);
      const row = container.querySelector<HTMLElement>('.result-item.selected');
      const text = row?.querySelector<HTMLElement>('.preview');
      vi.spyOn(row as HTMLElement, 'getBoundingClientRect').mockReturnValue(
        new DOMRect(6, 60, 400, 37),
      );
      vi.spyOn(text as HTMLElement, 'getBoundingClientRect').mockReturnValue(
        new DOMRect(48, 70, 300, 18),
      );
      window.dispatchEvent(new Event('focus'));
      await vi.waitFor(() => expect(alignPaletteToPointer).toHaveBeenCalledWith(7, 72, 78.5));
    });

    it('holds a click that began before the window was placed, and places it anyway', async () => {
      const container = pointerPalette();
      const placing = Promise.withResolvers<boolean>();
      vi.mocked(alignPaletteToPointer).mockReturnValueOnce(placing.promise);
      window.dispatchEvent(new Event('focus'));
      await pointerClick(firstRow(container));
      expect(confirmClickedEntry).not.toHaveBeenCalled();
      expect(selectByIndex).not.toHaveBeenCalled();
      // The press did not stop the placement; once it lands a click acts.
      await vi.waitFor(() => expect(alignPaletteToPointer).toHaveBeenCalled());
      placing.resolve(true);
      await settle();
      await pointerClick(firstRow(container));
      expect(confirmClickedEntry).toHaveBeenCalledWith('a');
    });

    it('keeps a press before placement from moving the selection to its row', async () => {
      vi.mocked(isTauri).mockReturnValue(true);
      searchState.results = [resultRow('a', 'alpha'), resultRow('b', 'bravo')];
      settingsState.settings = {
        paletteRowCount: 8,
        palettePosition: 'pointer',
        paletteHotkeys: {},
      } as unknown as NonNullable<typeof settingsState.settings>;
      const { container } = render(Palette);
      vi.mocked(alignPaletteToPointer).mockReturnValueOnce(new Promise(() => undefined));
      window.dispatchEvent(new Event('focus'));
      const second = container.querySelectorAll<HTMLElement>('.result-item')[1] as HTMLElement;
      // Prevented, so the row never takes focus (which would select it).
      expect(await fireEvent.mouseDown(second)).toBe(false);
      // A press outside the rows (the search box) still behaves as usual.
      const box = container.querySelector<HTMLElement>('input') as HTMLElement;
      expect(await fireEvent.mouseDown(box)).toBe(true);
    });

    it('holds a click on a row’s pin toggle before the window was placed', async () => {
      const container = pointerPalette();
      vi.mocked(alignPaletteToPointer).mockReturnValueOnce(new Promise(() => undefined));
      window.dispatchEvent(new Event('focus'));
      const pin = container.querySelector<HTMLElement>('.pin-toggle') as HTMLElement;
      await pointerClick(pin);
      expect(togglePinAt).not.toHaveBeenCalled();
    });

    it('goes by how the backend placed the showing, not its own settings', async () => {
      vi.mocked(isTauri).mockReturnValue(true);
      searchState.results = [resultRow('a', 'alpha')];
      // Settings still say centred: the change to pointer has not reached
      // this window yet, but the backend already opened it at the pointer.
      settingsState.settings = {
        paletteRowCount: 8,
        palettePosition: 'center',
        paletteHotkeys: {},
      } as unknown as NonNullable<typeof settingsState.settings>;
      const { container } = render(Palette);
      const placing = Promise.withResolvers<boolean>();
      vi.mocked(alignPaletteToPointer).mockReturnValueOnce(placing.promise);
      window.dispatchEvent(new Event('focus'));
      await vi.waitFor(() => expect(alignPaletteToPointer).toHaveBeenCalled());
      await pointerClick(firstRow(container));
      expect(confirmClickedEntry).not.toHaveBeenCalled();
      placing.resolve(true);
      await settle();
      await pointerClick(firstRow(container));
      expect(confirmClickedEntry).toHaveBeenCalledWith('a');
    });

    it('holds clicks until the backend says the showing opened centred', async () => {
      const container = pointerPalette();
      const answer = Promise.withResolvers<boolean>();
      vi.mocked(palettePlacedAtPointer).mockReturnValueOnce(answer.promise);
      window.dispatchEvent(new Event('focus'));
      await settle();
      await pointerClick(firstRow(container));
      expect(confirmClickedEntry).not.toHaveBeenCalled();
      answer.resolve(false);
      await settle();
      await pointerClick(firstRow(container));
      expect(confirmClickedEntry).toHaveBeenCalledWith('a');
      expect(alignPaletteToPointer).not.toHaveBeenCalled();
    });

    it('lets clicks act when the backend cannot be asked', async () => {
      const container = pointerPalette();
      vi.mocked(palettePlacedAtPointer).mockRejectedValueOnce(new Error('gone'));
      window.dispatchEvent(new Event('focus'));
      await settle();
      await pointerClick(firstRow(container));
      expect(confirmClickedEntry).toHaveBeenCalledWith('a');
    });

    it('keeps holding a primary press when another button is pressed during it', async () => {
      const container = pointerPalette();
      const placing = Promise.withResolvers<boolean>();
      vi.mocked(alignPaletteToPointer).mockReturnValueOnce(placing.promise);
      window.dispatchEvent(new Event('focus'));
      await vi.waitFor(() => expect(alignPaletteToPointer).toHaveBeenCalled());
      const row = firstRow(container);
      await fireEvent.mouseDown(row);
      placing.resolve(true);
      await settle();
      // A middle press after the placement landed, before the left one ends.
      await fireEvent.mouseDown(row, { button: 1 });
      await fireEvent.click(row, { detail: 1 });
      expect(confirmClickedEntry).not.toHaveBeenCalled();
    });

    it('measures the rows only once a search queued behind the showing has landed', async () => {
      const container = pointerPalette();
      const landed = Promise.withResolvers<undefined>();
      vi.mocked(searchesSettled).mockReturnValueOnce(landed.promise);
      window.dispatchEvent(new Event('focus'));
      await settle();
      expect(alignPaletteToPointer).not.toHaveBeenCalled();
      await pointerClick(firstRow(container));
      expect(confirmClickedEntry).not.toHaveBeenCalled();
      landed.resolve(undefined);
      await vi.waitFor(() => expect(alignPaletteToPointer).toHaveBeenCalled());
      await settle();
      await pointerClick(firstRow(container));
      expect(confirmClickedEntry).toHaveBeenCalledWith('a');
    });

    it('keeps Enter live while the placement is pending', async () => {
      pointerPalette();
      vi.mocked(alignPaletteToPointer).mockReturnValueOnce(new Promise(() => undefined));
      window.dispatchEvent(new Event('focus'));
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }));
      expect(confirmSelection).toHaveBeenCalled();
    });

    it('lets clicks act once a placement fails', async () => {
      const container = pointerPalette();
      vi.mocked(alignPaletteToPointer).mockRejectedValueOnce(new Error('no monitor'));
      window.dispatchEvent(new Event('focus'));
      await vi.waitFor(() => expect(alignPaletteToPointer).toHaveBeenCalled());
      await settle();
      await pointerClick(firstRow(container));
      expect(confirmClickedEntry).toHaveBeenCalledWith('a');
    });

    it('lets clicks act once a key stopped the placement', async () => {
      const container = pointerPalette();
      vi.mocked(alignPaletteToPointer).mockClear();
      window.dispatchEvent(new Event('focus'));
      window.dispatchEvent(new KeyboardEvent('keydown', { key: 'a' }));
      await settle();
      expect(alignPaletteToPointer).not.toHaveBeenCalled();
      // Typing changed what the user is looking at: a click is aimed at it.
      await pointerClick(firstRow(container));
      expect(confirmClickedEntry).toHaveBeenCalledWith('a');
    });

    it('keeps holding when the window moved aside at a screen edge, until the pointer moves', async () => {
      const container = pointerPalette();
      vi.mocked(alignPaletteToPointer).mockResolvedValueOnce(false);
      window.dispatchEvent(new Event('focus'));
      await vi.waitFor(() => expect(alignPaletteToPointer).toHaveBeenCalled());
      await settle();
      await pointerClick(firstRow(container));
      expect(confirmClickedEntry).not.toHaveBeenCalled();
      window.dispatchEvent(new MouseEvent('mousemove', { bubbles: true, movementX: 3 }));
      await pointerClick(firstRow(container));
      expect(confirmClickedEntry).toHaveBeenCalledWith('a');
    });

    it('releases a centred showing without waiting for its list', async () => {
      const container = pointerPalette();
      vi.mocked(palettePlacedAtPointer).mockResolvedValueOnce(false);
      vi.mocked(runQuery).mockReturnValueOnce(new Promise(() => undefined));
      window.dispatchEvent(new Event('focus'));
      await settle();
      await pointerClick(firstRow(container));
      expect(confirmClickedEntry).toHaveBeenCalledWith('a');
    });

    it('keeps holding when an earlier showing’s placement settles', async () => {
      const container = pointerPalette();
      const firstNumber = Promise.withResolvers<number | null>();
      const placing = Promise.withResolvers<boolean>();
      vi.mocked(currentPaletteSession)
        .mockReturnValueOnce(firstNumber.promise)
        .mockResolvedValueOnce(8);
      vi.mocked(alignPaletteToPointer).mockReturnValueOnce(placing.promise);
      window.dispatchEvent(new Event('focus'));
      // Shown again before the first showing learned its number.
      window.dispatchEvent(new Event('focus'));
      await vi.waitFor(() => expect(alignPaletteToPointer).toHaveBeenCalled());
      expect(vi.mocked(alignPaletteToPointer).mock.calls.map(([session]) => session)).toEqual([8]);
      firstNumber.resolve(7);
      await settle();
      await pointerClick(firstRow(container));
      expect(confirmClickedEntry).not.toHaveBeenCalled();
      placing.resolve(true);
      await settle();
      await pointerClick(firstRow(container));
      expect(confirmClickedEntry).toHaveBeenCalledWith('a');
    });

    it('leaves a centred palette where it is', async () => {
      vi.mocked(isTauri).mockReturnValue(true);
      searchState.results = [resultRow('a', 'alpha')];
      settingsState.settings = {
        paletteRowCount: 8,
        palettePosition: 'center',
        paletteHotkeys: {},
      } as unknown as NonNullable<typeof settingsState.settings>;
      render(Palette);
      vi.mocked(palettePlacedAtPointer).mockResolvedValue(false);
      window.dispatchEvent(new Event('focus'));
      await tick();
      await tick();
      expect(alignPaletteToPointer).not.toHaveBeenCalled();
    });
  });

  describe('compact layout', () => {
    beforeEach(() => {
      vi.mocked(isTauri).mockReturnValue(true);
      vi.mocked(fitPaletteWidth).mockClear();
      vi.mocked(paletteRoom).mockClear();
    });
    afterEach(() => {
      vi.mocked(isTauri).mockReturnValue(false);
      previewState.entryId = undefined;
      previewState.preview = undefined;
    });

    it('shows the list alone and the preview beside it without resizing the window', async () => {
      const item = resultRow('r1', 'alpha');
      vi.mocked(currentSelection).mockReturnValue(item);
      searchState.results = [item];
      compactSettings();
      const { container, getByRole } = render(Palette);
      await settled();
      expect(card()).toBeNull();
      expect(fitPaletteWidth).toHaveBeenCalledExactlyOnceWith(480, false, STAGE_INSETS);

      await togglePreview();
      expect(card()?.dataset['side']).toBe('right');
      expect(card()?.querySelector('.preview-pane')).toBeTruthy();
      // The list's card holds the list and nothing else.
      expect(container.querySelector('.palette .preview-pane')).toBeNull();
      expect(container.querySelector('.palette .result-list')).toBeTruthy();

      // Escape closes the preview before it would close the palette.
      await fireEvent.keyDown(getByRole('combobox'), { key: 'Escape' });
      await settled();
      expect(card()).toBeNull();
      expect(closePalette).not.toHaveBeenCalled();
      expect(fitPaletteWidth).toHaveBeenCalledOnce();
    });

    it('reports what it painted, so clicks beside it reach what is behind', async () => {
      const item = resultRow('r1', 'alpha');
      vi.mocked(currentSelection).mockReturnValue(item);
      searchState.results = [item];
      compactSettings();
      const height = vi.spyOn(HTMLElement.prototype, 'offsetHeight', 'get').mockReturnValue(580);
      render(Palette);
      await settled();
      const list = { x: STAGE_INSETS.left, y: STAGE_INSETS.top, width: 480, height: 580 };
      expect(setPaletteRegions).toHaveBeenLastCalledWith([list]);
      await togglePreview();
      const regions = vi.mocked(setPaletteRegions).mock.lastCall?.[0] ?? [];
      expect(regions).toHaveLength(3);
      expect(regions[1]).toMatchObject({ x: STAGE_INSETS.left + 492, width: 240 });
      // The gap between them belongs to the palette where they face each other.
      expect(regions[2]).toMatchObject({ x: STAGE_INSETS.left + 480, width: 12 });
      await togglePreview();
      expect(setPaletteRegions).toHaveBeenLastCalledWith([list]);
      // The backend forgets them when it hides the window.
      vi.mocked(setPaletteRegions).mockClear();
      window.dispatchEvent(new Event('focus'));
      expect(setPaletteRegions).toHaveBeenCalledWith([list]);
      height.mockRestore();
    });

    it('opens on the left without room on the right, and asks again after a move', async () => {
      const room = { left: 700, top: 200, right: 60, bottom: 200 };
      vi.mocked(paletteRoom).mockResolvedValueOnce(room);
      const moved: ((payload: never) => void)[] = [];
      vi.mocked(subscribe).mockImplementation((event, handler) => {
        if (event === TAURI_EVENTS.paletteMoved) moved.push(handler);
        return () => {};
      });
      const item = resultRow('r1', 'alpha');
      vi.mocked(currentSelection).mockReturnValue(item);
      searchState.results = [item];
      compactSettings();
      render(Palette);
      await togglePreview();
      expect(card()?.dataset['side']).toBe('left');

      // Dragged to the other edge: placed again once the window rests.
      vi.mocked(paletteRoom).mockResolvedValueOnce({ ...room, left: 60, right: 700 });
      for (const handler of [...moved, ...moved]) handler(undefined as never);
      await vi.waitFor(() => expect(card()?.dataset['side']).toBe('right'));
      expect(paletteRoom).toHaveBeenCalledTimes(2);
    });

    it('shows the preview over the list when neither side has room', async () => {
      const cramped = { left: 100, top: 200, right: 100, bottom: 200 };
      vi.mocked(paletteRoom).mockResolvedValueOnce(cramped);
      const item = resultRow('r1', 'alpha');
      vi.mocked(currentSelection).mockReturnValue(item);
      searchState.results = [item];
      compactSettings();
      const { container } = render(Palette);
      await togglePreview();
      expect(card()).toBeNull();
      expect(container.querySelector('.palette .body.preview-only .preview-pane')).toBeTruthy();
      await togglePreview();
      expect(container.querySelector('.preview-pane')).toBeNull();
      expect(container.querySelector('.result-list')).toBeTruthy();
    });

    it('drops an answer about the room for a preview closed meanwhile', async () => {
      const answer = Promise.withResolvers<Edges>();
      vi.mocked(paletteRoom).mockReturnValueOnce(answer.promise);
      const item = resultRow('r1', 'alpha');
      vi.mocked(currentSelection).mockReturnValue(item);
      searchState.results = [item];
      compactSettings();
      const { container } = render(Palette);
      await togglePreview();
      // Not shown before it is known where it fits.
      expect(card()).toBeNull();
      await togglePreview();
      answer.resolve({ left: 0, top: 0, right: 0, bottom: 0 });
      await settled();
      expect(card()).toBeNull();
      expect(container.querySelector('.result-list')).toBeTruthy();
    });

    it('opens the join on selection and respects dismissal until the selection ends', async () => {
      searchState.results = [resultRow('a', 'alpha'), resultRow('b', 'bravo')];
      compactSettings();
      const { getByTestId, queryByTestId } = render(Palette);
      window.dispatchEvent(new Event('focus'));
      toggleMultiSelect('a');
      await settled();
      expect(card()?.querySelector('[data-testid="combined-preview"]')).toBeTruthy();
      const open = getByTestId('status-open-preview');
      expect(open.getAttribute('aria-expanded')).toBe('true');
      await fireEvent.click(open);
      toggleMultiSelect('b');
      await settled();
      expect(queryByTestId('combined-preview')).toBeNull();
      expect(multiSelectState.selected.size).toBe(2);
      await togglePreview();
      expect(getByTestId('combined-preview')).toBeTruthy();
      clearMultiSelect();
      await settled();
      expect(card()).toBeNull();
      toggleMultiSelect('b');
      await settled();
      expect(getByTestId('combined-preview')).toBeTruthy();
    });

    it('never covers the list with a join unless requested', async () => {
      const room = { left: 100, top: 200, right: 100, bottom: 200 };
      vi.mocked(paletteRoom).mockResolvedValueOnce(room).mockResolvedValueOnce(room);
      const item = resultRow('a', 'alpha');
      vi.mocked(currentSelection).mockReturnValue(item);
      searchState.results = [item];
      compactSettings();
      const { container, queryByTestId } = render(Palette);
      window.dispatchEvent(new Event('focus'));
      toggleMultiSelect('a');
      await settled();
      expect(paletteRoom).toHaveBeenCalledOnce();
      expect(queryByTestId('combined-preview')).toBeNull();
      expect(container.querySelector('.result-list')).toBeTruthy();
      await togglePreview();
      expect(queryByTestId('combined-preview')).toBeTruthy();
      expect(container.querySelector('.result-list')).toBeNull();
      clearMultiSelect();
      await settled();
      expect(queryByTestId('combined-preview')).toBeNull();
      expect(container.querySelector('.result-list')).toBeTruthy();
    });

    it('keeps a preview that was open before the selection', async () => {
      const item = resultRow('a', 'alpha');
      vi.mocked(currentSelection).mockReturnValue(item);
      searchState.results = [item];
      compactSettings();
      const { getByTestId } = render(Palette);
      await togglePreview();
      toggleMultiSelect('a');
      await settled();
      expect(getByTestId('combined-preview')).toBeTruthy();
      clearMultiSelect();
      await settled();
      expect(card()?.querySelector('.preview-pane')).toBeTruthy();
    });

    it('hands focus back when Escape ends the selection under a footer button', async () => {
      searchState.results = [resultRow('a', 'alpha')];
      compactSettings();
      const { getByRole, getByTestId } = render(Palette);
      toggleMultiSelect('a');
      await settled();
      const open = getByTestId('status-open-preview');
      open.focus();
      await fireEvent.keyDown(open, { key: 'Escape' });
      await settled();
      expect(multiSelectState.selected.size).toBe(0);
      expect(document.activeElement).toBe(getByRole('combobox'));
    });

    it('keeps the preview header button for the full-width preview and focus on close', async () => {
      const item = resultRow('r1', 'alpha');
      vi.mocked(currentSelection).mockReturnValue(item);
      searchState.results = [item];
      compactSettings();
      const { container, getByTestId } = render(Palette);
      await togglePreview();
      // The preview's own button opens the full-width view, not a toggle.
      await fireEvent.click(getByTestId('preview-expand'));
      await settled();
      expect(container.querySelector('.palette .body.preview-only')).toBeTruthy();
      expect(card()).toBeNull();
      await fireEvent.click(getByTestId('preview-expand'));
      await settled();
      expect(card()).toBeTruthy();
      // Closing it from the footer while it holds focus hands focus on.
      const footer = getByTestId('status-open-preview');
      footer.focus();
      await fireEvent.click(footer);
      await settled();
      expect(card()).toBeNull();
      expect(document.activeElement).not.toBe(document.body);
    });

    it('starts every showing with the list alone, centred', async () => {
      searchState.results = [resultRow('a', 'alpha')];
      compactSettings();
      render(Palette);
      await togglePreview();
      window.dispatchEvent(new Event('focus'));
      await settled();
      expect(card()).toBeNull();
      expect(fitPaletteWidth).toHaveBeenLastCalledWith(480, true, STAGE_INSETS);
    });
  });

  it('takes a held Enter for one press', async () => {
    searchState.results = [resultRow('a', 'alpha')];
    const { getByRole } = render(Palette);
    await fireEvent.keyDown(getByRole('combobox'), { key: 'Enter' });
    await fireEvent.keyDown(getByRole('combobox'), { key: 'Enter', repeat: true });
    expect(confirmSelection).toHaveBeenCalledTimes(1);
  });

  it('pastes the row a pointer click lands on, by its id', async () => {
    searchState.results = [resultRow('a', 'alpha'), resultRow('b', 'bravo')];
    const { getAllByRole } = render(Palette);
    await fireEvent.click(getAllByRole('option')[1]!, { detail: 1 });
    expect(confirmClickedEntry).toHaveBeenCalledWith('b');
    expect(confirmSelection).not.toHaveBeenCalled();
  });

  it('stands its shortcuts down while the clear-history dialog is open', async () => {
    const item = resultRow('r1', 'secret');
    vi.mocked(currentSelection).mockReturnValue(item);
    searchState.results = [item];
    settingsState.settings = {
      paletteRowCount: 8,
    } as unknown as NonNullable<typeof settingsState.settings>;
    capabilitiesState.capabilities = {
      platform: 'macos',
      autoPaste: { status: 'requiresPermission', permission: 'accessibility', message: '' },
    } as PlatformCapabilities;

    const { container, findByTestId } = render(Palette);
    const input = container.querySelector('input[type="text"]');
    expect(input).not.toBeNull();
    await fireEvent.keyDown(input!, { key: 'Backspace', metaKey: true, altKey: true });
    await findByTestId('clear-history-confirm');

    window.dispatchEvent(dispatch({ key: 'Enter' }));
    window.dispatchEvent(dispatch({ key: 'Backspace', metaKey: true }));
    window.dispatchEvent(dispatch({ key: 'p', metaKey: true }));
    window.dispatchEvent(dispatch({ key: 'ArrowDown' }));
    expect(confirmSelection).not.toHaveBeenCalled();
    expect(deleteSelection).not.toHaveBeenCalled();
    expect(togglePinSelection).not.toHaveBeenCalled();
    expect(selectNext).not.toHaveBeenCalled();
  });

  it('stands its shortcuts down while the open-URL dialog is open', async () => {
    const item = urlRow('u1', 'https://example.com/');
    vi.mocked(currentSelection).mockReturnValue(item);
    searchState.results = [item];
    previewState.entryId = 'u1';
    previewState.sensitivity = 'Public';
    previewState.preview = urlPreview('u1', 'https://example.com/');
    settingsState.settings = {
      paletteRowCount: 8,
      paletteHotkeys: { 'open-preview': 'Alt+e' },
    } as unknown as NonNullable<typeof settingsState.settings>;
    capabilitiesState.capabilities = {
      platform: 'macos',
      autoPaste: { status: 'requiresPermission', permission: 'accessibility', message: '' },
    } as PlatformCapabilities;

    const { container, findByTestId } = render(Palette);
    const input = container.querySelector('input[type="text"]');
    expect(input).not.toBeNull();
    await fireEvent.keyDown(input!, { key: 'e', altKey: true });
    await tick();
    await fireEvent.keyDown(input!, { key: 'Enter' });
    await findByTestId('preview-url-confirm');

    window.dispatchEvent(dispatch({ key: 'Enter' }));
    window.dispatchEvent(dispatch({ key: 'Backspace', metaKey: true }));
    window.dispatchEvent(dispatch({ key: 'p', metaKey: true }));
    expect(confirmSelection).not.toHaveBeenCalled();
    expect(deleteSelection).not.toHaveBeenCalled();
    expect(togglePinSelection).not.toHaveBeenCalled();
  });

  it('lets the IME keep the Enter that commits a 変換 instead of pasting', async () => {
    // Regression: with a Japanese IME, the Enter that confirms a candidate
    // conversion arrives as a keydown flagged `isComposing`. The palette must
    // stand down so the input commits the text rather than pasting the entry.
    const { container } = render(Palette);
    const input = container.querySelector('input[type="text"]');
    // Assert the target exists so this negative test can't pass vacuously if
    // the selector ever stops matching and no keydown is dispatched.
    expect(input).not.toBeNull();
    await fireEvent.keyDown(input!, { key: 'Enter', isComposing: true });
    expect(confirmSelection).not.toHaveBeenCalled();
  });

  it('does not close the palette when Escape cancels an IME conversion', async () => {
    vi.mocked(isTauri).mockReturnValue(true);
    const { container } = render(Palette);
    const input = container.querySelector('input[type="text"]');
    expect(input).not.toBeNull();
    await fireEvent.keyDown(input!, { key: 'Escape', isComposing: true });
    expect(closePalette).not.toHaveBeenCalled();
  });

  it('opens the standalone settings window on Cmd+, inside the Tauri runtime', async () => {
    vi.mocked(isTauri).mockReturnValue(true);
    // Pin the platform: once `isTauri()` reports true, `paletteBindingsFor`
    // consults `navigator.userAgent` as a pre-hydration hint. On Linux/Windows
    // CI runners jsdom's UA matches `Linux`, which swaps Cmd+, to Ctrl+, and
    // the metaKey event below would no longer hit the binding.
    capabilitiesState.capabilities = {
      platform: 'macos',
      autoPaste: { status: 'requiresPermission', permission: 'accessibility', message: '' },
    } as PlatformCapabilities;
    const { container } = render(Palette);
    const input = container.querySelector('input[type="text"]');
    if (input) await fireEvent.keyDown(input, { key: ',', metaKey: true });
    expect(openSettingsWindow).toHaveBeenCalled();
    expect(showSettings).not.toHaveBeenCalled();
  });

  it('closes the palette on Escape inside the Tauri runtime', async () => {
    vi.mocked(isTauri).mockReturnValue(true);
    const { container } = render(Palette);
    const session = paletteSessionToken();
    const input = container.querySelector('input[type="text"]');
    if (input) await fireEvent.keyDown(input, { key: 'Escape' });
    expect(closePalette).toHaveBeenCalled();
    // Closing ends the session, so an Enter still waiting on its search
    // does not paste into whatever the user went back to.
    expect(isPaletteSessionCurrent(session)).toBe(false);
  });

  it('moves the window by its top area, for the showing on screen', async () => {
    vi.mocked(isTauri).mockReturnValue(true);
    vi.mocked(currentPaletteSession).mockResolvedValue(7);
    const { getByTestId } = render(Palette);
    window.dispatchEvent(new Event('focus'));
    await fireEvent.mouseDown(getByTestId('palette-drag-area'), { button: 0 });
    await vi.waitFor(() => expect(dragPalette).toHaveBeenCalledWith(7));
    // The buttons beside the field keep their clicks.
    vi.mocked(dragPalette).mockClear();
    await fireEvent.mouseDown(getByTestId('palette-keep-open'), { button: 0 });
    expect(dragPalette).not.toHaveBeenCalled();
    vi.mocked(isTauri).mockReturnValue(false);
  });

  describe('cursor keys from Settings', () => {
    it.each(['windows', 'linuxWayland'] as const)(
      'steps one row per press with Ctrl+N / Ctrl+P on %s once assigned',
      async (platform) => {
        onPlatform(platform);
        useSettings({
          pin: 'CmdOrCtrl+Alt+P',
          'select-next': 'CmdOrCtrl+N',
          'select-previous': 'CmdOrCtrl+P',
        });
        const { getByRole } = render(Palette);
        const box = getByRole('combobox');
        await fireEvent.keyDown(box, { key: 'n', ctrlKey: true });
        await fireEvent.keyDown(box, { key: 'p', ctrlKey: true });
        expect(selectNext).toHaveBeenCalledTimes(1);
        expect(selectPrev).toHaveBeenCalledTimes(1);
        expect(togglePinSelection).not.toHaveBeenCalled();
        await fireEvent.keyDown(box, { key: 'p', ctrlKey: true, altKey: true });
        expect(togglePinSelection).toHaveBeenCalledTimes(1);
      },
    );

    it.each(['macos', 'windows', 'linuxWayland'] as const)(
      'keeps the arrows on %s with the extra keys switched off',
      async (platform) => {
        onPlatform(platform);
        useSettings({ 'select-next': '', 'select-previous': '' });
        const { getByRole } = render(Palette);
        const box = getByRole('combobox');
        await fireEvent.keyDown(box, { key: 'n', ctrlKey: true });
        expect(selectNext).not.toHaveBeenCalled();
        await fireEvent.keyDown(box, { key: 'ArrowDown' });
        await fireEvent.keyDown(box, { key: 'ArrowUp' });
        expect(selectNext).toHaveBeenCalledTimes(1);
        expect(selectPrev).toHaveBeenCalledTimes(1);
      },
    );

    it('applies a change from Settings without reopening', async () => {
      onPlatform('macos');
      useSettings({});
      const { getByRole } = render(Palette);
      const box = getByRole('combobox');
      await fireEvent.keyDown(box, { key: 'n', ctrlKey: true });
      expect(selectNext).toHaveBeenCalledTimes(1);
      useSettings({ 'select-next': 'Alt+J' });
      await tick();
      await fireEvent.keyDown(box, { key: 'n', ctrlKey: true });
      await fireEvent.keyDown(box, { key: 'j', altKey: true });
      expect(selectNext).toHaveBeenCalledTimes(2);
    });

    it('leaves an assigned key to an IME composition', async () => {
      onPlatform('windows');
      useSettings({ 'multi-select': 'CmdOrCtrl+M', 'select-next': 'CmdOrCtrl+J' });
      const { getByRole } = render(Palette);
      await fireEvent.keyDown(getByRole('combobox'), {
        key: 'j',
        ctrlKey: true,
        isComposing: true,
      });
      expect(selectNext).not.toHaveBeenCalled();
    });
  });

  describe('text marked in the preview', () => {
    beforeEach(() => {
      const item = resultRow('a', 'alpha');
      searchState.results = [item];
      vi.mocked(currentSelection).mockReturnValue(item);
    });
    afterEach(() => {
      window.getSelection()?.removeAllRanges();
    });

    it('takes the copy chord from a palette action only while text is marked', async () => {
      useSettings({ 'copy-without-paste': 'Cmd+C' });
      const { container } = render(Palette);
      markPreview(container);
      expect(await pressCopyChord()).toBe(true);
      expect(copySelection).not.toHaveBeenCalled();

      window.getSelection()?.removeAllRanges();
      expect(await pressCopyChord()).toBe(false);
      expect(copySelection).toHaveBeenCalled();
    });

    it('is let go when the palette hides', async () => {
      const { container } = render(Palette);
      markPreview(container);
      window.dispatchEvent(new Event('blur'));
      await tick();
      expect(window.getSelection()?.isCollapsed ?? true).toBe(true);
    });
  });

  describe('kept open', () => {
    afterEach(() => {
      releaseKeepOpen();
      vi.mocked(isTauri).mockReturnValue(false);
    });

    it('stops reading previews when hidden natively', async () => {
      // A palette kept open ignores `blur`, so only the native hide notice tells
      // it the window left the screen (the shortcut or the tray closing it).
      let fireHidden: (() => void) | undefined;
      vi.mocked(subscribe).mockImplementation(((name: string, handler: () => void) => {
        if (name === 'nagori://palette_hidden') fireHidden = handler;
        return () => undefined;
      }) as unknown as typeof subscribe);
      onTestFinished(() => {
        vi.mocked(subscribe).mockImplementation(() => () => undefined);
      });
      const item = resultRow('a', 'alpha');
      searchState.results = [item];
      vi.mocked(currentSelection).mockReturnValue(item);
      render(Palette);
      await setKeepOpen(true);
      await tick();
      expect(fireHidden).toBeTruthy();
      window.dispatchEvent(new Event('blur'));
      await tick();
      expect(resetPreview).not.toHaveBeenCalled();

      fireHidden?.();
      await tick();
      expect(resetPreview).toHaveBeenCalled();
      const asked = vi.mocked(hydratePreview).mock.calls.length;
      window.dispatchEvent(new Event('focus'));
      await vi.waitFor(() =>
        expect(vi.mocked(hydratePreview).mock.calls.length).toBeGreaterThan(asked),
      );
      expect(vi.mocked(hydratePreview).mock.calls.at(-1)?.[0]).toBe('a');
    });

    it('does not resume previews when hidden while a focus is still being answered', async () => {
      let fireHidden: (() => void) | undefined;
      vi.mocked(subscribe).mockImplementation(((name: string, handler: () => void) => {
        if (name === 'nagori://palette_hidden') fireHidden = handler;
        return () => undefined;
      }) as unknown as typeof subscribe);
      onTestFinished(() => {
        vi.mocked(subscribe).mockImplementation(() => () => undefined);
      });
      vi.mocked(isTauri).mockReturnValue(true);
      vi.mocked(currentPaletteSession).mockResolvedValue(7);
      const item = resultRow('a', 'alpha');
      searchState.results = [item];
      vi.mocked(currentSelection).mockReturnValue(item);
      render(Palette);
      window.dispatchEvent(new Event('focus'));
      await vi.waitFor(() => expect(resumePendingQuery).toHaveBeenCalled());
      await setKeepOpen(true);
      fireHidden?.();
      await tick();

      // Focus comes back, and the shortcut hides the palette again before the
      // backend says which showing is open.
      let answer: ((session: number) => void) | undefined;
      vi.mocked(currentPaletteSession).mockReturnValueOnce(
        new Promise<number>((resolve) => {
          answer = resolve;
        }),
      );
      const asked = vi.mocked(hydratePreview).mock.calls.length;
      window.dispatchEvent(new Event('focus'));
      await tick();
      fireHidden?.();
      answer?.(7);
      await new Promise((resolve) => setTimeout(resolve, 0));
      await tick();
      expect(vi.mocked(hydratePreview).mock.calls.length).toBe(asked);
    });

    it('drops the combined preview when hidden natively and joins again on showing', async () => {
      let fireHidden: (() => void) | undefined;
      vi.mocked(subscribe).mockImplementation(((name: string, handler: () => void) => {
        if (name === 'nagori://palette_hidden') fireHidden = handler;
        return () => undefined;
      }) as unknown as typeof subscribe);
      onTestFinished(() => {
        vi.mocked(subscribe).mockImplementation(() => () => undefined);
        vi.mocked(previewEntriesCombined).mockReset();
        resetCombinedPreview();
      });
      vi.mocked(isTauri).mockReturnValue(true);
      vi.mocked(currentPaletteSession).mockResolvedValue(7);
      let answer: ((preview: { text: string }) => void) | undefined;
      vi.mocked(previewEntriesCombined).mockReturnValue(
        new Promise((resolve) => {
          answer = resolve as typeof answer;
        }),
      );
      searchState.results = [resultRow('a', 'alpha'), resultRow('b', 'bravo')];
      render(Palette);
      window.dispatchEvent(new Event('focus'));
      await vi.waitFor(() => expect(resumePendingQuery).toHaveBeenCalled());
      await setKeepOpen(true);
      toggleMultiSelect('a');
      toggleMultiSelect('b');
      await tick();
      expect(previewEntriesCombined).toHaveBeenCalledTimes(1);

      fireHidden?.();
      await tick();
      // The answer to the join asked before hiding arrives late: dropped.
      answer?.({ text: 'alpha\nbravo' });
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(combinedPreviewState.preview).toBeUndefined();
      // A list refresh while hidden asks for nothing.
      searchState.results = [...searchState.results];
      await tick();
      expect(previewEntriesCombined).toHaveBeenCalledTimes(1);

      vi.mocked(previewEntriesCombined).mockResolvedValue({
        text: 'alpha\nbravo',
      } as Awaited<ReturnType<typeof previewEntriesCombined>>);
      window.dispatchEvent(new Event('focus'));
      await vi.waitFor(() => expect(previewEntriesCombined).toHaveBeenCalledTimes(2));
    });

    it('toggles from the search row and with ⌘⇧P, showing its state', async () => {
      // The macOS chord, whatever host runs the tests (a Linux runner's UA
      // would otherwise turn ⌘⇧P into Ctrl+Shift+P).
      capabilitiesState.capabilities = {
        platform: 'macos',
        autoPaste: { status: 'requiresPermission', permission: 'accessibility', message: '' },
      } as PlatformCapabilities;
      const { getByTestId, getByRole } = render(Palette);
      const toggle = getByTestId('palette-keep-open');
      expect(toggle.getAttribute('aria-pressed')).toBe('false');
      expect(toggle.getAttribute('aria-label')).toBe('Keep palette open');
      await fireEvent.click(toggle);
      expect(keepOpenState.kept).toBe(true);
      expect(toggle.getAttribute('aria-pressed')).toBe('true');
      // The same chord lets go again.
      await fireEvent.keyDown(getByRole('combobox'), { key: 'P', metaKey: true, shiftKey: true });
      expect(keepOpenState.kept).toBe(false);
      expect(toggle.getAttribute('aria-pressed')).toBe('false');
      // Plain ⌘P still pins the entry.
      await fireEvent.keyDown(getByRole('combobox'), { key: 'p', metaKey: true });
      expect(togglePinSelection).toHaveBeenCalled();
      expect(keepOpenState.kept).toBe(false);
    });

    it('keeps its search and action menu while the user works in another app', async () => {
      const item = resultRow('a', 'alpha');
      searchState.query = 'invoice';
      searchState.results = [item];
      vi.mocked(currentSelection).mockReturnValue(item);
      const { getByTestId } = render(Palette);
      await setKeepOpen(true);
      await fireEvent.click(getByTestId('status-open-actions'));
      window.dispatchEvent(new Event('blur'));
      await tick();
      expect(getByTestId('action-inspector')).toBeTruthy();
      // Coming back is the same showing: nothing is re-run or reset.
      window.dispatchEvent(new Event('focus'));
      await tick();
      await tick();
      expect(runQuery).not.toHaveBeenCalled();
      expect(resumePendingQuery).not.toHaveBeenCalled();
      expect(getByTestId('action-inspector')).toBeTruthy();
    });

    it('starts a new showing when the kept one was closed meanwhile', async () => {
      vi.mocked(isTauri).mockReturnValue(true);
      vi.mocked(currentPaletteSession).mockResolvedValue(7);
      render(Palette);
      window.dispatchEvent(new Event('focus'));
      await vi.waitFor(() => expect(resumePendingQuery).toHaveBeenCalled());
      await setKeepOpen(true);
      vi.mocked(resumePendingQuery).mockClear();
      // The shortcut closed it while the user was elsewhere and opened a new
      // showing.
      vi.mocked(currentPaletteSession).mockResolvedValue(8);
      window.dispatchEvent(new Event('focus'));
      await vi.waitFor(() => expect(resumePendingQuery).toHaveBeenCalled());
      expect(keepOpenState.kept).toBe(false);
    });

    it('lets go when Escape closes it', async () => {
      vi.mocked(isTauri).mockReturnValue(true);
      const { getByRole } = render(Palette);
      await setKeepOpen(true);
      await fireEvent.keyDown(getByRole('combobox'), { key: 'Escape' });
      expect(closePalette).toHaveBeenCalled();
      expect(keepOpenState.kept).toBe(false);
    });
  });

  it('does not call closePalette outside Tauri', async () => {
    vi.mocked(isTauri).mockReturnValue(false);
    const { container } = render(Palette);
    const input = container.querySelector('input[type="text"]');
    if (input) await fireEvent.keyDown(input, { key: 'Escape' });
    expect(closePalette).not.toHaveBeenCalled();
  });

  it('ignores keys without a binding', async () => {
    const { container } = render(Palette);
    const input = container.querySelector('input[type="text"]');
    if (input) await fireEvent.keyDown(input, { key: 'q' });
    expect(selectNext).not.toHaveBeenCalled();
    expect(confirmSelection).not.toHaveBeenCalled();
  });

  it('docks the action inspector on Cmd+K', async () => {
    const { container } = render(Palette);
    const input = container.querySelector('input[type="text"]');
    expect(container.querySelector('[data-testid="action-inspector"]')).toBeNull();
    if (input) await fireEvent.keyDown(input, { key: 'k', metaKey: true });
    // The inspector is a docked panel, not a modal: opening flips a local
    // state and mounts it into the palette body's right column.
    expect(container.querySelector('[data-testid="action-inspector"]')).toBeTruthy();
  });

  it('floats the action menu over the preview pane and hands the focus back on close', async () => {
    const item = resultRow('r1', 'snippet');
    vi.mocked(currentSelection).mockReturnValue(item);
    searchState.results = [item];
    settingsState.settings = {
      paletteRowCount: 8,
      paletteHotkeys: {},
    } as unknown as NonNullable<typeof settingsState.settings>;

    const { container } = render(Palette);
    const input = container.querySelector('input[type="text"]');
    // Idle: preview pane owns the right column, inspector is unmounted.
    expect(container.querySelector('.preview-pane')).toBeTruthy();
    expect(container.querySelector('[data-testid="action-inspector"]')).toBeNull();

    // Open actions: the menu floats over the palette; the preview stays put.
    (input as HTMLElement | null)?.focus();
    if (input) await fireEvent.keyDown(input, { key: 'k', metaKey: true });
    expect(container.querySelector('[data-testid="action-inspector"]')).toBeTruthy();
    expect(container.querySelector('.preview-pane')).toBeTruthy();

    // Escape closes the menu and the focus goes back where it was.
    if (input) await fireEvent.keyDown(input, { key: 'Escape' });
    await tick();
    expect(container.querySelector('[data-testid="action-inspector"]')).toBeNull();
    expect(document.activeElement).toBe(input);
  });

  it('toggles the inspector closed on a second Cmd+K', async () => {
    const { container } = render(Palette);
    const input = container.querySelector('input[type="text"]');
    if (input) await fireEvent.keyDown(input, { key: 'k', metaKey: true });
    expect(container.querySelector('[data-testid="action-inspector"]')).toBeTruthy();
    // Same chord again dismisses it (the window handler owns the toggle when
    // focus is outside the panel).
    if (input) await fireEvent.keyDown(input, { key: 'k', metaKey: true });
    expect(container.querySelector('[data-testid="action-inspector"]')).toBeNull();
  });

  it('opens the inspector from the status-bar actions button', async () => {
    const { container } = render(Palette);
    expect(container.querySelector('[data-testid="action-inspector"]')).toBeNull();
    const btn = container.querySelector('[data-testid="status-open-actions"]');
    expect(btn).toBeTruthy();
    await fireEvent.click(btn as HTMLElement);
    expect(container.querySelector('[data-testid="action-inspector"]')).toBeTruthy();
  });

  it('opens settings from the button beside the search field', async () => {
    const { getByTestId } = render(Palette);
    // Non-Tauri test context falls back to the in-process view toggle.
    await fireEvent.click(getByTestId('palette-open-settings'));
    expect(showSettings).toHaveBeenCalled();
  });

  it('offers the full-width preview from the footer only while the side pane is hidden', async () => {
    const item = resultRow('a', 'alpha');
    searchState.results = [item];
    vi.mocked(currentSelection).mockReturnValue(item);
    const { container, queryByTestId } = render(Palette);
    expect(queryByTestId('status-open-preview')).toBeNull();
    resizeElement(container.querySelector('.palette') as HTMLElement, 480);
    await tick();
    expect(queryByTestId('status-open-preview')).toBeTruthy();
  });

  it('freezes hover selection while the action inspector is open', async () => {
    // Regression: with the inspector docked there is no preview pane for a
    // hovered row to feed, so hover-to-select would only silently re-target the
    // inspector — cancelling an in-flight run or discarding a finished result
    // as the cursor crossed the list. Hover must be inert while it is open.
    const a = resultRow('a', 'alpha');
    const b = resultRow('b', 'bravo');
    vi.mocked(currentSelection).mockReturnValue(a);
    searchState.results = [a, b];
    settingsState.settings = {
      paletteRowCount: 8,
      paletteHotkeys: {},
    } as unknown as NonNullable<typeof settingsState.settings>;

    const { container } = render(Palette);
    const input = container.querySelector('input[type="text"]');
    if (input) await fireEvent.keyDown(input, { key: 'k', metaKey: true });
    expect(container.querySelector('[data-testid="action-inspector"]')).toBeTruthy();

    vi.mocked(selectByIndex).mockClear();
    const rows = container.querySelectorAll('[role="option"]');
    expect(rows.length).toBe(2);
    await fireEvent.mouseMove(rows[1] as Element, { screenX: 5, screenY: 5 });
    expect(selectByIndex).not.toHaveBeenCalled();
  });

  it('selects on hover again once the inspector is closed', async () => {
    const a = resultRow('a', 'alpha');
    const b = resultRow('b', 'bravo');
    vi.mocked(currentSelection).mockReturnValue(a);
    searchState.results = [a, b];

    const { container } = render(Palette);
    const rows = container.querySelectorAll('[role="option"]');
    vi.mocked(selectByIndex).mockClear();
    await fireEvent.mouseMove(rows[1] as Element, { screenX: 6, screenY: 5 });
    expect(selectByIndex).toHaveBeenCalledWith(1);
  });

  it('sends a key that lands outside the open actions back to them', async () => {
    // The menu owns the arrows and Enter. A key that reaches the palette from
    // elsewhere (focus dropped to the body) must neither move the selection
    // nor paste; it returns the focus to the actions instead.
    const a = resultRow('a', 'alpha');
    vi.mocked(currentSelection).mockReturnValue(a);
    searchState.results = [a, resultRow('b', 'bravo')];

    const { container, getByTestId } = render(Palette);
    const input = container.querySelector('input[type="text"]');
    if (input) await fireEvent.keyDown(input, { key: 'k', metaKey: true });
    vi.mocked(selectNext).mockClear();
    await fireEvent.keyDown(document.body, { key: 'ArrowDown' });
    await fireEvent.keyDown(document.body, { key: 'Enter' });
    expect(selectNext).not.toHaveBeenCalled();
    expect(confirmSelection).not.toHaveBeenCalled();
    expect(document.activeElement).toBe(getByTestId('action-inspector'));
  });

  it('puts the result list into reference mode while the inspector is open', async () => {
    const a = resultRow('a', 'alpha');
    vi.mocked(currentSelection).mockReturnValue(a);
    searchState.results = [a, resultRow('b', 'bravo')];
    settingsState.settings = {
      paletteRowCount: 8,
      paletteHotkeys: {},
    } as unknown as NonNullable<typeof settingsState.settings>;

    const { container } = render(Palette);
    const input = container.querySelector('input[type="text"]');
    // Closed: rows are live, not locked.
    expect(container.querySelector('.result-row.locked')).toBeNull();
    if (input) await fireEvent.keyDown(input, { key: 'k', metaKey: true });
    // Open: every row carries the locked class so the recede/lift applies.
    expect(container.querySelectorAll('.result-row.locked').length).toBe(2);
  });

  it('ignores list clicks while the inspector is open (no paste, no re-target)', async () => {
    // The list is a read-only reference surface while the inspector owns the
    // column: a click must not paste-and-dismiss (tearing down the palette) nor
    // re-target (cancelling a run). Both plain and modifier clicks are inert.
    const a = resultRow('a', 'alpha');
    const b = resultRow('b', 'bravo');
    vi.mocked(currentSelection).mockReturnValue(a);
    searchState.results = [a, b];
    capabilitiesState.capabilities = {
      platform: 'macos',
      autoPaste: { status: 'requiresPermission', permission: 'accessibility', message: '' },
    } as PlatformCapabilities;
    settingsState.settings = {
      paletteRowCount: 8,
      paletteHotkeys: {},
    } as unknown as NonNullable<typeof settingsState.settings>;

    const { container } = render(Palette);
    const input = container.querySelector('input[type="text"]');
    if (input) await fireEvent.keyDown(input, { key: 'k', metaKey: true });

    vi.mocked(selectByIndex).mockClear();
    const rows = container.querySelectorAll('[role="option"]');
    await fireEvent.click(rows[1] as Element);
    await fireEvent.click(rows[1] as Element, { metaKey: true });
    expect(selectByIndex).not.toHaveBeenCalled();
    expect(confirmSelection).not.toHaveBeenCalled();
  });

  it('makes per-row pin toggles inert while the inspector is open', async () => {
    // The list is a read-only reference surface while the inspector is open,
    // so the whole per-row pin affordance stands down.
    const a = resultRow('a', 'alpha');
    const b = resultRow('b', 'bravo');
    vi.mocked(currentSelection).mockReturnValue(a);
    searchState.results = [a, b];
    searchState.selectedIndex = 0;
    settingsState.settings = {
      paletteRowCount: 8,
      paletteHotkeys: {},
    } as unknown as NonNullable<typeof settingsState.settings>;

    const { container } = render(Palette);
    const input = container.querySelector('input[type="text"]');
    if (input) await fireEvent.keyDown(input, { key: 'k', metaKey: true });

    const pins = container.querySelectorAll('.pin-toggle');
    expect(pins.length).toBe(2);
    await fireEvent.click(pins[0] as Element);
    await fireEvent.click(pins[1] as Element);
    expect(togglePinAt).not.toHaveBeenCalled();
  });

  it('toggles a pin from its row button while the inspector is closed', async () => {
    const a = resultRow('a', 'alpha');
    const b = resultRow('b', 'bravo');
    vi.mocked(currentSelection).mockReturnValue(a);
    searchState.results = [a, b];

    const { container } = render(Palette);
    const pins = container.querySelectorAll('.pin-toggle');
    await fireEvent.click(pins[1] as Element);
    expect(togglePinAt).toHaveBeenCalledWith(1);
  });

  it('copies from the preview header and hides that button during multi-selection', async () => {
    const item = resultRow('r1', 'snippet');
    vi.mocked(currentSelection).mockReturnValue(item);
    searchState.results = [item, resultRow('r2', 'other')];
    settingsState.settings = {
      paletteRowCount: 8,
      paletteHotkeys: {},
    } as unknown as NonNullable<typeof settingsState.settings>;

    const { getByTestId, queryByTestId } = render(Palette);
    await fireEvent.click(getByTestId('preview-copy'));
    // The entry on screen is captured at the click, not re-read from the
    // live selection later.
    expect(copyEntryKeepingPalette).toHaveBeenCalledWith('r1');
    expect(confirmSelection).not.toHaveBeenCalled();

    multiSelectState.selected = new Set(['r1', 'r2']);
    await tick();
    expect(queryByTestId('preview-copy')).toBeNull();
  });

  it('keeps focus on a control when collapsing the preview hides its header', async () => {
    const item = resultRow('r1', 'snippet');
    vi.mocked(currentSelection).mockReturnValue(item);
    searchState.results = [item];
    const { container, getByTestId } = render(Palette);
    resizeElement(container.querySelector('.palette') as HTMLElement, 480);
    await tick();
    await fireEvent.click(getByTestId('status-open-preview'));
    const collapse = getByTestId('preview-expand');
    collapse.focus();
    await fireEvent.click(collapse);
    await tick();
    expect(container.querySelector('.preview-pane')).toBeNull();
    expect(document.activeElement).toBe(getByTestId('status-open-preview'));
  });

  it('keeps focus on a control when collapsing from the footer removes its button', async () => {
    const item = resultRow('r1', 'snippet');
    vi.mocked(currentSelection).mockReturnValue(item);
    searchState.results = [item];
    const user = userEvent.setup();
    const { container, getByTestId, queryByTestId } = render(Palette);
    await fireEvent.click(getByTestId('preview-expand'));
    const footerToggle = getByTestId('status-open-preview');
    footerToggle.focus();
    await fireEvent.click(footerToggle);
    await tick();
    await tick();
    // Two-pane again: the footer button is gone and the header toggle holds focus.
    expect(container.querySelector('.preview-pane.expanded')).toBeNull();
    expect(queryByTestId('status-open-preview')).toBeNull();
    expect(document.activeElement).toBe(getByTestId('preview-expand'));
    await user.keyboard('{Enter}');
    expect(confirmSelection).not.toHaveBeenCalled();
  });

  it.each([
    ['Escape', '{Escape}'],
    ['the open-preview chord', '{Meta>}e{/Meta}'],
  ])('keeps focus on a control when %s collapses the preview', async (_label, keys) => {
    const item = resultRow('r1', 'snippet');
    vi.mocked(currentSelection).mockReturnValue(item);
    searchState.results = [item];
    const user = userEvent.setup();
    const { container, getByTestId } = render(Palette);
    await fireEvent.click(getByTestId('preview-expand'));
    getByTestId('status-open-preview').focus();
    await user.keyboard(keys);
    await tick();
    await tick();
    expect(container.querySelector('.preview-pane.expanded')).toBeNull();
    expect(document.activeElement).not.toBe(document.body);
    expect(document.activeElement).toBe(getByTestId('preview-expand'));
    await user.keyboard('{Enter}');
    expect(confirmSelection).not.toHaveBeenCalled();
  });

  it('toggles the full-width preview from the preview header', async () => {
    const item = resultRow('r1', 'snippet');
    vi.mocked(currentSelection).mockReturnValue(item);
    searchState.results = [item];
    const { container, getByTestId } = render(Palette);
    await fireEvent.click(getByTestId('preview-expand'));
    expect(container.querySelector('.preview-pane.expanded')).toBeTruthy();
    await fireEvent.click(getByTestId('preview-expand'));
    expect(container.querySelector('.preview-pane.expanded')).toBeNull();
  });

  it('triggers Quick Look on Cmd+Y when the capability is available', async () => {
    vi.mocked(quickLookAvailable).mockReturnValue(true);
    const { container } = render(Palette);
    const input = container.querySelector('input[type="text"]');
    if (input) await fireEvent.keyDown(input, { key: 'y', metaKey: true });
    expect(previewSelection).toHaveBeenCalled();
  });

  it('does not trigger Quick Look when the capability is unavailable', async () => {
    vi.mocked(quickLookAvailable).mockReturnValue(false);
    const { container } = render(Palette);
    const input = container.querySelector('input[type="text"]');
    if (input) await fireEvent.keyDown(input, { key: 'y', metaKey: true });
    expect(previewSelection).not.toHaveBeenCalled();
  });

  // Stale-preview guard: the hydrate is debounced, so right after an arrow
  // press `previewState` still holds the *previously* selected row's body.
  // The pane must not paint that body against the freshly-selected row —
  // most jarringly a clip whose text is the status-bar "⚠ Auto-paste off"
  // warning. Until the store's `entryId` catches up to the live selection
  // the pane falls back to the selected row's own list snippet.
  it('falls back to the row snippet while the store still holds the prior entry', () => {
    const selected = resultRow('sel', 'SELECTED SNIPPET');
    searchState.results = [selected];
    vi.mocked(currentSelection).mockReturnValue(selected);
    // Store lags one entry behind: a different id with the warning body.
    previewState.entryId = 'other';
    previewState.preview = textPreview('other', '⚠ Auto-paste off — Accessibility not granted');

    const { container } = render(Palette);
    const body = container.querySelector('.preview-pane .body');
    expect(body?.textContent).toBe('SELECTED SNIPPET');
    expect(container.textContent).not.toContain('Auto-paste off');
  });

  it('renders the fetched body once the store matches the live selection', () => {
    const selected = resultRow('sel', 'SELECTED SNIPPET');
    searchState.results = [selected];
    vi.mocked(currentSelection).mockReturnValue(selected);
    previewState.entryId = 'sel';
    previewState.sensitivity = 'Public';
    previewState.preview = textPreview('sel', 'FETCHED BODY');

    const { container } = render(Palette);
    const body = container.querySelector('.preview-pane .body');
    expect(body?.textContent).toBe('FETCHED BODY');
  });
  // Clearing the whole history is destructive and irreversible, so the chord
  // must land on a confirmation rather than on the backend.
  it('asks for confirmation before clearing the history', async () => {
    settingsState.settings = {
      paletteRowCount: 8,
    } as unknown as NonNullable<typeof settingsState.settings>;

    const { container, findByTestId } = render(Palette);
    const input = container.querySelector('input[type="text"]');
    if (input) await fireEvent.keyDown(input, { key: 'Backspace', metaKey: true, altKey: true });
    await findByTestId('clear-history-confirm');
    expect(clearHistory).not.toHaveBeenCalled();
  });

  it('always asks before clearing the history', async () => {
    settingsState.settings = {
      paletteRowCount: 8,
    } as unknown as NonNullable<typeof settingsState.settings>;

    const { container, queryByTestId } = render(Palette);
    const input = container.querySelector('input[type="text"]');
    if (input) await fireEvent.keyDown(input, { key: 'Backspace', metaKey: true, altKey: true });
    await tick();
    expect(queryByTestId('clear-history-confirm')).toBeTruthy();
    expect(clearHistory).not.toHaveBeenCalled();
  });

  // A plain Cmd+Backspace still deletes the single selected row: the
  // clear-history chord only differs by the extra modifier, and a binding
  // resolver that ignored it would silently escalate a row delete into a
  // history wipe.
  it('keeps the unmodified delete chord on the single-row path', async () => {
    settingsState.settings = {
      paletteRowCount: 8,
    } as unknown as NonNullable<typeof settingsState.settings>;

    const { container, queryByTestId } = render(Palette);
    const input = container.querySelector('input[type="text"]');
    if (input) await fireEvent.keyDown(input, { key: 'Backspace', metaKey: true });
    await tick();
    expect(queryByTestId('clear-history-confirm')).toBeNull();
    expect(deleteSelection).toHaveBeenCalledTimes(1);
    expect(clearHistory).not.toHaveBeenCalled();
  });
  // Home / End jump the list only from an empty query; with text typed they
  // move the search box's caret instead.
  it('lets Home / End move the caret while the query holds text', async () => {
    const { container } = render(Palette);
    const input = container.querySelector<HTMLInputElement>('input[type="text"]');
    expect(input).not.toBeNull();
    input!.value = 'foo';
    await fireEvent.keyDown(input!, { key: 'Home' });
    await fireEvent.keyDown(input!, { key: 'End' });
    expect(selectFirst).not.toHaveBeenCalled();
    expect(selectLast).not.toHaveBeenCalled();
  });

  // On Windows/Linux the delete chord is Ctrl+Backspace, which is also the
  // search box's "delete previous word". While the query holds text the
  // keystroke must edit the query, not delete the selected entry.
  it('lets Ctrl+Backspace edit a non-empty query on Windows instead of deleting', async () => {
    capabilitiesState.capabilities = {
      platform: 'windows',
      autoPaste: { status: 'available' },
    } as PlatformCapabilities;
    const { container } = render(Palette);
    const input = container.querySelector<HTMLInputElement>('input[type="text"]');
    expect(input).not.toBeNull();
    input!.value = 'foo bar';
    const notCancelled = await fireEvent.keyDown(input!, { key: 'Backspace', ctrlKey: true });
    expect(deleteSelection).not.toHaveBeenCalled();
    // The default action stays intact so the input performs the word delete.
    expect(notCancelled).toBe(true);
  });

  it('still deletes on Ctrl+Backspace from an empty query on Windows', async () => {
    capabilitiesState.capabilities = {
      platform: 'windows',
      autoPaste: { status: 'available' },
    } as PlatformCapabilities;
    const { container } = render(Palette);
    const input = container.querySelector<HTMLInputElement>('input[type="text"]');
    expect(input).not.toBeNull();
    input!.value = '';
    await fireEvent.keyDown(input!, { key: 'Backspace', ctrlKey: true });
    expect(deleteSelection).toHaveBeenCalledTimes(1);
  });

  // The tray only emits this after the backend read `confirm_clear_history` as
  // true, so the palette must not re-decide against its own (possibly stale)
  // settings copy — that would skip the confirmation right after Settings
  // turned it back on.
  it('always confirms a tray-requested clear, even with a stale suppressed setting', async () => {
    settingsState.settings = {
      paletteRowCount: 8,
    } as unknown as NonNullable<typeof settingsState.settings>;
    let fireClearRequested: (() => void) | undefined;
    // Match the wire name the tray emits, spelled out here rather than read
    // back from the event map, so the palette must listen on exactly it.
    vi.mocked(subscribe).mockImplementation(((name: string, handler: () => void) => {
      if (name === 'nagori://clear_history_requested') fireClearRequested = handler;
      return () => undefined;
    }) as unknown as typeof subscribe);

    const { findByTestId } = render(Palette);
    expect(fireClearRequested).toBeTruthy();
    fireClearRequested?.();
    await findByTestId('clear-history-confirm');
    expect(clearHistory).not.toHaveBeenCalled();
  });
});
