# Tauri command surface

Every `#[tauri::command]` the desktop shell registers, classified by effect.
This is the audit companion to the per-window ACL described in
[`architecture/security.md`](./architecture/security.md#security-notes):
`build.rs` declares the manifest (deny-by-default), `generate_handler!` in
`apps/desktop/src-tauri/src/lib.rs` registers the handlers, and
`capabilities/palette.json` / `capabilities/settings.json` /
`capabilities/permissions.json` grant a subset per window.

The command **set** and the per-window split are guarded mechanically:
`apps/desktop/src-tauri/tests/command_surface.rs` asserts that the manifest and
`generate_handler!` list the same commands, that every granted permission (in
any `capabilities/*.json`) maps to a real command, and that the palette and
settings windows share only the audited read-only commands — so adding or moving
a command without updating that test fails CI. The same test checks that the
tables below list every command once, with the windows that can call it. The
effect **classification** and the notes are maintained by hand; keep them in sync
when you touch the command surface.

## Window exposure

- **palette** — the `main` palette webview (`capabilities/palette.json`).
- **settings** — the `settings` webview (`capabilities/settings.json`).
- **permissions** — the `permissions` webview that walks the user through the
  Accessibility grant (`capabilities/permissions.json`). It gets no core
  plugin permission except window dragging — in particular no event listen,
  so app-wide broadcasts cannot reach it; its state arrives on the channel
  `watch_permission_assist` takes. Every state-changing command carries the
  session `generation` and is ignored when it is stale.
- **internal** — in the manifest but granted to no webview: invoked only from
  Rust (hotkeys, tray, IPC, the embedded daemon) and shipped with no
  `commands.ts` binding, so the JS invoke surface matches the granted set.

## Read-only

Queries and on-device computation. No stored data is created, mutated, or
deleted; nothing leaves the machine.

| Command | Window | Notes |
| --- | --- | --- |
| `search_clipboard` | palette | Ranked search over history. |
| `cancel_search` | palette | Aborts the palette search with the given request id once a newer one queues behind it. |
| `search_rest` | palette | Orders the rest of a search and returns the page after the rows already listed. |
| `search_next` | palette | The page a cursor points at, while that search is still the current one. |
| `refresh_search_rows` | palette | Listed rows as they are now; entries that are gone or filtered out are left out. |
| `list_source_apps` | palette | Distinct source apps of the live, non-blocked history, most recently seen first (feeds the source-app filter). |
| `list_recent_entries` | internal | Recency list (CLI / headless). |
| `list_pinned_entries` | internal | Pinned list (CLI / headless). |
| `get_entry` | internal | Fetch one entry (CLI / headless). |
| `list_paste_options` | palette | MIME types for the paste-as picker. |
| `get_entry_preview` | palette | Bounded preview with query highlights. |
| `get_entry_preview_full` | palette | Expanded preview, `Public` entries only. |
| `get_settings` | palette + settings | Settings snapshot with a revision token. |
| `password_manager_preset` | settings | Canonical password-manager block-list. |
| `data_dir_sync_warning` | settings | Warns if the data directory is inside a cloud-sync folder. |
| `get_permissions` | palette + settings | OS permission status. |
| `get_capabilities` | palette + settings | Per-OS capability matrix. |
| `last_hotkey_failure` | palette + settings | Cached hotkey-registration failure. |
| `palette_shortcut_bound` | settings | Whether the palette shortcut is bound now, which decides whether the tray icon may be hidden. |
| `get_ai_availability` | palette + settings | Which AI actions can run right now, and why not. |
| `get_semantic_index_status` | settings | Semantic index build progress. |
| `cli_install_status` | settings | Whether the CLI is linked onto `PATH`. |
| `get_entry_label` | palette | An entry's user-given name and aliases, for the name editor. |
| `get_editable_entry_text` | palette | Full body of a `Public` / `Unknown` text entry for the inspector's editor, with its content hash; refused for masked and non-text entries. |
| `run_quick_action` | palette | Deterministic text transform; returns text, persists nothing. |
| `start_ai_action` | palette | Streams on-device model output on the caller's own IPC channel, so no other window receives it; persists nothing (`save_ai_result` promotes it). |
| `cancel_ai_action` | palette | Cancels an in-flight streaming run. |
| `current_palette_session` | palette | The number of the palette showing on screen, used to tie pastes and placement requests to that showing. |
| `palette_placed_at_pointer` | palette | Whether a showing was placed with the pointer over its rows. |

## Write

Mutates local state — the clipboard, history rows, pins, or settings.

| Command | Window | Notes |
| --- | --- | --- |
| `copy_entry` | internal | Write an entry to the system clipboard; bump use-count. |
| `copy_entry_from_palette` | palette | Copy, hide the palette, restore source focus. Like every command here that copies one entry, it comes with the content hash of its row, if the row has one, and is refused (`entries_changed`) once the entry holds another body. |
| `copy_entry_in_palette` | palette | Copy and leave the palette open (the preview's copy button). |
| `preview_entries_combined` | palette | What `copy_entries_combined` would produce, read-only: the first 4,000 characters of the join, refused where the copy would be and redacted wherever it is sensitive (also under `StoreFull`, whose copy keeps the raw text), with no audit row written, how many entries it takes and whether it would exceed the size limits. Same admission rules; nothing is stored or published. |
| `paste_entries_combined` | palette | Join selected text like `copy_entries_combined` (same rules, same new history entry), then hide the palette, restore source focus and paste it. |
| `copy_entries_combined` | palette | Join selected text in the given order with the chosen separator (new line, blank line or space) and copy it. Each entry comes with the content hash of its row; one that is gone, masked or edited since refuses the whole join. **Also inserts a new history entry** for the joined text (surfaced in the palette's multi-select hint). Duplicate ids are collapsed, the selection is capped at 100 entries, and the join is refused once it would exceed the text-entry ceiling (768 KiB) or the transport ceiling the joined text would occupy once JSON-escaped — an over-limit selection touches neither the database nor the clipboard. |
| `add_entry` | internal | Insert a manually-supplied text entry. |
| `pin_entry` | palette | Toggle an entry's pin flag. |
| `recognize_image_text` | palette | Recognize the text in a `Public` / `Unknown` image entry on device (Vision on macOS). Answered from the stored recognition when there is one; while *Search text in images* is on, a fresh recognition is stored and indexed (and can raise the entry's sensitivity, see [privacy.md](privacy.md#text-in-images-macos)). |
| `set_entry_label` | palette | Name an entry (which also pins it) with optional aliases, or clear its name. |
| `update_entry_text` | palette | Replace a `Public` / `Unknown` text entry's body with an edited one, classified and policy-checked like a new entry; the old body's representations, index rows, thumbnail and embedding go with it. Comes with the content hash the edit started from and is refused (`entries_changed`) if the entry holds another body by now. |
| `set_capture_enabled` | palette | Persist the capture pause/resume toggle. |
| `update_settings` | settings | Persist settings (compare-and-swap on the revision token). |
| `save_ai_result` | palette | Promote a generated AI result to a new history entry. |
| `copy_text_from_palette` | palette | Copy a quick-action / AI result, or a selected part of one, as plain text **without** adding it to the history (the adapter's self-write tracking keeps the capture loop from recording it). |
| `rebuild_semantic_index` | settings | Signal the worker to re-embed the corpus. |

## Destructive

Deletes history data.

| Command | Window | Notes |
| --- | --- | --- |
| `delete_entry` | palette | Soft-delete one entry (`Secret` is hard-deleted; see [privacy.md](privacy.md)). |
| `delete_entries` | palette | Delete the selected entries in one transaction: all or none. Soft-delete like `delete_entry` (`Secret` hard-deleted at once; every row hard-deleted with *Delete entries permanently*); ids already gone are skipped, at most 1,000 ids per call. |
| `purge_deleted_entries` | settings | Hard-delete already soft-deleted rows now. |
| `clear_history` | palette | Hide every non-pinned entry now, reclaim in the background. Behind a confirmation dialog; the tray item routes to the same dialog. |

## External side effect

Crosses the app boundary — synthetic input into another app, the browser, an OS
prompt, the filesystem outside the database, or the network.

| Command | Window | Notes |
| --- | --- | --- |
| `paste_entry` | internal | Copy, then synthesize ⌘V into the foreground app. |
| `paste_entry_from_palette` | palette | Copy the default or chosen output format, hide the palette, restore source focus, and synthesize ⌘/Ctrl+V only when `auto_paste_enabled` is on. |
| `paste_text_from_palette` | palette | Paste a quick-action / AI result through the same hide → restore-focus → auto-paste path as `paste_entry_from_palette`, without storing it. |
| `notify_paste_failure` | palette | Raise an OS notification (never takes focus) for an auto-paste failure that landed while the palette was hidden; title and body are length-capped. |
| `paste_entry_representation_from_palette` | palette | Copy a chosen MIME type, hide the palette, restore source focus, and synthesize ⌘/Ctrl+V only when `auto_paste_enabled` is on. |
| `repaste_last` | internal | Re-synthesize the most recent paste. |
| `open_url_external` | palette | Open a `Public` URL entry in the default browser (scheme allowlist + sensitivity gate). |
| `preview_entry` | palette | Open OS-native Quick Look (macOS only, `Public` only); writes a temp preview file. |
| `begin_permission_assist` | permissions | Check the grant without prompting; if missing (or limited to chosen apps, to change them), open System Settings on the grant's list (Accessibility before macOS 27.3, System & App Protection Override from 27.3), dock beside it and, before 27.3, offer the app icon as a drag source until the grant lands (60 s watch). |
| `recheck_permission` | permissions | One non-interactive check; resumes the watch after it timed out. |
| `install_cli` | settings | Symlink the bundled CLI under `~/.local/bin` (Unix). |
| `check_for_updates` | settings | Probe the update endpoint (network GET). |
| `install_update` | settings | Download the update, verify its signature, replace the app and restart (network). Runs only on a click. |
| `open_release_page` | settings | Open the GitHub release page of a version in the default browser. The renderer sends only the version; the URL is built in Rust. |

## Window / lifecycle

Shows, hides, or focuses a window. No data effect.

| Command | Window | Notes |
| --- | --- | --- |
| `open_palette` | internal | Snapshot the frontmost app, show/focus the palette. A palette kept open is only focused again, its paste target re-read. |
| `close_palette` | palette | Hide the palette, clear the frontmost snapshot. |
| `fit_palette_height` | palette | Size the palette to the height its content asks for at the configured number of visible rows, clamped to the monitor's work area, and re-centre it. |
| `fit_palette_width` | palette | Set the palette width and the clear space around it (compact layout); re-centre it or keep its left edge. |
| `palette_room` | palette | Distances from the palette to the edges of the screen's work area, for placing a preview beside it. |
| `set_palette_regions` | palette | The areas the palette painted in its window; clicks elsewhere in the window go to what is behind it (compact layout). |
| `align_palette_to_pointer` | palette | Shift a showing placed at the pointer so that the pointer is over the measured row, within the work area. Ignored for an earlier showing. |
| `drag_palette` | palette | Start dragging the current showing with the mouse. |
| `toggle_palette` | internal | Toggle palette visibility (hotkey / tray). A palette kept open and not focused is focused instead of hidden. |
| `set_palette_kept_open` | palette | Keep the current showing open after pastes and copies, following the app the user works in as the paste target; or release it. Never carried to the next showing. |
| `hide_palette` | palette | Hide the palette, clear the frontmost snapshot. |
| `open_settings` | palette | Show the settings window on a route. |
| `close_settings` | internal | Hide the settings window. |
| `open_permissions_window` | palette, settings | Show the permissions window (created on first use; macOS only, a no-op elsewhere). From settings, `start` begins the assisted grant at once; from the palette `start` is ignored, so it only shows the window. |
| `watch_permission_assist` | permissions | Return the current snapshot and send later ones on the given channel. |
| `set_drag_source_rect` | permissions | Place (or remove) the native drag source over the app icon. |
| `fit_permissions_window` | permissions | Size the window to its content, keeping its top-left corner. |
| `close_permissions_window` | permissions | End the session (stop watching, docking, the drag source) and hide; closing the first-run welcome records `onboarding.completedAt`. |
| `open_shortcut_settings` | permissions | Open Settings on its Shortcuts page (fixed destination). |
