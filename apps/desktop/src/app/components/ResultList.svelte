<script lang="ts">
  import { tick, untrack } from 'svelte';

  import { messages } from '../lib/i18n/index.svelte';
  import { ROW_HEIGHT_PX, rowSlots, rowWindow } from '../lib/listWindow';
  import { movedByHand } from '../lib/pointerMotion';
  import type { SearchResultDto } from '../lib/types';
  import Icon from './Icon.svelte';
  import ResultItem, { resultOptionId } from './ResultItem.svelte';

  type Props = {
    items: SearchResultDto[];
    selectedIndex: number;
    // The query the current `items` were produced for (searchState.appliedQuery,
    // not the live keystroke query). Used to tell a brand-new search (scroll to
    // the top of the fresh list) apart from a same-query refresh such as a pin
    // toggle or delete (leave the scroll position mostly untouched), and forwarded to
    // each row as the query its match highlight is computed against.
    appliedQuery?: string;
    onSelect: (index: number) => void;
    // The pointer was moved over a row. Selects the row unless given.
    onHover?: ((index: number, event: MouseEvent) => void) | undefined;
    onConfirm: (index: number, event?: MouseEvent) => void;
    onTogglePin?: (index: number) => void;
    onContextMenu?: (index: number, event: MouseEvent) => void;
    onToggleMulti?: (index: number) => void;
    multiSelected?: ReadonlySet<string>;
    // Place of each joined row in the combined copy / paste, by entry id.
    joinOrder?: ReadonlyMap<string, number>;
    // The row a Shift+click extends the selection from.
    rangeStart?: string | undefined;
    // Keys that toggle the highlighted row's selection, for its checkbox.
    multiToggleKeys?: string | undefined;
    emptyMessage?: string;
    // The action inspector owns the right column: the list becomes a reference
    // surface (selected row lifted, the rest receded) rather than a live,
    // hover-driven list. Purely visual — the palette gates hover selection.
    locked?: boolean;
    // `canLoadMore` means further rows can be read past the ones listed;
    // `limitReached` means the list ends before the matches do, so the footer
    // suggests narrowing the search instead of offering more rows.
    canLoadMore?: boolean;
    limitReached?: boolean;
    // A further page was read for this list. Keeps the footer (and its live
    // region) mounted at the end of it, so the final count is still announced.
    paged?: boolean;
    // The last attempt to read further rows failed. They are then read only
    // when asked for, not again on every scroll.
    loadFailed?: boolean;
    // Called when the user nears the end of the list, and by the button there.
    onLoadMore?: () => void;
    // The rows in or close to view changed, as indices into `items`.
    onVisibleRows?: (first: number, end: number) => void;
    // The list came from the fast search for a typed query: a footer offers
    // re-running it over the whole history for an entry the list misses.
    canSearchFullHistory?: boolean;
    onSearchFullHistory?: () => void;
    // DOM id of the listbox, referenced by the search combobox.
    listboxId?: string;
    // Forwarded to every row: see `ResultItem`'s `compact`.
    compact?: boolean;
    // Size of the pin section of a sectioned recent listing (0: no section).
    // A header above the list folds and unfolds it; while `pinnedExpanded`,
    // the first `pinnedShown` items are pins and a heading separates them from
    // the history. Pins past `pinnedShown` are listed on request.
    pinnedCount?: number;
    pinnedExpanded?: boolean;
    pinnedShown?: number;
    onShowAllPins?: () => void;
    // The section holds as many pins as the backend lists; an open section
    // says so and points to search for the rest.
    pinnedCapped?: boolean;
    // The open section cannot fold because the multi-selection holds one of
    // its pins; the header says why instead of folding.
    pinnedHeld?: boolean;
    onTogglePinned?: () => void;
  };

  const {
    items,
    selectedIndex,
    appliedQuery,
    onSelect,
    onHover = (index: number) => {
      if (index !== selectedIndex) onSelect(index);
    },
    onConfirm,
    onTogglePin,
    onContextMenu,
    onToggleMulti,
    multiSelected,
    joinOrder,
    rangeStart,
    multiToggleKeys,
    emptyMessage,
    locked = false,
    canLoadMore = false,
    limitReached = false,
    paged = false,
    loadFailed = false,
    onLoadMore,
    onVisibleRows,
    canSearchFullHistory = false,
    onSearchFullHistory,
    listboxId,
    compact = false,
    pinnedCount = 0,
    pinnedExpanded = false,
    pinnedShown = 0,
    onShowAllPins,
    pinnedCapped = false,
    pinnedHeld = false,
    onTogglePinned,
  }: Props = $props();

  const pinnedCapNoteId = $props.id();
  const pinnedHeldNoteId = `${pinnedCapNoteId}-held`;
  const headerHeld = $derived(pinnedExpanded && pinnedHeld);
  const headerDescribedBy = $derived(
    [
      pinnedExpanded && pinnedCapped ? pinnedCapNoteId : undefined,
      headerHeld ? pinnedHeldNoteId : undefined,
    ]
      .filter((id) => id !== undefined)
      .join(' ') || undefined,
  );

  const visiblePins = $derived(pinnedExpanded ? pinnedShown : 0);
  const hiddenPins = $derived(pinnedExpanded ? pinnedCount - pinnedShown : 0);
  // The page-limit footer counts the history page, not the pins above it.
  const pageCount = $derived(items.length - visiblePins);

  const t = $derived(messages());

  // Hover selects a row only when the pointer really moves over it: acting on
  // content that moved under a resting pointer (an arrow-key scroll, a capture
  // landing at the top) would swap the keyboard's selection for whatever row
  // happens to sit under the cursor.
  const handleHover = (index: number, event: MouseEvent): void => {
    // A held button is a drag, such as marking text in the preview: crossing
    // the list with it must not move the cursor and swap that text away.
    if (event.buttons !== 0 || !movedByHand(event)) return;
    onHover(index, event);
  };

  const effectiveEmpty = $derived(emptyMessage ?? t.palette.empty);

  let listEl: HTMLDivElement | undefined = $state();

  // Only the rows near the viewport are in the DOM (see `lib/listWindow`). Two
  // more are always there: the selected row, which `aria-activedescendant`
  // names and DOM focus may be on, and the first history row, which carries
  // the heading below the pins.
  let scrollOffset = $state(0);
  let viewportHeight = $state(0);
  const syncWindow = (): void => {
    if (listEl) scrollOffset = listEl.scrollTop;
  };
  const visibleWindow = $derived(rowWindow(scrollOffset, viewportHeight, items.length));
  const firstVisible = $derived(visibleWindow.first);
  const endVisible = $derived(visibleWindow.end);
  const layout = $derived(
    rowSlots({ first: firstVisible, end: endVisible }, items.length, [
      selectedIndex,
      ...(visiblePins > 0 ? [visiblePins] : []),
    ]),
  );
  const rendered = $derived(
    layout.slots.flatMap(({ index, gap }) => {
      const item = items[index];
      return item === undefined ? [] : [{ item, index, gap }];
    }),
  );
  const space = (rows: number): string | undefined =>
    rows > 0 ? `${rows * ROW_HEIGHT_PX}px` : undefined;

  $effect(() => {
    onVisibleRows?.(firstVisible, endVisible);
  });

  const rowElement = (index: number): HTMLElement | undefined => {
    const item = items[index];
    return (item && document.getElementById(resultOptionId(item.id))) ?? undefined;
  };
  const scrollToRow = (index: number): void => {
    rowElement(index)?.scrollIntoView({ block: 'nearest' });
    syncWindow();
  };

  // The palette being shown again starts at the newest entries. Moving the
  // cursor to row 0 only scrolls when the index changes, so a list scrolled
  // away with the cursor already on row 0 is reset here.
  // The row a reopen selects can sit below the pins, so it is brought back into
  // view after the jump: with few visible rows the top of the list alone would
  // leave the row Enter acts on out of sight.
  export const scrollToTop = (): void => {
    if (!listEl) return;
    listEl.scrollTop = 0;
    scrollToRow(selectedIndex);
  };

  // Remember what the previous effect run saw so this run can tell *why* it
  // fired — and only scroll when that reason warrants it:
  //   - a new query → jump to the top of the fresh result set;
  //   - keyboard navigation (cursor moved) → keep the moved cursor visible;
  //   - a same-query refresh (pin toggle, delete, clipboard capture) replaces
  //     the array but keeps the cursor on the selected entry → leave the
  //     scroll position put, unless the entry moved (a capture pushed it down,
  //     a pin floated it up), in which case scroll just far enough to keep the
  //     row the next Enter will act on in view.
  // Driving this off the data (cursor + query) instead of a shared
  // suppression flag keeps it race-free: a concurrent refresh can't strand the
  // viewport, because each run decides purely from what it currently sees.
  let lastAppliedQuery: string | undefined;
  let lastSelectedIndex = -1;
  $effect(() => {
    const index = selectedIndex;
    const currentQuery = appliedQuery;
    const queryChanged = currentQuery !== lastAppliedQuery;
    const indexMoved = index !== lastSelectedIndex;
    lastAppliedQuery = currentQuery;
    lastSelectedIndex = index;
    if (!listEl) return;
    const shouldScroll = queryChanged || indexMoved;
    if (!shouldScroll) return;
    // The first row scrolls all the way up so the pin section header above it
    // stays in view.
    if (index === 0) {
      listEl.scrollTop = 0;
      syncWindow();
      return;
    }
    scrollToRow(index);
  });

  // Further rows are read before the user reaches the end, by scrolling or
  // with the cursor. A list that was only just shown does neither, so a search
  // nobody reads through costs one page.
  // Declared after the scroll effect above, so a new query is judged from the top
  // of its list and not from where the previous one was scrolled to.
  const NEAR_END_ROWS = 15;
  $effect(() => {
    if (!canLoadMore || loadFailed || locked) return;
    const nearEnd = items.length - NEAR_END_ROWS;
    const lastInView = (scrollOffset + viewportHeight) / ROW_HEIGHT_PX;
    if (selectedIndex >= nearEnd || (scrollOffset > 0 && lastInView >= nearEnd)) {
      untrack(handleLoadMore);
    }
  });

  // Arrow navigation moves DOM focus with the selection once the user is in
  // the list; focus anywhere else, such as the search box, stays put. Whether a
  // row holds focus is read before the DOM updates, because the row losing the
  // selection may leave the DOM in the same update and take the focus with it.
  let rowHeldFocus = false;
  $effect.pre(() => {
    void selectedIndex;
    void items;
    const focused = document.activeElement;
    rowHeldFocus =
      (listEl?.contains(focused) ?? false) && focused?.matches('.result-item') === true;
  });
  $effect(() => {
    const index = selectedIndex;
    void items;
    if (!rowHeldFocus || locked) return;
    const row = rowElement(index);
    if (row !== document.activeElement) row?.focus({ preventScroll: true });
  });

  // When the last page arrives, the Show more button unmounts. If it held
  // focus, the browser would drop focus to the body and a following Enter would
  // reach the palette's confirm handler for whichever row was selected. Hand
  // focus to the first newly loaded row instead (focusing a row selects it), so
  // the keyboard user continues where the new rows start.
  let loadMoreFocused = false;
  let idsBeforeLoad: ReadonlySet<string> = new Set();
  const handleLoadMore = (): void => {
    idsBeforeLoad = new Set(items.map((item) => item.id));
    onLoadMore?.();
  };
  // Same for the pin section header, which unmounts when the last pin goes
  // (unpinned from elsewhere): hand focus to the highlighted row rather than
  // let an Enter meant for the header reach the palette from the body.
  let sectionToggleFocused = false;
  $effect(() => {
    if (pinnedCount > 0 || !sectionToggleFocused || !listEl) return;
    sectionToggleFocused = false;
    const active = document.activeElement;
    if (active !== null && active !== document.body) return;
    rowElement(selectedIndex)?.focus();
  });

  $effect(() => {
    if (canLoadMore || !loadMoreFocused || !listEl) return;
    loadMoreFocused = false;
    const active = document.activeElement;
    if (active !== null && active !== document.body) return;
    const firstNew = items.findIndex((item) => !idsBeforeLoad.has(item.id));
    void focusRow(firstNew >= 0 ? firstNew : selectedIndex);
  });

  // Focusing a row selects it. One outside the rendered window is selected
  // first, which renders it.
  const focusRow = async (index: number): Promise<void> => {
    if (!rowElement(index)) {
      onSelect(index);
      await tick();
    }
    rowElement(index)?.focus();
  };
</script>

<!-- The scroll container wraps the listbox so the page-limit footer can sit
     below the last row without becoming a non-option child of the listbox. -->
<div
  class="result-list"
  bind:this={listEl}
  bind:clientHeight={viewportHeight}
  onscroll={syncWindow}
>
  {#if pinnedCount > 0}
    <!-- Outside the listbox, which may only hold options. Arrow-up from the
         first history row opens the section too, so the keyboard never needs
         to reach this button. -->
    <div class="section-header">
      <button
        type="button"
        class={['section-toggle', { held: headerHeld }]}
        data-testid="pinned-section-toggle"
        aria-expanded={pinnedExpanded}
        aria-controls={listboxId}
        aria-describedby={headerDescribedBy}
        aria-disabled={headerHeld ? 'true' : undefined}
        title={headerHeld ? t.palette.pinnedSection.held : undefined}
        disabled={locked}
        onclick={onTogglePinned}
        onfocus={() => (sectionToggleFocused = true)}
        onblur={(event) => {
          if (event.relatedTarget !== null) sectionToggleFocused = false;
        }}
      >
        <span class="section-pin"><Icon name="pin" size={17} /></span>
        <span class="section-title">{t.palette.pinnedSection.title}</span>
        <span class="section-count">{pinnedCount.toLocaleString()}</span>
        <span class={['section-chevron', { open: pinnedExpanded }]}>
          <Icon name="chevron" size={14} />
        </span>
      </button>
      {#if hiddenPins > 0}
        <!-- Beside the pin header, so it reads as "the rest of the pins" and
             not as more history. Arrow-up from the newest history row lists
             them too. -->
        <button
          type="button"
          class="show-all-pins"
          data-testid="pinned-show-all"
          disabled={locked}
          onclick={onShowAllPins}
        >
          {t.palette.pinnedSection.showAll(hiddenPins)}
        </button>
      {/if}
    </div>
    {#if headerHeld}
      <span class="sr-only" id={pinnedHeldNoteId}>{t.palette.pinnedSection.held}</span>
    {/if}
    {#if pinnedExpanded && pinnedCapped}
      <p class="section-note" id={pinnedCapNoteId} data-testid="pinned-section-capped">
        {t.palette.pinnedSection.capped(pinnedCount)}
      </p>
    {/if}
  {/if}
  <!-- The highlighted row (the navigation cursor) is exposed through focus /
       the combobox's `aria-activedescendant`; `aria-selected` is reserved for
       the multi-selection, so the two never share one attribute. -->
  <div
    class="result-options"
    id={listboxId}
    role="listbox"
    aria-label={t.palette.resultsLabel}
    aria-multiselectable="true"
    style:padding-bottom={space(layout.tail)}
  >
    {#if items.length === 0}
      <p class="empty">{effectiveEmpty}</p>
    {:else}
      {#each rendered as { item, index, gap } (item.id)}
        {const headed = $derived(visiblePins > 0 && index === visiblePins)}
        {#if headed}
          <!-- Visual divider only: rows stay direct options of the listbox, and
               every pin row already reads as pinned. -->
          <div
            class="section-heading"
            aria-hidden="true"
            data-testid="history-section-heading"
            style:margin-top={space(gap)}
          >
            {t.palette.pinnedSection.history}
          </div>
        {/if}
        <ResultItem
          {item}
          {index}
          total={items.length}
          spaceBefore={headed ? undefined : space(gap)}
          selected={index === selectedIndex}
          marked={multiSelected?.has(item.id) ?? false}
          multiActive={(multiSelected?.size ?? 0) > 0}
          joinPosition={joinOrder?.get(item.id)}
          rangeStart={item.id === rangeStart}
          {multiToggleKeys}
          {compact}
          query={appliedQuery}
          {locked}
          {onSelect}
          onHover={handleHover}
          {onConfirm}
          {onTogglePin}
          {onContextMenu}
          {onToggleMulti}
        />
      {/each}
    {/if}
  </div>
  {#if items.length > 0 && (canLoadMore || limitReached || paged)}
    <div class="limit-notice">
      <!-- One persistent live region so each page's new count, and the switch
           to the cap notice, is announced. -->
      <span role="status">
        {loadFailed
          ? t.palette.resultLimit.loadFailed
          : canLoadMore
            ? t.palette.resultLimit.showing(pageCount)
            : limitReached
              ? t.palette.resultLimit.reached(pageCount)
              : t.palette.resultLimit.allShown(pageCount)}
      </span>
      {#if canLoadMore}
        <button
          type="button"
          class="load-more"
          disabled={locked}
          onclick={handleLoadMore}
          onfocus={() => (loadMoreFocused = true)}
          onblur={(event) => {
            // Removing the focused button may fire a blur with no target;
            // only a real move elsewhere clears the flag.
            if (event.relatedTarget !== null) loadMoreFocused = false;
          }}
        >
          {t.palette.resultLimit.showMore}
        </button>
      {/if}
    </div>
  {/if}
  {#if items.length > 0 && canSearchFullHistory && onSearchFullHistory}
    <div class="limit-notice full-history-notice">
      <span>{t.palette.emptyStates.notInResults}</span>
      <button
        type="button"
        class="load-more"
        disabled={locked}
        data-testid="result-list-full-history"
        onclick={onSearchFullHistory}
      >
        {t.palette.emptyStates.searchFullHistory}
      </button>
    </div>
  {/if}
</div>

<style>
  .result-list {
    flex: 1;
    overflow-y: auto;
    min-height: 0;
    /* Cap visible rows by --palette-row-count when set on a parent (Palette),
       at the fixed row height the rows themselves use, so the user can shrink
       the palette without every list hard-coding a height. */
    max-height: calc(var(--palette-row-count, 12) * var(--palette-row-height, 40px));
  }
  .section-header {
    display: flex;
    align-items: center;
    gap: 0.25rem;
    margin: 2px 6px 0;
  }
  .section-toggle {
    display: flex;
    flex: 1 1 auto;
    align-items: center;
    gap: 0.4rem;
    min-width: 0;
    /* The larger heading text takes its extra line height out of the
       padding, so the header stays the height it was. */
    padding: 0.2rem 0.6rem;
    border: none;
    border-radius: 6px;
    background: transparent;
    /* A step stronger than the muted grey, in either theme, since the
       header is a control as well as a label. */
    color: color-mix(in srgb, var(--muted) 65%, var(--fg));
    font: inherit;
    font-size: 0.9rem;
    text-align: left;
    cursor: pointer;
  }
  .section-toggle:hover:not(:disabled) {
    background: var(--palette-hover, rgba(255, 255, 255, 0.04));
    color: var(--fg);
  }
  .section-toggle:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .section-toggle:disabled,
  .section-toggle.held {
    cursor: default;
  }
  .section-toggle.held .section-chevron {
    opacity: 0.35;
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
  }
  /* The coloured, filled pin and the count pill stay visible while the
     section is folded, so the pins read as there even when out of the way. */
  .section-pin {
    display: inline-flex;
    color: var(--palette-pin, #d9b778);
  }
  .section-pin :global(svg path:first-child) {
    fill: currentColor;
  }
  .section-title {
    font-weight: 600;
  }
  .section-count {
    padding: 0 0.4rem;
    border-radius: 999px;
    background: color-mix(in srgb, var(--palette-pin, #d9b778) 18%, transparent);
    color: var(--fg);
    font-size: 0.8rem;
    font-variant-numeric: tabular-nums;
  }
  .section-chevron {
    display: inline-flex;
    transform: rotate(180deg);
    transition: transform 120ms ease;
  }
  .section-chevron.open {
    transform: none;
  }
  .section-note {
    margin: 0;
    padding: 0.1rem 1.1rem 0.3rem;
    color: var(--muted);
    font-size: 0.7rem;
  }
  .section-heading {
    padding: 0.35rem 1.1rem 0.1rem;
    color: color-mix(in srgb, var(--muted) 65%, var(--fg));
    font-size: 0.9rem;
    font-weight: 600;
  }
  .show-all-pins {
    flex: none;
    padding: 0.2rem 0.5rem;
    border: none;
    border-radius: 6px;
    background: transparent;
    color: var(--accent-soft, var(--accent));
    font: inherit;
    font-size: 0.8rem;
    font-weight: 500;
    cursor: pointer;
  }
  .show-all-pins:hover:not(:disabled) {
    background: var(--palette-hover, rgba(255, 255, 255, 0.04));
  }
  .show-all-pins:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .limit-notice {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: center;
    gap: 0.25rem 0.75rem;
    padding: 0.75rem 1rem;
    color: var(--muted);
    font-size: 0.75rem;
    text-align: center;
  }
  .full-history-notice {
    padding-top: 0.25rem;
  }
  .load-more {
    padding: 0.25rem 0.65rem;
    border: 1px solid var(--border-strong);
    border-radius: 5px;
    background: transparent;
    color: var(--fg);
    font: inherit;
    cursor: pointer;
  }
  .load-more:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .load-more:disabled {
    cursor: default;
    opacity: 0.5;
  }
  .empty {
    padding: 1.5rem 1rem;
    color: var(--muted, rgba(255, 255, 255, 0.4));
    font-size: 0.875rem;
    text-align: center;
  }
</style>
