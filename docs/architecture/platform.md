# Platform adapters

The per-OS adapters, permissions, capabilities, and the copy-back and paste
path.

## Traits

`nagori-platform` exposes traits only:

| Trait | Purpose |
|-------|---------|
| `ClipboardReader` | Current sequence and snapshot, with bounded variants for the capture loop; recognises Nagori's own writes |
| `ClipboardWriter` | Put an entry, a plain text, a representation set or one exact representation on the clipboard |
| `HotkeyManager` | Register / unregister hotkeys. Every adapter reports `Unsupported`; the Tauri shell registers them |
| `PasteController` | Post ⌘V / Ctrl+V to the frontmost app, after checking that it is the expected one |
| `PermissionChecker` | Query / request Accessibility, Input Monitoring, Clipboard, Notifications, AutoLaunch |
| `WindowBehavior` | Frontmost-app metadata (bundle id, name, executable path) and reactivation |

## Implementations

### macOS

`nagori-platform-macos` polls `NSPasteboard`, whose `changeCount` is the
clipboard sequence. A copy's clear and write share one `changeCount`, and the
counter can lap across sleep; the capture loop and the paste check both allow
for that.

### Windows

`nagori-platform-windows` reads `GetClipboardSequenceNumber`, text and images
through arboard, and file lists through `CF_HDROP`. Paste uses `SendInput`.
Windows has no user permission for the clipboard or synthetic input, so those
report `Granted`.

### Linux

`nagori-platform-linux` is Wayland only and reported as
`SupportTier::Experimental`.

- **No X11.** The adapter speaks `wlr_data_control` / `ext_data_control`
  directly for reads and through `wl-clipboard-rs` for writes. arboard is not
  used, because its Linux backend silently falls back to X11. If the compositor
  has neither protocol (GNOME), construction fails with a message naming the
  compositors that work.
- **The sequence is a generation.** One persistent connection follows
  `selection` events and numbers them. An unchanged clipboard therefore costs
  no transfer, a `wl-copy --paste-once` offer is not spent on change detection,
  and copying identical bytes again still reads as a change. If the connection
  drops, the replacement continues the count.
- **One pass reads one offer.** If the generation moves on while a pass reads,
  the result is discarded and the read retried, so two clips are never stitched
  together.
- **Bounded reads.** Each representation is measured while it streams, and a 3
  s deadline per MIME bounds an owner that stops writing.
- **Auto-paste is off by default** (`LinuxAutoPaste`), because the compositor
  cannot confirm which surface receives the keystroke.
  `NAGORI_LINUX_AUTO_PASTE=1` turns it on through `wtype`, and the capability
  report follows the same switch.
- **No frontmost app.** Wayland has no portable query, so `frontmost_app()`
  returns `Ok(None)` and app rules cannot apply.
- `WAYLAND_DISPLAY` is the supported way to name the compositor.
  `wayland-client` consumes an inherited `WAYLAND_SOCKET` on the first connect,
  which would leave the writes without one.

## Permission model

```rust
enum PermissionKind { Accessibility, InputMonitoring, Clipboard,
                       Notifications, AutoLaunch }

enum PermissionState { Granted, Limited, Denied, NotDetermined, Unsupported }
enum PasteGrantFlow { None, AccessibilityList, ProtectionOverride }
```

Capture and copy need only `Clipboard`. Auto-paste needs `Accessibility`;
without it the desktop and the CLI fall back to copying.
`PermissionChecker::check(&ctx)` takes the onboarding marker, so macOS can tell
`NotDetermined` (never asked) from `Denied`. `PermissionStatus` carries
`reason_code`, `setup_route` and `docs_url`, so scripts and the UI do not parse
the message.

A paste only checks the grant and never raises the system dialog. Without the
grant it fails with `accessibilityMissing`.

### macOS 27.3 grants

From macOS 27.3 the grant is given under *System & App Protection Override*,
per app (*Always* or *Ask First*) or for the whole Mac.
`nagori-platform-macos::paste_grant` is the only place that tells the releases
apart. It looks up `kAXTrustedCheckOptionTargetBundleIdentifier` and
`kAXTrustedCheckTargetAllApplications` at run time, since the build also runs
on macOS 26.

What was measured on 27.3, because the documentation does not say:

- `AXIsProcessTrusted()` is true as soon as one app was added, even one left at
  *Ask First*, where the per-app answer is still no. It no longer means that
  auto-paste works, so a grant per app is reported as `Limited`
  (`accessibility_limited`).
- `CGPreflightPostEventAccess()` stays false even for an app at *Always* that
  does receive the paste, so it is not consulted.
- Under a grant per app, the window server drops every event posted at the HID
  tap, even with an allowed app in front. The unified log shows
  `EventQuarantine: reject a post at the HID tap`.

So the paste path does two things:

- Just before its last frontmost check it asks whether the target app is
  allowed. One that is not, is at *Ask First*, or cannot be identified is
  refused with `TargetNotAllowed` before any key is sent.
- With a grant for the whole Mac, and before 27.3, ⌘V goes to the event stream
  (`CGEventPost`). Under a grant per app it goes to the target's process with
  `CGEventPostToPid` (`paste_grant::PasteRoute`). The pid comes from the same
  frontmost check; without one the paste is refused and not retried on the
  event stream.

Neither call reports delivery. A successful paste means *posted*
(`paste_keystroke_posted route=…`), and nothing sends the keys again, which
would paste twice wherever the first ones arrived.

## Capability model

Permissions answer "does this work right now"; capabilities answer "could this
host ever do it". They are separate on purpose, so the UI can say "install
`wtype`" or "use another compositor" instead of "unavailable".

```rust
enum Capability {
    Available,
    Unsupported { reason: String },
    RequiresPermission { permission: PermissionKind, message: String },
    RequiresExternalTool { tool: String, install_hint: Option<String> },
    Experimental { message: String },
}
```

`nagori_platform_native::capabilities()` builds the `PlatformCapabilities`
matrix and the runtime caches it. `ai_actions` and `image_text_recognition` are
not static: `NagoriRuntimeBuilder` sets them from whether a backend was wired,
so a host that gains one lights up the matching controls with no second edit.
Whether a model is ready right now is a separate report
(`AiAvailabilityReport`).

The matrix is available as `runtime.capabilities()`, over IPC, as `nagori
capabilities` (answered without opening the database, so it works when the
store does not), and under Settings → Advanced.

## Copy-back

`NagoriRuntime::copy_entry_with_format` restores an entry. *Preserve* replays
the stored representation set through `write_representations`; *plain text*
uses `write_plain`. An entry without a stored set falls back to `write_entry`.

- **One transaction.** All representations are published together:
  `clearContents` + `writeObjects` on macOS, one `EmptyClipboard` session on
  Windows, one `copy_multi` offer on Wayland. A paste target sees the rich and
  the plain form of the same clip.
- **Nothing is cleared for nothing.** The payload is prepared before the
  clipboard is touched. A set with nothing publishable falls back to
  `write_entry` first, so the previous clipboard survives a write that was
  going to fail.
- **Every file survives.** macOS needs one `NSPasteboardItem` per file URL;
  setting them on one item keeps only the last.
- **Exact means exact.** `write_representation_exact`, behind *Paste as…*,
  returns `Unsupported` instead of falling back, so the user never gets another
  format than the one picked. `list_paste_options` and the write share one
  table of publishable formats.
- **Sensitive entries are marked.** Copying back a `Secret` or `Private` entry
  (`conceals_copy_back`) adds the platform's do-not-record marker: the
  `ConcealedType` on macOS, `ExcludeClipboardContentFromMonitorProcessing` and
  the history / cloud opt-outs on Windows, `x-kde-passwordManagerHint` on
  Wayland. The marker never follows the payload, since another clipboard
  manager could read in between. macOS publishes both as one item, Windows sets
  the marker first in Nagori's own transaction (arboard adds its opt-outs
  last), and Wayland offers both at once.

**Combined copy.** `copy_entries_combined` admits the selection before it reads
anything: ids are de-duplicated, capped at `MAX_COMBINED_COPY_ENTRIES`, and
bodies are appended to one buffer that is checked against
`MAX_ENTRY_SIZE_BYTES`. Peak memory is one buffer and one entry. The caller names each entry with the
content hash its row carried, and the copy, the paste and their preview are all
refused (`entries_changed`) if one of them is gone, masked or edited by then: a
join of what is left would paste something else than the user picked, with no
sign of it. Entries a join never takes (images, files, masked ones) are the
caller's to leave out and report; rows for those carry no hash, so nothing
derived from a protected body reaches the webview. The joined
text is stored only after the clipboard write landed, so a dropped copy leaves
no history row.

**One body per operation.** A copy reads the entry and its representations in
one transaction (`get_with_representations`): read apart, an edit in between
pairs the old sensitivity with the new text, and a secret goes out without its
marker. The palette also names the body it showed, by the content hash of the
row: a single copy or paste is refused like a combined one once the entry holds
another body, and so is an edit that started from an older one.

## Publish-then-paste atomicity

Putting an entry on the clipboard and sending ⌘V are two side effects on shared
OS state, and the palette hides, restores focus and waits in between.
Interleaved, one request's keystroke pastes another request's clip, possibly a
secret, into the wrong app. The daemon makes the pair one serialised operation.

**The lease.** Every clipboard write goes through
`NagoriRuntime::clipboard_lease()`, and a front-end that splits the two steps
holds one lease across both. Each publish returns a `ClipboardPublish` token,
and `paste_frontmost(publish)` refuses any other, so copying under one lease
and pasting under another fails closed.

**The guard follows the side effect.** An IPC handler's future is dropped when
its client disconnects. Reading and preparing the entry are cancelled with it,
but a clipboard write or keystroke already handed to the blocking pool cannot
be. Those steps run on a task that owns the lease guard
(`ClipboardLease::guarded`), so the next request cannot publish underneath one
that has not landed.

**The target.** The lease guards the clipboard, not the window. The adapter
compares the expected target with the foreground inside the blocking call,
right before the keys are posted: the bundle id on macOS, the window handle and
process on Windows. If focus moved, the paste stops with `PreviousAppLost` and
the copy is kept. Wayland has no target to compare.

**The showing.** A restore target belongs to one showing of the palette
(`begin_palette_session`, `PaletteTicket`), not to the app. An action whose
showing ended before the write is dropped, one that ended during the write
neither hides nor pastes, and the keystroke is skipped if the palette was shown
again, since it would receive the keys. On macOS and Windows, a showing without
a usable target skips auto-paste.

**A palette kept open** (`set_palette_kept_open`) follows the app the user
activates, through `NSWorkspace` notifications on macOS and a WinEvent hook on
Windows. It fails closed: with no activation feed, an app that could not be
identified, or a target that changed between the request and the keystroke,
only the copy happens. Linux always ends there.

**The clipboard.** Just before the keystroke the lease confirms that the
clipboard sequence is still Nagori's own write. This catches the one writer it
cannot lock out, the user copying in another app during the delay.

- A mismatch, or a probe that fails on a host that can normally answer, refuses
  with `ClipboardChanged`. The copy already landed, so copying again costs less
  than pasting someone else's clip. The message must not suggest ⌘V, which
  would paste the new content.
- On macOS a publish older than the 30 s host-pause threshold is refused even
  when the number matches, because `changeCount` can lap across sleep. Windows'
  number is stable.
- Wayland cannot record every write (see [Which copies count as
  new](./capture.md#which-copies-count-as-new)), and refusing to paste after an
  unrecorded one would be wrong, so the state is *unverifiable* and the paste
  goes ahead.

**What stays open.** No OS writes and returns the sequence atomically, a
foreign write can land between the probe and the keystroke, and the target
reads the clipboard only when it handles the key. The lease is held for
`PASTE_CONSUMPTION_GRACE` (60 ms) after the post for that reason. The checks
move the exposure from about a second, in which a person can copy something, to
milliseconds. Closing it needs an acknowledgement that no OS offers.

## Blocking OS calls

A `spawn_blocking` closure cannot be aborted, so a call whose OS side never
returns keeps its thread. If the capture loop issued it again every tick, the
shared blocking pool would run dry. Every blocking call made on a tick
therefore has a timeout and a `SingleFlightGate`, which refuses the next call
(`BlockingError::Busy`) while one is still stuck.

- The snapshot read, the frontmost-app probe and the secure-focus query have
  separate gates, because the loop runs the last two concurrently. `Busy`
  counts as a failure there, so the fail-closed counter keeps advancing.
- Gates are for polled paths only. Refusing a focus restore would abort a paste
  the user asked for.
- The sequence read has a `SharedReadGate` instead, since the capture poll and
  the check before a paste both make it: up to four at once, and a caller waits
  within its deadline instead of being refused.
