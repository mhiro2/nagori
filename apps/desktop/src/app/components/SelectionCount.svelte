<script lang="ts">
  import { messages } from '../lib/i18n/index.svelte';
  import { countCharacters, textSelectionIn } from '../lib/textSelection';

  // How many characters of `root` are marked, shown only while some are. It
  // counts the text a copy would take, never the entry as a whole: a trimmed
  // body has more characters than the pane holds.
  type Props = { root: Element | undefined };

  const { root }: Props = $props();
  const t = $derived(messages());

  let count = $state(0);

  // A drag reports every step, and a long body takes a moment to count, so
  // steps in quick succession are counted together.
  const COUNT_INTERVAL_MS = 60;
  $effect(() => {
    const within = root;
    let timer: number | undefined;
    const recount = (): void => {
      timer = undefined;
      count = countCharacters(textSelectionIn(within)?.toString() ?? '');
    };
    const onSelectionChange = (): void => {
      // Gone at once: the number must not outlive the selection.
      if (textSelectionIn(within) === undefined) {
        window.clearTimeout(timer);
        recount();
        return;
      }
      timer ??= window.setTimeout(recount, COUNT_INTERVAL_MS);
    };
    document.addEventListener('selectionchange', onSelectionChange);
    return () => {
      document.removeEventListener('selectionchange', onSelectionChange);
      window.clearTimeout(timer);
    };
  });
</script>

{#if count > 0}
  <span class="selection-count" data-testid="preview-selection-count">
    {t.preview.selectedCharacters(count)}
  </span>
{/if}

<style>
  .selection-count {
    flex: none;
    color: var(--muted, rgba(255, 255, 255, 0.55));
    font-size: 0.8571em;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
</style>
