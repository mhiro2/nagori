<script module lang="ts">
  // DOM id of a result option, referenced by the search combobox's
  // `aria-activedescendant`. Keyed by entry id so it survives re-ranking.
  export const resultOptionId = (entryId: string): string => `result-option-${entryId}`;

  const safeUrl = (raw: string): URL | undefined => {
    try {
      return new URL(raw.trim());
    } catch {
      return undefined;
    }
  };
</script>

<script lang="ts">
  import { codeLanguageLabel, detectCodeLanguage } from '../lib/codeLanguage';
  import { parseHexColor } from '../lib/colorCode';
  import {
    collapseWhitespace,
    formatByteCount,
    formatRelativeTime,
    truncatePreview,
  } from '../lib/formatting';
  import { messages } from '../lib/i18n/index.svelte';
  import { privacyOutcome } from '../lib/privacyOutcome';
  import { primaryRankReason, rankReasonLabel } from '../lib/rankReason';
  import { isScreenshotSource } from '../lib/screenshotSource';
  import { offersSourceAppIcon } from '../lib/sourceAppIcon';
  import { tooltip } from '../lib/tooltip.svelte';
  import type { SearchResultDto } from '../lib/types';
  import { capabilitiesState } from '../stores/capabilities.svelte';
  import EntryThumbnail from './EntryThumbnail.svelte';
  import HighlightedText from './HighlightedText.svelte';
  import Icon, { kindIcon } from './Icon.svelte';
  import SourceAppIcon from './SourceAppIcon.svelte';

  type Props = {
    item: SearchResultDto;
    selected: boolean;
    marked?: boolean;
    index: number;
    // Rows in the whole list, for assistive technology: only those near the
    // viewport are in the DOM.
    total?: number | undefined;
    // Room for the rows left out right before this one, as a CSS length.
    spaceBefore?: string | undefined;
    // The query the current results were produced for (searchState.appliedQuery,
    // threaded through ResultList). Drives the in-row match highlight; empty /
    // undefined for the recent listing so those rows render plain.
    query?: string | undefined;
    onSelect: (index: number) => void;
    // The pointer moved over the row. Hover selection keys off real movement,
    // not `mouseenter`: a row scrolled under a resting pointer (keyboard
    // navigation, a background refresh) would otherwise steal the selection.
    // The list owns the "did the pointer actually move" check; standalone,
    // the row falls back to selecting itself.
    onHover?: ((index: number, event: MouseEvent) => void) | undefined;
    onConfirm: (index: number, event?: MouseEvent) => void;
    // `| undefined` is explicit so ResultList can forward its own optional
    // prop straight through under `exactOptionalPropertyTypes`.
    onTogglePin?: ((index: number) => void) | undefined;
    // Right-click on the row. The palette decides whether to open the context
    // menu (and calls `preventDefault` itself), so this just forwards the row
    // index and the raw event for the cursor coordinates.
    onContextMenu?: ((index: number, event: MouseEvent) => void) | undefined;
    // Reference mode: the action inspector is open, so the selected row lifts
    // and the rest recede. Visual only — `onSelect` still fires on hover; the
    // palette decides whether to honour it.
    locked?: boolean | undefined;
    // The preview pane is showing, so the row keeps to the content plus the
    // cues needed to pick an entry (privacy marker, age) and leaves the source
    // app and match reason to the pane instead of shrinking the content.
    compact?: boolean | undefined;
    // Some row is multi-selected. Only then does the row reserve the leading
    // checkbox column, so the content gets that width back otherwise.
    multiActive?: boolean | undefined;
    // Where the multi-selected row goes in the combined copy / paste, from 1.
    // `undefined` on a selected row means the join leaves it out.
    joinPosition?: number | undefined;
    // The row a Shift+click extends the multi-selection from.
    rangeStart?: boolean | undefined;
    // Keys that toggle the highlighted row's selection.
    multiToggleKeys?: string | undefined;
    // The row's checkbox was clicked: add the row to the multi-selection or
    // take it out, without pasting. Before any row is selected the checkbox
    // shows over the source icon of the hovered row, so a mouse user finds
    // multi-select without knowing the modifier click.
    onToggleMulti?: ((index: number) => void) | undefined;
  };

  const {
    item,
    selected,
    marked = false,
    index,
    total,
    spaceBefore,
    query,
    onSelect,
    onHover = (hovered: number) => onSelect(hovered),
    onConfirm,
    onTogglePin = () => {},
    onContextMenu = () => {},
    locked = false,
    compact = false,
    multiActive = false,
    joinPosition,
    rangeStart = false,
    multiToggleKeys,
    onToggleMulti = () => {},
  }: Props = $props();

  const t = $derived(messages());

  // What the checkbox does, and what being selected means for this row.
  const multiAction = $derived(
    marked
      ? t.palette.multiSelect.remove
      : multiActive
        ? t.palette.multiSelect.add
        : t.palette.multiSelect.start,
  );
  const multiState = $derived(
    marked
      ? [
          joinPosition === undefined
            ? t.palette.multiSelect.notJoined
            : t.palette.multiSelect.order(joinPosition),
          ...(rangeStart ? [t.palette.multiSelect.rangeStart] : []),
        ]
      : [],
  );
  const multiStateId = $props.id();
  const multiTooltip = $derived(
    [multiToggleKeys ? `${multiAction} (${multiToggleKeys})` : multiAction, ...multiState].join(
      ' · ',
    ),
  );

  // Code keeps to its first line with text on it, so the row reads like the
  // top of the snippet rather than the whole body squeezed onto one line.
  const firstCodeLine = (text: string): string =>
    text.split('\n').find((line) => line.trim() !== '') ?? '';
  const previewText = $derived(
    truncatePreview(
      collapseWhitespace(item.kind === 'code' ? firstCodeLine(item.preview) : item.preview),
    ),
  );
  const timeLabel = $derived(formatRelativeTime(item.createdAt));
  const url = $derived(item.kind === 'url' ? safeUrl(item.preview) : undefined);
  // Code language badge: prefer the daemon's canonical `language`; fall back
  // to a client-side sniff only for legacy rows that predate detection. Only
  // shown without the preview pane, whose header names the language.
  const codeBadge = $derived(
    item.kind === 'code' && !compact
      ? (codeLanguageLabel(item.language) ?? codeLanguageLabel(detectCodeLanguage(item.preview)))
      : undefined,
  );
  // Image rows carry almost no preview text, so surface the pixel dimensions
  // (from a capture-time header probe) and the primary payload's byte size so
  // a screenshot is identifiable at a glance. Either may be absent on legacy
  // rows; the row degrades gracefully to whatever is known.
  const imageDims = $derived(
    item.kind === 'image' && item.imageWidth != null && item.imageHeight != null
      ? `${item.imageWidth}×${item.imageHeight}`
      : undefined,
  );
  const imageSize = $derived.by((): string | undefined => {
    if (item.kind !== 'image') return undefined;
    const primary = item.representationSummary.find((rep) => rep.role === 'primary');
    return primary ? formatByteCount(primary.byteCount) : undefined;
  });
  // Secret / Blocked rows carry a chip naming the consequence (masked,
  // hidden) rather than the classifier's name; Private rows explain theirs in
  // the preview only, to keep the row for the content.
  const privacy = $derived(
    item.sensitivity === 'Secret' || item.sensitivity === 'Blocked'
      ? privacyOutcome(item.sensitivity, t.privacyOutcome)
      : undefined,
  );
  // A lone hex colour shows its swatch in the leading column. Only for rows
  // whose text is shown as is: a masked or hidden row must not reveal what it
  // holds through the colour either.
  const swatch = $derived(
    item.sensitivity === 'Public' || item.sensitivity === 'Unknown'
      ? parseHexColor(item.preview)
      : undefined,
  );
  // Otherwise the column shows where the entry came from.
  const showAppIcon = $derived(offersSourceAppIcon(item, capabilitiesState.capabilities?.platform));
  const isScreenshot = $derived(item.kind === 'image' && isScreenshotSource(item.sourceAppName));
  // Consecutive screenshots share a source, size and age, so a tiny thumbnail
  // is the only quick way to tell them apart. The thumbnail endpoint refuses
  // anything beyond Public / Unknown, so other rows keep the text badge
  // rather than issuing requests that can only fail.
  const showThumbnail = $derived(
    item.kind === 'image' && (item.sensitivity === 'Public' || item.sensitivity === 'Unknown'),
  );
  // Strongest *match* reason for this row. `undefined` for recent-listing rows
  // (empty query) so they stay chip-free; pinned state has its own 📌 column.
  const rankReason = $derived(primaryRankReason(item.rankReasons));
  const rankChip = $derived(
    rankReason !== undefined ? rankReasonLabel(rankReason, t.rankReason) : undefined,
  );
  // File rows lead with filenames when the backend hydrated a summary. Sensitive
  // and un-hydrated file lists leave this undefined and fall back to the plain
  // (already redacted) preview branch below.
  const fileSummary = $derived(item.kind === 'fileList' ? item.fileSummary : undefined);
  // Files named beyond the representative ones, surfaced as a "+N" suffix.
  const fileOverflow = $derived(
    fileSummary ? fileSummary.total - fileSummary.representativeNames.length : 0,
  );
  const leadIcon = $derived(
    item.kind === 'fileList' && (fileSummary?.total ?? 1) > 1 ? 'files' : kindIcon(item.kind),
  );
  // Basename-first accessible name so a screen reader leads with filenames and
  // the location/count, rather than the badge + visible fragments in row order.
  const fileAria = $derived.by((): string | undefined => {
    if (!fileSummary) return undefined;
    const names =
      fileSummary.representativeNames.join(', ') +
      (fileOverflow > 0 ? ` ${t.palette.fileList.more(fileOverflow)}` : '');
    const location =
      fileSummary.commonParentDisplay ??
      (fileSummary.locationCount != null
        ? t.palette.fileList.locations(fileSummary.locationCount)
        : null);
    return t.palette.fileList.rowAria({ total: fileSummary.total, names, location });
  });
</script>

<!-- The context-menu handler lives on the row wrapper, not the inner buttons:
     while the action inspector is open those buttons are `pointer-events: none`,
     so a right-click would fall through to this element. Keeping the handler
     here means the palette always sees it (and can `preventDefault` to suppress
     the native menu) regardless of `locked`. The row is a presentational
     container; its interactive children carry the real roles. -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class={['result-row', { selected, locked, multi: multiActive }]}
  style:margin-top={spaceBefore}
  oncontextmenu={(event) => onContextMenu(index, event)}
>
  <!-- A sibling of the row button (no button-in-button), like the pin toggle,
       so a click selects the row for bulk actions instead of pasting it. -->
  <button
    type="button"
    class={[
      'multi-toggle',
      {
        on: marked,
        'left-out': marked && joinPosition === undefined,
        'range-start': marked && rangeStart,
      },
    ]}
    data-testid="row-multi-toggle"
    disabled={locked}
    tabindex="-1"
    aria-pressed={marked}
    aria-label={multiAction}
    {@attach tooltip(() => multiTooltip)}
    onmousemove={(event) => onHover(index, event)}
    onclick={() => onToggleMulti(index)}
  >
    {#if marked}{joinPosition ?? '–'}{/if}
  </button>
  {#if multiState.length > 0}
    <span hidden id={multiStateId}>{multiState.join(', ')}</span>
  {/if}
  <button
    type="button"
    class={['result-item', { selected, marked }]}
    id={resultOptionId(item.id)}
    role="option"
    aria-selected={marked}
    aria-posinset={total === undefined ? undefined : index + 1}
    aria-setsize={total}
    aria-label={fileAria}
    aria-describedby={multiState.length > 0 ? multiStateId : undefined}
    tabindex={selected ? 0 : -1}
    data-kind={item.kind}
    data-sensitivity={item.sensitivity}
    disabled={locked}
    onfocus={() => onSelect(index)}
    onmousemove={(event) => onHover(index, event)}
    onclick={(event) => onConfirm(index, event)}
  >
    {#snippet kindGlyph()}
      <span class="lead-glyph" data-testid="row-kind-icon" data-icon={leadIcon}>
        <Icon name={leadIcon} size={15} />
      </span>
    {/snippet}
    <span class="lead" aria-hidden={showThumbnail ? undefined : 'true'}>
      {#if showThumbnail}
        <EntryThumbnail
          entryId={item.id}
          alt=""
          variant="row"
          testId="result-thumb"
          fallback={kindGlyph}
        />
      {:else if swatch}
        <span class="swatch" data-testid="row-swatch" style:background-color={swatch}></span>
      {:else if showAppIcon}
        <SourceAppIcon
          entryId={item.id}
          source={item.sourceAppName}
          size={24}
          fallback={kindGlyph}
        />
      {:else}
        {@render kindGlyph()}
      {/if}
    </span>

    {#if item.label}
      <span class="entry-label" data-testid="entry-label">
        <HighlightedText text={item.label} {query} />
      </span>
    {/if}
    {#if url}
      <span class="preview url">
        <span class="domain"><HighlightedText text={url.host} {query} /></span><span class="path">
          <HighlightedText text={`${url.pathname}${url.search}`} {query} />
        </span>
      </span>
    {:else if item.kind === 'code'}
      <span class="preview code">
        {#if codeBadge}<span class="lang-badge">{codeBadge}</span>{/if}
        <code><HighlightedText text={previewText} {query} /></code>
      </span>
    {:else if item.kind === 'image'}
      <span class="preview image">
        {#if isScreenshot}
          <span class="shot-badge" title={t.palette.screenshotBadge}>
            {t.palette.screenshotBadge}
          </span>
        {/if}
        {#if imageDims}<span class="img-dims" data-testid="image-dims">{imageDims}</span>{/if}
        {#if imageSize}<span class="img-size">{imageSize}</span>{/if}
        {#if previewText}
          <!-- An image carries no preview text of its own, so a
               non-empty preview is the passage of its recognized text that
               matched the search. --><span class="img-fallback" data-testid="image-text-excerpt">
            <HighlightedText text={previewText} {query} />
          </span>
        {/if}
      </span>
    {:else if fileSummary}
      <span class="preview file">
        <span class="names">
          {#each fileSummary.representativeNames as name, i (i)}
            {#if i > 0}<span class="sep">,&nbsp;</span>{/if}<HighlightedText text={name} {query} />
          {/each}{#if fileOverflow > 0}
            <span class="more">{t.palette.fileList.more(fileOverflow)}</span>
          {/if}
        </span>
        {#if fileSummary.commonParentDisplay}
          <span class="context">
            <HighlightedText text={fileSummary.commonParentDisplay} {query} />
          </span>
        {:else if fileSummary.locationCount != null}
          <span class="context locations">
            {t.palette.fileList.locations(fileSummary.locationCount)}
          </span>
        {/if}
      </span>
    {:else}
      <span class="preview"><HighlightedText text={previewText} {query} /></span>
    {/if}

    <span class="meta">
      {#if rankChip && !compact}
        <span class="rank-chip" data-reason={rankReason} title={t.preview.fields.rank}>
          {rankChip}
        </span>
      {/if}
      {#if privacy}
        <span class="sens" title={privacy.description}>{privacy.label}</span>
      {/if}
      {#if item.sourceAppName && !compact}<span class="source">{item.sourceAppName}</span>{/if}
      <span class="time">{timeLabel}</span>
    </span>
  </button>

  <!-- Dedicated trailing pin column, the one place a row shows its pin: a
       filled pin after the time once pinned, and an outline on the hovered
       selected row otherwise. A sibling of the row button rather than a child
       so it stays a real <button> (no button-in-button), and clicking it
       toggles the pin without bubbling into the row's paste handler. -->
  <button
    type="button"
    class={['pin-toggle', { active: item.pinned }]}
    data-testid={item.pinned ? 'row-pinned' : undefined}
    disabled={locked}
    tabindex="-1"
    aria-pressed={item.pinned}
    aria-label={t.keybindings.togglePin}
    {@attach tooltip(() => t.keybindings.togglePin)}
    onmousemove={(event) => onHover(index, event)}
    onclick={() => onTogglePin(index)}
  >
    <Icon name="pin" size={15} />
  </button>
</div>

<style>
  /* The row is a flex container so the pin toggle can sit in its own trailing
     column; the selection highlight lives here (not on the button) so it spans
     the pin column too and the row reads as one continuous selected band. It
     is inset from the list edges with rounded corners so it reads as a
     highlight laid on the list rather than a stripe across it. */
  .result-row {
    display: flex;
    align-items: stretch;
    height: var(--palette-row-height, 40px);
    margin: 0 6px;
    border: 1px solid transparent;
    border-radius: 8px;
    /* Smooth the recede when the action inspector opens/closes. */
    transition: opacity 0.12s ease;
  }
  .result-row:hover:not(.selected):not(.locked) {
    background: var(--palette-hover, rgba(255, 255, 255, 0.04));
  }
  .result-row.selected {
    border-color: var(--palette-selected-border, rgba(150, 180, 230, 0.28));
    background: var(--bg-selected, rgba(120, 160, 255, 0.18));
  }
  /* Keyboard focus inside the list is drawn as a ring on top of the selected
     band, so "this row is focused" stays distinct from "this row is picked". */
  .result-row:has(.result-item:focus-visible) {
    outline: 2px solid var(--accent, #6c8dff);
    outline-offset: -1px;
  }
  /* Reference mode (action inspector open). The non-target rows recede so the
     list reads as "acting on this entry" rather than a live hover list, and
     the target row lifts above them with a soft shadow. Hover affordances
     stay suppressed here because the palette freezes hover selection while
     open, so no stale `:hover` can light a receded row. */
  .result-row.locked:not(.selected) {
    opacity: 0.4;
  }
  .result-row.locked.selected {
    position: relative;
    z-index: 1;
    box-shadow: 0 1px 8px rgba(0, 0, 0, 0.3);
  }
  /* Clicks are inert while open (the palette gates them in `handleConfirm`).
     Make the row itself non-interactive to the pointer so a click cannot even
     focus the row button: a focused list button would pull keyboard ownership
     away from the inspector, routing Enter/Escape to the palette's window
     handler (paste-and-close / plain-close) instead of the panel. The JS guard
     stays as defence in depth (and for environments that ignore this). */
  .result-row.locked .result-item {
    pointer-events: none;
  }
  /* In reference mode pinning is not part of the single-target action surface:
     the per-row pin is inert (`handleTogglePin` guards it too — a toggle would
     re-anchor the selection through `runQuery` and cancel the run). */
  .result-row.locked .pin-toggle {
    pointer-events: none;
  }
  .result-row.locked .pin-toggle:not(.active) {
    opacity: 0;
  }
  .result-item {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    flex: 1 1 auto;
    min-width: 0;
    padding: 0 0.25rem 0 0.5rem;
    border: none;
    outline: none;
    background: transparent;
    color: inherit;
    font: inherit;
    font-size: 15.5px;
    text-align: left;
    cursor: pointer;
  }
  /* Trailing pin column. A pinned row always shows a filled gold pin here;
     on other rows the outline appears only while the pointer is on the
     selected row, so a row reached with the keyboard stays clean. Requiring
     `.selected` as well as `:hover` keeps a stale `:hover` (WKWebView drops
     mouseleave on fast vertical moves) from lighting more than the one
     selected row. Width is reserved unconditionally so the time never moves. */
  .pin-toggle {
    flex: none;
    display: flex;
    align-items: center;
    justify-content: center;
    width: 1.9rem;
    padding: 0;
    border: none;
    background: transparent;
    color: var(--muted, rgba(255, 255, 255, 0.55));
    font: inherit;
    line-height: 1;
    cursor: pointer;
    opacity: 0;
    transition: opacity 0.1s ease;
  }
  .pin-toggle.active {
    color: var(--palette-pin, #d9b778);
    opacity: 1;
  }
  .pin-toggle.active :global(svg path:first-child) {
    fill: currentColor;
  }
  .result-row.selected:hover .pin-toggle {
    opacity: 0.6;
  }
  .result-row.selected:hover .pin-toggle.active,
  .result-row.selected:hover .pin-toggle:hover {
    opacity: 1;
  }
  /* Before anything is selected the checkbox sits over the source icon and
     shows only on the hovered selected row (the same stale-hover guard as the
     pin toggle), taking the icon's place so the row never shifts. Once a row
     is selected every row reserves a leading column for it. */
  .result-row {
    position: relative;
  }
  .multi-toggle {
    position: absolute;
    top: 50%;
    left: calc(0.5rem + 4px);
    z-index: 1;
    display: flex;
    align-items: center;
    justify-content: center;
    width: 16px;
    height: 16px;
    padding: 0;
    border: 1.5px solid var(--border-strong, rgba(255, 255, 255, 0.24));
    border-radius: 4px;
    background: transparent;
    color: var(--accent-fg, #14161a);
    cursor: pointer;
    opacity: 0;
    pointer-events: none;
    transform: translateY(-50%);
  }
  .result-row.selected:hover:not(.locked) .multi-toggle {
    opacity: 1;
    pointer-events: auto;
  }
  .result-row.selected:hover:not(.locked):not(.multi) .lead {
    visibility: hidden;
  }
  /* Wide enough for the row's place in the joined text (up to 100). */
  .result-row.multi .multi-toggle {
    position: static;
    width: 22px;
    height: 18px;
    flex: none;
    align-self: center;
    margin-left: 0.5rem;
    opacity: 1;
    pointer-events: auto;
    transform: none;
  }
  .result-row.locked .multi-toggle {
    pointer-events: none;
  }
  .multi-toggle.on {
    border-color: var(--accent, #6c8dff);
    background: var(--accent, #6c8dff);
    font: inherit;
    font-size: 11px;
    font-weight: 700;
    font-variant-numeric: tabular-nums;
    line-height: 1;
  }
  /* Selected, but not part of the joined text: a dash in an open box. */
  .multi-toggle.left-out {
    background: transparent;
    color: var(--fg, #f5f5f5);
  }
  /* A second outline marks where a Shift+click extends from. */
  .multi-toggle.range-start {
    outline: 1.5px solid var(--accent, #6c8dff);
    outline-offset: 2px;
  }
  /* While rows are selected the highlight alone could pass for one of them, so
     the cursor's row also carries a bar at its edge. */
  .result-row.multi.selected::before {
    content: '';
    position: absolute;
    top: 6px;
    bottom: 6px;
    left: 0;
    width: 3px;
    border-radius: 2px;
    background: var(--fg, #f5f5f5);
  }
  /* The leading column: one 24px slot for the picture, swatch, source-app
     icon, or kind glyph, so the text always starts at the same x. */
  .lead {
    position: relative;
    flex: none;
    display: flex;
    align-items: center;
    justify-content: center;
    width: 24px;
    height: 24px;
  }
  .lead :global(.thumb.row) {
    width: 24px;
    height: 24px;
    border-radius: 5px;
  }
  .lead-glyph {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 24px;
    height: 24px;
    border-radius: 6px;
    background: color-mix(in srgb, var(--fg, #f5f5f5) 7%, transparent);
    color: var(--muted, rgba(255, 255, 255, 0.55));
  }
  .swatch {
    width: 24px;
    height: 24px;
    border-radius: 6px;
    box-shadow: inset 0 0 0 1px rgba(255, 255, 255, 0.18);
  }
  /* A user-given name leads the row: it is the word the user recalls the
     entry by, so it keeps up to 60% of the width ahead of the body. */
  .entry-label {
    flex: none;
    max-width: 60%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: 600;
    color: var(--fg, #f5f5f5);
  }
  .entry-label + .preview {
    color: var(--muted, rgba(255, 255, 255, 0.55));
  }
  .preview {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--fg, #f5f5f5);
  }
  .preview.url .path {
    color: var(--muted, rgba(255, 255, 255, 0.6));
  }
  /* File rows lead with the filenames; the shared folder (or location count)
     follows muted. */
  .preview.file {
    display: inline-flex;
    align-items: baseline;
    gap: 0.4rem;
  }
  .preview.file .names {
    flex: 0 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--fg, #f5f5f5);
  }
  /* The location context shrinks far ahead of the filenames (same weighting as
     the preview pane's dim parent), so the recall-bearing basenames survive and
     only the shared folder ellipsizes when the row is tight. */
  .preview.file .context {
    flex: 0 1000 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--muted, rgba(255, 255, 255, 0.6));
    font-size: 0.85em;
  }
  .preview.file .sep {
    color: var(--muted, rgba(255, 255, 255, 0.6));
  }
  .preview.file .more {
    margin-left: 0.3rem;
    color: var(--muted, rgba(255, 255, 255, 0.55));
  }
  .preview.code {
    display: inline-flex;
    align-items: center;
    gap: 0.4rem;
  }
  .preview.code code {
    overflow: hidden;
    text-overflow: ellipsis;
    font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
    font-size: 14.5px;
    color: var(--fg, #f5f5f5);
  }
  .lang-badge {
    flex: none;
    padding: 0.05rem 0.4rem;
    border-radius: 4px;
    background: color-mix(in srgb, var(--ok, #86d29a) 20%, transparent);
    color: var(--ok, #86d29a);
    font-size: 0.66rem;
    font-weight: 700;
    letter-spacing: 0.04em;
  }
  /* Image rows have no body text, so the dims/size/screenshot strip stands in
     for the preview. */
  .preview.image {
    display: inline-flex;
    align-items: center;
    gap: 0.5rem;
    color: var(--muted, rgba(255, 255, 255, 0.6));
    font-variant-numeric: tabular-nums;
  }
  .preview.image .img-dims {
    color: var(--fg, #f5f5f5);
  }
  .preview.image .img-fallback {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .shot-badge {
    flex: none;
    padding: 0.05rem 0.4rem;
    border-radius: 999px;
    background: color-mix(in srgb, var(--accent-wash, #6c8dff) 18%, transparent);
    color: var(--accent-soft, #b3c2ff);
    font-size: 0.65rem;
    font-weight: 600;
    white-space: nowrap;
  }
  .meta {
    display: flex;
    flex: 0 1 auto;
    min-width: 0;
    align-items: center;
    gap: 0.5rem;
    margin-left: auto;
    color: var(--muted, rgba(255, 255, 255, 0.5));
    font-size: 12px;
    font-variant-numeric: tabular-nums;
  }
  /* The source name shrinks first when the row is tight, so the body text
     keeps its room; the age is right-aligned against the pin column, so both
     end at the same x on every row however long the text is. */
  .source {
    flex: 0 1 auto;
    min-width: 0;
    max-width: 9rem;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .time {
    flex: none;
    min-width: 3.6em;
    text-align: right;
  }
  /* In a narrow row the app icon already says where the entry came from, so
     the name steps aside for the body text. */
  .result-item {
    container-type: inline-size;
  }
  @container (max-width: 26rem) {
    .source {
      display: none;
    }
  }
  /* The selected band is a blue of its own, so a match on it takes a
     stronger wash to stay visible. */
  .result-item.selected :global(mark.match) {
    background: color-mix(in srgb, var(--accent-wash, #6c8dff) 50%, transparent);
  }
  /* The selected row's age is lifted with the band, so it stays legible on
     the indigo background. */
  .result-item.selected .time {
    color: var(--fg-secondary, rgba(255, 255, 255, 0.78));
  }
  .sens {
    color: var(--warning, #f59e0b);
  }
  /* "Why did this match" chip. Neutral by default so it never reads as a
     warning; semantic / fuzzy hits get a distinct hue so they stand as a
     deliberate, equal-standing match type rather than a lesser one. */
  .rank-chip {
    flex: none;
    padding: 0.05rem 0.35rem;
    border: 1px solid var(--border, rgba(255, 255, 255, 0.18));
    border-radius: 4px;
    color: var(--fg-secondary, rgba(255, 255, 255, 0.7));
    font-size: 0.65rem;
    letter-spacing: 0.04em;
    text-transform: uppercase;
  }
  .rank-chip[data-reason='SemanticMatch'],
  .rank-chip[data-reason='NgramMatch'] {
    border-color: rgba(150, 130, 230, 0.45);
    color: var(--accent-soft, #b3a4f0);
  }
</style>
