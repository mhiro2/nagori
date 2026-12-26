// Keyboard-first bindings for the palette. The actual global shortcut is
// registered on the Rust side via `tauri-plugin-global-shortcut`; the entries
// below describe the in-window navigation contract used by Palette.svelte.
//
// Human-readable labels for each action live in the i18n dictionaries
// (`palette.hints.*` and `keybindings.*`) and are looked up by the consumer.

import { isTauri } from './tauri';
import type { PaletteHotkeyAction, Platform, SecondaryHotkeyAction } from './types';

export type PaletteAction =
  | 'select-next'
  | 'select-prev'
  | 'select-first'
  | 'select-last'
  | 'confirm'
  | 'confirm-alternate-format'
  | 'copy'
  | 'open-actions'
  | 'toggle-pin'
  | 'toggle-keep-open'
  | 'delete'
  | 'clear-query'
  | 'clear-history'
  | 'open-preview'
  | 'preview-quick-look'
  | 'open-settings'
  | 'multi-toggle'
  | 'multi-select-all'
  | 'multi-extend-next'
  | 'multi-extend-prev'
  | 'close';

export type Binding = {
  action: PaletteAction;
  key: string;
  meta?: boolean;
  ctrl?: boolean;
  shift?: boolean;
  alt?: boolean;
};

// A default binding, optionally tied to the setting that can replace it.
//
// `slot` names the `paletteHotkeys` entry (Settings → Shortcuts → In the
// palette) that replaces or switches off this one binding. Bindings without a
// slot are fixed: the arrows, Enter and Escape always do what they say, so a
// setting can add a chord for moving the cursor (Ctrl+N / Ctrl+P) without ever
// taking the arrows away. `macOnly` bindings only exist on macOS.
export type DefaultBinding = Binding & {
  slot?: PaletteHotkeyAction;
  macOnly?: boolean;
};

// Defaults are written with `meta: true` standing in for the *primary OS
// modifier* — Cmd on macOS, Ctrl on Windows/Linux. `paletteBindingsFor`
// rewrites those to `ctrl: true` on non-mac hosts so the same logical
// binding fires under the modifier that platform's users actually press.
// The literal `ctrl: true` entries (Ctrl+N / Ctrl+P) stay verbatim: they come
// from the Emacs convention and are independent of the primary-modifier swap.
export const PALETTE_BINDINGS: readonly DefaultBinding[] = [
  { action: 'select-next', key: 'ArrowDown' },
  { action: 'select-prev', key: 'ArrowUp' },
  // On Windows/Linux the primary-modifier swap makes Ctrl+P the pin chord, so
  // these extra cursor keys ship on macOS only. Users elsewhere can bind them
  // once Ctrl+P (or Ctrl+N) is free.
  { action: 'select-next', key: 'n', ctrl: true, slot: 'select-next', macOnly: true },
  { action: 'select-prev', key: 'p', ctrl: true, slot: 'select-previous', macOnly: true },
  { action: 'select-first', key: 'Home' },
  { action: 'select-last', key: 'End' },
  { action: 'confirm', key: 'Enter' },
  {
    action: 'confirm-alternate-format',
    key: 'Enter',
    meta: true,
    shift: true,
    slot: 'paste-as-plain',
  },
  { action: 'copy', key: 'Enter', meta: true, slot: 'copy-without-paste' },
  { action: 'open-actions', key: 'k', meta: true, slot: 'open-actions' },
  { action: 'toggle-pin', key: 'p', meta: true, slot: 'pin' },
  // Keeping the palette open is the window-level sibling of pinning an entry,
  // so it takes the pin chord with Shift (⌘⇧P / Ctrl+Shift+P). Not a global
  // shortcut: it acts on the showing on screen, and pressing it again lets go.
  { action: 'toggle-keep-open', key: 'p', meta: true, shift: true, slot: 'keep-open' },
  { action: 'delete', key: 'Backspace', meta: true, slot: 'delete' },
  // Clearing the whole history is the destructive escalation of the
  // single-row delete above, so it takes the same key with an extra modifier
  // (⌘⌥⌫ / Ctrl+Alt+Backspace). It is deliberately *not* a global shortcut:
  // the palette has to be open, and a confirmation dialog stands in front of
  // it, so a mistyped chord cannot erase the history unattended.
  { action: 'clear-history', key: 'Backspace', meta: true, alt: true },
  { action: 'open-settings', key: ',', meta: true },
  // `j` is unused as a shortcut elsewhere in the palette and Cmd+J has
  // no OS-reserved meaning on macOS, so it can serve as the keyboard
  // toggle for multi-select without stealing typing in the search box.
  // (Plain Space would conflict with typing a literal space; Cmd+A
  // would break the input's native select-all-text behaviour.)
  { action: 'multi-toggle', key: 'j', meta: true, slot: 'multi-select' },
  { action: 'multi-select-all', key: 'a', meta: true, shift: true },
  // Shift+↑/↓ grows or shrinks a contiguous multi-selection from the cursor,
  // the list-view convention. Inside a search box holding text the same chord
  // extends the text selection instead (see `yieldsToTextField`).
  { action: 'multi-extend-next', key: 'ArrowDown', shift: true },
  { action: 'multi-extend-prev', key: 'ArrowUp', shift: true },
  // Cmd+Y matches the Finder "Quick Look" menu accelerator; plain Space
  // would conflict with typing a literal space into the search box and is
  // intentionally avoided here for the same reason multi-toggle uses
  // Cmd+J rather than Space.
  { action: 'preview-quick-look', key: 'y', meta: true },
  // Toggle the full-width expanded preview (where image keyboard zoom lives).
  // `e` for "expand"; Cmd+E / Ctrl+E has no OS-reserved palette meaning.
  { action: 'open-preview', key: 'e', meta: true, slot: 'open-preview' },
  { action: 'close', key: 'Escape' },
];

// Resolve the default binding set for a given platform: drop the macOS-only
// bindings elsewhere, and swap the mac-shaped `meta: true` for `ctrl: true` on
// Windows/Linux so the literal modifier the user presses actually matches.
export const paletteBindingsFor = (platform: Platform | undefined): readonly DefaultBinding[] => {
  if (macOsLikePlatform(platform)) return PALETTE_BINDINGS;
  const out: DefaultBinding[] = [];
  for (const b of PALETTE_BINDINGS) {
    if (b.macOnly) continue;
    if (b.meta) {
      const { meta: _meta, ...rest } = b;
      out.push({ ...rest, ctrl: true });
    } else {
      out.push(b);
    }
  }
  return out;
};

// Modifier the platform treats as its "primary" accelerator — Cmd on
// macOS, Ctrl on Windows/Linux. Shared by mouse handlers (ctrl/⌘-click
// multi-select) and any non-keyboard surface that needs the same
// per-platform behaviour the default bindings give the keyboard.
export const isPrimaryModifierHeld = (
  event: { metaKey?: boolean; ctrlKey?: boolean },
  platform: Platform | undefined,
): boolean => (macOsLikePlatform(platform) ? !!event.metaKey : !!event.ctrlKey);

// The palette action each `paletteHotkeys` setting drives.
const ACTION_FROM_OVERRIDE: Record<PaletteHotkeyAction, PaletteAction> = {
  'select-next': 'select-next',
  'select-previous': 'select-prev',
  pin: 'toggle-pin',
  'keep-open': 'toggle-keep-open',
  'open-actions': 'open-actions',
  'multi-select': 'multi-toggle',
  delete: 'delete',
  'paste-as-plain': 'confirm-alternate-format',
  'copy-without-paste': 'copy',
  clear: 'clear-query',
  'open-preview': 'open-preview',
};

const isPaletteHotkeyAction = (value: string): value is PaletteHotkeyAction =>
  Object.prototype.hasOwnProperty.call(ACTION_FROM_OVERRIDE, value);
const PALETTE_HOTKEY_SLOTS: readonly PaletteHotkeyAction[] =
  Object.keys(ACTION_FROM_OVERRIDE).filter(isPaletteHotkeyAction);

// A setting's built-in binding on this platform, without the table metadata.
const slotDefault = (slot: PaletteHotkeyAction, platform?: Platform): Binding | null => {
  const found = paletteBindingsFor(platform).find((b) => b.slot === slot);
  if (!found) return null;
  const { slot: _slot, macOnly: _macOnly, ...binding } = found;
  return binding;
};

// Resolve the built-in default accelerator for an overridable palette action,
// already formatted in the platform's idiom (`⌘P` on macOS, `Ctrl+P` on
// Windows/Linux). Returns `null` for actions that ship without a default on
// this platform (`clear` everywhere, the extra cursor keys off macOS), so the
// Settings UI shows them as "not set" instead of inventing a binding.
export const defaultPaletteAccelerator = (
  action: PaletteHotkeyAction,
  platform?: Platform,
): string | null => {
  const binding = slotDefault(action, platform);
  return binding ? formatBinding(binding, platform) : null;
};

// Always compare keys case-insensitively so a binding stored as `p` still
// matches `event.key === 'P'` when Shift is held — `KeyboardEvent.key`
// follows the OS' shifted output, which would otherwise dodge the binding.
// The recorder stores the space bar as `Space`; the DOM reports `' '`.
const eventKey = (event: KeyboardEvent): string => (event.key === ' ' ? 'Space' : event.key);
const matches = (binding: Binding, event: KeyboardEvent): boolean =>
  binding.key.toLowerCase() === eventKey(event).toLowerCase() &&
  (binding.meta ?? false) === (event.metaKey || false) &&
  (binding.ctrl ?? false) === (event.ctrlKey || false) &&
  (binding.shift ?? false) === (event.shiftKey || false) &&
  (binding.alt ?? false) === (event.altKey || false);

const sameShortcut = (a: Binding, b: Binding): boolean =>
  a.key.toLowerCase() === b.key.toLowerCase() &&
  (a.meta ?? false) === (b.meta ?? false) &&
  (a.ctrl ?? false) === (b.ctrl ?? false) &&
  (a.shift ?? false) === (b.shift ?? false) &&
  (a.alt ?? false) === (b.alt ?? false);

// Multi-character keys we accept verbatim. Restricted to the `KeyboardEvent.key`
// names the palette actually reacts to so an unknown token (e.g. `Command`,
// which is not a recognised modifier alias) gets rejected at parse time
// instead of silently being stored as the `key` field. Without this guard,
// `Command+Backspace` would parse as a bare `Backspace` binding because
// `Command` isn't a known modifier and falls through to the `key` slot.
const NAMED_KEYS: ReadonlySet<string> = new Set([
  'ArrowUp',
  'ArrowDown',
  'ArrowLeft',
  'ArrowRight',
  'Enter',
  'Escape',
  'Tab',
  'Space',
  'Backspace',
  'Delete',
  'Insert',
  'Home',
  'End',
  'PageUp',
  'PageDown',
  'F1',
  'F2',
  'F3',
  'F4',
  'F5',
  'F6',
  'F7',
  'F8',
  'F9',
  'F10',
  'F11',
  'F12',
  'F13',
  'F14',
  'F15',
  'F16',
  'F17',
  'F18',
  'F19',
  'F20',
]);

// Pre-hydration platform hint derived from `navigator.userAgent` so the
// palette bindings, hint glyphs, and hotkey-edit UI use the right modifier
// from the very first keystroke — `getCapabilities` round-trips through
// the daemon and isn't ready until a few frames after mount, which would
// otherwise show Win/Linux users the macOS `Meta` form briefly. Gated on
// `isTauri()` so jsdom / Storybook contexts keep the documented macOS
// fallback (their UA strings are not the host platform's).
const detectPlatformFromNavigator = (): Platform | undefined => {
  if (!isTauri()) return undefined;
  if (typeof navigator === 'undefined') return undefined;
  const ua = navigator.userAgent;
  if (!ua) return undefined;
  if (/Mac|iPad|iPhone|iPod/i.test(ua)) return 'macos';
  if (/Windows/i.test(ua)) return 'windows';
  if (/Linux|X11|CrOS/i.test(ua)) return 'linuxWayland';
  return undefined;
};

// `CmdOrCtrl` is the canonical wire format used by tauri-plugin-global-shortcut
// and the AppSettings layer (`crates/nagori-core/src/settings.rs`). The shortcut
// plugin resolves it to Cmd on macOS and Ctrl elsewhere; the frontend must do
// the same so user overrides actually fire on Windows/Linux. `Cmd` / `Meta`
// stay bound to the Meta key on all platforms because users who type those
// names are asking for that specific physical key.
const macOsLikePlatform = (platform: Platform | undefined): boolean => {
  // Authoritative snapshot already loaded — trust it verbatim.
  if (platform !== undefined) return platform === 'macos';
  // Pre-hydration: use the UA-derived hint so Win/Linux callers don't get
  // a macOS-shaped binding for the first few frames. Falls through to
  // `true` (the historical default) only when even the UA hint is absent
  // (SSR / unit tests), where the binding shape is incidental anyway.
  const hint = detectPlatformFromNavigator();
  if (hint !== undefined) return hint === 'macos';
  return true;
};

/// Parse an accelerator string like `Cmd+Shift+P` into a `Binding`. Returns
/// `null` for accelerators with no key segment, with unsupported tokens, or
/// with multiple key segments — the caller falls back to defaults in that
/// case rather than rendering a silently broken hotkey.
export const parseAccelerator = (
  action: PaletteAction,
  accelerator: string,
  platform?: Platform,
): Binding | null => {
  const tokens = accelerator
    .split('+')
    .map((part) => part.trim())
    .filter((part) => part.length > 0);
  if (tokens.length === 0) return null;
  const binding: Binding = { action, key: '' };
  const cmdOrCtrlIsMeta = macOsLikePlatform(platform);
  for (const token of tokens) {
    const lower = token.toLowerCase();
    // `Win` / `Super` are what the recorder stores for the Meta key on
    // Windows / Linux.
    if (lower === 'cmd' || lower === 'meta' || lower === 'win' || lower === 'super') {
      if (binding.meta) return null;
      binding.meta = true;
    } else if (lower === 'cmdorctrl') {
      if (cmdOrCtrlIsMeta) {
        if (binding.meta) return null;
        binding.meta = true;
      } else {
        if (binding.ctrl) return null;
        binding.ctrl = true;
      }
    } else if (lower === 'ctrl' || lower === 'control') {
      if (binding.ctrl) return null;
      binding.ctrl = true;
    } else if (lower === 'shift') {
      if (binding.shift) return null;
      binding.shift = true;
    } else if (lower === 'alt' || lower === 'option' || lower === 'opt') {
      if (binding.alt) return null;
      binding.alt = true;
    } else if (binding.key) {
      // Already saw a key segment — multiple keys are not a thing.
      return null;
    } else if (lower === 'plus') {
      // `+` separates the segments, so the key itself is spelled out.
      binding.key = '+';
    } else if (token.length === 1) {
      binding.key = token.toLowerCase();
    } else if (NAMED_KEYS.has(token)) {
      binding.key = token;
    } else {
      // Unknown multi-char token (e.g. `Command`, a misspelling, or a
      // platform-specific name we don't yet support).
      return null;
    }
  }
  return binding.key ? binding : null;
};

// A `paletteHotkeys` value: absent means the built-in default, an empty
// string means the user switched the binding off, anything else is the
// user's accelerator.
export type PaletteHotkeyOverrides = Partial<Record<PaletteHotkeyAction, string>>;

// Who holds a chord: one of the settings, a fixed binding (no setting), or a
// global shortcut, which the OS hands to Nagori before the palette sees it.
export type HotkeyOwner =
  | { kind: 'setting'; action: PaletteHotkeyAction }
  | { kind: 'fixed'; action: PaletteAction }
  | { kind: 'global'; action: 'open-palette' | SecondaryHotkeyAction };

// A global shortcut as stored in settings (Tauri accelerator format).
export type GlobalShortcut = {
  action: 'open-palette' | SecondaryHotkeyAction;
  accelerator: string;
};

type Claim = { owner: HotkeyOwner; binding: Binding; custom: boolean };

const isDisabledValue = (raw: string): boolean => raw.trim() === '';

// The binding a setting asks for: the user's accelerator when it parses,
// nothing when switched off, otherwise the built-in default. An accelerator
// that does not parse keeps the default so a typo cannot lock the action out.
const requestedClaim = (
  slot: PaletteHotkeyAction,
  overrides: PaletteHotkeyOverrides,
  platform: Platform | undefined,
): Claim | null => {
  const owner: HotkeyOwner = { kind: 'setting', action: slot };
  const raw = overrides[slot];
  if (raw !== undefined) {
    if (isDisabledValue(raw)) return null;
    const parsed = parseAccelerator(ACTION_FROM_OVERRIDE[slot], raw, platform);
    if (parsed) return { owner, binding: parsed, custom: true };
  }
  const binding = slotDefault(slot, platform);
  return binding ? { owner, binding, custom: false } : null;
};

// Every chord the palette is asked to bind, in table order: fixed bindings,
// then each setting's request in the place of its default. Settings without a
// default on this platform go last.
const claimsFor = (overrides: PaletteHotkeyOverrides, platform: Platform | undefined): Claim[] => {
  const claims: Claim[] = [];
  const placed = new Set<PaletteHotkeyAction>();
  for (const b of paletteBindingsFor(platform)) {
    if (b.slot) {
      placed.add(b.slot);
      const claim = requestedClaim(b.slot, overrides, platform);
      if (claim) claims.push(claim);
    } else {
      const { slot: _slot, macOnly: _macOnly, ...binding } = b;
      claims.push({ owner: { kind: 'fixed', action: b.action }, binding, custom: false });
    }
  }
  for (const slot of PALETTE_HOTKEY_SLOTS) {
    if (placed.has(slot)) continue;
    const claim = requestedClaim(slot, overrides, platform);
    if (claim) claims.push(claim);
  }
  return claims;
};

// The unmodified fixed keys — arrows, Home / End, Enter, Escape. A user
// binding never displaces these.
const isProtected = (claim: Claim): boolean =>
  claim.owner.kind === 'fixed' &&
  !claim.binding.meta &&
  !claim.binding.ctrl &&
  !claim.binding.alt &&
  !claim.binding.shift;

// A single character (or Space) with at most Shift held types text into the
// search field, so it cannot be a palette shortcut.
const isTypingChord = (binding: Binding): boolean =>
  !binding.meta &&
  !binding.ctrl &&
  !binding.alt &&
  (binding.key.length === 1 || binding.key === 'Space');

/// Build the effective binding list: the platform defaults with each
/// setting's accelerator (or its absence) in place of that setting's default.
///
/// Settings saved through the UI never share a chord (see
/// `paletteHotkeyProblem`), but a stored value can still collide — one saved
/// before a default existed, or edited by hand. Such a value must neither
/// stop the palette from working nor make two actions fire on one key, so:
/// two user accelerators on one chord are both left unbound; one on a
/// protected key (arrows, Enter, Escape, …) or on a key that types into the
/// search field is left unbound; and one on any
/// other default takes that chord over, as it did when it was saved. Settings
/// shows every such collision next to the setting involved.
export const buildBindings = (
  overrides: PaletteHotkeyOverrides,
  platform?: Platform,
): readonly Binding[] => {
  const claims = claimsFor(overrides, platform);
  const customActive = (claim: Claim): boolean =>
    !isTypingChord(claim.binding) &&
    !claims.some(
      (other) =>
        other !== claim &&
        sameShortcut(other.binding, claim.binding) &&
        (other.custom || isProtected(other)),
    );
  const active = claims.filter((claim) => {
    if (claim.custom) return customActive(claim);
    if (isProtected(claim)) return true;
    return !claims.some(
      (other) => other.custom && sameShortcut(other.binding, claim.binding) && customActive(other),
    );
  });
  return active.map((claim) => claim.binding);
};

export type PaletteHotkeyProblem =
  | { kind: 'conflict'; binding: Binding; owner: HotkeyOwner }
  | { kind: 'typing'; binding: Binding };

/// What stands in the way of a setting's binding under `overrides`, judged on
/// the chord it resolves to on this platform (so `CmdOrCtrl+P` and `Ctrl+P`
/// are the same chord on Windows/Linux, and distinct ones on macOS). Settings
/// checks the would-be value before saving it — a new accelerator, or the
/// default it would return to — and refuses it while this reports anything,
/// leaving every other binding untouched. It also flags stored values that
/// already collide, so the user can see which setting to move. `globals` are
/// the global shortcuts: one of them on the same chord would take the key
/// before the palette sees it.
export const paletteHotkeyProblem = (
  overrides: PaletteHotkeyOverrides,
  slot: PaletteHotkeyAction,
  platform?: Platform,
  globals: readonly GlobalShortcut[] = [],
): PaletteHotkeyProblem | null => {
  const claims = claimsFor(overrides, platform);
  const mine = claims.find((c) => c.owner.kind === 'setting' && c.owner.action === slot);
  if (!mine) return null;
  if (mine.custom && isTypingChord(mine.binding)) return { kind: 'typing', binding: mine.binding };
  const other = claims.find((c) => c !== mine && sameShortcut(c.binding, mine.binding));
  if (other) return { kind: 'conflict', binding: mine.binding, owner: other.owner };
  const global = globals.find(({ accelerator }) => {
    const parsed = parseAccelerator(mine.binding.action, accelerator, platform);
    return parsed !== null && sameShortcut(parsed, mine.binding);
  });
  return global
    ? { kind: 'conflict', binding: mine.binding, owner: { kind: 'global', action: global.action } }
    : null;
};

// True while a keystroke belongs to an in-progress IME composition
// (Japanese/Chinese/Korean, etc.). During composition the input element owns
// the keys: Enter commits the candidate conversion, Escape cancels it, and the
// arrows move between candidates — so the window-level shortcut handlers must
// stand down, or e.g. the Enter that confirms a 変換 would also paste the
// selected entry. WKWebView flags these events with `isComposing`; the legacy
// `keyCode === 229` is a belt-and-suspenders fallback for engines that clear
// `isComposing` on the committing keystroke.
export const isImeComposing = (event: KeyboardEvent): boolean =>
  // oxlint-disable-next-line typescript/no-deprecated
  event.isComposing || event.keyCode === 229;

// Plain activation belongs to the focused control, not a window shortcut.
// Search inputs and result options deliberately retain palette confirmation.
export const yieldsToControlActivation = (event: KeyboardEvent): boolean => {
  if (event.key !== 'Enter' && event.key !== ' ') return false;
  if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return false;
  if (!(event.target instanceof Element)) return false;
  const control = event.target.closest(
    'button, a[href], input, select, textarea, summary, [contenteditable]',
  );
  if (
    control instanceof HTMLInputElement &&
    (control.type === 'text' || control.type === 'search')
  ) {
    return false;
  }
  if (
    control instanceof HTMLButtonElement &&
    control.getAttribute('role') === 'option' &&
    !control.disabled
  ) {
    return false;
  }
  return control !== null;
};

// Text-editing keystrokes the search box owns while it holds text. Palette
// bindings are matched at the window level (see `Palette.svelte`), so without
// this guard a chord that doubles as an editing gesture fires the palette
// action *instead of* editing the query. The costly case is Windows/Linux,
// where the primary-modifier swap turns the ⌘⌫ delete into Ctrl+Backspace —
// the everyday "delete previous word" gesture — so clearing a search word by
// word would irreversibly delete the selected entry (or the whole
// multi-selection). Only chords the platform's text fields actually give an
// editing meaning are listed: Ctrl+Backspace/Delete (word delete) on
// Windows/Linux, ⌥⌫/⌥⌦ (word delete) on macOS, plus the bare keys, which only
// reach a palette action through a user remap. ⌘⌫ on macOS stays with the
// palette on purpose: it is the established Finder / Maccy-style "delete
// item" chord there.
const isTextDeletionChord = (event: KeyboardEvent, platform: Platform | undefined): boolean => {
  if (event.key !== 'Backspace' && event.key !== 'Delete') return false;
  if (event.metaKey || event.shiftKey) return false;
  // The platform's word-delete modifier alone, or no modifier at all.
  const isMac = macOsLikePlatform(platform);
  const otherModifier = isMac ? event.ctrlKey : event.altKey;
  return !otherModifier;
};

// Home / End move the caret (Shift extends the selection) inside a text field,
// so while the query holds text they belong to the field rather than to the
// palette's jump-to-first / jump-to-last bindings.
const isCaretMoveChord = (event: KeyboardEvent): boolean =>
  (event.key === 'Home' || event.key === 'End') &&
  !event.metaKey &&
  !event.ctrlKey &&
  !event.altKey;

const isTextEntryElement = (
  target: EventTarget | null,
): target is HTMLInputElement | HTMLTextAreaElement =>
  target instanceof HTMLTextAreaElement ||
  (target instanceof HTMLInputElement && (target.type === 'text' || target.type === 'search'));

/// True when a keystroke should be left to the focused text field instead of
/// being resolved to a palette action. Deletion and caret-move chords belong
/// to the field while it holds any text; once the query is empty they fall
/// through to the palette again, so the bindings still work from an empty
/// search box.
/// An auto-repeated deletion chord always stays with the field: holding
/// Ctrl+Backspace to wipe the query must not roll on into deleting entries the
/// moment the text runs out.
export const yieldsToTextField = (event: KeyboardEvent, platform?: Platform): boolean => {
  if (!isTextEntryElement(event.target)) return false;
  if (isTextDeletionChord(event, platform)) return event.repeat || event.target.value !== '';
  if (isCaretMoveChord(event)) return event.target.value !== '';
  return false;
};

/// True while the keystroke lands in a text field holding text. The range
/// selection (Shift+↑/↓ by default) checks this *after* the chord resolved to
/// it, so inside a typed query the chord keeps extending the text selection,
/// while a user remap of the same chord to another action still fires.
export const targetHoldsText = (event: KeyboardEvent): boolean =>
  isTextEntryElement(event.target) && event.target.value !== '';

/// True for the platform's own copy chord (⌘C on macOS, Ctrl+C elsewhere). With
/// text marked in the preview it copies that text, even when the user has given
/// the chord to a palette action.
export const isCopyTextChord = (event: KeyboardEvent, platform?: Platform): boolean =>
  event.key.toLowerCase() === 'c' &&
  !event.shiftKey &&
  !event.altKey &&
  (macOsLikePlatform(platform) ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey);

export const resolveAction = (
  event: KeyboardEvent,
  bindings: readonly Binding[] = PALETTE_BINDINGS,
): PaletteAction | undefined => bindings.find((b) => matches(b, event))?.action;

export type MenuStep = 'next' | 'prev';

/// The row step a non-arrow chord takes inside an open menu (the action menu,
/// the filter menu, the right-click menu, the paste-format picker). The chords
/// that move the result list's cursor besides the arrows — Ctrl+N / Ctrl+P on
/// macOS — move through the menu's rows as well, so the same keys work
/// wherever the cursor is. Each menu owns the keyboard while open (it swallows
/// its keydowns), so the step moves one row in the menu and never the list
/// behind it.
///
/// Read from the palette's live `bindings`, so the "Next item" / "Previous
/// item" settings apply here too: a chord the user assigns there steps the
/// menus, one switched off or given to another action stops stepping, and a
/// platform without them by default (Windows / Linux, where Ctrl+P is the pin
/// chord) steps only with what the user assigned. Bare arrows are left to the
/// menus' own handling; an arrow chord with a modifier follows its binding. Never taken during an IME composition (the candidate
/// window steps with Ctrl+N / Ctrl+P there) or inside a multi-line field,
/// where the same chords move the caret.
export const menuStepChord = (
  event: KeyboardEvent,
  bindings: readonly Binding[],
): MenuStep | undefined => {
  const bareArrow =
    (event.key === 'ArrowDown' || event.key === 'ArrowUp') &&
    !event.metaKey &&
    !event.ctrlKey &&
    !event.altKey &&
    !event.shiftKey;
  if (bareArrow) return undefined;
  if (isImeComposing(event)) return undefined;
  const target = event.target;
  if (
    target instanceof HTMLTextAreaElement ||
    (target instanceof HTMLElement && target.isContentEditable)
  ) {
    return undefined;
  }
  const action = resolveAction(event, bindings);
  if (action === 'select-next') return 'next';
  if (action === 'select-prev') return 'prev';
  return undefined;
};

// Display glyphs follow the Apple HIG convention (Ctrl → Opt → Shift → Cmd →
// key, no separator). On non-Apple platforms we stay with the plain
// `Ctrl+Shift+V` rendering that menubars on those OSes already use, so the
// pill shown in Settings matches what the rest of the system shows.
const MAC_MODIFIER_GLYPHS = {
  ctrl: '⌃', // ⌃
  alt: '⌥', // ⌥
  shift: '⇧', // ⇧
  meta: '⌘', // ⌘
} as const;

// Display labels for multi-char keys, shared by mac glyph mode and the
// `Ctrl+Shift+V` join mode. We map both the Tauri-style tokens (`Up`,
// `PageUp`) and the DOM `KeyboardEvent.key` names (`ArrowUp`) the palette
// override format uses, since the formatter renders both kinds of stored
// strings.
const DISPLAY_KEY_LABELS: Record<string, { mac: string; other: string }> = {
  Space: { mac: 'Space', other: 'Space' },
  Enter: { mac: '↩', other: 'Enter' }, // ↩
  Return: { mac: '↩', other: 'Return' },
  Tab: { mac: '⇥', other: 'Tab' }, // ⇥
  Esc: { mac: '⎋', other: 'Esc' }, // ⎋
  Escape: { mac: '⎋', other: 'Esc' },
  Backspace: { mac: '⌫', other: 'Backspace' }, // ⌫
  Delete: { mac: '⌦', other: 'Delete' }, // ⌦
  Insert: { mac: 'Insert', other: 'Insert' },
  Up: { mac: '↑', other: 'Up' }, // ↑
  Down: { mac: '↓', other: 'Down' }, // ↓
  Left: { mac: '←', other: 'Left' }, // ←
  Right: { mac: '→', other: 'Right' }, // →
  ArrowUp: { mac: '↑', other: 'Up' },
  ArrowDown: { mac: '↓', other: 'Down' },
  ArrowLeft: { mac: '←', other: 'Left' },
  ArrowRight: { mac: '→', other: 'Right' },
  Home: { mac: 'Home', other: 'Home' },
  End: { mac: 'End', other: 'End' },
  PageUp: { mac: 'PgUp', other: 'PgUp' },
  PageDown: { mac: 'PgDn', other: 'PgDn' },
  // `+` joins the parts of a non-mac label, so spell the key out there.
  Plus: { mac: '+', other: 'Plus' },
  '+': { mac: '+', other: 'Plus' },
};

const formatKeyForDisplay = (key: string, isMac: boolean): string => {
  const entry = DISPLAY_KEY_LABELS[key];
  if (entry) return isMac ? entry.mac : entry.other;
  if (key.length === 1) return key.toUpperCase();
  return key;
};

/// Render an accelerator (Tauri wire format or palette-binding format) in the
/// platform's idiomatic style. macOS uses contiguous glyphs (`⌘⇧V`); other
/// platforms use `Ctrl+Shift+V`. `CmdOrCtrl` expands to the platform primary
/// modifier (Cmd on macOS, Ctrl elsewhere), matching how the shortcut
/// actually fires at runtime. Returns the input unchanged when parsing
/// fails so a malformed stored value remains visible to the user instead of
/// silently collapsing to empty.
export const formatAccelerator = (accelerator: string, platform?: Platform): string => {
  const tokens = accelerator
    .split('+')
    .map((part) => part.trim())
    .filter((part) => part.length > 0);
  if (tokens.length === 0) return '';
  const isMac = macOsLikePlatform(platform);
  const mods = { meta: false, ctrl: false, alt: false, shift: false };
  let key: string | null = null;
  for (const token of tokens) {
    const lower = token.toLowerCase();
    if (lower === 'cmd' || lower === 'meta' || lower === 'command' || lower === 'super') {
      mods.meta = true;
    } else if (lower === 'win' || lower === 'windows') {
      mods.meta = true;
    } else if (lower === 'cmdorctrl' || lower === 'commandorcontrol') {
      if (isMac) mods.meta = true;
      else mods.ctrl = true;
    } else if (lower === 'ctrl' || lower === 'control') {
      mods.ctrl = true;
    } else if (lower === 'shift') {
      mods.shift = true;
    } else if (lower === 'alt' || lower === 'option' || lower === 'opt') {
      mods.alt = true;
    } else if (key !== null) {
      // Multiple key segments — malformed; surface verbatim rather than
      // silently dropping the second key.
      return accelerator;
    } else {
      key = token;
    }
  }
  if (key === null) return accelerator;
  const displayKey = formatKeyForDisplay(key, isMac);
  if (isMac) {
    const parts: string[] = [];
    if (mods.ctrl) parts.push(MAC_MODIFIER_GLYPHS.ctrl);
    if (mods.alt) parts.push(MAC_MODIFIER_GLYPHS.alt);
    if (mods.shift) parts.push(MAC_MODIFIER_GLYPHS.shift);
    if (mods.meta) parts.push(MAC_MODIFIER_GLYPHS.meta);
    parts.push(displayKey);
    return parts.join('');
  }
  const parts: string[] = [];
  if (mods.ctrl) parts.push('Ctrl');
  // On Windows/Linux, the Meta/Super key is rarely a usable shortcut modifier
  // (the OS intercepts most Win-key combos) — render it explicitly so the
  // user sees that the stored binding may not actually fire.
  if (mods.meta) parts.push(platform === 'windows' ? 'Win' : 'Super');
  if (mods.alt) parts.push('Alt');
  if (mods.shift) parts.push('Shift');
  parts.push(displayKey);
  return parts.join('+');
};

// Render an already-resolved `Binding` (post-`buildBindings`, so its modifiers
// are the literal ones the user presses on this platform) for display. Use this
// over `formatAccelerator` when a hint must reflect the *effective* binding —
// e.g. after a remap may have dropped an action's shortcut entirely — rather
// than the raw wire string from settings.
export const formatBinding = (binding: Binding, platform?: Platform): string => {
  const isMac = macOsLikePlatform(platform);
  const displayKey = formatKeyForDisplay(binding.key, isMac);
  if (isMac) {
    const parts: string[] = [];
    if (binding.ctrl) parts.push(MAC_MODIFIER_GLYPHS.ctrl);
    if (binding.alt) parts.push(MAC_MODIFIER_GLYPHS.alt);
    if (binding.shift) parts.push(MAC_MODIFIER_GLYPHS.shift);
    if (binding.meta) parts.push(MAC_MODIFIER_GLYPHS.meta);
    parts.push(displayKey);
    return parts.join('');
  }
  const parts: string[] = [];
  if (binding.ctrl) parts.push('Ctrl');
  if (binding.meta) parts.push(platform === 'windows' ? 'Win' : 'Super');
  if (binding.alt) parts.push('Alt');
  if (binding.shift) parts.push('Shift');
  parts.push(displayKey);
  return parts.join('+');
};

// Capture target controls the wire format we emit. Tauri's global-shortcut
// parser accepts short names like `Up` / `Esc` / `PageUp`; the in-palette
// matcher compares against `KeyboardEvent.key` and so needs the DOM-style
// names like `ArrowUp` / `Escape`. The two grammars overlap for letters,
// digits, punctuation, function keys, Space/Enter/Tab/Backspace/Delete —
// the divergence only matters for arrows / Escape / paging keys, but we
// still have to pick one per call site.
export type CaptureTarget = 'tauri-global' | 'palette-binding';

const TAURI_KEY_FROM_CODE: Record<string, string> = {
  Space: 'Space',
  Enter: 'Enter',
  NumpadEnter: 'Enter',
  Tab: 'Tab',
  Escape: 'Esc',
  Backspace: 'Backspace',
  Delete: 'Delete',
  Insert: 'Insert',
  ArrowUp: 'Up',
  ArrowDown: 'Down',
  ArrowLeft: 'Left',
  ArrowRight: 'Right',
  Home: 'Home',
  End: 'End',
  PageUp: 'PageUp',
  PageDown: 'PageDown',
  Comma: ',',
  Period: '.',
  Slash: '/',
  Semicolon: ';',
  Quote: "'",
  BracketLeft: '[',
  BracketRight: ']',
  Backslash: '\\',
  Minus: '-',
  Equal: '=',
  Backquote: '`',
};

const PALETTE_KEY_FROM_CODE: Record<string, string> = {
  ...TAURI_KEY_FROM_CODE,
  // Palette overrides are compared against `KeyboardEvent.key`, which uses
  // the long names — swap the four divergent codes back to DOM form.
  Escape: 'Escape',
  ArrowUp: 'ArrowUp',
  ArrowDown: 'ArrowDown',
  ArrowLeft: 'ArrowLeft',
  ArrowRight: 'ArrowRight',
};

const MODIFIER_EVENT_KEYS: ReadonlySet<string> = new Set([
  'Meta',
  'Control',
  'Alt',
  'AltGraph',
  'Shift',
  'OS',
  'Hyper',
  'Super',
]);

const keyFromCode = (event: KeyboardEvent, target: CaptureTarget): string | null => {
  const code = event.code;
  if (!code) return null;
  // Palette overrides are matched against `KeyboardEvent.key`, so the stored
  // key must be whatever `event.key` will surface at match time. For
  // printable single-character keys we therefore record `event.key` itself
  // (e.g. `Shift+1` → `!` on US, `Shift+/` → `?`, AZERTY `KeyA` → `q`).
  // Named keys (arrows, Escape, function keys) fall through to the
  // code-based map below where the matcher and the recorder agree on the
  // long DOM name.
  if (target === 'palette-binding') {
    const k = event.key;
    // `+` is the accelerator separator, so it is stored as `Plus`.
    if (k === '+') return 'Plus';
    if (k && k.length === 1 && k !== ' ') return k;
    return PALETTE_KEY_FROM_CODE[code] ?? null;
  }
  // tauri-global: bind by physical key so the OS layer registers the same
  // accelerator regardless of which character the shifted/altGr state would
  // produce. Tauri's parser is happy with `Shift+1` and resolves it against
  // the physical Digit1 row on every layout.
  // Letter keys: `KeyA`..`KeyZ` → `A`..`Z`. Storing uppercase matches both
  // Tauri's accelerator format (case-insensitive but conventionally upper)
  // and the palette matcher (`matches` compares case-insensitively).
  if (code.startsWith('Key') && code.length === 4) return code.slice(3);
  // Digits: `Digit1` → `1`. NumpadX is intentionally not folded into the
  // top-row digit — the OS treats them as distinct physical keys for
  // shortcut binding purposes.
  if (code.startsWith('Digit') && code.length === 6) return code.slice(5);
  if (/^F([1-9]|1\d|2[0-4])$/.test(code)) return code;
  return TAURI_KEY_FROM_CODE[code] ?? null;
};

/// Build a wire-format accelerator string from a live `keydown` event. The
/// returned value follows Tauri's `CmdOrCtrl+Shift+V` grammar so it can be
/// persisted directly. Returns `null` for events that carry no usable key
/// segment — pure modifier presses (Cmd alone, Shift alone) and codes we
/// don't recognise both fall in that bucket so the caller knows to keep
/// waiting for the next event instead of committing a half-typed combo.
///
/// The primary OS modifier (Cmd on macOS, Ctrl elsewhere) is folded into
/// `CmdOrCtrl` so a binding recorded on one host stays portable when the
/// settings file syncs to another. The non-primary modifier is preserved
/// verbatim — explicit `Ctrl` on macOS, explicit `Win` on Windows — so a
/// user who deliberately recorded a host-specific combo keeps it.
export const captureFromKeyboardEvent = (
  event: KeyboardEvent,
  target: CaptureTarget,
  platform?: Platform,
): string | null => {
  if (MODIFIER_EVENT_KEYS.has(event.key)) return null;
  const keyToken = keyFromCode(event, target);
  if (keyToken === null) return null;
  const isMac = macOsLikePlatform(platform);
  const tokens: string[] = [];
  const primaryHeld = isMac ? event.metaKey : event.ctrlKey;
  const nonPrimaryHeld = isMac ? event.ctrlKey : event.metaKey;
  if (primaryHeld) tokens.push('CmdOrCtrl');
  if (nonPrimaryHeld) {
    // On macOS the literal Ctrl key stays as `Ctrl`; on Windows/Linux the
    // literal Meta/Win key is rendered as `Win` because Tauri's parser
    // accepts `Super` and `Win` interchangeably and the latter matches
    // what users see on their keyboard.
    tokens.push(isMac ? 'Ctrl' : 'Win');
  }
  if (event.altKey) tokens.push('Alt');
  // A global shortcut fires in every app, so a bare or Shift-only key would
  // swallow that character everywhere. Keep recording until the user holds
  // Cmd/Ctrl, Alt or Super — function keys excepted, since no app types
  // them as text. The daemon refuses the same shapes on save.
  if (target === 'tauri-global' && tokens.length === 0 && !FUNCTION_KEY.test(keyToken)) {
    return null;
  }
  // Tab / Shift+Tab move the focus inside the palette and its menus, so a
  // palette binding keeps recording until a modifier joins them.
  if (target === 'palette-binding' && tokens.length === 0 && keyToken === 'Tab') return null;
  if (event.shiftKey) tokens.push('Shift');
  tokens.push(keyToken);
  return tokens.join('+');
};

const FUNCTION_KEY = /^F([1-9]|1\d|2[0-4])$/;
