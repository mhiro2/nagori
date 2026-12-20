<script lang="ts">
  import {
    captureFromKeyboardEvent,
    formatAccelerator,
    type CaptureTarget,
  } from '../lib/keybindings';
  import type { Platform } from '../lib/types';

  // `simple`    — a single always-set field (the main global hotkey). Shows
  //               the stored value or the placeholder, with a × to clear it.
  //               No default/override distinction.
  // `palette`   — an in-palette action. `value` is `undefined` while the
  //               action keeps its built-in default (`defaultDisplay`), `''`
  //               once the user switched that default off, and the
  //               accelerator otherwise. With a default: the default key (in
  //               the normal text colour, since it works, with a muted
  //               "Default" marker) and a × that switches it off; once
  //               changed or switched off, a "Reset" chip brings the default
  //               back. Without a default (`defaultDisplay` null): "Not set",
  //               or the custom key with a × that removes it.
  // `secondary` — an optional global shortcut with no default. Empty = "Not
  //               set"; an override shows the custom key with a × "disable"
  //               control.
  type HotkeyVariant = 'simple' | 'palette' | 'secondary';

  type Props = {
    value: string | undefined;
    platform: Platform | undefined;
    target: CaptureTarget;
    variant?: HotkeyVariant;
    // Built-in default for this action, already formatted for the platform.
    // Only consulted for the `palette` variant; null/undefined elsewhere.
    defaultDisplay?: string | null;
    // Accessible name for the field, with the action folded in (e.g.
    // "Toggle pin shortcut"). The current key/state is appended for AT.
    // Omitted for the `simple` variant, which keeps the value-only name.
    ariaLabel?: string;
    placeholder?: string;
    recordingLabel: string;
    recordingCancelHint?: string;
    // The × control on the `simple` variant (the global hotkey field).
    clearLabel: string;
    // Group-variant state strings — see the variant doc above.
    defaultMarker?: string;
    notSet?: string;
    // Shown in place of the key once a palette default is switched off.
    offText?: string;
    // Visible text on the restore control (e.g. "Reset" / 「リセット」). An action
    // word — deliberately NOT `defaultMarker`, so the in-field "Default" status
    // and the restore *action* never read as the same thing.
    restoreText?: string;
    // Trailing-control accessible names, pre-composed with the action.
    // `restoreLabel` drives the restore chip, `disableLabel` the × that
    // switches a palette default off, `removeLabel` the × that drops a
    // binding with no default (palette) or a secondary shortcut.
    restoreLabel?: string;
    disableLabel?: string;
    removeLabel?: string;
    // The field's value is refused or collides; the message is rendered by
    // the row (see `describedBy`).
    invalid?: boolean;
    describedBy?: string | undefined;
    // A recorded accelerator; `''` to clear (simple) or switch a palette
    // default off; `undefined` to return to the default / drop the binding.
    onChange: (next: string | undefined) => void;
    // Optional id for label association — the surrounding row labels the
    // input via `aria-label`, but an explicit `id` still helps AT pair a
    // visible label with the composite control.
    id?: string;
  };

  let {
    value,
    platform,
    target,
    variant = 'simple',
    defaultDisplay,
    ariaLabel,
    placeholder,
    recordingLabel,
    recordingCancelHint,
    clearLabel,
    defaultMarker,
    notSet,
    offText,
    restoreText,
    restoreLabel,
    disableLabel,
    removeLabel,
    invalid = false,
    describedBy,
    onChange,
    id,
  }: Props = $props();

  let recording = $state(false);
  let buttonEl: HTMLButtonElement | undefined = $state();

  const hasOverride = $derived(!!value);
  const overrideFormatted = $derived(value ? formatAccelerator(value, platform) : '');
  const hasDefault = $derived(variant === 'palette' && !!defaultDisplay);
  const usingDefault = $derived(hasDefault && value === undefined);
  const switchedOff = $derived(hasDefault && value !== undefined && !hasOverride);

  // Showing a real key glyph (vs. a placeholder / "Not set" hint): either the
  // user's override, or the palette default still in use, which is a working
  // binding and so reads like one.
  const showingKey = $derived(hasOverride || usingDefault);
  const keyText = $derived(hasOverride ? overrideFormatted : (defaultDisplay ?? ''));
  const placeholderText = $derived(
    variant === 'simple' ? (placeholder ?? '') : switchedOff ? (offText ?? '') : (notSet ?? ''),
  );

  // Muted state marker rendered alongside the value (text, never colour-only):
  // "Default" for an un-customized palette action. That is what tells the
  // default apart from a custom binding; the key itself keeps the normal
  // colour.
  const stateMarker = $derived(usingDefault ? (defaultMarker ?? '') : '');

  // Trailing controls. `restore` renders the "Reset" chip; the others render
  // × with different accessible names, so the label/icon split is what
  // communicates intent (a11y: not colour-dependent). A changed palette key
  // with a default gets both, so it can be switched off without first going
  // back to a default another action may hold by now.
  type Trailing = 'clear' | 'restore' | 'disable' | 'remove';
  const trailing = $derived.by<readonly Trailing[]>(() => {
    if (recording) return [];
    if (variant === 'simple') return hasOverride ? ['clear'] : [];
    if (hasDefault) {
      if (usingDefault) return ['disable'];
      return hasOverride ? ['restore', 'disable'] : ['restore'];
    }
    return hasOverride ? ['remove'] : [];
  });
  const trailingLabel = (kind: Trailing): string =>
    kind === 'restore'
      ? (restoreLabel ?? '')
      : kind === 'disable'
        ? (disableLabel ?? '')
        : kind === 'remove'
          ? (removeLabel ?? '')
          : clearLabel;
  // The restore control is a short text chip — an action word ("Reset" /
  // 「リセット」), deliberately distinct from the in-field "Default" status
  // marker so the two never read as the same thing, and clearer than a ↺ glyph
  // (which reads as "refresh/reload"). The others stay a plain × icon.
  // (aria-label/title still carry the full action-scoped meaning for AT.)

  // Accessible name for the recording button. While recording, announce the
  // prompt (+ the cancel affordance). Otherwise fold the current value/state
  // into the action-scoped name so AT users hear "Toggle pin shortcut, ⌘P,
  // Default" rather than a bare glyph. The `simple` variant has no action
  // name, so it keeps the historical value-or-placeholder name.
  const buttonAriaLabel = $derived.by(() => {
    if (recording) {
      return recordingCancelHint ? `${recordingLabel} ${recordingCancelHint}` : recordingLabel;
    }
    if (!ariaLabel) return overrideFormatted || placeholder || '';
    const state = showingKey ? keyText : placeholderText;
    const parts = [ariaLabel, state, stateMarker].filter((p) => p.length > 0);
    return parts.join(', ');
  });

  const startRecording = (): void => {
    recording = true;
    buttonEl?.focus();
  };

  const stopRecording = (): void => {
    recording = false;
  };

  const handleKeyDown = (event: KeyboardEvent): void => {
    if (!recording) {
      // While idle, Space / Enter on the focused button arms recording —
      // matches the standard button activation semantics so keyboard-only
      // users don't have to mouse-click the field.
      if (event.key === ' ' || event.key === 'Enter') {
        event.preventDefault();
        startRecording();
      }
      return;
    }
    // While recording every keystroke is consumed so the OS / palette can't
    // see partial combos. The native shortcut registration only commits
    // when a non-modifier key arrives; until then the surrounding form
    // stays inert.
    event.preventDefault();
    event.stopPropagation();
    // Bare Escape cancels recording without changing the stored value. Esc
    // *with* modifiers (Cmd+Esc, Ctrl+Esc) is a valid shortcut and is
    // committed by the capture path below — the cancel-on-Esc behaviour is
    // gated on "no modifiers held".
    if (
      event.key === 'Escape' &&
      !event.metaKey &&
      !event.ctrlKey &&
      !event.altKey &&
      !event.shiftKey
    ) {
      stopRecording();
      return;
    }
    const captured = captureFromKeyboardEvent(event, target, platform);
    if (captured === null) {
      // Pure modifier press, or an unmapped code (IntlBackslash etc.). Keep
      // recording so the user can release-and-retry instead of having the
      // field silently bail out.
      return;
    }
    onChange(captured);
    stopRecording();
  };

  const handleBlur = (): void => {
    // Losing focus mid-recording aborts the capture so the binding doesn't
    // commit half-typed when the user clicks elsewhere in the form.
    if (recording) stopRecording();
  };

  const handleTrailing = (event: MouseEvent, kind: Trailing): void => {
    // Stop the click from bubbling to the parent button (which would
    // arm recording mode immediately after we cleared the value).
    event.stopPropagation();
    event.preventDefault();
    onChange(kind === 'clear' || kind === 'disable' ? '' : undefined);
    // The change can remove this very (trailing) button from the DOM, which
    // would otherwise drop keyboard focus to <body>. Hand focus back to the
    // row's main recording button so keyboard/AT users stay oriented.
    buttonEl?.focus();
  };
</script>

<div class="hotkey-input">
  <button
    type="button"
    {id}
    bind:this={buttonEl}
    class="display"
    class:recording
    class:empty={!showingKey}
    class:invalid
    aria-label={buttonAriaLabel}
    aria-describedby={describedBy}
    onclick={startRecording}
    onkeydown={handleKeyDown}
    onblur={handleBlur}
  >
    {#if recording}
      <span class="hint">{recordingLabel}</span>
      {#if recordingCancelHint}
        <span class="cancel-hint">{recordingCancelHint}</span>
      {/if}
    {:else if showingKey}
      <span class="combo">{keyText}</span>
      {#if stateMarker}
        <span class="marker">{stateMarker}</span>
      {/if}
    {:else}
      <span class="hint">{placeholderText}</span>
      {#if stateMarker}
        <span class="marker">{stateMarker}</span>
      {/if}
    {/if}
  </button>
  {#each trailing as kind (kind)}
    <button
      type="button"
      class="clear"
      class:text-chip={kind === 'restore'}
      aria-label={trailingLabel(kind)}
      title={trailingLabel(kind)}
      onclick={(event) => handleTrailing(event, kind)}
    >
      {kind === 'restore' ? (restoreText ?? '') : '×'}
    </button>
  {/each}
</div>

<style>
  .hotkey-input {
    display: inline-flex;
    align-items: center;
    gap: 0.25rem;
  }
  .display {
    display: inline-flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.5rem;
    min-width: 11rem;
    padding: 0.3rem 0.6rem;
    border: 1px solid var(--border, rgba(255, 255, 255, 0.18));
    border-radius: 6px;
    background: var(--bg-elevated, rgba(255, 255, 255, 0.04));
    color: var(--fg, #f5f5f5);
    font-family: inherit;
    font-size: 0.95rem;
    text-align: left;
    cursor: pointer;
  }
  .display:hover {
    border-color: var(--border-hover, rgba(255, 255, 255, 0.32));
  }
  .display:focus-visible {
    outline: 2px solid var(--accent, #6aa6ff);
    outline-offset: 1px;
  }
  .display.invalid {
    border-color: var(--danger);
  }
  .display.recording {
    border-color: var(--accent, #6aa6ff);
    background: var(--bg-accent-soft, rgba(106, 166, 255, 0.16));
  }
  .display .hint {
    color: var(--muted, rgba(255, 255, 255, 0.55));
    font-style: italic;
  }
  .cancel-hint {
    margin-left: auto;
    color: var(--muted, rgba(255, 255, 255, 0.55));
    font-size: 0.75rem;
    font-style: normal;
  }
  .combo {
    font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
    letter-spacing: 0.02em;
  }
  /* Muted text marker ("Default") pushed to the trailing edge —
     mirrors the `.kind-badge` idiom (muted, small, tracked) rather than a
     pill, and stays legible without relying on colour alone. */
  .marker {
    margin-left: auto;
    color: var(--muted, rgba(255, 255, 255, 0.55));
    font-size: 0.7rem;
    letter-spacing: 0.04em;
    text-transform: uppercase;
  }
  .clear {
    width: 1.5rem;
    height: 1.5rem;
    padding: 0;
    border: 1px solid transparent;
    border-radius: 4px;
    background: transparent;
    color: var(--muted, rgba(255, 255, 255, 0.55));
    cursor: pointer;
    font-size: 1.1rem;
    line-height: 1;
  }
  .clear:hover {
    border-color: var(--border, rgba(255, 255, 255, 0.18));
    color: var(--fg, #f5f5f5);
  }
  /* The restore control reads as a short text chip rather than the square ×
     icon: auto width so the localized "Reset" / 「リセット」 / "Zurücksetzen"
     fits, and a persistent rounded border so it reads as clickable (the ×
     only borders on hover). Sentence case (no uppercase) keeps the longer
     locale words legible. */
  .clear.text-chip {
    width: auto;
    height: auto;
    padding: 0.12rem 0.55rem;
    border-color: var(--border, rgba(255, 255, 255, 0.18));
    border-radius: 999px;
    font-size: 0.75rem;
    white-space: nowrap;
  }
</style>
