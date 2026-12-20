<script lang="ts">
  import type { Snippet } from 'svelte';

  import type { SettingsRowIds } from './rowIds';

  // One line inside a `SettingsSection` card: the label (and an optional
  // short description) on the leading side, the control on the trailing
  // side. When the control does not fit beside the label it wraps onto its
  // own line instead of squeezing the label.
  type Props = {
    label: string;
    description?: string | undefined;
    // id of the native control the label names. When given the label is a
    // real `<label for>`, so clicking it focuses / toggles the control
    // exactly as the browser does; otherwise the control is expected to use
    // `aria-labelledby={labelId}`.
    controlId?: string | undefined;
    // Keep the control on its own line under the label (multi-line inputs,
    // wide pickers).
    stacked?: boolean;
    disabled?: boolean;
    testId?: string | undefined;
    // The trailing control. Receives the label / description ids.
    children?: Snippet<[SettingsRowIds]>;
    // Content under the label and control spanning the full row width: an
    // inline error, the reason a control is disabled, or a follow-up action.
    below?: Snippet | undefined;
  };

  const {
    label,
    description,
    controlId,
    stacked = false,
    disabled = false,
    testId,
    children,
    below,
  }: Props = $props();

  const uid = $props.id();
  const labelId = `${uid}-label`;
  const descriptionId = $derived(description ? `${uid}-description` : undefined);
</script>

<div class="settings-row" class:stacked class:disabled data-testid={testId}>
  <div class="line">
    <div class="text">
      {#if controlId}
        <label class="label" id={labelId} for={controlId}>{label}</label>
      {:else}
        <span class="label" id={labelId}>{label}</span>
      {/if}
      {#if description}
        <p class="description" id={descriptionId}>{description}</p>
      {/if}
    </div>
    {#if children}
      <div class="control">
        {@render children({ labelId, descriptionId })}
      </div>
    {/if}
  </div>
  {#if below}
    <div class="below">{@render below()}</div>
  {/if}
</div>

<style>
  .settings-row {
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
    min-height: 2.75rem;
    padding: 0.55rem 0.75rem;
    justify-content: center;
  }
  .line {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 0.4rem 1rem;
  }
  .text {
    display: flex;
    flex: 1 1 13rem;
    flex-direction: column;
    gap: 0.1rem;
    min-width: 0;
  }
  .label {
    font-size: 0.9286rem;
    overflow-wrap: anywhere;
  }
  label.label {
    cursor: default;
  }
  .description {
    margin: 0;
    color: var(--muted);
    font-size: 0.8571rem;
    line-height: 1.4;
    overflow-wrap: anywhere;
  }
  .control {
    display: flex;
    flex: 0 1 auto;
    align-items: center;
    justify-content: flex-end;
    gap: 0.5rem;
    min-width: 0;
    max-width: 100%;
    margin-left: auto;
  }
  .stacked .line {
    flex-direction: column;
    align-items: stretch;
  }
  .stacked .text {
    flex-basis: auto;
  }
  .stacked .control {
    flex-direction: column;
    align-items: stretch;
    justify-content: flex-start;
    margin-left: 0;
  }
  .disabled .label {
    color: var(--muted);
  }
  .below {
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
    min-width: 0;
    font-size: 0.8571rem;
  }
  /* A `below` snippet whose condition is currently false leaves no gap. */
  .below:empty {
    display: none;
  }
</style>
