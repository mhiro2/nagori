# Platform adapters

The per-OS adapters, permissions, capabilities, and the copy-back and paste path.

`nagori-platform` exposes traits only:

| Trait | Purpose |
|-------|---------|
| `ClipboardReader` | `current_snapshot()`, `current_sequence()`, bounded sequence/snapshot variants for the capture loop |
| `ClipboardWriter` | Restore an entry to the OS clipboard. `write_entry` / `write_plain` / `write_text` cover the primary-only contract; `write_representations` lets Preserve copy-back re-offer the publishable subset of captured MIMEs (text/plain, text/html, application/rtf, image/png, image/tiff, image/jpeg, image/gif, image/webp, text/uri-list) on adapters whose `clipboard_multi_representation_write` capability is `Available` (macOS — `clearContents` + `writeObjects` over an `NSPasteboardItem` batch under the arboard mutex, with inline reps sharing one item and each file URL fanning out to its own item so a multi-file list keeps every path; Linux Wayland — single-offer `copy::copy_multi` over `wlr_data_control` / `ext_data_control`; Windows — `OpenClipboard` + `EmptyClipboard` + N × `SetClipboardData` against `CF_UNICODETEXT` / `CF_HTML` / `Rich Text Format` / `CF_DIBV5` (plus a registered `"PNG"` companion) / `CF_HDROP` under the arboard mutex), with a default impl that falls back to `write_entry` on any adapter that does not advertise the capability. A companion `write_representation_exact` publishes exactly one chosen representation for the desktop "paste as <format>" picker: it validates the rep against the same per-adapter publishable table and, unlike `write_representations`, errors (`Unsupported`) instead of falling back to the primary, so the user never silently gets a different format than they picked. Every write path that copies back a `Secret` or `Private` entry (`conceals_copy_back`) adds the platform's do-not-record marker next to the payload — `org.nspasteboard.ConcealedType` on macOS, `ExcludeClipboardContentFromMonitorProcessing` plus `CanIncludeInClipboardHistory` / `CanUploadToCloudClipboard` = `0` on Windows, `x-kde-passwordManagerHint` on Wayland — so other clipboard managers and the OS clipboard history skip it; the exact-write methods take the entry's `Sensitivity` for that, the others read it off the entry. The marker never trails the payload: macOS publishes payload and marker as one `NSPasteboardItem` in a single `writeObjects` (`NSPasteboard` has no cross-process lock, so a follow-up `setString` would leave an unmarked window), every concealed Windows write (text and images included, not just the multi-format ones) goes through Nagori's own open-clipboard transaction that sets the marker handles before the payload, rather than arboard's, which adds its opt-outs after the payload, and Wayland offers both in one `copy_multi`. |
| `HotkeyManager` | Register / unregister palette and AI hotkeys |
| `PasteController` | Trigger Cmd+V / Ctrl+V into the frontmost app |
| `PermissionChecker` | Query / request Accessibility, Input Monitoring, Clipboard, Notifications, AutoLaunch |
| `WindowBehavior` | Frontmost-app metadata (bundle id, name, executable path) |

Implementations:

- **macOS** (`nagori-platform-macos`) — fully wired. `NSPasteboard`
  polling, `CGEventPost` / `CGEventPostToPid` for paste, `AXIsProcessTrusted` for
  Accessibility, frontmost-app metadata via the running-application
  list, and `open(1)` shelling for the `x-apple.systempreferences:`
  deep link.
- **Windows** (`nagori-platform-windows`) — daemon adapters are wired
  on top of `windows-sys` 0.61. The capture loop reads
  `GetClipboardSequenceNumber` plus arboard text (with a `CF_HDROP`
  file-list pass for file copies); auto-paste synthesises Ctrl+V via
  `SendInput`; frontmost-app metadata is collected through
  `GetForegroundWindow` + `QueryFullProcessImageNameW`. Preserve
  copy-back goes through `write_representations`, which pre-scans
  the stored rep set and then opens the clipboard once, calls
  `EmptyClipboard`, and walks a pre-allocated `(format, HGLOBAL)`
  list publishing `CF_UNICODETEXT` (NUL-terminated UTF-16), `CF_HTML`
  (with the `Version`/`StartHTML`/`EndHTML`/`StartFragment`/
  `EndFragment` header offsets), `Rich Text Format` (registered name,
  raw RTF bytes), `CF_DIBV5` (124-byte `BITMAPV5HEADER`, `BI_BITFIELDS`,
  BGRA, bottom-up, sRGB) with a registered `"PNG"` companion for
  apps that prefer the original PNG, and `CF_HDROP` (`DROPFILES` +
  wide-char path buffer) under the same arboard mutex used for text /
  image writes; handles whose `SetClipboardData` succeed are owned by
  the OS, while the failing handle and any not-yet-transferred
  successors are `GlobalFree`d so a partial transaction never leaks.
  Global hotkey registration is intentionally delegated to the Tauri
  shell's `global-shortcut` plugin (same MVP arrangement as macOS), so
  the daemon-side `HotkeyManager` reports `Unsupported`. Windows has
  no TCC-style user permissions for clipboard / synthetic input, so
  the `PermissionChecker` reports `Granted` for those kinds and
  `Unsupported` for `InputMonitoring`, `Notifications`, and
  `AutoLaunch` (managed elsewhere).
- **Linux** (`nagori-platform-linux`) — Wayland-only and reported as
  `SupportTier::Experimental`: the adapter cannot start on X11 or GNOME
  Wayland, pure Wayland has no in-app global hotkey, and synthetic paste
  is off by default (`LinuxAutoPaste::Disabled`) because the compositor
  cannot confirm which surface receives the keystroke — the session opts
  in with `NAGORI_LINUX_AUTO_PASTE=1`, and the capability report follows
  the same switch so the UI never advertises a paste the controller
  refuses. Wired for the
  daemon (`nagori daemon run` and `nagori-cli` in-process mode). The
  clipboard adapter speaks the `wlr_data_control` / `ext_data_control`
  protocols directly (reads) and through `wl-clipboard-rs` (writes);
  arboard is deliberately not used because its Linux backend silently
  falls back to X11 when the Wayland feature is missing or
  initialisation fails. Construction starts a selection watcher: one
  persistent Wayland connection, dispatched on its own thread, that
  binds the data-control manager (ext preferred) and the first seat and
  follows the device's `selection` events. It refuses to start if
  neither protocol is exposed or no Wayland connection is reachable;
  `WAYLAND_DISPLAY` is the supported signalling channel because
  `wayland-client` consumes the inherited `WAYLAND_SOCKET` fd on first
  connect (the watcher would take it from the writes, which open their
  own connections). There is no X11 code path inside this crate. Each
  `selection` event carries a fresh offer object whose MIME types were
  announced just before it, and the watcher numbers them with a
  monotonic generation — the adapter's `ClipboardSequence::Native`.
  `current_sequence()` returns that generation without asking the
  clipboard owner for anything, so an unchanged clipboard costs no
  transfer per poll, a `wl-copy --paste-once` offer is not spent on
  change detection, owners that encode on demand (GIMP, Krita) are not
  woken every tick, and re-copying identical bytes still reads as a
  change. The capture path reads the representations it cares about
  (image PNG/JPEG/GIF/WebP/TIFF in that priority order — mirroring the
  `nagori-core` factory allowlist — `text/uri-list` file lists, and a
  plain-text MIME: `text/plain;charset=utf-8`, `UTF8_STRING`,
  `text/plain`, the X11 `STRING` / `TEXT` atoms, else another
  `text/plain` spelling, never markup such as `text/html`) by calling
  `receive` on the offer the generation names, so one pass can never
  stitch two clips. If the generation moves on while the pass is
  reading, the replaced owner may have stopped writing early, so the
  result is discarded and the read retried against the new offer
  (bounded by `SNAPSHOT_CAPTURE_MAX_RETRIES`, and no retry starts once
  3 s have elapsed; after that the pass reports an empty clip and the next tick reads the
  newer generation). If the watcher's connection drops (compositor
  restart), reads error until a replacement watcher connects (at most
  one attempt per 5 s); the replacement continues the generation count
  so the clip on the clipboard at reconnect reads as a change. Each
  representation is gated against its kind budget while streaming and
  the pipe is closed as soon as one crosses it; a per-MIME 3 s read
  deadline bounds an owner that stops writing, and both surface as
  `Oversized` anchored to that generation. Copy-back routes through `write_entry`, which
  publishes the matching MIME via `copy::MimeType::Specific` (selected
  with `image::guess_format` so the offer label matches the bytes) for
  image rows, serialises `text/uri-list` payloads from
  `ClipboardData::FilePaths` via `url::Url::from_file_path` (RFC 2483 —
  CRLF-separated `file://` URIs, absolute paths only), and falls back
  to the text rep otherwise. Preserve copy-back goes through
  `write_representations`, which pre-scans the stored rep set and then
  hands a single `copy::copy_multi` batch (text/plain, text/html,
  application/rtf, image/png|jpeg|gif|webp|tiff, text/uri-list) to the
  compositor so a paste target receives every advertised MIME alongside
  the plain-text fallback in one offer. The source app participates in
  every body transfer per the data-control protocol, so one capture of a
  clip is one request per captured MIME; the capture interval
  (`AppSettings::poll_interval_ms`) only paces how soon a new
  generation is noticed. Auto-paste shells out
  to `wtype -M ctrl v -m ctrl`, which drives `zwp_virtual_keyboard_v1`;
  if the binary is missing or the compositor refuses the protocol the
  controller returns an error — the same shape as macOS when
  Accessibility is revoked. The clipboard write in `paste_entry` runs
  *before* the keystroke synthesis, so the entry is on the system
  clipboard regardless of the paste result and the user can complete
  the paste manually. `WindowBehavior::frontmost_app()` returns
  `Ok(None)` because Wayland has no portable frontmost-app query (the
  closest extensions — `zwlr_foreign_toplevel_management_v1`,
  `ext_foreign_toplevel_list_v1` — are compositor-specific). Hotkey
  registration on the daemon side is `Unsupported`. The Tauri desktop
  shell now wires the same `LinuxClipboard` + `LinuxPasteController` +
  `LinuxPermissionChecker` adapters through `AppState::build` and runs
  the in-process capture loop against them; a missing data-control
  protocol surfaces at startup as an `AppError::Platform` with an
  explicit Wayland/X11 hint instead of silently degrading to a no-op
  runtime. The Tauri plugin surface — tray (via the StatusNotifierItem /
  `libayatana-appindicator` shipped in the deb dependency list),
  autostart (`~/.config/autostart/<bundle>.desktop`), global-shortcut
  registration, and updater — is wired on every OS; the global-shortcut
  backend is X11-only upstream, so pure Wayland sessions surface
  `nagori://hotkey_register_failed` and the UI falls back to the in-app
  open button.
  `PermissionChecker`
  reports `Granted` / `Denied` for `Clipboard` (probing the same
  `wl-clipboard-rs` entry point the capture loop uses) and
  `Accessibility` (probing `wtype --help` on PATH), and `Unsupported`
  for `InputMonitoring`, `Notifications`, and `AutoLaunch`. GNOME
  Wayland does not currently expose either data-control protocol; the
  error message points users at Sway, KDE Plasma 5.27+, Hyprland, or
  river.

**Permission model.** The platform layer exposes:

```rust
enum PermissionKind { Accessibility, InputMonitoring, Clipboard,
                       Notifications, AutoLaunch }

enum PermissionState { Granted, Limited, Denied, NotDetermined, Unsupported }
enum PasteGrantFlow { None, AccessibilityList, ProtectionOverride }
```

**macOS 27.3 grants.** From macOS 27.3 the grant moved from *Privacy &
Security → Accessibility* to *System & App Protection Override*
(the same `Privacy_Accessibility` pane anchor), where the user adds the app
with "+" → *Choose App…* and then lets it control the apps they pick (each
*Always* or *Ask First*) or the whole Mac. `AXIsProcessTrusted()` there
answers `true` as soon as one app is allowed, so it no longer means "auto-paste
works everywhere". `nagori-platform-macos::paste_grant` is the one place that
tells the releases apart: it looks up `kAXTrustedCheckOptionTargetBundleIdentifier`
and `kAXTrustedCheckTargetAllApplications` at run time (the build also runs
on macOS 26), and their presence selects `PasteGrantFlow::ProtectionOverride`
over `AccessibilityList`. On that flow the checker reads the whole-Mac answer
beside `AXIsProcessTrusted()` and reports a grant per app as `Limited`
(`reason_code: accessibility_limited`) — which includes apps added but left
at *Ask First*, where no app is allowed yet: on 27.3 `AXIsProcessTrusted()`
and the per-app answer differ exactly there, while `CGPreflightPostEventAccess()`
stays false even for an app at *Always* that does receive the paste, so it is
not consulted, which counts as granted for
the first-grant marker, the tray item and the permissions window's assist;
asking the window to open the list again then only opens it, with no watch
or docking, since a change of apps does not change the answer.
The ⌘V synthesis then asks, just before its last frontmost check (which also
covers the app the grant was checked for), whether that app is allowed (`AXIsProcessTrustedWithOptions` with the target's
bundle id, never prompting); a target that is not allowed, set to *Ask First*,
or cannot be identified is refused with `PasteFailureReason::TargetNotAllowed`
before any key is sent, leaving the copy on the clipboard for a manual ⌘V.

The grant also decides where the keys are posted (`paste_grant::PasteRoute`).
With a grant for the whole Mac, and before 27.3, enigo posts ⌘V to the
system-wide event stream (`CGEventPost` at the HID tap). Under a grant limited
to chosen apps the window server drops every event posted there, even with an
allowed app in front (measured on 27.3; the unified log shows it as
`EventQuarantine: reject a post at the HID tap`), so ⌘V goes to the target's
process with `CGEventPostToPid`. The pid is read together with the bundle id in
the last frontmost check, so it is the process that was checked; without one
the paste is refused, never retried on the event stream. Neither call reports
delivery: a successful paste, in `PasteResult` and in the logs, means *posted*
(`paste_keystroke_posted route=…`), and nothing resends the keys, which would
paste twice wherever the first ones did arrive.

`PermissionChecker::check(&ctx)` returns the live state for every
kind. The context carries
`settings.onboarding.accessibilityPromptedAt` so the macOS adapter can
distinguish `NotDetermined` (we have never asked the OS to surface
the TCC dialog) from `Denied` (we have asked and `AXIsProcessTrusted`
still returns `false`). `PermissionStatus` also carries an optional
`reason_code` / `setup_route` / `docs_url` triplet that downstream
scripts and the desktop UI branch on without parsing the message string.
The capture loop and copy paths only need `Clipboard`. The auto-paste
path needs `Accessibility`; when it is missing, the desktop and CLI
both fall back to **copy-only** behaviour (palette `Enter` and
`nagori paste` write to the clipboard but skip the Cmd+V synthesis).
The palette's auto-paste chip, Settings' auto-paste row and `nagori
doctor` surface the missing permission so the user can fix it. On macOS
the ⌘V synthesis itself only checks the grant
(`AXIsProcessTrustedWithOptions(prompt:NO)`) and never raises the TCC
dialog, so a paste without the grant fails with the
`accessibilityMissing` reason and the palette's chip points at the
permissions window, which opens System Settings on the Accessibility
list rather than asking the OS for its dialog.

**Capability model.** Permissions answer "does this work right now";
capabilities answer "could this OS ever do it". The two are intentionally
separate surfaces:

```rust
struct PlatformCapabilities {
    platform: Platform, tier: SupportTier,
    capture_text: Capability, capture_image: Capability,
    capture_files: Capability, write_text: Capability,
    write_image: Capability,
    clipboard_multi_representation_write: Capability,
    auto_paste: Capability,
    global_hotkey: Capability, frontmost_app: Capability,
    permissions_ui: Capability, update_check: Capability,
    preview_quick_look: Capability, ai_actions: Capability,
    image_text_recognition: Capability,
}

enum Capability {
    Available,
    Unsupported { reason: String },
    RequiresPermission { permission: PermissionKind, message: String },
    RequiresExternalTool { tool: String, install_hint: Option<String> },
    Experimental { message: String },
}
```

`nagori_platform_native::capabilities()` aggregates per-OS reporters
(`nagori_platform_{macos,windows,linux}`) at build time and caches the
matrix on the `NagoriRuntime`. Two rows are reconciled rather than static:
`NagoriRuntimeBuilder` overwrites `ai_actions` from whether an `ai_engine`
is actually wired (`Available` if so, else `Unsupported`), and
`image_text_recognition` the same way from whether a `TextRecognizer` is
wired (Vision on macOS, through `nagori-platform-native`). That keeps the
matrix honest about a host's *real* AI backend — it is the single switch,
so a host that gains one (today macOS; a future cross-OS provider) lights
the desktop's AI surfaces up with no second edit, and a host with none
never advertises a backend it lacks. Live model readiness (Apple
Intelligence downloaded, etc.) stays on the separate `AiAvailabilityReport`
channel. The result is exposed on three surfaces:

- `runtime.capabilities()` — in-process access for the daemon and the
  Tauri shell.
- IPC `IpcRequest::Capabilities` → `IpcResponse::Capabilities(Box<…>)`
  — a control request that bypasses the `cli_ipc_enabled` gate so
  external diagnostics work even when scripted access is off.
- CLI `nagori capabilities` — in the default local path (no `--ipc` /
  `--auto-ipc`) the command short-circuits before the local DB open,
  so the probe still answers on machines with a misconfigured SQLite
  path. Honours `--json` / `--jsonl`.

The desktop shell additionally exposes the matrix as a `get_capabilities`
Tauri command, rendered read-only under Settings → Advanced. Wayland
`frontmost_app`, Windows `update_check`, and Linux Wayland `auto_paste`
(unsupported until `NAGORI_LINUX_AUTO_PASTE=1`, then gated on `wtype`) are the canonical examples of where capability state
diverges from permission state — the UI can render an actionable hint
("install `wtype`", "switch to a wlroots compositor") instead of a
generic "feature unavailable" toast.

**Preserve copy-back hydration.** `ClipboardWriter::write_representations`
takes the stored representation set for the entry being re-copied and
replays the reps whose MIME has a known platform mapping in one
clipboard transaction. The macOS adapter
(`clipboard_multi_representation_write = Available`) publishes the
intersection of {`text/plain`, `text/html`, `application/rtf`,
`image/png`, `image/tiff`, `image/jpeg`, `image/gif`, `image/webp`,
`text/uri-list`} with the stored set. The reps are assembled into
`NSPasteboardItem`s off-pasteboard and then published in one
`clearContents` + `writeObjects` transaction: the inline reps (text /
HTML / RTF / image) share a single item — one value per type, set via
`setString:forType:` / `setData:forType:`, with JPEG/GIF/WebP declared
via dynamic UTIs (`public.jpeg` / `com.compuserve.gif` /
`org.webmproject.webp`) — while a `text/uri-list` rep fans out to one
item per file URL, the Apple-documented way to put multiple files on
the pasteboard. A multi-file copy-back therefore keeps every path
(Finder pastes all of them) instead of collapsing to the last URL the
way the earlier per-rep `setString_forType` loop on the implicit item
did. The `write_entry` FileList branch uses the same per-file
`NSPasteboardItem` batch (an empty path list is refused rather than
blanking the clipboard), so a primary-only copy-back of a file list
republishes as file URLs instead of pasting the paths as plain text.
Because the batch is built before `clearContents`, a rep set every item
of which AppKit rejects leaves the clipboard untouched. The Windows adapter
(`clipboard_multi_representation_write = Available`) builds every
`HGLOBAL` first — `CF_UNICODETEXT` for `text/plain`, `CF_HTML` (with
the documented `Version` / `StartHTML` / `EndHTML` / `StartFragment` /
`EndFragment` header) for `text/html`, the registered `Rich Text
Format` for `application/rtf`, `CF_DIBV5` (124-byte `BITMAPV5HEADER`
+ BGRA bottom-up pixels + sRGB colour space) for `image/png` (with a
registered `"PNG"` companion so apps that prefer the original byte
stream still get it) and for `image/jpeg` / `image/gif` / `image/webp`
/ `image/tiff` (decoded once via the `image` crate), and `CF_HDROP`
for `text/uri-list` — then opens the clipboard, calls `EmptyClipboard`,
and walks the handle list. Successful `SetClipboardData` calls transfer
ownership to the OS; on a mid-sequence failure the remaining
not-yet-transferred handles are `GlobalFree`d so a partial transaction
never leaks. The Linux Wayland adapter
(`clipboard_multi_representation_write = Available`) issues a single
`copy::copy_multi` over `wlr_data_control` / `ext_data_control` with
the same `MimeSource` set, so a Wayland paste target that prefers
`text/html` still sees it alongside the `text/plain` fallback. To
avoid clearing the clipboard for nothing, every adapter pre-scans the
rep set before touching the OS: when every entry falls outside the
publishable table the call falls back to `write_entry` *before* the
clear, so the existing primary-only path either restores the entry or
surfaces the same `AppError::Unsupported` it would have raised on a
direct `write_entry` call. Either way the previous clipboard contents
survive instead of being wiped out for a publish attempt that was
going to error anyway. Adapters whose capability is `Unsupported`
(`MemoryClipboard` in the daemon's in-process tests, plus the
fallback path used when no host adapter could be built) inherit the
default impl that delegates back to `write_entry`, so Preserve still
publishes the primary content there — just without the rich-MIME set.
The daemon-side wiring lives in `NagoriRuntime::copy_entry_with_format`:
the Preserve branch reads the persisted rows via
`EntryRepository::list_representations` and only falls back to
`write_entry` when the entry has no stored set (older history or
`add_text`-style synthesised rows). PlainText copy-back keeps its
existing `write_plain` path so plain-text-only targets always get the
plain fallback the capture pipeline normalised on insert.

**Paste as <format>.** A copied item that carries several representations
(a file that also offers a rendered image and a text label, say) can be
re-pasted as just one of them. `NagoriRuntime::list_paste_options` reads
the stored set and returns the distinct pasteable MIMEs (deduped, in
canonical role/ordinal order) via the shared `model::paste_option` helper,
and the desktop surfaces them from the alternate-format chord
(`Cmd/Ctrl+Shift+Enter`) as a small picker, shown only when there is a real
choice (≥2 distinct formats). With a single format the chord leaves a status
note ("no other format to choose") and a failed listing leaves a different one;
neither pastes in another format, so the palette and the clipboard stay as they
were and a single-format entry (an image, say) is never pasted as plain text.
The result-row right-click menu (`EntryContextMenu.svelte`) exposes the same
picker through its *Paste as…* row, gated the same way (the row appears only
for ≥2 formats, via `offersPasteFormatChoice`, and the backend listing stays
the authority). With auto-paste off the menu row, the picker title and the
shortcut setting read *Copy as…*, and the picker's key guide says Enter
copies. The picker shows the entry it acts on under its title (the row's own
preview text, or an image's dimensions) and gives each row a glyph, a format
badge where the label alone is ambiguous (HTML / RTF, PNG / JPEG) and a short
description of what lands in the target app (every original format, the files
themselves, the picture, text only, or formatted text), exposed through
`aria-describedby` so the accessible name stays the short label. Only the row
list scrolls, so the title and the ↑↓ / ↵ / Esc key guide stay in view in a
short window. It owns the keyboard while open: focus starts on the first row
and paints it like the palette's selected result, arrows and Tab /
Shift+Tab cycle the rows without leaving the picker, and closing it without a
choice returns focus to where it was. Choosing one runs `copy_entry_representation`,
which re-reads the representation set (so a concurrent eviction can't make
the picker's snapshot stale), resolves the MIME to its single canonical row,
and publishes it through `write_representation_exact`. Default output,
picker rows, and the alternate-format fallback all honour
`auto_paste_enabled`: they copy, hide the palette, and restore source focus,
then synthesise ⌘/Ctrl+V only when the setting is enabled. With auto-paste
disabled, the menu and picker describe copying instead, and the user pastes
manually. A synthesis failure surfaces the usual "copy succeeded — paste
manually" diagnostic. Sensitivity is unchanged from Preserve — `Blocked` is
refused and the chosen rep is a subset of what Preserve already offers — and
the wire contract stays desktop-local (the IPC/CLI search result keeps its flat
`preview`).

**Publish-then-paste atomicity.** Putting an entry on the clipboard and
synthesising ⌘/Ctrl+V are two side effects on shared OS state, and the
front-ends deliberately split them — the palette hides its window, restores the
source app's focus, and waits `paste_delay_ms` in between. Several requests can
be in flight at once (the IPC server handles connections concurrently, a hotkey
press can land mid-request), so interleaved the pair pastes the wrong content:
request A publishes, request B publishes over it, A synthesises the keystroke,
and B's clip — possibly a secret — lands in A's target app. The daemon makes
the pair one serialised operation:

- `NagoriRuntime::clipboard_lease()` hands out a process-wide
  `ClipboardLease`. Every clipboard write in the runtime goes through it
  (`copy_entry*`, `copy_entries_combined`, `paste_entry`), so no second publish
  can interleave between a publish and its paste. A front-end that splits the
  two steps — `paste_entry` / `run_palette_paste` in the Tauri layer — holds
  **one** lease across the hide, the focus restore, and the delay.
- The lease guards the clipboard, not the target window, so the Tauri layer
  passes the restore target captured at palette open through
  `ClipboardLease::paste_frontmost_into` to
  `PasteController::paste_frontmost_into`. The macOS and Windows adapters
  compare it with the foreground inside the blocking synthesis call itself —
  the frontmost bundle id on macOS (after enigo is ready), the foreground
  HWND + owning PID on Windows — right before the key events are posted, so
  no await or blocking-pool hop sits between the check and the keystroke.
  If the user or another app moved focus during the delay, the paste stops
  with a `PreviousAppLost` failure and the copy is kept, rather than typing
  the clipboard into whatever took focus. Linux Wayland records no restore
  target and relies on the compositor's own focus handoff.
- The restore target belongs to one *showing* of the palette, not to the
  app. `AppState::begin_palette_session` captures it and starts a new
  generation whenever the palette opens; every dismissal (Escape, blur, the
  close action, hiding for Settings) calls `end_palette_session`. A palette
  paste or copy takes a `PaletteTicket` when it starts and acts only while
  that showing is still open: it is dropped with `cancelled` when the showing
  ended before the clipboard write (settings load, lease wait, reading and
  preparing the entry — the last checked through
  `ClipboardLease::require_before_publish` right before the write), it
  neither hides, re-focuses nor pastes when the showing ended during the write
  itself (the copy has landed; a reopened palette is a different showing),
  and it skips the keystroke with
  `PreviousAppLost` when the palette was shown again after the hide — the
  reopened palette would take the keys, which Linux cannot otherwise detect.
  That last check is passed to `ClipboardLease::paste_frontmost_into_checked`,
  which runs it after the clipboard probe as the final step before the adapter
  call. The paste ends the showing itself and takes the target *before*
  hiding, so its own hide cannot clear the target first. On macOS and Windows
  a showing without a target, or with one missing the identity the adapter
  re-checks (bundle id / window handle), means the capture failed, and
  auto-paste is skipped rather than typing into whatever is in front. The
  palette webview keeps a matching generation (`stores/paletteSession`) so an action still
  settling its search when the user dismisses the palette never sends the
  command at all.
- A showing can be *kept open* (`set_palette_kept_open`): its pastes and
  copies neither hide the palette nor end the showing, and the target follows
  the app the user activates instead of staying the one captured at open —
  `NSWorkspace` activation notifications on macOS, an `EVENT_SYSTEM_FOREGROUND`
  WinEvent hook on Windows, both observed for the life of the process and fed
  to `AppState::note_app_activated`. Nagori's own process is told apart by
  pid and never becomes the target (a palette opened over Settings has none
  until the user moves to another app). The kept paths fail closed, keeping
  the copy and reporting `PreviousAppLost`: while the feed is not reporting
  (never started, or its hook thread ended), after an activation the feed
  could not identify, and when the target changed (or the showing was closed
  or released) between the request and the keystroke — checked after the copy
  and again as the lease's last precheck — and always on Linux, which has no
  target. The palette stays in front, so
  re-focusing the target is the only thing that moves the keystroke out of it.
- Each publish mints a `ClipboardPublish` token naming both the lease and the
  publish within it, and `ClipboardLease::paste_frontmost(publish)` refuses
  anything else. A caller that copies under one lease and pastes under another
  therefore fails closed instead of resurrecting the interleave — including
  when nothing published in between, since holding the lease across both steps
  is the contract being enforced.
- Every OS-side step runs on a task that owns the lease guard
  (`ClipboardLease::guarded`). An IPC handler future is dropped on peer
  disconnect and on the server deadline (`run_handler_bounded`). Storage reads
  and adapter preparation (notably Windows image / CF_DIBV5 decode) stay on the
  caller future and are cancelled with it; only a `PreparedClipboardWrite`
  whose next step is the OS publish crosses into the guarded task. Once that
  write or a synthesis has handed uncancellable work to the blocking pool,
  owning the guard on the step's task keeps "the lease is held" and "my side
  effect is in flight" the same statement, so the next request cannot publish
  underneath a late clipboard write or a keystroke that has not landed yet.
- Every blocking OS call the capture loop reaches *on a tick* is both bounded
  by a timeout and single-flight (`nagori_platform::SingleFlightGate`). A
  `spawn_blocking` closure cannot be aborted, so a call whose OS side never
  returns keeps its blocking thread (and any lock it holds); the loop would
  otherwise re-drive it every tick and leak one more thread each time until the
  tokio blocking pool — shared with every write, paste, DB job and the shutdown
  path — ran dry. While a previous closure is still in flight the gate refuses
  the next one with `BlockingError::Busy` before spawning, and clears when the
  wedged call finally unwinds. Three call sites carry a gate: the clipboard
  snapshot read (`CLIPBOARD_OP_TIMEOUT`, 3 s — a refusal counts as a failed
  tick and the loop backs off) and, on macOS, the frontmost-app probe and the
  secure-focus AX walk (`WINDOW_OP_TIMEOUT`, 3 s). The two window probes matter
  because the fail-closed recovery state sets `force_content_check`, which
  bypasses the sequence dedup that would otherwise skip them, so they genuinely
  run once per tick while AX is blind; a `Busy` refusal stays an `Err` there,
  which is the same "AX is blind" signal a timeout gives and keeps the
  fail-closed threshold advancing. They hold separate gates because the capture
  loop joins them concurrently. Gates are for polled paths only: focus restore
  before a synthesised paste runs once per user action, so refusing it would
  only abort a paste the user asked for. The cheap sequence-only read takes no
  mutex and stays off the snapshot gate, so change detection keeps running
  through a hung body read. It has a `SharedReadGate` instead, because the
  capture poll and the check before a paste both make it: at most four of those
  reads occupy a thread at once, a call that finds no room waits within its
  deadline rather than being refused, and each caller gets a value read after
  its own request.
- Immediately before the keystroke the lease re-reads the OS clipboard sequence
  and confirms it is still this process's own write
  (`ClipboardReader::current_sequence` + `matches_self_write`). That catches the
  one writer the lease cannot lock out: the user copying in another app during
  the hide → refocus → delay window. `ClipboardReader::self_write_tracking`
  describes whether the adapter is `Untracked`, `Stable` (Windows
  `GetClipboardSequenceNumber`), or `MayLapAfterHostPause` (macOS
  `changeCount`); the Wayland adapter (which does not record its writes) and
  any host without a wired reader report *unverifiable* and the paste
  proceeds as before. A verified sequence travels on to the adapter
  (`PasteController::paste_frontmost_checked`): the macOS adapter still starts
  input synthesis and asks the OS about the grant and the frontmost app before
  its first key event, so it compares the pasteboard `changeCount` with that
  sequence after the grant query and posts nothing on a mismatch; the
  frontmost-app check stays the very last step, so focus moving during the
  clipboard read stops the paste too. A copy
  landing between that read and the target app reading the clipboard remains
  out of reach. A macOS
  publish whose wall-clock age reaches the same 30 s host-pause threshold used
  by capture is refused even when its sequence still matches: `changeCount` can
  lap across sleep and make a foreign post-wake clip look like the pre-sleep
  self-write. A backwards wall-clock step makes that age unknowable and is
  refused on macOS for the same reason. Windows' stable sequence is not subject
  to either age rule.
  A probe that *fails* on a host that can normally answer is a refusal too, not
  an "unverifiable": a clipboard too wedged to report its sequence is exactly
  where an unnoticed foreign write is plausible, and the copy has already
  landed, so re-copying costs the user less than typing someone else's clip.

  The check is not airtight, and three windows stay open by construction. No OS
  exposes an atomic write-and-return-sequence, so the adapter records its
  write's sequence a few instructions after the write lands and a foreign write
  inside that window is recorded as ours (the bounded race `SelfWriteTracker`
  already documents for capture). The probe and the keystroke are separate
  calls, so a write between them is invisible — the probe runs on the same task
  as the synthesis, immediately before it, to keep that gap to one
  `spawn_blocking` hop. And `CGEventPost` / `SendInput` only *post* the
  keystroke: the target app reads the clipboard when it processes it, which is
  after the call returns, so the lease is held a further
  `PASTE_CONSUMPTION_GRACE` (60ms, the same settle the palette waits on the
  other side of the handoff) before the next publish may proceed. What the
  check buys, then, is moving the exposure out of the ~1s hide → refocus →
  delay window — where a human can realistically copy something else — and into
  windows measured in instructions and milliseconds. Closing those needs an OS
  primitive that acknowledges "the clipboard has been read", which does not
  exist.

A failed check never falls back to pasting anyway. The copy already landed, so
the paste is refused with `PasteFailureReason::ClipboardChanged` and the UI says
the clipboard changed and nothing was pasted — the one framing that does *not*
tell the user to press ⌘V, which would paste the new owner's content.

**Combined copy bounds.** The palette's bulk copy and paste join the selected
bodies, in the order the palette sends them and with its `CombineSeparator`,
into one clip through `NagoriRuntime::copy_entries_combined`, which admits the
selection *before* it reads anything: duplicate ids are collapsed, the
de-duplicated count is capped at `MAX_COMBINED_COPY_ENTRIES` (100), and each
body is appended to a single buffer with a `checked_add` against
`MAX_ENTRY_SIZE_BYTES`. The joined text is classified before the write and
stored only after it lands, so a copy or paste dropped by the publish check
(the palette dismissed meanwhile) leaves no history row. An over-limit
selection leaves both the database and the clipboard untouched, and peak memory is one buffer plus one entry rather than
the whole selection twice over (the earlier shape collected every body into a
`Vec<String>` and joined it, so a large selection of maximum-size entries
reserved hundreds of megabytes only to fail the same limit at the end).
