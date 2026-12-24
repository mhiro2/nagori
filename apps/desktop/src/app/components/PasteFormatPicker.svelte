<script lang="ts">
  import { onDestroy } from 'svelte';

  import { collapseWhitespace } from '../lib/formatting';
  import { messages } from '../lib/i18n/index.svelte';
  import { menuStepChord } from '../lib/keybindings';
  import type { PasteCategory, PasteOption } from '../lib/types';
  import { currentPaletteBindings } from '../stores/paletteBindings.svelte';
  import { pasteFormatPickerState } from '../stores/pasteFormatPicker.svelte';
  import { cancelPasteFormat, confirmPasteFormat } from '../stores/searchActions';
  import { searchState } from '../stores/searchQuery.svelte';
  import { settingsState } from '../stores/settings.svelte';
  import Icon, { type IconName, kindIcon } from './Icon.svelte';

  const t = $derived(messages());
  // With auto-paste off the choice is only copied, so the title and the
  // footer's Enter hint say copy instead of paste.
  const copyOnly = $derived(settingsState.settings?.autoPasteEnabled === false);
  const title = $derived(copyOnly ? t.pastePicker.copyTitle : t.pastePicker.pasteTitle);

  // One row per choice: a leading "keep original" (the default Preserve paste)
  // followed by each pasteable representation in canonical order. `option`
  // is `undefined` for the original row. `badge` names the concrete format
  // where the label alone would not (HTML vs RTF, PNG vs JPEG).
  type Row = {
    key: string;
    label: string;
    badge: string | undefined;
    description: string;
    icon: IconName;
    option: PasteOption | undefined;
  };

  const CATEGORY_ICON: Record<PasteCategory, IconName> = {
    files: 'files',
    image: 'image',
    plainText: 'text',
    html: 'rich-text',
    richText: 'rich-text',
  };

  const badgeFor = (option: PasteOption): string | undefined => {
    switch (option.category) {
      case 'html':
        return 'HTML';
      case 'richText':
        return 'RTF';
      case 'image':
        return option.mime.split('/')[1]?.toUpperCase() || undefined;
      default:
        return undefined;
    }
  };

  const rows = $derived<Row[]>([
    {
      key: 'original',
      label: t.pastePicker.keepOriginal,
      badge: undefined,
      description: t.pastePicker.descriptions.original,
      icon: 'layers',
      option: undefined,
    },
    ...pasteFormatPickerState.options.map((option) => ({
      key: option.mime,
      label: t.pastePicker.categories[option.category],
      badge: badgeFor(option),
      description: t.pastePicker.descriptions[option.category],
      icon: CATEGORY_ICON[option.category],
      option,
    })),
  ]);

  // The entry the choice applies to, so the picker says what is being pasted
  // and not only how: the row's own preview text (already masked for secret
  // entries), or an image's dimensions when it has no text. Navigation is
  // frozen while the picker is open, so the row stays in the result list.
  const target = $derived.by((): { icon: IconName; text: string } | undefined => {
    const row = searchState.results.find((r) => r.id === pasteFormatPickerState.targetId);
    if (!row) return undefined;
    let text = collapseWhitespace(row.preview);
    if (text === '' && row.imageWidth != null && row.imageHeight != null) {
      text = `${row.imageWidth}×${row.imageHeight}`;
    }
    return { icon: kindIcon(row.kind), text };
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

<!-- A modal picker centered over the palette. `aria-modal` marks it as owning
     input for its lifetime: it swallows its keydowns, keeps Tab on its rows
     and dismisses on a backdrop click, so the palette beneath stays inert
     until a choice is made or it is cancelled. -->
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
    aria-labelledby="paste-picker-title"
    aria-describedby={target !== undefined ? 'paste-picker-target' : undefined}
    tabindex="-1"
    onkeydown={onKeydown}
  >
    <h2 class="title" id="paste-picker-title">{title}</h2>
    {#if target !== undefined}
      <p class="target" title={target.text}>
        <span class="target-glyph" aria-hidden="true"><Icon name={target.icon} size={15} /></span>
        <span class="target-text" id="paste-picker-target">{target.text}</span>
      </p>
    {/if}
    <div class="rows" role="menu" aria-labelledby="paste-picker-title">
      {#each rows as row (row.key)}
        <button
          type="button"
          class="row"
          role="menuitem"
          data-testid={`paste-format-${row.key}`}
          aria-label={row.badge ? `${row.label} (${row.badge})` : row.label}
          aria-describedby={`paste-format-desc-${row.key}`}
          onclick={() => void confirmPasteFormat(row.option)}
        >
          <span class="glyph" aria-hidden="true"><Icon name={row.icon} size={18} /></span>
          <span class="text">
            <span class="label-line" aria-hidden="true">
              <span class="label">{row.label}</span>
              {#if row.badge}<span class="badge">{row.badge}</span>{/if}
            </span>
            <span class="description" id={`paste-format-desc-${row.key}`}>{row.description}</span>
          </span>
          <kbd class="enter" aria-hidden="true">↵</kbd>
        </button>
      {/each}
    </div>
    <div class="footer" aria-hidden="true">
      <span class="hint"><kbd>↑↓</kbd>{t.pastePicker.keys.select}</span>
      <span class="hint">
        <kbd>↵</kbd>{copyOnly ? t.pastePicker.keys.copy : t.pastePicker.keys.paste}
      </span>
      <span class="hint"><kbd>Esc</kbd>{t.pastePicker.keys.cancel}</span>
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
    padding: 16px;
    background: var(--dialog-scrim);
  }
  /* Follow the transparent palette window's rounded frame. */
  :global(:root[data-window='main']) .backdrop {
    border-radius: 16px;
  }
  .picker {
    display: flex;
    flex-direction: column;
    width: min(440px, 100%);
    max-height: 100%;
    overflow: hidden;
    border: 1px solid var(--dialog-border);
    border-radius: 12px;
    background: var(--dialog-bg);
    color: var(--fg);
    box-shadow: var(--dialog-shadow);
  }
  .picker:focus {
    outline: none;
  }
  .title {
    flex: none;
    margin: 0;
    padding: 16px 18px 10px;
    font-size: 15px;
    font-weight: 600;
    line-height: 1.35;
  }
  /* The entry being pasted: set apart from the choices by its tinted well
     and the kind glyph. Two lines at most; the title attribute holds the
     rest. */
  .target {
    display: flex;
    flex: none;
    align-items: flex-start;
    gap: 8px;
    margin: 0 14px 8px;
    padding: 8px 10px;
    border-radius: 8px;
    background: color-mix(in srgb, var(--fg) 6%, transparent);
    color: var(--fg);
    font-size: 13px;
    line-height: 1.45;
  }
  .target-glyph {
    display: inline-flex;
    flex: none;
    margin-top: 2px;
    color: var(--fg-secondary);
  }
  .target-text {
    display: -webkit-box;
    min-width: 0;
    overflow: hidden;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    overflow-wrap: anywhere;
  }
  /* Only the list scrolls, so the title and the footer stay in view. */
  .rows {
    display: flex;
    flex: 0 1 auto;
    flex-direction: column;
    gap: 2px;
    min-height: 0;
    padding: 2px 8px 8px;
    overflow-y: auto;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 12px;
    width: 100%;
    min-height: 48px;
    padding: 6px 10px 6px 12px;
    border: none;
    border-radius: 8px;
    background: transparent;
    color: var(--fg);
    font: inherit;
    text-align: left;
    cursor: pointer;
  }
  .row:hover {
    background: var(--palette-hover);
  }
  /* The focused row is the selection, painted like the palette's selected
     result; hover only tints. */
  .row:focus {
    outline: none;
    background: var(--palette-selected);
  }
  .row:focus-visible {
    box-shadow: inset 0 0 0 1px var(--palette-selected-border);
  }
  /* A bare glyph, not a tile: it tells the formats apart without
     widening the row's lead. */
  .glyph {
    display: inline-flex;
    flex: none;
    align-items: center;
    justify-content: center;
    width: 20px;
    color: var(--fg-secondary);
  }
  .row:focus .glyph {
    color: var(--fg);
  }
  .text {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 1px;
    min-width: 0;
  }
  .label-line {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }
  .label {
    font-size: 14px;
    font-weight: 500;
    line-height: 1.35;
  }
  .badge {
    padding: 0 5px;
    border: 1px solid color-mix(in srgb, var(--fg) 20%, transparent);
    border-radius: 4px;
    color: var(--fg-secondary);
    font-size: 10.5px;
    font-weight: 600;
    line-height: 1.5;
    letter-spacing: 0.03em;
  }
  .description {
    color: var(--fg-secondary);
    font-size: 12.5px;
    line-height: 1.4;
  }
  kbd {
    min-width: 1.5rem;
    padding: 0.05rem 0.35rem;
    border: 1px solid color-mix(in srgb, var(--fg) 14%, transparent);
    border-radius: 5px;
    background: color-mix(in srgb, var(--fg) 6%, transparent);
    font-family: inherit;
    font-size: 11.5px;
    line-height: 1.4;
    text-align: center;
  }
  /* The Enter hint marks the row Enter would pick. */
  .enter {
    flex: none;
    visibility: hidden;
    color: var(--fg-secondary);
  }
  .row:focus .enter {
    visibility: visible;
  }
  .footer {
    display: flex;
    flex: none;
    flex-wrap: wrap;
    gap: 4px 16px;
    padding: 9px 18px;
    border-top: 1px solid var(--palette-divider);
    color: var(--fg-secondary);
    font-size: 12px;
  }
  .hint {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    white-space: nowrap;
  }
  /* Forced colours flatten the selection fill, so mark the focused row
     with a system-coloured outline instead. */
  @media (forced-colors: active) {
    .row:focus {
      outline: 2px solid Highlight;
      outline-offset: -2px;
    }
  }
  /* A very short window: tighten the spacing before the list has to
     scroll, so the common three rows still fit. */
  @media (max-height: 380px) {
    .title {
      padding: 12px 16px 6px;
    }
    .target {
      margin-bottom: 4px;
      padding: 5px 9px;
    }
    .row {
      min-height: 42px;
      padding: 4px 10px;
    }
    .footer {
      padding: 6px 16px;
    }
  }
</style>
