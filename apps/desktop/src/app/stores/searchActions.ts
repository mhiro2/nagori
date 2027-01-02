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
import { describeError, isCancelledError, isEntriesChangedError } from '../lib/errors';
import { messages } from '../lib/i18n/index.svelte';
import { isTauri } from '../lib/tauri';
import type { PasteFormat, PasteOption, SearchResultDto } from '../lib/types';
import {
  combineBlock,
  combineCounts,
  combinedPreviewFor,
  combineState,
  combineParts,
} from './combine.svelte';
import { showFormatNotice } from './formatNotice';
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
import {
  clearMultiSelect,
  multiSelectState,
  takeSelectionChanged,
  toggleMultiSelect,
} from './searchMultiSelect.svelte';
import { refreshCurrent, settleActedRows } from './searchPages.svelte';
import { reloadPreview } from './searchPreview.svelte';
import {
  anchoredSelectionId,
  cancelPendingQuery,
  flushPendingQuery,
  searchState,
} from './searchQuery.svelte';
import { currentSelection } from './searchSelection';

// Settle the pending/in-flight search before an action reads the selection,
// and report whether it may still act: the results must reflect the typed query
// (otherwise a stale row would be the target), the selected rows must have been
// read since the last change to them, and the palette the action was
// started in must still be up. The search can take long enough for the user to
// press Escape or click away, and a dismissed palette must not go on to paste,
// copy, pin, or delete what was selected in it.
const settleForAction = async (): Promise<boolean> => {
  const session = paletteSessionToken();
  if (!(await flushPendingQuery())) return false;
  if (!(await settleActedRows())) return false;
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

// What a copy or paste of one entry names: its id, and the body its row showed
// when it was picked, so the backend refuses an entry edited since.
type PickedRow = { id: string; contentHash?: string | undefined };

const pickedRow = (id: string): PickedRow => searchState.results.find((r) => r.id === id) ?? { id };

// Surface a failed session-ending action in the palette. A `cancelled` result
// means the backend dropped the action because the palette was dismissed before
// it could act; the palette is gone, so there is nothing to show.
const reportSessionEndingFailure = (err: unknown): void => {
  if (isCancelledError(err)) return;
  searchState.errorMessage = describeError(err);
};

// The same for a copy or paste of the entry `id`. One edited since its row was
// read is read again, so the next try acts on what the palette then shows.
const reportEntryFailure = async (err: unknown, id: string): Promise<void> => {
  reportSessionEndingFailure(err);
  if (!isEntriesChangedError(err)) return;
  void reloadPreview(id);
  await refreshPreservingError(searchState.errorMessage, searchState.query, [id]);
};

// Paste a specific entry, sharing the hide-on-return + diagnostics contract.
// Callers capture the row up front so an async step (or the picker) can never let
// the live selection drift onto a different entry before the paste lands.
// Changing format never changes the user's auto-paste policy.
const pasteRow = async ({ id, contentHash }: PickedRow, format?: PasteFormat): Promise<void> => {
  // The Tauri command hides the palette on its way out; drop any pending
  // throttled search so a keystroke typed within the throttle interval before
  // the paste doesn't land a runQuery against the now-hidden webview.
  cancelPendingQuery();
  try {
    await runSessionEndingAction((session) => pasteEntryCmd(id, format, session, contentHash));
    // A clean paste makes any prior failure diagnostic stale — drop the
    // StatusBar chip so it doesn't linger across a now-working paste.
    clearPasteDiagnostics();
  } catch (err) {
    await reportEntryFailure(err, id);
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
  await pasteRow(target, format);
};

// Load the entry's pasteable representations for the picker, bailing (with
// `undefined`) when a palette hide or reopen lands while the query is in
// flight so the picker never opens over a hidden window or against a row from
// an earlier session. `listPasteOptions` is the authority on what is
// pasteable. A failed listing is reported as such, distinct from an entry with
// a single format; neither falls back to pasting another format, so the
// palette and the clipboard stay as they were. Only the latest request
// answers: pressing the chord again on another row while an earlier listing
// is still in flight must not let that earlier answer open (or retarget) the
// picker.
let pasteOptionsRequest = 0;
const loadPasteOptions = async (id: string): Promise<PasteOption[] | undefined> => {
  pasteOptionsRequest += 1;
  const request = pasteOptionsRequest;
  const generation = pasteFormatPickerGeneration();
  const session = paletteSessionToken();
  let options: PasteOption[] | undefined;
  try {
    options = await listPasteOptions(id);
  } catch {
    options = undefined;
  }
  if (
    request !== pasteOptionsRequest ||
    pasteFormatPickerGeneration() !== generation ||
    !isPaletteSessionCurrent(session)
  ) {
    return undefined;
  }
  const t = messages().pastePicker;
  if (options === undefined) {
    showFormatNotice(t.optionsFailed);
    return undefined;
  }
  if (options.length < 2) {
    showFormatNotice(t.noAlternative);
    return undefined;
  }
  return options;
};

// Open the representation picker for an explicit entry id when it offers a
// real choice (two or more distinct pasteable formats). Shared by the keyboard
// chord and the right-click menu so both apply the same gate to the same
// captured id.
const offerPasteFormats = async ({ id, contentHash }: PickedRow): Promise<void> => {
  const options = await loadPasteOptions(id);
  if (options !== undefined) openPasteFormatPicker(id, options, contentHash);
};

/// A pointer click on a row pastes exactly that row: what the user pointed at
/// is on screen, so unlike Enter it does not wait for a search still landing
/// to pick a row from the new list. A row that is no longer listed when the
/// click is handled (a refresh replaced the list under the pointer) pastes
/// nothing — with the status note — rather than whichever entry took its row.
export const confirmClickedEntry = async (id: string): Promise<void> => {
  if (!isTauri()) return;
  const row = searchState.results.find((r) => r.id === id);
  if (row === undefined) {
    searchState.errorMessage = messages().palette.selectionLeftList;
    return;
  }
  await pasteRow(row);
};

export const confirmSelectionWithAlternateFormat = async (): Promise<void> => {
  if (!isTauri()) return;
  // As in `confirmSelection`: act on the freshest query results, not a row the
  // throttled search is about to replace; bail if they could not be settled.
  const target = await settledTarget();
  if (!target) return;
  await offerPasteFormats(target);
};

// Apply a choice from the representation picker. `undefined` is the "keep
// original" row — re-offer every captured representation (explicit Preserve,
// regardless of the user's paste_format_default) — while an option pastes
// exactly its representation. Shares the hide-on-return + diagnostics contract;
// the target is the id captured when the picker opened, not the live selection.
export const confirmPasteFormat = async (option: PasteOption | undefined): Promise<void> => {
  const { targetId, contentHash } = pasteFormatPickerState;
  closePasteFormatPicker();
  if (targetId === undefined || !isTauri()) return;
  if (option === undefined) {
    await pasteRow({ id: targetId, contentHash }, 'preserve');
    return;
  }
  cancelPendingQuery();
  try {
    await runSessionEndingAction((session) =>
      pasteEntryRepresentationCmd(targetId, option.mime, session, contentHash),
    );
    clearPasteDiagnostics();
  } catch (err) {
    await reportEntryFailure(err, targetId);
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
    await runSessionEndingAction((session) => copyEntryCmd(target.id, session, target.contentHash));
  } catch (err) {
    await reportEntryFailure(err, target.id);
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
  await refreshCurrent([target.id]);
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

// An entry the user deleted leaves the selection with it, so it does not count
// as one that went missing.
const deselect = (id: string): void => {
  if (multiSelectState.selected.has(id)) toggleMultiSelect(id);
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
  deselect(target.id);
  await refreshCurrent([target.id]);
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

// `refreshCurrent` resets `errorMessage` as it starts, so re-apply the
// action's error after the refresh — but only when (a) the active query
// hasn't moved on, and (b) the refresh itself didn't surface its own
// error (which is more important to show).
const refreshPreservingError = async (
  capturedError: string | undefined,
  queryBeforeAction: string,
  ids: readonly string[],
): Promise<void> => {
  await refreshCurrent(ids);
  if (capturedError === undefined) return;
  if (searchState.query !== queryBeforeAction) return;
  if (searchState.errorMessage !== undefined) return;
  searchState.errorMessage = capturedError;
};

const listedRows = (ids: readonly string[]): SearchResultDto[] => {
  const wanted = new Set(ids);
  return searchState.results.filter((r) => wanted.has(r.id));
};

/// Why the combined copy / paste of `ids` cannot run, in the user's language:
/// nothing listed among them can be joined, or (once the preview says so) the
/// join would exceed the entry limit. `undefined` when it can run. The daemon
/// refuses both as well; checking here keeps its English error off screen.
export const combineBlockedMessage = (ids: readonly string[]): string | undefined => {
  const rows = listedRows(ids);
  const block = combineBlock(combineCounts(rows), combinedPreviewFor(rows));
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

// How often a combined action stopped to say that its entries changed.
let changesTold = 0;

/// Settle any pending search, then hand back the multi-selection as it stood
/// when the key was pressed, in list order. The selection is read before the
/// wait as well: if it changed meanwhile (a row ticked, or a refresh dropped
/// one), the action is dropped with a note rather than run on a selection the
/// user did not confirm. `undefined` when there is nothing to act on.
/// `joins` marks an action that takes the entries' text: it also stops when an
/// entry was deleted, masked or edited since it was selected.
const settledMultiSelection = async (joins: boolean): Promise<string[] | undefined> => {
  const pressed = orderedMultiSelection();
  const told = changesTold;
  if (pressed.length === 0 && !multiSelectState.changed) return undefined;
  if (!(await settleForAction())) return undefined;
  const ids = orderedMultiSelection();
  // A press made before the user was told of a change stops with the one that
  // tells them.
  if (joins && (takeSelectionChanged() || told !== changesTold)) {
    changesTold += 1;
    showBulkActionError(messages().palette.combine.changed);
    return undefined;
  }
  if (ids.length !== pressed.length || ids.some((id, i) => id !== pressed[i])) {
    showBulkActionError(messages().palette.selectionChanged);
    return undefined;
  }
  return ids;
};

// `blockedBy` names why the action cannot run for these ids; it then leaves
// the selection and the list as they are and only says so.
const runBulkAction = async (
  perform: (ids: string[]) => Promise<unknown>,
  {
    joins = false,
    blockedBy,
  }: { joins?: boolean; blockedBy?: (ids: readonly string[]) => string | undefined } = {},
): Promise<void> => {
  if (!isTauri()) return;
  // Settle any pending/in-flight search first: the multi-selection is
  // reconciled against the result list, so flushing keeps the bulk copy/delete
  // scoped to the entries visible for the query the user actually typed. Bail
  // if the results could not be settled rather than acting on a stale set.
  const ids = await settledMultiSelection(joins);
  if (ids === undefined) return;
  const blocked = blockedBy?.(ids);
  if (blocked !== undefined) {
    showBulkActionError(blocked);
    return;
  }
  const queryBeforeAction = searchState.query;
  let actionError: string | undefined;
  let toldOfChange = false;
  try {
    await perform(ids);
  } catch (err) {
    // The palette was dismissed before the copy could land: it is gone, so
    // there is nothing to report or refresh.
    if (isCancelledError(err)) return;
    actionError = describeError(err);
    toldOfChange = isEntriesChangedError(err);
  }
  if (actionError === undefined) clearMultiSelect();
  bulkActionError = actionError;
  await refreshAfterBulkAction(actionError, queryBeforeAction, ids, toldOfChange);
};

// Bring the rows an action was about up to date, keeping its error on screen.
// `toldOfChange` when that error said that the entries changed: what this read
// then finds changed does not stop the next try as well. After any other
// error a change is news.
const refreshAfterBulkAction = async (
  actionError: string | undefined,
  queryBeforeAction: string,
  ids: readonly string[],
  toldOfChange: boolean,
): Promise<void> => {
  await refreshPreservingError(actionError, queryBeforeAction, ids);
  if (toldOfChange) takeSelectionChanged();
};

// The combined copy / paste join the selection in the chosen order with the
// chosen separator (see `combine.svelte`).
const copyCombined = (ids: string[]): Promise<void> =>
  copyEntriesCombinedCmd(combineParts(listedRows(ids)), combineState.separator, showingNumber());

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
  // Taken now, not when the call goes out: what was on screen is what was
  // confirmed, and the daemon refuses it if an entry changes in between.
  const parts = combineParts(listedRows(ids));
  const { separator } = combineState;
  try {
    await runSessionEndingAction((session) => pasteEntriesCombinedCmd(parts, separator, session));
    clearPasteDiagnostics();
    // A success that comes back once the palette was shown again belongs to
    // the earlier showing; the selection on screen now is a new one.
    if (currentShowing() === showing) clearMultiSelect();
  } catch (err) {
    reportSessionEndingFailure(err);
    if (searchState.errorMessage !== undefined) bulkActionError = searchState.errorMessage;
    if (isEntriesChangedError(err)) {
      await refreshAfterBulkAction(searchState.errorMessage, searchState.query, ids, true);
    }
  }
};

export const copyMultiSelection = (): Promise<void> =>
  runBulkAction(copyCombined, { joins: true, blockedBy: combineBlockedMessage });

export const pasteMultiSelection = async (): Promise<void> => {
  if (!isTauri()) return;
  const ids = await settledMultiSelection(true);
  if (ids === undefined) return;
  await pasteCombined(ids);
};

export const deleteMultiSelection = (): Promise<void> => runBulkAction(deleteEntriesCmd);

// --- Explicit-target variants for the right-click context menu ---
// Each acts on the id captured when the menu opened and never reads the live
// selection, so a background refresh (a clipboard capture) landing
// between opening the menu and clicking an item cannot redirect the action onto
// a different entry. Multi-target copy/delete reuse the bulk path
// (`copyMultiSelection` / `deleteMultiSelection`) — its target is the user's
// own multi-selection set, which a background refresh does not mutate.

export const copyEntryById = async (id: string): Promise<void> => {
  if (!isTauri()) return;
  // Same hide-on-return contract as `copySelection` — cancel the throttled search
  // before the IPC so it can't fire a query post-hide.
  cancelPendingQuery();
  const { contentHash } = pickedRow(id);
  try {
    await runSessionEndingAction((session) => copyEntryCmd(id, session, contentHash));
  } catch (err) {
    await reportEntryFailure(err, id);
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
    await copyEntryInPlaceCmd(id, showingNumber(), pickedRow(id).contentHash);
  } catch (err) {
    // The palette was dismissed before the copy landed: nothing to report.
    if (isCancelledError(err)) return false;
    inPlaceCopyError = describeError(err);
    if (isEntriesChangedError(err)) void reloadPreview(id);
    await refreshPreservingError(inPlaceCopyError, queryBeforeAction, [id]);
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
  await pasteRow(pickedRow(id));
};

// The right-click menu's "paste as…" entry. The menu only shows it when the
// row's summary offers a real choice (see `offersPasteFormatChoice`), but the
// backend listing stays the authority: a single format or a failed listing
// leaves a status note instead of opening a picker with nothing to pick.
export const openPasteFormatPickerFor = async (id: string): Promise<void> => {
  if (!isTauri()) return;
  await offerPasteFormats(pickedRow(id));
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
  deselect(id);
  await refreshCurrent([id]);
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

// The same for an action that takes the rows' text, which must also still be
// the one the menu was opened on.
const joinTargetsChanged = (ids: readonly string[]): string | undefined =>
  takeSelectionChanged() ? messages().palette.combine.changed : menuTargetsChanged(ids);

const runBulkActionOnIds = async (
  ids: string[],
  perform: (ids: string[]) => Promise<unknown>,
  blockedBy?: (ids: readonly string[]) => string | undefined,
): Promise<void> => {
  if (!isTauri() || ids.length === 0) return;
  const blocked = (blockedBy ?? menuTargetsChanged)(ids);
  if (blocked !== undefined) {
    showBulkActionError(blocked);
    return;
  }
  cancelPendingQuery();
  const queryBeforeAction = searchState.query;
  let actionError: string | undefined;
  let toldOfChange = false;
  try {
    await perform(ids);
  } catch (err) {
    // The palette was dismissed before the copy could land: it is gone, so
    // there is nothing to report or refresh.
    if (isCancelledError(err)) return;
    actionError = describeError(err);
    toldOfChange = isEntriesChangedError(err);
  }
  if (actionError === undefined) clearMultiSelect();
  bulkActionError = actionError;
  await refreshAfterBulkAction(actionError, queryBeforeAction, ids, toldOfChange);
};

export const copyEntriesByIds = (ids: string[]): Promise<void> =>
  runBulkActionOnIds(
    ids,
    copyCombined,
    (targets) => joinTargetsChanged(targets) ?? combineBlockedMessage(targets),
  );

export const pasteEntriesByIds = async (ids: string[]): Promise<void> => {
  if (!isTauri() || ids.length === 0) return;
  const changed = joinTargetsChanged(ids);
  if (changed !== undefined) {
    showBulkActionError(changed);
    return;
  }
  await pasteCombined(ids);
};

export const deleteEntriesByIds = (ids: string[]): Promise<void> =>
  runBulkActionOnIds(ids, deleteEntriesCmd);
