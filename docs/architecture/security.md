# Security

Detection and redaction of secrets, and the defences behind the [threat model](../threat-model.md).

## Sensitivity and redaction

**Detectors** (`nagori-core::policy`): API-key-like strings, JWTs,
private keys (PEM, OpenPGP and PuTTY `.ppk`; a missing closing marker
is tolerated), AWS access
keys, GitHub tokens, issuer-prefixed Luhn-valid credit-card runs,
OTP-like 6–8 digit short codes, source-app denylist matches (typed
identifiers from the bundled password-manager preset plus free-text
patterns — see
[`docs/privacy.md`](../privacy.md#app-denylist)), and user-defined
regex. The OTP detector is gated by `AppSettings::otp_detection`
(default `true`, named-fn serde default so an upgraded install without the
key keeps the prior always-on behaviour): when `false`, `classify` skips the
6–8 digit heuristic and such bodies are scored on their other signals only.
The toggle only affects `classify`; it does not reach the standalone
`redact_text` (below). A detected code classifies `Blocked`, like a
denylist match, so it is dropped whatever `secret_handling` says — `Store
as is` never keeps a raw code.

**Classification output:**

```rust
SensitivityClassification {
    sensitivity: Sensitivity,
    reasons: Vec<SensitivityReason>,
    redacted_preview: Option<String>,
}
```

**Canonical scrubber.** `policy::redact_text` is the canonical text
scrubber and must keep parity with the detector list. In particular:

- Private keys are matched as a span by one regex shared with the
  detector: PEM blocks (`-----BEGIN … PRIVATE KEY-----`), OpenPGP
  armour (`PRIVATE KEY BLOCK-----`), and PuTTY `.ppk` files (the
  `PuTTY-User-Key-File-<n>:` header through `Private-MAC:` /
  `Private-Hash:`). The closing marker only counts at the start of a
  line, so one written in a `Comment:` header cannot end the span early;
  without a closing line the span runs to the end of the body, since the
  detector flags as soon as the opening marker appears.
- Credit-card candidates are 13–19 digit runs (with optional single
  spaces / dashes) delimited only by non-digits — so a number written
  straight after letters or CJK text is still a candidate — whose issuer
  prefix and length match a card network's published range
  (`policy::card::ISSUER_RANGES`) and that pass Luhn.
  Luhn alone holds for about one in ten random digit strings, so the
  issuer check is what keeps most epoch-millisecond timestamps, snowflake
  IDs and order numbers (which mostly lead with `1` or another non-issuer
  digit, or have the wrong length for their prefix) from being redacted.
  It narrows false positives rather than eliminating them: a number that
  happens to start with an issuer prefix, have that network's length and
  pass Luhn is still treated as a card. A card is replaced by a masked
  marker that keeps its last four digits (`[REDACTED ••••1111]`), the part
  receipts already print, so the marker still identifies which card was
  copied.
- OTP redaction only fires when the **whole** trimmed body is a 6–8
  digit ASCII run, mirroring the classifier; arbitrary 6–8 digit
  substrings in prose are left intact. The classifier additionally exempts
  an 8-digit body that is a real `YYYYMMDD` date in 1900–2099 (`20260923`),
  a common copy that is only about 0.07% of 8-digit codes, so such a clip
  is stored as-is; a real code that happens to read as a date is stored
  unredacted the same way. The exemption is classification-only:
  `redact_text` checks the bare 6–8 digit shape and still scrubs a body
  shaped like a date. Unlike classification, this scrub is
  **not** gated by `otp_detection` — `redact_text` stays settings-independent
  and always scrubs an OTP-shaped body, so any caller redacting text before
  it crosses the trust boundary can't leak one just because the setting is
  off.

**Settings-aware redaction.** `SensitivityClassifier::redact` wraps
`redact_text` and additionally applies the user's `regex_denylist`. Any
caller that needs settings-aware redaction (preview, AI input shaping,
`StoreRedacted` durable rewrite) must go through the classifier — not
the bare `redact_text` or the AI crate's `Redactor`.

**`SecretHandling` modes** (`nagori-core::settings::SecretHandling`):

- `StoreFull` keeps raw bytes recoverable from disk. Gated behind a
  confirmation in the desktop UI.
- `StoreRedacted` (default) rewrites the durable body, content hash,
  and FTS / ngram tokens to the redacted form **for new captures
  only**. Pre-existing rows, the SQLite freelist, and any backup still
  carry the raw bytes. Operators who need a clean DB should delete the
  affected rows and `VACUUM`; no in-place migration is provided.
  `apply_secret_handling` bails out *before* that rewrite —
  `SecretAction::Drop(SecretDropReason::FullyRedacted)` — when the redacted
  body would be nothing but `[REDACTED]` markers (a bare token, a
  `token = …` line the detector fully consumes):
  persisting it would store a zero-information row, and since the content
  hash is re-keyed off the redacted bytes, every such row would otherwise
  dedup into one confusing `[REDACTED]` entry. A bare credit-card number is
  deliberately *not* in this set: its masked marker keeps the last four
  digits, so it persists as its own row rather than being dropped — a
  number wrongly taken for a card stays visible and deletable instead of
  vanishing. Image and file-list entries
  are exempt (a FileList keeps its list structure; an Image's empty plain
  projection can't match). The drop is audited as `secret_redacted_dropped`
  (reason tokens, e.g. `one_time_password_pattern`, in the message) — a
  sibling of the `Block` arm's `secret_blocked` below — and the capture loop
  fans it out through the same `capture_skip_notifier` hook used for other
  capture-skip notices, which the desktop wires to a dismissible status-bar
  message; `add_text` (CLI/IPC) instead returns an `AppError::Policy` so the
  caller sees the rejection synchronously.
- `Block` drops sensitive captures entirely (audited as
  `secret_blocked`).

## Security notes

Who Nagori defends against and which way each check fails is in
[`docs/threat-model.md`](../threat-model.md); this section covers how.

- **Capture** — no remote network calls; the capture loop never
  leaves the process.
- **Storage at rest** — SQLite file forced to `0600`, parent
  directory to `0700` (on Windows the path inherits the restrictive
  `%LOCALAPPDATA%` ACL). The DB itself is **not** encrypted. Permission
  bits keep *other* local users out but do not defend against backups,
  sync clients, or code running as the same user.

  **Full-disk encryption (FileVault / BitLocker / LUKS) is the at-rest
  baseline**, and application-level DB encryption is **intentionally
  deferred** — it is not a pre-1.0 blocker. The reasoning:
  - SQLCipher cannot be a clean default-off feature: `rusqlite`/
    `libsqlite3-sys` treat `bundled` and `bundled-sqlcipher` as mutually
    exclusive and Cargo unifies features across the build graph, so a
    shipping build that offers runtime opt-in must link SQLCipher (and
    its OpenSSL/crypto backend) for **every** user — a binary-size and
    build cost imposed on everyone, against the lean-dependency stance.
  - An OS-keystore-held key defends a powered-off stolen disk without
    FDE, a plaintext backup, and a cleartext sync copy, but **not** a
    same-user attacker: the keystore unlocks for the logged-in user, and
    a running Nagori already exposes the decrypted DB, IPC, process
    memory, and search API. A passphrase would harden that but is
    incompatible with an always-on clipboard daemon's UX.
  - Encryption is not a checkbox — it needs key management, three-OS
    keystores (macOS Keychain / Windows DPAPI / Linux Secret Service)
    with fail-closed behaviour, a non-destructive migration, a recovery
    story, the search-index leakage question, and cross-platform
    benchmarks. App-layer AEAD on payload columns is **not** an
    acceptable shortcut: FTS5, the ngram table, previews, titles, and
    `normalized_text` would still hold plaintext vocabulary, giving false
    assurance.

  Re-evaluate this decision when: a `nagori export` / `import` path
  exists (the migration vehicle), the three keystore backends can be
  built and verified, macOS **and** Windows search benchmarks confirm the
  ≤100 ms budget holds under SQLCipher, SQLCipher + `sqlite-vec`
  coexistence is proven, and the always-on distribution cost is
  explicitly accepted.

  Residue reduction is enforced regardless of encryption: every
  connection runs `secure_delete = ON` (freed pages zeroed) and the
  explicit purge paths (`clear_non_pinned`, `clear_older_than`,
  `purge_deleted`, `hard_delete_entry`) issue `wal_checkpoint(TRUNCATE)`
  so pre-deletion content does not survive in WAL frames. This shrinks
  the window where *deleted* secrets are recoverable from the file; it is
  **not** encryption and does not protect live rows (freed disk blocks
  also stay recoverable at the filesystem layer until reused). The
  supported mitigations while encryption is absent are FDE, `Store
  masked` (the default), **Never store sensitive information**, **Delete
  entries permanently** / **Purge deleted entries now**, clear-on-quit /
  retention limits, and keeping the data directory off cleartext sync
  targets. The last one is detected: `nagori-core::storage_location::detect_cloud_sync`
  flags a data directory sitting inside a known sync folder (iCloud Drive
  / Dropbox / OneDrive / Google Drive / …). The desktop Privacy panel always
  surfaces the warning (it computes it from `default_db_path`), and
  `nagori doctor` reports it in its local/direct-DB arm — the
  daemon-over-IPC arm leaves `data_dir_sync_warning` unset, matching the
  empty-`db_path` convention of not echoing local filesystem layout over IPC.
  Detection is lexical and best-effort (it cannot see a drive-letter / FUSE
  mount outside the home directory or a symlinked sync root).
- **Image streaming** — the `nagori-image://` Tauri scheme handler
  returns 403 for `Sensitivity::Private | Secret | Blocked` so secret
  imagery never reaches the WebView. The `/thumb/<id>` branch
  re-asserts the same gate before serving a cached row, and the
  generator refuses to write a thumbnail for non-Public sensitivities,
  so the derived raster cache cannot become a side-channel for
  classified content. The `/app-icon/<id>` branch serves only the icon of
  the source app, which carries nothing of the entry's content, and refuses
  Blocked entries.
- **Image payload validation** — external clipboard producers freely
  label arbitrary bytes as `image/*`, so the workspace treats every
  raster payload as untrusted. `nagori_core::image_signature::detect`
  is the single source of truth for the supported set (PNG, JPEG, GIF,
  WebP, BMP, TIFF); SVG is deliberately excluded because it can host
  script. The factory consults the detector at *capture time* and
  drops representations whose magic number disagrees with the declared
  MIME, falling through to sibling text/HTML reps when present; the
  Tauri scheme handler runs the same check at *serve time* before the
  bytes reach the WebView, returning 415 on mismatch. Combined with
  `X-Content-Type-Options: nosniff` this gives three independent gates
  against a payload like an HTML body mislabelled as `image/png`.
  Rejections are logged with declared MIME, detected MIME, and byte
  count; raw bytes are never written to the log.
- **Decoded-image pixel cap** — the entry-size ceilings only inspect
  encoded bytes, but `image::decode().to_rgba8()` materialises the
  full `width × height × 4` buffer. A few-KB PNG advertising
  65535×65535 would allocate ~16 GB before any byte budget fires.
  `nagori_core::MAX_DECODED_IMAGE_PIXELS` (64 MP → ~256 MB worst-case
  RGBA, above an 8K screenshot) is the platform-wide guard. The
  Windows capture path probes whichever format `arboard::get_image`
  will read first — registered `"PNG"` wins if available, otherwise
  `CF_DIBV5` / `CF_DIB` — and bails out before allocating. The PNG
  probe reads the IHDR chunk directly from the 24-byte signature +
  length + type + width + height prefix, deliberately avoiding
  `ImageReader::into_dimensions` because the latter advances to IDAT
  and a real PNG with ancillary chunks (gAMA / sRGB / pHYs) would
  silently fail a short-prefix probe. DIB dimensions come from the
  shared 12-byte `BITMAPINFOHEADER` prefix. Oversized payloads get an
  `image_rep_dropped reason=decoded_pixels_exceed_cap` warn log;
  sibling text / file-list reps still capture. Copy-back
  (`write_image_bytes`, `build_dibv5_payload`) probes the same way
  and surfaces `AppError::Unsupported` so the daemon refuses to decode
  an attacker-controlled canvas. The cap is intentionally not
  user-tunable.
- **Separate image entry-size budget** — clipboard entries are sized by
  two independent, fixed budgets (`CAPTURE_READ_BUDGET`), threaded through
  the platform reader and the capture loop as a
  `ReadBudget { text_bytes, image_bytes }`. They are not user settings:
  users bound the history as a whole (count, age, total bytes) instead.
  Text-shaped payloads (plain / HTML / RTF / file lists) answer to
  `MAX_ENTRY_SIZE_BYTES` (~768 KiB), which is tied to the `MAX_IPC_BYTES`
  line cap because text crosses the IPC boundary inline as `EntryDto.text`.
  Image payloads answer to the larger `MAX_IMAGE_ENTRY_SIZE_BYTES`
  (16 MiB) because image bytes never ride the
  IPC line: the desktop streams them through the `nagori-image://` custom
  scheme, copy-back reads the SQLite BLOB in-process, and the image
  `EntryDto` carries only a `representation_summary` (mime + byte_count).
  Decoupling the two is what lets a Retina screenshot — which easily
  exceeds the IPC-tied text cap — be recorded at all, while a large text
  clip stays bounded by what the IPC surfaces can actually load back. The
  decoded-pixel cap above still bounds the worst-case RGBA allocation
  independently, so a high image budget cannot turn into an OOM. The macOS
  and Windows adapters apply the matching budget per representation at the
  raw-read probe; the Linux/Wayland adapter gates each streamed
  representation against its kind's budget while reading. The image budget
  stays at 16 MiB because raw TIFF/DIB, decoded RGBA, and re-encoded PNG can
  briefly coexist for one clip.
- **Transport-size ceiling on text** — `MAX_ENTRY_SIZE_BYTES` bounds an
  entry's *raw* bytes, but the IPC line carries the JSON-escaped form and
  escaping is not length-preserving: one control byte becomes the six-byte
  `\u0000` sequence, so ~200 KB of control characters passes a 768 KiB raw
  budget and then exceeds the 1 MiB frame. Admission therefore also measures
  `nagori_core::json_escaped_len` against `MAX_ENTRY_TEXT_WIRE_BYTES`
  (`MAX_IPC_BYTES` less the envelope reserve and one row's overhead) on every
  path that creates a text entry — capture, `add_text`, combined copy, and the
  CLI's own client-side check — so "storage accepted it" implies "a client can
  read it back". The capture and `add_text` gates run *after* redaction, since
  what has to fit the frame is the body that ends up stored. List responses charge each row the escaped length of every
  string it carries — text, preview, source-app name, representation MIMEs —
  plus `IPC_ROW_SCALAR_BYTES` for the fixed-width remainder, against
  `MAX_RESPONSE_TEXT_WIRE_BYTES`, so a page of escape-dense rows is truncated
  to a shorter prefix rather than rejected wholesale at the frame. Search
  responses are charged the same way (they carry no entry text, but 200 rows of
  capped previews and app names would still breach the frame), and a legacy row
  that exceeds the whole budget on its own is returned with its text withheld
  so it shortens the response instead of breaking it. The
  OS-supplied strings the row carries are bounded on the DTO
  (`MAX_DTO_SOURCE_APP_NAME_BYTES`, `MAX_DTO_MIME_BYTES`,
  `MAX_DTO_LANGUAGE_BYTES`, `MAX_DTO_REPRESENTATION_SUMMARIES`, the preview at
  `PREVIEW_MAX_CHARS`), which is what makes `IPC_ROW_OVERHEAD_BYTES` — the
  headroom the admission ceiling reserves — a derived worst case rather than an
  assumption. Without both halves an entry could be stored and
  then be unfetchable by every surface — an orphan row the user can see in
  neither the palette nor the CLI.
- **Fail-closed settings read** — `AppSettings::from_complete_json` is the
  only way a persisted blob (or a client's full-blob `UpdateSettings`)
  becomes an `AppSettings`. It requires every key in `REQUIRED_PRIVACY_KEYS`
  (the two denylists, `capture_kinds`, `capture_enabled`,
  `cli_ipc_enabled`,
  `secret_handling`, `block_sensitive_captures`, and the
  retention controls `history_retention_count` / `history_retention_days` /
  `max_total_bytes` / `clear_on_quit` / `permanent_delete_on_delete`, plus
  `auto_update_check`) to be present, refuses a denylist rule shape this build cannot parse, and runs
  `validate()`. The
  desktop's `AppSettingsDto` drops the serde defaults on the same fields, so a
  partial payload to `update_settings` is rejected rather than persisting a
  wider policy through the typed path. Struct-level `#[serde(default)]` keeps a blob written before a
  *cosmetic* field existed loadable, but for these keys a default is
  fail-open — a damaged row would quietly widen what gets captured or stored
  in the clear. The error propagates: the daemon refuses to start and the
  desktop's startup gate stays closed, so capture never runs under a policy
  the user did not choose.

  A key joins that list only once every release that could have written the
  row already persisted it. The completeness check runs before
  deserialisation, so requiring a key a shipped release never wrote makes
  that release's rows unreadable and leaves the app refusing to start after
  an upgrade, with the fail-closed path offering no way back. `otp_detection`
  is excluded on exactly that ground: it postdates every shipped release, and
  `default_otp_detection` resolves a missing key to the always-on detector
  those releases ran, so the default narrows the capture policy rather than
  widening it. Privacy fields added from here on take the same route —
  strictest-value default, not a new required key.
- **Save-only settings rules** — `AppSettings::validate_for_save`, which
  `save_settings` / `save_settings_checked` run, adds rules introduced after
  settings rows already existed: `max_total_bytes` of at least 1 MiB
  (`MIN_MAX_TOTAL_BYTES`, so a half-typed byte count cannot evict every
  unpinned entry), a non-Shift modifier on `global_hotkey` and the set
  `secondary_hotkeys` unless the key is `F1`–`F24`, and a non-empty value on
  every `app_denylist` rule. They stay out of `validate()` on purpose: the
  load path runs `validate()`, and a row saved before a rule existed must
  keep loading rather than closing the startup gate. The rules also only
  judge values that differ from the stored row, read in the same
  transaction, so an old value carried over unchanged (pausing capture from
  the tray, an onboarding marker write) still saves while a newly entered one
  is refused with the field named. The `WindowsExeName` matcher
  normalises the rule value like the observed path (trimmed, `.exe`
  stripped, case-folded), so `KeePass.exe` matches.
- **AI** — remote providers are off by default. The classifier runs
  before any provider call, and `AiInputPolicy::require_redaction`
  forces the canonical scrubber on the payload.
- **IPC** — Unix-domain socket (macOS / Linux, owner-only `0700` mode) or Win32
  named pipe (Windows, explicit current-user-only DACL plus
  `reject_remote_clients(true)`, so neither a remote UNC peer nor another
  local user can open the pipe). A per-launch token file is an independent
  second gate (`0600` on Unix; an explicit user + `BUILTIN\Administrators`
  + `NT AUTHORITY\SYSTEM` DACL under `%LOCALAPPDATA%\nagori\` on Windows).
  Tight read
  timeouts on the unauthenticated handshake (`FIRST_READ_TIMEOUT` 1 s,
  `READ_TIMEOUT` 3 s) cap slow-loris pressure on the default 32
  connection permits; no TCP listener. `--ipc-max-connections` tunes that count
  within `1..=IpcServerConfig::MAX_CONCURRENT_CONNECTIONS` (4096), and
  the accept loops take their permit count from
  `IpcServerConfig::permits`, which clamps to the same ceiling: a larger
  count reaches `Semaphore::new`, which panics past its own permit
  limit, so an operator flag or an in-process config could otherwise
  abort the daemon before it served anything. Token verification uses
  constant-time comparison.
- **Tauri command ACL** — `build.rs` declares every `generate_handler!`
  command in `tauri_build::AppManifest::commands`, which flips app
  commands from "callable by any window by default" to deny-by-default:
  a webview invocation is rejected unless a capability for *that* window
  grants `allow-<command>`. The grants are split per window —
  `capabilities/palette.json` (the `main` palette webview: search,
  paste/copy/delete/pin, preview, the AI action inspector, the
  status-bar capture toggle, `open_permissions_window` — which only shows
  the window for this caller — plus the shared read-only stores) and
  `capabilities/settings.json` (the `settings` webview: `update_settings`,
  the password-manager preset, the updater check, `install_cli`,
  `open_permissions_window` (which may also start the grant), the AI/semantic
  controls, plus the same shared stores) and `capabilities/permissions.json`
  (the `permissions` webview: only its own assist commands and window
  dragging — no settings, history or event access; label-targeted emits are
  not a boundary in Tauri, since a listener registered for any target
  receives them, so the window simply gets no listen permission and reads
  its state from an IPC channel). A compromise of the palette webview therefore cannot reach
  `update_settings` / `install_cli` or start the assisted grant, and a
  compromise of the settings webview cannot drive clipboard side effects.
  Commands no webview invokes (`add_entry`, `repaste_last`, the `list_recent_entries` / `list_pinned_entries` /
  `get_entry` / `copy_entry` / `paste_entry` reads-and-headless variants,
  `open_palette`, `toggle_palette`, `close_settings`) are in the manifest
  but granted to neither window, so they stay unreachable from a webview
  entirely; the frontend ships no `commands.ts` binding for them either, so
  the JS invoke surface matches the granted set and a runtime deny cannot be
  hit by accident. The autogenerated permission TOMLs live under
  `permissions/autogenerated/`. The command list in `build.rs` must stay in
  lockstep with `generate_handler!`: a command registered but absent from
  the manifest has no permission and is rejected for every window. This
  invariant is enforced mechanically — `tests/command_surface.rs` asserts
  that the manifest and `generate_handler!` list the same commands, that
  every granted permission maps to a real command, and that the two webviews
  share only the audited read-only commands — so a future command addition
  cannot silently widen or break the ACL. Every command's effect classification
  (read-only / write / destructive / external side effect / window) and its
  window exposure are tabulated in [`docs/command-surface.md`](../command-surface.md).
- **CLI** — `--include-sensitive` is required to print secret bodies;
  default `--json` output redacts them. Mutating commands have stable
  exit codes so agents fail loudly.
