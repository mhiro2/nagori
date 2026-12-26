<script lang="ts">
  import { openPermissionsWindow, openSettingsWindow, setCaptureEnabled } from '../lib/commands';
  import { describeError } from '../lib/errors';
  import { messages } from '../lib/i18n/index.svelte';
  import { buildBindings, formatBinding } from '../lib/keybindings';
  import type { Binding, PaletteAction } from '../lib/keybindings';
  import { pasteFailureHint } from '../lib/pasteFailureHint';
  import { resolvePermissionUiState } from '../lib/permissions';
  import { isTauri } from '../lib/tauri';
  import type { LeftOutCounts } from '../lib/types';
  import { capabilitiesState } from '../stores/capabilities.svelte';
  import { captureSkippedState, clearCaptureSkip } from '../stores/captureSkipped.svelte';
  import type { CaptureSkipNotice } from '../stores/captureSkipped.svelte';
  import { clearPasteDiagnostics, pasteDiagnosticsState } from '../stores/pasteDiagnostics.svelte';
  import type { PasteDiagnostic } from '../stores/pasteDiagnostics.svelte';
  import { accessibilityState, captureEnabled, settingsState } from '../stores/settings.svelte';
  import { showSettings } from '../stores/view.svelte';

  type Props = {
    entryCount: number;
    loading: boolean;
    errorMessage: string | undefined;
    selectedCount?: number;
    // Growing the selection last stopped at this many rows (the bulk-action
    // limit); `undefined` while it did not.
    selectionLimit?: number | undefined;
    // Selected rows the combined paste / copy leaves out, by why.
    selectionLeftOut?: LeftOutCounts | undefined;
    // How many selected rows the combined paste / copy joins (the count their
    // labels give), and why they cannot run, when they cannot.
    combinableCount?: number;
    combineBlocked?: string | undefined;
    // The combined preview, which explains a blocked selection, is not on
    // screen: the footer says it instead.
    explainBlocked?: boolean;
    // The results on screen came from the full-history search.
    fullHistory?: boolean;
    bindings?: readonly Binding[];
    enterOpensUrl?: boolean;
    // Opens the action inspector. When provided, the ⌘K hint becomes a button
    // so the actions are reachable by mouse, not only the keyboard shortcut.
    onOpenActions?: () => void;
    // Pastes / copies the multi-selection as one combined item. Rendered as
    // buttons while rows are selected, so the bulk actions are explicit and
    // clickable rather than something only the keys reveal.
    onPasteSelection?: () => void;
    onCopySelection?: () => void;
    // Leaves multi-select mode without acting on the selection.
    onClearSelection?: () => void;
    // Toggles the full-width preview. Passed only while the side preview is
    // not on screen (a narrow window, or the pane turned off), where the
    // footer is the mouse path to the entry's whole content.
    onOpenPreview?: (() => void) | undefined;
    previewExpanded?: boolean;
    // The compact layout's narrow window: the footer stays one line by
    // showing the live capture state as its dot (paused keeps its words), a
    // short count, and keys without labels for the secondary actions (their
    // names stay as tooltips and accessible names).
    compact?: boolean;
  };

  const {
    entryCount,
    loading,
    errorMessage,
    selectedCount = 0,
    selectionLimit,
    selectionLeftOut,
    combinableCount = 0,
    combineBlocked,
    explainBlocked = false,
    fullHistory = false,
    bindings,
    enterOpensUrl = false,
    onOpenActions,
    onPasteSelection,
    onCopySelection,
    onClearSelection,
    onOpenPreview,
    previewExpanded = false,
    compact = false,
  }: Props = $props();
  const t = $derived(messages());

  const platform = $derived(capabilitiesState.capabilities?.platform);
  // Every shortcut comes from the same resolved set as the palette matcher,
  // including defaults removed by a user's conflicting remap.
  const effectiveBindings = $derived(
    bindings ?? buildBindings(settingsState.settings?.paletteHotkeys ?? {}, platform),
  );
  const shortcut = (action: PaletteAction): string | undefined => {
    const binding = effectiveBindings.find((candidate) => candidate.action === action);
    return binding ? formatBinding(binding, platform) : undefined;
  };
  const confirmHint = $derived(shortcut('confirm'));
  const confirmLabel = $derived(
    enterOpensUrl
      ? t.preview.url.confirm
      : selectedCount > 0
        ? settingsState.settings?.autoPasteEnabled === false
          ? t.palette.hints.copyCombinedAndReturn(combinableCount)
          : t.palette.hints.pasteCombined(combinableCount)
        : settingsState.settings?.autoPasteEnabled === false
          ? t.contextMenu.copyAndReturn
          : t.palette.hints.paste,
  );

  // Outside Tauri there's no settings store to read from (refreshSettings
  // only flips `loaded`), so `localCapture` lets the demo chip still reflect
  // clicks. Under Tauri it stays `undefined` and the store remains the source
  // of truth.
  let localCapture = $state<boolean | undefined>(undefined);
  const capture = $derived(localCapture ?? captureEnabled());

  // Lightweight accessibility indicator: when the OS-level grant required for
  // auto-paste is missing the palette shows a one-row chip that opens the
  // permissions window, and hides it once the grant lands. The resolver in
  // `lib/permissions.ts` reports `Unavailable` off macOS (Windows needs no
  // grant; Linux's `wtype` helper is explained in Settings), so the chip
  // never shows there.
  const accessibilityUiState = $derived(
    resolvePermissionUiState(
      accessibilityState(),
      settingsState.settings?.onboarding,
      capabilitiesState.capabilities?.platform,
    ),
  );
  // Show the indicator only when a grant is genuinely, knowably missing: on
  // macOS (auto-paste waits on a permission), with auto-paste switched on,
  // and once an Accessibility record has been read that is not a grant.
  // Before the capability snapshot or the permission record arrives, after
  // a failed read and for a timed-out probe the answer is unknown, so the
  // chip stays away rather than flashing "not granted".
  const accessibility = $derived(accessibilityState());
  const showAccessibilityWarning = $derived(
    capabilitiesState.capabilities?.platform === 'macos' &&
      capabilitiesState.capabilities.autoPaste.status === 'requiresPermission' &&
      settingsState.settings?.autoPasteEnabled === true &&
      settingsState.permissionsErrorMessage === undefined &&
      accessibility !== undefined &&
      accessibility.state !== 'granted' &&
      accessibility.reasonCode !== 'probe_timed_out' &&
      (accessibilityUiState === 'NotRequested' ||
        accessibilityUiState === 'PromptShownNotGranted' ||
        accessibilityUiState === 'RevokedAfterGranted'),
  );

  // Persistent auto-paste diagnostic. The daemon emits a classified failure on
  // `nagori://paste_failed`; App.svelte records it in the store and we leave a
  // short chip here so "copy worked, auto-paste didn't" stays visible after the
  // toast fades. The `accessibilityMissing` case is already explained (and
  // fixed) by the accessibility chip below, so it folds into that rather than
  // stacking a second chip — every other reason gets its own.
  const pasteFailure = $derived(pasteDiagnosticsState.failure);
  const showPasteDiagnostic = $derived(
    pasteFailure !== null && pasteFailure.reason !== 'accessibilityMissing',
  );
  const pasteHint = $derived(pasteFailure ? pasteFailureHint(pasteFailure, t.status) : '');

  // Privacy notice: the daemon *dropped* the most recent copy because the
  // built-in secret policy refused to store it (an OTP / fully-redacted body
  // under `store_redacted`, or `secret_handling = block`). App.svelte records
  // it; we leave a dismissible chip so the user knows the copy was NOT saved,
  // and it clears itself on the next real capture. Lower priority than the
  // genuine failure/accessibility chips below — those describe something the
  // user must act on, while this is an informational "the last copy is not in
  // history" note, so it only shows when neither of those is present.
  const captureSkip = $derived(captureSkippedState.notice);
  const showCaptureSkip = $derived(
    captureSkip !== null && !showPasteDiagnostic && !showAccessibilityWarning,
  );
  // OTP-shaped copies get a copy-specific line; every other secret (and the
  // `secret_blocked` kind) uses the generic message.
  const captureSkipHint = $derived.by((): string => {
    if (!captureSkip) return '';
    if (captureSkip.kind === 'password_manager_extension') {
      return t.status.captureSkipped.passwordManagerExtension;
    }
    return captureSkip.reasons.includes('one_time_password_pattern')
      ? t.status.captureSkipped.otp
      : t.status.captureSkipped.secret;
  });

  const notice = $derived(
    showPasteDiagnostic
      ? {
          source: pasteFailure,
          label: t.status.pasteDiagnostics.label,
          hint: pasteHint,
          testId: 'paste-diagnostic-chip',
          // A missing helper tool is explained on the auto-paste row; other
          // failures are diagnosed under Advanced.
          route: pasteFailure?.reason === 'toolMissing' ? 'general' : 'advanced',
          dismiss: clearPasteDiagnostics,
        }
      : showCaptureSkip
        ? {
            source: captureSkip,
            label: t.status.captureSkipped.label,
            hint: captureSkipHint,
            testId: 'capture-skip-chip',
            route: 'privacy',
            dismiss: clearCaptureSkip,
          }
        : undefined,
  );
  // Anchor expansion to the actual notice so a later failure starts closed.
  let expandedNotice = $state<PasteDiagnostic | CaptureSkipNotice | null>(null);
  const noticeExpanded = $derived(expandedNotice !== null && expandedNotice === notice?.source);
  const noticeDetailsId = $props.id();
  const combinedHintId = `${noticeDetailsId}-combined`;
  const openNoticeSettings = (): void => {
    if (isTauri()) void openSettingsWindow(notice?.route);
    else showSettings();
  };

  // The permissions window explains the grant and offers "Allow…"; from the
  // palette it only opens (the grant itself starts from a click there).
  // Showing it hides the always-on-top palette.
  const openGrant = (): void => {
    if (isTauri()) void openPermissionsWindow(false).catch(() => openSettingsWindow());
    else showSettings();
  };

  // The capture chip is a toggle, matching the tray's "Pause/Resume capture"
  // item. We `await` the IPC rather than optimistically flipping the store:
  // capture toggling is a low-frequency action, so authoritative state from
  // the returned `AppSettings` is simpler than a rollback path. `pending`
  // debounces double-clicks so a second press can't race the in-flight call.
  let pending = $state(false);
  const toggleCapture = async (): Promise<void> => {
    if (pending) return;
    const next = !capture;
    if (!isTauri()) {
      localCapture = next;
      return;
    }
    pending = true;
    try {
      settingsState.settings = await setCaptureEnabled(next);
    } catch (err) {
      // Surface the failure on the existing global error channel (it blanks
      // the count until the next refresh) rather than letting the rejection
      // go unhandled — the chip would otherwise silently snap back.
      settingsState.errorMessage = describeError(err);
    } finally {
      pending = false;
    }
  };
</script>

<!-- One line: what state the palette is in on the left, what Enter and the
     action menu will do on the right. Every other shortcut keeps working
     without a hint here; the mouse reaches them through the row, the preview
     header, and the action menu. -->
<footer class="status" class:compact>
  {#if notice && noticeExpanded}
    <div class="notice-details" id={noticeDetailsId}>
      <p>{notice.hint}</p>
      <button type="button" class="hint-button" onclick={openNoticeSettings}>
        {showCaptureSkip ? t.settings.tabs.privacy : t.toasts.openSettings}
      </button>
    </div>
  {/if}
  <div class="status-row" class:selecting={selectedCount > 0}>
    <span class="left">
      <button
        type="button"
        class="capture-chip"
        class:on={capture}
        class:off={!capture}
        aria-pressed={capture}
        aria-label={capture ? t.status.captureOn : t.status.capturePaused}
        title={compact && capture ? t.status.captureOn : undefined}
        disabled={pending}
        onclick={() => void toggleCapture()}
      >
        <span class="dot-icon" aria-hidden="true"></span>
        {#if !(compact && capture)}{capture ? t.status.captureOn : t.status.capturePaused}{/if}
      </button>
      <span class="divider" aria-hidden="true"></span>
      <span class="summary" class:whole={selectedCount > 0}>
        {#if errorMessage}
          <span class="error">{errorMessage}</span>
        {:else if selectedCount > 0}
          <span class="multi" data-testid="status-selected-count">
            {t.status.selectedCount(selectedCount)}
          </span>
          {#if combineBlocked !== undefined && explainBlocked}
            <span class="dot">·</span>
            <span data-testid="status-selection-blocked">{combineBlocked}</span>
          {:else if selectionLeftOut}
            <span class="dot">·</span>
            <span data-testid="status-selection-left-out">
              {t.palette.combine.leftOut(selectionLeftOut)}
            </span>
          {/if}
          {#if selectionLimit !== undefined}
            <span class="dot">·</span>
            <span data-testid="status-selection-limit">
              {t.status.selectionLimit(selectionLimit)}
            </span>
          {/if}
        {:else if loading}
          <span>{t.palette.searching}</span>
        {:else}
          <span title={compact ? t.status.entryCount(entryCount) : undefined}>
            {compact ? t.status.entryCountShort(entryCount) : t.status.entryCount(entryCount)}
          </span>
          {#if fullHistory}
            <span class="dot">·</span>
            <span data-testid="status-full-history">{t.status.fullHistorySearch}</span>
          {/if}
        {/if}
      </span>
      {#if notice}
        <span class="notice-controls">
          <button
            type="button"
            class="chip warning-chip"
            data-testid={notice.testId}
            data-reason={showPasteDiagnostic ? pasteFailure?.reason : undefined}
            data-kind={showCaptureSkip ? captureSkip?.kind : undefined}
            title={notice.hint}
            aria-label={`${notice.label}: ${notice.hint}`}
            aria-expanded={noticeExpanded}
            aria-controls={noticeExpanded ? noticeDetailsId : undefined}
            onclick={() => (expandedNotice = noticeExpanded ? null : notice.source)}
          >
            {notice.label}
          </button>
          <button
            type="button"
            class="dismiss-button"
            aria-label={`${t.toasts.dismiss}: ${notice.label}`}
            onclick={notice.dismiss}
          >
            ×
          </button>
        </span>
      {:else if showAccessibilityWarning}
        <button
          type="button"
          class="chip warning-chip"
          title={t.status.autoPasteOff}
          aria-label={t.status.autoPasteOffAria}
          onclick={openGrant}
        >
          {t.status.autoPasteOffShort}
        </button>
      {/if}
    </span>
    {#if selectedCount > 0}
      <!-- Multi-select swaps the actions for the bulk copy and the way out, so
           leaving the mode does not depend on knowing that Escape clears it. -->
      <span class="actions" role="group" aria-label={t.status.selectedCount(selectedCount)}>
        <span hidden id={combinedHintId}>{t.status.combinedCopyHint}</span>
        {#if onClearSelection}
          <button
            type="button"
            class="hint-button"
            data-testid="status-clear-selection"
            aria-label={t.status.clearSelection}
            title={compact ? t.status.clearSelection : undefined}
            onclick={onClearSelection}
          >
            {#if shortcut('close')}<kbd>{shortcut('close')}</kbd>{/if}<span class="label">
              {t.status.clearSelection}
            </span>
          </button>
        {/if}
        {#if onOpenPreview}
          <!-- The joined text is not beside the list: the way to read it. It
               keeps its label in the compact footer, as nothing else there
               says the text can be checked first. -->
          <button
            type="button"
            class="hint-button labelled"
            data-testid="status-open-preview"
            aria-expanded={previewExpanded}
            onclick={onOpenPreview}
          >
            {#if shortcut('open-preview')}<kbd>{shortcut('open-preview')}</kbd>{/if}<span
              class="label"
            >
              {t.palette.combine.result}
            </span>
          </button>
        {/if}
        {#if onCopySelection}
          <button
            type="button"
            class="hint-button"
            data-testid="status-copy-selection"
            title={combineBlocked ?? t.status.combinedCopyHint}
            aria-label={t.palette.hints.copyCombined(combinableCount)}
            aria-describedby={combinedHintId}
            disabled={combineBlocked !== undefined}
            onclick={onCopySelection}
          >
            {#if shortcut('copy')}<kbd>{shortcut('copy')}</kbd>{/if}<span class="label">
              {t.contextMenu.copy}
            </span>
          </button>
        {/if}
        {#if onPasteSelection}
          <button
            type="button"
            class="hint-button primary-hint"
            data-testid="status-paste-selection"
            title={combineBlocked ?? t.status.combinedCopyHint}
            aria-describedby={combinedHintId}
            disabled={combineBlocked !== undefined}
            onclick={onPasteSelection}
          >
            {#if confirmHint}<kbd>{confirmHint}</kbd>{/if}{confirmLabel}
          </button>
        {/if}
      </span>
    {:else if !(compact && errorMessage)}
      <!-- The compact footer has room for one line only: while a status note
           shows, the key guide steps aside so the note can be read whole. -->
      <span class="actions" data-testid="status-actions">
        {#if confirmHint}
          <span class="hint primary-hint" data-testid="status-confirm-hint">
            <kbd>{confirmHint}</kbd>{confirmLabel}
          </span>
        {/if}
        {#if onOpenPreview}
          <button
            type="button"
            class="hint-button"
            data-testid="status-open-preview"
            aria-label={t.settings.hotkeys.paletteActions['open-preview']}
            title={compact ? t.palette.hints.preview : undefined}
            aria-expanded={previewExpanded}
            onclick={onOpenPreview}
          >
            {#if shortcut('open-preview')}<kbd>{shortcut('open-preview')}</kbd>{/if}<span
              class="label"
            >
              {t.palette.hints.preview}
            </span>
          </button>
        {/if}
        {#if onOpenActions}
          <button
            type="button"
            class="hint-button"
            data-testid="status-open-actions"
            aria-label={t.actionMenu.title}
            title={compact ? t.palette.hints.actions : undefined}
            onclick={onOpenActions}
          >
            {#if shortcut('open-actions')}<kbd>{shortcut('open-actions')}</kbd>{/if}<span
              class="label"
            >
              {t.palette.hints.actions}
            </span>
          </button>
        {:else if shortcut('open-actions')}
          <span class="hint" title={compact ? t.palette.hints.actions : undefined}>
            <kbd>{shortcut('open-actions')}</kbd><span class="label">
              {t.palette.hints.actions}
            </span>
          </span>
        {/if}
      </span>
    {/if}
  </div>
</footer>

<style>
  .status {
    display: flex;
    flex-direction: column;
    justify-content: center;
    gap: 0.35rem;
    min-height: 44px;
    padding: 0.35rem 0.75rem 0.35rem 1rem;
    border-top: 1px solid var(--border, rgba(255, 255, 255, 0.08));
    color: var(--muted, rgba(255, 255, 255, 0.5));
    font-size: 13px;
  }
  /* Compact layout: one line at 480px. The left side gives way first (its
     summary truncates); secondary action labels give way to their keys. */
  .status.compact .left {
    flex-wrap: nowrap;
  }
  .status.compact .actions {
    gap: 0.4rem;
  }
  .status.compact .hint-button:not(.primary-hint, .labelled) .label,
  .status.compact .hint:not(.primary-hint) .label {
    display: none;
  }
  .status-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
  }
  /* With rows selected, what is taken and left out is read whole: when it does
     not fit beside the buttons they move to a line of their own. */
  .status-row.selecting {
    flex-wrap: wrap;
    row-gap: 0.35rem;
  }
  .left,
  .actions,
  .notice-controls {
    display: flex;
    align-items: center;
    gap: 0.5rem;
  }
  .left {
    flex: 1 1 auto;
    flex-wrap: wrap;
    min-width: 0;
  }
  .actions {
    flex: none;
    gap: 0.75rem;
  }
  .status-row.selecting .actions {
    flex: 0 1 auto;
    flex-wrap: wrap;
    justify-content: flex-end;
    margin-left: auto;
  }
  .summary {
    flex: 0 1 auto;
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  /* What a bulk action takes and leaves out is never cut short: the line wraps
     and the footer grows instead. */
  .summary.whole {
    white-space: normal;
  }
  .summary.whole > span {
    display: inline-block;
  }
  .divider {
    width: 1px;
    height: 14px;
    background: var(--border-strong, rgba(255, 255, 255, 0.24));
  }
  .error {
    color: var(--danger, #f87171);
  }
  .multi {
    color: var(--fg, #f5f5f5);
    font-weight: 600;
  }
  .dot {
    opacity: 0.5;
    margin: 0 0.4rem;
  }
  /* The recording state doubles as its toggle, matching the tray's
     "Pause/Resume capture" item. */
  .capture-chip {
    display: inline-flex;
    flex: none;
    align-items: center;
    gap: 0.45rem;
    padding: 0.15rem 0.4rem;
    border: none;
    border-radius: 6px;
    appearance: none;
    background: transparent;
    color: var(--fg-secondary, rgba(255, 255, 255, 0.72));
    font: inherit;
    white-space: nowrap;
    cursor: pointer;
  }
  .capture-chip .dot-icon {
    width: 0.55rem;
    height: 0.55rem;
    border-radius: 50%;
    background: var(--palette-live, #80bd9e);
  }
  /* Paused is a state the user must notice and can undo right here. */
  .capture-chip.off {
    color: var(--warning, #f59e0b);
  }
  .capture-chip.off .dot-icon {
    background: transparent;
    box-shadow: inset 0 0 0 1.5px currentColor;
  }
  .capture-chip:not(:disabled):hover {
    background: color-mix(in srgb, var(--fg, #f5f5f5) 8%, transparent);
  }
  .capture-chip:disabled {
    cursor: progress;
    opacity: 0.6;
  }
  .chip {
    flex: 0 1 auto;
    display: inline-flex;
    align-items: center;
    gap: 0.3rem;
    padding: 0.05rem 0.45rem;
    border: 1px solid currentColor;
    border-radius: 999px;
    appearance: none;
    background: transparent;
    font: inherit;
    font-size: 12px;
    text-align: left;
    cursor: pointer;
  }
  .warning-chip {
    color: var(--warning, #f59e0b);
  }
  .warning-chip:hover {
    background: rgba(245, 158, 11, 0.12);
  }
  .notice-controls {
    gap: 0.15rem;
    min-width: 0;
  }
  .notice-details {
    padding: 0.5rem 0.65rem;
    border: 1px solid var(--border, rgba(255, 255, 255, 0.1));
    border-radius: 6px;
    line-height: 1.5;
    overflow-wrap: anywhere;
  }
  .notice-details p {
    margin: 0 0 0.25rem;
    color: var(--fg, #f5f5f5);
  }
  .hint {
    display: inline-flex;
    align-items: center;
    gap: 0.45rem;
    white-space: nowrap;
  }
  .primary-hint {
    color: var(--fg, #f5f5f5);
  }
  /* Keys read as small filled caps rather than outlined boxes, so the hints
     stay quiet next to the labels. */
  kbd {
    min-width: 1.6rem;
    padding: 0.1rem 0.4rem;
    border: 1px solid color-mix(in srgb, var(--fg, #f5f5f5) 14%, transparent);
    border-radius: 5px;
    background: color-mix(in srgb, var(--fg, #f5f5f5) 6%, transparent);
    font-family: inherit;
    font-size: 11.5px;
    line-height: 1.35;
    text-align: center;
  }
  .hint-button,
  .dismiss-button {
    display: inline-flex;
    align-items: center;
    gap: 0.45rem;
    padding: 0.15rem 0.3rem;
    border: none;
    border-radius: 6px;
    background: transparent;
    color: inherit;
    font: inherit;
    white-space: nowrap;
    cursor: pointer;
  }
  .hint-button.primary-hint {
    color: var(--fg, #f5f5f5);
  }
  .dismiss-button {
    flex-shrink: 0;
    padding: 0.1rem 0.35rem;
    font-size: 1rem;
  }
  .hint-button:hover,
  .dismiss-button:hover {
    background: color-mix(in srgb, var(--fg, #f5f5f5) 8%, transparent);
    color: var(--fg, #f5f5f5);
  }
  .capture-chip:focus-visible,
  .chip:focus-visible,
  .hint-button:focus-visible,
  .dismiss-button:focus-visible {
    outline: 2px solid var(--accent, #6c8dff);
    outline-offset: 1px;
  }
</style>
