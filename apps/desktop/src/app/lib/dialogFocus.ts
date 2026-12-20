// Keyboard containment for the palette's modal confirm dialogs. The palette
// resolves its shortcuts on a window-level keydown listener, so a dialog has
// to keep both its keystrokes and its focus to itself: a key that bubbles out
// (or lands on an element behind the overlay) would paste, delete or pin the
// entry the dialog is asking about.

const FOCUSABLE = [
  'button:not([disabled])',
  'input:not([disabled])',
  'select:not([disabled])',
  'textarea:not([disabled])',
  'a[href]',
  '[tabindex]:not([tabindex="-1"])',
].join(',');

// Cycles Tab / Shift+Tab through the dialog's own controls so focus never
// walks out onto the content behind the overlay. Every step is moved here
// rather than left to the browser: with macOS Full Keyboard Access off, the
// webview's own Tab skips buttons, and focus would land behind the dialog
// where its Escape handler can no longer hear it. When every control is
// disabled (a request in flight) focus parks on the dialog itself.
export const trapTabFocus = (event: KeyboardEvent, dialog: HTMLElement): void => {
  if (event.key !== 'Tab') return;
  event.preventDefault();
  const items = Array.from(dialog.querySelectorAll<HTMLElement>(FOCUSABLE));
  if (items.length === 0) {
    dialog.focus();
    return;
  }
  const active = document.activeElement;
  const index = active instanceof HTMLElement ? items.indexOf(active) : -1;
  const step = event.shiftKey ? -1 : 1;
  const next =
    index === -1
      ? event.shiftKey
        ? items.length - 1
        : 0
      : (index + step + items.length) % items.length;
  items[next]?.focus();
};

// Moves focus into the dialog on mount and hands it back to whatever held it
// before (normally the search box) on unmount, so the palette's keyboard flow
// resumes where the user left it instead of on `<body>`. Returns the cleanup.
export const holdDialogFocus = (dialog: HTMLElement): (() => void) => {
  const previous = document.activeElement;
  dialog.focus();
  return () => {
    if (previous instanceof HTMLElement && previous.isConnected) {
      previous.focus();
    }
  };
};

// A key still held when a dialog or menu closes keeps auto-repeating into
// whatever takes focus next — normally the search box, where a repeated Enter
// would paste the selected entry. Swallows that key's auto-repeats at the
// window, ahead of every other listener, until the key is released or a fresh
// press of it arrives.
export const swallowHeldKeyRepeats = (key: string): void => {
  const release = (): void => {
    window.removeEventListener('keydown', onKeydown, true);
    window.removeEventListener('keyup', onKeyup, true);
    window.removeEventListener('blur', release);
  };
  const onKeydown = (event: KeyboardEvent): void => {
    if (event.key !== key) return;
    if (!event.repeat) {
      release();
      return;
    }
    event.preventDefault();
    event.stopImmediatePropagation();
  };
  const onKeyup = (event: KeyboardEvent): void => {
    if (event.key === key) release();
  };
  window.addEventListener('keydown', onKeydown, true);
  window.addEventListener('keyup', onKeyup, true);
  window.addEventListener('blur', release);
};
