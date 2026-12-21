<script lang="ts">
  import { openUrlExternal } from '../lib/commands';
  import { describeError } from '../lib/errors';
  import ConfirmDialog from './ConfirmDialog.svelte';

  type UrlBody = {
    type: 'url';
    url: string;
    domain?: string | null;
    hostDisplay?: string | null;
  };

  type Labels = {
    title: string;
    description: string;
    hostLabel: string;
    cancel: string;
    confirm: string;
    openFailed: string;
  };

  type Props = {
    entryId: string;
    body: UrlBody;
    labels: Labels;
    onClose: () => void;
  };

  let { entryId, body, labels, onClose }: Props = $props();

  let openingUrl = $state(false);
  let openUrlError = $state<string | undefined>(undefined);

  // The backend's safe display form of the host, as the preview shows it.
  const host = $derived(body.hostDisplay ?? body.domain ?? body.url);

  async function performOpenUrl(): Promise<void> {
    if (openingUrl) return;
    openingUrl = true;
    openUrlError = undefined;
    try {
      await openUrlExternal(entryId, body.url);
      onClose();
    } catch (err) {
      // Route backend `CommandError`s through `describeError` so an
      // `internal_error` from the OS opener — whose message embeds the raw
      // URL and OS-level detail — is collapsed to a safe, code-keyed string
      // instead of being rendered verbatim, while `forbidden` (non-Public
      // entry) keeps its curated message. Transport-level `TauriBridgeError`s
      // (`tauri.unknown` / `tauri.unavailable`, see lib/tauri.ts) carry a raw
      // framework string that `describeError`'s unknown-code fallback would
      // surface verbatim, so they — and any non-structured rejection — fall
      // back to the contextual "could not open" label instead.
      const code =
        err && typeof err === 'object' && 'code' in err
          ? (err as { code: unknown }).code
          : undefined;
      openUrlError =
        typeof code === 'string' && !code.startsWith('tauri.')
          ? describeError(err)
          : labels.openFailed;
    } finally {
      openingUrl = false;
    }
  }
</script>

<!-- Confirm modal: the host sits on its own line so the user can compare it
     against the row above before the OS handler takes over. The
     renderer-side scheme gate already hides the trigger for non-allowlisted
     schemes, but the backend re-validates so this dialog can never produce a
     forged invoke that bypasses the gate. Enter on the dialog opens the link,
     matching the "Enter to open" hint that raised it. -->
<ConfirmDialog
  icon="external"
  title={labels.title}
  description={labels.description}
  cancelLabel={labels.cancel}
  confirmLabel={labels.confirm}
  busy={openingUrl}
  error={openUrlError}
  enterConfirms
  testid="preview-url-confirm"
  confirmTestId="preview-url-confirm-open"
  onConfirm={() => void performOpenUrl()}
  onCancel={onClose}
>
  <p class="host-box">
    <span class="host-label">{labels.hostLabel}</span>
    <span class="host" data-testid="preview-url-confirm-host">{host}</span>
  </p>
</ConfirmDialog>

<style>
  .host-box {
    display: flex;
    flex-direction: column;
    gap: 2px;
    margin: 0;
    padding: 8px 12px;
    border: 1px solid var(--dialog-border);
    border-radius: 8px;
    background: var(--settings-control-bg);
  }
  .host-label {
    color: var(--fg-secondary);
    font-size: 12px;
  }
  /* Wrap anywhere rather than truncate: the end of a host is the part that
     tells a look-alike apart, so none of it may be cut off. */
  .host {
    font-size: 14px;
    font-weight: 600;
    line-height: 1.4;
    overflow-wrap: anywhere;
    word-break: break-all;
  }
</style>
