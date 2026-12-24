<script lang="ts">
  // Asks once for each `{{field}}` of a named pin (see `lib/templateFields`).
  // The parent substitutes the values and shows the result in the editor; the
  // values themselves live only in this form and are dropped when it unmounts.

  type Labels = {
    title: string;
    hint: string;
    fill: string;
    cancel: string;
  };

  type Props = {
    fields: readonly string[];
    labels: Labels;
    errorMessage?: string | undefined;
    onFill: (values: ReadonlyMap<string, string>) => void;
    // Any value changed, so an error about the previous values is stale.
    onChange?: () => void;
    onCancel: () => void;
  };

  const { fields, labels, errorMessage, onFill, onChange, onCancel }: Props = $props();

  // Seeded once; the parent remounts the form for another entry.
  // svelte-ignore state_referenced_locally
  const values = $state<string[]>(fields.map(() => ''));
  // Only an untouched (empty) field blocks filling. Values are inserted
  // literally, so a lone space or line break is a deliberate value — a
  // separator, say — and is accepted.
  const complete = $derived(values.every((value) => value !== ''));

  const fill = (): void => {
    if (complete) onFill(new Map(fields.map((name, index) => [name, values[index] ?? ''])));
  };

  const submit = (event: SubmitEvent): void => {
    event.preventDefault();
    fill();
  };

  // A value can span lines, so Enter adds a line break; the primary modifier
  // + Enter fills, matching the editor convention.
  const handleKeydown = (event: KeyboardEvent): void => {
    if (event.key !== 'Enter' || event.isComposing) return;
    if (!(event.metaKey || event.ctrlKey)) return;
    event.preventDefault();
    fill();
  };

  const inputs = $state<HTMLTextAreaElement[]>([]);
  $effect(() => {
    inputs[0]?.focus();
  });
</script>

<form class="fill-form" data-testid="template-fill-form" onsubmit={submit}>
  <span class="title">{labels.title}</span>
  {#each fields as name, index (name)}
    <label class="field">
      <span>{name}</span>
      <textarea
        bind:this={inputs[index]}
        bind:value={values[index]}
        data-testid="template-field"
        rows="1"
        autocomplete="off"
        spellcheck="false"
        onkeydown={handleKeydown}
        oninput={() => onChange?.()}
      ></textarea>
    </label>
  {/each}
  <p class="note">{labels.hint}</p>
  {#if errorMessage}
    <p class="error" role="alert">{errorMessage}</p>
  {/if}
  <div class="buttons">
    <button type="button" class="ghost" onclick={onCancel}>{labels.cancel}</button>
    <button type="submit" class="primary" data-testid="template-fill-submit" disabled={!complete}>
      {labels.fill}
    </button>
  </div>
</form>

<style>
  .fill-form {
    display: flex;
    flex-direction: column;
    gap: 0.6rem;
    min-height: 0;
    overflow-y: auto;
  }
  .title {
    color: var(--muted, rgba(255, 255, 255, 0.6));
    font-size: 0.8125rem;
    font-weight: 600;
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
    font-size: 0.8125rem;
  }
  .field textarea {
    padding: 0.4rem 0.55rem;
    border: 1px solid var(--border-strong, rgba(255, 255, 255, 0.18));
    border-radius: 6px;
    background: var(--bg-input, var(--bg, transparent));
    color: var(--fg, #f5f5f5);
    font: inherit;
    field-sizing: content;
    max-height: 8rem;
    resize: vertical;
  }
  .field textarea:focus-visible {
    outline: 2px solid var(--accent, #6c8dff);
    outline-offset: 1px;
  }
  .note {
    margin: 0;
    color: var(--muted, rgba(255, 255, 255, 0.5));
    font-size: 0.75rem;
  }
  .error {
    margin: 0;
    color: var(--danger, #f87171);
    font-size: 0.8125rem;
    overflow-wrap: anywhere;
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: 0.4rem;
  }
  .ghost,
  .primary {
    padding: 0.25rem 0.7rem;
    border: 1px solid var(--border, rgba(255, 255, 255, 0.12));
    border-radius: 6px;
    background: transparent;
    color: inherit;
    font: inherit;
    font-size: 0.8125rem;
    cursor: pointer;
  }
  .primary {
    border-color: var(--accent, #6c8dff);
    background: color-mix(in srgb, var(--accent-wash, #6c8dff) 22%, transparent);
  }
  .ghost:focus-visible,
  .primary:focus-visible {
    outline: 2px solid var(--accent, #6c8dff);
    outline-offset: 1px;
  }
  .primary:disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }
</style>
