<script lang="ts">
  import type { Snippet } from 'svelte';

  import SettingsRow from './SettingsRow.svelte';

  // A list setting kept folded to its summary ("3 entries", "None") with an
  // Edit button; opening it shows the editor and its example. `problem`
  // replaces the summary while the list holds invalid lines, so a mistake
  // stays in sight while folded, and `after` (the error list) shows either way.
  type Props = {
    label: string;
    summary: string;
    problem?: string | undefined;
    editLabel: string;
    doneLabel: string;
    disabled?: boolean;
    testId?: string | undefined;
    editor: Snippet;
    // Under the row whether it is open or folded (an error list).
    after?: Snippet;
  };

  const {
    label,
    summary,
    problem,
    editLabel,
    doneLabel,
    disabled = false,
    testId,
    editor,
    after,
  }: Props = $props();

  const uid = $props.id();
  const editorId = `${uid}-editor`;
  let open = $state(false);
</script>

<SettingsRow {label} description={problem ?? summary} {disabled} {testId}>
  {#snippet children({ labelId, descriptionId })}
    <button
      type="button"
      class="settings-button"
      aria-expanded={open}
      aria-controls={editorId}
      aria-describedby="{labelId} {descriptionId ?? ''}"
      data-problem={problem !== undefined || undefined}
      onclick={() => (open = !open)}
    >
      {open ? doneLabel : editLabel}
    </button>
  {/snippet}
  {#snippet below()}
    {#if open}
      <div class="editor" id={editorId}>
        {@render editor()}
      </div>
    {/if}
    {@render after?.()}
  {/snippet}
</SettingsRow>

<style>
  .editor {
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
  }
  /* The summary is the row description; when it reports invalid lines it
     takes the danger colour so a folded list still shows the problem. */
  :global(.settings-row:has(button[data-problem])) :global(.description) {
    color: var(--danger);
  }
</style>
