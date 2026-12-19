<script lang="ts">
  import { onDestroy } from 'svelte';

  import { collapseWhitespace } from '../lib/formatting';
  import { messages } from '../lib/i18n/index.svelte';
  import { menuStepChord } from '../lib/keybindings';
  import type { PasteOption } from '../lib/types';
  import { currentPaletteBindings } from '../stores/paletteBindings.svelte';
  import { pasteFormatPickerState } from '../stores/pasteFormatPicker.svelte';
  import { cancelPasteFormat, confirmPasteFormat } from '../stores/searchActions';
  import { searchState } from '../stores/searchQuery.svelte';
  import { settingsState } from '../stores/settings.svelte';

  const t = $derived(messages());
  // With auto-paste off the choice is only copied, so the picker says so in
  // its title and spells out the manual paste that follows.
  const copyOnly = $derived(settingsState.settings?.autoPasteEnabled === false);
  const title = $derived(copyOnly ? t.pastePicker.copyTitle : t.pastePicker.pasteTitle);

  // One row per choice: a leading "keep original" (the default Preserve paste)
  // followed by each pasteable representation in canonical order. `option`
  // is `undefined` for the original row.
  type Row = { key: string; label: string; description: string; option: PasteOption | undefined };

  // Image is the only category that can repeat (PNG + JPEG, say), so append
  // the concrete subtype there to keep the rows distinguishable; every other
  // category maps to a single MIME and reads cleanly on its own.
  const labelFor = (option: PasteOption): string => {
    const category = t.pastePicker.categories[option.category];
    if (option.category !== 'image') return category;
    const subtype = option.mime.split('/')[1]?.toUpperCase();
    return subtype ? `${category} (${subtype})` : category;
  };

  const rows = $derived<Row[]>([
    {
      key: 'original',
      label: t.pastePicker.keepOriginal,
      description: t.pastePicker.descriptions.original,
      option: undefined,
    },
    ...pasteFormatPickerState.options.map((option) => ({
      key: option.mime,
      label: labelFor(option),
      description: t.pastePicker.descriptions[option.category],
      option,
    })),
  ]);

  // The entry the choice applies to, so the picker says what is being pasted
  // and not only how. Navigation is frozen while it is open, so the row stays
  // in the result list.
  const targetPreview = $derived.by((): string | undefined => {
    const target = searchState.results.find((r) => r.id === pasteFormatPickerState.targetId);
    return target ? collapseWhitespace(target.preview) : undefined;
  });

  // Hand focus back to where it was (the search box or the result row) when
  // the picker closes without pasting, rather than leaving it on the body.
  const returnFocusTo =
    document.activeElement instanceof HTMLElement ? document.activeElement : null;
  onDestroy(() => {
    if (returnFocusTo?.isConnected) returnFocusTo.focus({ preventScroll: true });
  });

  let panelEl: HTMLDivElement | undefined = $state();

  const rowButtons = (): HTMLButtonElement[] =>
    panelEl ? Array.from(panelEl.querySelectorAll<HTMLButtonElement>('.row')) : [];

  const focusRow = (index: number): void => {
    const els = rowButtons();
    if (els.length === 0) return;
    const wrapped = ((index % els.length) + els.length) % els.length;
    els[wrapped]?.focus();
  };

  // Land focus on the first row the instant the picker mounts so the keyboard
  // owns it immediately (arrows move the selection, Escape routes into
  // `onKeydown` rather than the palette below). Focus synchronously in the
  // mount effect — a deferred (microtask) focus loses the race to the search
  // input's own focus in the webview, which would leave the picker click-only.
  // The effect tracks `panelEl` (read via `rowButtons`), so it runs once the
  // bound element and its rows are in the DOM.
  $effect(() => {
    focusRow(0);
  });

  // All navigation is handled and swallowed here: the palette routes
  // arrows / Enter / Escape at the window level, so an un-stopped keystroke
  // would leak out and move the result selection or paste the entry. Mirrors
  // FilterMenu / ActionInspector, which likewise stop their own keydowns.
  const onKeydown = (event: KeyboardEvent): void => {
    const els = rowButtons();
    const current = els.findIndex((el) => el === document.activeElement);
    // The list's other step chords (Ctrl+N / Ctrl+P on macOS) step like ↓ / ↑.
    const step = menuStepChord(event, currentPaletteBindings());
    const key = step === 'next' ? 'ArrowDown' : step === 'prev' ? 'ArrowUp' : event.key;
    switch (key) {
      case 'ArrowDown':
        event.preventDefault();
        event.stopPropagation();
        focusRow(current + 1);
        break;
      case 'ArrowUp':
        event.preventDefault();
        event.stopPropagation();
        focusRow(current - 1);
        break;
      case 'Home':
        event.preventDefault();
        event.stopPropagation();
        focusRow(0);
        break;
      case 'End':
        event.preventDefault();
        event.stopPropagation();
        focusRow(els.length - 1);
        break;
      case 'Tab':
        // Keep Tab inside the picker: it owns the keyboard until a choice is
        // made or it is cancelled, so focus must not wander to the palette.
        event.preventDefault();
        event.stopPropagation();
        focusRow(current + (event.shiftKey ? -1 : 1));
        break;
      case 'Escape':
        event.preventDefault();
        event.stopPropagation();
        cancelPasteFormat();
        break;
      default:
        // Swallow everything else too (Enter/Space activate the focused row
        // via the button's own click) so a remapped palette chord can't fire
        // while the picker owns the keyboard.
        event.stopPropagation();
    }
  };
</script>

<!-- A small modal picker centered over the palette body. `aria-modal` marks it
     as owning input for its lifetime: it traps no focus programmatically but
     swallows its keydowns and dismisses on a backdrop click, so the palette
     beneath stays inert until a choice is made or it is cancelled. -->
<div
  class="backdrop"
  role="presentation"
  onpointerdown={(event) => {
    if (event.target === event.currentTarget) cancelPasteFormat();
  }}
>
  <div
    bind:this={panelEl}
    class="picker"
    role="dialog"
    aria-modal="true"
    aria-label={title}
    aria-describedby={targetPreview !== undefined ? 'paste-picker-target' : undefined}
    tabindex="-1"
    onkeydown={onKeydown}
  >
    <p class="title" id="paste-picker-title">{title}</p>
    {#if copyOnly}
      <p class="note" data-testid="paste-picker-copy-note">{t.pastePicker.copyNote}</p>
    {/if}
    {#if targetPreview !== undefined}
      <p class="target" id="paste-picker-target" title={targetPreview}>{targetPreview}</p>
    {/if}
    <div class="rows" role="menu" aria-labelledby="paste-picker-title">
      {#each rows as row (row.key)}
        <button
          type="button"
          class="row"
          role="menuitem"
          data-testid={`paste-format-${row.key}`}
          aria-label={row.label}
          aria-describedby={`paste-format-desc-${row.key}`}
          onclick={() => void confirmPasteFormat(row.option)}
        >
          <span class="row-label">{row.label}</span>
          <span class="row-description" id={`paste-format-desc-${row.key}`}>{row.description}</span>
        </button>
      {/each}
    </div>
  </div>
</div>

<style>
  .backdrop {
    /* Fixed so it covers the whole palette webview (search box + body)
       regardless of any positioned ancestor — a click anywhere outside the
       panel cancels, and the inert palette beneath can't be re-targeted. */
    position: fixed;
    inset: 0;
    z-index: 30;
    display: flex;
    align-items: center;
    justify-content: center;
    background: color-mix(in srgb, var(--bg, #14161a) 45%, transparent);
  }
  .picker {
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
    min-width: 14rem;
    max-width: 24rem;
    max-height: 80%;
    overflow-y: auto;
    padding: 0.75rem;
    /* Opaque popover surface so the result list never bleeds through. */
    background: var(--bg-overlay, #1d1f23);
    border: 1px solid var(--border-strong, rgba(255, 255, 255, 0.24));
    border-radius: 0.6rem;
    box-shadow: 0 0.75rem 2rem rgba(0, 0, 0, 0.4);
  }
  .picker:focus {
    outline: none;
  }
  .title {
    margin: 0 0 0.1rem;
    padding: 0 0.3rem;
    font-size: 0.8125rem;
    font-weight: 600;
    color: var(--fg, #f5f5f5);
  }
  .note {
    margin: 0;
    padding: 0 0.3rem;
    color: var(--muted, rgba(255, 255, 255, 0.6));
    font-size: 0.72rem;
    line-height: 1.35;
  }
  .target {
    margin: 0 0 0.25rem;
    padding: 0 0.3rem;
    overflow: hidden;
    color: var(--muted, rgba(255, 255, 255, 0.6));
    font-size: 0.75rem;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .row-label {
    display: block;
  }
  .row-description {
    display: block;
    margin-top: 0.1rem;
    color: var(--muted, rgba(255, 255, 255, 0.55));
    font-size: 0.72rem;
    line-height: 1.35;
  }
  .rows {
    display: flex;
    flex-direction: column;
    gap: 0.15rem;
  }
  .row {
    width: 100%;
    padding: 0.4rem 0.55rem;
    border: none;
    border-radius: 0.4rem;
    background: transparent;
    color: var(--muted, rgba(255, 255, 255, 0.7));
    font: inherit;
    font-size: 0.82rem;
    text-align: left;
    cursor: pointer;
    transition:
      background 0.1s,
      color 0.1s;
  }
  .row:hover {
    background: color-mix(in srgb, var(--fg, #f5f5f5) 8%, transparent);
    color: var(--fg, #f5f5f5);
  }
  .row:focus-visible {
    outline: 2px solid var(--accent, #6c8dff);
    outline-offset: -2px;
    color: var(--fg, #f5f5f5);
  }
</style>
