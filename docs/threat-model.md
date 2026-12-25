# Threat model

Who Nagori defends against, who it does not, and which way each check fails.
Use it to decide whether a change needs a defence and whether a finding is a
bug. What users are promised is in [`privacy.md`](./privacy.md); how each
defence works is in [`architecture/security.md`](./architecture/security.md).

## What is protected

| Asset | Why it matters |
|---|---|
| Clipboard content that was never meant to be kept | Passwords, tokens and one-time codes pass through the clipboard. Not storing them is the first line of defence. |
| The stored history, and everything derived from it | Thumbnails, recognized text, search indexes, embeddings and Quick Look files can each reveal an entry, so they follow its sensitivity and its deletion. |
| Where a paste goes | Typing the wrong content into the wrong app can publish a secret. |
| The privacy settings | A lost denylist rule silently widens what is recorded. |
| The IPC token and endpoint | They give access to the whole history. |

The most likely harm is an accident, not an attack: a secret recorded, a paste
into the wrong window, a history copied to a cloud folder. Accidents come
first.

## Who is trusted

| Party | Trust | Consequence |
|---|---|---|
| The user, and any process running as the user | Trusted | It can already read the clipboard, the database, the IPC token and Nagori's memory. No protection is promised; see [Out of scope](#out-of-scope). |
| Administrator / root | Trusted | On Windows the token file deliberately admits administrators. |
| Other users on the same machine | Not trusted | Owner-only files, socket and pipe; the CLI checks who serves the socket before it sends the token. |
| Other machines | Not trusted | There is no TCP listener, and remote named-pipe clients are refused. |
| Clipboard content | Not trusted | Any app or web page can put anything there, with any type label. |
| Metadata on a copy (source tag, extension ID) | Not trusted | It may add an exclusion or a label. It never lifts an exclusion. |
| Nagori's own webviews | Limited | Each window can call only its own commands, so a compromised palette cannot rewrite the privacy rules (it can pause and resume capture) and a compromised Settings window cannot paste. |
| The update feed | Not trusted until verified | A bundle is installed only after its signature checks out and only on a click. |
| The OS and its on-device models | Trusted | macOS downloads and runs the models; Nagori cannot restrict its traffic. |

## Out of scope

Nagori does not promise protection against the threats below. That is not a
reason to remove an existing defence or to reject a cheap one that lowers a
real risk. It is a reason not to add complexity, or steps for the user, for the
sake of these threats alone. Breaking a trust boundary from the table above is
always in scope.

- **Malware or another process running as the user.** Encrypting the database
  with a key the login session unlocks, hiding the token or obfuscating files
  would not stop it.
- **A stolen disk without full-disk encryption.** FileVault, BitLocker or LUKS
  is the baseline.
- **Backups and sync clients the user set up.** Nagori warns when its data
  directory is inside a known sync folder and does no more.
- **A secret nothing identifies.** The detectors are heuristics. A password
  copied from an app with no marker, no rule and no recognizable shape is
  stored. Missing a pattern the detectors claim to know is a bug.
- **What other apps do with the clipboard.** Nagori marks a sensitive item it
  copies back as "do not record", and cannot enforce that. Leaving the mark out
  is a bug.
- **A compromised window using its commands for what they are for.** The
  palette can delete entries, so a confirmation dialog in front of *Clear
  history* guards against a mistyped key, not against the webview. A command
  that can do more than its window needs, or that trusts its arguments, is in
  scope.
- **The database directory on a network share.** File locks are not reliable
  there, so it is unsupported.

## Which way checks fail

A check that protects content or the paste target **fails closed** by default.
A check that only makes something nicer **fails open** and must not stop
capture. The exceptions to the first rule are marked in the table; adding one
needs a reason written down there.

| Situation | Result |
|---|---|
| The stored settings are unreadable or lack a key in `REQUIRED_PRIVACY_KEYS` | Closed: capture does not start |
| Another privacy setting is absent, such as `otp_detection` in a row from an older release | It takes its default, which is the strict one |
| Exclusion markers cannot be read (Windows clipboard locked) | The copy is not stored on that poll and is read again |
| Secure input is on and Accessibility cannot tell which field has the focus | Closed: the copy is dropped, from the first failure on |
| Secure input is off and that query fails once or twice in a row | Exception, open: the other checks still run, so a hiccup does not stall capture |
| It fails a third time in a row | Closed: copies are held until it answers again, then examined |
| The frontmost app cannot be determined (always so on Wayland) | Exception, open: the copy has no source app, so an app rule cannot match it. The other checks still run |
| Paste target changed, unknown or not allowed | The copy stays on the clipboard, no key is sent |
| Clipboard changed, or cannot be checked, before the keystroke | Closed: no key is sent. Exception: Wayland can never check it and pastes unchecked, which is one reason auto-paste is off there by default |
| A clear on quit did not finish | It is finished before any history is shown or recorded |
| Privacy rules changed since an entry was embedded or its image was read | The derived data is dropped. It is rebuilt under the new rules for entries that may still be read; an image already masked stays masked |
| Image header, extension name, source icon or match excerpt unavailable | Open: the entry is kept without it |

## Residual risks

Known gaps in defences that are in scope. Narrowing one is welcome; do not
describe one as closed.

- **The source app can be wrong.** It is the app in front when Nagori polls, so
  a switch between the copy and the poll credits the copy to the wrong app, and
  a rule for the right one does not match. Exclusion markers do not depend on
  it. See [Order matters](./architecture/capture.md#order-matters).
- **Accessibility can fail briefly.** The first two failures in a row do not
  hold a copy, as the table above says. See [Password
  fields](./architecture/capture.md#password-fields).
- **Chromium's source tag arrives after the text.** Nagori waits for it once,
  for a moment, when an extension is excluded. A slower tag is missed, and the
  exclusion with it. See [Browser
  extensions](./architecture/capture.md#browser-extensions-macos).
- **A paste is checked just before it is sent, not as it lands.** Another app
  can take the focus or the clipboard in that moment. See [Publish-then-paste
  atomicity](./architecture/platform.md#publish-then-paste-atomicity).
- **Deletion is not instant everywhere.** An active reader can delay the WAL
  truncation, and a Quick Look file is removed on a best-effort basis. See
  [Leaving nothing behind](./architecture/storage.md#leaving-nothing-behind)
  and [Quick Look](./architecture/desktop.md#quick-look-macos).

## Rules for changes

- A new way to store, show or export entry content applies the sensitivity
  check again at that point. Do not rely on an earlier one.
- A new derived copy of the content is deleted by every path that deletes the
  entry, including *Clear history* and clear on quit.
- Content that is refused is never logged, in full or in part. Log its type,
  size and reason.
- Parsing clipboard bytes needs a bound on input size and on decoded size, and
  the type comes from the bytes, not from the label.
- A new command is granted to the one window that needs it.
- A privacy setting added later defaults to its strictest value when it is
  absent.
