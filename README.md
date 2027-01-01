<p align="center">
  <img src="./assets/hero.svg" alt="Nagori — Local-first clipboard history and memory" width="100%" />
</p>

<p align="center">
  <b>Clipboard history that stays on your machine.</b><br/>
  Hit a hotkey, type a fragment of anything you've copied, and paste it back.
</p>

<p align="center">
  <a href="https://mhiro2.github.io/nagori/">Website</a> (<a href="https://mhiro2.github.io/nagori/ja/">日本語</a>) ·
  <a href="#install">Install</a> ·
  <a href="#usage">Usage</a> ·
  <a href="./docs/usage.md">User guide</a> ·
  <a href="./docs/privacy.md">Privacy</a> ·
  <a href="https://github.com/mhiro2/nagori/releases">Releases</a>
</p>

<p align="center">
  <img src="./assets/demo-flow.gif" alt="Copy a command, press ⌘⇧V, type kube, and ↩ pastes it into the terminal" width="820" />
</p>
<p align="center"><sub>Copy anywhere → <kbd>⌘⇧V</kbd> → search → <kbd>↩</kbd> pastes it back into the app you were in.</sub></p>

## What you can do

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="./assets/feature-search.png" alt="Searching for deploy finds it in code, a link, a command and the middle of a long note" /><br/>
      <b>Instant partial-match search</b><br/>
      Type part of a word to highlight matches in the list and preview, even
      deep in a long text. Search for なごり to find ナゴリ, or use a single
      kanji.
    </td>
    <td width="50%" valign="top">
      <img src="./assets/feature-privacy.png" alt="A copied config file whose API key is shown as [REDACTED]" /><br/>
      <b>Sensitive content masked by default</b><br/>
      Recognized API keys, tokens and card numbers are redacted before they are
      stored. Recognized one-time codes and anything your password manager marks
      "do not record" are skipped.
    </td>
  </tr>
</table>

### Paste several entries at once

<p align="center">
  <img src="./assets/feature-combine.gif" alt="Three tasks are selected and numbered, their order is reversed, and they are pasted together into a checklist" width="820" />
</p>

With the search box empty, press <kbd>Shift</kbd> + <kbd>↓</kbd> to extend
the selection, or use the row checkboxes. The numbers show the order they are
joined in; check the result, reverse it or change the separator, and press
<kbd>Enter</kbd> to paste it all at once.

### On-device AI actions (macOS)

<p align="center">
  <img src="./assets/feature-ai.gif" alt="Translating an English message into Japanese from the actions menu" width="820" />
</p>

Press <kbd>⌘K</kbd> to translate, summarize, rewrite or explain an entry,
then paste the result or save it as a new entry. AI actions are off by
default and use Apple's on-device models. Your text stays on your Mac.

### Choose a palette layout

<table>
  <tr>
    <td width="43%" valign="top">
      <img src="./assets/layout-standard.png" alt="A list of clips with the selected command in a fixed preview pane" /><br/>
      <b>Standard (default)</b><br/>
      See the selected entry beside the list as you browse.
    </td>
    <td width="57%" valign="top">
      <img src="./assets/feature-preview.gif" alt="A floating preview follows the highlighted row and resizes to fit text, code and a screenshot" /><br/>
      <b>Compact</b><br/>
      Pause on a row to see a floating preview sized to its contents.
      The narrow list stays in place.
    </td>
  </tr>
</table>

Switch layouts in **Settings → Appearance → Palette layout**.
[More about previews](./docs/usage.md#layouts-and-previews).

<sub>Demos use sample entries and simulated apps around the palette.</sub>

<details>
<summary><b>Full feature list</b></summary>

- **History** — text, images and file lists, stored locally in SQLite.
- **Search** — partial matches, kana-insensitive Japanese, single kanji, and the
  matching passage shown in the row.
- **Pins** — keep entries, name them, and fill in `{{field}}` placeholders.
- **Edit before pasting** — change an entry or a result, paste it once or save it.
- **Paste as…** — files, image or plain text, and several entries joined.
- **Keep open** — paste into field after field from one search.
- **Quick actions** — summarize, format JSON, extract tasks, redact secrets; no
  model, no network.
- **On-device AI** (macOS, opt-in) — summarize, translate, rewrite, reformat
  Markdown, extract tasks, explain code.
- **Text in images** (macOS) — extract it, or opt in to search by it.
- **Previews** — thumbnails, zoom and pan, and Quick Look on macOS.
- **Privacy** — secret detection, app and regex denylists, "do not record"
  markers on every platform, retention limits.
- **CLI** — the same history with JSON output, for scripts and AI agents.
- **Updates** — checked in the app, installed only when you click.

How to use them is in [`docs/usage.md`](./docs/usage.md).

</details>

## Install

Download bundles from [GitHub Releases](https://github.com/mhiro2/nagori/releases).
The `nagori` CLI ships inside the desktop bundle — there is one app to
install and update. You can
[check that a bundle was built from this repository](./docs/platforms.md#verifying-a-download).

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

On first launch a small window helps you grant the permission for auto-paste.
Without it Nagori still works: **Enter** copies the entry and you paste it
yourself.

<details>
<summary>Setting up auto-paste</summary>

Click **Allow…** in that window. It opens System Settings and stays beside it
with a checklist.

- **Before macOS 27.3:** Privacy & Security → Accessibility. Drag the Nagori
  icon into the list, or turn its switch on if it is already there.
- **macOS 27.3 and later:** Privacy & Security → System & App Protection
  Override. Click **+** → **Choose App…** and add Nagori, then set the apps it
  may paste into to **Always**, or allow your whole Mac. Apps left out, or set
  to **Ask First**, get a copy only.

You can come back to it from **Settings → General → Auto-paste**, the palette's
⚠ chip, or **Set Up Auto-Paste…** in the menu bar. More in
[`docs/platforms.md`](./docs/platforms.md#macos-notes).

</details>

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

You need a Wayland compositor with `wlr_data_control` or `ext_data_control`
(sway, Hyprland, KDE Plasma 5.27+, river, …). **GNOME Wayland and X11 are not
supported.** Two things differ from the other platforms:

- The global hotkey does not register; open the palette from the tray icon.
- Auto-paste is off by default, so **Enter** copies and you paste yourself.

The reasons, how to opt in to auto-paste, and troubleshooting are in
[`docs/platforms.md`](./docs/platforms.md#linux-requirements).

## Usage

1. Launch Nagori. It runs in the menu bar or system tray.
2. Press <kbd>⌘⇧V</kbd> (<kbd>Ctrl+Shift+V</kbd> on Windows; on Linux, click
   the tray icon) to open the palette, and type to search.
3. Press <kbd>Enter</kbd> to paste the highlighted entry into the app you came
   from. Without auto-paste, it copies the entry and you paste it yourself.

| Key | Action |
| --- | --- |
| <kbd>↑</kbd> / <kbd>↓</kbd> | Move; <kbd>↑</kbd> on the first row opens your pins |
| <kbd>Enter</kbd> | Paste (copy, when auto-paste is off) |
| <kbd>⌘ Enter</kbd> | Copy without pasting |
| <kbd>⌘⇧ Enter</kbd> | Paste as files, image or plain text |
| <kbd>⌘K</kbd> | Actions |
| <kbd>⌘P</kbd> | Pin |
| <kbd>⌘⇧P</kbd> | Keep the palette open |
| <kbd>Shift ↑</kbd> / <kbd>Shift ↓</kbd> | Select several entries |

On Windows and Linux, use <kbd>Ctrl</kbd> for <kbd>⌘</kbd>. All shortcuts, and
how pins, multi-selection and layouts work, are in
[`docs/usage.md`](./docs/usage.md).

### Command line

The `nagori` CLI talks to the running app, so what you add shows up in the
palette at once. **Settings → CLI** controls that connection; commands that only
read, such as `list` and `search`, open the local history directly and work
either way.

```sh
nagori list --limit 10            # recent entries
nagori search "kubectl"           # search the history
nagori paste <id>                 # copy + auto-paste an entry
nagori doctor                     # check the installation
```

Add `--json` for scripts and AI agents. Full reference:
[`docs/cli.md`](./docs/cli.md).

## FAQ

**Where is my data stored?**
`~/Library/Application Support/nagori` (macOS), `%LOCALAPPDATA%\nagori`
(Windows), or `$XDG_DATA_HOME/nagori` (Linux). The OS may also keep app
preferences, caches, and logs in its own platform-specific locations, but your
clipboard history stays in the data directory above.

**Is the database encrypted?**
No. Full-disk encryption (FileVault, BitLocker, LUKS) is the baseline. The files
are readable only by your user, but anything running as you can read them. Keep
the data directory out of synced folders; Nagori warns you if it is inside one.
The reasons, and the settings that keep less history, are in
[`docs/privacy.md`](./docs/privacy.md).

**Do the AI features send my clipboard to the cloud?**
No. They are macOS-only, off by default, and run Apple's on-device models;
Private Cloud Compute is not used. macOS itself downloads the models. Some need
Apple Intelligence; see
[`docs/platforms.md`](./docs/platforms.md#on-device-ai-features-opt-in).

## Documentation

**Using Nagori**

- [`docs/usage.md`](./docs/usage.md) — the palette, shortcuts, pins, multi-selection.
- [`docs/cli.md`](./docs/cli.md) — CLI reference.
- [`docs/privacy.md`](./docs/privacy.md) — what is recorded, redaction, denylists.
- [`docs/platforms.md`](./docs/platforms.md) — compatibility and per-OS notes.

**Working on Nagori**

- [`ARCHITECTURE.md`](./ARCHITECTURE.md) — overview, with one document per subsystem in [`docs/architecture/`](./docs/architecture/).
- [`docs/product.md`](./docs/product.md) — product principles and what is not planned.
- [`docs/threat-model.md`](./docs/threat-model.md) — what Nagori defends against, and what it does not.
- [`docs/ipc.md`](./docs/ipc.md) — IPC envelope and transport.

## License

Licensed under the [MIT License](./LICENSE).
