# Security

Detection and redaction of secrets, and the defences behind the [threat
model](../threat-model.md). What users are promised is in
[`docs/privacy.md`](../privacy.md).

## Sensitivity and redaction

`SensitivityClassifier` (`nagori-core::policy`) assigns a `Sensitivity`, the
reasons and a redacted preview. Its inputs are the built-in detectors, the
source-app denylist and the user's regexes. The list of detectors is in
[`docs/privacy.md`](../privacy.md#secret-redaction).

`redact_text` is the one text scrubber and must keep up with the detectors. It
knows only the built-in patterns. **Every caller that shapes text for a
preview, a model or storage goes through `SensitivityClassifier::redact`**,
which adds the user's `regex_denylist`.

Decisions behind the detectors:

- **Private keys.** The detector fires on the opening marker alone, so a span
  without a closing line runs to the end of the body. The closing marker counts
  only at the start of a line, so one written into a `Comment:` header cannot
  end the span early.
- **Card numbers** need a network's prefix and length as well as Luhn. Luhn
  alone holds for one in ten random numbers and would hit timestamps and IDs.
  The marker keeps the last four digits, so a wrong hit stays visible and can
  be deleted.
- **One-time codes** are matched only when they are the whole body. They
  classify as `Blocked`, so `Store as is` never keeps one. Eight digits that
  read as a date are exempt. `otp_detection` turns the classification off, but
  `redact_text` still scrubs such a body, since it does not depend on settings.

**`SecretHandling`** decides what happens to a `Secret`:

- `StoreRedacted` (default) rewrites the body, the hash and the search text. If
  only markers would remain, the copy is dropped: the row would say nothing,
  and all such rows would share one hash. Entries from before the setting are
  not rewritten.
- `StoreFull` keeps the original and needs a confirmation.
- `Block` stores nothing.

It is the only setting about what a `Secret` leaves behind. The switch it
replaced (`block_sensitive_captures`) is folded in by a migration that reads
anything but a plain `false` as on, and a settings payload still carrying the
key is refused: ignoring it would store what its sender asked not to keep.

No detector yields `Private`. The level stays in the model as a stored label
with its own protections (masked, never expanded, joined or edited).

Alternatives such as HTML or RTF still hold the raw secret, so a `Secret` entry
keeps only its primary body.

## Security notes

### Data at rest

The database file is `0600` and its directory `0700`; on Windows they inherit
the ACL of `%LOCALAPPDATA%`. The database is **not** encrypted. **Full-disk
encryption is the baseline**, and encryption in the app is deferred on purpose:

- `rusqlite` treats `bundled` and `bundled-sqlcipher` as exclusive, and Cargo
  unifies features. Offering encryption as an option would link SQLCipher and
  its crypto library for every user.
- A key in the OS keystore protects a stolen disk, a backup or a synced copy,
  but not against a process of the same user: the login unlocks the key, and a
  running Nagori exposes the data anyway. A passphrase does not fit a daemon
  that is always on.
- It would need key management on three platforms (macOS Keychain, Windows
  DPAPI, Linux Secret Service) that fails closed, a migration that loses
  nothing, a way to recover, and benchmarks. Encrypting only the payload
  columns is no shortcut: the search indexes, previews and titles would still
  hold the text.

Look at this again when there is an export and import path, all three keystores
can be built and verified, search stays within 100 ms under SQLCipher on macOS
and Windows, SQLCipher works together with `sqlite-vec`, and the cost for every
user is accepted.

What is done instead: deleted content is wiped from the file (see [Leaving
nothing behind](./storage.md#leaving-nothing-behind)), and
`nagori-core::storage_location::detect_cloud_sync` warns when the data
directory is inside a known sync folder. The detection looks at the path only,
so it misses mounts outside the home directory and symlinked roots.

### Untrusted clipboard data

Any app can put any bytes on the clipboard under any label.

- **Image type.** `nagori_core::image_signature::detect` decides by magic
  number, at capture and again when serving to the WebView (`415` on a
  mismatch, plus `nosniff`). The supported formats are PNG, JPEG, GIF, WebP and
  TIFF. SVG is left out because it can contain script.
- **Decoded size.** A PNG of a few KB can claim 65535×65535 pixels, about 16 GB
  decoded. Every decoder checks `MAX_DECODED_IMAGE_PIXELS` (64 MP) from the
  header before it allocates, on capture, thumbnail and copy-back.
- **Encoded size.** Text and images have separate fixed budgets. Text is
  limited by the IPC line (`MAX_ENTRY_SIZE_BYTES`, about 768 KiB). Images never
  cross IPC and get `MAX_IMAGE_ENTRY_SIZE_BYTES` (16 MiB), so a Retina
  screenshot fits. Adapters apply the budget while reading.
- **Size on the wire.** JSON escaping can grow a control character to six
  bytes. Every path that creates a text entry measures the escaped length
  (`json_escaped_len`), after redaction. Otherwise an entry could be stored
  that no client can read back. List and search responses are measured the same
  way and cut to fit the frame.

### Images and the WebView

`nagori-image://` returns 403 for `Private`, `Secret` and `Blocked` entries,
and thumbnails are never made for them. The check is repeated at each step, so
a cached thumbnail is not a way around it.

### Settings fail closed

`AppSettings::from_complete_json` is the only way a stored or submitted blob
becomes settings. It requires every key in `REQUIRED_PRIVACY_KEYS`. For these,
a serde default would quietly allow more: a missing denylist blocks nothing. On
an error the daemon does not start and the desktop does not capture. The
desktop's `AppSettingsDto` has no defaults for the same fields.

- **Adding a key.** A key may be required only if every release that could have
  written the row stored it; otherwise an upgrade refuses to start and offers
  no way back. New privacy settings therefore get a default instead, the
  strictest value. `otp_detection` is the example.
- **Rules added later** go into `validate_for_save`, not `validate`, which also
  runs on load. They judge only values that changed, so an old value does not
  block an unrelated save.

### IPC

The socket is owner-only; the named pipe has a DACL for the current user and
refuses remote clients. A token per launch is a second, independent gate and is
compared in constant time. Short read timeouts and a connection limit bound
what an unauthenticated client can hold. There is no TCP listener. Details are
in [IPC server](./ipc.md).

### Tauri command ACL

`build.rs` declares every command in `AppManifest::commands`, which makes them
deny-by-default. Each window has its own grants in
`capabilities/{palette,settings,permissions}.json`.

- A compromised palette cannot replace the settings (it can only switch capture
  on and off), install the CLI or start the permission grant. A compromised
  Settings window cannot paste or copy.
- The permissions window has only its own commands and no event permission.
  Labels on emitted events are not a boundary in Tauri: a listener registered
  for any target receives them.
- Commands that no window calls are declared but granted to none.

`tests/command_surface.rs` checks that the manifest and `generate_handler!`
match and that the two main windows share only the audited read-only commands.
Each command's effect and exposure is in
[`docs/command-surface.md`](../command-surface.md).

### CLI

Secret bodies are masked in every output format unless `--include-sensitive` is
given.
