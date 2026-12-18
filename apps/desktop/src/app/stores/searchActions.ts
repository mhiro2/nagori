import {
  copyEntriesCombined as copyEntriesCombinedCmd,
  copyEntryInPalette as copyEntryInPlaceCmd,
  copyEntryFromPalette as copyEntryCmd,
  deleteEntries as deleteEntriesCmd,
  deleteEntry as deleteEntryCmd,
  listPasteOptions,
  pasteEntriesCombined as pasteEntriesCombinedCmd,
  pasteEntryFromPalette as pasteEntryCmd,
  pasteEntryRepresentationFromPalette as pasteEntryRepresentationCmd,
  pinEntry as pinEntryCmd,
  previewEntry as previewEntryCmd,
} from '../lib/commands';
import { describeError, isCancelledError } from '../lib/errors';
import { messages } from '../lib/i18n/index.svelte';
import { isTauri } from '../lib/tauri';
import type { PasteFormat, PasteOption, SearchResultDto } from '../lib/types';
import {
  combineBlock,
  combineCounts,
  combinedPreviewFor,
  combineState,
  orderForCombine,
} from './combine.svelte';
import {
  currentShowing,
  isPaletteSessionCurrent,
  paletteSessionToken,
  runSessionEndingAction,
  showingNumber,
} from './paletteSession.svelte';
import { clearPasteDiagnostics } from './pasteDiagnostics.svelte';
import {
  closePasteFormatPicker,
  openPasteFormatPicker,
  pasteFormatPickerGeneration,
  pasteFormatPickerState,
} from './pasteFormatPicker.svelte';
import { clearMultiSelect, multiSelectState } from './searchMultiSelect.svelte';
import {
  anchoredSelectionId,
  cancelPendingQuery,
  flushPendingQuery,
  runQuery,
  searchState,
} from './searchQuery.svelte';
import { currentSelection } from './searchSelection';
import { settingsState } from './settings.svelte';

// Settle the pending/in-flight search before an action reads the selection,
// and report whether it may still act: the results must reflect the typed query
// (otherwise a stale row would be the target), and the palette the action was
// started in must still be up. The search can take long enough for the user to
// press Escape or click away, and a dismissed palette must not go on to paste,
// copy, pin, or delete what was selected in it.
const settleForAction = async (): Promise<boolean> => {
  const session = paletteSessionToken();
  if (!(await flushPendingQuery())) return false;
  return isPaletteSessionCurrent(session);
};

// Settle, then resolve the row a selection-based action acts on. When the list
// on screen already answered the typed query, the row highlighted at the key
// press is the target: a refresh landing meanwhile (a pin toggle, a capture, an
// entry deleted elsewhere) moves the cursor to a neighbour when that entry
// leaves the list, and acting on the neighbour would paste, copy, pin or delete
// something the user never picked. The action is dropped instead, with a note
// in the status bar. Without such an anchor (a typed query or a reopen whose
// results are still landing) the target is the new list's selection.
const settledTarget = async (): Promise<SearchResultDto | undefined> => {
  const anchored = anchoredSelectionId();
  if (!(await settleForAction())) return undefined;
  const target = currentSelection();
  if (anchored !== undefined && target?.id !== anchored) {
    searchState.errorMessage = messages().palette.selectionLeftList;
    return undefined;
  }
  return target;
};

// Surface a failed session-ending action in the palette. A `cancelled` result
// means the backend dropped the action because the palette was dismissed before
// it could act; the palette is gone, so there is nothing to show.
const reportSessionEndingFailure = (err: unknown): void => {
  if (isCancelledError(err)) return;
  searchState.errorMessage = describeError(err);
};

const oppositeFormat = (): PasteFormat | undefined => {
  const current = settingsState.settings?.pasteFormatDefault;
  if (current === undefined) return undefined;
  return current === 'preserve' ? 'plain_text' : 'preserve';
};

// Paste a specific entry id, sharing the hide-on-return + diagnostics contract.
// Callers capture the id up front so an async step (or the picker) can never let
// the live selection drift onto a different entry before the paste lands.
// Changing format never changes the user's auto-paste policy.
const pasteEntryId = async (id: string, format?: PasteFormat): Promise<void> => {
  // The Tauri command hides the palette on its way out; drop any pending
  // throttled search so a keystroke typed within the throttle interval before
  // the paste doesn't land a runQuery against the now-hidden webview.
  cancelPendingQuery();
  try {
    await runSessionEndingAction((session) => pasteEntryCmd(id, format, session));
    // A clean paste makes any prior failure diagnostic stale — drop the
    // StatusBar chip so it doesn't linger across a now-working paste.
    clearPasteDiagnostics();
  } catch (err) {
    reportSessionEndingFailure(err);
  }
};

export const confirmSelection = async (format?: PasteFormat): Promise<void> => {
  if (!isTauri()) return;
  // Settle any pending/in-flight throttled search first so we paste the entry
  // for the query the user actually typed, not a stale row from the previous
  // query that the throttled search hasn't replaced yet. Bail if the results
  // could not be settled (search errored / superseded) so we never paste a
  // stale row.
  const target = await settledTarget();
  if (!target) return;
  // Plain Enter honours the user's auto-paste setting (no forced synthesis).
  await pasteEntryId(target.id, format);
};

// Offer the representation picker for an explicit entry id, or fall back to a
// plain alternate-format paste when the entry has no real choice. The picker
// opens only when the entry genuinely offers ≥2 distinct pasteable formats
// (e.g. a copied file that also carries an image and a text label); otherwise
// the lightweight alternate-format paste keeps the common "paste as plain text"
// a single step. `listPasteOptions` is the authority on what is pasteable; a
// failure (the entry vanished mid-keystroke) falls back to the plain alternate
// paste. Shared by the keyboard chord and the right-click menu so both honour
// the same ≥2-options gate against the same captured id.
const offerAlternateFormat = async (id: string): Promise<void> => {
  // Capture the dismiss generation and the palette session before the query so
  // a palette hide (blur / Escape) landing while it is in flight bails this
  // opener instead of popping the picker open on a hidden window, or pasting
  // in its place, against a now-stale entry.
  const generation = pasteFormatPickerGeneration();
  const session = paletteSessionToken();
  let options: PasteOption[] = [];
  try {
    options = await listPasteOptions(id);
  } catch {
    options = [];
  }
  if (pasteFormatPickerGeneration() !== generation || !isPaletteSessionCurrent(session)) return;
  if (options.length >= 2) {
    openPasteFormatPicker(id, options);
  } else {
    // No real choice — paste the *captured* entry in the alternate format.
    await pasteEntryId(id, oppositeFormat());
  }
};

/// A pointer click on a row pastes exactly that row: what the user pointed at
/// is on screen, so unlike Enter it does not wait for a search still landing
/// to pick a row from the new list. A row that is no longer listed when the
/// click is handled (a refresh replaced the list under the pointer) pastes
/// nothing — with the status note — rather than whichever entry took its row.
export const confirmClickedEntry = async (id: string): Promise<void> => {
  if (!isTauri()) return;
  if (!searchState.results.some((r) => r.id === id)) {
    searchState.errorMessage = messages().palette.selectionLeftList;
    return;
  }
  await pasteEntryId(id);
};

export const confirmSelectionWithAlternateFormat = async (): Promise<void> => {
  if (!isTauri()) return;
  // As in `confirmSelection`: act on the freshest query results, not a row the
  // throttled search is about to replace; bail if they could not be settled.
  const target = await settledTarget();
  if (!target) return;
  await offerAlternateFormat(target.id);
};

// Apply a choice from the representation picker. `undefined` is the "keep
// original" row — re-offer every captured representation (explicit Preserve,
// regardless of the user's paste_format_default) — while an option pastes
// exactly its representation. Shares the hide-on-return + diagnostics contract;
// the target is the id captured when the picker opened, not the live selection.
export const confirmPasteFormat = async (option: PasteOption | undefined): Promise<void> => {
  const targetId = pasteFormatPickerState.targetId;
  closePasteFormatPicker();
  if (targetId === undefined || !isTauri()) return;
  if (option === undefined) {
    await pasteEntryId(targetId, 'preserve');
    return;
  }
  cancelPendingQuery();
  try {
    await runSessionEndingAction((session) =>
      pasteEntryRepresentationCmd(targetId, option.mime, session),
    );
    clearPasteDiagnostics();
  } catch (err) {
    reportSessionEndingFailure(err);
  }
};

// Dismiss the picker without pasting (Escape / click-outside).
export const cancelPasteFormat = (): void => {
  closePasteFormatPicker();
};

export const copySelection = async (): Promise<void> => {
  if (!isTauri()) return;
  // Settle the pending/in-flight search so we copy the typed query's entry,
  // not a row the throttled search is about to replace; bail if it could not settle.
  const target = await settledTarget();
  if (!target) return;
  // Same hide-on-return contract as `confirmSelection` — cancel before
  // the IPC so the throttled search can't fire post-hide.
  cancelPendingQuery();
  try {
    await runSessionEndingAction((session) => copyEntryCmd(target.id, session));
  } catch (err) {
    reportSessionEndingFailure(err);
  }
};

// Flip the pin flag on a single row and refresh so the new pin ordering
// lands. Shared by the keyboard/footer path (`togglePinSelection`, which
// acts on the highlighted row) and the per-row pin button
// (`togglePinAt`, which acts on whichever row was clicked regardless of
// the current keyboard selection). On failure we surface the error and
// skip the refresh so the row keeps its old state.
const applyPinToggle = async (target: { id: string; pinned: boolean }): Promise<void> => {
  try {
    await pinEntryCmd(target.id, !target.pinned);
  } catch (err) {
    searchState.errorMessage = describeError(err);
    return;
  }
  // The same-query refresh keeps the cursor on the selected entry by id, so it
  // follows a toggled row into (or out of) the pin section, and toggling some
  // other row's pin leaves the selection alone.
  await runQuery(searchState.query);
};

export const togglePinSelection = async (): Promise<void> => {
  if (!isTauri()) return;
  // Pinning is selection-based and exempts the row from clear-on-quit, so it
  // needs the same freshness gate as paste/copy/delete: a ⌘P fired during the
  // throttle interval must not pin a stale row the user can no longer see. Bail
  // if the typed query's results could not be settled.
  const target = await settledTarget();
  if (!target) return;
  await applyPinToggle(target);
};

export const togglePinAt = async (index: number): Promise<void> => {
  const target = searchState.results[index];
  if (!target || !isTauri()) return;
  await applyPinToggle(target);
};

export const deleteSelection = async (): Promise<void> => {
  if (!isTauri()) return;
  // Delete is destructive, so it especially must target the typed query's
  // entry — settle the pending/in-flight search before reading the selection,
  // and bail entirely if the results could not be settled.
  const target = await settledTarget();
  if (!target) return;
  try {
    await deleteEntryCmd(target.id);
  } catch (err) {
    searchState.errorMessage = describeError(err);
    return;
  }
  await runQuery(searchState.query);
};

export const previewSelection = async (): Promise<void> => {
  const target = currentSelection();
  if (!target || !isTauri()) return;
  // Mirror the backend `Public`-only gate so non-public rows never
  // round-trip through the IPC and never materialise a temp file.
  // Suppress silently rather than flashing an error — the keybinding
  // is intentionally inert on those rows.
  if (target.sensitivity !== 'Public') return;
  try {
    await previewEntryCmd(target.id);
  } catch (err) {
    searchState.errorMessage = describeError(err);
  }
};

// The multi-selected ids in list order, so the combined copy reads top to
// bottom. Only listed rows count: a bulk copy or delete must never reach an
// entry the user can no longer see (one unpinned elsewhere and pushed off the
// page, say), even if its id is still in the set.
const orderedMultiSelection = (): string[] => {
  const set = multiSelectState.selected;
  if (set.size === 0) return [];
  return searchState.results.map((r) => r.id).filter((id) => set.has(id));
};

// `runQuery` resets `errorMessage` at request start, so re-apply the
// action's error after the refresh — but only when (a) the active query
// hasn't moved on, and (b) the refresh itself didn't surface its own
// error (which is more important to show).
const refreshPreservingError = async (
  capturedError: string | undefined,
  queryBeforeAction: string,
): Promise<void> => {
  await runQuery(searchState.query);
  if (capturedError === undefined) return;
  if (searchState.query !== queryBeforeAction) return;
  if (searchState.errorMessage !== undefined) return;
  searchState.errorMessage = capturedError;
};

/// Why the combined copy / paste of `ids` cannot run, in the user's language:
/// nothing listed among them can be joined, or (once the preview says so) the
/// join would exceed the entry limit. `undefined` when it can run. The daemon
/// refuses both as well; checking here keeps its English error off screen.
export const combineBlockedMessage = (ids: readonly string[]): string | undefined => {
  const listed = new Set(ids);
  const rows = searchState.results.filter((r) => listed.has(r.id));
  const block = combineBlock(combineCounts(rows), combinedPreviewFor(ids));
  return block === undefined ? undefined : messages().palette.combine.blocked[block];
};

// The message a failed bulk action left in the status bar, so it can be taken
// down once the selection it was about is gone.
let bulkActionError: string | undefined;
const showBulkActionError = (message: string): void => {
  bulkActionError = message;
  searchState.errorMessage = message;
};

/// Drop the status-bar message a bulk action left, if it is still showing.
export const clearBulkActionError = (): void => {
  if (bulkActionError !== undefined && searchState.errorMessage === bulkActionError) {
    searchState.errorMessage = undefined;
  }
  bulkActionError = undefined;
};

// `blockedBy` names why the action cannot run for these ids; it then leaves
// the selection and the list as they are and only says so.
/// Settle any pending search, then hand back the multi-selection as it stood
/// when the key was pressed, in list order. The selection is read before the
/// wait as well: if it changed meanwhile (a row ticked, or a refresh dropped
/// one), the action is dropped with a note rather than run on a selection the
/// user did not confirm. `undefined` when there is nothing to act on.
const settledMultiSelection = async (): Promise<string[] | undefined> => {
  const pressed = orderedMultiSelection();
  if (pressed.length === 0) return undefined;
  if (!(await settleForAction())) return undefined;
  const ids = orderedMultiSelection();
  if (ids.length !== pressed.length || ids.some((id, i) => id !== pressed[i])) {
    showBulkActionError(messages().palette.selectionChanged);
    return undefined;
  }
  return ids;
};

const runBulkAction = async (
  perform: (ids: string[]) => Promise<unknown>,
  blockedBy?: (ids: readonly string[]) => string | undefined,
): Promise<void> => {
  if (!isTauri()) return;
  // Settle any pending/in-flight search first: the multi-selection is
  // reconciled against the result list, so flushing keeps the bulk copy/delete
  // scoped to the entries visible for the query the user actually typed. Bail
  // if the results could not be settled rather than acting on a stale set.
  const ids = await settledMultiSelection();
  if (ids === undefined) return;
  const blocked = blockedBy?.(ids);
  if (blocked !== undefined) {
    showBulkActionError(blocked);
    return;
  }
  const queryBeforeAction = searchState.query;
  let actionError: string | undefined;
  try {
    await perform(ids);
  } catch (err) {
    // The palette was dismissed before the copy could land: it is gone, so
    // there is nothing to report or refresh.
    if (isCancelledError(err)) return;
    actionError = describeError(err);
  }
  if (actionError === undefined) clearMultiSelect();
  bulkActionError = actionError;
  await refreshPreservingError(actionError, queryBeforeAction);
};

// The combined copy / paste join the selection in the chosen order with the
// chosen separator (see `combine.svelte`).
const copyCombined = (ids: string[]): Promise<void> =>
  copyEntriesCombinedCmd(orderForCombine(ids), combineState.separator, showingNumber());

// Joined like the combined copy, then pasted into the app the palette came
// from. Ends the palette session like a single paste, so the selection is
// dropped with it; a failure stays on screen with the selection intact.
const pasteCombined = async (ids: string[]): Promise<void> => {
  const blocked = combineBlockedMessage(ids);
  if (blocked !== undefined) {
    showBulkActionError(blocked);
    return;
  }
  cancelPendingQuery();
  const showing = currentShowing();
  try {
    await runSessionEndingAction((session) =>
      pasteEntriesCombinedCmd(orderForCombine(ids), combineState.separator, session),
    );
    clearPasteDiagnostics();
    // A success that comes back once the palette was shown again belongs to
    // the earlier showing; the selection on screen now is a new one.
    if (currentShowing() === showing) clearMultiSelect();
  } catch (err) {
    reportSessionEndingFailure(err);
    if (searchState.errorMessage !== undefined) bulkActionError = searchState.errorMessage;
  }
};

export const copyMultiSelection = (): Promise<void> =>
  runBulkAction(copyCombined, combineBlockedMessage);

export const pasteMultiSelection = async (): Promise<void> => {
  if (!isTauri()) return;
  const ids = await settledMultiSelection();
  if (ids === undefined) return;
  await pasteCombined(ids);
};

export const deleteMultiSelection = (): Promise<void> => runBulkAction(deleteEntriesCmd);

// --- Explicit-target variants for the right-click context menu ---
// Each acts on the id captured when the menu opened and never reads the live
// selection, so a background refresh (clipboard capture / runQuery) landing
// between opening the menu and clicking an item cannot redirect the action onto
// a different entry. Multi-target copy/delete reuse the bulk path
// (`copyMultiSelection` / `deleteMultiSelection`) — its target is the user's
// own multi-selection set, which a background refresh does not mutate.

export const copyEntryById = async (id: string): Promise<void> => {
  if (!isTauri()) return;
  // Same hide-on-return contract as `copySelection` — cancel the throttled search
  // before the IPC so it can't fire a query post-hide.
  cancelPendingQuery();
  try {
    await runSessionEndingAction((session) => copyEntryCmd(id, session));
  } catch (err) {
    reportSessionEndingFailure(err);
  }
};

// The preview's copy button: the entry goes to the clipboard and the palette
// stays open on it, so the user can copy another or keep reading. Resolves to
// whether the copy landed; a failure is shown in the status bar like any
// other action's, and cleared by the next copy that lands.
let inPlaceCopyError: string | undefined;
export const copyEntryKeepingPalette = async (id: string): Promise<boolean> => {
  if (!isTauri()) return false;
  const queryBeforeAction = searchState.query;
  try {
    await copyEntryInPlaceCmd(id, showingNumber());
  } catch (err) {
    // The palette was dismissed before the copy landed: nothing to report.
    if (isCancelledError(err)) return false;
    inPlaceCopyError = describeError(err);
    await refreshPreservingError(inPlaceCopyError, queryBeforeAction);
    return false;
  }
  if (inPlaceCopyError !== undefined && searchState.errorMessage === inPlaceCopyError) {
    searchState.errorMessage = undefined;
  }
  inPlaceCopyError = undefined;
  return true;
};

export const pasteEntryById = async (id: string): Promise<void> => {
  if (!isTauri()) return;
  // Honour the auto-paste setting, exactly like a plain Enter / row click.
  await pasteEntryId(id);
};

// The right-click menu's "paste as…" entry. Unlike the keyboard chord, this
// *always* opens the representation picker and never falls back to an
// opposite-format paste — that fallback would try to paste, say, an image as
// plain text and fail with a stray status-bar error. The menu only shows this
// entry when there is a real choice (see `offersPasteFormatChoice`), so the
// picker reliably presents ≥2 formats; a listing failure still opens the picker
// on its "keep original" row rather than erroring, keeping the action
// predictable. `listPasteOptions` stays the authority on what is pasteable.
export const openPasteFormatPickerFor = async (id: string): Promise<void> => {
  if (!isTauri()) return;
  // Bail if a palette hide bumps the dismiss generation or ends the session
  // while the options query is in flight, matching `offerAlternateFormat`.
  const generation = pasteFormatPickerGeneration();
  const session = paletteSessionToken();
  let options: PasteOption[] = [];
  try {
    options = await listPasteOptions(id);
  } catch {
    options = [];
  }
  if (pasteFormatPickerGeneration() !== generation || !isPaletteSessionCurrent(session)) return;
  openPasteFormatPicker(id, options);
};

export const deleteEntryById = async (id: string): Promise<void> => {
  if (!isTauri()) return;
  // Drop any throttled keystroke before the IPC: we already hold the id, so a
  // late query firing against the refreshed list would only clobber it.
  cancelPendingQuery();
  try {
    await deleteEntryCmd(id);
  } catch (err) {
    searchState.errorMessage = describeError(err);
    return;
  }
  await runQuery(searchState.query);
};

export const togglePinEntry = async (target: { id: string; pinned: boolean }): Promise<void> => {
  if (!isTauri()) return;
  await applyPinToggle(target);
};

// Bulk variant of the explicit-target path. Unlike `runBulkAction`, this acts on
// the ids passed in (captured when the menu opened) rather than re-reading
// `multiSelectState` / `searchState.results` — a background refresh reconciles
// the live selection, so reading it at click time could shrink or reorder the
// target set out from under the user. Otherwise it shares the bulk contract:
// clear the multi-selection on success and re-run the active query, restoring
// the action's error afterwards only if the query hasn't moved on.
/// Why a right-click action on `ids` must not run: the menu acts on the rows
/// it was opened for, and if any of them left the list since, the selection
/// the user saw (and the count the menu showed) no longer holds. The action is
/// dropped rather than run on what remains.
const menuTargetsChanged = (ids: readonly string[]): string | undefined => {
  const listed = new Set(searchState.results.map((r) => r.id));
  return ids.every((id) => listed.has(id)) ? undefined : messages().palette.selectionChanged;
};

const runBulkActionOnIds = async (
  ids: string[],
  perform: (ids: string[]) => Promise<unknown>,
  blockedBy?: (ids: readonly string[]) => string | undefined,
): Promise<void> => {
  if (!isTauri() || ids.length === 0) return;
  const blocked = menuTargetsChanged(ids) ?? blockedBy?.(ids);
  if (blocked !== undefined) {
    showBulkActionError(blocked);
    return;
  }
  cancelPendingQuery();
  const queryBeforeAction = searchState.query;
  let actionError: string | undefined;
  try {
    await perform(ids);
  } catch (err) {
    // The palette was dismissed before the copy could land: it is gone, so
    // there is nothing to report or refresh.
    if (isCancelledError(err)) return;
    actionError = describeError(err);
  }
  if (actionError === undefined) clearMultiSelect();
  bulkActionError = actionError;
  await refreshPreservingError(actionError, queryBeforeAction);
};

export const copyEntriesByIds = (ids: string[]): Promise<void> =>
  runBulkActionOnIds(ids, copyCombined, combineBlockedMessage);

export const pasteEntriesByIds = async (ids: string[]): Promise<void> => {
  if (!isTauri() || ids.length === 0) return;
  const changed = menuTargetsChanged(ids);
  if (changed !== undefined) {
    showBulkActionError(changed);
    return;
  }
  await pasteCombined(ids);
};

export const deleteEntriesByIds = (ids: string[]): Promise<void> =>
  runBulkActionOnIds(ids, deleteEntriesCmd);
