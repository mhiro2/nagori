# Platforms

Compatibility matrix, per-OS requirements, and troubleshooting for
nagori. The runtime answer for the build you have installed is
`nagori capabilities` (add `--json` for machine-readable output); the
desktop shell mirrors the same matrix under
**Settings → Advanced → Platform capabilities**.

## Compatibility matrix

| Platform               | Desktop app | CLI daemon | Capture   | Copy back | Auto-paste        | Release bundle                                |
| ---------------------- | ----------- | ---------- | --------- | --------- | ----------------- | --------------------------------------------- |
| macOS (arm64)          | Supported   | Supported  | Supported | Supported | Supported         | Yes (unsigned `.app` / `.dmg`, in-app update probe) |
| macOS (x86_64)         | Unsupported | Unsupported | —        | —         | —                 | n/a                                           |
| Windows (x86_64)       | Supported   | Supported  | Supported | Supported | Supported         | Yes (unsigned NSIS, in-app update probe)      |
| Linux Wayland (x86_64) | Experimental | Experimental | Supported | Supported | Off by default (note*) | Yes (`deb` + `AppImage`, in-app update probe) |
| Linux X11              | Unsupported | Unsupported | —        | —         | —                 | n/a                                           |

*Linux auto-paste is disabled unless the process is started with
`NAGORI_LINUX_AUTO_PASTE=1`; once opted in it depends on the `wtype`
binary being on `$PATH` and on the compositor advertising
`zwp_virtual_keyboard_manager_v1`. See
[Linux requirements](#linux-requirements) below.

Linux Wayland is reported as the `experimental` tier (`nagori
capabilities`, Settings → Advanced) rather than `supported`: the
adapter cannot start on X11 or GNOME Wayland, pure Wayland sessions
have no in-app global hotkey, and the paste target cannot be verified,
so the hotkey → pick → paste-into-previous-window flow that macOS and
Windows guarantee does not hold on every Linux desktop.

The clipboard pipeline (capture of text / image / file-list, copy-back,
and `nagori paste` auto-paste) is covered by per-OS CI smoke tests:
macOS and Windows run on PRs that touch relevant paths (and on every
push to `main`), and Linux Wayland runs on a nightly schedule. The
desktop shell's palette UI flow is not yet exercised by an automated
WebView test — that work is tracked separately for tauri-driver.

Owner "do not record" exclusion markers are honoured on every platform
(always on, no setting), each via the host convention:

| Platform      | Markers honoured                                                                                              |
| ------------- | ------------------------------------------------------------------------------------------------------------- |
| macOS         | `org.nspasteboard.ConcealedType`, `org.nspasteboard.TransientType`                                            |
| Windows       | `Clipboard Viewer Ignore`, `ExcludeClipboardContentFromMonitorProcessing`, `CanIncludeInClipboardHistory` = 0 |
| Linux Wayland | `x-kde-passwordManagerHint` (KDE)                                                                             |

A marked clip is skipped without its body being read. The Windows /
Linux conventions are secret markers (no transient analogue), so they map
to the same `Concealed` skip path; see
[`docs/privacy.md`](./privacy.md#owner-exclusion-markers-all-platforms-always-on).

Auto-paste is verified before the keystroke fires: the daemon re-reads the OS
clipboard sequence right before synthesising ⌘/Ctrl+V and refuses to paste when
the clipboard no longer holds the clip it just published (another app copied
during the focus handoff). Windows' `GetClipboardSequenceNumber` is stable
across suspend/resume. macOS `changeCount` can lap across sleep, so a publish
that reaches the same 30-second host-pause threshold used by capture is refused
even when the counter still matches; trusting that collision could paste a
foreign post-wake clip. A backwards wall-clock step also makes that age
unknowable and fails closed on macOS. Linux Wayland exposes no authoritative
native counter, so there the check reports *unverifiable* and the paste
proceeds. A probe that fails on macOS or Windows is treated the same as a
changed clipboard rather than waved through. When the check trips, the copy has
already landed and the palette says the clipboard changed and nothing was
pasted — copy again to retry.

The check covers the window a person can act in (the focus handoff), not the
milliseconds around the keystroke itself: no OS offers an atomic
write-and-sequence, nor any acknowledgement that the target app has read the
clipboard. Nagori holds its internal clipboard lease for 60ms past the
synthesised keystroke, which keeps a queued copy out of the first 60ms of that
gap and lowers the odds — a target app that gets round to the keystroke later
can still read a clip someone else published.

A palette paste is tied to the palette showing it was started in. Dismissing
the palette (Escape, clicking away) before the paste reaches the clipboard
cancels it; dismissing it while the copy is being written keeps the copy but
skips focus restore and the keystroke; reopening the palette before the
keystroke skips it with the "focus moved away" notice. On macOS and Windows, a
palette opened without an identifiable target app (the frontmost-app probe
failed or returned no bundle id / window handle) copies without auto-pasting
instead of typing into whatever is in front.

macOS-only capabilities: secure-input detection, sleep/wake
`changeCount` resynchronisation, and Quick Look preview (Cmd+Y in
the palette, dispatched through `/usr/bin/qlmanage -p`; restricted to
Public entries). The Tauri updater plugin is registered
on every supported OS and the release workflow publishes a signed
`latest.json` feed for macOS, Windows, and Linux, so the in-app
availability probe runs everywhere. Checking never installs anything.
Bundles the updater can swap in place (`.app` / `.dmg`, NSIS,
`AppImage`) show an **Install and restart** button that downloads the
update, verifies its signature, replaces the app, and restarts it;
`deb` installs show "Download manually" instead, because the GitHub
artefact has to be re-installed by hand. Because the macOS bundle is
not codesigned with a Developer ID, macOS treats every update as a new
app, so you may need to turn Accessibility on for Nagori again after
updating to keep auto-paste working. The macOS `.app` /
`.dmg` are not codesigned (Gatekeeper warns on first launch) and the
NSIS bundle is not Authenticode-signed (SmartScreen warns on first
launch).

## Linux requirements

Linux support targets Wayland compositors that expose
`wlr_data_control` or `ext_data_control` — for example sway, other
wlroots-based compositors, KDE Plasma 5.27+, Hyprland, and river.

Known limitations:

- X11 sessions are not supported.
- GNOME Wayland exposes neither `wlr_data_control` nor
  `ext_data_control` and is not supported today.
- Auto-paste is off by default. Wayland exposes no portable frontmost
  query and no way for a client to re-focus another surface, so the
  desktop shell cannot confirm which window will receive the
  synthesised `Ctrl+V` after the palette hides — a focus handoff could
  paste (possibly secret) clipboard content into an unrelated app.
  Pressing Enter copies the entry and the user pastes manually. Set
  `NAGORI_LINUX_AUTO_PASTE=1` in the daemon / desktop environment to
  opt in; that also requires the `wtype` binary on `$PATH`.
- Nagori notices new clips from the compositor's selection events and
  requests each clip's contents once, when it captures it; an unchanged
  clipboard is never re-read. That single request still counts against
  a copy that can be pasted only once (`wl-copy --paste-once`), as it
  does for any Wayland clipboard manager, so such a copy is used up by
  the capture. Pause capture first if you need the one paste yourself.
- Global-shortcut registration is X11-only upstream; pure Wayland
  sessions cannot bind hotkeys and the failure is surfaced in the UI.
- `WindowBehavior::frontmost_app()` returns `None` because Wayland has
  no portable API to identify the frontmost client.

### Linux troubleshooting

Run these checks before filing an issue — most "capture doesn't work"
reports trace back to one of them.

- **Verify the session is Wayland.** Nagori needs to reach a Wayland
  compositor, so `$WAYLAND_DISPLAY` must be non-empty and refer to a
  live socket. `$XDG_SESSION_TYPE` is usually `wayland` on graphical
  logins but can be empty or unexpected under nested / headless
  compositors — treat `$WAYLAND_DISPLAY` as the authoritative signal.
  If you are stuck on X11, switch to a Wayland session at login.
- **Verify the compositor exposes a `data_control` manager.** Inspect
  the compositor's advertised globals with `wayland-info` (from the
  `wayland-utils` package) and look for either
  `zwlr_data_control_manager_v1` (wlroots) or
  `ext_data_control_manager_v1` (ext). If neither is listed, the
  compositor lacks the required protocol and Nagori cannot capture
  the clipboard. Known-good: sway, Hyprland, river, other
  wlroots-based compositors, KDE Plasma 5.27+. Known-bad: GNOME
  Wayland. When the desktop shell hits this case at launch it opens
  a small fallback window with the same annotated error the CLI
  prints and a link back here, so launching from a desktop file (no
  visible stderr) still surfaces the cause.
- **Verify `wtype` is installed.** `wtype --help` should print usage.
  On Debian/Ubuntu install with `apt install wtype`; on Arch
  `pacman -S wtype`. Nagori's doctor probe uses this same call to
  decide whether to mark Accessibility as Granted.
- **Verify auto-paste actually works.** `wtype` additionally needs
  the compositor to expose `zwp_virtual_keyboard_manager_v1` (the
  global from which `zwp_virtual_keyboard_v1` objects are created).
  Confirm by focusing a text field and running `wtype test` — if it
  prints `Compositor does not support the virtual keyboard
  protocol`, auto-paste will fail at runtime even though the binary
  is installed. Without `wtype`, or when the virtual-keyboard
  protocol is missing, Enter in the palette copies the entry to the
  clipboard but does not paste into the previous window. The palette
  classifies the failure (missing tool vs. timeout vs. …) and leaves a
  StatusBar diagnostic chip whose tooltip names the fix — a missing
  `wtype` reads as "install `wtype`", matching this section and the
  `nagori doctor` capability row.
- **In-app global shortcuts don't register.**
  `tauri-plugin-global-shortcut` is X11-only upstream; on pure
  Wayland sessions `register_primary_hotkey` fails and the desktop
  shell emits `nagori://hotkey_register_failed` so the Settings page
  can prompt the user to pick a different binding (no
  silent-disable, no retry loop). There is no in-app workaround
  today — use the tray icon to toggle the palette. The tray icon stays
  visible in this state even if **Show tray icon** is off, so the app
  never ends up with no way back in. (Compositor-level
  keybindings such as sway/Hyprland bindings cannot reach the
  running Nagori process either, since Nagori does not yet expose a
  CLI/IPC entry point for palette toggle.)

## Windows notes

Windows builds target x86_64 and use Win32 clipboard APIs:
`GetClipboardSequenceNumber` polling to detect changes, `arboard`
for text and `CF_DIBV5` / `CF_DIB` image reads, a hand-rolled
`DROPFILES` + `SetClipboardData(CF_HDROP)` writer for file lists,
`DragQueryFileW` for file-list reads, and a multi-format publisher
that batches `CF_UNICODETEXT` + `CF_HTML` + `Rich Text Format` +
`CF_DIBV5` (with a registered `"PNG"` companion) + `CF_HDROP` in a
single `OpenClipboard` / `EmptyClipboard` / N × `SetClipboardData`
transaction so Preserve copy-back keeps every stored representation
on the clipboard. Auto-paste is `SendInput` Ctrl+V and global
shortcuts use the Tauri global-shortcut plugin. `SendInput` needs no
Accessibility-style permission, so auto-paste works out of the box and
the desktop omits the Settings **Setup** tab entirely on Windows (there
is nothing to grant or install).

Supported environment:

- Windows 10 1809 or later, or Windows 11. The desktop shell embeds
  WebView2, which requires the Edge WebView2 runtime
  (preinstalled on every supported version).
- Standard user privileges. Nagori does not require Administrator
  rights and is not designed to run elevated.
- A normal interactive desktop session. Nagori does not run as a
  Windows service and does not currently observe the
  per-session clipboard from a different security context.

Known limitations:

- The release workflow ships an unsigned per-user NSIS installer.
  SmartScreen warns on first launch (`More info → Run anyway`).
  Authenticode signing is still pending; until it lands, every fresh
  download will trip the SmartScreen warning because the certificate
  is missing.
- Auto-paste cannot target an elevated foreground window from a
  non-elevated Nagori process: `SendInput` is blocked by UIPI when
  the target window runs at a higher integrity level. Run Nagori at
  the same level as the apps you paste into.

## macOS notes

Supported environment:

- macOS 26 (Tahoe) or later on Apple Silicon. The bundle declares
  `LSMinimumSystemVersion = 26.0` via
  `bundle.macOS.minimumSystemVersion` in `tauri.conf.json`, so the
  installer refuses to launch on earlier releases. Releases are
  validated only against Tahoe — auto-paste in particular routes its
  ⌘V synthesis around `TSMGetInputSourceProperty`, which trips
  `dispatch_assert_queue(main)` and aborts from non-main threads on
  macOS 26+, so the workaround is required there but unnecessary on
  earlier releases.
- Intel Macs are not supported. Releases through v0.1.1 shipped an
  `x86_64-apple-darwin` bundle, but the target was never covered by CI
  or the E2E suites — only built at release time — and the AI actions
  are unavailable on it regardless (Foundation Models reports
  `deviceNotEligible`). Tahoe is also Apple's last Intel macOS. An
  existing Intel install keeps working at the version it has and is
  never offered an arm64 bundle it cannot launch: `latest.json` carries
  no `darwin-x86_64` entry, so the updater's target lookup fails. The
  probe at launch only logs that, while **Settings → Advanced → Check
  for updates** reports a failed check rather than "up to date".
  `brew install --cask` refuses with an arch message.

The desktop shell runs as an `NSApplicationActivationPolicyAccessory`
application: the menu-bar tray is the primary entry point and no Dock
icon is shown, matching the per-window `skipTaskbar: true` intent of
the palette window. The Dock icon is controlled per-process by NSApp's
activation policy on macOS (not per-window), so without `Accessory`
the icon would flicker in and out of the Dock every time the palette
is shown or hidden, and the app would appear in Cmd+Tab. The flip is
applied only after tray installation succeeds — if the tray cannot be
installed, the default `Regular` policy stays in place so the user
still has the Dock and Cmd+Tab as a way back to the (hidden) main
window. The startup fallback window (shown when `AppState::try_new`
fails) also keeps the default `Regular` policy so the error window
remains reachable even though tray installation is skipped in that
branch.

Known limitations:

- The release workflow ships unsigned `.app` / `.dmg` bundles.
  Gatekeeper warns on first launch — right-click → **Open**, or run
  `xattr -d com.apple.quarantine /Applications/Nagori.app` to clear
  the quarantine attribute. Codesigning and notarization are not on
  the roadmap.

### On-device AI features (opt-in)

The model-backed AI actions (Summarize, Translate, Rewrite, Format
Markdown, Extract tasks, Explain code) and semantic search are
macOS-only and off by default. They are opt-in and experimental, and
split across three Apple frameworks with **independent availability** —
one being unavailable does not disable the others:

- **Text generation** (Summarize, Rewrite, Format Markdown, Extract
  tasks, Explain code) runs on Foundation Models / Apple Intelligence.
  It requires **Apple Intelligence enabled** in System Settings, which
  Nagori cannot turn on programmatically. Until it is on, **Settings →
  AI** shows the status as unavailable and `nagori doctor` reports
  `appleIntelligenceNotEnabled`. The on-device model
  needs **~7 GB of free space** and supports a fixed set of locales
  (English, Japanese, Korean, Chinese, and major European languages),
  with the device and Siri language required to match a supported
  language; Japanese support landed in macOS 26.1, and mainland China
  has additional restrictions.
- **Translate** runs on the Translation framework, **independent of
  Apple Intelligence**. It needs the relevant per-language pack
  installed (downloaded and managed by macOS on first use); a missing
  pair surfaces as an asset-missing error with a download remediation.
- **Semantic search** runs on `NLContextualEmbedding`, also
  **independent of Apple Intelligence**, and gates on its own
  `semantic_index_enabled` toggle plus the embedding asset (downloaded
  by macOS on first use). The embedder is pinned to one language/model
  so every stored vector shares a comparable space.

- **Text in images** (the action panel's *Extract text* and
  *Search text in images*) uses the Vision framework's text recognizer,
  also **independent of Apple Intelligence** and available on every
  supported macOS. Windows and Linux report the `image_text_recognition`
  capability as unsupported, and those surfaces are hidden there.

All model and language assets are downloaded and managed by macOS, not
bundled with Nagori. On macOS, when a capability is unavailable (e.g.
Apple Intelligence not yet enabled) its AI action buttons are disabled
with a tooltip explaining why, and `nagori doctor` reports
text-generation, translation, and embedding availability separately. On
Windows and Linux — where no AI engine is wired — the AI surfaces are
hidden outright rather than shown disabled: the **Settings → AI** tab and
the action menu's AI actions do not appear at all. (The desktop gates this
on the `ai_actions` platform capability, so a future cross-OS backend
would restore the surfaces automatically.) See
[`docs/privacy.md`](./privacy.md#ai-actions-and-on-device-models-macos)
for the privacy contract (on-device inference, no Private Cloud
Compute, OS-managed model downloads).
