# Capture pipeline

How a copy becomes a history entry, and every check that can drop it on the way.

```text
ClipboardReader.current_sequence_with_max()
                                            (cheap pre-check; byte-read
                                             adapters receive the entry cap)
  → ClipboardReader.matches_self_write()   (the app's own copy-back of an
                                            existing entry → anchor + drop
                                            without reading the body)
  → frontmost_app() snapshot               (before reading the body)
  → frontmost_focused_is_secure()          (AX kAXSecureTextField guard, or
                                            secure keyboard input for an app
                                            AX may not read;
                                            true → audit + drop without
                                            touching the body)
  → ClipboardReader.current_snapshot_with_max()
                                            (pre-read size guard where
                                             platform supports it; every
                                             adapter also detects an owner
                                             exclusion marker here → Excluded
                                             → audit + drop without reading
                                             the body)
  → EntryFactory.from_snapshot()           (decode → ClipboardEntry +
                                            SHA-256 content hash +
                                            search document +
                                            pending_representations for
                                            every validated rep)
  → kind guard  (settings.capture_kinds)
  → primary-size guard (per content kind:
                        MAX_IMAGE_ENTRY_SIZE_BYTES for images,
                        MAX_ENTRY_SIZE_BYTES otherwise)
  → SensitivityClassifier.classify()       (built-in detectors +
                                            app_denylist + user regexes)
        ├─ Blocked → audit + drop
        └─ otherwise → take redacted preview
  → SecretHandling
        ├─ Block         → audit + drop
        ├─ StoreRedacted → rewrite body / hash / FTS / ngrams
        └─ StoreFull     → keep raw bytes
  → transport guard    (text kinds only: the *stored* body's JSON-escaped
                        length must fit MAX_ENTRY_TEXT_WIRE_BYTES, so anything
                        storage accepts a client can read back; checked after
                        redaction, which can shorten the body)
  → Secret? clear pending_representations   (alternatives still hold the
                                             raw secret — drop them and
                                             reset representation_set_hash
                                             to the primary body alone)
  → trim_alternatives_to_budget             (enforce per-kind budgets over
                                             the full rep set — image reps
                                             against MAX_IMAGE_ENTRY_SIZE_BYTES,
                                             text/rich/file reps against
                                             MAX_ENTRY_SIZE_BYTES; recompute
                                             representation_set_hash)
  → search-cache invalidate (pre)
  → EntryRepository.insert()               (single SQLite tx writes
                                            entries + entry_representations
                                            + search_documents + ngrams;
                                            search_fts stays in sync via
                                            AFTER INSERT/DELETE/UPDATE
                                            triggers on search_documents)
  → search-cache invalidate (post)
```

Notes (`crates/nagori-daemon/src/capture_loop.rs`,
`crates/nagori-core/src/factory.rs`,
`crates/nagori-core/src/policy.rs`):

- The sequence pre-check short-circuits before the body is read, so
  duplicate captures cost a single pasteboard round-trip.
- **Self-write suppression.** The only writes that reach a `ClipboardWriter`
  are the app's own copy-backs — selecting a history entry to paste; content
  other apps copy never touches the writer, it only shows up on the next read.
  Each adapter records the sequence its write produced (`SelfWriteTracker`,
  shared with the reader side because `nagori-platform-native` hands the same
  adapter instance to both the runtime writer and the capture-loop reader),
  and the capture loop drops a clip whose sequence
  `ClipboardReader::matches_self_write` recognises — anchoring the dedup
  baseline like the other skip paths but without reading the body. Without it,
  re-using an entry re-enters it as a "new" clipboard event: storage's
  `representation_set_hash` dedupe refreshes the existing row's `created_at`
  and hoists it to the top of the recency list, or — when the round-tripped
  representation set hashes differently from the stored one — inserts an
  outright duplicate row. The use-count bump that ranks re-used entries still
  happens on the copy path; the capture loop adds nothing. The check is a
  non-consuming peek, gated (like the cheap sequence dedup) on
  `!force_content_check`: a wake-gap resync distrusts the sequence and re-reads
  the body, so a post-sleep foreign clip whose lapped macOS `changeCount`
  collides with our last self-write is hash-checked rather than dropped (the
  benign cost is an unchanged copy-back still on the clipboard across a sleep
  being re-captured on wake). Windows' `GetClipboardSequenceNumber` is stable
  across host pauses; macOS `changeCount` is used only while the wake-gap flag
  is clear, because it can lap across sleep. The Wayland adapter does not
  record its writes yet and keeps the default (no suppression).
- An empty snapshot is not a decided clip: on macOS a copy's clear and write
  share one `changeCount`, so a read landing between them sees nothing at the
  sequence the content then arrives at. The loop records that sequence and
  re-reads its body past the cheap dedup — on the next few ticks, then at
  doubling intervals up to 16 ticks apart while it stays empty. Only that
  sequence is re-read: a new one, the app's own copy-back included, goes
  through the usual checks, unlike the wake-gap flag, which distrusts every
  sequence. Content that lands keeps the source of the first empty read (the
  app that cleared the clipboard), so the source denylist is not escaped by
  switching apps before the re-read. A body read whose snapshot carries one of
  the app's own write sequences, newer than the probe's, is decided as a
  self-write too.
- Frontmost app metadata is captured **before** the clipboard body so
  `Cmd+C → Cmd+Tab → paste` flows still attribute the source correctly
  to the password manager / denylisted app.
- `EntryFactory` performs decoding + content-hash + search-document
  construction; it does **not** consult settings. Size cap and
  classification both live in the capture loop. Code-kind bodies are
  given a canonical `language_hint` (`json` / `rust` / `sql` / …) by the
  dependency-free `model::code_language::detect`; the hint flows into
  `SearchDocument::language` and downstream into the preview highlighter,
  the result-row language badge, and the ranker.
- Image entries get their pixel `width`/`height` from a **header-only**
  probe (`image::ImageReader::into_dimensions`) run in the capture loop
  just before insert — `nagori-core` deliberately has no `image`
  dependency, so the factory leaves both `None`. The probe is bounded by
  `MAX_DECODED_IMAGE_PIXELS` (a forged-dimension guard) and fails open to
  `None`, so capture never stalls on an unreadable header. Pre-probe rows
  keep `None` and degrade gracefully in the UI.
- `app_denylist` is enforced inside `SensitivityClassifier::classify`
  against the snapshot's `source` (bundle id / name), not in the
  factory.
- Password-manager browser extensions are excluded in the reader, before
  the body read, because their copies come from the browser's bundle ID.
  `AppSettings::excluded_browser_extensions` lists every
  `PASSWORD_MANAGER_EXTENSIONS` entry while the denylist holds any preset
  rule (a saved denylist keeps an older build's preset rules, and LastPass
  has no desktop rule in the preset), and otherwise those whose desktop app
  a rule blocks by bundle ID; the capture loop hands that list to
  `ClipboardReader::set_excluded_browser_extensions` at construction and
  on every `update_settings`. The macOS adapter checks it in the same two
  probes as the owner markers, after them: it reads only the
  `org.chromium.source-url` tag, parses its first 4 KiB as a URL, and
  requires the `chrome-extension` scheme and a host equal to a listed ID.
  Chromium writes that tag with its own `setString:forType:` after the
  text, under the same `changeCount`, so a read can land in between: when
  an extension is excluded and the clip has no tag yet, the post-read probe
  waits once (`SOURCE_TAG_SETTLE`, 15 ms) and reads the tag again. While an
  extension is excluded, a torn attempt keeps no body (an empty snapshot,
  which the loop re-reads on its next tick), so a body read before its tag
  landed is never paired with a later clip's tag. A writer slower than the
  wait is the residual gap. Chromium tags
  the main frame's URL, so an extension frame embedded in a web page
  (an in-page autofill menu) carries the page's URL and is not covered.
  A match surfaces as `CapturedSnapshot::Excluded { kind:
  PasswordManagerExtension }`; the loop audits it
  (`password_manager_extension`) and, unlike an owner marker, raises a
  `CaptureSkipKind::PasswordManagerExtension` notice. The tag can be
  forged, so it only ever adds exclusions. Other adapters keep the
  trait's no-op default.
- A copy from an extension that is not excluded is named after it. When
  the frontmost app is one of `CHROMIUM_BROWSERS`, the post-read probe
  reads the tag even with no extension excluded (no wait) and hands back
  the extension ID it names (`LateSourceTag::Clear(Some(id))`; hosts that
  are not 32 `a`–`p` characters are ignored). A settled attempt reports it
  as an `ExtensionOrigin` beside the snapshot; after the read gate,
  `extension_display_name` resolves it — the `PASSWORD_MANAGER_EXTENSIONS`
  label, or the `name` in the `manifest.json` of the newest installed
  version it finds (each directory listing is capped, and an unreadable
  newest install falls back to the next) across that browser's profile
  folders (`__MSG_<key>__` via the
  default-locale `messages.json`), skipping links met below the browser's
  data directory, on the blocking pool, single flight, uncached; the
  caller waits at most `NAME_LOOKUP_TIMEOUT` and aborts a lookup that has
  not started. The adapter returns the name with the browser's bundle ID
  as the snapshot `source`. The capture loop classifies against the
  frontmost app and only then applies the name (`with_origin_name`), and
  only when that app's bundle ID matches the origin's, as
  `<extension> (<app name>)`, keeping its bundle ID and path. The denylist
  (name patterns included) and the palette icon see the browser, a later
  name pattern still matches the stored name when the semantic index
  re-checks history, and a forged tag can only relabel a copy that was
  admitted anyway.
- Owner exclusion markers (the nspasteboard.org convention types
  `org.nspasteboard.ConcealedType`, set by password managers, and
  `org.nspasteboard.TransientType`, set for throwaway values) are an
  independent defence layer that sits *outside* `SensitivityClassifier`.
  `org.nspasteboard.AutoGeneratedType` and the older app-specific types
  that predate the convention (`com.agilebits.onepassword`,
  `net.antelle.keeweb`, `de.petermaurer.TransientPasteboardType`,
  `com.typeit4me.clipping`, `Pasteboard generator type`, the same defaults
  Maccy ships) map onto the same two kinds via `CONCEALED_MARKERS` and
  `TRANSIENT_MARKERS`; every concealed type is listed first, so a secret
  wins when an owner sets both.

  The macOS adapter probes them via `NSPasteboard.availableTypeFromArray`
  inside the bounded read **both before `get_text`** (so a marked secret is
  normally never read into the daemon's address space) **and again after
  it** (so a marker that races in within a single clear-then-write publish
  still discards the just-read body unstored — macOS folds clear-then-write
  into one `changeCount`, and the final torn retry would otherwise accept a
  body it read mid-write). This covers every single-publish ordering; the
  only residual is a multi-publish torn race (three foreign publishes —
  unmarked, marked, unmarked — interleaved inside one sub-millisecond
  attempt on the final retry), which is the same torn-snapshot tradeoff
  every capture makes and is accepted rather than dropping every torn body.
  Either probe surfaces as
  `CapturedSnapshot::Excluded { kind }` and the capture loop audits
  (`capture_skipped` with `concealed_marker` / `transient_marker`) and
  skips it as an intentional policy drop. `Concealed` wins when both
  markers are present. The behaviour is always on (no setting): the marker
  is the clipboard owner's explicit "do not record" contract, mirroring how
  the AX secure-field guard is unconditionally honoured. The kind is named
  `ClipboardExclusionKind` (not `PasteboardMarker`) because every desktop
  adapter carries an analogue onto the same skip path:
  - **Windows** probes the `Clipboard Viewer Ignore` and
    `ExcludeClipboardContentFromMonitorProcessing` formats with
    `IsClipboardFormatAvailable` before `get_text`, and treats
    `CanIncludeInClipboardHistory` set to `0` as the same marker (only that
    format's own `DWORD` is read; an offered but unreadable value counts as
    `0`). Each probe is its own short clipboard session that retries
    `OpenClipboard` briefly. A probe that still cannot open the clipboard
    retries the capture attempt, and on the final attempt the capture fails
    closed: it returns an error without anchoring the sequence, so the next
    tick re-reads the clip rather than storing a body that was never
    screened.

  - **Linux (Wayland)** treats KDE's `x-kde-passwordManagerHint` offer in
    the selection offer's MIME set as the marker, short-circuiting before
    any body is requested.

  The non-macOS conventions are secret markers with no transient
  analogue, so they surface as `Concealed`; like macOS they are
  detected without reading the marked body, and the daemon-side skip /
  audit / dedup-anchor path is identical across platforms.
- `EntryRepository::insert` upserts `entries`, `search_documents`, and
  `ngrams` in one SQLite transaction, so search is consistent the
  moment the row commits — there is no separate
  `SearchRepository.upsert_document` step in the live path. The
  `search_fts` virtual table is an FTS5 external-content index over
  `search_documents` and is kept in sync by `AFTER INSERT/DELETE/UPDATE`
  triggers, so application code only touches the content row.
- The cache is invalidated on **both** sides of the insert; see
  [Search](./search.md) for why.
- A wall-clock gap of ≥ 30 s between two `capture_once` invocations is
  treated as a host-paused signal (sleep / suspend / lid close) and arms
  a one-shot dedupe-hash cross-check on the next tick: even if the
  observed sequence still matches `last_sequence`, the body is read and
  the new dedupe hash (the entry's `representation_set_hash` when
  present, else `content_hash`, matching the storage layer's dedupe
  key) is compared against the last captured one before any insert
  decision. macOS can lap the pasteboard `changeCount` silently across
  a sleep cycle, so without this defence a fresh post-wake clip whose
  sequence happens to collide with the pre-sleep value would be skipped
  as a duplicate. The detector uses `SystemTime` rather than `Instant`
  because Darwin's `Instant` is `CLOCK_UPTIME_RAW` and stops while the
  system sleeps. Nothing on the clipboard before launch is ever recorded:
  the first successful observation (the pristine launch path) only seeds
  the dedupe baseline and leaves the OS clipboard untouched; a failed read
  stays pristine and retries next tick. That baseline also anchors the dedupe
  hash so a post-wake resync without any user copy correctly recognises
  the unchanged pre-launch clipboard and does **not** promote it. That
  baseline read goes through `current_snapshot_with_max` instead of the
  unbounded `current_snapshot`, so a huge pre-launch text/image is bounded
  (and the internal decoded-pixel cap applies) rather than fully
  materialised just to seed the dedup state. It is bounded by the same fixed
  per-kind ceilings every capture reads against (`MAX_ENTRY_SIZE_BYTES` for
  text, `MAX_IMAGE_ENTRY_SIZE_BYTES` for images), so any clip that could be
  captured is within this read and gets its dedup hash anchored, and a
  wake-resync still recognises it. A clip over the ceiling can never be
  captured under any setting, so it anchors only the sequence and is
  skipped. A pre-launch clip carrying an owner exclusion marker is handled
  the same way: the baseline read surfaces `Excluded`, anchors only the
  sequence, and never hashes the body.
- While capture is paused (`capture_enabled=false`) the loop returns before
  touching the clipboard at all — no sequence read, no body read — and arms a
  resume re-anchor. The first enabled tick runs the same bounded baseline read
  as the pristine launch path: it anchors the sequence and returns without
  capturing, so a clip copied during the pause (the reason to pause) is not
  recorded on resume. The baseline replaces the dedupe hash too — set to the
  clip's hash, or cleared when there is no hashable body (oversized, excluded,
  empty) — so a later wake-resync neither promotes the paused-era clip nor
  mistakes a fresh copy of older content for it. The re-anchor clears any one-shot
  content check armed during the pause, and stays armed across a failed read.
  It is armed from four places, because the loop sees settings through a
  `watch` channel that keeps only the latest value: a loop constructed paused,
  a paused tick, `update_settings` with a paused snapshot, and the runtime's
  `CapturePauseEpoch` — a counter `publish_settings` bumps *before* sending
  each paused snapshot. The counter is what catches a pause and resume that
  coalesced into one "still enabled" observation while a tick was running; it
  is checked again just before the durable insert, so a tick that was reading
  the clipboard when the pause landed drops its clip instead of persisting it.
  That check is not atomic with the insert, and need not be: it runs after
  the body read, so a pause landing later only lets through a body read
  before the pause — content copied before the user paused.
  The tradeoff is that a copy made between resume and the next tick is
  anchored rather than captured.
- After frontmost is captured, the loop asks the platform whether the
  frontmost app's currently-focused element is a secure text field
  (`kAXSecureTextField` role/subrole). A *positively* secure result — AX
  reports the field, or the frontmost is on the
  `SECURE_FOCUS_BUNDLE_OVERRIDES` list of system password UIs (e.g.
  `com.apple.SecurityAgent`) whose AX state is deliberately scrubbed —
  drops the clip before the body is even read and anchors the sequence, so
  password input stays out of history even after focus leaves the field.
  The skipped sequence is remembered too: its body was never hashed, so a
  later sleep/wake resync (which distrusts the sequence and re-reads the
  body) keeps the same clip decided instead of capturing it.
  AX can only answer for an app the grant covers, so the macOS adapter asks
  about the grant first (never prompting). Without it — no grant at all, or on
  27.3 an app outside a per-app grant — the answer comes from
  `IsSecureEventInputEnabled()`, which needs no permission and which system
  password fields and browsers turn on while a password field has focus: on
  means secure, off means not. That is the normal state for such an app, so
  it is decided from the first copy on and never counts as an AX failure. AX
  is not queried there at all, because a query the user has not allowed makes
  macOS show its own permission warning. An answer from secure input neither
  ends a streak of AX failures nor releases a clip held back by one: that takes
  an AX answer. Two limits: a password field in an
  app that uses neither AX nor secure input goes unnoticed, as it did before,
  and secure input is session-wide, so while an app holds it for another
  reason (Terminal's *Secure Keyboard Entry*) copies in an app AX may not read
  are skipped as `secure_field`. The rest of this paragraph is about an app AX
  *may* read. A
  single AX error fails open (treated as "not secure") so a transient FFI
  hiccup doesn't stall capture. Sustained errors past
  `SECURE_FOCUS_FAIL_CLOSED_THRESHOLD` mean visibility is *lost*, not that
  the clip is known to be secret: the loop still skips while blind, but
  instead of anchoring the sequence it arms the same content re-read the
  sleep/wake resync uses, so once AX answers again the clip still on the
  clipboard is re-examined and captured rather than silently stranded
  (present on the OS clipboard, missing from history). A clip recovered this
  way is attributed to the app that was frontmost when it was first skipped
  — sampled via `frontmost_app`, which needs no Accessibility and so stays
  reliable while the secure-field probe is the thing erroring — so a
  password-manager source stays subject to the denylist on recovery. The
  `SensitivityClassifier` secret detector and password-manager bundle
  denylist still run as the second line of defence. The macOS impl
  bounds the per-element AX trip via `AXUIElementSetMessagingTimeout`
  so an unresponsive focused process can't stall the polling tick; a failed
  query with secure input on is a positively secure result too.
  Test harnesses on hosts where AX may not answer can
  set `NAGORI_DISABLE_SECURE_FOCUS_FAIL_CLOSED=1` (the parser accepts
  `1`/`true`/`yes`/`on`, case-insensitive) to keep the loop failing open
  through sustained AX errors; the bundle-override list still applies.
  Intended for `scripts/e2e-macos.sh`; production runs leave the default
  fail-closed behaviour.

The pipeline is purely async over `tokio`; the macOS adapter polls
NSPasteboard with backoff and reports a `ClipboardSequence` so the loop
short-circuits without re-reading data.
