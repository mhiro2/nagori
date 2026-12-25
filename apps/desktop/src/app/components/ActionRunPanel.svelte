<script lang="ts">
  // The shared work area for every action outcome. Deterministic results,
  // streaming AI partials, and the final AI text all land in the same `<pre>`
  // so the result never jumps position between "running" and "done". A
  // settled result can be edited in place (the `<pre>` becomes a textarea), so
  // a translated name or a SQL value can be fixed before pasting without a
  // trip to another editor. The parent drives the phase and owns the text;
  // this component only renders it.
  type RunPhase = 'idle' | 'running' | 'result' | 'error';

  type Labels = {
    result: string;
    copy: string;
    copied: string;
    save: string;
    saved: string;
    cancel: string;
    done: string;
    previousResult: string;
    paste: string;
    edit: string;
    editorLabel: string;
    update: string;
    updated: string;
  };

  type Props = {
    phase: RunPhase;
    // Partial text while streaming, final text once done.
    text: string;
    // True only while an AI run is actively streaming (drives the pulsing dot
    // and the Cancel affordance — deterministic runs are not cancellable).
    streaming: boolean;
    runningLabel: string;
    errorMessage?: string | undefined;
    // Briefly swaps the "Result" heading for "Done" right after completion.
    doneFlash: boolean;
    labels: Labels;
    copyOk: boolean;
    saveOk: boolean;
    saving: boolean;
    canSave: boolean;
    // False hides *Save as new entry* outright (a filled-in template must not
    // be kept, so offering a disabled button would only invite the question).
    offerSave?: boolean;
    // The result was kept from earlier in this palette session.
    restored?: boolean;
    canPaste?: boolean;
    // The settled result is shown in an editable textarea.
    editing?: boolean;
    // The result is the entry's own body, so the edit can replace it.
    canUpdate?: boolean;
    updateOk?: boolean;
    updating?: boolean;
    onStartEdit?: () => void;
    onEditText?: (text: string) => void;
    // Lets the parent take over the editor's own copy / cut (the keyboard
    // shortcut or the context menu), e.g. to route it through the app's
    // clipboard path instead of the webview's.
    onEditorClipboard?: (event: ClipboardEvent, cut: boolean) => void;
    onUpdate?: () => void;
    onCopy: () => void;
    onSave: () => void;
    onCancel: () => void;
    onPaste?: () => void;
  };

  const {
    phase,
    text,
    streaming,
    runningLabel,
    errorMessage,
    doneFlash,
    labels,
    copyOk,
    saveOk,
    saving,
    canSave,
    offerSave = true,
    restored = false,
    canPaste = false,
    editing = false,
    canUpdate = false,
    updateOk = false,
    updating = false,
    onStartEdit,
    onEditText,
    onEditorClipboard,
    onUpdate,
    onCopy,
    onSave,
    onCancel,
    onPaste,
  }: Props = $props();
</script>

{#if phase !== 'idle'}
  <section class="run" data-testid="action-run">
    {#if phase === 'error'}
      <p class="error" role="alert">{errorMessage}</p>
    {:else}
      <header class="run-head">
        {#if phase === 'running'}
          <span class="status">
            <span class="dot" aria-hidden="true"></span>
            {runningLabel}
          </span>
          {#if streaming}
            <button type="button" class="ghost" onclick={onCancel}>{labels.cancel}</button>
          {/if}
        {:else}
          <span class="status" data-testid="action-result-status">
            {doneFlash ? labels.done : restored ? labels.previousResult : labels.result}
          </span>
        {/if}
      </header>
      {#if phase === 'result' && editing}
        <textarea
          class="result editor"
          data-testid="action-result-editor"
          aria-label={labels.editorLabel}
          spellcheck="false"
          value={text}
          oninput={(event) => onEditText?.(event.currentTarget.value)}
          oncopy={(event) => onEditorClipboard?.(event, false)}
          oncut={(event) => onEditorClipboard?.(event, true)}
        ></textarea>
      {:else if text}
        <pre class="result" data-testid="action-result">{text}</pre>
      {/if}
      {#if phase === 'result'}
        <!-- The result's actions sit under it, as the work view's footer, with
             the one that finishes the job (paste) last and emphasised. -->
        <footer class="run-actions">
          {#if !editing && onStartEdit}
            <button type="button" class="ghost" onclick={onStartEdit}>{labels.edit}</button>
          {/if}
          {#if canUpdate && onUpdate}
            <button
              type="button"
              class="ghost"
              data-testid="action-update-entry"
              disabled={updating}
              onclick={onUpdate}
            >
              {updateOk ? labels.updated : labels.update}
            </button>
          {/if}
          <span class="spacer"></span>
          {#if offerSave}
            <button type="button" class="ghost" disabled={saving || !canSave} onclick={onSave}>
              {saveOk ? labels.saved : labels.save}
            </button>
          {/if}
          <button type="button" class="ghost" onclick={onCopy}>
            {copyOk ? labels.copied : labels.copy}
          </button>
          {#if canPaste && onPaste}
            <button type="button" class="ghost primary" onclick={onPaste}>{labels.paste}</button>
          {/if}
        </footer>
      {/if}
    {/if}
  </section>
{/if}

<style>
  .run {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    /* Grow into the remaining inspector height so a long result fills the
       panel and scrolls inside the `<pre>` rather than capping early. The
       `min-height` floor (with a zero flex-basis) is what protects the result
       when the panel is cramped: the picker block above shrinks and scrolls
       first, and the result keeps a readable height instead of collapsing. */
    flex: 1 1 0;
    min-height: 8rem;
  }
  .run-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.5rem;
  }
  .status {
    display: inline-flex;
    align-items: center;
    gap: 0.4rem;
    color: var(--muted, rgba(255, 255, 255, 0.6));
    font-size: 0.8125rem;
    font-weight: 600;
  }
  .dot {
    width: 0.5rem;
    height: 0.5rem;
    border-radius: 50%;
    background: var(--accent, #6c8dff);
    animation: pulse 1.1s ease-in-out infinite;
  }
  @keyframes pulse {
    0%,
    100% {
      opacity: 0.3;
    }
    50% {
      opacity: 1;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .dot {
      animation: none;
    }
  }
  .run-actions {
    display: flex;
    flex: none;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.4rem;
  }
  .spacer {
    flex: 1;
  }
  .ghost.primary {
    border-color: color-mix(in srgb, var(--accent, #6c8dff) 55%, transparent);
    background: color-mix(in srgb, var(--accent, #6c8dff) 22%, transparent);
  }
  .ghost.primary:hover:not(:disabled) {
    background: color-mix(in srgb, var(--accent, #6c8dff) 32%, transparent);
  }
  .ghost {
    padding: 0.25rem 0.6rem;
    border: 1px solid var(--border, rgba(255, 255, 255, 0.12));
    border-radius: 6px;
    background: transparent;
    color: inherit;
    font: inherit;
    font-size: 0.8125rem;
    white-space: nowrap;
    cursor: pointer;
  }
  .ghost:hover:not(:disabled) {
    background: color-mix(in srgb, var(--fg, #f5f5f5) 8%, transparent);
  }
  .ghost:focus-visible {
    outline: 2px solid var(--accent, #6c8dff);
    outline-offset: 1px;
  }
  .ghost:disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }
  .result {
    margin: 0;
    padding: 0.875rem;
    border: 1px solid var(--border, rgba(255, 255, 255, 0.08));
    border-radius: 6px;
    background: var(--bg-code, rgba(0, 0, 0, 0.25));
    color: var(--fg, #f5f5f5);
    font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
    font-size: 0.8125rem;
    line-height: 1.55;
    white-space: pre-wrap;
    word-break: break-word;
    /* Fill the grown `.run` area; scroll internally once the text overflows.
       `min-height` keeps a useful floor when the panel is short. */
    flex: 1;
    min-height: 6rem;
    overflow: auto;
  }
  .editor {
    resize: none;
  }
  .editor:focus-visible {
    outline: 2px solid var(--accent, #6c8dff);
    outline-offset: 1px;
  }
  .error {
    margin: 0;
    padding: 0.5rem 0.7rem;
    border-radius: 6px;
    background: color-mix(in srgb, var(--danger, #f87171) 14%, transparent);
    color: var(--danger, #f87171);
    font-size: 0.8125rem;
  }
</style>
