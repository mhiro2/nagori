// Typed bindings for the Tauri command surface. The Rust side exposes the
// same names via `#[tauri::command]`.

import { Channel } from '@tauri-apps/api/core';

import type { Edges } from './previewPlacement';
import { invoke } from './tauri';
import type {
  AiActionId,
  AiActionResult,
  AiAvailability,
  AiStreamEvent,
  AppDenyRule,
  CombinedPreview,
  CombinePart,
  EditableEntryText,
  CombineSeparator,
  AppSettings,
  CliInstallResult,
  CliInstallStatus,
  DataDirSyncWarning,
  EntryDto,
  EntryLabel,
  RecognizedText,
  EntryPreviewDto,
  HotkeyFailure,
  IconRect,
  PasteFormat,
  PasteOption,
  PermissionAssistSnapshot,
  PermissionsCloseReason,
  PermissionStatus,
  PlatformCapabilities,
  QuickActionId,
  SearchCursor,
  SearchPage,
  SearchRequest,
  SearchResponse,
  SearchResultDto,
  SemanticIndexStatus,
  UpdateInfo,
} from './types';

export const searchClipboard = (request: SearchRequest): Promise<SearchResponse> =>
  invoke('search_clipboard', { request });

// Abort the in-flight search tagged with `requestId`. A no-op once that search
// has finished, so a late cancel never hits the search that replaced it.
export const cancelSearch = (requestId: number): Promise<void> =>
  invoke('cancel_search', { requestId });

// Continue a search past the rows already `listed`, up to `count` of them.
export const searchRest = (
  request: SearchRequest,
  listed: string[],
  count: number,
): Promise<SearchPage> => invoke('search_rest', { request, listed, count });

// The page `cursor` points at. Rejects with `not_found` once the backend let go
// of that search (the palette was hidden, another search began).
export const searchNext = (cursor: SearchCursor, count: number): Promise<SearchPage> =>
  invoke('search_next', { cursor, count });

// The rows of `ids` as they are now, in that order; entries that are gone or no
// longer pass the filters are left out. At most 200 at a time.
export const refreshSearchRows = (
  request: SearchRequest,
  ids: string[],
): Promise<SearchResultDto[]> => invoke('refresh_search_rows', { request, ids });

// Every app the live history was copied from, most recently seen first.
export const listSourceApps = (): Promise<string[]> => invoke('list_source_apps');

export const closePalette = (): Promise<void> => invoke('close_palette');

// Raise an OS notification for an auto-paste failure that happened while the
// palette was hidden. Notifications never take focus from the app the user is
// in.
export const notifyPasteFailure = (title: string, body: string): Promise<void> =>
  invoke('notify_paste_failure', { title, body });

// The backend's number for the palette showing on screen, or `null` while the
// palette is not open.
export const currentPaletteSession = (): Promise<number | null> =>
  invoke('current_palette_session');

// Size the palette window to `height` logical pixels within its monitor's work
// area (the backend clamps and re-centres).
export const fitPaletteHeight = (height: number): Promise<void> =>
  invoke('fit_palette_height', { height });

// Move the palette so the pointer position it was opened at sits at (`x`, `y`)
// logical points from its top-left corner (only when it opens at the pointer,
// and only for the showing `session` it was measured in); the backend also
// keeps the measurement for the next opening.
// Resolves whether the measured row landed under the pointer: false when the
// window had to move aside to stay on screen (or did not move at all).
export const alignPaletteToPointer = (session: number, x: number, y: number): Promise<boolean> =>
  invoke('align_palette_to_pointer', { session, x, y });

// Start moving the palette with the mouse button held on its top area. The
// `session` showing then keeps the place the user drags it to, through later
// size changes. Resolves false, moving nothing, once that showing has ended.
export const dragPalette = (session: number): Promise<boolean> =>
  invoke('drag_palette', { session });

// Keep the `session` showing open after its pastes and copies (or release it).
// Resolves whether it is kept open now: false once the showing ended. Without
// a number the backend means the open showing.
export const setPaletteKeptOpen = (session: number | undefined, kept: boolean): Promise<boolean> =>
  invoke('set_palette_kept_open', { session: session ?? null, kept });

// Whether the `session` showing was placed with the pointer over its rows.
export const palettePlacedAtPointer = (session: number): Promise<boolean> =>
  invoke('palette_placed_at_pointer', { session });

// Size the palette to `width` logical pixels, with `insets` of clear space
// around it. `recenter` places it as a showing opens it; otherwise it keeps its
// left edge (moving left only to stay on screen).
export const fitPaletteWidth = (width: number, recenter: boolean, insets: Edges): Promise<void> =>
  invoke('fit_palette_width', { width, recenter, insets });

// Logical pixels between the palette and the edges of the screen's work area;
// `null` where the platform does not say where the window is.
export const paletteRoom = (): Promise<Edges | null> => invoke('palette_room');

// The areas the palette painted, in logical pixels from the window's top-left
// corner. Clicks elsewhere in the window go to what is behind it; an empty list
// makes all of it solid again.
export const setPaletteRegions = (
  regions: { x: number; y: number; width: number; height: number }[],
): Promise<void> => invoke('set_palette_regions', { regions });

// The palette clipboard commands name the showing they were sent from
// (`session`, see `currentShowing`): the backend drops one whose showing is no
// longer the open one, so a request still on its way when the palette was
// dismissed and shown again cannot act for the new showing. Those that act on
// one entry also name the body its row showed (`contentHash`): the backend
// refuses with `entries_changed` once the entry holds another.

// Every palette format respects the user's auto-paste setting.
export const pasteEntryFromPalette = (
  entryId: string,
  format?: PasteFormat,
  session?: number,
  contentHash?: string,
): Promise<void> =>
  invoke('paste_entry_from_palette', {
    entryId,
    format,
    session: session ?? null,
    contentHash: contentHash ?? null,
  });

// Paste exactly one chosen representation of an entry (the "paste as PNG /
// plain text / files" picker). `mime` must be one returned by
// `listPasteOptions`; the backend re-validates and refuses anything it can't
// publish rather than falling back to the primary.
export const pasteEntryRepresentationFromPalette = (
  entryId: string,
  mime: string,
  session?: number,
  contentHash?: string,
): Promise<void> =>
  invoke('paste_entry_representation_from_palette', {
    entryId,
    mime,
    session: session ?? null,
    contentHash: contentHash ?? null,
  });

// The distinct representations the entry can be pasted as, in canonical order.
// Empty when the entry has nothing extra to offer (or is blocked); the caller
// then explains that there is no other format instead of pasting.
export const listPasteOptions = (entryId: string): Promise<PasteOption[]> =>
  invoke('list_paste_options', { entryId });

// Copy / paste a quick-action result without adding it to the history.
export const copyTextFromPalette = (text: string, session?: number): Promise<void> =>
  invoke('copy_text_from_palette', { text, selectedFrom: null, session: session ?? null });
// The same for a part selected in `source`, which helps to tell whether the part
// is a secret.
export const copySelectionFromPalette = (
  text: string,
  source: string,
  session?: number,
): Promise<void> =>
  invoke('copy_text_from_palette', { text, selectedFrom: source, session: session ?? null });
export const pasteTextFromPalette = (text: string, session?: number): Promise<void> =>
  invoke('paste_text_from_palette', { text, session: session ?? null });

export const copyEntryFromPalette = (
  entryId: string,
  session?: number,
  contentHash?: string,
): Promise<void> =>
  invoke('copy_entry_from_palette', {
    entryId,
    session: session ?? null,
    contentHash: contentHash ?? null,
  });

// Copy an entry and leave the palette open on it: no hide, no paste. Dropped
// (as cancelled) once the palette has been dismissed.
export const copyEntryInPalette = (
  entryId: string,
  session?: number,
  contentHash?: string,
): Promise<void> =>
  invoke('copy_entry_in_palette', {
    entryId,
    session: session ?? null,
    contentHash: contentHash ?? null,
  });

export const getEntryPreview = (entryId: string, query?: string): Promise<EntryPreviewDto> =>
  invoke('get_entry_preview', { entryId, query: query?.trim() ? query : undefined });

// Expanded preview body (1 MiB cap). Backend rejects non-Public entries
// with a `forbidden` code; the UI gates the button accordingly so the
// promise rarely sees that error in practice.
export const getEntryPreviewFull = (entryId: string): Promise<EntryPreviewDto> =>
  invoke('get_entry_preview_full', { entryId });

export const deleteEntry = (id: string): Promise<void> => invoke('delete_entry', { id });

export const deleteEntries = (ids: string[]): Promise<number> => invoke('delete_entries', { ids });

export const purgeDeletedEntries = (): Promise<number> => invoke('purge_deleted_entries');

// Clear every non-pinned entry. Returns how many left the palette. The rows are
// hidden synchronously and physically reclaimed in the background, so this
// resolves in milliseconds regardless of history size — the caller can re-run
// its query as soon as it returns and will see an empty list.
export const clearHistory = (): Promise<number> => invoke('clear_history');

export const copyEntriesCombined = (
  parts: CombinePart[],
  separator: CombineSeparator,
  session?: number,
): Promise<void> => invoke('copy_entries_combined', { parts, separator, session: session ?? null });

// What a combined copy of `parts` would produce, read-only (no clipboard write,
// no history row).
export const previewEntriesCombined = (
  parts: CombinePart[],
  separator: CombineSeparator,
): Promise<CombinedPreview> => invoke('preview_entries_combined', { parts, separator });

// Join the entries like `copyEntriesCombined` and paste the result into the
// app the palette was opened from (hides the palette, like a single paste).
export const pasteEntriesCombined = (
  parts: CombinePart[],
  separator: CombineSeparator,
  session?: number,
): Promise<void> =>
  invoke('paste_entries_combined', { parts, separator, session: session ?? null });

export const pinEntry = (id: string, pinned: boolean): Promise<void> =>
  invoke('pin_entry', { id, pinned });

export const getEntryLabel = (id: string): Promise<EntryLabel | null> =>
  invoke('get_entry_label', { id });

// Names the entry (which also pins it); `name: null` clears the name.
export const setEntryLabel = (id: string, name: string | null, aliases: string[]): Promise<void> =>
  invoke('set_entry_label', { id, name, aliases });

// The full body of a text entry for the inspector's editor. Rejected for
// masked and non-text entries.
export const getEditableEntryText = (id: string): Promise<EditableEntryText> =>
  invoke('get_editable_entry_text', { id });

// Replaces the stored body of a text entry (pasting an edited copy once uses
// `pasteTextFromPalette` and stores nothing). `contentHash` is the body the edit
// started from: rejected with `entries_changed` if the entry holds another by
// now. Resolves to the hash of the new body.
export const updateEntryText = (id: string, contentHash: string, text: string): Promise<string> =>
  invoke('update_entry_text', { id, contentHash, text });

// Recognizes the text in an image entry on device. Rejected for masked and
// non-image entries, and where the host has no recognizer.
export const recognizeImageText = (entryId: string): Promise<RecognizedText> =>
  invoke('recognize_image_text', { entryId });

export const runQuickAction = (action: QuickActionId, entryId: string): Promise<AiActionResult> =>
  invoke('run_quick_action', { action, entryId });

// Starts a streaming AI action. Its messages arrive on `onEvent` through a
// channel only this call holds, so no other window can listen in; delivery may
// begin before the returned promise resolves with the request id, which
// `cancelAiAction` accepts.
export const startAiAction = (
  action: AiActionId,
  entryId: string,
  onEvent: (event: AiStreamEvent) => void,
  // The language to translate into; `Translate` needs one, the others ignore it.
  targetLanguage?: string,
): Promise<string> =>
  invoke('start_ai_action', {
    action,
    entryId,
    targetLanguage,
    onEvent: new Channel<AiStreamEvent>(onEvent),
  });

export const cancelAiAction = (requestId: string): Promise<void> =>
  invoke('cancel_ai_action', { requestId });

export const getAiAvailability = (): Promise<AiAvailability> => invoke('get_ai_availability');

export const getSemanticIndexStatus = (): Promise<SemanticIndexStatus> =>
  invoke('get_semantic_index_status');

export const rebuildSemanticIndex = (): Promise<void> => invoke('rebuild_semantic_index');

export const getSettings = (): Promise<AppSettings> => invoke('get_settings');

// Canonical password-manager preset shipped with the daemon. The Privacy
// tab's "Block password managers" toggle calls this on mount so it can
// re-add the bundled rules if the user toggles the preset back on after
// disabling it — without it the frontend would have to keep its own
// duplicate of the preset list in sync with `nagori-core`.
export const passwordManagerPreset = (): Promise<AppDenyRule[]> =>
  invoke('password_manager_preset');

// Serialize `update_settings` IPC at the module level. `save_settings`
// inside the daemon writes through a multi-connection SQLite pool, so two
// in-flight calls can settle out of order — fine when one SettingsView
// owns the conversation, but two overlapping instances (a window
// unmounting while another opens) race the SQLite writes and the later
// dispatch can land first. Chaining each call off the tail of the
// previous IPC enforces submission-order writes globally, without
// requiring backend cooperation. Last-write-wins is preserved because
// the backend accepts full snapshots. The `.catch` after `next` detaches
// the queue tail from any rejection so a single failed save (e.g. an
// invalid hotkey) does not poison subsequent callers — they still chain
// off a resolved tail and dispatch normally.
let updateSettingsTail: Promise<unknown> = Promise.resolve();

// `settings.revision` is the compare-and-swap base — the revision the caller
// last observed via `getSettings` or a `settings_changed` broadcast. The daemon
// rejects the write with a `settings_conflict` error if the stored revision has
// moved since then, so a stale full-blob snapshot cannot revert a concurrent
// single-field change (e.g. the tray pausing capture). The post-write revision
// reaches the caller via the `settings_changed` broadcast, so the resolved
// value is discarded here.
export const updateSettings = (settings: AppSettings): Promise<void> => {
  const next = updateSettingsTail.then(() => invoke<void>('update_settings', { settings }));
  updateSettingsTail = next.catch(() => undefined);
  return next;
};

export const hidePalette = (): Promise<void> => invoke('hide_palette');

// Show the standalone Settings window. The window is declared with native
// decorations in `tauri.conf.json`, so the OS supplies the close button,
// title-bar drag, and Cmd+Tab / Alt+Tab membership — this command only flips
// its visibility.
//
// `route` is an optional tab hint that surfaces an in-window navigate event
// after the window is shown, so a caller that already knows where the user
// needs to land (e.g. the Palette's StatusBar accessibility indicator) can
// jump straight to that tab instead of relying on the SettingsView's first-
// launch heuristic.
export const openSettingsWindow = (route?: string): Promise<void> =>
  route === undefined ? invoke('open_settings') : invoke('open_settings', { route });

export const getPermissions = (): Promise<PermissionStatus[]> => invoke('get_permissions');

export const getCapabilities = (): Promise<PlatformCapabilities> => invoke('get_capabilities');

// Returns a warning when the data directory is inside a cloud-sync folder
// (the plaintext history would be copied off-device), or `null` otherwise.
export const getDataDirSyncWarning = (): Promise<DataDirSyncWarning | null> =>
  invoke('data_dir_sync_warning');

export const setCaptureEnabled = (enabled: boolean): Promise<AppSettings> =>
  invoke('set_capture_enabled', { enabled });

export const saveAiResult = (text: string): Promise<EntryDto> => invoke('save_ai_result', { text });

// ---- Permissions window ----------------------------------------------------
//
// Settings opens the window (and with `start` begins the assisted grant); the
// palette's chip may only bring it up — Rust ignores `start` there. The
// window itself follows its session over a channel — it has no event
// permission — and tags every state-changing call with the session
// `generation` so a call left over from an earlier showing is ignored.

export const openPermissionsWindow = (start: boolean): Promise<void> =>
  invoke('open_permissions_window', { start });

export const watchPermissionAssist = (
  onUpdate: (snapshot: PermissionAssistSnapshot) => void,
): Promise<PermissionAssistSnapshot> => {
  const channel = new Channel<PermissionAssistSnapshot>(onUpdate);
  return invoke('watch_permission_assist', { onUpdate: channel });
};

export const beginPermissionAssist = (generation: number): Promise<void> =>
  invoke('begin_permission_assist', { generation });

// `resume`: after the watch timed out, start it (and the docking) again —
// what "Check again" does; a check on refocus passes false.
export const recheckPermission = (generation: number, resume: boolean): Promise<void> =>
  invoke('recheck_permission', { generation, resume });

export const setDragSourceRect = (generation: number, rect: IconRect | null): Promise<void> =>
  invoke('set_drag_source_rect', { generation, rect });

export const fitPermissionsWindow = (generation: number, height: number): Promise<void> =>
  invoke('fit_permissions_window', { generation, height });

export const closePermissionsWindow = (
  generation: number,
  reason: PermissionsCloseReason,
): Promise<void> => invoke('close_permissions_window', { generation, reason });

export const openShortcutSettings = (generation: number): Promise<void> =>
  invoke('open_shortcut_settings', { generation });

// Public-only external URL open. Backend verifies sensitivity, entry-id
// vs. URL match, and scheme allowlist (https/http) before handing the
// URL to the platform's default opener; the renderer also gates the
// trigger to keep forged invokes out of the UI loop.
export const openUrlExternal = (entryId: string, url: string): Promise<void> =>
  invoke('open_url_external', { entryId, url });

export const previewEntry = (entryId: string): Promise<void> =>
  invoke('preview_entry', { entryId });

// Version of the running build (from the bundle's own config). Not an app
// command: every window with `core:default` may read it, and it never touches
// the network. After an update is installed it keeps naming the old version
// until the restart.
export const getAppVersion = (): Promise<string> => invoke('plugin:app|version');

export const checkForUpdates = (): Promise<UpdateInfo | null> => invoke('check_for_updates');

// Opens the GitHub release page for `version` in the default browser. The
// backend builds the URL from the version, so the renderer cannot redirect
// the opener elsewhere.
export const openReleasePage = (version: string): Promise<void> =>
  invoke('open_release_page', { version });

// Downloads, verifies, and installs the update the user confirmed, then
// restarts the app. Resolves just before the restart; the backend refuses
// when the feed no longer offers `version`.
export const installUpdate = (version: string): Promise<void> =>
  invoke('install_update', { version });

// Read-only state of the bundled `nagori` CLI relative to `~/.local/bin` and
// the user's shell PATH — drives the Settings → CLI install affordance.
export const cliInstallStatus = (): Promise<CliInstallStatus> => invoke('cli_install_status');

// Symlink the bundled CLI into `~/.local/bin` (macOS / Linux only). Rejects
// with an `unsupported` code on Windows and an `internal` code under
// `tauri dev`, where no sidecar ships beside the dev binary.
export const installCli = (): Promise<CliInstallResult> => invoke('install_cli');

// Backend cache mirror of the latest `nagori://hotkey_register_failed`
// emit. Returns `null` when the most recent (re-)registration succeeded
// — used by the always-on App-level subscriber on mount to recover from
// a startup race where the live emit fires before the listener attaches.
export const lastHotkeyFailure = (): Promise<HotkeyFailure | null> => invoke('last_hotkey_failure');

// Whether the palette shortcut is bound right now (live registration state,
// unlike the failure cache above, which keeps the requested accelerator's
// failure after a rollback). Settings follows `paletteShortcutChanged` after
// this initial read.
export const paletteShortcutBound = (): Promise<boolean> => invoke('palette_shortcut_bound');
