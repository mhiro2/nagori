<script lang="ts">
  import { messages } from '../lib/i18n/index.svelte';
  import { tooltip } from '../lib/tooltip.svelte';
  import type { ContentKind } from '../lib/types';
  import { paletteSessionState, setFiltersRetained } from '../stores/paletteSession.svelte';
  import {
    clearFilters,
    filterState,
    hasActiveFilters,
    setDatePreset,
    setSourceApp,
    toggleKind,
    togglePinnedOnly,
  } from '../stores/searchFilters.svelte';
  import { runQuery, searchState } from '../stores/searchQuery.svelte';
  import { datePresetLabel, kindLabel } from './filterLabels';
  import Icon from './Icon.svelte';

  type Props = {
    // Where focus goes once the last condition is removed and this row
    // unmounts, so it does not drop to the page body (where the next Enter
    // would act on whichever row is highlighted).
    onEmptied?: () => void;
  };

  const { onEmptied }: Props = $props();

  const t = $derived(messages());
  const f = $derived(t.palette.filters);

  type Applied = { key: string; label: string; remove: () => void };

  // Only the conditions in force, one removable chip each. Choosing them
  // happens in the filter menu; this row is the visible record of what the
  // list is narrowed by.
  const applied = $derived.by((): Applied[] => {
    const chips: Applied[] = [];
    const preset = filterState.datePreset;
    if (preset !== 'none') {
      chips.push({
        key: 'date',
        label: datePresetLabel(preset, f),
        remove: () => setDatePreset(preset),
      });
    }
    if (filterState.pinnedOnly) {
      chips.push({ key: 'pinned', label: f.pinned, remove: togglePinnedOnly });
    }
    for (const kind of filterState.kinds) {
      chips.push({
        key: `kind:${kind}`,
        label: kindLabel(kind as ContentKind, f),
        remove: () => toggleKind(kind),
      });
    }
    const app = filterState.sourceApp;
    if (app !== undefined) {
      chips.push({ key: 'app', label: app, remove: () => setSourceApp(undefined) });
    }
    return chips;
  });

  let rowEl: HTMLDivElement | undefined = $state();

  const rerun = (): Promise<void> => {
    setFiltersRetained(false);
    return runQuery(searchState.query);
  };

  // Removing a chip moves focus to its neighbour, so keyboard users can clear
  // conditions one after another without hunting for the next one.
  const remove = async (chip: Applied, index: number): Promise<void> => {
    chip.remove();
    if (!hasActiveFilters()) onEmptied?.();
    else {
      const buttons = rowEl?.querySelectorAll<HTMLButtonElement>('.remove');
      // The removed chip's button is still mounted until the next tick, so
      // its neighbour is index + 1, or index - 1 for the last chip.
      const next = buttons && index + 1 < buttons.length ? index + 1 : index - 1;
      buttons?.[next]?.focus();
    }
    await rerun();
  };

  const onClear = async (): Promise<void> => {
    clearFilters();
    onEmptied?.();
    await rerun();
  };
</script>

{#if applied.length > 0}
  <div
    class="applied"
    role="group"
    aria-label={f.appliedLabel}
    data-testid="applied-filters"
    bind:this={rowEl}
  >
    {#each applied as chip, index (chip.key)}
      <span class="chip">
        <span class="label">{chip.label}</span>
        <button
          type="button"
          class="remove"
          aria-label={f.remove(chip.label)}
          {@attach tooltip(() => f.remove(chip.label))}
          onclick={() => void remove(chip, index)}
        >
          <Icon name="close" size={12} />
        </button>
      </span>
    {/each}
    {#if applied.length > 1}
      <button type="button" class="clear" onclick={() => void onClear()}>{f.clearAll}</button>
    {/if}
    {#if paletteSessionState.filtersRetained}
      <span class="retained" role="status" data-testid="filters-retained">{f.retained}</span>
    {/if}
  </div>
{/if}

<style>
  .applied {
    display: flex;
    flex-wrap: nowrap;
    align-items: center;
    gap: 0.35rem;
    min-width: 0;
    /* Tucked under the search field, inside the header: the line below the
       header (the body's top edge) separates both from the results. */
    padding: 0 10px 8px;
    overflow: hidden;
  }
  .chip {
    display: inline-flex;
    flex: none;
    align-items: center;
    gap: 0.15rem;
    max-width: 12rem;
    padding: 0.1rem 0.15rem 0.1rem 0.6rem;
    border: 1px solid color-mix(in srgb, var(--accent, #6c8dff) 45%, transparent);
    border-radius: 999px;
    background: color-mix(in srgb, var(--accent-wash, #6c8dff) 14%, transparent);
    color: var(--fg, #f5f5f5);
    font-size: 0.78rem;
  }
  .label {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .remove {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 18px;
    height: 18px;
    padding: 0;
    border: none;
    border-radius: 999px;
    background: transparent;
    color: var(--muted, rgba(255, 255, 255, 0.55));
    cursor: pointer;
  }
  .remove:hover {
    background: color-mix(in srgb, var(--fg, #f5f5f5) 12%, transparent);
    color: var(--fg, #f5f5f5);
  }
  .clear {
    flex: none;
    padding: 0.1rem 0.4rem;
    border: none;
    border-radius: 6px;
    background: transparent;
    color: var(--muted, rgba(255, 255, 255, 0.55));
    font: inherit;
    font-size: 0.75rem;
    cursor: pointer;
  }
  .clear:hover {
    color: var(--fg, #f5f5f5);
  }
  .remove:focus-visible,
  .clear:focus-visible {
    outline: 2px solid var(--accent, #6c8dff);
    outline-offset: 1px;
  }
  /* The "kept from last time" note yields first when the row is full. */
  .retained {
    flex: 0 1 auto;
    min-width: 0;
    margin-left: auto;
    overflow: hidden;
    color: var(--accent, #6c8dff);
    font-size: 0.72rem;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
