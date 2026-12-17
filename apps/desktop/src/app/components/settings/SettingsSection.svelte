<script lang="ts">
  import type { Snippet } from 'svelte';

  // One titled group on a Settings page: the heading sits outside the
  // rounded card, aligned with the row labels inside it, and any note that
  // applies to the whole group is said once below the heading instead of on
  // every row.
  type Props = {
    title?: string;
    description?: string;
    // Extra content at the trailing end of the heading line (a small action
    // or a state note), kept out of the card.
    headingTrailing?: Snippet;
    // Text or controls under the card.
    footer?: Snippet;
    children: Snippet;
  };

  const { title, description, headingTrailing, footer, children }: Props = $props();

  const headingId = $props.id();
</script>

<section class="settings-section" aria-labelledby={title ? headingId : undefined}>
  {#if title || headingTrailing}
    <div class="heading">
      {#if title}
        <h2 id={headingId}>{title}</h2>
      {/if}
      {@render headingTrailing?.()}
    </div>
  {/if}
  {#if description}
    <p class="description">{description}</p>
  {/if}
  <div class="group">
    {@render children()}
  </div>
  {#if footer}
    <div class="footer">{@render footer()}</div>
  {/if}
</section>

<style>
  .settings-section {
    display: flex;
    flex-direction: column;
    gap: 0.45rem;
    min-width: 0;
  }
  .heading {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 0.75rem;
    padding-inline: 0.75rem;
  }
  h2 {
    margin: 0;
    font-size: 0.9286rem;
    font-weight: 600;
  }
  .description,
  .footer {
    margin: 0;
    padding-inline: 0.75rem;
    color: var(--muted);
    font-size: 0.8571rem;
    line-height: 1.45;
  }
  .group {
    display: flex;
    flex-direction: column;
    min-width: 0;
    border: 1px solid var(--settings-group-border);
    border-radius: 12px;
    background: var(--settings-group-bg);
  }
  /* A hairline between consecutive rows, inset from the leading edge like
     the macOS grouped lists, whatever kind of child the row is. */
  .group > :global(* + *) {
    position: relative;
  }
  .group > :global(* + *)::before {
    content: '';
    position: absolute;
    top: 0;
    right: 0;
    left: 0.75rem;
    border-top: 1px solid var(--settings-divider);
  }
</style>
