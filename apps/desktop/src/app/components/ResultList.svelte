<script lang="ts">
  import { messages } from '../lib/i18n/index.svelte';
  import type { SearchResultDto } from '../lib/types';
  import Icon from './Icon.svelte';
  import ResultItem from './ResultItem.svelte';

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
    onConfirm: (index: number, event?: MouseEvent) => void;
    onTogglePin?: (index: number) => void;
    onContextMenu?: (index: number, event: MouseEvent) => void;
    onToggleMulti?: (index: number) => void;
    multiSelected?: ReadonlySet<string>;
    emptyMessage?: string;
    // The action inspector owns the right column: the list becomes a reference
    // surface (selected row lifted, the rest receded) rather than a live,
    // hover-driven list. Purely visual — the palette gates hover selection.
    locked?: boolean;
    // The list is a fixed-size page of the best matches. `canLoadMore` means
    // the page filled up and another one can be fetched; `limitReached` means
    // the backend cap was hit, so the footer suggests narrowing the search
    // instead of offering more rows.
    canLoadMore?: boolean;
    limitReached?: boolean;
    // More than one page was requested for this list. Keeps the footer (and
    // its live region) mounted when the last page comes back short, so the
    // final count is still announced.
    paged?: boolean;
    onLoadMore?: () => void;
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
    onConfirm,
    onTogglePin,
    onContextMenu,
    onToggleMulti,
    multiSelected,
    emptyMessage,
    locked = false,
    canLoadMore = false,
    limitReached = false,
    paged = false,
    onLoadMore,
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

  // Hover selects a row only when the pointer really moves over it. Engines
  // dispatch a synthetic mousemove at the old screen position when content
  // scrolls under a resting pointer (an arrow-key scroll, a capture landing at
  // the top), and acting on it would swap the keyboard's selection for
  // whatever row happens to sit under the cursor.
  let lastPointer: string | undefined;
  const handleHover = (index: number, event: MouseEvent): void => {
    const at = `${event.screenX},${event.screenY}`;
    if (at === lastPointer) return;
    lastPointer = at;
    if (index !== selectedIndex) onSelect(index);
  };

  const effectiveEmpty = $derived(emptyMessage ?? t.palette.empty);

  let listEl: HTMLDivElement | undefined = $state();

  // The palette being shown again starts at the newest entries. Moving the
  // cursor to row 0 only scrolls when the index changes, so a list scrolled
  // away with the cursor already on row 0 is reset here.
  // The row a reopen selects can sit below the pins, so it is brought back into
  // view after the jump: with few visible rows the top of the list alone would
  // leave the row Enter acts on out of sight.
  export const scrollToTop = (): void => {
    if (!listEl) return;
    listEl.scrollTop = 0;
    listEl.querySelectorAll<HTMLElement>('.result-item')[selectedIndex]?.scrollIntoView({
      block: 'nearest',
    });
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
      return;
    }
    const nodes = listEl.querySelectorAll<HTMLElement>('.result-item');
    nodes[index]?.scrollIntoView({ block: 'nearest' });
  });

  // When the last page arrives (the cap is reached or the page came back
  // short), the Show more button unmounts. If it held focus, the browser
  // would drop focus to the body and a following Enter would reach the
  // palette's confirm handler for whichever row was selected. Hand focus to the
  // first newly loaded row instead (focusing a row selects it), so the
  // keyboard user continues where the new rows start. New rows are found by id:
  // a larger limit re-ranks the list, so they are not necessarily at the end.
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
    listEl.querySelectorAll<HTMLElement>('.result-item')[selectedIndex]?.focus();
  });

  $effect(() => {
    if (canLoadMore || !loadMoreFocused || !listEl) return;
    loadMoreFocused = false;
    const active = document.activeElement;
    if (active !== null && active !== document.body) return;
    const rows = listEl.querySelectorAll<HTMLElement>('.result-item');
    const firstNew = items.findIndex((item) => !idsBeforeLoad.has(item.id));
    (rows[firstNew] ?? rows[selectedIndex])?.focus();
  });
</script>

<!-- The scroll container wraps the listbox so the page-limit footer can sit
     below the last row without becoming a non-option child of the listbox. -->
<div class="result-list" bind:this={listEl}>
  {#if pinnedCount > 0}
    <!-- Outside the listbox, which may only hold options. Arrow-up from the
         first history row opens the section too, so the keyboard never needs
         to reach this button. -->
    <div class="section-header">
      <button
        type="button"
        class="section-toggle"
        data-testid="pinned-section-toggle"
        aria-expanded={pinnedExpanded}
        aria-controls={listboxId}
        aria-describedby={headerDescribedBy}
        aria-disabled={headerHeld ? 'true' : undefined}
        class:held={headerHeld}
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
        <span class="section-chevron" class:open={pinnedExpanded}>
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
          onclick={onShowAllPins}>{t.palette.pinnedSection.showAll(hiddenPins)}</button
        >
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
  >
    {#if items.length === 0}
      <p class="empty">{effectiveEmpty}</p>
    {:else}
      {#each items as item, index (item.id)}
        {#if visiblePins > 0 && index === visiblePins}
          <!-- Visual divider only: rows stay direct options of the listbox, and
               every pin row already reads as pinned. -->
          <div class="section-heading" aria-hidden="true" data-testid="history-section-heading">
            {t.palette.pinnedSection.history}
          </div>
        {/if}
        <ResultItem
          {item}
          {index}
          selected={index === selectedIndex}
          marked={multiSelected?.has(item.id) ?? false}
          multiActive={(multiSelected?.size ?? 0) > 0}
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
        {canLoadMore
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
