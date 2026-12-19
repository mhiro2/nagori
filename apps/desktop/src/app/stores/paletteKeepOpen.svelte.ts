// Keeping the palette open: the showing on screen stays up after a paste or a
// copy and while the user works in other apps, so one search can fill several
// input fields in turn. The backend owns the state (it decides whether a paste
// hides the palette and follows the app to paste into); this mirrors it for the
// toggle and for the window's focus / blur handling, which must not treat
// leaving and returning to a kept palette as closing and reopening it.
//
// Never carried to the next showing: Escape (or any other close) lets go, and
// the backend drops the keep with the showing.

import { currentPaletteSession, setPaletteKeptOpen } from '../lib/commands';
import { isTauri } from '../lib/tauri';
import { keepOpenState } from './paletteKeepOpenState.svelte';
import { showingNumber } from './paletteSession.svelte';

export { keepOpenState };

// Bumped by every change, so an answer that comes back after a newer toggle
// (or a release) does not overwrite it.
let changes = 0;

/// Keep the palette open (`kept`) or let it close after its next action.
export const setKeepOpen = async (kept: boolean): Promise<void> => {
  changes += 1;
  const change = changes;
  // Shown at once; the backend's answer settles it.
  keepOpenState.kept = kept;
  if (!isTauri()) return;
  let now: boolean;
  try {
    now = await setPaletteKeptOpen(showingNumber(), kept);
  } catch {
    now = false;
  }
  if (change === changes) keepOpenState.kept = now;
};

export const toggleKeepOpen = (): Promise<void> => setKeepOpen(!keepOpenState.kept);

/// The showing is closing (Escape, the close action): the keep goes with it.
/// The backend drops its side when the showing ends.
export const releaseKeepOpen = (): void => {
  changes += 1;
  keepOpenState.kept = false;
};

/// Whether the palette, focused again while kept open, is still the showing
/// that was kept — asked by showing number, so letting go of the keep in the
/// meantime does not turn the return into a new showing. The shortcut, the
/// tray or the Settings window can close the kept showing while the user is
/// elsewhere; then this focus belongs to a new showing and the keep is let go
/// here too.
export const returnedToKeptShowing = async (): Promise<boolean> => {
  const session = showingNumber();
  if (!isTauri() || session === undefined) return true;
  const now = await currentPaletteSession().catch(() => null);
  if (now === session) return true;
  releaseKeepOpen();
  return false;
};
