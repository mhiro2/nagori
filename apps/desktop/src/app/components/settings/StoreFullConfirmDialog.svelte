<script lang="ts">
  import { holdDialogFocus, trapTabFocus } from '../../lib/dialogFocus';

  type Labels = {
    title: string;
    body: string;
    cancel: string;
    confirm: string;
  };

  type Props = {
    labels: Labels;
    onConfirm: () => void;
    onCancel: () => void;
  };

  let { labels, onConfirm, onCancel }: Props = $props();

  let cancelEl = $state<HTMLButtonElement | undefined>(undefined);

  // Land on Cancel rather than on the dialog or the confirm button, so a
  // reflexive Enter keeps secrets redacted. Focus returns to the select on
  // close.
  $effect(() => {
    if (cancelEl) {
      return holdDialogFocus(cancelEl);
    }
  });

  // Closing the Settings window only hides it, so a dialog left open would
  // still be waiting when the window comes back. Treat hiding as Cancel: the
  // user has to pick the option again to be asked again.
  const cancelWhenHidden = (): void => {
    if (document.visibilityState === 'hidden') onCancel();
  };
  $effect(() => {
    document.addEventListener('visibilitychange', cancelWhenHidden);
    return () => document.removeEventListener('visibilitychange', cancelWhenHidden);
  });
</script>

<!-- In-app confirm for storing secrets in plaintext. The macOS webview has no
     native panel behind `window.confirm`, which then returns false without
     showing anything — so the switch has to be confirmed here instead. -->
<div
  class="confirm-overlay"
  role="alertdialog"
  tabindex="-1"
  aria-modal="true"
  aria-labelledby="store-full-confirm-title"
  aria-describedby="store-full-confirm-desc"
  data-testid="store-full-confirm"
  onkeydown={(e) => {
    e.stopPropagation();
    if (e.key === 'Escape') {
      e.preventDefault();
      onCancel();
      return;
    }
    trapTabFocus(e, e.currentTarget);
  }}
>
  <div class="confirm-card">
    <h3 id="store-full-confirm-title">{labels.title}</h3>
    <p id="store-full-confirm-desc">{labels.body}</p>
    <div class="confirm-actions">
      <button
        type="button"
        class="secondary"
        data-testid="store-full-confirm-cancel"
        bind:this={cancelEl}
        onclick={onCancel}
      >
        {labels.cancel}
      </button>
      <button
        type="button"
        class="danger"
        data-testid="store-full-confirm-accept"
        onclick={onConfirm}
      >
        {labels.confirm}
      </button>
    </div>
  </div>
</div>

<style>
  .confirm-overlay {
    position: fixed;
    inset: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    background: rgba(0, 0, 0, 0.55);
    z-index: 50;
  }
  .confirm-card {
    width: min(420px, 90vw);
    padding: 1.25rem;
    border-radius: 8px;
    background: var(--bg-overlay);
    border: 1px solid var(--border-strong);
    color: var(--fg);
    box-shadow: 0 18px 48px rgba(0, 0, 0, 0.45);
  }
  .confirm-card h3 {
    margin: 0 0 0.5rem;
    font-size: 1rem;
  }
  .confirm-card p {
    margin: 0 0 0.75rem;
    color: var(--fg-secondary);
    font-size: 0.875rem;
    overflow-wrap: anywhere;
  }
  .confirm-actions {
    display: flex;
    justify-content: flex-end;
    gap: 0.5rem;
  }
  .confirm-actions button {
    padding: 0.35rem 0.85rem;
    border: 1px solid var(--border-strong);
    border-radius: 4px;
    background: transparent;
    color: var(--fg);
    font: inherit;
    font-size: 0.8125rem;
    cursor: pointer;
  }
  .confirm-actions button.danger {
    background: var(--danger);
    border-color: transparent;
    color: var(--bg);
    font-weight: 600;
  }
</style>
