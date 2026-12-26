<script lang="ts">
  import { onDestroy, onMount, untrack } from 'svelte';

  import { swallowHeldKeyRepeats } from '../lib/dialogFocus';
  import { messages } from '../lib/i18n/index.svelte';
  import { menuStepChord } from '../lib/keybindings';
  import { combineCounts } from '../stores/combine.svelte';
  import { closeEntryContextMenu, entryContextMenuState } from '../stores/entryContextMenu.svelte';
  import { currentPaletteBindings } from '../stores/paletteBindings.svelte';
  import {
    copyEntriesByIds,
    copyEntryById,
    deleteEntriesByIds,
    deleteEntryById,
    openPasteFormatPickerFor,
    combineBlockedMessage,
    pasteEntriesByIds,
    pasteEntryById,
    togglePinEntry,
  } from '../stores/searchActions';
  import {
    clearMultiSelect,
    multiSelectState,
    toggleMultiSelect,
  } from '../stores/searchMultiSelect.svelte';
  import { searchState } from '../stores/searchQuery.svelte';
  import { settingsState } from '../stores/settings.svelte';
  import Icon, { type IconName } from './Icon.svelte';

  type Props = {
    // Opening the action inspector docks a right-panel that lives in `Palette`
    // state, so the inspector row hands back to the parent rather than driving
    // it from here. The id is the captured single target.
    onOpenActions: (id: string) => void;
  };

  const { onOpenActions }: Props = $props();

  const t = $derived(messages());
  const autoPaste = $derived(settingsState.settings?.autoPasteEnabled !== false);

  type MenuRow =
    | { kind: 'separator'; key: string }
    | {
        kind: 'item';
        key: string;
        label: string;
        icon: IconName;
        // Destroys data: painted in the danger colour.
        danger?: boolean;
        run: () => void;
        // Shown but not runnable; the reason is shown under the label and as
        // the row's tooltip.
        disabledReason?: string | undefined;
      };

  // The menu acts on the id(s) captured when it opened (see the store), never
  // on the live selection. Multiple ids only ever occur when the right-clicked
  // row was part of the multi-selection, so the multi rows mirror exactly what
  // a multi Enter / click already supports today: combined copy and bulk
  // delete. A single target gets the full per-entry surface.
  const rows = $derived.by((): MenuRow[] => {
    // Snapshot the captured ids into the row closures so they survive the
    // store being cleared on close and never re-read the live selection.
    const ids = [...entryContextMenuState.targetIds];
    if (ids.length === 0) return [];
    if (ids.length > 1) {
      // The combined rows count (and run) only what the join takes; delete
      // counts the whole selection.
      const listed = new Set(ids);
      const counts = combineCounts(searchState.results.filter((r) => listed.has(r.id)));
      const blocked = combineBlockedMessage(ids);
      return [
        {
          kind: 'item',
          key: 'paste',
          label: autoPaste
            ? t.palette.hints.pasteCombined(counts.combinable)
            : t.palette.hints.copyCombinedAndReturn(counts.combinable),
          icon: 'clipboard',
          run: () => void pasteEntriesByIds(ids),
          disabledReason: blocked,
        },
        {
          kind: 'item',
          key: 'copy',
          label: t.palette.hints.copyCombined(counts.combinable),
          icon: 'copy',
          run: () => void copyEntriesByIds(ids),
          disabledReason: blocked,
        },
        {
          kind: 'item',
          key: 'clearSelection',
          label: t.contextMenu.clearSelection,
          icon: 'close',
          run: clearMultiSelect,
        },
        { kind: 'separator', key: 'sep-multi' },
        {
          kind: 'item',
          key: 'delete',
          label: t.contextMenu.deleteCount(ids.length),
          icon: 'trash',
          danger: true,
          run: () => void deleteEntriesByIds(ids),
        },
      ];
    }
    const id = ids[0]!;
    // Read when the menu opens: its rows describe the selection as it was.
    const inSelection = untrack(() => multiSelectState.selected.has(id));
    const pinned = entryContextMenuState.primaryPinned;
    const single: MenuRow[] = [
      {
        kind: 'item',
        key: 'paste',
        label: autoPaste ? t.contextMenu.paste : t.contextMenu.copyAndReturn,
        icon: 'clipboard',
        run: () => void pasteEntryById(id),
      },
      {
        kind: 'item',
        key: 'copy',
        label: t.contextMenu.copy,
        icon: 'copy',
        run: () => void copyEntryById(id),
      },
    ];
    // Only offer "paste as…" when the entry can actually be pasted more than one
    // way; otherwise it would either duplicate plain Paste or (worse) try a
    // format the entry can't produce. When shown, it always opens the picker.
    if (entryContextMenuState.offersFormatChoice) {
      single.push({
        kind: 'item',
        key: 'pasteAs',
        label: autoPaste ? t.contextMenu.pasteAs : t.contextMenu.copyAs,
        icon: 'layers',
        run: () => void openPasteFormatPickerFor(id),
      });
    }
    single.push(
      {
        kind: 'item',
        key: 'pin',
        label: pinned ? t.contextMenu.unpin : t.contextMenu.pin,
        icon: 'pin',
        run: () => void togglePinEntry({ id, pinned }),
      },
      // Mouse entry to multi-select: the row joins (or starts) the selection,
      // and the checkboxes that appear show how to add more. A row that is
      // the whole selection on its own offers to leave it instead — adding it
      // again would toggle it off.
      inSelection
        ? {
            kind: 'item',
            key: 'removeFromSelection',
            label: t.contextMenu.removeFromSelection,
            icon: 'close',
            run: () => {
              if (multiSelectState.selected.has(id)) toggleMultiSelect(id);
            },
          }
        : {
            kind: 'item',
            key: 'addToSelection',
            label: t.contextMenu.addToSelection,
            icon: 'check-circle',
            run: () => {
              // The row may have left the list while the menu was open; a
              // selection only ever holds rows the user can see.
              if (
                !multiSelectState.selected.has(id) &&
                searchState.results.some((r) => r.id === id)
              ) {
                toggleMultiSelect(id);
              }
            },
          },
      { kind: 'separator', key: 'sep-actions' },
      {
        kind: 'item',
        key: 'actions',
        label: t.contextMenu.actions,
        icon: 'command',
        run: () => onOpenActions(id),
      },
      { kind: 'separator', key: 'sep-delete' },
      {
        kind: 'item',
        key: 'delete',
        label: t.contextMenu.delete,
        icon: 'trash',
        danger: true,
        run: () => void deleteEntryById(id),
      },
    );
    return single;
  });

  let panelEl: HTMLDivElement | undefined = $state();

  // Start at the raw click point; the clamp effect corrects this the moment the
  // panel has a measurable size so the menu never spills past the small,
  // fixed-size palette window.
  let left = $state(entryContextMenuState.x);
  let top = $state(entryContextMenuState.y);
  const EDGE_MARGIN = 6;
  $effect(() => {
    const x = entryContextMenuState.x;
    const y = entryContextMenuState.y;
    const el = panelEl;
    if (!el) {
      left = x;
      top = y;
      return;
    }
    // The palette fills the window except in the compact layout, where it is
    // the frame the menu is laid out in.
    const frame = el.closest('.stage.staged > .palette')?.getBoundingClientRect();
    const { width, height } = frame ?? { width: window.innerWidth, height: window.innerHeight };
    const maxLeft = width - el.offsetWidth - EDGE_MARGIN;
    const maxTop = height - el.offsetHeight - EDGE_MARGIN;
    left = Math.max(EDGE_MARGIN, Math.min(x - (frame?.left ?? 0), maxLeft));
    top = Math.max(EDGE_MARGIN, Math.min(y - (frame?.top ?? 0), maxTop));
  });

  const itemButtons = (): HTMLButtonElement[] =>
    panelEl ? Array.from(panelEl.querySelectorAll<HTMLButtonElement>('.item:not(:disabled)')) : [];

  const focusItem = (index: number): void => {
    const els = itemButtons();
    if (els.length === 0) return;
    const wrapped = ((index % els.length) + els.length) % els.length;
    els[wrapped]?.focus();
  };

  // Land focus on the menu the instant it mounts so it owns the keyboard:
  // Escape then routes into `onKeydown` (which swallows it) instead of bubbling
  // to the window handlers, where App.svelte's Escape listener would otherwise
  // hide the whole palette. Focus synchronously in the mount effect — a
  // deferred focus loses the race to the search input in the webview. Mirrors
  // PasteFormatPicker. Tracking `targetIds` also re-focuses the first item when
  // an outside right-click re-targets the menu to another row (the row set, and
  // so the buttons, can change), keeping the keyboard owned across the move.
  $effect(() => {
    void entryContextMenuState.targetIds;
    focusItem(0);
  });

  // All navigation is handled and swallowed here. The palette routes
  // arrows / Enter / Escape at the window level, so an un-stopped keystroke
  // would leak out and move the result selection, paste, or hide the palette.
  // Enter on a row runs it and closes the menu, and Escape closes it. If the
  // key is still held then, its auto-repeat must not carry on into the
  // palette, where Enter pastes and Escape hides the window. Only repeats
  // are swallowed, so a key that is not held is unaffected.
  onDestroy(() => {
    swallowHeldKeyRepeats('Enter');
    swallowHeldKeyRepeats('Escape');
  });

  const onKeydown = (event: KeyboardEvent): void => {
    const els = itemButtons();
    const current = els.findIndex((el) => el === document.activeElement);
    // The list's other step chords (Ctrl+N / Ctrl+P on macOS) step like ↓ / ↑.
    const step = menuStepChord(event, currentPaletteBindings());
    const key = step === 'next' ? 'ArrowDown' : step === 'prev' ? 'ArrowUp' : event.key;
    switch (key) {
      case 'ArrowDown':
        event.preventDefault();
        event.stopPropagation();
        focusItem(current + 1);
        break;
      case 'ArrowUp':
        event.preventDefault();
        event.stopPropagation();
        focusItem(current - 1);
        break;
      case 'Home':
        event.preventDefault();
        event.stopPropagation();
        focusItem(0);
        break;
      case 'End':
        event.preventDefault();
        event.stopPropagation();
        focusItem(els.length - 1);
        break;
      case 'Escape':
        event.preventDefault();
        event.stopPropagation();
        closeEntryContextMenu();
        break;
      default:
        // Swallow everything else too (Enter/Space activate the focused row via
        // the button's own click) so a remapped palette chord can't fire while
        // the menu owns the keyboard.
        event.stopPropagation();
    }
  };

  const runRow = (run: () => void): void => {
    // The row closures captured their target id by value when `rows` was
    // derived, so closing the menu first (which clears the store) is safe.
    run();
    closeEntryContextMenu();
  };

  // Dismissal lives on document-level capture listeners rather than a backdrop
  // element: a backdrop would swallow the right-click that should move the menu
  // to another row. Capture runs before the row's own bubble handler, so an
  // outside right-click closes this menu and the row handler immediately
  // re-opens it at the new spot. Inside clicks are ignored so item buttons
  // still activate.
  const onDocPointerDown = (event: PointerEvent): void => {
    if (panelEl && event.target instanceof Node && panelEl.contains(event.target)) return;
    closeEntryContextMenu();
  };
  const onDocContextMenu = (event: MouseEvent): void => {
    // Suppress the native webview menu for as long as ours is open.
    event.preventDefault();
    if (panelEl && event.target instanceof Node && panelEl.contains(event.target)) return;
    closeEntryContextMenu();
  };
  onMount(() => {
    document.addEventListener('pointerdown', onDocPointerDown, true);
    document.addEventListener('contextmenu', onDocContextMenu, true);
    return () => {
      document.removeEventListener('pointerdown', onDocPointerDown, true);
      document.removeEventListener('contextmenu', onDocContextMenu, true);
    };
  });
</script>

<div
  bind:this={panelEl}
  class="context-menu"
  role="menu"
  aria-label={t.contextMenu.label}
  tabindex="-1"
  style="left: {left}px; top: {top}px;"
  onkeydown={onKeydown}
>
  {#each rows as row (row.key)}
    {#if row.kind === 'separator'}
      <div class="separator" role="separator"></div>
    {:else}
      <button
        type="button"
        class="item"
        class:danger={row.danger}
        role="menuitem"
        data-testid={`context-menu-${row.key}`}
        disabled={row.disabledReason !== undefined}
        title={row.disabledReason}
        aria-labelledby={`context-menu-label-${row.key}`}
        aria-describedby={
          row.disabledReason !== undefined ? `context-menu-reason-${row.key}` : undefined
        }
        onclick={() => runRow(row.run)}
      >
        <span class="glyph" aria-hidden="true"><Icon name={row.icon} size={15} /></span>
        <span class="text">
          <span class="label" id={`context-menu-label-${row.key}`}>{row.label}</span>
          {#if row.disabledReason !== undefined}
            <span class="reason" id={`context-menu-reason-${row.key}`}>{row.disabledReason}</span>
          {/if}
        </span>
      </button>
    {/if}
  {/each}
</div>

<style>
  /* Drawn like the action inspector's menu: the palette's raised pane
     surface, a hairline frame and full-width rows with a leading glyph. */
  .context-menu {
    position: fixed;
    z-index: 40;
    display: flex;
    flex-direction: column;
    gap: 1px;
    min-width: 184px;
    max-width: min(288px, calc(100% - 12px));
    /* Never taller than the window: a long menu in a short (compact)
       palette scrolls instead of running off the bottom. */
    max-height: calc(100% - 12px);
    overflow-y: auto;
    padding: 5px;
    border: 1px solid var(--palette-frame-border);
    border-radius: 10px;
    background: var(--palette-pane-bg);
    color: var(--fg);
    box-shadow: 0 12px 32px rgba(0, 0, 0, 0.32);
  }
  .context-menu:focus {
    outline: none;
  }
  .item {
    display: flex;
    flex: none;
    align-items: center;
    gap: 9px;
    width: 100%;
    min-height: 30px;
    padding: 4px 10px 4px 8px;
    border: none;
    border-radius: 6px;
    background: transparent;
    color: var(--fg);
    font: inherit;
    font-size: 13px;
    line-height: 1.35;
    text-align: left;
    cursor: pointer;
  }
  .glyph {
    display: inline-flex;
    flex: none;
    color: var(--fg-secondary);
  }
  .text {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
  }
  .label {
    overflow-wrap: anywhere;
  }
  .reason {
    color: var(--fg-secondary);
    font-size: 12px;
    line-height: 1.35;
    overflow-wrap: anywhere;
  }
  .item:hover:not(:disabled) {
    background: var(--palette-hover);
  }
  /* The focused row is the menu's selection, painted like the palette's
     selected result; hover only tints. */
  .item:focus {
    outline: none;
    background: var(--palette-selected);
  }
  .item:focus .glyph {
    color: var(--fg);
  }
  .item.danger,
  .item.danger .glyph {
    color: var(--danger);
  }
  .item.danger:focus {
    background: color-mix(in srgb, var(--danger) 16%, var(--palette-pane-bg));
  }
  .item:disabled {
    cursor: default;
  }
  .item:disabled .label,
  .item:disabled .glyph {
    opacity: 0.45;
  }
  /* Forced colours flatten the selection fill, so mark the focused row
     with a system-coloured outline instead. */
  @media (forced-colors: active) {
    .item:focus {
      outline: 2px solid Highlight;
      outline-offset: -2px;
    }
  }
  .separator {
    flex: none;
    height: 1px;
    margin: 4px 8px;
    background: var(--palette-divider);
  }
</style>
