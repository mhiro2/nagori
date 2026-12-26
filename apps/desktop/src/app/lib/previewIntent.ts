// When the compact layout shows a preview, and of which row.
//
// Looking through the list is enough to see what is in it: a preview opens on
// its own once the pointer or the cursor rests on a row, and goes when the
// user leaves. One opened by hand stays until it is closed by hand. This is
// only the decision, told in what the user did and what happened to the list;
// it knows nothing of the page, and every wait in the feature is one of its
// three timers.

/// The pointer has to rest on a row before it opens a preview; crossing the
/// list on the way elsewhere opens none.
export const HOVER_OPEN_MS = 80;
/// The cursor moved by a key is already a choice, so it hardly waits. A key held
/// at a fast repeat still passes rows by; at a slow one the preview follows.
export const KEY_OPEN_MS = 36;
/// With a preview up, another row's follows sooner: the user is comparing.
export const FOLLOW_MS = 32;
/// How long the pointer may be off the palette, cutting a corner, before a
/// preview that opened on its own goes.
export const LEAVE_MS = 300;
/// Rows passing under the pointer while the list scrolls are not chosen.
export const SCROLL_QUIET_MS = 150;

export type PreviewMode = 'closed' | 'automatic' | 'manual';
export type PreviewIntentState = { mode: PreviewMode; target: string | undefined };
/// A row as the decision sees it. `quiet` rows (masked or blocked ones) never
/// show by themselves.
export type IntentRow = { id: string; quiet: boolean };

type Pending = { row: IntentRow; timer: ReturnType<typeof setTimeout>; byPointer: boolean };

export type PreviewIntent = {
  /// The pointer moved, by hand, over a row.
  pointerOnRow: (row: IntentRow) => void;
  /// A key moved the cursor to a row.
  keyOnRow: (row: IntentRow | undefined) => void;
  /// The pointer is on the palette; `offRows` when on none of its rows, nor on
  /// the way from one to the preview.
  pointerOnPalette: (offRows: boolean) => void;
  /// The pointer is on the preview itself. Whether the preview's row is still
  /// the one meant: not once a key has chosen another, unless the preview was
  /// `clicked`.
  pointerOnPreview: (clicked?: boolean) => boolean;
  pointerAway: () => void;
  /// The list scrolls, and has stopped: whether the row the pointer had chosen
  /// is still under it.
  scrolling: () => void;
  scrolled: (isUnderPointer: (id: string) => boolean) => void;
  /// Something other than the user picks what is highlighted next (a typed
  /// query does), or the palette is out of sight: only one opened by hand stays.
  dropAutomatic: () => void;
  /// The highlighted row, after any change to it or to the list.
  highlighted: (row: IntentRow | undefined) => void;
  /// Something else has the user's attention: a menu, a dialog, a selection.
  setBusy: (busy: boolean) => void;
  /// There is no room to show one beside the list: none opens on its own until
  /// that changes.
  withhold: (withheld: boolean) => void;
  /// The preview is in use (text marked in it, a button held on it, its own
  /// dialog): it neither goes nor changes on account of the pointer.
  setHeld: (held: boolean) => void;
  isHeld: () => boolean;
  /// Open or close by hand.
  toggle: (row: IntentRow | undefined) => void;
  close: () => void;
  /// The palette was shown or hidden: as if nothing had happened yet.
  reset: () => void;
};

export const createPreviewIntent = (
  onChange: (state: PreviewIntentState) => void,
): PreviewIntent => {
  let mode: PreviewMode = 'closed';
  let target: string | undefined;
  let pending: Pending | undefined;
  let leaving: ReturnType<typeof setTimeout> | undefined;
  let quieting: ReturnType<typeof setTimeout> | undefined;
  let away = false;
  let busy = false;
  let held = false;
  let withheld = false;
  // The row whose preview was just closed, or was highlighted while something
  // else was going on. It opens again only by way of another row, so a hand
  // resting on the mouse does not bring back what was just put away.
  let dismissed: string | undefined;
  let highlightedId: string | undefined;

  const cancelPending = (): void => {
    if (pending) clearTimeout(pending.timer);
    pending = undefined;
  };
  const cancelLeaving = (): void => {
    clearTimeout(leaving);
    leaving = undefined;
  };
  const set = (nextMode: PreviewMode, nextTarget: string | undefined): void => {
    if (nextMode === 'closed') {
      cancelPending();
      cancelLeaving();
    }
    if (mode === nextMode && target === nextTarget) return;
    mode = nextMode;
    target = nextTarget;
    onChange({ mode, target });
  };
  const close = (): void => set('closed', undefined);

  const land = (): void => {
    if (!pending) return;
    // As the list has it now: it may have been masked while it waited.
    const { row } = pending;
    pending = undefined;
    if (mode === 'manual') set('manual', row.id);
    else if (row.quiet) close();
    else set('automatic', row.id);
  };
  const wait = (row: IntentRow, byPointer: boolean): void => {
    cancelPending();
    const open = byPointer ? HOVER_OPEN_MS : KEY_OPEN_MS;
    const delay = mode === 'closed' ? open : byPointer ? FOLLOW_MS : KEY_OPEN_MS;
    const quiet = byPointer && quieting !== undefined ? SCROLL_QUIET_MS : 0;
    pending = { row, byPointer, timer: setTimeout(land, quiet + delay) };
  };
  const choose = (row: IntentRow, byPointer: boolean): void => {
    if (row.id === target) {
      // Back on the row it already shows.
      cancelPending();
      return;
    }
    const barred = mode === 'closed' && (busy || withheld || row.id === dismissed);
    if (!barred) dismissed = undefined;
    if (barred || (mode === 'closed' && row.quiet)) {
      cancelPending();
      return;
    }
    if (pending?.row.id === row.id) return;
    wait(row, byPointer);
  };
  const leave = (): void => {
    if (mode !== 'automatic' || held || leaving !== undefined) return;
    leaving = setTimeout(() => {
      leaving = undefined;
      close();
    }, LEAVE_MS);
  };
  // The row the pointer had chosen is not going to be shown after all, but it
  // is highlighted: the preview must not stay on another one.
  const abandon = (): void => {
    if (!pending?.byPointer) return;
    cancelPending();
    if (mode === 'manual') set('manual', highlightedId);
    else if (highlightedId !== target) leave();
  };
  const back = (): void => {
    away = false;
    cancelLeaving();
  };

  return {
    pointerOnRow: (row) => {
      back();
      if (!held) choose(row, true);
    },
    keyOnRow: (row) => {
      if (row) choose(row, false);
    },
    pointerOnPalette: (offRows) => {
      // Crossed on the way elsewhere, not rested on.
      if (offRows && mode === 'closed' && pending?.byPointer) cancelPending();
      // One left on another row than the highlighted one still goes.
      if (mode === 'automatic' && !pending && highlightedId !== target) away = false;
      else back();
    },
    pointerOnPreview: (clicked = false) => {
      back();
      if (!clicked && pending && !pending.byPointer) return false;
      // Rows crossed on the way here.
      cancelPending();
      return true;
    },
    pointerAway: () => {
      away = true;
      abandon();
      leave();
    },
    scrolling: () => {
      clearTimeout(quieting);
      quieting = setTimeout(() => (quieting = undefined), SCROLL_QUIET_MS);
      if (pending?.byPointer) wait(pending.row, true);
    },
    scrolled: (isUnderPointer) => {
      if (pending?.byPointer && !isUnderPointer(pending.row.id)) abandon();
    },
    dropAutomatic: () => {
      cancelPending();
      if (mode === 'automatic') close();
    },
    highlighted: (row) => {
      highlightedId = row?.id;
      if (pending && pending.row.id !== row?.id) cancelPending();
      if (row === undefined) {
        if (mode === 'automatic') close();
        else if (mode === 'manual') set('manual', undefined);
        return;
      }
      if (pending) {
        // The row was found to hold a secret while it waited.
        if (row.quiet && mode === 'closed') cancelPending();
        else pending.row = row;
        return;
      }
      if (mode === 'manual') set('manual', row.id);
      // The list changed under it, or its row was masked meanwhile.
      else if (mode === 'automatic' && (row.id !== target || row.quiet)) close();
    },
    setBusy: (next) => {
      if (busy === next) return;
      busy = next;
      dismissed = highlightedId;
      if (mode === 'closed') cancelPending();
      else if (mode === 'automatic') close();
    },
    withhold: (next) => {
      withheld = next;
      if (withheld) {
        cancelPending();
        if (mode === 'automatic') close();
      }
    },
    setHeld: (next) => {
      if (held === next) return;
      held = next;
      if (held) cancelLeaving();
      else if (away) leave();
    },
    isHeld: () => held,
    toggle: (row) => {
      cancelPending();
      if (mode === 'closed') {
        dismissed = undefined;
        set('manual', row?.id);
        return;
      }
      dismissed = highlightedId;
      close();
    },
    close,
    reset: () => {
      close();
      cancelPending();
      clearTimeout(quieting);
      quieting = undefined;
      away = false;
      held = false;
      withheld = false;
      dismissed = undefined;
    },
  };
};
