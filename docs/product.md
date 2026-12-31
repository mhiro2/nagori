# Product principles

What Nagori is for, and what a change must not break. Read this before adding a
feature, a setting, or a new way to paste, delete or record something. The
attacks Nagori does and does not defend against are in
[`threat-model.md`](./threat-model.md); how the code is built is in
[`ARCHITECTURE.md`](../ARCHITECTURE.md).

Nagori is a local clipboard history, fast from the keyboard and complete with
the mouse. It does three things:

1. The latest copy can be pasted at once.
2. An old copy can be found from a fragment of it, Japanese included.
3. A copy that should not be kept is not recorded.

## Principles

The principles are in three groups. When two of them conflict, the earlier
group wins. Within a group there is no order: decide from what the user is
trying to do.

### Always kept

**Clipboard content stays on the machine.** Nothing Nagori records is sent
anywhere, and there is no telemetry. The only request it makes by itself is the
update check, which has a switch. Any other feature that needs the network has
to be off by default and started by the user.

**When in doubt, do not record.** Missing one copy is a smaller harm than
storing a password. A privacy check that keeps failing holds the copy back,
damaged privacy settings stop capture, and a "do not record" marker has no
override.

**Act only on what the user picked.** Act on the entry and the paste target
established for the current action. Never silently substitute another entry,
format or target: if one of them is gone, drop the action and say so. Where a
platform cannot confirm the target (Wayland), pasting for the user is off until
they turn it on.

**AI is asked for, never assumed.** Models are off by default, run on the
device, and see an entry's text only after redaction. A result becomes history
only when the user saves it.

**Refusals are the same on every surface.** What the palette refuses or masks,
the CLI and the daemon refuse or mask too, unless the caller explicitly asks
for the secret. No surface is a way around a privacy rule.

### Reliability

**The copy is the floor.** Pasting for the user is a convenience that needs a
permission or a helper tool. Without it, the entry still lands on the clipboard
and the user pastes. Search, history and the CLI never depend on it.

**Losing history takes a decision.** Pinned entries survive retention and every
clear. Clearing the history from the app always asks first, with no "don't ask
again", and is never bound to a global shortcut; the CLI requires the scope to
be spelled out.

**Say what happened.** A skipped copy, a paste that did not go through and a
stopped capture loop are visible to the user, with what to do next. Something
that is not running must not look healthy, and a partial list must not look
complete.

**Say what a platform cannot do.** A capability that an OS lacks is reported as
unsupported and its controls are hidden or explained. Do not imitate it with
something less reliable.

### Ease of use

**Speed is a feature.** Typing never waits for the previous search, and a slow
job (thumbnails, indexing, retention) never holds up a copy or a keystroke. The
search target is a p95 under 80 ms for the first 50 results at 100k entries.

**One behaviour on every surface.** The palette, the CLI and the daemon give
the same answer to the same request. The CLI is a contract for scripts and
agents: English output, stable JSON and exit codes.

## Interface rules

- Every action works from the keyboard and has a visible way in for the mouse.
  Arrows, Enter and Escape always keep their meaning.
- The cursor starts on the first history entry, below the pins. In the default
  order that is the latest copy, so opening the palette and pressing Enter
  pastes it.
- Nothing moves under a resting pointer or changes the selection by itself. A
  capture that lands while the user is browsing does not change what Enter
  does.
- Text describes what happens for the user, not how it is built: no database,
  index or maintenance vocabulary. A clipboard entry is an *item* or *entry*
  (項目), never a *clip* (クリップ); 「クリップボード」 is the system clipboard.
- Prefer a good default to a setting. A setting that would only let Nagori
  break a promise above is not added.

## Not planned

- X11, and GNOME Wayland as long as it gives background apps no clipboard
  protocol.
- Fetching the title or content of copied URLs, and watching folders.
- Localized CLI output.
- Encrypting the database in the app; full-disk encryption is the baseline. The
  reasoning and what would reopen it are in
  [`architecture/security.md`](./architecture/security.md#security-notes).
