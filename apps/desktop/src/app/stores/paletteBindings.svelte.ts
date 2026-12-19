// The palette's live key bindings: the defaults for this platform with the
// user's remaps from Settings laid over them. One derivation for every surface
// that matches keystrokes against them — the palette's window handler and the
// menus that own the keyboard while open — so they can never disagree on what
// a chord does.

import { type Binding, buildBindings } from '../lib/keybindings';
import { capabilitiesState } from './capabilities.svelte';
import { settingsState } from './settings.svelte';

// The platform comes from the capability snapshot, so user overrides written
// as `CmdOrCtrl+...` (the canonical wire format from AppSettings) bind to the
// right physical modifier — Cmd on macOS, Ctrl on Windows/Linux. Falls back to
// macOS semantics until the snapshot hydrates.
export const currentPaletteBindings = (): readonly Binding[] =>
  buildBindings(
    settingsState.settings?.paletteHotkeys ?? {},
    capabilitiesState.capabilities?.platform,
  );
