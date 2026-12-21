<script lang="ts">
  import { messages } from '../lib/i18n/index.svelte';
  import type { SearchResultDto } from '../lib/types';
  import {
    COMBINE_SEPARATORS,
    combineBlock,
    combineCounts,
    combinedPreviewFor,
    combinedPreviewState,
    combineState,
    setCombineSeparator,
    toggleCombineOrder,
  } from '../stores/combine.svelte';
  import Icon from './Icon.svelte';

  // Takes the preview pane's place while rows are multi-selected: what the
  // combined paste / copy will produce, in the order it will go in, with the
  // controls for that order and the separator. The text is the daemon's own
  // join of the stored bodies (`preview_entries_combined`, loaded by the
  // palette), so line breaks and indentation show as they will be pasted; a
  // long join shows its start and says so.
  type Props = {
    // The selected rows, in list order.
    rows: readonly SearchResultDto[];
  };

  const { rows }: Props = $props();
  const t = $derived(messages());

  const counts = $derived(combineCounts(rows));
  const preview = $derived(combinedPreviewFor(rows.map((row) => row.id)));
  const block = $derived(combineBlock(counts, preview));
</script>

<aside
  class="combined-preview"
  data-testid="combined-preview"
  aria-label={t.palette.combine.title(counts.combinable)}
>
  <header class="head">
    <span class="title">{t.palette.combine.title(counts.combinable)}</span>
    {#if counts.combinable > 0}
      <button
        type="button"
        class="order"
        data-testid="combine-order"
        aria-pressed={combineState.reversed}
        onclick={toggleCombineOrder}
      >
        <Icon name="swap" size={14} />
        {combineState.reversed ? t.palette.combine.orderReversed : t.palette.combine.orderList}
      </button>
    {/if}
  </header>
  {#if counts.combinable > 0}
    <div class="separators" role="group" aria-label={t.palette.combine.separator}>
      <span class="separators-label" aria-hidden="true">{t.palette.combine.separator}</span>
      {#each COMBINE_SEPARATORS as separator (separator)}
        <button
          type="button"
          class="separator"
          data-testid={`combine-separator-${separator}`}
          aria-pressed={combineState.separator === separator}
          onclick={() => setCombineSeparator(separator)}
        >
          {t.palette.combine.separators[separator]}
        </button>
      {/each}
    </div>
  {/if}
  {#if block !== undefined}
    <p class="blocked" role="status" data-testid="combined-preview-blocked">
      {t.palette.combine.blocked[block]}
    </p>
  {/if}
  {#if counts.combinable > 0}
    {#if preview}
      <pre class="body" data-testid="combined-preview-text">{preview.text}</pre>
    {:else if combinedPreviewState.errorMessage}
      <p class="blocked" data-testid="combined-preview-error">
        {combinedPreviewState.errorMessage}
      </p>
    {:else}
      <p class="loading" data-testid="combined-preview-loading">{t.palette.combine.loading}</p>
    {/if}
  {/if}
  <footer class="notes">
    {#if counts.leftOut > 0}
      <p class="left-out" data-testid="combined-preview-left-out">
        {t.palette.combine.leftOut(counts.leftOut)}
      </p>
    {/if}
    {#if preview?.truncated}
      <p data-testid="combined-preview-truncated">
        {t.palette.combine.truncated(Array.from(preview.text).length)}
      </p>
    {/if}
  </footer>
</aside>

<style>
  .combined-preview {
    display: flex;
    flex-direction: column;
    gap: 0.6rem;
    /* Same footprint as the preview pane it stands in for. */
    flex: 0 0 48%;
    min-width: 260px;
    min-height: 0;
    padding: 1rem;
    border-left: 1px solid var(--border, rgba(255, 255, 255, 0.08));
    background: var(--palette-pane-bg, var(--bg-elevated, rgba(255, 255, 255, 0.02)));
    overflow: hidden;
  }
  .head {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.5rem;
    min-height: 30px;
    color: var(--fg, #f5f5f5);
    font-size: 14px;
  }
  .title {
    font-weight: 600;
  }
  .order,
  .separator {
    display: inline-flex;
    align-items: center;
    gap: 0.3rem;
    padding: 0.2rem 0.55rem;
    border: 1px solid var(--border-strong, rgba(255, 255, 255, 0.24));
    border-radius: 6px;
    background: transparent;
    color: var(--fg, #f5f5f5);
    font: inherit;
    font-size: 12px;
    cursor: pointer;
  }
  .order:hover,
  .separator:hover {
    background: color-mix(in srgb, var(--fg, #f5f5f5) 8%, transparent);
  }
  .order:focus-visible,
  .separator:focus-visible {
    outline: 2px solid var(--accent, #6c8dff);
    outline-offset: 1px;
  }
  .separator[aria-pressed='true'] {
    border-color: var(--accent, #6c8dff);
    background: color-mix(in srgb, var(--accent, #6c8dff) 20%, transparent);
  }
  .separators {
    display: flex;
    align-items: center;
    gap: 0.35rem;
    color: var(--muted, rgba(255, 255, 255, 0.55));
    font-size: 12px;
  }
  .separators-label {
    margin-right: 0.2rem;
  }
  .body {
    /* Text the user may select shows the text cursor over its whole box. */
    cursor: text;
    user-select: text;
    -webkit-user-select: text;
    flex: 1;
    min-height: 0;
    margin: 0;
    padding: 0.6rem 0.7rem;
    border-radius: 6px;
    background: color-mix(in srgb, var(--fg, #f5f5f5) 4%, transparent);
    color: var(--fg, #f5f5f5);
    font-family: var(--font-mono, ui-monospace, monospace);
    font-size: 12.5px;
    line-height: 1.5;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    overflow: auto;
  }
  .notes {
    color: var(--muted, rgba(255, 255, 255, 0.55));
    font-size: 11.5px;
  }
  .notes p {
    margin: 0.15rem 0 0;
  }
  .left-out {
    color: var(--warning, #e0b86a);
  }
  .blocked {
    margin: 0;
    color: var(--warning, #e0b86a);
    font-size: 12.5px;
  }
  .loading {
    margin: 0;
    color: var(--muted, rgba(255, 255, 255, 0.55));
    font-size: 12.5px;
  }
</style>
