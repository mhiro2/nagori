# Using Nagori

How the palette works, beyond the basics in the [README](../README.md#usage).
What is recorded and what is not is in [`privacy.md`](./privacy.md); per-OS
requirements are in [`platforms.md`](./platforms.md); the command line is in
[`cli.md`](./cli.md).

## Open, find, paste

The desktop app runs in the menu bar or system tray and registers a global
hotkey: `Cmd+Shift+V` on macOS, `Ctrl+Shift+V` on Windows and Linux. On Linux
Wayland the hotkey cannot be registered, so open the palette from the tray
icon.

The palette opens in the centre of the screen under the pointer. **Settings →
Appearance → Where the palette opens** can change that to the pointer, or to
where you last moved it on that screen. Type
to search, move with the arrow keys, and press **Enter** to paste the
highlighted entry into the app you came from.

When auto-paste is off or not available, **Enter** copies the entry and returns
to that app, where you paste it yourself. The labels and shortcut hints in the
palette always show which of the two will happen.

To move the palette, drag the frame around the search box (or its magnifier).
It stays there until it closes. The next opening follows the setting above, so
choose *Where you last moved it* to keep the place.

## Shortcuts in the palette

On Windows and Linux, `Ctrl` takes the place of `Cmd`, and `Alt` of `Option`.

| Key | Action |
| --- | --- |
| `↑` / `↓`, `Home` / `End` | Move through the list |
| `Ctrl+N` / `Ctrl+P` | Next / previous entry (macOS only) |
| `Enter` | Paste the entry |
| `Cmd+Enter` | Copy without pasting |
| `Cmd+Shift+Enter` | [Choose the format](#formats) to paste |
| `Cmd+K` | Open the actions |
| `Cmd+P` | Pin or unpin |
| `Cmd+Shift+P` | [Keep the palette open](#keep-the-palette-open) |
| `Cmd+E` | Expand the preview |
| `Cmd+Y` | Quick Look (macOS only) |
| `Cmd+J` | Add or remove the entry from the [selection](#several-entries-at-once) |
| `Shift+↑` / `Shift+↓` | Extend the selection |
| `Cmd+Shift+A` | Select all listed entries |
| `Cmd+Backspace` | Delete the entry |
| `Cmd+Option+Backspace` | Clear the history, after a confirmation |
| `Cmd+,` | Open the settings |
| `Escape` | Step back: leave the actions, then the selection, then the expanded preview; otherwise close the palette |

**Settings → Shortcuts → Palette shortcuts** changes, switches off or resets
most of these. The arrows, Enter and Escape always keep their job, and a key
that another action already uses is refused with that action's name.

Right-click a row for the same actions with the mouse.

## Search

- Part of a word is enough, and a single kanji works. Hiragana and katakana
  find each other: なごり finds ナゴリ.
- When the match sits deep in a long entry, the row shows the passage around it
  (the matching line for code) and the preview opens scrolled to it.
- *Search all history* under the results of a quick search looks through
  everything.
- Rows carry what helps to recognise an entry: the language of code (detected
  on the device), a badge for well-known sites (from the host name alone, with
  no network access), and the dimensions and file size of images, with a
  *Screenshot* hint.
- On macOS, *Search text in images* finds screenshots by the text they show. It
  is off by default and runs on the device; see [Text in
  images](./privacy.md#text-in-images-macos).

### Filters

The filter button at the end of the search box narrows the list, with or
without a search text:

- **Date:** today, yesterday, the last 7 or the last 30 days.
- **Type:** text, URL, code, image or files.
- **Source app:** the app an entry was copied from.
- **Pinned:** pinned entries only.

Filters combine. Each one in use is shown below the search box, where you can
remove it alone or clear them all.

## Pins and names

Pinned entries sit in a section above the history. It stays open or folded as
you last left it, and the newest entry stays selected either way. Press **↑**
on the newest entry, or click the section header, to reach the pins.

Give an entry a name and aliases ("PR review request", "shipping address") to
find it by those words. Naming an entry also pins it.

A named pin can hold `{{field}}` placeholders. Fill them in from the actions:
each field is asked once and filled everywhere it appears. The filled text is
pasted or copied without changing the pin and without being saved.

## Edit before pasting

In the actions you can edit an entry, or the result of an action, and paste the
edited text once or update the saved entry with it.

If copying or saving a result fails, the result stays on screen so that you can
try the same button again.

## Formats

An entry can hold more than one format, for example a file that is also an
image. `Cmd+Shift+Enter` opens *Paste as…* to pick *Files*, *Image* or *Plain
text*. With auto-paste off, the same list copies (*Copy as…*).

## Several entries at once

- **Keyboard:** `Shift+↑` / `Shift+↓` grows or shrinks a selection from the
  highlighted row. This works from an empty search box or the focused list;
  with text typed, it selects text in the search box instead.
- **Mouse:** use the checkbox on a hovered row, or **Select** in the
  right-click menu. While rows are selected, a click on a row adds it or takes
  it out, without copying it; its pin button still pins and unpins. Once none
  are left, a click pastes again.

Selected rows are numbered in the order they will be joined, which follows the
list whatever order you picked them in. A dash marks one the joined text leaves
out.

The preview shows the joined text as it will be pasted. In **Compact** it opens
beside the list as soon as you select a joinable row, if there is room.
**Joined text** at the bottom (or `Cmd+E`) toggles it when there is no
permanent preview. Closing it keeps the selection and it stays closed as you
add or remove rows until you clear the selection or reopen it yourself.

In the preview you can reverse the order and pick a new line, blank line or
space as the separator. **Enter** pastes the joined text and
`Cmd+Enter` copies it. Either way the joined text is also saved to the history
as a new entry.

Images, files and masked entries are left out of the joined text. A selection
of only those can be deleted but not joined. If a selected entry is edited,
masked or deleted before you copy or paste, nothing is copied: the palette says
so, and the next press uses the selection as it is now. Up to 100 entries can be
selected.

## Keep the palette open

To fill several input fields from one search, keep the palette open with the
button at the right of the search box, or `Cmd+Shift+P`. It then stays up after
each paste or copy and while you work in other apps, and keeps the search and
the highlighted row. Each paste goes to the app you were in last.

When that app cannot be determined, which is always so on Linux, the entry is
only copied and the palette asks you to paste it.

The hotkey brings an open palette back to the keyboard. Closing it with
**Escape** ends this, and the next opening behaves as usual.

## Layouts and previews

Choose a layout in **Settings → Appearance → Palette layout**.

- **Standard** (default) shows the list and preview side by side. If the
  window is too narrow for both, press `Cmd+E` to open the preview over the list.
- **Compact** shows a narrow list with a floating preview.

In the compact layout the list stays where it is on screen. The preview opens
level with the highlighted row, on the right or, near the right edge of the
screen, on the left, and is as large as its content needs.

- It opens by itself when the pointer or the arrow keys rest on a row, and goes
  shortly after the pointer leaves the palette. Move into it to scroll, mark or
  copy text; it stays while text is marked in it.
- `Cmd+E` or the button at the bottom opens it at once and keeps it open, along
  with the highlighted row, until you press either again or `Escape`. Either
  also closes one that opened by itself.
- The single-item preview stays closed for masked entries, during selection, or
  where neither side of the list has room. `Cmd+E` still opens it; without room
  it covers the list.

The preview shows images with zoom and pan in the expanded view, and the head
and tail of long text. A web address opens in the browser only after you
confirm the host.

Part of the text can be marked with the pointer and copied with `Cmd+C` on macOS
or `Ctrl+C` on Windows and Linux; the header counts the marked characters. New
arrivals leave the selection alone.

## Actions

- **Quick actions** need no model and no network: summarize, format JSON,
  extract tasks, redact secrets.
- **AI actions** (macOS, off by default) use Apple's on-device models:
  summarize, translate, rewrite, reformat Markdown, extract tasks, explain
  code. Turn them on under **Settings → AI**; there is nothing else to choose.
  All but Translate need Apple Intelligence, and Translate needs its languages
  on the Mac (System Settings → General → Language & Region → Translation
  Languages).
- **Text in images** (macOS) extracts the text of a screenshot on the device.

A result is saved to the history only when you ask for it. Linux is an
exception: Nagori cannot recognise its own copies there, so a result that you
copy is recorded like any other copy.

## Managing the history

- **Pause:** switch capture off and on from the menu bar or tray menu, or at
  the bottom of the palette. What you copy meanwhile is not recorded, not even
  after you resume.
- **Capture kinds:** In **Settings → General**, choose which kinds of copied
  content to save, such as text, URLs, or images.
- **Limits:** **Settings → General** sets how many entries to keep, for how
  long, and how much storage they may take. The oldest entries go first, also
  when you lower a limit below what is already saved.
- **Clear:** `Cmd+Option+Backspace` or the tray menu removes the history after a
  confirmation. *Clear non-pinned history on quit* does it each time you quit.
- **Pinned entries stay.** No limit and no clear removes them; delete or unpin
  them yourself.

What deleting does on disk is in
[`privacy.md`](./privacy.md#delete-and-purge-semantics).

## When something goes wrong

- A paste that did not go through and a copy that was skipped each show a
  notice that expands to tell you what to do. The rest of the palette keeps
  working.
- An empty list says why it is empty: nothing copied yet, no match, capture
  paused, or a search error, with a way to reset or retry.
- `nagori doctor` checks the installation. **Settings → Advanced → Platform
  capabilities** shows what this OS supports.
