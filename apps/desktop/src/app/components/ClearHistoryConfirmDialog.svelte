<script lang="ts">
  import { clearHistory } from '../lib/commands';
  import { describeError } from '../lib/errors';
  import ConfirmDialog from './ConfirmDialog.svelte';
  import Icon from './Icon.svelte';

  type Labels = {
    title: string;
    description: string;
    pinnedKept: string;
    undoWarning: string;
    cancel: string;
    confirm: string;
    failed: string;
  };

  type Props = {
    labels: Labels;
    // Runs after the backend reports the history cleared, so the caller can
    // re-run its query. Not called when the clear failed.
    onCleared: () => void;
    onClose: () => void;
  };

  let { labels, onCleared, onClose }: Props = $props();

  let clearing = $state(false);
  let clearError = $state<string | undefined>(undefined);

  async function performClear(): Promise<void> {
    if (clearing) return;
    clearing = true;
    clearError = undefined;
    try {
      await clearHistory();
      onCleared();
      onClose();
    } catch (err) {
      clearError = describeError(err) || labels.failed;
    } finally {
      clearing = false;
    }
  }
</script>

<!-- Confirm modal for the destructive clear. Clearing is irreversible (the
     rows are hidden immediately and physically reclaimed moments later), so
     the dialog states that plainly, every time. Focus starts on Cancel and
     only an explicit press of the clear button clears. -->
<ConfirmDialog
  tone="danger"
  icon="warning"
  title={labels.title}
  description={labels.description}
  callout={labels.undoWarning}
  cancelLabel={labels.cancel}
  confirmLabel={labels.confirm}
  busy={clearing}
  error={clearError}
  testid="clear-history-confirm"
  confirmTestId="clear-history-confirm-clear"
  onConfirm={() => void performClear()}
  onCancel={onClose}
>
  <p class="kept"><Icon name="pin" size={14} />{labels.pinnedKept}</p>
</ConfirmDialog>

<style>
  .kept {
    display: flex;
    align-items: flex-start;
    gap: 6px;
    margin: 0;
    color: var(--fg-secondary);
  }
  .kept :global(.icon) {
    margin-top: 2px;
  }
</style>
