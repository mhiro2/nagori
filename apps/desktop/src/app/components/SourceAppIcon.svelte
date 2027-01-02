<script lang="ts">
  import type { Snippet } from 'svelte';

  import { buildAppIconUrl } from '../lib/imageUrl';

  type Props = {
    entryId: string;
    // The app the entry is attributed to now. A recapture from another app
    // keeps the entry's id but changes its icon, so the two together name
    // what is shown.
    source: string | undefined;
    // Edge length in CSS px.
    size: number;
    // Shown until the icon has loaded, and for good if it cannot be: the icon
    // never holds up the row, and a missing one never leaves a gap.
    fallback?: Snippet | undefined;
  };

  const { entryId, source, size, fallback }: Props = $props();

  const iconKey = $derived(`${entryId}\n${source ?? ''}`);
  let loadedFor = $state<string | undefined>(undefined);
  let failedFor = $state<string | undefined>(undefined);
  const loaded = $derived(loadedFor === iconKey);
  const failed = $derived(failedFor === iconKey);
  // Each entry shown gets a fresh attempt: a failure (a render that timed out,
  // say) must not keep an entry's icon away when the user comes back to it.
  // Only a different entry (or source) resets: a refreshed result list hands
  // the same entry over again, and since its image is not recreated (the key
  // below is unchanged) no second load would arrive to show it.
  let shownFor: string | undefined;
  $effect.pre(() => {
    if (iconKey === shownFor) return;
    shownFor = iconKey;
    loadedFor = undefined;
    failedFor = undefined;
  });
</script>

<!-- With no fallback, an icon that cannot be loaded leaves nothing behind, so
     the text beside it does not sit indented after an empty slot. -->
{#if fallback || !failed}
  <span class="app-icon" style:width="{size}px" style:height="{size}px">
    {#if !loaded}{@render fallback?.()}{/if}
    {#if !failed}
      <!-- Decorative: the source app is named in text beside it. Hidden until
           it has loaded, so the glyph underneath never flashes a broken image,
           and keyed to the entry and source it was requested for, so a row
           reused for another entry, or an entry recaptured from another app,
           never shows the previous app's icon. -->
      {#key iconKey}
        <img
          class={{ loaded }}
          data-testid="source-app-icon"
          data-key={iconKey}
          src={buildAppIconUrl(entryId)}
          alt=""
          width={size}
          height={size}
          loading="lazy"
          decoding="async"
          onload={(event) => (loadedFor = (event.currentTarget as HTMLImageElement).dataset.key)}
          onerror={(event) => (failedFor = (event.currentTarget as HTMLImageElement).dataset.key)}
        />
      {/key}
    {/if}
  </span>
{/if}

<style>
  .app-icon {
    position: relative;
    display: inline-flex;
    flex: none;
    align-items: center;
    justify-content: center;
  }
  img {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    opacity: 0;
  }
  img.loaded {
    opacity: 1;
  }
</style>
