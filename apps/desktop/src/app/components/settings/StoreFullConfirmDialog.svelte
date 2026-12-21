<script lang="ts">
  import ConfirmDialog from '../ConfirmDialog.svelte';

  type Labels = {
    title: string;
    body: string;
    risk: string;
    cancel: string;
    confirm: string;
  };

  type Props = {
    labels: Labels;
    onConfirm: () => void;
    onCancel: () => void;
  };

  let { labels, onConfirm, onCancel }: Props = $props();
</script>

<!-- In-app confirm for storing secrets in plaintext. The macOS webview has no
     native panel behind `window.confirm`, which then returns false without
     showing anything — so the switch has to be confirmed here instead. Focus
     lands on Cancel, so a reflexive Enter keeps secrets redacted, and closing
     the Settings window (which only hides it) cancels. -->
<ConfirmDialog
  tone="danger"
  icon="warning"
  role="alertdialog"
  title={labels.title}
  description={labels.body}
  callout={labels.risk}
  cancelLabel={labels.cancel}
  confirmLabel={labels.confirm}
  testid="store-full-confirm"
  confirmTestId="store-full-confirm-accept"
  {onConfirm}
  {onCancel}
/>
