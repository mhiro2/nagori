import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../lib/tauri', async () => (await import('../test-helpers/moduleMocks')).tauriMock());

vi.mock('../lib/commands', async () => {
  const { commandsMock } = await import('../test-helpers/moduleMocks');
  return commandsMock({
    listPasteOptions: vi.fn(async () => []),
  });
});

import {
  copyEntriesCombined,
  currentPaletteSession,
  copyEntryFromPalette,
  copyEntryInPalette,
  deleteEntries,
  deleteEntry,
  listPasteOptions,
  pasteEntriesCombined,
  pasteEntryFromPalette,
  previewEntriesCombined,
  pasteEntryRepresentationFromPalette,
  pinEntry,
  previewEntry,
  refreshSearchRows,
  searchClipboard,
} from '../lib/commands';
import { messages } from '../lib/i18n/index.svelte';
import { isTauri } from '../lib/tauri';
import type { PasteOption, SearchResponse, SearchResultDto } from '../lib/types';
import { samplePart, sampleSearchResult } from '../test-helpers/fixtures';
import {
  combineState,
  refreshCombinedPreview,
  resetCombinedPreview,
  setCombineSeparator,
  toggleCombineOrder,
} from './combine.svelte';
import {
  endPaletteSession,
  resetPaletteSessionForTest,
  takeReopenMode,
} from './paletteSession.svelte';
import { closePasteFormatPicker, pasteFormatPickerState } from './pasteFormatPicker.svelte';
import {
  clearBulkActionError,
  confirmClickedEntry,
  confirmPasteFormat,
  confirmSelection,
  confirmSelectionWithAlternateFormat,
  copyEntriesByIds,
  copyEntryById,
  copyEntryKeepingPalette,
  copyMultiSelection,
  copySelection,
  deleteEntriesByIds,
  deleteEntryById,
  deleteMultiSelection,
  deleteSelection,
  openPasteFormatPickerFor,
  pasteEntriesByIds,
  pasteEntryById,
  pasteMultiSelection,
  previewSelection,
  togglePinAt,
  togglePinEntry,
  togglePinSelection,
} from './searchActions';
import { clearFilters, setDatePreset, togglePinnedOnly } from './searchFilters.svelte';
import { clearMultiSelect, multiSelectState, toggleMultiSelect } from './searchMultiSelect.svelte';
import { refreshCurrent, resetSearchPagesForTest } from './searchPages.svelte';
import {
  applyResults,
  resetSearchRuntimeForTest,
  runQuery,
  searchState,
} from './searchQuery.svelte';
import { selectNext } from './searchSelection';

const result = (overrides: Partial<SearchResultDto> = {}): SearchResultDto =>
  sampleSearchResult({ id: 'r1', preview: 'hello', score: 1, ...overrides });

beforeEach(() => {
  vi.mocked(isTauri).mockReturnValue(true);
  // Bulk actions always re-run the active query after the IPC settles, so a
  // benign default keeps the post-call refresh from clobbering assertions.
  vi.mocked(searchClipboard).mockResolvedValue({
    results: [],
    totalCandidates: 0,
    searchElapsedMs: 0,
    summaryElapsedMs: 0,
    totalElapsedMs: 0,
  });
  searchState.query = '';
  searchState.appliedQuery = '';
  searchState.results = [result()];
  searchState.selectedIndex = 0;
  searchState.loading = false;
  searchState.errorMessage = undefined;
  searchState.lastElapsedMs = undefined;
  clearMultiSelect();
  combineState.separator = 'newline';
  combineState.reversed = false;
  pasteFormatPickerState.open = false;
  pasteFormatPickerState.targetId = undefined;
  pasteFormatPickerState.options = [];
});

afterEach(() => {
  clearFilters();
});

// Put the palette on a settled `needle` search with the pinned-only chip on,
// so a post-action refresh has to carry both the typed query and the active
// filters to be indistinguishable from the search the user is looking at.
const settleOnFilteredQuery = (): void => {
  searchState.query = 'needle';
  searchState.appliedQuery = 'needle';
  togglePinnedOnly();
};

const listing = (results: SearchResultDto[]) => ({
  results,
  totalCandidates: results.length,
  searchElapsedMs: 0,
  summaryElapsedMs: 0,
  totalElapsedMs: 0,
});

const refreshReturning = (...ids: string[]): void => {
  vi.mocked(searchClipboard).mockResolvedValue({
    results: ids.map((id) => result({ id })),
    totalCandidates: ids.length,
    searchElapsedMs: 0,
    summaryElapsedMs: 0,
    totalElapsedMs: 0,
  });
};

describe('confirmSelection', () => {
  it('pastes the current selection through the palette command (honouring auto-paste)', async () => {
    vi.mocked(pasteEntryFromPalette).mockResolvedValue();
    await confirmSelection();
    expect(pasteEntryFromPalette).toHaveBeenCalledWith('r1', undefined, undefined, 'hash-r1');
  });

  it('records an errorMessage when the paste command rejects', async () => {
    vi.mocked(pasteEntryFromPalette).mockRejectedValue(new Error('clipboard busy'));
    await confirmSelection();
    expect(searchState.errorMessage).toBe('clipboard busy');
  });

  it('reads a row edited since again, so the next try pastes what is on screen', async () => {
    vi.mocked(pasteEntryFromPalette).mockRejectedValueOnce({
      code: 'entries_changed',
      message: 'changed',
      recoverable: true,
    });
    vi.mocked(searchClipboard).mockResolvedValue(
      listing([result({ id: 'r1', contentHash: 'edited' })]),
    );
    await confirmSelection();
    expect(searchState.errorMessage).toBe(messages().palette.combine.changed);

    vi.mocked(pasteEntryFromPalette).mockResolvedValue();
    await confirmSelection();
    expect(pasteEntryFromPalette).toHaveBeenLastCalledWith('r1', undefined, undefined, 'edited');
  });

  it('skips the IPC when there is no selection', async () => {
    searchState.results = [];
    await confirmSelection();
    expect(pasteEntryFromPalette).not.toHaveBeenCalled();
  });

  it('stays quiet when the backend dropped the paste for a dismissed palette', async () => {
    vi.mocked(pasteEntryFromPalette).mockRejectedValue({
      code: 'cancelled',
      message: 'cancelled',
      recoverable: true,
    });
    await confirmSelection();
    expect(searchState.errorMessage).toBeUndefined();
  });
});

describe('confirmClickedEntry', () => {
  afterEach(() => {
    resetSearchRuntimeForTest();
  });

  it('pastes the clicked row even while a newer query is still landing', async () => {
    vi.mocked(pasteEntryFromPalette).mockResolvedValue();
    searchState.results = [result({ id: 'a' }), result({ id: 'b' })];
    searchState.query = 'typed-but-not-searched';
    await confirmClickedEntry('b');
    expect(pasteEntryFromPalette).toHaveBeenCalledWith('b', undefined, undefined, 'hash-b');
    expect(searchClipboard).not.toHaveBeenCalled();
  });

  it('pastes nothing when the clicked row is no longer listed', async () => {
    searchState.results = [result({ id: 'a' })];
    await confirmClickedEntry('gone');
    expect(pasteEntryFromPalette).not.toHaveBeenCalled();
    expect(searchState.errorMessage).toBe(messages().palette.selectionLeftList);
  });
});

describe('selection-based actions during a refresh', () => {
  beforeEach(async () => {
    vi.mocked(pasteEntryFromPalette).mockResolvedValue();
    // The list on screen came from a search for the current query and filters.
    refreshReturning('a', 'b');
    await runQuery('');
    searchState.selectedIndex = 1;
  });

  afterEach(() => {
    resetSearchRuntimeForTest();
    resetSearchPagesForTest();
  });

  it('drops the action when the highlighted entry left the list', async () => {
    refreshReturning('a', 'c');
    const refresh = runQuery('');
    await confirmSelection();
    await refresh;
    expect(pasteEntryFromPalette).not.toHaveBeenCalled();
    expect(searchState.errorMessage).toBe(messages().palette.selectionLeftList);
  });

  it('acts on the highlighted entry when the refresh keeps it', async () => {
    refreshReturning('c', 'a', 'b');
    const refresh = runQuery('');
    await confirmSelection();
    await refresh;
    expect(pasteEntryFromPalette).toHaveBeenCalledWith('b', undefined, undefined, 'hash-b');
  });

  it('targets the new list when a filter changed and its results had not landed', async () => {
    // The filter change re-runs the same query; Enter lands before it does.
    togglePinnedOnly();
    refreshReturning('p1');
    const refresh = runQuery('');
    await confirmSelection();
    await refresh;
    expect(vi.mocked(pasteEntryFromPalette).mock.calls.map(([id]) => id)).toEqual(['p1']);
    expect(searchState.errorMessage).toBeUndefined();
  });

  it('keeps the highlighted entry when a Today filter rolls over at midnight', async () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    try {
      vi.setSystemTime(new Date(2026, 11, 18, 23, 59));
      setDatePreset('today');
      refreshReturning('a', 'b');
      await runQuery('');
      searchState.selectedIndex = 1;
      vi.setSystemTime(new Date(2026, 11, 19, 0, 1));
      // A capture re-runs the same filters; the user acts before it lands.
      refreshReturning('c', 'a', 'b');
      const refresh = runQuery('');
      await confirmSelection();
      await refresh;
      expect(vi.mocked(pasteEntryFromPalette).mock.calls.map(([id]) => id)).toEqual(['b']);
    } finally {
      vi.useRealTimers();
    }
  });

  it('refuses to act on a row that could not be read after a change', async () => {
    refreshReturning('a', 'b');
    await runQuery('x');
    searchState.selectedIndex = 1;
    // Anything may have changed, such as after a deletion from the CLI.
    vi.mocked(refreshSearchRows).mockRejectedValueOnce(new Error('busy'));
    await refreshCurrent();
    vi.mocked(refreshSearchRows).mockRejectedValueOnce(new Error('busy'));
    await confirmSelection();
    expect(pasteEntryFromPalette).not.toHaveBeenCalled();
    expect(searchState.errorMessage).toBeDefined();
    expect(searchState.errorMessage).not.toBe(messages().palette.selectionLeftList);

    // Read again before the next attempt, which finds the entry deleted.
    vi.mocked(refreshSearchRows).mockResolvedValueOnce([]);
    await confirmSelection();
    expect(pasteEntryFromPalette).not.toHaveBeenCalled();
    expect(searchState.errorMessage).toBe(messages().palette.selectionLeftList);
  });

  it('targets the new list when the typed query had not landed yet', async () => {
    searchState.query = 'x';
    refreshReturning('x1');
    await confirmSelection();
    expect(pasteEntryFromPalette).toHaveBeenCalledWith('x1', undefined, undefined, 'hash-x1');
  });
});

const pasteOption = (mime: string, category: PasteOption['category']): PasteOption => ({
  mime,
  category,
});

describe('confirmSelectionWithAlternateFormat', () => {
  it('opens the representation picker when the entry offers more than one format', async () => {
    vi.mocked(listPasteOptions).mockResolvedValue([
      pasteOption('text/html', 'html'),
      pasteOption('text/plain', 'plainText'),
    ]);
    await confirmSelectionWithAlternateFormat();
    expect(pasteFormatPickerState.open).toBe(true);
    expect(pasteFormatPickerState.targetId).toBe('r1');
    expect(pasteFormatPickerState.options).toHaveLength(2);
    // The picker defers the actual paste, so nothing is pasted yet.
    expect(pasteEntryFromPalette).not.toHaveBeenCalled();
  });

  it('explains that there is no other format, without pasting, for a single-format entry', async () => {
    vi.mocked(listPasteOptions).mockResolvedValue([pasteOption('text/plain', 'plainText')]);
    await confirmSelectionWithAlternateFormat();
    expect(pasteFormatPickerState.open).toBe(false);
    expect(pasteEntryFromPalette).not.toHaveBeenCalled();
    expect(pasteEntryRepresentationFromPalette).not.toHaveBeenCalled();
    expect(searchState.errorMessage).toBe(messages().pastePicker.noAlternative);
  });

  it('drops the no-other-format note once the cursor moves to another row', async () => {
    vi.mocked(listPasteOptions).mockResolvedValue([pasteOption('text/plain', 'plainText')]);
    searchState.results = [result({ id: 'r1' }), result({ id: 'r2' })];
    searchState.selectedIndex = 0;
    await confirmSelectionWithAlternateFormat();
    expect(searchState.errorMessage).toBe(messages().pastePicker.noAlternative);
    selectNext();
    expect(searchState.errorMessage).toBeUndefined();
  });

  it('reports a failed listing separately, without pasting', async () => {
    vi.mocked(listPasteOptions).mockRejectedValue(new Error('entry vanished'));
    await confirmSelectionWithAlternateFormat();
    expect(pasteFormatPickerState.open).toBe(false);
    expect(pasteEntryFromPalette).not.toHaveBeenCalled();
    expect(searchState.errorMessage).toBe(messages().pastePicker.optionsFailed);
  });

  it('does not open the picker (nor paste) if the palette hides while options load', async () => {
    // A blur / Escape landing during the query dismisses the picker, bumping
    // the generation; the resolved opener must bail rather than pop a picker
    // onto the now-hidden palette against a stale target.
    vi.mocked(listPasteOptions).mockImplementation(async () => {
      closePasteFormatPicker();
      return [pasteOption('text/html', 'html'), pasteOption('text/plain', 'plainText')];
    });
    await confirmSelectionWithAlternateFormat();
    expect(pasteFormatPickerState.open).toBe(false);
    expect(pasteEntryFromPalette).not.toHaveBeenCalled();
  });
});

describe('confirmPasteFormat', () => {
  beforeEach(() => {
    pasteFormatPickerState.open = true;
    pasteFormatPickerState.targetId = 'r1';
    pasteFormatPickerState.contentHash = 'hash-r1';
    pasteFormatPickerState.options = [{ mime: 'image/png', category: 'image' }];
  });

  it('pastes the explicit Preserve format and closes the picker for "keep original"', async () => {
    vi.mocked(pasteEntryFromPalette).mockResolvedValue();
    await confirmPasteFormat(undefined);
    // "Keep original" changes only the format; the backend applies auto-paste settings.
    expect(pasteEntryFromPalette).toHaveBeenCalledWith('r1', 'preserve', undefined, 'hash-r1');
    expect(pasteEntryRepresentationFromPalette).not.toHaveBeenCalled();
    expect(pasteFormatPickerState.open).toBe(false);
  });

  it('pastes exactly the chosen representation and closes the picker', async () => {
    vi.mocked(pasteEntryRepresentationFromPalette).mockResolvedValue();
    await confirmPasteFormat({ mime: 'image/png', category: 'image' });
    expect(pasteEntryRepresentationFromPalette).toHaveBeenCalledWith(
      'r1',
      'image/png',
      undefined,
      'hash-r1',
    );
    expect(pasteFormatPickerState.open).toBe(false);
  });

  it('surfaces a paste failure as an errorMessage', async () => {
    vi.mocked(pasteEntryRepresentationFromPalette).mockRejectedValue(new Error('cannot publish'));
    await confirmPasteFormat({ mime: 'image/png', category: 'image' });
    expect(searchState.errorMessage).toBe('cannot publish');
  });
});

describe('copySelection', () => {
  it('copies the selected entry', async () => {
    searchState.results = [result({ id: 'a' }), result({ id: 'b' })];
    searchState.selectedIndex = 1;
    vi.mocked(copyEntryFromPalette).mockResolvedValue();
    await copySelection();
    expect(copyEntryFromPalette).toHaveBeenCalledWith('b', undefined, 'hash-b');
    expect(searchState.errorMessage).toBeUndefined();
  });

  it('routes through copy_entry_from_palette and surfaces failures', async () => {
    vi.mocked(copyEntryFromPalette).mockRejectedValue(new Error('copy failed'));
    await copySelection();
    expect(searchState.errorMessage).toBe('copy failed');
  });

  it('stays quiet when the backend dropped the copy for a dismissed palette', async () => {
    vi.mocked(copyEntryFromPalette).mockRejectedValue({
      code: 'cancelled',
      message: 'cancelled',
      recoverable: true,
    });
    await copySelection();
    expect(searchState.errorMessage).toBeUndefined();
  });
});

describe('togglePinSelection', () => {
  it('flips the pinned flag on the backend and refreshes the query', async () => {
    settleOnFilteredQuery();
    vi.mocked(pinEntry).mockResolvedValue();
    refreshReturning('r1', 'r2');
    await togglePinSelection();
    expect(pinEntry).toHaveBeenCalledWith('r1', true);
    // The refresh re-runs the visible search: same query, same filters.
    expect(searchClipboard).toHaveBeenCalledTimes(1);
    expect(searchClipboard).toHaveBeenCalledWith({
      query: 'needle',
      mode: 'Auto',
      limit: 50,
      filters: { pinnedOnly: true },
      requestId: expect.any(Number),
    });
    expect(searchState.results.map((r) => r.id)).toEqual(['r1', 'r2']);
  });

  it('unpins an already pinned selection', async () => {
    searchState.results = [result({ pinned: true })];
    vi.mocked(pinEntry).mockResolvedValue();
    await togglePinSelection();
    expect(pinEntry).toHaveBeenCalledWith('r1', false);
  });

  it('records the error and skips refresh when pinEntry rejects', async () => {
    vi.mocked(pinEntry).mockRejectedValue(new Error('pin denied'));
    await togglePinSelection();
    expect(searchState.errorMessage).toBe('pin denied');
    expect(searchClipboard).not.toHaveBeenCalled();
  });

  it('keeps the selection on the toggled entry after the refresh re-sorts', async () => {
    // 'b' is selected; pinning floats it to the top of the recent listing.
    // Without re-anchoring, the cursor would be stranded on whatever now sits
    // where 'b' was — here it must follow 'b'.
    refreshReturning('a', 'b');
    await runQuery('');
    searchState.results = [result({ id: 'a' }), result({ id: 'b' })];
    searchState.selectedIndex = 1;
    vi.mocked(pinEntry).mockResolvedValue();
    vi.mocked(searchClipboard).mockResolvedValue({
      results: [result({ id: 'b', pinned: true }), result({ id: 'a' })],
      totalCandidates: 2,
      searchElapsedMs: 0,
      summaryElapsedMs: 0,
      totalElapsedMs: 0,
    });
    await togglePinSelection();
    expect(pinEntry).toHaveBeenCalledWith('b', true);
    expect(searchState.selectedIndex).toBe(0);
    expect(searchState.results[searchState.selectedIndex]?.id).toBe('b');
  });
});

describe('togglePinAt', () => {
  it('flips the pinned flag on the row at the given index, not the selection', async () => {
    // Selection sits on index 0; togglePinAt targets a different row so the
    // per-row pin button can act independently of the keyboard cursor.
    searchState.results = [result({ id: 'a' }), result({ id: 'b', pinned: true })];
    searchState.selectedIndex = 0;
    vi.mocked(pinEntry).mockResolvedValue();
    await togglePinAt(1);
    expect(pinEntry).toHaveBeenCalledWith('b', false);
  });

  it('leaves the keyboard selection on its own entry', async () => {
    // Unpinning 'b' re-sorts it below 'c'; the cursor stays on 'a' instead of
    // following the toggled row or snapping back to the top.
    searchState.results = [
      result({ id: 'b', pinned: true }),
      result({ id: 'a' }),
      result({ id: 'c' }),
    ];
    searchState.selectedIndex = 1;
    vi.mocked(pinEntry).mockResolvedValue();
    vi.mocked(searchClipboard).mockResolvedValue({
      results: [result({ id: 'a' }), result({ id: 'b' }), result({ id: 'c' })],
      totalCandidates: 3,
      searchElapsedMs: 0,
      summaryElapsedMs: 0,
      totalElapsedMs: 0,
    });
    await togglePinAt(0);
    expect(searchState.results[searchState.selectedIndex]?.id).toBe('a');
  });

  it('does nothing when the index is out of range', async () => {
    searchState.results = [result({ id: 'a' })];
    await togglePinAt(5);
    expect(pinEntry).not.toHaveBeenCalled();
  });
});

describe('deleteSelection', () => {
  it('drops the entry on the backend and refreshes', async () => {
    togglePinnedOnly();
    refreshReturning('r1', 'r2');
    await runQuery('needle');
    vi.mocked(searchClipboard).mockClear();
    vi.mocked(deleteEntry).mockResolvedValue();
    vi.mocked(refreshSearchRows).mockResolvedValueOnce([]);
    await deleteSelection();
    expect(deleteEntry).toHaveBeenCalledWith('r1');
    // The search keeps its order: only the deleted row is looked up again,
    // under the query and filters it was listed for.
    expect(searchClipboard).not.toHaveBeenCalled();
    expect(refreshSearchRows).toHaveBeenCalledExactlyOnceWith(
      expect.objectContaining({ query: 'needle', filters: { pinnedOnly: true } }),
      ['r1'],
    );
    // The deleted row is gone from the list the palette shows.
    expect(searchState.results.map((r) => r.id)).toEqual(['r2']);
  });

  it('surfaces a delete failure without refreshing', async () => {
    vi.mocked(deleteEntry).mockRejectedValue(new Error('locked'));
    await deleteSelection();
    expect(searchState.errorMessage).toBe('locked');
    expect(searchClipboard).not.toHaveBeenCalled();
    expect(searchState.results.map((r) => r.id)).toEqual(['r1']);
  });
});

describe('previewSelection', () => {
  it('invokes preview_entry for a Public selection', async () => {
    vi.mocked(previewEntry).mockResolvedValue();
    await previewSelection();
    expect(previewEntry).toHaveBeenCalledWith('r1');
  });

  it('suppresses the IPC for non-Public sensitivity', async () => {
    // The backend would reject anyway, but mirroring the gate in the UI
    // avoids a round-trip plus the temp-file materialisation cost.
    searchState.results = [result({ sensitivity: 'Private' })];
    await previewSelection();
    expect(previewEntry).not.toHaveBeenCalled();
  });

  it('records the error if the backend rejects', async () => {
    vi.mocked(previewEntry).mockRejectedValue(new Error('qlmanage missing'));
    await previewSelection();
    expect(searchState.errorMessage).toBe('qlmanage missing');
  });
});

describe('multi-select bulk actions', () => {
  it('orders ids by visible position before calling copy_entries_combined', async () => {
    searchState.results = [result({ id: 'a' }), result({ id: 'b' }), result({ id: 'c' })];
    // Toggle in reverse order to make sure ordering reflects the list,
    // not the user's selection order.
    toggleMultiSelect('c');
    toggleMultiSelect('a');
    vi.mocked(copyEntriesCombined).mockResolvedValue();
    await copyMultiSelection();
    expect(copyEntriesCombined).toHaveBeenCalledWith(
      [samplePart('a'), samplePart('c')],
      'newline',
      undefined,
    );
  });

  it('joins in the chosen order with the chosen separator', async () => {
    searchState.results = [result({ id: 'a' }), result({ id: 'b' }), result({ id: 'c' })];
    toggleMultiSelect('a');
    toggleMultiSelect('c');
    toggleCombineOrder();
    setCombineSeparator('blank_line');
    vi.mocked(copyEntriesCombined).mockResolvedValue();
    await copyMultiSelection();
    expect(copyEntriesCombined).toHaveBeenCalledWith(
      [samplePart('c'), samplePart('a')],
      'blank_line',
      undefined,
    );
  });

  it('drops a combined paste whose selection changed while it waited', async () => {
    searchState.results = [result({ id: 'a' }), result({ id: 'b' }), result({ id: 'c' })];
    searchState.query = 'pending';
    toggleMultiSelect('a');
    toggleMultiSelect('b');
    vi.mocked(searchClipboard).mockImplementation(async () => {
      // The user ticks another row while the search settles.
      toggleMultiSelect('c');
      return {
        results: [result({ id: 'a' }), result({ id: 'b' }), result({ id: 'c' })],
        totalCandidates: 3,
        searchElapsedMs: 0,
        summaryElapsedMs: 0,
        totalElapsedMs: 0,
      };
    });
    await pasteMultiSelection();
    expect(pasteEntriesCombined).not.toHaveBeenCalled();
    expect(searchState.errorMessage).toBe(messages().palette.selectionChanged);
    resetSearchRuntimeForTest();
  });

  it('pastes the selection joined, then drops the selection', async () => {
    searchState.results = [result({ id: 'a' }), result({ id: 'b' })];
    toggleMultiSelect('b');
    toggleMultiSelect('a');
    vi.mocked(pasteEntriesCombined).mockResolvedValue();
    await pasteMultiSelection();
    expect(pasteEntriesCombined).toHaveBeenCalledWith(
      [samplePart('a'), samplePart('b')],
      'newline',
      undefined,
    );
    expect(multiSelectState.selected.size).toBe(0);
  });

  it('pastes what was confirmed even if the list changes before the call goes out', async () => {
    const session = Promise.withResolvers<number | null>();
    vi.mocked(currentPaletteSession).mockReturnValueOnce(session.promise);
    takeReopenMode();
    searchState.results = [result({ id: 'a' }), result({ id: 'b' })];
    toggleMultiSelect('a');
    toggleMultiSelect('b');
    vi.mocked(pasteEntriesCombined).mockResolvedValue();
    const running = pasteMultiSelection();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(pasteEntriesCombined).not.toHaveBeenCalled();
    searchState.results = [result({ id: 'a' }), result({ id: 'b', contentHash: 'edited' })];
    setCombineSeparator('blank_line');
    session.resolve(null);
    await running;
    expect(pasteEntriesCombined).toHaveBeenCalledWith(
      [samplePart('a'), samplePart('b')],
      'newline',
      undefined,
    );
  });

  it('stops every press made before the user was told of a change', async () => {
    applyResults([result({ id: 'a' }), result({ id: 'b' })], '');
    toggleMultiSelect('a');
    toggleMultiSelect('b');
    applyResults([result({ id: 'a' }), result({ id: 'b', contentHash: 'edited' })], '');
    await Promise.all([pasteMultiSelection(), pasteMultiSelection()]);
    expect(pasteEntriesCombined).not.toHaveBeenCalled();
    expect(searchState.errorMessage).toBe(messages().palette.combine.changed);
  });

  it('refuses to join a selection with nothing joinable, in the user language', async () => {
    searchState.results = [
      result({ id: 'img', kind: 'image' }),
      result({ id: 'files', kind: 'fileList' }),
    ];
    toggleMultiSelect('img');
    toggleMultiSelect('files');
    await pasteMultiSelection();
    await copyMultiSelection();
    expect(pasteEntriesCombined).not.toHaveBeenCalled();
    expect(copyEntriesCombined).not.toHaveBeenCalled();
    expect(searchState.errorMessage).toBe(messages().palette.combine.blocked.nothing);
    // The selection stays for a bulk delete or a change of mind.
    expect(multiSelectState.selected.size).toBe(2);
    // Leaving the selection takes the message down with it.
    clearMultiSelect();
    clearBulkActionError();
    expect(searchState.errorMessage).toBeUndefined();
  });

  it('refuses a join the preview says is too large', async () => {
    searchState.results = [result({ id: 'a' }), result({ id: 'b' })];
    toggleMultiSelect('a');
    toggleMultiSelect('b');
    vi.mocked(previewEntriesCombined).mockResolvedValue({
      text: 'x',
      truncated: true,
      included: 2,
      overLimit: true,
    });
    await refreshCombinedPreview([result({ id: 'a' }), result({ id: 'b' })]);
    await pasteMultiSelection();
    expect(pasteEntriesCombined).not.toHaveBeenCalled();
    expect(searchState.errorMessage).toBe(messages().palette.combine.blocked.tooLarge);
    resetCombinedPreview();
  });

  it('leaves rows a join never takes out of what it asks for', async () => {
    searchState.results = [
      result({ id: 'a' }),
      result({ id: 'img', kind: 'image' }),
      result({ id: 'secret', sensitivity: 'Secret' }),
      result({ id: 'b' }),
    ];
    for (const id of ['a', 'img', 'secret', 'b']) toggleMultiSelect(id);
    vi.mocked(pasteEntriesCombined).mockResolvedValue();
    await pasteMultiSelection();
    expect(pasteEntriesCombined).toHaveBeenCalledWith(
      [samplePart('a'), samplePart('b')],
      'newline',
      undefined,
    );
  });

  describe.each([
    ['copy', copyMultiSelection, copyEntriesCombined],
    ['paste', pasteMultiSelection, pasteEntriesCombined],
  ] as const)(
    'a combined %s of entries that changed since they were selected',
    (_, run, command) => {
      it.each([
        ['was deleted', [result({ id: 'a' })]],
        ['was masked', [result({ id: 'a' }), result({ id: 'b', sensitivity: 'Secret' })]],
        ['was edited', [result({ id: 'a' }), result({ id: 'b', contentHash: 'edited' })]],
      ])('stops once when an entry %s, then runs on what is shown', async (_change, after) => {
        vi.mocked(command).mockResolvedValue();
        applyResults([result({ id: 'a' }), result({ id: 'b' })], '');
        toggleMultiSelect('a');
        toggleMultiSelect('b');
        applyResults(after, '');

        await run();
        expect(command).not.toHaveBeenCalled();
        expect(searchState.errorMessage).toBe(messages().palette.combine.changed);
        expect(multiSelectState.selected.has('a')).toBe(true);

        await run();
        expect(command).toHaveBeenCalledTimes(1);
      });

      it('runs when only an entry it leaves out went away', async () => {
        vi.mocked(command).mockResolvedValue();
        applyResults([result({ id: 'a' }), result({ id: 'img', kind: 'image' })], '');
        toggleMultiSelect('a');
        toggleMultiSelect('img');
        applyResults([result({ id: 'a' })], '');
        await run();
        expect(command).toHaveBeenCalledTimes(1);
      });

      it('says so when every selected entry is gone', async () => {
        applyResults([result({ id: 'a' }), result({ id: 'other' })], '');
        toggleMultiSelect('a');
        applyResults([result({ id: 'other' })], '');
        await run();
        expect(command).not.toHaveBeenCalled();
        expect(searchState.errorMessage).toBe(messages().palette.combine.changed);
      });

      it('goes ahead with rows picked after every selected entry was gone', async () => {
        applyResults([result({ id: 'a' }), result({ id: 'b' })], '');
        toggleMultiSelect('a');
        applyResults([result({ id: 'b' })], '');
        toggleMultiSelect('b');
        vi.mocked(command).mockResolvedValue();
        await run();
        expect(command).toHaveBeenCalledOnce();
      });

      it('stops once when the daemon finds the change first', async () => {
        applyResults([result({ id: 'a' }), result({ id: 'b' })], '');
        toggleMultiSelect('a');
        toggleMultiSelect('b');
        vi.mocked(command).mockRejectedValueOnce({
          code: 'entries_changed',
          message: 'changed',
          recoverable: true,
        });
        vi.mocked(searchClipboard).mockResolvedValue(
          listing([result({ id: 'a' }), result({ id: 'b', contentHash: 'edited' })]),
        );
        await run();
        expect(searchState.errorMessage).toBe(messages().palette.combine.changed);
        expect(multiSelectState.selected.size).toBe(2);

        vi.mocked(command).mockResolvedValue();
        await run();
        expect(command).toHaveBeenLastCalledWith(
          [samplePart('a'), { id: 'b', contentHash: 'edited' }],
          'newline',
          undefined,
        );
      });
    },
  );

  it('still tells of a change found after a copy failed for another reason', async () => {
    applyResults([result({ id: 'a' }), result({ id: 'b' })], '');
    toggleMultiSelect('a');
    toggleMultiSelect('b');
    vi.mocked(copyEntriesCombined).mockRejectedValueOnce(new Error('clipboard busy'));
    vi.mocked(searchClipboard).mockResolvedValue(listing([result({ id: 'a' })]));
    await copyMultiSelection();
    vi.mocked(copyEntriesCombined).mockClear();
    await copyMultiSelection();
    expect(copyEntriesCombined).not.toHaveBeenCalled();
    expect(searchState.errorMessage).toBe(messages().palette.combine.changed);
  });

  it('does not take filtering a selected entry out, or deleting it, for a change', async () => {
    applyResults([result({ id: 'a' }), result({ id: 'b' }), result({ id: 'c' })], '');
    for (const id of ['a', 'b', 'c']) toggleMultiSelect(id);
    applyResults([result({ id: 'a' }), result({ id: 'b' })], 'typed', false, true);
    expect(multiSelectState.changed).toBe(false);

    vi.mocked(deleteEntry).mockResolvedValue();
    vi.mocked(searchClipboard).mockResolvedValue(listing([result({ id: 'a' })]));
    await deleteEntryById('b');
    expect([...multiSelectState.selected]).toEqual(['a']);
    expect(multiSelectState.changed).toBe(false);
  });

  it('keeps a new showing’s selection when an earlier combined paste succeeds late', async () => {
    searchState.results = [result({ id: 'a' }), result({ id: 'b' })];
    toggleMultiSelect('a');
    toggleMultiSelect('b');
    const paste = Promise.withResolvers<undefined>();
    vi.mocked(pasteEntriesCombined).mockReturnValue(paste.promise);
    const running = pasteMultiSelection();
    await vi.waitFor(() => expect(pasteEntriesCombined).toHaveBeenCalled());
    // Shown again, and the user selects anew before the paste reports back.
    takeReopenMode();
    clearMultiSelect();
    toggleMultiSelect('b');
    paste.resolve(undefined);
    await running;
    expect([...multiSelectState.selected]).toEqual(['b']);
  });

  it('keeps the selection and shows the error when the combined paste fails', async () => {
    searchState.results = [result({ id: 'a' }), result({ id: 'b' })];
    toggleMultiSelect('a');
    toggleMultiSelect('b');
    vi.mocked(pasteEntriesCombined).mockRejectedValue(new Error('too large'));
    await pasteMultiSelection();
    expect(searchState.errorMessage).toBe('too large');
    expect(multiSelectState.selected.size).toBe(2);
  });

  it('never reaches a selected entry that is no longer listed', async () => {
    searchState.results = [result({ id: 'a' }), result({ id: 'gone' })];
    toggleMultiSelect('a');
    toggleMultiSelect('gone');
    // The entry left the list without a reconcile (e.g. the set was set up
    // from a stale row); the bulk delete must still only touch listed rows.
    searchState.results = [result({ id: 'a' })];
    vi.mocked(deleteEntries).mockResolvedValue(1);
    await deleteMultiSelection();
    expect(deleteEntries).toHaveBeenCalledWith(['a']);
  });

  it('clears the multi-select set after a successful bulk copy', async () => {
    searchState.results = [result({ id: 'a' }), result({ id: 'b' })];
    toggleMultiSelect('a');
    toggleMultiSelect('b');
    vi.mocked(copyEntriesCombined).mockResolvedValue();
    await copyMultiSelection();
    expect(multiSelectState.selected.size).toBe(0);
  });

  it('keeps the selection intact when a bulk copy fails', async () => {
    const visible = result({ id: 'a' });
    searchState.results = [visible];
    toggleMultiSelect('a');
    vi.mocked(copyEntriesCombined).mockRejectedValue(new Error('clipboard busy'));
    // The post-call refresh re-runs the active query; return the same row so
    // reconcileMultiSelect doesn't prune the still-visible selection.
    vi.mocked(searchClipboard).mockResolvedValue({
      results: [visible],
      totalCandidates: 1,
      searchElapsedMs: 0,
      summaryElapsedMs: 0,
      totalElapsedMs: 0,
    });
    await copyMultiSelection();
    expect(searchState.errorMessage).toBe('clipboard busy');
    expect(multiSelectState.selected.has('a')).toBe(true);
  });

  it('stays quiet when a bulk copy is dropped because the palette was dismissed', async () => {
    searchState.results = [result({ id: 'a' })];
    toggleMultiSelect('a');
    vi.mocked(copyEntriesCombined).mockRejectedValue({
      code: 'cancelled',
      message: 'cancelled',
      recoverable: true,
    });
    await copyMultiSelection();
    expect(searchState.errorMessage).toBeUndefined();
    // No refresh against the dismissed palette either.
    expect(searchClipboard).not.toHaveBeenCalled();
    expect(multiSelectState.selected.has('a')).toBe(true);
  });

  it('routes deletion through delete_entries and clears the slot', async () => {
    searchState.results = [result({ id: 'a' }), result({ id: 'b' })];
    toggleMultiSelect('a');
    toggleMultiSelect('b');
    vi.mocked(deleteEntries).mockResolvedValue(2);
    await deleteMultiSelection();
    expect(deleteEntries).toHaveBeenCalledWith(['a', 'b']);
    expect(multiSelectState.selected.size).toBe(0);
  });

  it('skips IPC and does nothing when the multi-select set is empty', async () => {
    await copyMultiSelection();
    await deleteMultiSelection();
    expect(copyEntriesCombined).not.toHaveBeenCalled();
    expect(deleteEntries).not.toHaveBeenCalled();
  });

  it('does not resurrect an action error after the refresh itself fails', async () => {
    searchState.results = [result({ id: 'a' })];
    toggleMultiSelect('a');
    vi.mocked(copyEntriesCombined).mockRejectedValue(new Error('clipboard busy'));
    // The refresh fails too — that's the more important error to surface.
    vi.mocked(searchClipboard).mockRejectedValue(new Error('disk gone'));
    await copyMultiSelection();
    expect(searchState.errorMessage).toBe('disk gone');
  });

  it('does not resurrect an action error if the user moved on to a new query', async () => {
    searchState.results = [result({ id: 'a' })];
    toggleMultiSelect('a');
    // Simulate a newer query landing during the refresh by mutating the
    // active query before the post-action refresh checks it. The refresh
    // itself succeeds quietly, so without the queryBeforeAction guard
    // we'd resurrect 'clipboard busy' on top of the user's new query.
    vi.mocked(copyEntriesCombined).mockRejectedValue(new Error('clipboard busy'));
    vi.mocked(searchClipboard).mockImplementation(async () => {
      searchState.query = 'something else';
      return {
        results: [],
        totalCandidates: 0,
        searchElapsedMs: 0,
        summaryElapsedMs: 0,
        totalElapsedMs: 0,
      };
    });
    await copyMultiSelection();
    expect(searchState.errorMessage).toBeUndefined();
  });

  it('does not resurrect an action error if the user typed during the bulk IPC', async () => {
    searchState.results = [result({ id: 'a' })];
    toggleMultiSelect('a');
    // The user types a new query while the bulk IPC is still in flight.
    // The snapshot of the original query has to be taken BEFORE the
    // await — otherwise the post-refresh comparison would see the new
    // query as the "before" baseline and falsely restore the stale error.
    vi.mocked(copyEntriesCombined).mockImplementation(async () => {
      searchState.query = 'something else';
      throw new Error('clipboard busy');
    });
    await copyMultiSelection();
    expect(searchState.errorMessage).toBeUndefined();
  });
});

describe('copyEntryKeepingPalette', () => {
  it('copies in place, leaving the palette session open', async () => {
    vi.mocked(copyEntryInPalette).mockResolvedValue();
    await expect(copyEntryKeepingPalette('r1')).resolves.toBe(true);
    expect(copyEntryInPalette).toHaveBeenCalledWith('r1', undefined, 'hash-r1');
    expect(copyEntryFromPalette).not.toHaveBeenCalled();
  });

  it('stays quiet when the palette closed before the copy landed', async () => {
    vi.mocked(copyEntryInPalette).mockRejectedValue({ code: 'cancelled', message: 'cancelled' });
    await expect(copyEntryKeepingPalette('r1')).resolves.toBe(false);
    expect(searchState.errorMessage).toBeUndefined();
  });

  it('reports a failed copy in the status bar until a copy lands', async () => {
    vi.mocked(copyEntryInPalette).mockRejectedValueOnce(new Error('clipboard busy'));
    await expect(copyEntryKeepingPalette('r1')).resolves.toBe(false);
    expect(searchState.errorMessage).toContain('clipboard busy');
    vi.mocked(copyEntryInPalette).mockResolvedValueOnce();
    await expect(copyEntryKeepingPalette('r1')).resolves.toBe(true);
    expect(searchState.errorMessage).toBeUndefined();
  });
});

describe('explicit-target context-menu wrappers', () => {
  it('copyEntryById copies the given id, ignoring the live selection', async () => {
    // The selection points at a different row; the wrapper must still copy 'r1'
    // because the right-click captured that id when the menu opened.
    searchState.results = [result({ id: 'other' })];
    searchState.selectedIndex = 0;
    await copyEntryById('r1');
    expect(copyEntryFromPalette).toHaveBeenCalledWith('r1', undefined, undefined);
  });

  it('pasteEntryById pastes the given id honouring auto-paste (no forced synthesis)', async () => {
    vi.mocked(pasteEntryFromPalette).mockResolvedValue();
    await pasteEntryById('r1');
    expect(pasteEntryFromPalette).toHaveBeenCalledWith('r1', undefined, undefined, 'hash-r1');
  });

  it('openPasteFormatPickerFor opens the picker against the given id', async () => {
    vi.mocked(listPasteOptions).mockResolvedValue([
      pasteOption('text/html', 'html'),
      pasteOption('text/plain', 'plainText'),
    ]);
    await openPasteFormatPickerFor('r1');
    expect(pasteFormatPickerState.open).toBe(true);
    expect(pasteFormatPickerState.targetId).toBe('r1');
    expect(pasteFormatPickerState.contentHash).toBe('hash-r1');
    expect(pasteFormatPickerState.options).toHaveLength(2);
  });

  it('openPasteFormatPickerFor never pastes another format for a single-format entry', async () => {
    // An image carries a single pasteable format: pasting it as plain text
    // would fail. The menu path leaves a note and pastes nothing.
    vi.mocked(listPasteOptions).mockResolvedValue([pasteOption('image/png', 'image')]);
    await openPasteFormatPickerFor('r1');
    expect(pasteFormatPickerState.open).toBe(false);
    expect(pasteEntryFromPalette).not.toHaveBeenCalled();
    expect(searchState.errorMessage).toBe(messages().pastePicker.noAlternative);
  });

  it('openPasteFormatPickerFor reports a failed listing instead of opening an empty picker', async () => {
    vi.mocked(listPasteOptions).mockRejectedValue(new Error('entry vanished'));
    await openPasteFormatPickerFor('r1');
    expect(pasteFormatPickerState.open).toBe(false);
    expect(pasteEntryFromPalette).not.toHaveBeenCalled();
    expect(searchState.errorMessage).toBe(messages().pastePicker.optionsFailed);
  });

  it('deleteEntryById deletes the given id', async () => {
    vi.mocked(deleteEntry).mockResolvedValue();
    await deleteEntryById('r1');
    expect(deleteEntry).toHaveBeenCalledWith('r1');
  });

  it('deleteEntryById records an errorMessage when the delete rejects', async () => {
    vi.mocked(deleteEntry).mockRejectedValue(new Error('locked'));
    await deleteEntryById('r1');
    expect(searchState.errorMessage).toBe('locked');
  });

  it('togglePinEntry flips the pin from the captured pinned state', async () => {
    vi.mocked(pinEntry).mockResolvedValue();
    await togglePinEntry({ id: 'r1', pinned: false });
    expect(pinEntry).toHaveBeenCalledWith('r1', true);
  });

  it('copyEntriesByIds joins exactly the given ids, ignoring the live multi-selection', async () => {
    // A different row is multi-selected; the bulk-by-id wrapper must act on the
    // ids it was passed (captured when the menu opened), not on multiSelectState
    // — which a background refresh could have reconciled to a smaller set.
    searchState.results = [
      result({ id: 'x' }),
      result({ id: 'y' }),
      result({ id: 'a' }),
      result({ id: 'b' }),
    ];
    toggleMultiSelect('x');
    vi.mocked(copyEntriesCombined).mockResolvedValue();
    await copyEntriesByIds(['a', 'b']);
    expect(copyEntriesCombined).toHaveBeenCalledWith(
      [samplePart('a'), samplePart('b')],
      'newline',
      undefined,
    );
  });

  it('pasteEntriesByIds pastes exactly the given ids joined', async () => {
    searchState.results = [result({ id: 'a' }), result({ id: 'b' })];
    vi.mocked(pasteEntriesCombined).mockResolvedValue();
    await pasteEntriesByIds(['a', 'b']);
    expect(pasteEntriesCombined).toHaveBeenCalledWith(
      [samplePart('a'), samplePart('b')],
      'newline',
      undefined,
    );
  });

  it('deleteEntriesByIds bulk-deletes the given ids and clears the multi-selection', async () => {
    searchState.results = [result({ id: 'a' }), result({ id: 'b' })];
    toggleMultiSelect('a');
    vi.mocked(deleteEntries).mockResolvedValue(2);
    await deleteEntriesByIds(['a', 'b']);
    expect(deleteEntries).toHaveBeenCalledWith(['a', 'b']);
    expect(multiSelectState.selected.size).toBe(0);
  });

  it.each([
    ['paste', () => pasteEntriesByIds(['a', 'gone'])],
    ['copy', () => copyEntriesByIds(['a', 'gone'])],
    ['delete', () => deleteEntriesByIds(['a', 'gone'])],
  ])('drops a %s whose menu targets changed since the menu opened', async (_name, run) => {
    searchState.results = [result({ id: 'a' })];
    await run();
    expect(pasteEntriesCombined).not.toHaveBeenCalled();
    expect(copyEntriesCombined).not.toHaveBeenCalled();
    expect(deleteEntries).not.toHaveBeenCalled();
    expect(searchState.errorMessage).toBe(messages().palette.selectionChanged);
  });

  it('a bulk-by-id action is a no-op for an empty id list', async () => {
    await copyEntriesByIds([]);
    expect(copyEntriesCombined).not.toHaveBeenCalled();
  });
});

describe('dismissing the palette while an action waits on its search', () => {
  // Hold the search an action settles before reading the selection, so the
  // test can dismiss the palette (Escape / blur / the close action all end the
  // session) while the action is still waiting on it.
  const held: { resolve?: (response: SearchResponse) => void } = {};

  const holdSearch = (): void => {
    vi.mocked(searchClipboard).mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          held.resolve = resolve;
        }),
    );
  };

  const settleSearch = (): void => {
    held.resolve?.({
      results: [result()],
      totalCandidates: 1,
      searchElapsedMs: 0,
      summaryElapsedMs: 0,
      totalElapsedMs: 0,
    });
  };

  beforeEach(() => {
    resetSearchRuntimeForTest();
    resetPaletteSessionForTest();
    // The typed query has not been searched yet, so every action below has to
    // wait for its search before it can act.
    searchState.query = 'needle';
    holdSearch();
  });

  const cases: [string, () => Promise<void>, () => unknown][] = [
    ['paste', () => confirmSelection(), () => pasteEntryFromPalette],
    ['alternate-format paste', () => confirmSelectionWithAlternateFormat(), () => listPasteOptions],
    ['copy', () => copySelection(), () => copyEntryFromPalette],
    ['pin', () => togglePinSelection(), () => pinEntry],
    ['delete', () => deleteSelection(), () => deleteEntry],
  ];

  it.each(cases)('drops the %s once the palette is dismissed', async (_name, run, command) => {
    const pending = run();
    endPaletteSession();
    settleSearch();
    await pending;
    expect(command()).not.toHaveBeenCalled();
  });

  it.each(cases)('still runs the %s while the palette stays up', async (_name, run, command) => {
    const pending = run();
    settleSearch();
    await pending;
    expect(command()).toHaveBeenCalledTimes(1);
  });

  it('drops a bulk action once the palette is dismissed', async () => {
    toggleMultiSelect('r1');
    const pending = deleteMultiSelection();
    endPaletteSession();
    settleSearch();
    await pending;
    expect(deleteEntries).not.toHaveBeenCalled();
    expect(multiSelectState.selected.has('r1')).toBe(true);
  });

  it('does not open the picker for a closed palette while options load', async () => {
    // The close action ends the session without dismissing the picker, so the
    // session alone has to stop the stale opener.
    vi.mocked(listPasteOptions).mockImplementation(async () => {
      endPaletteSession();
      return [pasteOption('text/html', 'html'), pasteOption('text/plain', 'plainText')];
    });
    const pending = confirmSelectionWithAlternateFormat();
    settleSearch();
    await pending;
    expect(listPasteOptions).toHaveBeenCalledWith('r1');
    expect(pasteEntryFromPalette).not.toHaveBeenCalled();
    expect(pasteFormatPickerState.open).toBe(false);
    expect(searchState.errorMessage).toBeUndefined();
  });

  it('lets only the latest format request open the picker', async () => {
    // A's listing is slow; the user moves to B and asks again. B answers
    // first and opens its picker; A's late answer must not retarget it.
    let resolveA!: (options: PasteOption[]) => void;
    vi.mocked(listPasteOptions)
      .mockImplementationOnce(
        () =>
          new Promise<PasteOption[]>((resolve) => {
            resolveA = resolve;
          }),
      )
      .mockResolvedValueOnce([
        pasteOption('text/html', 'html'),
        pasteOption('text/plain', 'plainText'),
      ]);
    const first = openPasteFormatPickerFor('a');
    await openPasteFormatPickerFor('b');
    expect(pasteFormatPickerState.targetId).toBe('b');
    resolveA([pasteOption('image/png', 'image'), pasteOption('text/plain', 'plainText')]);
    await first;
    expect(pasteFormatPickerState.targetId).toBe('b');
    expect(pasteFormatPickerState.options.map((o) => o.mime)).toEqual(['text/html', 'text/plain']);
  });

  it('does not open the context-menu picker if the palette closes while options load', async () => {
    vi.mocked(listPasteOptions).mockImplementation(async () => {
      endPaletteSession();
      return [pasteOption('text/html', 'html'), pasteOption('text/plain', 'plainText')];
    });
    await openPasteFormatPickerFor('r1');
    expect(pasteFormatPickerState.open).toBe(false);
  });
});
