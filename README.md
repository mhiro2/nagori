<p align="center">
  <img src="./assets/hero.jpg" alt="Nagori — Local-first clipboard history and memory" width="100%" />
</p>

<p align="center">
  <b>Local-first clipboard history for keyboard-driven people.</b><br/>
  Hit a hotkey, find anything you've copied, paste it back — nothing leaves your machine.
</p>

<p align="center">
  <img src="./assets/demo-flow.gif" alt="Copy → ⌘⇧V → search → ↩ pastes it back" width="720" />
</p>
<p align="center"><sub>Copy anywhere → <kbd>⌘⇧V</kbd> → search → <kbd>↩</kbd> pastes it back into the app you were in.</sub></p>

## What you can do

<table>
  <tr>
    <td width="50%">
      <img src="./assets/feature-search.png" alt="Instant partial-match search" /><br/>
      <b>Instant partial-match search</b><br/>
      Type part of a word to highlight matches in the list and preview.
      Search for なごり to find ナゴリ, or use a single kanji.
    </td>
    <td width="50%">
      <img src="./assets/feature-privacy.gif" alt="Secrets scrubbed before they touch disk" /><br/>
      <b>Secrets scrubbed before they touch disk</b><br/>
      API keys, tokens and cards are redacted on capture — a clip that is
      nothing but the secret is dropped instead of stored — one-time codes are
      never stored (detection can be turned off in Settings → Privacy), and clips your
      password manager marks "do not record" are skipped entirely. Everything
      stays in a local SQLite file — no cloud.
    </td>
  </tr>
  <tr>
    <td width="50%">
      <img src="./assets/feature-recall.png" alt="Compact history with pinned clips, code languages, screenshot dimensions and source apps" /><br/>
      <b>Compact history</b><br/>
      Scan code languages, domains and screenshot sizes alongside the apps
      you copied from. Press ↑ on the first row to reveal your pins.
    </td>
    <td width="50%">
      <img src="./assets/feature-ai.gif" alt="On-device AI actions (macOS)" /><br/>
      <b>On-device AI actions (macOS)</b><br/>
      Summarize, translate, rewrite, explain code — backed by Apple's on-device
      models. Opt-in, off by default, and nothing leaves your Mac.
    </td>
  </tr>
</table>

### Paste several clips at once

<p align="center">
  <img src="./assets/feature-combine.gif" alt="Select three tasks, preview them on separate lines, then paste them into a checklist" width="720" />
</p>

With the search box empty, press <kbd>Shift</kbd> + <kbd>↓</kbd> to extend
the selection, or use the row checkboxes. Preview the combined text, choose
a separator and press <kbd>Enter</kbd> to paste it all at once.

<sub>Demos use sample clips, simulated clipboard events and an example AI response.</sub>

> [!TIP]
> **Power users:** drive all of this from the `nagori` CLI with JSON output —
> handy for scripts and AI agents. See [Usage](#usage).

## Install

Download bundles from [GitHub Releases](https://github.com/mhiro2/nagori/releases).
The `nagori` CLI ships inside the desktop bundle — there is one app to
install and update.

### macOS 26+ (Apple Silicon)

```sh
brew install --cask mhiro2/tap/nagori
```

The Homebrew cask also links the bundled `nagori` CLI onto your PATH. For a
direct `.dmg` install instead, drag **Nagori.app** to `/Applications`, then
clear the quarantine flag (the bundle is unsigned, so Gatekeeper warns on
first launch):

```sh
xattr -d com.apple.quarantine /Applications/Nagori.app
```

To paste into the app you were using, Nagori needs your permission in System
Settings. On first launch a small window offers **Allow…** and walks you
through a checklist with the window beside System Settings. Before macOS 27.3
it opens Privacy & Security → Accessibility: drag the Nagori icon into the
list (or turn its switch on if Nagori is already there). On macOS 27.3 and
later it opens Privacy & Security → System & App Protection Override: click
**+** → **Choose App…**, add Nagori, then choose the apps it may paste into
(set them to **Always**), or allow your whole Mac. Apps left out, or set to
**Ask First**, get a copy and you paste yourself. Skip it and Nagori still
works copy-only: **Enter** copies the entry and you paste yourself. You can set
it up later from **Settings → General → Auto-paste**, the palette's ⚠ chip,
or the menu bar's **Set Up Auto-Paste…**. See
[`docs/platforms.md`](./docs/platforms.md#macos-notes) for the manual route.

### Windows 10 1809+ / 11 (x86_64)

Run the NSIS installer (`.exe`) from Releases. It is not yet
Authenticode-signed, so SmartScreen warns on first launch — choose
More info → Run anyway.

### Linux (Wayland, x86_64) — experimental

```sh
# Debian / Ubuntu
sudo apt install ./nagori_*_amd64.deb

# or run the AppImage directly
chmod +x Nagori_*_amd64.AppImage && ./Nagori_*_amd64.AppImage
```

Linux support is **experimental**: capture and copy-back need a Wayland
compositor that exposes `wlr_data_control` or `ext_data_control` (sway,
Hyprland, KDE Plasma 5.27+, river, …). **GNOME Wayland and X11 are not
supported.** Global hotkeys do not register on pure Wayland (toggle the palette
from the tray icon). Auto-paste is **off by default** because Wayland cannot
confirm which window receives the synthesised `Ctrl+V` after the palette hides;
Enter copies the entry and you paste manually. To opt in anyway, start Nagori
with `NAGORI_LINUX_AUTO_PASTE=1` and install `wtype` (`pacman -S wtype` on
Arch). See [`docs/platforms.md`](./docs/platforms.md) for the full
compatibility matrix and troubleshooting.

## Usage

1. Launch the desktop app — it starts the background daemon and registers a
   global hotkey (default `Cmd+Shift+V` on macOS, `Ctrl+Shift+V` on Windows/Linux). On
   Linux Wayland the registration fails and you toggle the palette from the
   tray icon instead.
2. Press the hotkey to open the palette (centred on the screen under the
   pointer, or at the pointer itself with **Settings → Appearance → Where the
   palette opens**), type to search, arrow keys (also **Ctrl+N / Ctrl+P** on
   macOS) to navigate, **Enter** to paste the highlighted entry back into the previous
   window. **Cmd/Ctrl+Shift+Enter** opens a picker to paste (or, with
   auto-paste off, copy) the entry as one of its formats (files / image / text)
   when it has more than one.
   **Right-click** a row for a context menu with the same actions (paste, copy,
   paste as…, pin, *Actions…*, delete) so they are reachable by mouse.
   Pinned entries sit in a section above the history, which stays open or
   folded as you last left it; the newest entry stays selected either way.
   Press **↑** on the newest entry (or click the section header) to reach
   them.
3. Use **Settings** for privacy and hotkey configuration. **Settings →
   Shortcuts → Palette shortcuts** reassigns, switches off or resets the keys
   used inside the palette (extra keys for the next / previous item, pinning,
   keeping the palette open, actions, multi-select and more). The arrows,
   Enter and Escape always keep their job, and a key another action already
   uses is refused with that action's name. **Settings →
   Appearance → Palette layout** shows the three layouts as pictures: list and
   preview side by side, the list alone at full width, or **Compact**, a
   narrow list that opens the preview to its right only on request. Run `nagori doctor`
   if something feels off; the desktop app mirrors the same capability matrix
   under **Settings → Advanced → Platform capabilities**.

With auto-paste disabled, every format choice copies the entry and returns to
the previous window for manual paste. The palette's action labels and shortcut
hints reflect the current mode and your configured keys. **Shift+↑/↓** grows or
shrinks a contiguous multi-selection from the highlighted row (from an empty
search box or the focused list; with text typed it selects text in the search
box instead). With the mouse, the checkbox on a hovered row (or **Select** in
the right-click menu) starts a multi-selection. During multi-selection, a plain
row click clears the group and selects that row without copying it. The
preview pane then shows the joined text as it will be pasted, where you can
reverse the order and pick the separator (new line, blank line or space);
Enter pastes the group joined that way and Cmd/Ctrl+Enter copies it. Images,
files and masked entries are left out of the join (a selection of only those
can be deleted but not joined). Up to 100 entries can be selected at once.

To fill several input fields from one search, keep the palette open with the
button at the right of the search box (or **Cmd/Ctrl+Shift+P**). It then stays
up after each paste or copy and while you work in other apps, keeping the
search and the highlighted row; each paste goes to the app you were in last
before returning to the palette. When that app cannot be determined (always on
Linux), the entry is only copied and the palette asks you to paste manually.
The hotkey brings a palette kept open back to the keyboard; **Escape** closes it
and lets go, so the next opening behaves as usual. Drag the frame around the
search box (or its magnifier) to move the palette out of the way, kept open or
not; it stays there until it closes, and the next opening follows **Where the
palette opens** again.

Paste-failure and skipped-capture notices expand to show recovery guidance while
the palette's actions and settings stay available. Empty states distinguish
first use, no matches, paused capture, and search errors, with reset or retry
where appropriate. If copying or saving an action result fails, the result
stays visible so you can retry the same button.

The CLI talks to the running app, so writes such as `nagori add` or
`nagori paste` show up in the palette immediately (toggle under
**Settings → CLI**).

```sh
nagori list --limit 10            # recent clips
nagori search "kubectl"           # full-text search
nagori paste <id>                 # copy + auto-paste an entry
nagori capabilities               # what this OS build supports
```

Full CLI reference: [`docs/cli.md`](./docs/cli.md).

## FAQ

**Where is my data stored?**
`~/Library/Application Support/nagori` (macOS), `%LOCALAPPDATA%\nagori`
(Windows), or `$XDG_DATA_HOME/nagori` (Linux). The OS may also keep app
preferences, caches, and logs in its own platform-specific locations, but your
clipboard history stays in the data directory above.

**Is the database encrypted?**
No, and app-level encryption is intentionally deferred — **full-disk encryption
(FileVault / BitLocker / LUKS) is the at-rest baseline.** The DB has restrictive
permissions (`0600` / `0700`) but the bytes on disk are plaintext, so anything
running as your user can read your history. Keep the data directory off
cleartext sync targets — Settings → Privacy and `nagori doctor` both warn if it
sits inside iCloud Drive / Dropbox / OneDrive. Settings also offers **Delete
entries permanently**, **Purge deleted entries now**, **Clear non-pinned
history on quit**, retention limits, and **Never store sensitive information**. The
full posture is in [`docs/privacy.md`](./docs/privacy.md) and
[`docs/architecture/security.md`](./docs/architecture/security.md#security-notes).

**Do the AI features send my clipboard to the cloud?**
No. The macOS-only AI actions and semantic search are opt-in (off by default)
and run Apple's on-device models locally — no clipboard text is sent to a remote
API and the Private Cloud Compute path is not used. They need macOS 26+; the
text-generation actions additionally require Apple Silicon with Apple
Intelligence enabled, while Translate and semantic search depend on
OS-downloaded language packs / embedding assets. See
[`docs/privacy.md`](./docs/privacy.md) and
[`docs/platforms.md`](./docs/platforms.md).

<details>
<summary><b>Full feature list</b></summary>

- Persistent clipboard history (text, images, file lists) stored locally in
  SQLite, searchable from a desktop palette or the `nagori` CLI.
- Japanese / CJK partial-match search: kana-insensitive (a Katakana clip is
  found by a Hiragana query and vice versa) with single-kanji recall, on top of
  full-text and ASCII fuzzy matching.
- Search rows that show why they matched: when the match sits deep in a long
  clip, the row shows the passage around it (the matching line for code)
  instead of the clip's opening, the preview opens scrolled to the first
  match, and *Search all history* stays one click away under any quick-search
  result list.
- Named pins and edit-before-paste: give a clip your own name and aliases
  ("PR review request", "shipping address") to find it by those words, edit a
  clip or an action result in the action panel and paste the edit once, or
  update the saved clip with it. A named pin with `{{field}}` placeholders can
  be filled in from the action panel: each field is asked once and filled
  everywhere it appears, and the filled text is pasted or copied without
  changing the pin or being saved.
- Recall-oriented result rows: a language badge on code (JSON / SQL / Rust / …,
  detected on-device), a strong-brand badge on known URLs (GitHub / YouTube /
  …, from the hostname alone — no network), and pixel dimensions, file size,
  and a *Screenshot* hint on image rows.
- Built-in secret classifier that redacts API keys, JWTs, AWS / GitHub tokens,
  PEM blocks and credit-card numbers before they are written to disk, and
  drops OTPs (one-time codes other than those that read as an 8-digit date;
  the OTP check can be disabled in Settings → Privacy) outright —
  a clip that redacts down to nothing but the secret is dropped rather than
  stored (a card number instead keeps its last four digits and is stored) —
  plus a user regex denylist for project-specific patterns.
- Honors the "do not record" clipboard markers password managers and apps set
  on every platform (macOS, Windows, and KDE on Linux) — a marked clip is
  skipped without being stored. The exact markers are in
  [`docs/privacy.md`](./docs/privacy.md).
- Auto-paste back into the previously focused window, with a *paste as…* picker
  (**Cmd/Ctrl+Shift+Enter**) to paste a file as *Files*, *Image*, or
  *Plain text* (*copy as…* while auto-paste is off).
- Quick actions on a selected entry, computed locally with no network calls:
  summarize, format JSON, extract tasks, redact secrets.
- macOS on-device AI actions (opt-in, off by default): summarize, rewrite,
  reformat Markdown, extract tasks, explain code, and translate — backed by
  Apple's on-device models, running entirely on your Mac.
- Text in images (macOS): extract the text of a screenshot on device, and
  opt in to *Search text in images* to find screenshots by the text they
  show — matches are outlined in the preview, and text that looks secret is
  redacted with its image masked.
- Optional on-device semantic search (opt-in, macOS): matches entries by
  meaning using Apple's on-device embeddings, indexed locally.
- Rich previews: image thumbnails with an expanded zoom / pan view
  (**⌘/Ctrl E**), a head / tail view for long text, safe URL display with a
  confirm-gated open, and Quick Look on macOS (**Cmd+Y**).
- Per-OS installers, with an in-app check for new releases. Nothing is
  installed until you click **Install and restart**; `deb` installs get a link
  to the download instead.

</details>

## Documentation

- [`ARCHITECTURE.md`](./ARCHITECTURE.md) — workspace layout and runtime topology, with one document per subsystem in [`docs/architecture/`](./docs/architecture/).
- [`docs/product.md`](./docs/product.md) — product principles and what is out of scope.
- [`docs/threat-model.md`](./docs/threat-model.md) — what Nagori defends against, and what it does not.
- [`docs/platforms.md`](./docs/platforms.md) — compatibility matrix and per-OS notes.
- [`docs/privacy.md`](./docs/privacy.md) — privacy model, redaction, denylist.
- [`docs/cli.md`](./docs/cli.md) — CLI reference.
- [`docs/ipc.md`](./docs/ipc.md) — IPC envelope and transport.

## License

Licensed under the [MIT License](./LICENSE).
