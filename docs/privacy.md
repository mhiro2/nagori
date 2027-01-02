# Privacy and security

Nagori is local-first: capture, search, redaction, and Quick actions
all run in your process. The daemon's only background network call
is the update-availability probe against GitHub Releases, and it
runs only while **Settings → Advanced → Updates → Check for updates
automatically** is on (default: on). Turn that toggle off to keep
the daemon fully offline — with one caveat: the opt-in, macOS-only AI
and semantic-search features run their inference on-device but depend
on OS-managed Apple model downloads that the daemon cannot suppress.
Both are off by default; see [AI actions and on-device
models](#ai-actions-and-on-device-models-macos) for the full
contract.

## Data at rest

- The SQLite database, search index, and per-launch IPC token live
  under `$XDG_DATA_HOME/nagori` (Linux), `~/Library/Application
  Support/nagori` (macOS), or `%LOCALAPPDATA%\nagori` (Windows).
- The DB file itself is forced to `0600` and its parent directory
  to `0700` on macOS / Linux; on Windows the path inherits the
  default NTFS DACL from `%LOCALAPPDATA%`, which already restricts
  read access to your account.
- **The DB is not encrypted at rest, and app-level encryption is
  intentionally deferred.** Permission bits keep other local users out,
  but they do not defend against anything running as your user (backups,
  cloud-sync clients, malware). **Full-disk encryption (FileVault /
  BitLocker / LUKS) is the recommended at-rest baseline.**
- If your data directory is inside a synced folder, the plaintext history
  is copied to the cloud. Move it out (or exclude `nagori/` from syncing).
  Nagori detects the common sync folders (iCloud Drive, Dropbox, OneDrive,
  Google Drive, …) and warns you in **Settings → Privacy**; `nagori doctor`
  also reports it (`data_dir_sync_warning`) when it inspects the database
  directly (the local / `--db` arm).
- SQLCipher / OS-keystore encryption is **not implemented and is deferred
  past 1.0 by design**, not a checkbox left unticked. An OS-keystore key
  would protect a stolen powered-off disk, a plaintext backup, or a sync
  copy — but not a same-user attacker (the key unlocks for your login and
  a running Nagori already exposes the decrypted data), so it adds little
  over full-disk encryption. Encrypting only some columns is worse: the
  search index would still hold your text in the clear. The full rationale
  and the conditions that would reopen the decision are in
  [`architecture/security.md`](./architecture/security.md#security-notes).

## Secret redaction

- A built-in classifier flags API keys, `password` / `token` / `secret` /
  `api_key` assignments (including quoted JSON or YAML keys such as
  `{"password": "…"}`), JWTs, PEM private-key
  blocks (BEGIN-only is enough), AWS access keys, GitHub tokens,
  credit-card numbers (13–19 digits with a card network's issuer
  prefix and a valid Luhn check digit, which keeps most timestamps and
  long IDs from being mistaken for cards), OTP-style 6–8 digit bodies, and
  the source app's bundle id against the password-manager list.
- **Settings → Privacy → Detect one-time codes** (default: on) controls the
  OTP check: when on, a clip whose entire trimmed body is a 6–8 digit run is
  flagged as a one-time code and never stored, whatever the secret handling
  below (`Store as is` included). An 8-digit
  `YYYYMMDD` date such as `20260923` is not treated as a code and is stored
  as-is, so a real code that happens to read as a date is stored as-is too
  (about 0.07% of 8-digit codes). When off, that check is skipped and such
  a clip is classified on its other signals only — typically `Public`,
  stored as-is. Turning it off does not affect the other detectors above.
- **Settings → Privacy → When detected** decides what a match leaves behind. The
  default is `Store masked`: matched clips land in SQLite with the secret replaced by `[REDACTED]`
  (a credit-card number keeps its last four digits, e.g.
  `[REDACTED ••••1111]`, so you can still tell which card it was),
  and the content hash, normalized text, and search tokens are all
  recomputed from the scrubbed form. `Don't store` keeps nothing, and
  switching to `Store as is` requires an explicit in-app confirmation
  because the durable copy then keeps the raw bytes (the list and the
  preview still mask it).
- Under `Store masked`, if redaction would leave nothing but
  `[REDACTED]` markers — a bare token, or a `token = …` line fully
  consumed by the detector — the clip is **not** stored at all rather
  than saved as a zero-information row. (Image and file-list clips are
  exempt and always persist as before. A clip that is only a credit-card
  number is stored as its masked marker, so it is not dropped either.)
  The palette shows a dismissible notice that the copy was not saved;
  `nagori add` returns an error instead. Either way the drop is recorded in the audit
  log, so the 90-day audit trail still shows that *something* was copied
  and refused, even though nothing is left to inspect.
- `Store masked` rewrites *new* captures only. Pre-existing
  rows, the SQLite freelist, and any backup still carry the
  original bytes — delete the affected rows, run
  `PRAGMA wal_checkpoint(TRUNCATE)` (or stop the daemon) so the
  `nagori.sqlite-wal` sidecar gets folded back into the main file,
  then `VACUUM` if you need a clean DB. The same checkpoint step
  is what your backup tooling needs before snapshotting the data
  directory, otherwise the copy silently loses the last-N captures
  that haven't been written through yet.
- Not detected: a password on its own, vendor keys without a telling name beside
  them, and personal details such as names, addresses, phone numbers and email
  addresses. The settings page lists what is and is not covered.
- Text recognised in an image is checked too, but the choice above does not
  apply to it: the image stays in the history, masked as a secret, also under
  `Don't store`.
- Up to v0.7.0 a separate **Never store sensitive information** switch sat
  above this choice. A history that had it on is moved to `Don't store` on
  upgrade, whatever was picked underneath.

Excluding an app or a pattern applies to new copies and does not delete what is
already in the history.

## Delete and purge semantics

Nagori separates "hide this entry from history" from "physically reclaim the
row" so the interactive Delete path can stay responsive without pretending
that every byte disappeared immediately:

- Normal **Delete** tombstones `Public`, `Unknown`, and `Private` rows. They
  stop appearing in list/search/copy surfaces immediately, and search rows are
  removed, but the entry row and representation payloads remain until
  maintenance purges tombstones.
- `Secret` rows are always hard-deleted immediately. A tombstone would keep raw
  or redacted secret payloads, representation blobs, thumbnails, and embeddings
  on disk until the next maintenance sweep.
- **Settings → Privacy → Delete entries permanently** makes normal Delete use
  the immediate hard-delete path for every sensitivity level.
- **Settings → Privacy → Erase deleted items from disk** physically removes all
  tombstoned rows on demand. The maintenance loop runs the same purge
  periodically.
- Clear-on-quit, retention-by-age, retention-by-count, and total-byte-budget
  eviction are hard-delete paths. They cascade through representations,
  FTS/trigram/ngram rows, thumbnails, and semantic embeddings and then truncate
  the WAL when rows were removed.
- Clear-on-quit applies to every process that owns the history: quitting the
  desktop app, and stopping the standalone daemon (`nagori daemon stop`,
  SIGTERM, or Ctrl-C). If the purge cannot finish while the process exits —
  it timed out, or the process was killed — a marker file beside the database
  records it, and whichever of the app, the daemon, or a direct CLI command
  opens the history next finishes the purge before showing or recording
  anything.
- The full-text and trigram indexes delete with FTS5's `secure-delete` option,
  so a removed entry's words and character fragments are rewritten out of the
  index's own storage rather than left behind a delete marker. Databases
  created before this option was enabled have their full-text index rebuilt
  once on upgrade, which drops tokens that earlier deletes had left in place.
  The trigram index has used it since it was added.
- **Clear history** is two-phase, because a hard delete of a large history takes
  minutes and nothing would leave the palette until it committed. It tombstones
  every non-pinned row (hard-deleting `Secret` rows on the spot) so the history
  is out of every view immediately, then kicks the maintenance loop, whose
  purge runs the same cascade + WAL truncate seconds later. The window between
  the two is the only difference from the paths above: the bodies sit on disk,
  unreachable through the app, until that purge lands. It is asked for first —
  a confirmation dialog always stands in front of both the palette chord (⌘⌥⌫)
  and the tray item.
- `nagori clear --all` with no Nagori running has nobody to purge after it, so it
  hard-deletes on the spot: every non-pinned entry and every already deleted one
  is out of the database when the command returns.

## App denylist

The privacy panel exposes two controls under
**Settings → Privacy → Apps to exclude**:

### Block password managers (preset, default ON)

A bundled list of exact app identifiers. Captures whose source app
matches any entry are classified as `Blocked` and never written to
history. The toggle is on by default and is recommended unless you
actively need to copy from a password manager via the clipboard.

The preset is fixed (not user-editable). Current entries:

- macOS bundle IDs:
  - `com.1password.1password` — 1Password 8 / Setapp
  - `com.agilebits.onepassword7` — 1Password 7
  - `com.agilebits.onepassword4` — 1Password (legacy)
  - `com.bitwarden.desktop` — Bitwarden desktop
  - `org.keepassxc.keepassxc` — KeePassXC
  - `com.apple.Passwords` — Apple Passwords
- Windows executable basename (case-insensitive, no `.exe`):
  - `1password`, `bitwarden`, `keepassxc`

The Windows side matches the executable basename so MSIX / `Program
Files (x86)` path variants resolve to the same rule without
per-install normalisation. Linux desktop sessions that cannot
expose the frontmost app (Wayland on most compositors) disable the
denylist UI entirely and surface a banner — per-app blocking would
silently match nothing there.

Tracking the full universe of password managers would be a
moving-target maintenance burden, so the preset only covers the
clients we can confidently pin with stable identifiers. For
anything outside the list — Dashlane, LastPass desktop, Enpass, an
internal tool you want to exclude — use **Apps to exclude** below.
Browser extensions are covered separately; see the next section.

### Password-manager browser extensions (macOS)

A browser extension copies from inside the browser, so the source app
is the browser itself. Blocking the browser's bundle ID would drop
every ordinary copy from it too, and a separate browser profile does
not help: all profiles share the same bundle ID.

On macOS, Chrome and other Chromium-based browsers tag a copy made by a
page or extension with the URL of the page it was made in
(`org.chromium.source-url`) — for an extension's own popup, its
`chrome-extension://` address. When that URL is the origin of one of the
extensions below, nagori skips the copy the same way it skips an owner
marker: normally **before reading the clipboard body**, and, when the tag
arrives only after nagori has read the body, by discarding that body
unstored. Neither the URL nor the extension ID is stored, indexed or
logged (other extensions' copies are named after the extension, see
below). The skip is audited as
`capture_skipped` (`password_manager_extension`), and the palette's
status bar says the last copy came from a password-manager extension.

Every listed extension is covered while **Block password managers** is
on, including LastPass, whose desktop app the preset does not list.
Turning it off stops this check; a copy that carries a "do not record"
marker is still skipped. A bundle-ID rule for the 1Password or Bitwarden
desktop app set outside Settings keeps that manager's extension covered,
but a pattern in **Apps to exclude** does not.

| Extension (Chrome Web Store ID) | Copy made from | Status |
|---|---|---|
| Bitwarden (`nngceckbapebfimnlniiiahkandclblb`) | Extension popup | Skipped (checked on a real device) |
| 1Password (`aeblfdkhhhdcdjpifhhbdiojplfjncoa`) | Extension popup | Listed, not yet checked on a real device |
| LastPass (`hdokiejnpimakedhajhdlcegeplioahd`) | Extension popup | Listed, not yet checked on a real device |
| Any | In-page autofill menu, context menu, extension page in a tab | Not yet checked. A menu drawn inside a web page is tagged with that page's URL, so a copy from it is recorded as a Chrome copy |
| Any | The manager's web vault (an ordinary web page) | Recorded as a Chrome copy, by design |

Not covered:

- A copy whose tag is missing or names an ordinary web page. nagori does
  not guess: it records the copy as coming from the browser and runs the
  usual secret detection on it. Chrome writes the tag just after the copied
  text, so when the tag is missing nagori waits a few milliseconds for it
  before deciding; a browser that is slower than that is not covered.
- Builds of these extensions from other stores (such as Microsoft Edge
  Add-ons, which use different IDs), other password-manager extensions,
  and browsers that do not set the tag (Safari, Firefox).
- Windows and Linux.

Pages can write the tag too, so it can only add exclusions: a forged tag
can make nagori skip a copy, never record one it would otherwise skip.
Where a copy is not covered, pause capture from the tray or settings
before copying a secret. For 1Password or Bitwarden you can also copy it
from the desktop app, which the preset blocks.

### Copies from other browser extensions (macOS)

A copy from an extension that is not skipped — any other extension, or
a password manager's while **Block password managers** is off — is shown
under the extension's name, followed by the browser's: for example
`Clipper Extension (Google Chrome)`. In the palette's app filter it is
listed under that name too, apart from the browser's other copies. This works in
Chrome (and its Beta, Dev and Canary channels), Chromium, Brave, Edge,
Vivaldi and Arc, and only while one of them is the frontmost app; nagori
does not read the tag for naming anywhere else.

Only the stored name changes, and only after the copy has passed the
app rules: the rules, **Apps to exclude** patterns included, judge the browser itself,
and the entry keeps the browser's bundle ID and icon. Because the stored
name still contains the browser's name, a rule you add later that
matches the browser also matches these copies. If nagori sees a
different app in front when it reads the copy than when it noticed it,
the copy is not renamed.

The password managers above are named from nagori's list. Any other
extension is named from the `manifest.json` of the newest installed
version nagori finds in that browser's profile folders under
`~/Library/Application Support`; nagori reads that file and, for a
localized name, the extension's default-locale `messages.json`, skips
links it meets inside the browser's folder, and reads nothing else.
Nothing is cached. The lookup runs after the clipboard read and nagori
waits at most 50 ms for it. Naming is best effort: when
the name is not found in time, or Chrome writes the tag only after
nagori has read the copy, the copy keeps the browser's name. A copy from a web page also keeps the
browser's name: nagori does not record the page's URL or domain.

The tag can be forged, so the name is a label, not proof of origin.

### Apps to exclude (free-text substring, default empty)

Settings shows this list folded to its entry count (or *None*); **Edit**
opens it. One pattern per line. A capture is dropped when its source-app
name, bundle ID, or executable path contains the line as a
case-insensitive substring. Patterns are independent from the
preset — disabling the toggle does not remove user-entered
patterns, and vice versa.

These patterns are the right place for:

- Password managers not in the bundled preset (Dashlane, LastPass,
  Enpass, …).
- Internal / company tools you do not want clipped to history.
- A browser you only use for credentials. Matching its bundle ID
  drops every copy from that browser, whatever the profile.

## Owner exclusion markers (all platforms, always on)

Independently of the denylist, nagori honours the markers a clipboard owner
sets to declare "do not record this in history". On macOS these are the
[nspasteboard.org](https://nspasteboard.org) convention types:

- `org.nspasteboard.ConcealedType` — a secret (set by password managers
  such as 1Password / KeePassXC when you copy a credential).
- `org.nspasteboard.TransientType` — a throwaway value not meant to
  outlive the current paste.
- `org.nspasteboard.AutoGeneratedType` — content the app put on the
  clipboard by itself rather than because you copied something.

nagori also honours the older types that some apps still set instead of the
nspasteboard.org ones, matching the defaults Maccy ships: the 1Password
(`com.agilebits.onepassword`) and KeeWeb (`net.antelle.keeweb`) types count
as secrets, and `de.petermaurer.TransientPasteboardType`,
`com.typeit4me.clipping` and `Pasteboard generator type` (text expanders
passing a snippet through the clipboard) count as throwaway values.


When either marker is present, the capture is skipped: on macOS the adapter
probes for the marker **before reading the clipboard body**, so a marked
secret is normally never read at all, and **re-checks after the read** so a
marker that races in mid-publish still discards the just-read body without
storing it. The skip is audited as `capture_skipped` (`concealed_marker` /
`transient_marker`); when both markers are present, the concealed one wins.

If the clipboard changes while it is being read, on macOS or Windows, nothing
from that read is stored, since its text and its marker could come from two
different copies. The newest copy is read again at the next check.

This is **always on and has no setting**. The marker is the source app's
explicit non-persistence contract — exposing a toggle would only let nagori
break that contract — which is the same reasoning behind the unconditional
secure-text-field guard. The denylist and secret classifier still run as
independent additional layers for apps that do not set a marker.

Other platforms have analogous conventions, and nagori honours them on the
same always-on skip path:

- **Windows** — the `Clipboard Viewer Ignore` format (the long-standing
  convention password managers like KeePass set), Microsoft's
  `ExcludeClipboardContentFromMonitorProcessing` format, and
  `CanIncludeInClipboardHistory` set to `0`. If the clipboard stays locked
  while nagori checks for these markers, the clip is not stored on that poll
  and is checked again on the next one.
- **Linux (Wayland)** — KDE's `x-kde-passwordManagerHint` offer, set by
  KeePassXC / KWallet and other Plasma-aware apps.

These are secret markers (there is no transient analogue), so they are
treated like `ConcealedType`: the marked clip is skipped without its body
being read. The skip is audited the same way (`capture_skipped` with
`concealed_marker`).

nagori sets the same markers when it puts a `Secret` or `Private` item back
on the clipboard: `org.nspasteboard.ConcealedType` on macOS,
`ExcludeClipboardContentFromMonitorProcessing` plus
`CanIncludeInClipboardHistory` and `CanUploadToCloudClipboard` set to `0` on
Windows, and `x-kde-passwordManagerHint` on Wayland. Other clipboard managers,
Windows clipboard history and the Windows cloud clipboard therefore do not
keep an item nagori itself treats as sensitive. Other items are copied back
unmarked. The same goes for text that is not in the history, such as an edited
copy, a filled-in template or the result of an action: it is copied as it is,
and marked if nagori would mask or refuse to record it. For a selected
part of a result or of the editor's text, the whole text counts too: a password
copied out of `password=…` is marked.

## Password fields (macOS, always on)

When nagori notices a new copy, it first checks whether a password field has
focus. If so, the copy is not recorded, also not after you leave the field; the
skip is audited as `capture_skipped` (`secure_field`). The check runs at the
next clipboard poll, so a field you have already left by then is not seen.

- In an app nagori may control, it asks that app whether the focused field is a
  password field. If the app keeps failing to answer, copies are held back from
  the third failure on until one does.
- In any other app — no permission given, or on macOS 27.3 and later an app you
  did not allow — it checks whether the system's secure keyboard input is on.
  macOS password fields and the browsers turn it on while a password field has
  focus. This needs no permission, so history works the same with or without
  it, and nagori does not query the app itself.

Secure keyboard input is one switch for the whole session. An app can hold it
for longer than a password entry, such as Terminal with **Secure Keyboard
Entry** on; until it lets go, copies in apps nagori may not control are not
recorded. Allow the app for nagori to have its fields checked directly. A
password field that is announced neither way cannot be recognised.

## What was copied before nagori started

Whatever is on the clipboard when nagori starts was copied while it was not
running, so it is **not** recorded. nagori only notes it so the first copy
you make afterwards is recognised as new; the clipboard itself is left as it
is, and you can still paste it as usual.

## Pausing capture

While capture is paused from the tray or settings, nagori does not read the
clipboard at all. When capture resumes, whatever is on the clipboard at that
moment was copied during the pause, so it is **not** recorded. This holds
when the app was started paused too, and a clip that was being read at the instant you paused is dropped
too. Recording picks up again with the first copy nagori sees after its
first clipboard poll following the resume; a copy made in the fraction of a
second between resuming and that poll is treated as part of the pause.

## User regex denylist

The privacy panel accepts user-defined patterns under
**Settings → Privacy → Patterns to exclude**. Anything that matches is
classified as `Blocked` and refused storage entirely.

To keep a hostile or accidentally pathological rule from wedging the
daemon, each entry is gated by the limits enforced in
`nagori-core::policy::compile_user_regex`:

- **256 bytes** per pattern (`MAX_USER_REGEX_LEN`).
- **3 levels** of unescaped parenthesis nesting
  (`MAX_USER_REGEX_NESTING`) — `\(` and `\)` don't count, so
  literal brackets are fine.
- **256 KiB** compiled NFA budget and **1 MiB** lazy-DFA cache per
  pattern (`size_limit` / `dfa_size_limit` on `RegexBuilder`).
- **128 patterns** in total (`MAX_USER_REGEX_COUNT`) — each pattern
  runs against every capture, so the count is capped both when
  settings are saved and again when the classifier is built, so no
  list that bypassed validation can defeat the per-pattern limits in
  aggregate.

If a rule trips a limit, the Settings UI surfaces the offending
line with a fix hint ("split across multiple lines", "flatten the
groups", …) instead of a generic save failure. Split complex
intents into multiple lines rather than nesting groups — the
denylist is an `OR` of every line.

## Damaged settings stop capture

Your privacy choices — the app denylist, the regex denylist, which
content kinds are captured, whether capture is on at all, whether the
CLI endpoint is served, how long history is kept, whether it is cleared
on quit, whether deletes are permanent, how secrets are handled, whether
sensitive captures are blocked outright, and whether the updater probes
on launch — are read strictly. If the stored settings are missing any of
them, or carry a denylist rule this build cannot read, nagori refuses
the whole settings read instead of filling in a default.

That is deliberate. For these, a default is the *more permissive*
choice: an absent denylist means nothing is blocked, an absent capture
list means every kind is captured. Loading the rest and quietly dropping
the unreadable part would leave you copying from an app you had blocked
with nothing to tell you the rule had stopped applying.

OTP detection is the exception: settings saved before it existed load
with detection on, which is the stricter choice.

When the read is refused, capture does not start: the daemon refuses to
launch and the desktop app leaves its startup gate closed and reports
the failure (`nagori doctor` shows it under `startup`). Fix or reset the
settings and capture resumes.

## Preview thumbnails and external URL open

- The preview the compact layout opens by itself only reads the local history.
  It never opens for a masked or blocked entry, closes when its entry becomes
  one, and by itself opens no address, fetches nothing and leaves the clipboard
  alone.
- Image entries get a 512px cached thumbnail under
  `entry_thumbnails` so the preview pane stays responsive on
  multi-megabyte screenshots. File lists that carried an image
  render alongside the file URLs (e.g. a presentation copied from
  Finder) reuse the same thumbnail cache for that accompanying
  image. Generation is gated by sensitivity —
  the daemon refuses to derive a thumbnail for `Private`, `Secret`,
  or `Blocked` entries, so image bytes from those entries never
  leak into the cached preview surface. When a later copy of the same
  content raises an entry's sensitivity (for example, a newly added
  denylist rule now marks it `Secret`), the thumbnail made while it was
  public is deleted in the same transaction, and so is its semantic
  embedding once it reaches `Secret` or `Blocked`. The table is a regenerable
  cache: an LRU sweep bounded by `max_thumbnail_total_bytes`
  (default 64 MiB) evicts cold rows, and `ON DELETE CASCADE`
  removes the thumbnail whenever the source entry is deleted.
- Quick Look (macOS Cmd+Y) materialises the previewed `Public` entry to
  a plaintext temp file under
  `std::env::temp_dir()/nagori-preview/<entry_id>.<content tag>.<ext>` so
  the OS preview generator can read it. That cache is scrubbed at every
  history-erasure point: the whole directory is wiped at app launch, a
  delete or an edit in the app removes the entry's file, and **Clear
  history** / **clear-on-quit** purge the directory. After a delete from
  the CLI or by retention, or when an entry turns private or secret, the
  app removes the file in a follow-up pass, so it can remain briefly. A
  Quick Look panel that is already open keeps showing what it loaded. A file that cannot be removed is retried on a
  later pass or at the next launch. The files are regenerated on demand
  on the next preview, so the scrub is lossless.
- The "open URL in browser" action from the expanded preview is
  also gated to `Public` entries with an `https` / `http` scheme,
  and the desktop pops a confirm dialog that shows the resolved host
  (with a punycode badge when the displayed Unicode host differs
  from its ASCII form) before invoking the OS shell handler. Other
  schemes — `file://`, `javascript:`, `data:`, custom protocol
  handlers — are refused without a prompt.

## Quick actions and network

- Quick actions (Format JSON, Extract tasks, Redact secrets,
  Summarize first sentence) run entirely on-device against the
  rule-based runner — they never touch a language model and no
  remote provider is dispatched.
- The runner re-applies the secret scrubber to its input as a
  defence-in-depth pass (`AiInputPolicy::require_redaction`) so a
  result block can never contain a token the classifier already
  flagged on the source entry. The same redaction pass guards the
  model-backed AI actions described below.
- The daemon's only Nagori-initiated background outbound network use
  is the update-availability probe against GitHub Releases. **Settings →
  Advanced → Updates → Check for updates automatically** controls
  it; turning it off keeps Nagori's own outbound traffic off (the same
  toggle gates both the desktop startup probe and the
  `latest_version` lookup that `nagori doctor` shows). With the AI and
  semantic toggles also off, that leaves the daemon fully offline; the
  opt-in AI features rely on OS-managed Apple downloads the daemon
  cannot suppress (see [AI actions and on-device
  models](#ai-actions-and-on-device-models-macos)). The manual
  **Check for updates now** button bypasses this toggle by design —
  it is an explicit user action and always reaches the network when
  pressed. **Install and restart** downloads the update bundle from
  GitHub Releases only when you click it.
- `nagori doctor` prints `auto_update_check` so operators can
  confirm at a glance whether anything is allowed to reach the
  network.
- Clipboard bodies are never written to logs — only metadata
  (declared MIME, detected MIME, byte counts, sensitivity verdict)
  shows up in tracing output.
- Panics are reported by location only. Release builds print and log
  `panicked at <file>:<line>:<column>` without the panic message, and the
  daemon health report and `nagori doctor` record the same, because a
  panic message can quote whatever value was at hand, clipboard text
  included.

## AI actions and on-device models (macOS)

The model-backed AI actions (Summarize, Translate, Rewrite, Format
Markdown, Extract tasks, Explain code) and semantic search are
**macOS-only and opt-in**. They are wired to Apple's on-device
frameworks — Foundation Models / Apple Intelligence for text generation,
the Translation framework for Translate, and `NLContextualEmbedding` for
semantic search. Both switches default to off: the AI master toggle
(`ai.enabled`) and the separate semantic index toggle
(`ai.semantic_index_enabled`). Turning the index on builds it, but no
search in the palette or the CLI uses it yet. On other platforms no AI
engine is wired, so the actions report a capability mismatch and the
quick actions above keep working unchanged.

### Inference is on-device; the path is not Private Cloud Compute

- All inference runs on-device through Apple's local frameworks. The
  Apple backend pins `AiInputPolicy::allow_remote = false`, so no
  clipboard text is sent to a remote inference API and there is no
  remote-provider fallback on this path.
- **Private Cloud Compute is not used.** The text path drives only the
  on-device `SystemLanguageModel.default`; if that model cannot serve a
  request it errors locally rather than offloading the prompt to
  Apple's server-side models.
- The input-policy pipeline (`require_redaction`, the secret/blocked
  sensitivity rules, and the ~3,500-token budget that refuses
  oversized input instead of letting the model silently truncate)
  runs **before** any model sees the text, exactly as it does for the
  rule-based quick actions.

### Prompts stay local; model assets are downloaded by the OS

- Your prompts and the clipboard text they carry stay on-device.
- The **models and language assets** are downloaded and managed by
  macOS, not by Nagori: Apple Intelligence downloads its text model,
  the translation languages are downloaded by you in System Settings, and `NLContextualEmbedding` downloads its
  embedding assets on first use. Those downloads are OS-driven, reach
  Apple's servers, and are outside Nagori's control.
- The **Settings → Advanced → Updates → Check for updates
  automatically** toggle gates only Nagori's own GitHub release probe.
  It does **not** suppress these OS-level model / asset downloads or
  any other Apple Intelligence background traffic — the AI and
  Translate features inherently rely on OS services that can talk to
  Apple, and that cannot be fully disabled from inside Nagori. Leave
  the AI toggles off if you need the daemon to stay fully offline.

### Translation framework telemetry

Apple may collect **usage and performance metrics** for the
Translation framework — bundle identifier, language pair, and similar
operational signals, **not** the text being translated. This is Apple
platform behaviour that Nagori cannot opt out of on the user's behalf;
it applies whenever the Translate action runs.

### Text in images (macOS)

**Search text in images** (Settings → AI, off by default) and the action
panel's **Extract text** read the text in image entries with the macOS
Vision framework, on this device; no image or text leaves it, and the
setting is independent of the Apple Intelligence toggle. The recognized
text is stored in the same SQLite database (`entry_text_recognition`) and
indexed for search, with the same at-rest posture as the rest of your
history.

Recognized text goes through the same classifier as a copied clip, and
the text and the picture are protected separately:

- **The text.** When the recognized text reads as secret or private (the
  built-in detectors plus your `regex_denylist`), each line is redacted
  before it is stored, indexed, or shown, so a key visible in a
  screenshot is not searchable or copyable from its text.
- **The picture.** Redacting the text does not remove what the picture
  shows, so the image entry's sensitivity is raised with it — also when
  **Extract text** runs with **Search text in images** off: it is then
  masked like any private or secret entry — no thumbnail or inline
  preview, and deleting it erases it at once.

Images that are already masked (private or secret) are never read.
Stored text remembers the privacy rules it was checked under: editing
your `regex_denylist` or the other content rules takes the old text out
of the search at once, and the images are read again under the new rules.
Turning **Search text in images** off stops the background reading and takes
every recognized text out of the search at once. The text is then erased from
the database and the search index (including the write-ahead log) in the
background, which can take a while for thousands of images;
**Extract text** still works while it is
off, but then shows the text without storing it. A recognition row is
removed with its image.

### Semantic index data at rest

When the semantic index toggle is on, embeddings are computed
on-device and the resulting float32 vectors are stored locally in the
same SQLite database as the rest of your history (`entry_embeddings`,
keyed by `entry_id`). They inherit the same at-rest posture as
everything else in the DB — restrictive filesystem permissions,
**not** encrypted at rest — so the [Data at rest](#data-at-rest)
guidance applies to them too.

The index is sensitivity-aware about *what* it embeds. **Secret**
entries are never embedded — even under `StoreFull`, a secret's raw
body is never handed to the embedding model — so no Secret-derived
vector is ever produced or stored. **Private** entries are embedded
only after the same redaction that gates AI input shaping
(built-in detectors plus your `regex_denylist`), so private content is
not sent to the model verbatim. **Public** / unclassified bodies are
embedded as-is — but the capture-time classification is not the last
word: before each entry is embedded, its stored text is re-checked
against the *current* policy, so a `regex_denylist` or app-denylist
rule you add later still applies to history that was classified
Public when it was captured. An entry the current policy would treat
as Secret or Blocked is refused (and any vector it already had is
deleted) rather than embedded.

Policy changes also invalidate the index as a whole: the settings
that decide what may reach the model (`regex_denylist`, the app
denylist, OTP detection) are fingerprinted
and stored with the vectors. Editing any of them deletes the stored
vectors immediately — even while the index is disabled or the
embedding model is unavailable — and the index is rebuilt under the
new policy the next time indexing can run, with every entry
re-checked as above. *Rebuild index* remains available as a manual
control, and a rebuild is likewise re-checked against the current
policy rather than replaying old classifications.

The vector follows the entry's lifecycle the same way the rest of the
row does. A per-entry delete is a **soft delete**: the entry (and its
vector) stays in the file, filtered out of search results. A retention
sweep (count / age / size cap) and clear-on-quit are **hard deletes**:
`ON DELETE CASCADE` drops the vector — along with the body, blobs, and
search index — in the same transaction, so the content is physically
removed from the live database rather than tombstoned. *Clear history*
reaches the same end state one step later: it tombstones, and the purge
it kicks runs that cascade seconds afterwards. So a vector persists at
rest only after an *ordinary per-entry delete*; if
you need a soft-deleted entry's bytes gone immediately, enable
**Delete entries permanently** before deleting or run **Purge deleted
entries now** after deleting. Freed pages can still be recovered from
the raw file or a backup until reused or `VACUUM`ed — see [Data at
rest](#data-at-rest) — which is why full-disk encryption remains the
recommended at-rest protection.

What happens to the stored vectors, by action:

| Action | Stored vectors |
|---|---|
| Turn the semantic index off | Indexing and semantic queries stop, but the vectors already stored **stay in the database** until one of the actions below removes them. Turning the index back on reuses them while the model and policy still match. |
| Change the privacy policy (`regex_denylist`, app denylist, OTP detection) | Every vector is deleted at once, even while the index is off, and the index is rebuilt under the new policy the next time it runs. |
| Change the embedding model (identifier, revision, or dimension) | Cleared and rebuilt when the index next runs, rather than mixing incompatible embedding spaces. |
| *Rebuild index* (index on) | Cleared and re-embedded, each entry re-checked against the current policy. |
| Delete an entry | Kept with the tombstone until the maintenance purge or **Purge deleted entries now**; removed at once with **Delete entries permanently**. Secret entries never have a vector. |
| Retention sweep, clear-on-quit | Removed with the entry in the same transaction. Clear-on-quit keeps pinned entries, and their vectors with them. |
| *Clear history* | Pinned entries and their vectors stay. The others are tombstoned at once and their vectors removed by the maintenance purge it starts — usually seconds later, longer on a large history; if that purge fails, the next maintenance run or **Purge deleted entries now** finishes it. |
