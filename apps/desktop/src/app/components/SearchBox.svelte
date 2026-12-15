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
  };

  const { value, placeholder, onInput, listboxId, activeDescendantId, trailing }: Props = $props();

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

<div class="search-box">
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
  .trailing {
    display: flex;
    flex: none;
    align-items: center;
    gap: 0.15rem;
  }
</style>
