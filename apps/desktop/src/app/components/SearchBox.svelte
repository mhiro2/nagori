<script lang="ts">
  import type { Snippet } from 'svelte';

  import { messages } from '../lib/i18n/index.svelte';
  import Icon from './Icon.svelte';

  type Props = {
    value: string;
    placeholder?: string;
    onInput: (next: string) => void;
    // The result listbox this input drives. The input is a combobox: focus
    // stays here while typing and ↑/↓ move the highlighted result, exposed
    // through `aria-activedescendant` so assistive tech follows the cursor
    // without DOM focus leaving the field.
    listboxId?: string | undefined;
    activeDescendantId?: string | undefined;
    // Controls kept at the field's trailing edge (the filter menu and the
    // settings button), so the search row stays a single line.
    trailing?: Snippet | undefined;
    // The primary button went down on the row's frame around the field or on
    // the search glyph — the parts that do nothing else — to move the window.
    onDragStart?: (() => void) | undefined;
  };

  const {
    value,
    placeholder,
    onInput,
    listboxId,
    activeDescendantId,
    trailing,
    onDragStart,
  }: Props = $props();

  // Only the bare frame (the row's padding, the field's own border and
  // padding) and the glyph start a drag: the input keeps its text
  // selection and the trailing buttons their clicks. Default prevented so the
  // field keeps the focus.
  const handleMouseDown = (event: MouseEvent): void => {
    if (!onDragStart || event.button !== 0) return;
    const target = event.target;
    const onFrame =
      target === event.currentTarget ||
      (target instanceof Element &&
        (target.classList.contains('field') || target.closest('.glyph') !== null));
    if (!onFrame) return;
    event.preventDefault();
    onDragStart();
  };

  const effectivePlaceholder = $derived(placeholder ?? messages().palette.placeholder);

  let inputEl: HTMLInputElement | undefined = $state();

  export const focus = (): void => inputEl?.focus();

  // Focus with the query selected, so typing starts a new search while the
  // arrows and Enter still act on the results of the kept one.
  export const focusAndSelect = (): void => {
    inputEl?.focus();
    inputEl?.select();
  };

  $effect(() => {
    inputEl?.focus();
  });

  const handleInput = (event: Event): void => {
    const next = (event.currentTarget as HTMLInputElement).value;
    onInput(next);
  };
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="search-box"
  class:draggable={onDragStart !== undefined}
  data-testid="palette-drag-area"
  onmousedown={handleMouseDown}
>
  <div class="field">
    <span class="glyph"><Icon name="search" size={18} /></span>
    <input
      bind:this={inputEl}
      class="search-input"
      type="text"
      spellcheck="false"
      autocomplete="off"
      autocapitalize="off"
      autocorrect="off"
      placeholder={effectivePlaceholder}
      role="combobox"
      aria-label={messages().palette.searchLabel}
      aria-autocomplete="list"
      aria-expanded={activeDescendantId !== undefined}
      aria-controls={listboxId}
      aria-activedescendant={activeDescendantId}
      {value}
      oninput={handleInput}
    />
    {#if trailing}
      <span class="trailing">{@render trailing()}</span>
    {/if}
  </div>
</div>

<style>
  /* A 58px header holding a 38px field, so the input reads as one control
     with its tools rather than a bare line of text across the window. */
  .search-box {
    display: flex;
    align-items: center;
    min-height: 58px;
    padding: 10px;
  }
  .field {
    display: flex;
    flex: 1;
    align-items: center;
    gap: 0.5rem;
    min-width: 0;
    height: 38px;
    padding: 0 0.35rem 0 0.75rem;
    border: 1px solid var(--palette-frame-border, rgba(255, 255, 255, 0.1));
    border-radius: 10px;
    background: var(--palette-field-bg, rgba(255, 255, 255, 0.05));
  }
  /* The field holds focus almost all the time the palette is open, so its
     focus edge stays faint rather than a ring that is always lit. */
  .field:focus-within {
    border-color: color-mix(in srgb, var(--accent, #6c8dff) 28%, var(--palette-frame-border));
  }
  .glyph {
    display: flex;
    color: var(--muted, rgba(255, 255, 255, 0.5));
  }
  .search-input {
    flex: 1;
    min-width: 0;
    background: transparent;
    border: none;
    outline: none;
    color: var(--fg, #f5f5f5);
    font-size: 16px;
    font-family: inherit;
  }
  .search-input::placeholder {
    color: var(--muted, rgba(255, 255, 255, 0.4));
  }
  /* The parts that move the window show it with the grab hand; the field's
     text and the tools beside it keep their own cursors. */
  .draggable,
  .draggable .field {
    cursor: grab;
  }
  .draggable .search-input {
    cursor: text;
  }
  .draggable .trailing {
    cursor: default;
  }
  .trailing {
    display: flex;
    flex: none;
    align-items: center;
    gap: 0.15rem;
  }
</style>
