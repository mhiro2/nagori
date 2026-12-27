<script lang="ts">
  import type { Snippet } from 'svelte';

  // The longer explanation of a row, folded behind a "More info" toggle so
  // the row itself stays one line. A native <details>, so it opens from the
  // keyboard and its text stays readable to assistive technology.
  type Props = {
    label: string;
    // Short points, listed before the text.
    items?: readonly string[];
    // Several paragraphs when given as a list.
    text?: string | readonly string[];
    testId?: string;
    children?: Snippet;
  };

  const { label, items = [], text = [], testId, children }: Props = $props();
  const paragraphs = $derived(typeof text === 'string' ? [text] : text);
</script>

<details class="settings-more" data-testid={testId}>
  <summary>{label}</summary>
  {#if items.length > 0}
    <ul>
      {#each items as item (item)}
        <li>{item}</li>
      {/each}
    </ul>
  {/if}
  {#each paragraphs as paragraph (paragraph)}
    <p>{paragraph}</p>
  {/each}
  {@render children?.()}
</details>

<style>
  .settings-more {
    color: var(--muted);
    font-size: 0.8571rem;
  }
  summary {
    width: fit-content;
    color: var(--accent);
    cursor: pointer;
    list-style: none;
  }
  summary::-webkit-details-marker {
    display: none;
  }
  summary::after {
    content: '›';
    display: inline-block;
    margin-left: 0.3rem;
    transition: transform 0.12s ease;
  }
  .settings-more[open] summary::after {
    transform: rotate(90deg);
  }
  summary:focus-visible {
    border-radius: 3px;
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .settings-more :global(p) {
    margin: 0.3rem 0 0;
    line-height: 1.45;
  }
  .settings-more :global(ul) {
    margin: 0.3rem 0 0;
    padding-left: 1.2rem;
    line-height: 1.5;
  }
</style>
