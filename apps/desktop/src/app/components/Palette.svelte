<script lang="ts">
  import { onMount, tick, untrack } from 'svelte';

  import {
    alignPaletteToPointer,
    dragPalette,
    palettePlacedAtPointer,
    closePalette,
    fitPaletteHeight,
    fitPaletteWidth,
    openSettingsWindow,
  } from '../lib/commands';
  import { createFloatingPreview, intentRow } from '../lib/floatingPreview.svelte';
  import { messages } from '../lib/i18n/index.svelte';
  import {
    formatBinding,
    isCopyTextChord,
    isImeComposing,
    isPrimaryModifierHeld,
    resolveAction,
    targetHoldsText,
    yieldsToControlActivation,
    yieldsToTextField,
  } from '../lib/keybindings';
  import { ROW_HEIGHT_PX } from '../lib/listWindow';
  import { pointerAtRest } from '../lib/pointerMotion';
  import { COMPACT_LIST_WIDTH, NO_INSETS, STAGE_INSETS } from '../lib/previewPlacement';
  import { combinedSizing, sizingFor } from '../lib/previewSize';
  import { offersPasteFormatChoice } from '../lib/representations';
  import { isTauri, subscribe, TAURI_EVENTS } from '../lib/tauri';
  import { clearTextSelectionIn, textSelectionIn } from '../lib/textSelection';
  import { tooltip } from '../lib/tooltip.svelte';
  import type { DirectAction } from '../lib/types';
  import { forgetActionResult } from '../stores/actionResult.svelte';
  import {
    capabilitiesState,
    quickLookAvailable,
    refreshCapabilities,
  } from '../stores/capabilities.svelte';
  import { clearCaptureSkip } from '../stores/captureSkipped.svelte';
  import {
    combineBlock,
    combineCounts,
    combineParts,
    combinedPreviewFor,
    combineState,
    refreshCombinedPreview,
    resetCombinedPreview,
  } from '../stores/combine.svelte';
  import {
    closeEntryContextMenu,
    entryContextMenuState,
    openEntryContextMenu,
  } from '../stores/entryContextMenu.svelte';
  import { clearFormatNotice } from '../stores/formatNotice';
  import { currentPaletteBindings } from '../stores/paletteBindings.svelte';
  import {
    keepOpenState,
    returnedToKeptShowing,
    releaseKeepOpen,
    toggleKeepOpen,
  } from '../stores/paletteKeepOpen.svelte';
  import {
    currentShowing,
    dismissPaletteSession,
    endPaletteSession,
    setFiltersRetained,
    takeReopenMode,
  } from '../stores/paletteSession.svelte';
  import {
    closePasteFormatPicker,
    pasteFormatPickerState,
  } from '../stores/pasteFormatPicker.svelte';
  import {
    clearBulkActionError,
    confirmClickedEntry,
    confirmSelection,
    confirmSelectionWithAlternateFormat,
    copyMultiSelection,
    copyEntryKeepingPalette,
    copySelection,
    deleteMultiSelection,
    deleteSelection,
    pasteMultiSelection,
    previewSelection,
    togglePinAt,
    togglePinSelection,
  } from '../stores/searchActions';
  import {
    clearFilters,
    hasActiveFilters,
    refreshSourceApps,
  } from '../stores/searchFilters.svelte';
  import {
    clearMultiSelect,
    endKeyboardRange,
    extendMultiSelect,
    MAX_MULTI_SELECTION,
    multiSelectState,
    rangeSelectMulti,
    selectAllMulti,
    toggleMultiSelect,
  } from '../stores/searchMultiSelect.svelte';
  import {
    canLoadMoreResults,
    loadMoreResults,
    noteVisibleRows,
    refreshCurrent,
    resultLimitReached,
  } from '../stores/searchPages.svelte';
  import {
    clearPreviewCache,
    expandPreview,
    hydratePreview,
    resetPreview,
    previewState,
    retryPreview,
  } from '../stores/searchPreview.svelte';
  import {
    canSearchFullHistory,
    cancelPendingQuery,
    MAX_LISTED_PINS,
    refreshRecent,
    resumePendingQuery,
    runQuery,
    searchesSettled,
    scheduleQuery,
    searchFullHistory,
    searchState,
    pinnedSectionHeld,
    showAllPins,
    togglePinnedSection,
    visiblePinnedCount,
  } from '../stores/searchQuery.svelte';
  import {
    currentSelection,
    selectByIndex,
    selectFirst,
    selectLast,
    selectNext,
    selectPrev,
  } from '../stores/searchSelection';
  import { captureEnabled, refreshSettings, settingsState } from '../stores/settings.svelte';
  import { showSettings } from '../stores/view.svelte';
  import ActionInspector from './ActionInspector.svelte';
  import ClearHistoryConfirmDialog from './ClearHistoryConfirmDialog.svelte';
  import CombinedPreview from './CombinedPreview.svelte';
  import EntryContextMenu from './EntryContextMenu.svelte';
  import FilterChips from './FilterChips.svelte';
  import FilterMenu from './FilterMenu.svelte';
  import Icon from './Icon.svelte';
  import PaletteStage from './PaletteStage.svelte';
  import PasteFormatPicker from './PasteFormatPicker.svelte';
  import PreviewPane from './PreviewPane.svelte';
  import { resultOptionId } from './ResultItem.svelte';
  import ResultList from './ResultList.svelte';
  import SearchBox from './SearchBox.svelte';
  import SearchEmptyState from './SearchEmptyState.svelte';
  import StatusBar from './StatusBar.svelte';

  // The action menu floats over the palette (and its work view covers it)
  // rather than taking a column, so the list and the preview stay as they were
  // underneath. `actionsReturnFocus` is where the focus goes back to when it
  // closes.
  let actionsOpen = $state(false);
  let actionsReturnFocus: Element | null = null;
  // Clear-history confirmation. Opened by the palette chord and by the tray
  // item (which has no confirmation surface of its own and defers to this one).
  let clearConfirmOpen = $state(false);
  const compactLayout = $derived(settingsState.settings?.paletteLayout === 'compact');
  // The preview takes the whole palette, in place of the list.
  let previewExpanded = $state(false);
  const floating = createFloatingPreview({
    // One that went by itself leaves the focus where typing carries on.
    apply: (change, before) => void changePreview(change, before === 'automatic'),
    rowElement: (id) => document.getElementById(resultOptionId(id)),
  });
  const t = $derived(messages());

  onMount(() => {
    // One-shot bootstrap. This must NOT live in an `$effect`: `refreshRecent`
    // reads `currentFilters()` while it runs, so an effect would subscribe to
    // `filterState` and re-fire on every chip toggle — re-running the empty
    // `Recent` query and clobbering the active search that `FilterChips`'s
    // own `runQuery(searchState.query)` is concurrently issuing. Running it
    // once at mount keeps filter changes the sole responsibility of the chip
    // handler.
    void Promise.all([
      refreshRecent(),
      refreshSettings(),
      refreshCapabilities(),
      refreshSourceApps(),
    ]);

    const offClipboardChanged = subscribe<{ entryId?: string }>(
      TAURI_EVENTS.clipboardChanged,
      ({ entryId }) => {
        // A capture (or IPC mutation) landed, so the "your last copy was not
        // saved" chip no longer describes the most recent activity — drop it.
        // Both event variants (a real entry capture and the IPC-mutation
        // refresh) flow through here; clearing on either is acceptable since
        // any of them means fresher, stored activity than the skipped copy.
        clearCaptureSkip();
        void refreshCurrent(entryId === undefined ? undefined : [entryId]);
      },
      // Backfill any capture that landed between palette mount and
      // `listen()` resolving; without this the first emit after open
      // can slip through the attach gap.
      () => {
        void refreshCurrent();
      },
    );
    // The tray's "Clear History" item shows the palette and hands the
    // confirmation to this window, so the tray and the in-palette chord can
    // never drift on what the user is asked.
    const offClearRequested = subscribe(TAURI_EVENTS.clearHistoryRequested, () => {
      clearConfirmOpen = true;
    });
    return () => {
      offClipboardChanged();
      offClearRequested();
    };
  });

  // Clearing is destructive and irreversible, so it always goes through the
  // confirmation.
  const requestClearHistory = (): void => {
    clearConfirmOpen = true;
  };

  // The cleared rows are hidden the moment `clear_history` returns, so a plain
  // re-query is all it takes for them to leave the list. Any multi-selection
  // referred to rows that no longer exist.
  const afterClearHistory = (): void => {
    clearPreviewCache();
    clearMultiSelect();
    void runQuery(searchState.query);
  };

  const selected = $derived(currentSelection());
  const resultIds = $derived(searchState.results.map((r) => r.id));
  // The multi-selected rows in list order, for the combined preview and the
  // footer's left-out count.
  const selectedRows = $derived(
    multiSelectState.selected.size === 0
      ? []
      : searchState.results.filter((r) => multiSelectState.selected.has(r.id)),
  );
  const selectionCounts = $derived(combineCounts(selectedRows));
  // Numbered from the very parts a confirm sends, so the rows always show the
  // order the text will be pasted in.
  const joinOrder = $derived(
    new Map(combineParts(selectedRows).map((part, index) => [part.id, index + 1])),
  );
  // Why the combined paste / copy cannot run, in the footer's words.
  const selectionBlocked = $derived.by(() => {
    const block = combineBlock(selectionCounts, combinedPreviewFor(selectedRows));
    return block === undefined ? undefined : t.palette.combine.blocked[block];
  });
  // Whether a copy / paste key is about the multi-selection. Still so when the
  // selected rows all left the list: the key was meant for them, and must not
  // paste the highlighted row instead.
  const actsOnSelection = (): boolean =>
    multiSelectState.selected.size > 0 || multiSelectState.changed;
  // The daemon's preview of the join follows the selection, its order and
  // separator, whether or not the pane is showing: the footer needs to know
  // when the join is too large. With nothing selected, the preview and any
  // message a bulk action left about the old selection are dropped.
  // A refreshed list asks again when a selected entry's text changed, or the
  // last answer failed.
  // Like the single preview, nothing is joined while the palette is hidden:
  // hiding drops the join, and showing again asks for it afresh.
  $effect(() => {
    const rows = selectedRows;
    void combineState.reversed;
    void combineState.separator;
    void settingsState.settings?.revision;
    if (!previewActive) return;
    if (rows.length === 0) {
      resetCombinedPreview();
      clearBulkActionError();
      return;
    }
    // Untracked: a failed answer must not ask again by itself.
    untrack(() => void refreshCombinedPreview(rows));
  });

  // Focus model: the search input is a combobox that keeps focus while typing,
  // and the highlighted result is its active descendant. Tab moves focus into
  // the list, where only the highlighted row is tabbable (roving tabindex) and
  // arrows carry DOM focus with the cursor.
  const RESULT_LISTBOX_ID = 'palette-results';

  // Polite announcements for changes a screen-reader user cannot see happen:
  // the result count when a new query or filter set lands (not background
  // refreshes, which would talk over every copy) and multi-selection changes.
  // Empty result sets are left to the empty state's own status message, and
  // paging is announced by the list footer.
  let announcement = $state('');
  const announce = (message: string): void => {
    // A repeated message would not change the live region's text, so alternate
    // a trailing no-break space to make it announce again.
    announcement = announcement === message ? `${message}\u00a0` : message;
  };
  let lastScopeVersion = searchState.resultScopeVersion;
  $effect(() => {
    const version = searchState.resultScopeVersion;
    if (version === lastScopeVersion) return;
    lastScopeVersion = version;
    const count = searchState.results.length;
    if (count > 0) announce(t.palette.resultCount(count));
  });
  let lastSelectedCount = 0;
  $effect(() => {
    const count = multiSelectState.selected.size;
    if (count === lastSelectedCount) return;
    const hadSelection = lastSelectedCount > 0;
    lastSelectedCount = count;
    if (count > 0) announce(t.status.selectedCount(count));
    else if (hadSelection) announce(t.status.selectionCleared);
  });

  // The compact layout looks at the row its floating preview belongs to, which
  // follows the highlight once it rests, and at none while that is closed: rows
  // passed on the way are never read. With rows selected it shows the joined
  // text, so no single body is read for it either. Everything that covers the
  // list, and the other layouts, go by the highlighted row.
  const previewed = $derived(
    compactLayout && !previewExpanded && !actionsOpen
      ? selectedRows.length > 0
        ? undefined
        : searchState.results.find((row) => row.id === floating.target)
      : selected,
  );
  // Until the newly selected row's preview is shown, `previewState` may still
  // hold the previously selected row's body. Rendering it would flash another
  // entry's content in the pane — most jarringly a clipboard item that
  // literally contains the status-bar "⚠ Auto-paste off" warning text. Gate
  // the preview-derived props on the store matching the live selection; until
  // the body for the new row lands the pane falls back to that row's own list
  // snippet (`item.preview`), which is masked like the row itself.
  const previewLanded = $derived(
    previewState.entryId === previewed?.id && previewState.sensitivity === previewed?.sensitivity,
  );

  // Ask for the row's preview on every change of it, held arrow
  // keys included: the store answers from its cache at once and otherwise
  // keeps at most two fetches in flight, the newest selection replacing any
  // that was waiting, so the pane follows the cursor at the backend's pace
  // without a fetch per row passed (see `stores/searchPreview`).
  // The entry's sensitivity as of the last hydrate. A refresh that
  // reports it changed for the same entry (an image masked because its text
  // read as secret) re-reads the preview past its settled-state guard, so a
  // picture that is now masked stops showing.
  let lastPreviewKey: string | undefined;
  // Bumped when the palette shows after its previews were forgotten, so that
  // showing asks again for the row it opens on, even the same one.
  let previewShowing = $state(0);
  // Whether the palette is on screen. While it is hidden no preview is read:
  // a search answer landing then (a capture refreshing the list) would
  // otherwise fetch a body only to keep it in memory. The app window starts
  // hidden, so in the app reads begin with the first showing (its focus).
  let previewActive = $state(!isTauri() || document.hasFocus());
  let lastPreviewSensitivity: { id: string | undefined; sensitivity: string | undefined } = {
    id: undefined,
    sensitivity: undefined,
  };
  $effect(() => {
    if (!previewActive) return;
    const id = previewed?.id;
    const query = searchState.query;
    const sensitivity = previewed?.sensitivity;
    const key = `${previewShowing}\0${id ?? ''}\0${query}\0${sensitivity ?? ''}`;
    if (key === lastPreviewKey) return;
    lastPreviewKey = key;
    const force =
      id !== undefined &&
      lastPreviewSensitivity.id === id &&
      lastPreviewSensitivity.sensitivity !== sensitivity;
    lastPreviewSensitivity = { id, sensitivity };
    void hydratePreview(id, query, { force, sensitivity });
  });
  // Saved settings can change how bodies are shown or masked.
  let lastPreviewRevision = settingsState.settings?.revision;
  $effect(() => {
    const revision = settingsState.settings?.revision;
    if (revision === lastPreviewRevision) return;
    lastPreviewRevision = revision;
    clearPreviewCache();
  });

  const handleInput = (next: string): void => {
    floating.intent.dropAutomatic();
    scheduleQuery(next);
  };

  let searchBox: { focus: () => void; focusAndSelect: () => void } | undefined = $state();
  let resultList: { scrollToTop: () => void } | undefined = $state();

  // The header click folds or unfolds the pin section; typing carries on in
  // the search box rather than on the header button.
  // Opening from the header starts at the first pin, so the list scrolls up
  // to the pins just revealed rather than following the history row the
  // cursor was on (with dozens of pins that row lands far below them).
  const handleTogglePinned = (): void => {
    endKeyboardRange();
    const opening = !searchState.pinnedExpanded;
    togglePinnedSection();
    if (opening && searchState.pinnedExpanded) selectFirst();
    searchBox?.focus();
  };

  // The "show all pins" link under the first pins: the cursor stays on its row.
  const handleShowAllPins = (): void => {
    showAllPins();
    searchBox?.focus();
  };

  const clearSearch = (): void => {
    clearFilters();
    void runQuery('');
    searchBox?.focus();
  };

  // The empty state or list footer (and its button) unmounts once the wider
  // search lands, so hand focus to the search box first: otherwise it drops
  // to the body and the next Enter would act on whichever row the new results
  // highlight.
  const startFullHistorySearch = (): void => {
    searchBox?.focus();
    void searchFullHistory();
  };

  // The click in progress went to the selection. The rest of a double click
  // belongs to it: taking out the last row must not paste that row with the
  // second press, nor adding one put it back out.
  let clickPickedRows = false;
  // Rows were selected when the button went down. If none is left by the time
  // it comes up (a refresh took them), the click was still meant for them.
  let pressedWhilePicking = false;
  const handleConfirm = (index: number, event?: MouseEvent): void => {
    // While the action menu is open the list is a read-only reference
    // surface, so a click does nothing — matching the frozen hover. A stray
    // click must never paste-and-dismiss (tearing down the palette) nor
    // re-target the menu (cancelling a run); closing it returns to live
    // browsing where clicks paste again.
    if (actionsOpen) return;
    const modified =
      event !== undefined &&
      (event.shiftKey || isPrimaryModifierHeld(event, capabilitiesState.capabilities?.platform));
    if (event !== undefined && event.detail > 1 && clickPickedRows && !modified) return;
    clickPickedRows = false;
    const pointer = event !== undefined && event.detail > 0;
    if (pointer && !modified && pressedWhilePicking && multiSelectState.selected.size === 0) return;
    selectByIndex(index);
    const id = searchState.results[index]?.id;
    if (id !== undefined) {
      // Primary-modifier click toggles multi-select — Cmd on macOS, Ctrl
      // on Windows/Linux. Shift extends the range either way.
      if (event && isPrimaryModifierHeld(event, capabilitiesState.capabilities?.platform)) {
        clickPickedRows = true;
        toggleMultiSelect(id);
        return;
      }
      if (event?.shiftKey) {
        clickPickedRows = true;
        rangeSelectMulti(resultIds, id);
        return;
      }
    }
    if (multiSelectState.selected.size > 0) {
      // While rows are selected, the whole row works like its checkbox, so a
      // near miss of the checkbox neither pastes nor loses the selection.
      clickPickedRows = true;
      if (id !== undefined) toggleMultiSelect(id);
      return;
    }
    // A pointer click (`detail` counts clicks; a key activating the focused
    // row reports 0) pastes the row it landed on, even while a search for a
    // newer query is still on its way. Keyboard activation keeps Enter's rule:
    // act on the typed query's selection once its results land.
    if (pointer && id !== undefined) {
      void confirmClickedEntry(id);
      return;
    }
    void confirmSelection();
  };

  // Selection-bar actions. Both buttons unmount once the selection is gone, so
  // focus goes back to the search box instead of dropping to the document body
  // (where a following Enter would act on whatever row is highlighted).
  const pasteSelectionFromBar = (): void => {
    void pasteMultiSelection();
  };
  const copySelectionFromBar = async (): Promise<void> => {
    await copyMultiSelection();
    if (multiSelectState.selected.size === 0) searchBox?.focus();
  };
  // By key the focus only moves when the control that held it went away with
  // the selection.
  const keepingFocus = async (act: () => unknown): Promise<void> => {
    const focused = document.activeElement;
    await act();
    await tick();
    if (focused instanceof HTMLElement && !focused.isConnected) searchBox?.focus();
  };
  const clearSelectionFromBar = (): void => {
    clearMultiSelect();
    searchBox?.focus();
  };
  // A row's checkbox adds it to the multi-selection or takes it out, never
  // pasting. Inert while the action menu freezes the list, like the pin button.
  const handleToggleMulti = (index: number): void => {
    if (actionsOpen) return;
    const id = searchState.results[index]?.id;
    if (id !== undefined) toggleMultiSelect(id);
  };
  const toggleMultiSelectCurrent = (): void => {
    if (actionsOpen) return;
    const id = currentSelection()?.id;
    if (id !== undefined) toggleMultiSelect(id);
  };

  // Shift+↑/↓: grow or shrink a contiguous selection from the cursor, moving
  // the cursor with the range's moving end. Selecting never touches the
  // clipboard; the explicit confirm / copy bindings do. Not while the list is
  // hidden behind the expanded preview, where the rows being picked are out of
  // sight.
  const extendMultiSelectCurrent = (step: 1 | -1, repeat: boolean): void => {
    if (actionsOpen || previewExpanded) return;
    const id = currentSelection()?.id;
    if (id === undefined) return;
    const head = extendMultiSelect(resultIds, id, step, repeat);
    if (head !== undefined) selectByIndex(resultIds.indexOf(head));
  };

  const handleSelect = (index: number): void => {
    // While the action menu is open, hover-to-select would silently re-target
    // it — cancelling an in-flight run or discarding a just-finished result as
    // the cursor crosses the list. Freeze hover selection for the whole open
    // session; closing the menu returns to normal browsing where hover
    // resumes. Clicks are inert too (`handleConfirm`), so the list is a fully
    // read-only reference surface while the menu is open.
    if (actionsOpen) return;
    // Hovering onto another row moves the cursor off the keyboard range, so a
    // following Shift+↑/↓ anchors afresh there. A row taking focus because
    // the range moved the cursor onto it reports the current index and keeps
    // the range going.
    if (index !== searchState.selectedIndex) endKeyboardRange();
    selectByIndex(index);
  };

  const handleHover = (index: number, event: MouseEvent): void => {
    const row = searchState.results[index];
    if (actionsOpen || row === undefined) return;
    if (!compactLayout) {
      if (index !== searchState.selectedIndex) handleSelect(index);
      return;
    }
    floating.hover(row, event, () => {
      const at = searchState.results.findIndex((r) => r.id === row.id);
      if (at !== searchState.selectedIndex) handleSelect(at);
    });
  };

  // The per-row pin button toggles whichever row was clicked, independent of
  // the keyboard selection (so pinning row 5 doesn't move focus off row 2's
  // preview). The footer hint, by contrast, acts on the current selection via
  // `togglePinSelection`.
  const handleTogglePin = (index: number): void => {
    // While the action menu is open the list is single-target, so the per-row
    // pin button is inert, matching the frozen hover/click above: pinning
    // another row mid-run would reorder the reference list under it. The
    // rows are also `pointer-events: none` under `.locked`; ⌘P and the
    // status-bar hint still pin the target.
    if (actionsOpen) return;
    void togglePinAt(index);
  };

  // Right-click on a result row docks the per-entry context menu. We always
  // suppress the native webview menu on a row; whether we then open ours
  // depends on the same gate the rest of the row interactions use.
  const handleContextMenu = (index: number, event: MouseEvent): void => {
    event.preventDefault();
    // While the action menu is open the list is a read-only reference surface
    // (frozen hover/click); a right-click must not open a menu that could
    // re-target it or mutate an in-flight run.
    if (actionsOpen) return;
    const row = searchState.results[index];
    if (!row) return;
    // Filer-style target: when the right-clicked row is part of the active
    // multi-selection act on the whole selection (in result order); otherwise
    // act on that single row without disturbing the selection. The ids are
    // captured here and the menu acts on them directly, so a background refresh
    // landing before a menu click cannot redirect the action.
    const ids =
      multiSelectState.selected.size > 0 && multiSelectState.selected.has(row.id)
        ? resultIds.filter((id) => multiSelectState.selected.has(id))
        : [row.id];
    openEntryContextMenu({
      x: event.clientX,
      y: event.clientY,
      targetIds: ids,
      primaryPinned: row.pinned,
      // Drives the menu's "paste as…" row: only offered when the entry has a
      // real multi-format choice (matching the ⇧⌘⏎ chord's gate). `Blocked`
      // entries are excluded — the daemon's `list_paste_options` always returns
      // an empty set for them, so the row would otherwise open a choiceless
      // "keep original"-only picker.
      offersFormatChoice:
        row.sensitivity !== 'Blocked' && offersPasteFormatChoice(row.representationSummary),
    });
  };

  // The context menu's "Actions…" row. Re-anchor the selection to the captured
  // entry by id (it may have shifted slots since the menu opened) so the
  // actions run on the right row, then open them. Bail if the entry has
  // dropped out of the list.
  const openActionsForEntry = (id: string): void => {
    const index = searchState.results.findIndex((r) => r.id === id);
    if (index < 0) return;
    selectByIndex(index);
    openActions();
  };

  // Below this palette width the side-by-side preview would squeeze the list
  // to a sliver (the pane takes 48% and at least 260px, and the window can be
  // 480px), so the list takes the full width and the preview is reached
  // through the deliberate expanded-preview toggle instead. `0` means "not
  // measured yet" (and jsdom), which keeps the wide layout.
  const NARROW_PALETTE_WIDTH = 680;
  let paletteWidth = $state(0);
  let paletteHeight = $state(0);
  let paletteEl: HTMLElement | undefined = $state();
  let bodyEl: HTMLDivElement | undefined = $state();
  // Everything the palette draws: the list and, in the compact layout, the
  // preview floating beside it.
  let rootEl: HTMLDivElement | undefined = $state();
  // The compact layout is a narrow list with the preview as a card of its own
  // beside it (see `PaletteStage`). `floating` decides when it shows: once the
  // highlight rests on a row, or when asked for (the open-preview chord or the
  // footer toggle). A selection has its own preview, independent of hover.
  // The split layout's width (`tauri.conf.json`), restored on leaving compact.
  const SPLIT_WIDTH = 740;
  // Set by PreviewPane while its open-URL confirm dialog is up.
  let previewUrlConfirmOpen = $state(false);
  // The pane was opened to read the joined text, so it closes along with the
  // selection instead of staying as a preview nobody asked for.
  let paneOpenedForSelection = false;
  let joinDismissed = $state(false);
  // Neither side of the list had room for it, where the palette is now.
  let joinWithoutRoom = $state(false);
  const menuOrDialogOpen = $derived(
    actionsOpen || clearConfirmOpen || pasteFormatPickerState.open || entryContextMenuState.open,
  );
  const autoJoin = $derived(
    previewActive &&
      selectionCounts.combinable > 0 &&
      !joinDismissed &&
      !joinWithoutRoom &&
      !menuOrDialogOpen,
  );
  $effect(() => {
    if (multiSelectState.selected.size > 0) return;
    joinDismissed = false;
    joinWithoutRoom = false;
    if (!paneOpenedForSelection) return;
    // Without room beside the list it opened over it.
    paneOpenedForSelection = false;
    floating.intent.close();
    void setPreviewExpanded(false);
  });
  const compactPaneOpen = $derived(compactLayout && (floating.mode !== 'closed' || autoJoin));
  const narrow = $derived(
    !compactLayout && paletteWidth > 0 && paletteWidth < NARROW_PALETTE_WIDTH,
  );
  // The preview as a column of the palette itself.
  const showPreviewPane = $derived(
    !compactLayout && settingsState.settings?.paletteLayout !== 'list_only' && !narrow,
  );
  const previewShown = $derived(showPreviewPane || compactPaneOpen || previewExpanded);
  const fitCompact = (recenter: boolean): Promise<void> =>
    fitPaletteWidth(COMPACT_LIST_WIDTH, recenter, STAGE_INSETS);
  // Whether the window was last fitted for the compact layout. The split
  // layout's own width is the window's to begin with.
  let fittedCompact = false;
  $effect(() => {
    if (!isTauri() || compactLayout === fittedCompact) return;
    fittedCompact = compactLayout;
    if (compactLayout) void fitCompact(false);
    else void fitPaletteWidth(SPLIT_WIDTH, true, NO_INSETS);
  });
  // What the floating preview shows, for `PaletteStage` to size it by.
  const floatingContent = $derived.by((): unknown => {
    if (selectedRows.length > 0) return combinedPreviewFor(selectedRows) ?? 'combined';
    if (previewed === undefined) return 'none';
    if (!previewLanded) return undefined;
    const { preview, errorMessage, loading, loadingVisible } = previewState;
    return errorMessage ?? preview ?? (loading && !loadingVisible ? undefined : 'loading');
  });
  const floatingSizing = $derived(
    selectedRows.length > 0
      ? combinedSizing(combinedPreviewFor(selectedRows)?.text)
      : sizingFor(previewLanded ? previewState.preview : undefined, previewUrlConfirmOpen),
  );
  // Where the preview belongs. The joined text belongs to no row, so it stays
  // where it opened while rows are picked.
  const floatingAnchor = $derived(
    selectedRows.length > 0
      ? 'selection'
      : `${previewed?.id}\0${searchState.results.indexOf(previewed!)}\0${floating.scrolls}`,
  );
  // The middle of the row, kept within the rows in view: that is where a
  // preview scrolled away from its row stays.
  const previewedRowCenter = (): number => {
    const row = previewed && document.getElementById(resultOptionId(previewed.id));
    const list = paletteEl?.querySelector('.result-list')?.getBoundingClientRect();
    if (!paletteEl || !row || !list) return 0;
    const { top, height } = row.getBoundingClientRect();
    const middle = Math.max(list.top, Math.min(top + height / 2, list.bottom));
    return middle - paletteEl.getBoundingClientRect().top;
  };
  // No room on either side of the list: a preview asked for opens over it
  // instead, and none opens by itself.
  const openPreviewOverList = (): void => {
    const asked = floating.mode === 'manual';
    if (selectedRows.length > 0) joinWithoutRoom = true;
    floating.intent.withhold(true);
    if (!asked) return;
    floating.intent.close();
    void setPreviewExpanded(true);
  };
  // What else has the user's attention, and may end with the pointer resting
  // on a row nobody chose.
  $effect(() => {
    const busy = menuOrDialogOpen || previewExpanded || multiSelectState.selected.size > 0;
    untrack(() => floating.intent.setBusy(busy));
  });
  $effect(() => {
    const asking = previewUrlConfirmOpen && compactPaneOpen;
    untrack(() => floating.setAsking(asking));
  });
  $effect(() => {
    const row = intentRow(selected);
    untrack(() => floating.intent.highlighted(row));
  });
  onMount(() => (rootEl ? floating.listen(rootEl) : undefined));
  const paletteRowCount = $derived(settingsState.settings?.paletteRowCount ?? 12);
  // The "visible rows" setting is a height: the window grows or shrinks so the
  // list shows that many rows (`ROW_HEIGHT_PX` each, matching `.result-list`'s
  // cap) under the search box, filters and status bar. The backend clamps the
  // request to the monitor's work area, so a tall setting on a small screen
  // still fits. Fitted when the palette mounts and when the setting changes,
  // not on every layout shift, so a notice appearing in the status bar does
  // not resize it.
  let fittedRowCount: number | undefined;
  // `force` re-requests the same row count: every show does, because the
  // backend clamps the request to the current monitor's work area, so a window
  // shrunk on a small screen grows back on a larger one.
  const fitToRows = (rows: number, force = false): void => {
    if (!isTauri() || !paletteEl || !bodyEl || (!force && rows === fittedRowCount)) return;
    const chrome = paletteEl.offsetHeight - bodyEl.offsetHeight;
    // A palette that has not been laid out yet (its window starts hidden)
    // measures nothing; the next show retries.
    if (chrome <= 0) return;
    fittedRowCount = rows;
    void fitPaletteHeight(chrome + rows * ROW_HEIGHT_PX);
  };
  $effect(() => {
    fitToRows(paletteRowCount);
  });

  // Shared with the menus that own the keyboard while open (see the store).
  const paletteBindings = $derived(currentPaletteBindings());
  const multiToggleKeys = $derived.by(() => {
    const binding = paletteBindings.find((b) => b.action === 'multi-toggle');
    return binding && formatBinding(binding, capabilitiesState.capabilities?.platform);
  });
  // The keep-open toggle names its chord, as long as one is bound (a remap can
  // take it away).
  const keepOpenTooltip = $derived.by((): string => {
    const label = keepOpenState.kept ? t.palette.hints.keepOpenOn : t.palette.hints.keepOpen;
    const binding = paletteBindings.find((b) => b.action === 'toggle-keep-open');
    return binding
      ? `${label} (${formatBinding(binding, capabilitiesState.capabilities?.platform)})`
      : label;
  });
  // The list is unmounted while the preview is expanded or empty, so there is
  // no option to point at then.
  const activeDescendantId = $derived(
    !previewExpanded && selected !== undefined && searchState.results.length > 0
      ? resultOptionId(selected.id)
      : undefined,
  );
  // Set by PreviewPane while a plain Enter in the expanded preview will open
  // the highlighted URL. We then suppress the palette's own Enter-to-paste so
  // a single Enter doesn't both open the URL and paste the entry.
  let previewEnterOpensUrl = $state(false);
  // A confirm dialog owns the keyboard while it is open. The dialogs stop
  // their own keydowns, but a key can still arrive here when focus is not
  // inside one — e.g. after the focused button disables itself mid-request —
  // and it must not paste, delete or pin the entry behind the modal. Gate the
  // preview's flag on the pane being mounted so a stale value from an
  // unmounted pane can never wedge the palette's keyboard shut.
  const confirmDialogOpen = $derived(
    clearConfirmOpen || (previewUrlConfirmOpen && previewShown && !actionsOpen),
  );

  // The whole body of a truncated preview is read in the full-width preview,
  // so loading it from the side pane opens that view as well.
  const openFullBody = (id: string): void => {
    void setPreviewExpanded(true);
    void expandPreview(id);
  };

  // Every way of opening or closing a preview — the full-width one and the
  // compact layout's side pane, from the preview header button, the footer
  // button, the open-preview chord or Escape — goes through here, because
  // each can unmount the control that holds focus: collapsing hides the
  // header in a narrow window, closing the side pane removes the header, and
  // expanding or collapsing adds or removes the footer button. When the
  // focused element is gone, focus moves to whichever toggle remains (or the
  // search box), so it never drops to the page body where the next Enter
  // would paste a row.
  const changePreview = async (change: () => void, toSearch = false): Promise<void> => {
    const focused = document.activeElement;
    change();
    await tick();
    if (!(focused instanceof HTMLElement) || focused.isConnected) return;
    const remaining = rootEl?.querySelector<HTMLButtonElement>(
      '[data-testid="preview-expand"], [data-testid="status-open-preview"]',
    );
    if (remaining && !toSearch) remaining.focus();
    else searchBox?.focus();
  };
  const setPreviewExpanded = (next: boolean): Promise<void> =>
    changePreview(() => {
      previewExpanded = next;
    });
  // Closing the join lasts until the selection is cleared, even as rows change.
  const dismissJoin = (): void => {
    joinDismissed = true;
    paneOpenedForSelection = false;
    floating.intent.close();
  };
  const toggleFloatingPreview = (): void => {
    if (selectedRows.length > 0 && compactPaneOpen) {
      dismissJoin();
      return;
    }
    paneOpenedForSelection = floating.mode === 'closed' && multiSelectState.selected.size > 0;
    floating.intent.toggle(intentRow(selected));
  };
  // The footer button and the open-preview chord: in the compact layout they
  // open and close the side pane; the pane's own header button still toggles
  // the full-width view.
  const togglePreviewFromControl = async (): Promise<void> => {
    if (compactLayout && !previewExpanded) {
      toggleFloatingPreview();
      return;
    }
    if (compactLayout && selectedRows.length > 0) dismissJoin();
    await setPreviewExpanded(!previewExpanded);
  };

  // The single entry point that opens the action menu — shared by the
  // keyboard chord and the mouse affordances (the status-bar button and the
  // row context menu).
  const openActions = (): void => {
    if (actionsOpen) return;
    actionsStart = undefined;
    actionsReturnFocus = document.activeElement;
    actionsOpen = true;
  };
  // The preview's edit button: open the panel straight into editing (or
  // filling in a named pin). Leaving it hands the focus to the search field,
  // with the query and the selected row as they were, so typing or Enter
  // carries on from there.
  let actionsStart = $state<DirectAction | undefined>(undefined);
  const openActionsWith = (start: DirectAction): void => {
    if (actionsOpen) return;
    actionsStart = start;
    actionsReturnFocus = null;
    actionsOpen = true;
  };
  // Every way out of the menu hands the focus back to where it was when the
  // menu opened (the footer button, the search field), or to the search
  // field: left on the document body, the next Enter would reach the
  // palette's confirm and paste whatever row is highlighted.
  const closeActions = async (): Promise<void> => {
    if (!actionsOpen) return;
    const back = actionsReturnFocus;
    actionsReturnFocus = null;
    actionsOpen = false;
    await tick();
    if (back instanceof HTMLElement && back.isConnected && back !== document.body) back.focus();
    else searchBox?.focus();
  };
  const toggleActions = (): void => {
    if (actionsOpen) void closeActions();
    else openActions();
  };

  // True when an event resolves to the `open-actions` chord. The action menu
  // owns the keyboard while focused (it stops its keydowns reaching this
  // window handler), so it uses this predicate to recognise the same chord
  // and toggle itself closed — honouring user remaps without hard-coding Cmd+K.
  const matchesActionsToggle = (event: KeyboardEvent): boolean =>
    resolveAction(event, paletteBindings) === 'open-actions';

  // Shared by the `open-settings` chord and the status-bar hint so the click
  // and the keystroke open the same surface. Settings is a separate native
  // window under Tauri (own decorations, no always-on-top); fall back to the
  // in-process viewState toggle in non-Tauri dev/test contexts so the unit
  // tests that spy on `showSettings` still pass.
  const openSettings = (): void => {
    if (isTauri()) void openSettingsWindow();
    else showSettings();
  };

  // The highlight was moved by a key.
  const previewKeyTarget = (): void => {
    if (compactLayout) floating.intent.keyOnRow(intentRow(currentSelection()));
  };
  const handleKeydown = (event: KeyboardEvent): void => {
    // Let the search input drive its IME: while a 変換 is open, Enter commits
    // the candidate (not the palette's confirm/paste), Escape cancels it, and
    // the arrows move between candidates. Bail before `resolveAction` so we
    // never `preventDefault` a composition keystroke.
    if (isImeComposing(event)) return;
    // While the paste-format picker is open it owns the keyboard (it swallows
    // its own keydowns), so stand down here too — a key that slips through
    // before the picker takes focus must not move the selection or paste.
    if (pasteFormatPickerState.open) return;
    // The context menu likewise owns the keyboard and swallows its own keydowns
    // once focused; this stands the window handler down for any key that slips
    // through in the frame before its focus lands.
    if (entryContextMenuState.open) return;
    if (confirmDialogOpen) return;
    if (yieldsToControlActivation(event)) return;
    // Editing keys typed into the search box (Ctrl+Backspace word delete on
    // Windows/Linux, Home / End caret moves) edit the query rather than firing
    // the palette action that shares the chord.
    if (yieldsToTextField(event, capabilitiesState.capabilities?.platform)) return;
    // Copying marked text is the browser's own doing: leave the chord to it.
    if (
      isCopyTextChord(event, capabilitiesState.capabilities?.platform) &&
      textSelectionIn(rootEl) !== undefined
    )
      return;
    // Space activates a focused result just like Enter, without consuming
    // literal spaces typed into the search input.
    const resultSpace =
      event.key === ' ' &&
      !event.metaKey &&
      !event.ctrlKey &&
      !event.shiftKey &&
      !event.altKey &&
      event.target instanceof Element &&
      event.target.closest('.result-item[role="option"]') !== null;
    const action = resultSpace ? 'confirm' : resolveAction(event, paletteBindings);
    // The open actions own the keyboard. A key that reaches the palette from
    // outside them (focus left on the body by a control that went away, or
    // moved behind them) only closes or toggles them; anything else, Enter
    // above all, goes back to them instead of pasting the selected row.
    if (actionsOpen && action !== 'close' && action !== 'open-actions') {
      const actionsEl = paletteEl?.querySelector<HTMLElement>('[data-testid="action-inspector"]');
      if (actionsEl && !(event.target instanceof Node && actionsEl.contains(event.target))) {
        event.preventDefault();
        actionsEl.focus();
        return;
      }
    }
    if (!action) return;
    // Like Home / End, the range chord extends the text selection inside a
    // typed query. Checked once the chord resolved to the range, so a remap of
    // Shift+↑/↓ to another action still fires from the search box.
    if (
      (action === 'multi-extend-next' || action === 'multi-extend-prev') &&
      targetHoldsText(event)
    )
      return;
    event.preventDefault();
    // A key held down is one press. Its repeats would act on whatever the
    // first one left highlighted: a combined paste that stopped because its
    // entries are gone must not go on to paste another row.
    if (
      event.repeat &&
      (action === 'confirm' || action === 'confirm-alternate-format' || action === 'copy')
    )
      return;
    switch (action) {
      // Plain navigation ends a keyboard range: coming back to its moving end
      // and pressing Shift again starts a new range there.
      case 'select-next':
        endKeyboardRange();
        selectNext();
        previewKeyTarget();
        break;
      case 'select-prev':
        endKeyboardRange();
        selectPrev();
        previewKeyTarget();
        break;
      case 'select-first':
        endKeyboardRange();
        selectFirst();
        previewKeyTarget();
        break;
      case 'select-last':
        endKeyboardRange();
        selectLast();
        previewKeyTarget();
        break;
      case 'confirm':
        // The expanded URL preview owns plain Enter (opens the URL); stand
        // down so the keystroke doesn't also paste the entry. Gate on
        // `previewExpanded` as well so a stale flag from an unmounted pane
        // can never wedge the palette's paste shut.
        if (previewExpanded && previewEnterOpensUrl) break;
        if (actsOnSelection()) void pasteMultiSelection();
        else void confirmSelection();
        break;
      case 'confirm-alternate-format':
        // A combined paste is plain text already, so the alternate format is
        // the same paste.
        if (actsOnSelection()) void pasteMultiSelection();
        else void confirmSelectionWithAlternateFormat();
        break;
      case 'copy':
        if (actsOnSelection()) void keepingFocus(copyMultiSelection);
        else void copySelection();
        break;
      case 'open-actions':
        // Toggle: the same chord that opens the action menu also dismisses it,
        // so a second press closes (like Cmd+K in a code editor's panels).
        // When the menu has focus it swallows its own keydowns and closes
        // itself via `matchesActionsToggle` below; this window-level branch
        // handles the chord when focus sits elsewhere (e.g. the result list).
        toggleActions();
        break;
      case 'toggle-pin':
        void togglePinSelection();
        break;
      case 'toggle-keep-open':
        void toggleKeepOpen();
        break;
      case 'delete':
        if (multiSelectState.selected.size > 0) void deleteMultiSelection();
        else void deleteSelection();
        break;
      case 'clear-query':
        handleInput('');
        break;
      case 'clear-history':
        requestClearHistory();
        break;
      case 'open-preview':
        void togglePreviewFromControl();
        break;
      case 'preview-quick-look':
        if (quickLookAvailable()) void previewSelection();
        break;
      case 'open-settings':
        openSettings();
        break;
      case 'multi-toggle':
        toggleMultiSelectCurrent();
        break;
      case 'multi-select-all':
        selectAllMulti(resultIds);
        break;
      case 'multi-extend-next':
        extendMultiSelectCurrent(1, event.repeat);
        break;
      case 'multi-extend-prev':
        extendMultiSelectCurrent(-1, event.repeat);
        break;
      case 'close':
        if (actionsOpen) void closeActions();
        else if (multiSelectState.selected.size > 0) void keepingFocus(clearMultiSelect);
        else if (previewExpanded) void setPreviewExpanded(false);
        // One that opened by itself is not a step of its own.
        else if (compactLayout && floating.mode === 'manual') toggleFloatingPreview();
        else if (isTauri()) {
          // The palette's own Escape path preempts App.svelte's window
          // listener (matched actions call `preventDefault`), so we must
          // drop the throttled search here too — otherwise a keystroke
          // typed milliseconds before Escape lands a `runQuery` against
          // the now-hidden window. For the same reason it ends the session
          // here, so an action still waiting on its search gives up.
          dismissPaletteSession();
          cancelPendingQuery();
          // Closing lets go of a palette kept open; the next showing closes
          // after its actions again.
          releaseKeepOpen();
          void closePalette();
        }
        break;
    }
  };

  // Palette key handling lives at the window level, not on the search input.
  // The input only keeps focus until the user clicks the result-list
  // scrollbar — WKWebView then moves focus to the scrollable div, and an
  // input-scoped listener would silently drop every binding: arrow keys would
  // scroll the list natively instead of moving the selection, and Cmd+K /
  // Cmd+, would stop responding entirely. A window listener keeps navigation
  // and shortcuts working regardless of which element holds focus. The action
  // menu stops propagation on its own keydowns while focused, so its
  // shortcuts never leak back here, and matched actions call `preventDefault`,
  // so App.svelte's window-level Escape handler stands down on `close`.
  onMount(() => {
    window.addEventListener('keydown', handleKeydown);
    return () => window.removeEventListener('keydown', handleKeydown);
  });

  // The palette window hides on blur, so gaining focus means it was shown
  // again. See `stores/paletteSession` for the fresh-vs-resume rule. Either
  // way the cursor and the list start back at the newest entry.
  // Opening at the pointer: once the rows this showing opens with are laid
  // out, measure where the highlighted row's text is and have the window put
  // it under the pointer, so a click without moving the mouse (or Enter) acts
  // on the entry the pointer is over. The measurement covers whatever sits
  // above the rows (a pin header, kept filters, a resumed search); the
  // backend keeps it for the next opening's first placement too.
  //
  // It only ever adjusts the showing it was measured in, and only until the
  // user starts using it: once a key is pressed or the pointer moves, the
  // window stays put rather than jumping under a hand already on its way.
  //
  // Until the placement settles, a click does not act on a row. The window
  // first shows where the last placement left it, and anything above the
  // rows that changed since (a pin header come or gone, filters kept or
  // cleared) shifts every row, so the row under a pointer that has not moved
  // may not be the one the user means. The hold ends when the placement
  // lands or fails, or when the pointer moves or scrolls the list — the user
  // then aims at rows they can see. A press does not end it, nor stop the
  // placement: the window settles under the pointer and the next click acts.
  // Keys are never held back.
  let interactedSinceShown = false;
  // The showing whose placement is pending, if any.
  let placementPending: Promise<number | undefined> | undefined;
  // Whether the current press began while a placement was pending.
  let pressBeganUnplaced = false;
  const onRow = (event: Event): boolean =>
    event.target instanceof Element && event.target.closest('.result-row') !== null;
  // The click a held press ends in, anywhere on a row — the row itself, its
  // pin toggle or its selection box — does nothing.
  const holdRowClick = (event: MouseEvent): void => {
    if (event.detail > 0 && pressBeganUnplaced && onRow(event)) {
      event.preventDefault();
      event.stopPropagation();
    }
  };
  const settlePlacement = (showing: Promise<number | undefined>): void => {
    if (placementPending === showing) placementPending = undefined;
  };
  const noteInteraction = (event: Event): void => {
    if (event.type === 'mousedown') {
      // Only the primary button clicks a row; another button pressed during
      // that press must not decide whether its click is held.
      if (event instanceof MouseEvent && event.button !== 0) return;
      pressBeganUnplaced = placementPending !== undefined;
      pressedWhilePicking = multiSelectState.selected.size > 0;
      // Focusing a row selects it, and the placement measures the selected
      // row: a press on a row it has not yet put under the pointer must not
      // move the selection (nor what Enter acts on).
      if (pressBeganUnplaced && onRow(event)) event.preventDefault();
      return;
    }
    if (event instanceof MouseEvent && event.type === 'mousemove') {
      if (event.movementX === 0 && event.movementY === 0) return;
    }
    interactedSinceShown = true;
    placementPending = undefined;
  };
  // Whether the backend placed `showing` at the pointer. It placed it, so it
  // knows; the palette's own settings can lag a change just made in Settings.
  // Asked as soon as the showing starts, so a centred one is released without
  // waiting for its list.
  const placedAtPointer = async (showing: Promise<number | undefined>): Promise<boolean> => {
    const session = await showing;
    if (session === undefined) return false;
    return palettePlacedAtPointer(session).catch(() => false);
  };
  // Moving the window by its top area. The backend keeps a dragged showing
  // where the user put it until it closes; the next showing opens where the
  // settings say.
  const startDrag = async (): Promise<void> => {
    if (!isTauri()) return;
    interactedSinceShown = true;
    const session = await currentShowing();
    if (session === undefined) return;
    await dragPalette(session).catch(() => false);
  };
  const alignToPointer = async (
    showing: Promise<number | undefined>,
    atPointer: Promise<boolean>,
  ): Promise<void> => {
    // Measure the rows the latest search produced: the search this showing
    // started can settle without ever applying, replaced in the queue by a
    // newer one (a capture landing) that may add or drop a pin header.
    await searchesSettled();
    await tick();
    const session = await showing;
    if (showing !== currentShowing() || session === undefined || !(await atPointer)) return;
    if (showing !== currentShowing() || interactedSinceShown) return;
    const row = paletteEl?.querySelector<HTMLElement>('.result-item.selected');
    if (!row) {
      // No row to aim at, so nothing a click could miss.
      settlePlacement(showing);
      return;
    }
    const text = row.querySelector<HTMLElement>('.entry-label, .preview') ?? row;
    const rowBox = row.getBoundingClientRect();
    const textBox = text.getBoundingClientRect();
    // A little way into the text, clear of the row's checkbox and icon.
    const x = textBox.left + Math.min(24, textBox.width / 2);
    const y = rowBox.top + rowBox.height / 2;
    // Landed under the pointer, the clicks aim where the user sees: release.
    // Moved aside at a screen edge, another row sits under the pointer, so
    // the hold stays until the pointer moves. A failed placement releases
    // too: the palette must stay usable.
    const landed = await alignPaletteToPointer(session, x, y).catch(() => true);
    if (landed !== false) settlePlacement(showing);
  };

  // Focus coming back to a palette kept open is the user returning to the same
  // showing — after pasting into another app, or clicking away and back — so
  // the search, selection and scroll stay as they were. Only when the showing
  // was closed meanwhile (the shortcut, the tray, the Settings window) does
  // this focus open a new one; the old showing's leftovers go first, as the
  // blur that would have cleared them was let through while it was kept.
  const handleFocus = (): void => {
    if (!keepOpenState.kept) {
      handleShown();
      return;
    }
    void returnToKeptShowing();
  };
  const returnToKeptShowing = async (): Promise<void> => {
    const hides = nativeHides;
    const returned = await returnedToKeptShowing();
    // Hidden again while the backend answered: this focus is over, and
    // resuming would read previews into a window no longer on screen.
    if (hides !== nativeHides) return;
    if (returned) {
      // Shown again after a native hide that left the showing open: read the
      // selected row's preview again.
      resumePreviews();
      // The shortcut from another app focuses the window, not a control. Text
      // still marked in the preview keeps its selection, which focusing the
      // search box would drop.
      if (document.activeElement === document.body && textSelectionIn(rootEl) === undefined)
        searchBox?.focus();
      return;
    }
    endPaletteSession();
    cancelPendingQuery();
    closePasteFormatPicker();
    closeEntryContextMenu();
    forgetActionResult();
    handleHidden();
    handleShown();
  };

  const resumePreviews = (): void => {
    if (previewActive) return;
    previewActive = true;
    previewShowing += 1;
  };
  const handleShown = (): void => {
    resumePreviews();
    // Neither a preview nor the row under a pointer that has not moved yet is
    // the user's doing.
    floating.reset();
    joinWithoutRoom = false;
    pointerAtRest();
    // The cursor starts back at the top, away from any range left from the
    // previous showing, so the next Shift+↑/↓ anchors afresh.
    endKeyboardRange();
    clearFormatNotice();
    interactedSinceShown = false;
    let listed: Promise<unknown>;
    const reopen = takeReopenMode();
    const showing = currentShowing();
    // Held until the backend says how it placed this showing (see
    // `alignToPointer`); a centred one is released as soon as it answers.
    placementPending = isTauri() ? showing : undefined;
    pressBeganUnplaced = false;
    if (reopen === 'fresh') {
      clearFilters();
      clearMultiSelect();
      setFiltersRetained(false);
      previewExpanded = false;
      listed = runQuery('', { cursorToTop: true });
    } else {
      setFiltersRetained(hasActiveFilters());
      listed = resumePendingQuery();
    }
    resultList?.scrollToTop();
    searchBox?.focusAndSelect();
    fitToRows(paletteRowCount, true);
    if (compactLayout && isTauri()) {
      // Every showing starts with the list alone, centred like the split
      // layout; the preview opens beside it from there. A full-width preview
      // left open would hide the list behind a different entry now that the
      // cursor is back at the top.
      paneOpenedForSelection = false;
      previewExpanded = false;
      fittedCompact = true;
      listed = Promise.all([listed, fitCompact(true)]);
    }
    const atPointer = isTauri() ? placedAtPointer(showing) : Promise.resolve(false);
    void atPointer.then((at) => at || settlePlacement(showing));
    void listed.then(
      () => alignToPointer(showing, atPointer),
      () => settlePlacement(showing),
    );
  };
  // Hiding ends the palette session, and with it any action run: closing
  // the action menu cancels a stream, fences a pending quick action, and
  // clears its work area, so a result from this session cannot reappear (or be
  // remembered late) after the user dismissed the palette.
  const handleHidden = (): void => {
    // A palette kept open stays up while the user works elsewhere, action
    // menu included.
    if (keepOpenState.kept) return;
    actionsOpen = false;
    actionsReturnFocus = null;
    if (compactLayout) floating.reset();
    stopPreviews();
  };
  // No entry body stays in memory while the palette is hidden, and none is
  // read until it shows again.
  const stopPreviews = (): void => {
    previewActive = false;
    floating.intent.dropAutomatic();
    clearTextSelectionIn(rootEl);
    resetPreview();
    resetCombinedPreview();
  };
  // The window was really hidden — the shortcut, the tray, Settings opening
  // over it. A palette kept open ignores `blur` (the user may only have
  // clicked into another app), so this native notice is what stops its
  // previews; the rest of the showing is left for the next focus to sort out.
  // Counts native hides, so a focus still waiting on the backend can tell the
  // window was hidden meanwhile.
  let nativeHides = 0;
  onMount(() =>
    subscribe(TAURI_EVENTS.paletteHidden, () => {
      nativeHides += 1;
      stopPreviews();
    }),
  );
  onMount(() => {
    window.addEventListener('focus', handleFocus);
    window.addEventListener('blur', handleHidden);
    window.addEventListener('keydown', noteInteraction, true);
    window.addEventListener('mousedown', noteInteraction, true);
    window.addEventListener('click', holdRowClick, true);
    window.addEventListener('mousemove', noteInteraction, true);
    window.addEventListener('wheel', noteInteraction, true);
    return () => {
      window.removeEventListener('focus', handleFocus);
      window.removeEventListener('blur', handleHidden);
      window.removeEventListener('keydown', noteInteraction, true);
      window.removeEventListener('mousedown', noteInteraction, true);
      window.removeEventListener('click', holdRowClick, true);
      window.removeEventListener('mousemove', noteInteraction, true);
      window.removeEventListener('wheel', noteInteraction, true);
    };
  });
</script>

{#snippet previewContent()}
  {#if selectedRows.length > 0}
    <CombinedPreview rows={selectedRows} />
  {:else}
    <PreviewPane
      item={previewed}
      preview={previewLanded ? previewState.preview : undefined}
      loading={previewLanded ? previewState.loadingVisible : false}
      errorMessage={previewLanded ? previewState.errorMessage : undefined}
      expanded={previewExpanded}
      tight={!compactPaneOpen && paletteRowCount <= 4}
      expandedLoading={previewState.expandedLoading}
      expandedErrorMessage={previewState.expandedErrorMessage}
      onExpandBody={openFullBody}
      onRetry={() => void retryPreview()}
      onCopy={
        multiSelectState.selected.size > 0 ? undefined : (id: string) => copyEntryKeepingPalette(id)
      }
      onToggleExpand={() => void setPreviewExpanded(!previewExpanded)}
      onEdit={multiSelectState.selected.size > 0 ? undefined : openActionsWith}
      bind:enterOpensUrl={previewEnterOpensUrl}
      bind:urlConfirmOpen={previewUrlConfirmOpen}
      query={searchState.appliedQuery}
      bindings={paletteBindings}
    />
  {/if}
{/snippet}

<div class="root" bind:this={rootEl}>
  <PaletteStage
    staged={compactLayout}
    listHeight={paletteHeight}
    open={compactPaneOpen && !previewExpanded}
    rowCenter={previewedRowCenter}
    anchorKey={floatingAnchor}
    content={floatingContent}
    sizing={floatingSizing}
    inert={clearConfirmOpen || pasteFormatPickerState.open}
    onNoRoom={openPreviewOverList}
    onMoved={() => {
      joinWithoutRoom = false;
      floating.intent.withhold(false);
    }}
    preview={previewContent}
  >
    <section
      class="palette"
      class:narrow
      inert={compactPaneOpen && previewUrlConfirmOpen}
      style="--palette-row-count: {paletteRowCount}; --palette-row-height: {ROW_HEIGHT_PX}px"
      bind:clientWidth={paletteWidth}
      bind:offsetHeight={paletteHeight}
      bind:this={paletteEl}
    >
      <SearchBox
        bind:this={searchBox}
        value={searchState.query}
        onInput={handleInput}
        listboxId={RESULT_LISTBOX_ID}
        {activeDescendantId}
        onDragStart={() => void startDrag()}
      >
        {#snippet trailing()}
          <button
            type="button"
            class="header-tool keep-open"
            class:active={keepOpenState.kept}
            data-testid="palette-keep-open"
            aria-label={t.palette.hints.keepOpen}
            aria-pressed={keepOpenState.kept}
            {@attach tooltip(() => keepOpenTooltip)}
            onclick={() => void toggleKeepOpen()}
          >
            <Icon name="keep-open" size={18} />
          </button>
          <FilterMenu compact={compactLayout} />
          <button
            type="button"
            class="header-tool"
            data-testid="palette-open-settings"
            aria-label={t.palette.hints.settings}
            {@attach tooltip(() => t.palette.hints.settings)}
            onclick={openSettings}
          >
            <Icon name="settings" size={18} />
          </button>
        {/snippet}
      </SearchBox>
      <FilterChips onEmptied={() => searchBox?.focus()} />
      <div
        bind:this={bodyEl}
        class="body"
        class:single-column={!showPreviewPane && !previewExpanded}
        class:preview-only={previewExpanded}
      >
        {#if !previewExpanded}
          {#if searchState.results.length === 0}
            <SearchEmptyState
              query={searchState.query}
              filtered={hasActiveFilters()}
              loading={searchState.loading}
              errorMessage={searchState.errorMessage}
              capturePaused={!captureEnabled()}
              canSearchFullHistory={canSearchFullHistory()}
              fullHistory={searchState.fullHistory}
              onRetry={() => void runQuery(searchState.query)}
              onClearSearch={clearSearch}
              onSearchFullHistory={startFullHistorySearch}
            />
          {:else}
            <ResultList
              bind:this={resultList}
              items={searchState.results}
              selectedIndex={searchState.selectedIndex}
              appliedQuery={searchState.appliedQuery}
              multiSelected={multiSelectState.selected}
              {joinOrder}
              rangeStart={multiSelectState.anchor}
              {multiToggleKeys}
              locked={actionsOpen}
              onSelect={handleSelect}
              onHover={handleHover}
              onConfirm={handleConfirm}
              onTogglePin={handleTogglePin}
              onContextMenu={handleContextMenu}
              onToggleMulti={handleToggleMulti}
              canLoadMore={canLoadMoreResults()}
              limitReached={resultLimitReached()}
              paged={searchState.paged}
              loadFailed={searchState.pageFailed}
              onLoadMore={() => void loadMoreResults()}
              onVisibleRows={noteVisibleRows}
              canSearchFullHistory={canSearchFullHistory()}
              onSearchFullHistory={startFullHistorySearch}
              listboxId={RESULT_LISTBOX_ID}
              compact={showPreviewPane}
              pinnedCount={searchState.pinned.length}
              pinnedExpanded={searchState.pinnedExpanded}
              pinnedShown={visiblePinnedCount()}
              onShowAllPins={handleShowAllPins}
              pinnedCapped={searchState.pinned.length >= MAX_LISTED_PINS}
              pinnedHeld={pinnedSectionHeld()}
              onTogglePinned={handleTogglePinned}
            />
          {/if}
        {/if}
        <!-- With the side pane hidden (turned off, or a narrow window) the
         open-preview chord shows the combined preview full width instead. -->
        {#if showPreviewPane || previewExpanded}
          {@render previewContent()}
        {/if}
      </div>
      <!-- Kept mounted (it renders nothing while closed) so that toggling `open`
       off can cancel any in-flight AI run and reset its work area. Placed on
       the palette rather than in the body: the menu anchors over the footer
       and the work view covers the whole frame. -->
      <ActionInspector
        open={actionsOpen}
        target={selected}
        sourceText={previewLanded ? previewState.preview?.previewText : undefined}
        sourceTruncated={previewLanded && previewState.preview?.metadata.truncated === true}
        matchesToggle={matchesActionsToggle}
        startWith={actionsStart}
        onClose={() => void closeActions()}
      />
      {#if clearConfirmOpen}
        <ClearHistoryConfirmDialog
          labels={t.palette.clearHistory}
          onCleared={afterClearHistory}
          onClose={() => (clearConfirmOpen = false)}
        />
      {/if}
      {#if pasteFormatPickerState.open}
        <PasteFormatPicker />
      {/if}
      {#if entryContextMenuState.open}
        <EntryContextMenu onOpenActions={openActionsForEntry} />
      {/if}
      <p class="sr-only" role="status" data-testid="palette-announcer">{announcement}</p>
      <StatusBar
        entryCount={searchState.results.length}
        fullHistory={searchState.fullHistory && searchState.results.length > 0}
        loading={searchState.loading}
        errorMessage={searchState.errorMessage ?? settingsState.errorMessage}
        selectedCount={multiSelectState.selected.size}
        selectionLimit={multiSelectState.limitReached ? MAX_MULTI_SELECTION : undefined}
        bindings={paletteBindings}
        enterOpensUrl={previewExpanded && previewEnterOpensUrl}
        onOpenActions={toggleActions}
        onPasteSelection={pasteSelectionFromBar}
        selectionLeftOut={selectionCounts.leftOut}
        combinableCount={selectionCounts.combinable}
        combineBlocked={selectionBlocked}
        explainBlocked={!previewShown}
        onCopySelection={() => void copySelectionFromBar()}
        onClearSelection={clearSelectionFromBar}
        onOpenPreview={
          compactLayout || !showPreviewPane || previewExpanded
            ? () => void togglePreviewFromControl()
            : undefined
        }
        previewExpanded={previewExpanded || compactPaneOpen}
        compact={compactLayout}
      />
    </section>
  </PaletteStage>
</div>

<style>
  /* The window is transparent and undecorated, so the palette draws its own
     frame: rounded corners and a hairline edge that keeps it apart from a dark
     wallpaper. The shared tokens are remapped onto the palette's own surface
     colours for this subtree only, so the Settings window keeps its look. */
  .root {
    height: 100%;
  }
  .palette {
    --bg: var(--palette-bg);
    --fg: var(--palette-fg);
    --muted: var(--palette-muted);
    --border: var(--palette-divider);
    --bg-selected: var(--palette-selected);
    position: relative;
    display: flex;
    flex-direction: column;
    height: 100%;
    overflow: hidden;
    border: 1px solid var(--palette-frame-border);
    border-radius: 16px;
    background: var(--bg);
    color: var(--fg);
  }
  .header-tool {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 30px;
    height: 30px;
    padding: 0;
    border: none;
    border-radius: 7px;
    background: transparent;
    color: var(--muted);
    cursor: pointer;
  }
  .header-tool:hover {
    background: color-mix(in srgb, var(--fg) 8%, transparent);
    color: var(--fg);
  }
  .header-tool.keep-open.active {
    background: color-mix(in srgb, var(--accent, #6c8dff) 18%, transparent);
    color: var(--accent, #6c8dff);
  }
  .header-tool:focus-visible {
    outline: 2px solid var(--accent, #6c8dff);
    outline-offset: 1px;
  }
  .body {
    display: flex;
    flex: 1;
    min-height: 0;
    border-top: 1px solid var(--border);
  }
  .body.single-column :global(.result-list) {
    flex: 1;
  }
  .body.preview-only :global(.preview-pane),
  .body.preview-only :global(.combined-preview) {
    flex: 1;
    width: auto;
  }
  .sr-only {
    position: absolute;
    width: 1px;
    height: 1px;
    margin: -1px;
    padding: 0;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
    border: 0;
  }
</style>
