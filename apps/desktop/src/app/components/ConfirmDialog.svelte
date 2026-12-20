<script lang="ts">
  import { onDestroy, type Snippet } from 'svelte';

  import { holdDialogFocus, swallowHeldKeyRepeats, trapTabFocus } from '../lib/dialogFocus';
  import Icon, { type IconName } from './Icon.svelte';

  // The frame shared by the in-app confirm dialogs: a card over a scrim with
  // an icon, a title, the body, an optional error and a Cancel / confirm pair.
  // The owning dialog keeps its own work (the request, its error mapping, any
  // window listeners) and drives this frame through `busy` and `error`.
  type Props = {
    // `danger` paints the icon, callout and confirm button in the danger
    // colour, for confirmations that destroy or expose data.
    tone?: 'default' | 'danger';
    icon: IconName;
    // `alertdialog` for a confirmation the user must answer before going on.
    role?: 'dialog' | 'alertdialog';
    title: string;
    description: string;
    // The consequence that must not be skimmed past, set apart in a tinted box.
    callout?: string | undefined;
    cancelLabel: string;
    confirmLabel: string;
    // While true both buttons are disabled and Escape / Enter do nothing.
    busy?: boolean;
    error?: string | undefined;
    // When true the dialog itself takes the initial focus and Enter on it
    // confirms (the action the user just asked for, e.g. Enter to open a link).
    // Otherwise focus starts on Cancel, so a reflexive Enter backs out.
    enterConfirms?: boolean;
    testid: string;
    confirmTestId: string;
    onConfirm: () => void;
    onCancel: () => void;
    // Extra body content shown between the description and the callout.
    children?: Snippet;
  };

  const {
    tone = 'default',
    icon,
    role = 'dialog',
    title,
    description,
    callout,
    cancelLabel,
    confirmLabel,
    busy = false,
    error,
    enterConfirms = false,
    testid,
    confirmTestId,
    onConfirm,
    onCancel,
    children,
  }: Props = $props();

  const id = $props.id();
  const titleId = `${id}-title`;
  const descId = `${id}-desc`;

  let dialogEl = $state<HTMLDivElement | undefined>(undefined);
  let cancelEl = $state<HTMLButtonElement | undefined>(undefined);

  // Move focus into the dialog on mount — onto the dialog when Enter confirms,
  // onto Cancel otherwise — and hand it back to whatever held it (normally the
  // search box or the Settings control) on close.
  $effect(() => {
    const target = enterConfirms ? dialogEl : cancelEl;
    if (target) {
      return holdDialogFocus(target);
    }
  });

  // Once a failed request re-enables the buttons, put focus back on Cancel
  // where it started, instead of leaving it parked on the dialog.
  let wasBusy = false;
  $effect(() => {
    if (wasBusy && !busy && !enterConfirms && document.activeElement === dialogEl) {
      cancelEl?.focus();
    }
    wasBusy = busy;
  });

  // Enter or Escape usually closes the dialog, and the key may still be held
  // as it goes — including the Enter that raised it, if Cancel was clicked
  // before its first repeat. Its auto-repeat must not carry on into the
  // palette, where Enter pastes the entry and Escape hides the window. Only
  // repeats are swallowed, so a key that is not held is unaffected.
  onDestroy(() => {
    swallowHeldKeyRepeats('Enter');
    swallowHeldKeyRepeats('Escape');
  });

  // Hiding the window (the palette dismissed, the Settings window closed)
  // leaves the dialog mounted, waiting behind whatever takes focus when the
  // window comes back. Treat hiding as Cancel: the user asks again. A request
  // already running is left to finish and close the dialog itself.
  const cancelWhenHidden = (): void => {
    if (document.visibilityState === 'hidden' && !busy) onCancel();
  };
  $effect(() => {
    document.addEventListener('visibilitychange', cancelWhenHidden);
    return () => document.removeEventListener('visibilitychange', cancelWhenHidden);
  });

  // A short window can leave the body taller than the room it gets; it then
  // scrolls on its own above the buttons. The overflow is tracked so the body
  // joins the Tab order only while it actually scrolls.
  let contentEl = $state<HTMLDivElement | undefined>(undefined);
  let overflowing = $state(false);
  const measure = (): void => {
    overflowing = contentEl !== undefined && contentEl.scrollHeight > contentEl.clientHeight + 1;
  };
  $effect(() => {
    const el = contentEl;
    if (!el) return;
    void error;
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    for (const child of Array.from(el.children)) observer.observe(child);
    return () => observer.disconnect();
  });

  // The scrolling keys move the body from anywhere in the dialog — the dialog
  // itself, a button or the body — so the end of a long host or warning can be
  // read without reaching for the mouse. The dialog has no other use for them.
  const scrollBody = (event: KeyboardEvent): boolean => {
    const el = contentEl;
    if (!el || event.metaKey || event.ctrlKey || event.altKey) return false;
    measure();
    if (!overflowing) return false;
    const line = 40;
    const page = Math.max(line, el.clientHeight - line);
    switch (event.key) {
      case 'ArrowDown':
        el.scrollTop += line;
        return true;
      case 'ArrowUp':
        el.scrollTop -= line;
        return true;
      case 'PageDown':
        el.scrollTop += page;
        return true;
      case 'PageUp':
        el.scrollTop -= page;
        return true;
      case 'End':
        el.scrollTop = el.scrollHeight;
        return true;
      case 'Home':
        el.scrollTop = 0;
        return true;
      default:
        return false;
    }
  };

  const confirm = (): void => {
    if (busy) return;
    // Park focus on the dialog before the buttons disable themselves: a
    // focused button that turns disabled drops focus to <body>, and keys typed
    // while the request runs would then bypass the dialog's containment.
    dialogEl?.focus();
    onConfirm();
  };
</script>

<!-- A press on the scrim must not take focus away from the dialog: with focus
     on <body>, Tab and Escape would bypass the dialog's handlers. -->
<div
  class="overlay"
  role="presentation"
  data-testid={`${testid}-overlay`}
  onmousedown={(e) => {
    if (e.target === e.currentTarget) e.preventDefault();
  }}
>
  <div
    class="card"
    class:danger={tone === 'danger'}
    {role}
    tabindex="-1"
    aria-modal="true"
    aria-labelledby={titleId}
    aria-describedby={descId}
    aria-busy={busy}
    data-testid={testid}
    bind:this={dialogEl}
    onkeydown={(e) => {
      // Every key stops here. The palette resolves its shortcuts on a window
      // listener, so anything that bubbled out would act on the list behind
      // the dialog — Enter on Cancel would paste the selected entry, ⌘⌫ would
      // delete it. The browser's own handling (button activation) is left
      // intact because nothing but Escape, Enter-on-dialog and Tab is
      // cancelled.
      e.stopPropagation();
      if (e.key === 'Escape') {
        e.preventDefault();
        if (!busy) onCancel();
        return;
      }
      // An auto-repeated Enter is never a decision: the Enter that raised the
      // dialog (Enter to open a link) may still be held as it appears. Block
      // the repeat before it can confirm on the dialog or activate a focused
      // button; a fresh press after letting go works as usual.
      if (e.key === 'Enter' && e.repeat) {
        e.preventDefault();
        return;
      }
      // Enter confirms only while focus is on the dialog itself. Once focus
      // sits on a button, the browser activates that button instead, so the
      // Cancel path is honoured.
      if (e.key === 'Enter' && e.target === dialogEl) {
        e.preventDefault();
        if (enterConfirms) confirm();
        return;
      }
      if (scrollBody(e)) {
        e.preventDefault();
        return;
      }
      trapTabFocus(e, e.currentTarget);
    }}
  >
    <!-- While it scrolls, the body is a focusable region so a Tab stop can
         reach it as well; when it fits it stays out of the Tab order. A
         scrollable region has to take focus to be scrolled from the keyboard,
         which the static check cannot see through the conditional role. -->
    <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
    <div
      class="content"
      bind:this={contentEl}
      role={overflowing ? 'region' : undefined}
      aria-labelledby={overflowing ? titleId : undefined}
      tabindex={overflowing ? 0 : undefined}
      data-testid={`${testid}-body`}
    >
      <div class="head">
        <span class="glyph" aria-hidden="true"><Icon name={icon} size={17} /></span>
        <h2 class="title" id={titleId}>{title}</h2>
      </div>
      <div class="body" id={descId}>
        <p class="description">{description}</p>
        {@render children?.()}
        {#if callout}
          <p class="callout">{callout}</p>
        {/if}
      </div>
      {#if error}
        <p class="error" role="alert">{error}</p>
      {/if}
    </div>
    <div class="actions">
      <button
        type="button"
        class="button secondary"
        data-testid={`${testid}-cancel`}
        disabled={busy}
        bind:this={cancelEl}
        onclick={onCancel}
      >
        {cancelLabel}
      </button>
      <button
        type="button"
        class="button confirm"
        data-testid={confirmTestId}
        disabled={busy}
        onclick={confirm}
      >
        {confirmLabel}
      </button>
    </div>
  </div>
</div>

<style>
  .overlay {
    position: fixed;
    inset: 0;
    z-index: 50;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 16px;
    background: var(--dialog-scrim);
  }
  /* The palette window is transparent with a rounded frame, so the scrim
     follows the frame's corners instead of tinting the desktop beyond them. */
  :global(:root[data-window='main']) .overlay {
    border-radius: 16px;
  }
  .card {
    --tone: var(--accent);
    display: flex;
    flex-direction: column;
    width: min(440px, 100%);
    max-height: 100%;
    overflow: hidden;
    border: 1px solid var(--dialog-border);
    border-radius: 12px;
    background: var(--dialog-bg);
    color: var(--fg);
    box-shadow: var(--dialog-shadow);
  }
  .card.danger {
    --tone: var(--danger);
  }
  .card:focus {
    outline: none;
  }
  /* The text scrolls on its own when the window is short, so the buttons
     below always stay reachable. The icon sits beside the title only; the
     body runs the full width of the card. */
  .content {
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-height: 0;
    padding: 18px 20px 4px;
    overflow-y: auto;
  }
  .content:focus-visible {
    outline: 2px solid var(--focus-ring);
    outline-offset: -2px;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .glyph {
    display: inline-flex;
    flex: none;
    align-items: center;
    justify-content: center;
    width: 28px;
    height: 28px;
    border-radius: 8px;
    background: color-mix(in srgb, var(--tone) 14%, transparent);
    color: var(--tone);
  }
  .title {
    flex: 1;
    min-width: 0;
    margin: 0;
    font-size: 15px;
    font-weight: 600;
    line-height: 1.35;
    overflow-wrap: anywhere;
  }
  .body {
    display: flex;
    flex-direction: column;
    gap: 10px;
    font-size: 13px;
    line-height: 1.5;
    overflow-wrap: anywhere;
  }
  .body p {
    margin: 0;
  }
  .callout {
    padding: 8px 10px;
    border: 1px solid color-mix(in srgb, var(--tone) 32%, transparent);
    border-radius: 8px;
    background: color-mix(in srgb, var(--tone) 10%, transparent);
    font-weight: 500;
  }
  .error {
    margin: 0;
    color: var(--danger);
    font-size: 13px;
    line-height: 1.45;
    overflow-wrap: anywhere;
  }
  .actions {
    display: flex;
    flex: none;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 8px;
    padding: 16px 20px 20px;
  }
  .button {
    min-width: 84px;
    min-height: 30px;
    padding: 5px 14px;
    border: 1px solid transparent;
    border-radius: 7px;
    font: inherit;
    font-size: 13px;
    font-weight: 500;
    line-height: 1.35;
    cursor: pointer;
  }
  .secondary {
    border-color: var(--dialog-border);
    background: var(--settings-control-solid);
    color: var(--fg);
  }
  .secondary:hover:not(:disabled) {
    background: var(--settings-control-solid-hover);
  }
  .confirm {
    background: var(--tone);
    color: var(--accent-fg);
    font-weight: 600;
  }
  .confirm:hover:not(:disabled) {
    filter: brightness(1.08);
  }
  .button:focus-visible {
    outline: 2px solid var(--focus-ring);
    outline-offset: 2px;
  }
  .button:disabled {
    opacity: 0.5;
    cursor: progress;
  }
</style>
