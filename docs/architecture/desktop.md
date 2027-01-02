# Desktop app

The Tauri command layer, the Svelte frontend, and the tray, hotkeys, updater
and other shell integration.

This document covers the boundaries, the rules that hold across components and
the reasons behind them. What a single component looks like and how it reacts
is described next to its code and pinned by its tests, not here.

## Command layer

Tauri commands (`apps/desktop/src-tauri`) are thin: deserialize → call
`NagoriRuntime` → serialize a DTO. Direct SQL, ranking, or AI logic in a
`#[tauri::command]` is a regression.

```rust
#[tauri::command]
async fn search_clipboard(
    state: tauri::State<'_, AppState>,
    query: String,
) -> Result<Vec<SearchResultDto>, CommandError> {
    state.runtime.search(query.into()).await.map_err(Into::into)
}
```

One kind of platform call does live in this layer, because it coordinates
desktop focus and not domain logic: `state.window.activate_app(bundle_id)` (the
`WindowBehavior` trait) brings back the app that was in front before the
palette opened. It runs whether auto-paste is on or off: with it on, focus has
to return before the synthesised ⌘V; with it off, the user's own ⌘V should hit
the source window. Linux Wayland has no frontmost handle, so there it does
nothing and the compositor hands focus back.

**DTOs** (`apps/desktop/src-tauri/src/dto/`) are camelCase and mirrored in
`apps/desktop/src/app/lib/types.ts`. A list row (`SearchResultDto`) never
carries the body; the preview fetches it. File lists get a `fileSummary` (names
and a home-folded location) only on Public / Unknown rows, and others fall back
to the redacted `preview`.

**Errors.** `CommandError { code, message, recoverable }` is the only error
shape the frontend sees. File system paths, raw OS errors, and clipboard
content never cross this boundary.

**Window grants.** Each window can call only the commands it was granted; see
the command ACL in [Security notes](./security.md#security-notes) and the table
in [`docs/command-surface.md`](../command-surface.md).

## Frontend map

`apps/desktop/src/app/`:

| Part | Responsibility |
|------|----------------|
| `components/Palette.svelte` | Container and window-level key handling; draws its own frame, since the window is transparent |
| `components/SearchBox.svelte`, `FilterMenu.svelte`, `FilterChips.svelte` | Query, every filter behind one trigger, and the conditions in force |
| `components/ResultList.svelte`, `ResultItem.svelte` | The listbox and its rows |
| `components/PreviewPane.svelte`, `PreviewBody*.svelte` | The selected entry's body, per kind |
| `components/ActionInspector.svelte` and its parts | The action menu and the work view for a run, a result or a form |
| `components/EntryContextMenu.svelte` | The right-click menu |
| `components/ConfirmDialog.svelte` | The frame every in-app confirmation shares |
| `components/StatusBar.svelte`, `SearchEmptyState.svelte` | Recording state, what Enter will do, notices, and guidance for an empty list |
| `routes/SettingsRoute.svelte`, `components/settings/` | The Settings window |
| `routes/PermissionsRoute.svelte` | The permissions window, a view of state kept in Rust |
| `stores/searchQuery`, `searchPages`, `searchPreview` | The result set, further pages, and preview hydration |
| `stores/paletteSession` | What one showing of the palette is and how it ended |
| `stores/settings` | The single source for `captureEnabled()`, `accessibilityState()` and `accessibilityGranted()` |
| `lib/keybindings.ts` | The one table of palette bindings and how remaps resolve |
| `lib/i18n/` | See [Internationalization](./i18n.md) |

## Palette rules

These hold for every component of the palette. The principle behind most of
them is that an action lands on the entry the user picked, or on nothing.

### The target of an action

- Enter and the other action keys settle a pending search first. If the list on
  screen already answered the typed query, the row highlighted at the key press
  is the target; if a refresh meanwhile removed it, the action is dropped with
  a note instead of moving to a neighbour.
- A click acts on the row it landed on, by id, without waiting for a newer
  query. It does nothing if that row is no longer listed.
- A bulk action acts on the selection as it stood at the key press, and the
  context menu on the ids it was opened for. If either changed, the action is
  dropped.
- While the action menu or work view is open, the list is read-only, so a stray
  click cannot re-target a run or discard a result.
- *Paste as…* never falls back to another format, and a filled-in template or
  an edited copy is pasted once without touching the stored entry.

### Selection and pointer

- The selection is an index into the result list. A new query starts at the
  top; a refresh of the same query keeps the cursor on the entry by id, so a
  capture that lands while browsing does not change what Enter does.
- Hover selects a row only when the pointer really moved. Webviews dispatch a
  synthetic move at the same position when content scrolls under a resting
  pointer, which would otherwise take the selection.
- Rows have one fixed height (`ROW_HEIGHT_PX`). The list height, the window
  height and the windowed rendering are derived from it, so a selected row that
  grows was considered and rejected.
- Only rows near the viewport are in the DOM (`lib/listWindow`). The selected
  row and the first history row are always rendered, because
  `aria-activedescendant` and the section heading point at them.

### Keyboard

- Focus stays in the search field while the arrows move the highlighted row,
  which the field exposes through `aria-activedescendant`. `aria-selected`
  reports the multi-selection only, never the cursor.
- Bindings live in one table, `PALETTE_BINDINGS`. An entry with a `slot` can be
  replaced or switched off through `paletteHotkeys`; the others (arrows, Enter,
  Escape, Home / End) are fixed. Settings refuses a chord that is taken or that
  types into the search field, and `validate_for_save` refuses the same shapes.
  A collision that is already stored still loads, with the fixed keys winning.
- A chord that also edits text (word delete, Home / End) belongs to the search
  field while it holds text (`yieldsToTextField`), and an auto-repeated delete
  never becomes an entry delete. Enter and Space on a focused control belong to
  that control (`yieldsToControlActivation`).
- Menus and dialogs keep their own keys, so nothing reaches the palette's
  handlers behind them, and hand focus back when they close.

### One showing of the palette

Each showing has a number, the backend's palette session (`PaletteTicket::id`,
`current_palette_session`). Every palette copy and paste command, every
`paste_failed` notice and every placement request carries it, and one that
names another showing is dropped. A late answer therefore never acts for, or
reports into, a palette that was reopened meanwhile. The backend half is in
[Platform adapters](./platform.md#publish-then-paste-atomicity).

How a showing ended decides what the next one does: after an action that hid
the palette it starts fresh, after a dismissal it resumes the query, filters
and multi-selection. `stores/paletteSession` explains how the two are told
apart. Either way the cursor starts on the first history row, since the entries
copied since are the likeliest target.

The palette hides on window blur. That is why its context menu is a DOM popover
and not a native menu, which would take key focus and close the palette, and
why the action menu is not a window of its own. A palette that is *kept open*
ignores blur and learns of a real hide from `nagori://palette_hidden`.

### Placement and size

`commands/window_commands.rs` places the window; the palette only measures.

- It opens on the monitor under the pointer, not on the active window's: that
  needs window-list access per platform, which Wayland withholds, and the two
  agree in the common case. It stays inside the monitor's work area.
- `palettePosition: pointer` puts the pointer over the row Enter would act on.
  The window is shown first and aligned once the rows are laid out
  (`align_palette_to_pointer`). Until that settles, a click on a row does
  nothing, because the rows can still shift under a resting pointer. Once a
  key, the wheel or a pointer movement shows the user has started, the window
  no longer moves.
- `palettePosition: last` stores the place per monitor, in a file beside the
  database (`state/palette_place.rs`). A drag otherwise lasts for its showing.
- *Visible rows* is a height: the palette measures its chrome and asks
  `fit_palette_height` for that plus the rows, clamped to the work area.
- `paletteLayout` is `split` (Standard, the default) or `compact`. Below a
  measured width of 680px Standard gives the list the full width.

#### The compact stage

In the compact layout the list and the preview are two cards in one clear
window that is larger than both (`commands/palette_stage.rs`,
`PaletteStage.svelte`). The window already covers every place a preview can
take, so opening, moving, resizing or switching sides is CSS alone: no OS
resize to flicker, no list that moves, no pointer events caused by the window
changing under it. One window rather than two keeps one keyboard focus, one
text selection and one blur that means "the user left".

- Every place in `window_commands` (centred, at the pointer, remembered,
  dragged) is the *list's*. The clear space, the same on both sides, is taken
  off each frame read and added to each frame set.
- The stage may hang over the left, right and bottom edges of the screen but
  not the top: macOS moves a window that reaches into the menu bar back down,
  and the list with it. So a preview never starts above the list.
- Clicks in the clear space belong to what is behind it. The palette reports
  what it painted (`set_palette_regions`). GTK takes that as the window's input
  shape. macOS and Windows can only let the pointer through a whole window, so
  while the palette is on screen the pointer is compared with those areas every
  25 ms (100 ms while it is far away) and the switch is made when it crosses an
  edge. It is never made while a mouse button is down, or a text selection
  dragged past the card would end there. One look takes under 1 µs, one switch
  about 12 µs, and nothing runs while the palette is hidden.
- The room around the list is asked for when a preview opens and when the
  window has moved (`palette_room`); `lib/previewPlacement` does the rest.
  Wayland does not tell a window where it is, so there the window's own size
  is the bound, and the list is taken to be in the middle of the screen.
- When it opens is decided in one place that knows nothing of the page
  (`lib/previewIntent`): closed, opened by itself, or opened by hand, and for
  which entry. `lib/floatingPreview` feeds it what the user did; every wait is
  one of its timers. A row is read only once it is chosen, so sweeping over a
  hundred rows reads one body. A held arrow key passes rows only while it
  repeats faster than the wait; at a slower repeat the preview follows, with
  at most two reads on the way.
- During multi-selection the compact stage uses the combined preview already
  requested for the footer. It opens when there is joinable text and room
  beside the list, and is tried again once the window was moved. Dismissal
  lasts for the current selection. Only an explicit request can replace the
  list when neither side fits. No single body is read meanwhile.
- Only a pointer that was moved chooses a row (`lib/pointerMotion`). The
  window appearing, the list scrolling and new results all put rows under a
  resting pointer, and engines report those as moves.
- On its way to the preview the pointer may cross other rows. They are left
  alone while it heads for the card (`lib/hoverPath`), and reaching the card
  puts the highlight back on the entry shown, so Enter pastes what is on
  screen.
- The preview is as large as its content needs, within bounds per kind
  (`lib/previewSize`). What it needs is read off the card itself, laid out
  unseen once per body, so wrapping and scripts are never estimated; a body
  certain to fill the largest card is not measured at all. The size goes up in
  steps and is kept while it still fits, so similar entries do not make it
  twitch. Nothing observes the card's size, so nothing can loop.
- The system shadow keeps the outline it was first drawn for, so the cards
  draw their own.

### Memory while closed (macOS)

WebKit keeps the drawing buffers of a hidden page: about 78 MB for the compact
stage and 30 MB for the standard layout. It replaces them only while the window
is on screen, so shrinking a hidden page frees nothing. A minute after the
palette closed, and after launch, its page is therefore drawn 64 points high
for half a second in a window that is on screen but fully clear
(`commands/palette_memory.rs`). That leaves about 2 MB.

- Only the webview is resized. The window keeps its frame, so nothing in
  placement has to know.
- The clear window takes neither the focus nor clicks, and it does not count as
  a shown palette: the shortcut opens the palette then instead of closing it.
  While Nagori is the active app this waits, because closing its front window
  would hand the keyboard to the clear one.
- The next showing gives the page its size back first. It is painted about
  25 ms later than one whose buffers were kept.

### Keeping a list current

- A search asks for 50 rows, and the rest is read in pages of 100 only when the
  user gets there; see *Further pages* in [Search](./search.md#further-pages).
- The unpaged recent listing is simply searched again on every change. Any
  other list keeps its order until the next search and re-reads its rows by id
  (`refresh_search_rows`), so nothing jumps, while a deleted entry or a raised
  sensitivity still shows at once.
- After a change that does not name its entry (a write over IPC), every row is
  marked. An action reads its rows again before it acts and is refused if that
  fails.
- An empty or unsatisfying Auto result offers the same query as a full-history
  `Exact` search; see *Substring scan window* in
  [Search](./search.md#substring-scan-window).

### Preview

- The pane follows the cursor without a debounce: `stores/searchPreview`
  answers from a small cache or keeps at most two fetches in flight, the newest
  selection replacing any that waits. An answer for a row the user left only
  fills the cache.
- Bodies arrive cut to head and tail (128 KiB / 4,000 lines). The flag that a
  match is hidden in the cut part is decided in the backend, against the stored
  normalized text. The full body is available for Public entries only, a gate
  the command enforces itself.
- The cache and the body on screen are forgotten when the palette hides, and on
  an edit, a settings save or a clear.
- The pane names what a sensitivity *means* (`lib/privacyOutcome`: masked,
  private, hidden), never the classifier's variant.
- Image zoom is a modifier chord, because the search field keeps focus and a
  bare `0` or `-` is a search character. Zoom resizes a scroll stage instead of
  using a CSS transform, so panning is plain scrolling.
- `open_url_external(entry_id, url)` re-reads the entry, checks that the URL is
  the stored one, requires `Public` and `http` / `https`, and only then hands
  it to the OS. On Windows it uses `ShellExecuteW`, which avoids `cmd.exe`
  argument parsing. The dialog in front of it shows the ASCII form when the
  host is an internationalized name.

### Actions and results

- Actions that do not fit the entry's kind are not listed. One that fits but
  cannot run now is listed last, disabled, with the reason. AI actions are
  absent when AI is off or the host has no backend, read from settings already
  loaded, so rows do not vanish under the pointer.
- *Paste* and *Copy* on a result go through the clipboard lease
  (`ClipboardLease::publish_text`), not `navigator.clipboard`. The write is
  then tracked as Nagori's own and does not become a history row; *Save as new
  entry* is the one way to keep a result. The Wayland adapter does not track
  its own writes, so there the copy is recorded.
- *Update item* replaces the stored body. The new body is classified like a new
  entry, and thumbnails, the search document and the embedding are rebuilt or
  dropped with it (`SqliteStore::replace_content`).
- `{{field}}` placeholders are read only by *Fill in fields…*, so braces in
  ordinary code are never interpreted. Values are inserted literally in a
  single pass: they are not expanded again, evaluated, or looked up anywhere.
- Run and attempt tokens keep a late completion from changing a newer result.

### Confirmations

*Clear history* has one dialog for the palette chord and the tray item, which
shows the palette and emits `nagori://clear_history_requested`. It has no
setting to skip it. It guards against a mistyped chord, not against a
compromised webview: the palette already holds `delete_entries`, which reaches
the same rows. Focus starts on *Cancel*, and an auto-repeated Enter is never
taken as a decision. The macOS webview shows no JavaScript dialogs, so
`window.confirm` is not an option.

## Quick Look (macOS)

⌘Y runs `preview_entry`, which writes a `Public` entry to `<temp
dir>/nagori-preview/<entry_id>.<content tag>.<ext>` with private permissions and
starts `qlmanage -p`. It lives in the desktop process because the daemon has no AppKit
event loop, and uses `qlmanage` instead of an in-process `QLPreviewPanel` to
avoid the ObjC data-source protocol. Other platforms report `preview_quick_look
= Unsupported` and the shortcut does nothing.

The files are plaintext, so one may stay only while its entry is live, still
`Public` and still has the same content, which is what the tag in the name is
for. Launch wipes the directory, a delete or an edit in the app removes the
entry's file, and *Clear history* and clear on quit purge the directory. Other
changes do not pass through those commands: a delete over IPC, the retention
sweep, an image masked for its recognized text, a new copy that is classified
stricter. The desktop compares the directory with the store after each of them
(`prune_outdated_preview_temp_files`), and `preview_entry` checks again once its
file is written. All of this is best effort: a file that cannot be removed is
logged and left for the next pass or launch. A panel that is already open keeps
showing what it loaded.

## Settings and permissions windows

On macOS both windows join the active Space when they are ordered front
(`MoveToActiveSpace`, never `CanJoinAllSpaces`), so opening one never switches
Space, and they open on the display they were opened from.

The Settings window exists only while it is used
(`src-tauri/src/commands/settings_window.rs`), because a hidden webview keeps
its process and its drawing buffers: about 50 MB on macOS, for a window most
sessions never open. Creating it takes about 0.1 s.

- A closed window is hidden at once and destroyed a minute later. Destroying a
  webview runs no page teardown, so the delay is what lets a debounced save or
  its retry finish.
- It is not destroyed while an update installs, since it shows the progress and
  the outcome.
- A new window takes its page from the URL, because nothing listens for
  `nagori://navigate` yet; an open one gets the event.
- Only async code may create it: on Windows a synchronous command or a menu
  handler would deadlock.

The permissions window grants auto-paste in one step
(`src-tauri/src/permission_assist/`, native parts in
`nagori-platform-macos::permission_assist`). It is macOS only.

- All state is in Rust. The window keeps watching while System Settings is in
  front, where a webview poller would pause. The page renders snapshots from a
  `tauri::ipc::Channel` and has no event permission, and every command it sends
  carries the session `generation`.
- The assist opens System Settings, polls the grant for at most 60 s, and docks
  the window beside System Settings from window-list bounds alone, so it needs
  no Screen Recording permission. It stops following once the user moves the
  window.
- The grant is judged by polling, never by the drop of the icon.
- The steps follow the snapshot's `grantFlow`, decided in the platform layer;
  the page never checks OS versions. A step is ticked only from what can be
  seen without another permission. Under a grant per app the last step is never
  ticked, because macOS does not tell *Always* from *Ask First* (see [macOS
  27.3 grants](./platform.md#macos-273-grants)).
- On first launch it opens as a welcome only if auto-paste is on, onboarding
  was not completed, and a check confirmed that the grant is missing. A check
  that timed out counts as "could not tell".

`lib/permissions.ts` turns the permission status, the onboarding markers and
the platform into the five states the palette chip and Settings share.

## Settings across windows

Every settings change reaches the rest of the app through one
`tokio::sync::watch` channel. The tray, hotkeys and auto-launch reconcile
against it, and the webviews receive it as `nagori://settings_changed`.

**Live propagation.** Each webview has its own module stores, so a change made
in Settings reaches the palette only through that broadcast. `App.svelte`
applies theme and locale from the payload and adopts the rest into
`settingsState`. A generation counter makes a slow `refreshSettings` discard
its own result if a broadcast arrived meanwhile.

**Theme.** `Appearance::System` starts from `prefers-color-scheme` and then
follows Tauri's `Window.theme()` and `onThemeChanged`. WebView2 samples the
media query only when the webview is created, so the query alone goes stale on
Windows.

**Optimistic concurrency on settings writes.** The `settings` row carries a
`revision` that every write bumps. Single-field changes (`set_capture_enabled`,
onboarding markers) use `mutate_settings`, a read-modify-write under
`settings_write_lock`. The Settings window writes the whole blob, which could
undo a pause made from the tray in between, so `update_settings` carries the
revision it last saw and `save_settings_checked` rejects a stale one with
`settings_conflict`. The window's autosave retries after the next broadcast.

## Shell integration

Wired in `apps/desktop/src-tauri/src/lib.rs`.

### Tray and activation policy

The tray and the palette shortcut are the only ways back into the app, since
there is no Dock or taskbar entry. The tray therefore stays visible, whatever
`show_in_menu_bar` says, while the palette shortcut is not bound
(`tray_should_be_visible`).

On macOS the app switches to `ActivationPolicy::Accessory` after the tray was
installed. The Dock icon is controlled per process, so without it the icon
would flicker each time the palette shows. The switch waits for the tray
because an app with neither would be reachable only through a hotkey that may
have failed to register.

`WindowEvent::CloseRequested` hides the palette instead of closing it, so ⌘W or
Alt+F4 does not stop capture.

### Global hotkeys and auto-launch

`secondary_hotkeys` accepts only actions that destroy nothing (`RepasteLast`),
because a global shortcut fires with no palette open and nothing to confirm. A
shortcut that cannot be registered emits `nagori://hotkey_register_failed`.
Auto-launch uses a `LaunchAgent` on macOS, the `Run` registry key on Windows
and `~/.config/autostart` on Linux.

### Clear on quit

`nagori_daemon::clear_on_quit` is shared by the desktop, the daemon and the
CLI, so each host that owns the store gives the same guarantee. Pinned entries
are kept.

- **Quit.** `clear_history_on_quit` writes `<db>.clear-on-quit.pending` before
  the delete and removes it when the purge is complete. The marker is a file
  beside the resolved database path and not a row, so it survives when the
  database is what timed the purge out. The desktop waits at most 1 s, so a
  stuck database cannot freeze quitting. The daemon waits for the purge while
  it still holds its instance lock, so an abandoned purge can never delete what
  a new owner recorded. If the setting cannot be read, the history is kept.
- **Open.** `finish_pending_clear_on_quit` finishes a purge whose marker
  survived, under the instance lock and before any history is served or
  captured. It fails closed.

### Notifications

A failed auto-paste emits `nagori://paste_failed` to the palette with a
classified reason (`nagori_core::PasteFailureReason`). Adapters raise
`AppError::Paste { reason, message }` so the reason survives the conversion to
`CommandError`. The palette has usually hidden by then, so it raises an OS
notification when it has no focus, and keeps a notice in the status bar until
the next successful paste. The wording separates *Copied, but not pasted* from
*Nothing was pasted*: after `clipboardChanged` the user must not be told to
press ⌘V.

### Startup fallback window

If `AppState::try_new()` fails (no Wayland data-control protocol, no access to
the data directory, a damaged database), `setup()` shows a small static window
with the same annotated error the CLI prints. The text is HTML-escaped, since
it can contain a database path. No runtime is managed in this branch and no
background task starts; closing the window exits.

### Updater

`tauri-plugin-updater` is registered on every OS.
`AppSettings.auto_update_check` gates the startup probe
(`spawn_startup_update_probe`) and is the only setting that lets Nagori use the
network in the background. The *Check for updates now* button ignores it on
purpose.

- **Nothing is installed without a click.** `install_update` checks again,
  refuses when the offered version is no longer the one the user confirmed,
  verifies the minisign signature and restarts through `request_restart`, so
  the normal quit cleanup runs first. On Windows the installer ends the
  process, so the cleanup hangs on `on_before_exit`.
- **Handing over the instance lock.** Tauri starts the new process before the
  old one exits, and the old one holds the single-instance lock until then. A
  restart writes `nagori.restart-pending` beside the lock, and a launch that
  finds a fresh marker waits up to 10 s instead of reporting "already running"
  (`state::restart_handoff`).
- **Quitting during a swap.** A quit requested while the bundle is being
  replaced is carried out when the swap returns, since cutting it short could
  leave half an `AppImage`.
- **In place or by hand.** `in_place_update_supported()` asks
  `tauri::utils::platform::bundle_type()`, the signal the plugin itself uses.
  `deb` installs get a download link.
- **Permissions after an update.** The macOS bundle is ad-hoc signed, so its
  designated requirement is the binary's cdhash. Every update looks like a new
  app to TCC and the grant may have to be given again.
- **Intel Macs.** Intel is not a release target. An old Intel install gets
  `TargetsNotFound` from `check()` instead of a bundle it cannot run.

**Release side** (`release.yaml`). The bundles are built in parallel and
`latest.json` is assembled once by a downstream job, because `tauri-action`
updates that shared asset with an unlocked read-modify-write. The endpoint is
GitHub's `releases/latest/download/latest.json`, so no manifest is edited per
release. The public signing key is committed in `tauri.conf.json`, and the
release fails if it is empty; the private half is in the
`TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` secrets.
The bundles are not signed for macOS Gatekeeper or Windows SmartScreen; the
minisign signature covers updates only.

A tag is released only if its commit is on `main` and CI and the three E2E
workflows passed on that exact commit (`scripts/check-release-commit.sh`). The
first is checked before anything is built. It catches a misplaced tag, not a
hostile one, since the workflow itself comes from the tagged commit. The second
holds back only the publish step, so a failed check leaves a draft that can be
resumed. A tag that is already published is refused, because a re-run would
replace its files in place. Each bundle gets a build provenance attestation in
the job that built it, and publishing verifies every uploaded bundle against
it. Provenance says where a file came from; it does not replace code signing,
and neither Gatekeeper nor SmartScreen looks at it.
