// How the palette behaves when it is shown again. Two reasons to reopen it are
// told apart by how the previous showing ended:
//
// - It ended with an action that hides the palette (a paste or a copy): the
//   user got what they came for, so the next open starts a new paste — the
//   query, filters and multi-selection are cleared and the recent list shows.
// - It was dismissed without acting (Escape, clicking away, the hotkey): the
//   user may come back to the same search, so the next open resumes it with
//   the query selected (typing replaces it, arrows / Enter continue), and any
//   filters kept from last time are called out until the user changes them.
//
// Either way, focus lands in the search box and the cursor on the first row
// with the list scrolled to the top: the entries copied since the last showing
// are the likeliest target, not the row that was highlighted back then.

import { currentPaletteSession } from '../lib/commands';
import { isTauri } from '../lib/tauri';
import { keepOpenState } from './paletteKeepOpenState.svelte';

export type ReopenMode = 'fresh' | 'resume';

let endedWithAction = false;
// The backend's number for the showing on screen (`current_palette_session`).
// One identity for everything that has to belong to a single showing: the
// session-ending actions started in it, the paste failure notices they raise
// (which carry the number of the showing their paste started in) and the
// placement the palette asks for once it is laid out. `undefined` while a new
// showing's number is still being learned, so nothing from an earlier showing
// can be taken for this one meanwhile.
let session: number | undefined;
let sessionLearned: Promise<number | undefined> = Promise.resolve(undefined);
// Session-ending IPCs started in the current showing and still awaiting their
// result — only those that hide the palette: one started while the palette is
// kept open leaves it up, so neither its result nor a failure notice it raises
// says anything about how the showing ended.
let inFlightHere = 0;
// Bumped when the user explicitly dismisses the palette (Escape, the close
// action): the actions still running were abandoned with that showing — the
// backend drops them — so they no longer count for how it ended.
let abandoned = 0;

/// The backend's number for the showing on screen, once learned.
export const currentShowing = (): Promise<number | undefined> => sessionLearned;

/// The same number for a command sent right away (a copy that keeps the
/// palette open): `undefined` in the moment before it is learned, when the
/// backend acts for the open showing.
export const showingNumber = (): number | undefined => session;
// Bumped every time the palette is dismissed. An action that awaits before
// sending its command (settling the search, listing paste options) captures it
// first and gives up if it moved, so an Enter / delete still waiting on a
// search when the user pressed Escape or clicked away never runs once the
// palette is gone. Plain counter (not reactive) — only actions compare it.
let generation = 0;

export const paletteSessionState = $state<{ filtersRetained: boolean }>({
  filtersRetained: false,
});

/// Run an IPC that hides the palette on success, recording that the session
/// ended with an action once it succeeds. A rejection alone proves nothing
/// either way — a copy can fail before the palette hides, or the user can have
/// clicked away meanwhile — so failures that happen *after* the hide are
/// reported separately by the backend's `paste_failed` event
/// (`noteActionEndedAfterHide`).
///
/// The result only speaks for the showing the action started in: one that
/// comes back after the palette was shown again (a paste waiting out its delay)
/// was already accounted for by that reopen (see `takeReopenMode`).
///
/// `action` receives the number of the showing it started in, to send with
/// its command (see `currentShowing`). A failure that comes back once the
/// palette has been shown again is reported as cancelled: it belongs to a
/// showing that is gone, and must not land in the new one's status bar (the
/// backend's `paste_failed` notice still tells the user).
export const runSessionEndingAction = async <T>(
  action: (session: number | undefined) => Promise<T>,
): Promise<T> => {
  // Each showing gets its own `sessionLearned`, so its identity tells, without
  // waiting for the number, whether the palette was shown again since.
  const startedIn = sessionLearned;
  const startedBefore = abandoned;
  const here = (): boolean => startedIn === sessionLearned && startedBefore === abandoned;
  // Taken when the action starts, as the backend decides then whether it
  // hides the palette: letting go of the keep meanwhile does not make it hide.
  const hides = !keepOpenState.kept;
  if (hides) inFlightHere += 1;
  try {
    const number = await startedIn;
    // Shown again (or dismissed with Escape) while the number was still being
    // learned: the action belongs to a showing that is gone, so it is never
    // sent — the new showing could otherwise be the one it acts for.
    if (!here()) throw SUPERSEDED;
    const result = await action(number);
    // A palette kept open stays up after the action, so the showing did not
    // end with it: an Escape afterwards resumes the search like any other
    // dismissal.
    if (here() && hides) endedWithAction = true;
    return result;
  } catch (err) {
    if (!here()) throw SUPERSEDED;
    throw err;
  } finally {
    if (here() && hides) inFlightHere -= 1;
  }
};

// What an action from a replaced showing rejects with: shaped like the
// backend's `cancelled` error, which callers already leave unreported.
const SUPERSEDED = Object.freeze({
  code: 'cancelled',
  message: 'the palette was shown again',
  recoverable: true,
});

/// The backend reported an auto-paste failure, which it only does after the
/// palette hid and the copy landed. Counts as an ending only for the showing
/// the paste started in (`startedIn`, from the notice) while one of its
/// actions is still running: a late notice from an earlier showing's paste, or
/// a hotkey re-paste with the palette closed (no showing), decides nothing.
export const noteActionEndedAfterHide = (startedIn: number | undefined): void => {
  if (startedIn !== undefined && startedIn === session && inFlightHere > 0) {
    endedWithAction = true;
  }
};

/// The current showing of the palette, to compare against later with
/// `isPaletteSessionCurrent`.
export const paletteSessionToken = (): number => generation;

/// Whether the showing `token` was taken in is still the one on screen.
export const isPaletteSessionCurrent = (token: number): boolean => token === generation;

/// The palette is being dismissed (Escape, clicking away, the close action):
/// actions started while it was up must not reach the backend any more.
export const endPaletteSession = (): void => {
  generation += 1;
};

/// The user dismissed the palette on purpose (Escape, the close action): end
/// the showing like any dismissal, and let go of the actions still running in
/// it. The backend drops those (their showing is over), so they say nothing
/// about how the showing ended and the next opening resumes it. A click away
/// cannot be told from the hide that follows a paste, so it stays a plain
/// `endPaletteSession`.
export const dismissPaletteSession = (): void => {
  endPaletteSession();
  abandoned += 1;
  inFlightHere = 0;
};

/// Called when the palette is shown again: which kind of reopen this is.
///
/// An action from the last showing still running now is, almost always, a
/// paste waiting out its delay after the palette hid — the copy already
/// landed — so the palette starts fresh rather than bringing back the search
/// it was pasted from, and that action's late result is kept from deciding the
/// *next* reopen.
///
/// It also starts learning the new showing's number (see `session`).
export const takeReopenMode = (): ReopenMode => {
  const mode: ReopenMode = endedWithAction || inFlightHere > 0 ? 'fresh' : 'resume';
  endedWithAction = false;
  inFlightHere = 0;
  session = undefined;
  const learning: Promise<number | undefined> = (
    isTauri() ? currentPaletteSession() : Promise.resolve(null)
  )
    .catch(() => null)
    .then((id) => {
      if (sessionLearned === learning) session = id ?? undefined;
      return id ?? undefined;
    });
  sessionLearned = learning;
  return mode;
};

export const setFiltersRetained = (retained: boolean): void => {
  paletteSessionState.filtersRetained = retained;
};

/// Test-only reset of the module-private state.
export const resetPaletteSessionForTest = (): void => {
  endedWithAction = false;
  session = undefined;
  sessionLearned = Promise.resolve(undefined);
  inFlightHere = 0;
  abandoned = 0;
  generation = 0;
  paletteSessionState.filtersRetained = false;
};
