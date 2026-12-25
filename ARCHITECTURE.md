# Architecture

How Nagori is structured: crate boundaries, runtime topology, and rules for
keeping the desktop palette, CLI, and capture daemon aligned.

---

## Table of contents

1. [Goals and constraints](#1-goals-and-constraints)
2. [Layers and crates](#2-layers-and-crates)
3. [Runtime topology](#3-runtime-topology)
4. [Capture pipeline](#4-capture-pipeline)
5. [Domain model](#5-domain-model)
6. [Dependency rules](#6-dependency-rules)
7. [Storage](#7-storage)
8. [Search](#8-search)
9. [Sensitivity and redaction](#9-sensitivity-and-redaction)
10. [Platform adapters](#10-platform-adapters)
11. [IPC boundary](#11-ipc-boundary)
12. [Tauri boundary and frontend](#12-tauri-boundary-and-frontend)
13. [CLI](#13-cli)
14. [Quick actions and AI actions](#14-quick-actions-and-ai-actions)
15. [Internationalization](#15-internationalization)
16. [Desktop shell integration](#16-desktop-shell-integration)
17. [Observability](#17-observability)
18. [Testing](#18-testing)
19. [Security notes](#19-security-notes)
20. [Product evolution](#20-product-evolution)
21. [Checklist for new work](#21-checklist-for-new-work)

---

## 1. Goals and constraints

Nagori is a **local-first clipboard history engine** with multiple delivery
surfaces (desktop palette, CLI, capture daemon).

**Central constraint:** domain and pipeline logic must stay
**target-agnostic**. No Tauri imports below the desktop shell, no macOS /
Windows / Linux APIs outside platform adapters, no SQLite dependency in
domain code. This leads to four design rules:

1. **Explicit intermediate models** — snapshot → entry → search document →
   ranked result, each testable in isolation.
2. **Thin surfaces** — Tauri commands, CLI subcommands, and IPC handlers
   deserialize requests, call into `nagori-daemon::NagoriRuntime`, and
   serialize results.
3. **DTO-style boundaries** — public APIs expose Nagori-owned types; raw
   `rusqlite::Row`, `NSPasteboard`, and Tauri `tauri::State` never leak
   through.
4. **Same runtime for every surface** — the palette, the CLI's `--ipc` /
   `--auto-ipc` mode, and the standalone daemon all drive the same
   `NagoriRuntime` so capture, search, paste, and Quick actions behave
   identically regardless of entry point.

---

## 2. Layers and crates

```text
┌──────────────────────────────────────────────────────────┐
│ Surfaces                                                 │
│   apps/desktop (Tauri + Svelte)     nagori-cli           │
└────────────────────────────┬─────────────────────────────┘
                             │
                             ▼
┌──────────────────────────────────────────────────────────┐
│ Runtime                                                  │
│   nagori-daemon — capture loop, maintenance, IPC server, │
│                   search cache, runtime façade           │
└────────────────────────────┬─────────────────────────────┘
                             │
         ┌───────────────────┼───────────────────┐
         ▼                   ▼                   ▼
┌──────────────────┐ ┌──────────────────┐ ┌──────────────────┐
│ Domain / logic   │ │ Storage / search │ │ Adapters         │
│ nagori-core      │ │ nagori-storage   │ │ nagori-platform  │
│                  │ │ nagori-search    │ │ nagori-platform- │
│                  │ │                  │ │   {macos,        │
│                  │ │                  │ │    windows,      │
│                  │ │                  │ │    linux,        │
│                  │ │                  │ │    native}       │
│                  │ │                  │ │ nagori-ai        │
│                  │ │                  │ │ nagori-ipc       │
└──────────────────┘ └──────────────────┘ └──────────────────┘
```

| Crate | Role |
|-------|------|
| `nagori-core` | Domain model, sensitivity policy, repository traits, `SearchService` orchestration, settings, errors |
| `nagori-storage` | SQLite (rusqlite) repositories, FTS5 / ngram tables, migrations, image blob handling, and the `sqlite-vec`-backed semantic embedding index (`semantic-index` feature) |
| `nagori-search` | Text normalization, CJK n-gram tokenizer, default ranker |
| `nagori-platform` | Cross-platform traits: clipboard read/write, paste, hotkey, permissions, frontmost window |
| `nagori-platform-macos` | NSPasteboard capture, Cmd+V auto-paste, Accessibility checks, frontmost-app metadata |
| `nagori-platform-windows` | Win32 clipboard capture (`GetClipboardSequenceNumber` + arboard text + arboard image RGBA → PNG re-encode with a CF_DIBV5 / CF_DIB / registered-PNG availability probe + `CF_HDROP` file lists), text + image + file-list copy-back (PNG → RGBA via arboard, file paths packed into a hand-rolled `DROPFILES` + `SetClipboardData(CF_HDROP)`), `SendInput` Ctrl+V auto-paste, `GetForegroundWindow` frontmost-app probe; hotkey registration delegated to Tauri shell |
| `nagori-platform-linux` | Wayland-only Linux adapter — clipboard over `wlr_data_control` / `ext_data_control` (no X11 fallback): a persistent connection follows `selection` events and numbers them as the clipboard sequence, captures read the announced offer's MIME set (text, image PNG/JPEG/GIF/WebP/TIFF, `text/uri-list` file lists), text + image + file-list copy-back (`image::guess_format` → `copy::MimeType::Specific`, RFC-2483 URI-list serialisation via `url::Url::from_file_path`) and a `copy::copy_multi` Preserve transaction that offers text / HTML / image / `text/uri-list` simultaneously, `wtype` Ctrl+V auto-paste that is off by default (`LinuxAutoPaste`; the paste target cannot be verified on Wayland, opt in with `NAGORI_LINUX_AUTO_PASTE=1`), frontmost-app probe unsupported (no Wayland API exposes it), reported as the `Experimental` tier; hotkey registration is delegated to the Tauri `tauri-plugin-global-shortcut` shell (X11-only — fails with `Unsupported` on a pure Wayland session) |
| `nagori-platform-native` | Per-OS adapter wiring shared by `nagori-cli` (daemon + direct copy/paste) and `apps/desktop`. `build_native_runtime(store, options)` returns a `NagoriRuntime` plus the auxiliary clipboard reader / window handles, picking the right concrete `nagori-platform-{macos,windows,linux}` adapter at compile time. Centralises the Linux Wayland error annotation so both call sites surface the same compositor-requirement hint. |
| `nagori-ai` | Cross-platform AI engine: the `AiActionEngine` trait + `AiEngine`, the `(action, provider) → backend` resolver, the `TextGenerator` / `Translator` / `Embedder` backend traits, a deterministic `MockBackend`, the rule-based quick-action runner, and the redactor. No platform deps |
| `nagori-ai-apple` | macOS-only Apple on-device AI bridge. Isolates the Swift / FoundationModels / Translation / NaturalLanguage build/link deps behind a Swift static library: `AppleFoundationBackend` (a `nagori-ai` `TextGenerator` that streams on-device text — summaries, rewrites, Markdown reformatting, task extraction, code explanations — via `SystemLanguageModel`), `AppleTranslateBackend` (a `Translator` over `TranslationSession` with `NLLanguageRecognizer` source detection), `AppleEmbedderBackend` (an `Embedder` over `NLContextualEmbedding` for semantic search), Apple Intelligence availability probe (with cross-platform mock fixtures), longest-common-prefix delta-isation of partial snapshots, and a Tokio-mpsc stream with cancellation |
| `nagori-ipc` | Newline-delimited JSON over a per-platform transport (Unix domain socket on Unix, Win32 named pipe on Windows); auth-token handshake, request/response DTOs |
| `nagori-daemon` | `NagoriRuntime` façade, capture loop, maintenance jobs, the background semantic-index worker, IPC server, in-memory search cache |
| `nagori-cli` | `nagori` binary; clap commands, plain/JSON/JSONL output, IPC client + read-only DB fallback |
| `apps/desktop` | Tauri 2 shell + Svelte 5 frontend; thin command layer over `NagoriRuntime`. `AppState::build` delegates platform adapter selection to `nagori-platform-native::build_native_runtime`, so the Linux Wayland missing-data-control hint is shared with the CLI daemon path. The system tray (macOS menu bar / Windows notification area / Linux StatusNotifierItem), palette commands, autostart, global-shortcut registration and updater plugin are wired on every OS; capabilities that genuinely cannot exist off macOS (secure-input detection, sleep/wake pasteboard-sequence handling, X11-only global hotkeys on a pure Wayland session) remain `Unsupported` and surface to the UI as such. |

Repository layout (abbreviated):

```text
apps/
  desktop/                  # Tauri + Svelte palette and settings UI
crates/
  nagori-core/ nagori-storage/ nagori-search/
  nagori-platform/ nagori-platform-macos/
  nagori-platform-windows/ nagori-platform-linux/
  nagori-platform-native/
  nagori-ai/ nagori-ai-apple/ nagori-ipc/ nagori-daemon/ nagori-cli/
docs/                       # CLI / IPC / permissions / release notes
```

---

## 3. Runtime topology

`NagoriRuntime` is the shared façade: it holds the SQLite store, the
search-cache handle, the settings broadcast channel
(`tokio::sync::watch`), and the AI / clipboard / paste adapters built
through `NagoriRuntimeBuilder`. Long-running work (capture loop,
maintenance jobs, settings subscribers, IPC accept loop) is spawned by
the **host** — the Tauri shell (`apps/desktop/src-tauri/src/state/startup.rs`)
or `run_daemon` in `nagori-daemon::serve` — onto the host's tokio
executor, with the runtime handed in by reference. Surfaces attach to
the same runtime instance:

```text
apps/desktop (Tauri)
  ├─ Svelte WebView UI
  ├─ Tauri commands  ────► NagoriRuntime ──► SqliteStore
  ├─ tray + autostart      AppState spawns:    + search cache
  └─ AppState              · capture loop      + action runner
       └ spawns tasks      · settings sub      + platform adapters
                           · maintenance

nagori-cli (`--ipc` / `--auto-ipc`)
  └─ IpcClient ──► Unix socket / named pipe ──► IpcRequest / IpcEnvelope
                                       │
nagori-cli `daemon run`                ▼
  └─ run_daemon ──► accept_loop ──► NagoriRuntime.handle_ipc
```

Two execution modes:

- **In-process (desktop)** — the Tauri shell builds a `NagoriRuntime`
  via `NagoriRuntimeBuilder` and Tauri commands call its methods
  directly. `AppState::spawn_background_tasks` and
  `spawn_settings_subscribers` (`apps/desktop/src-tauri/src/lib.rs`)
  start the capture loop and settings fan-out; the same five background
  workers (capture, maintenance, semantic index, ngram backfill, AI
  stale-request watchdog) run under the same `supervise_worker` policy as
  the daemon (see below), so a panic no longer leaves the app running with
  a dead loop. The desktop also hosts the **CLI IPC endpoint**
  (`nagori_daemon::spawn_cli_ipc_supervisor`): while the app runs and
  `cli_ipc_enabled` is on, `nagori` write commands reach the GUI's
  runtime over the same socket / pipe a headless daemon would serve, so
  the search cache is invalidated and the palette reflects them
  immediately: IPC write requests bump the runtime's external-mutation
  watch channel, which a forwarder task relays to the palette's
  `clipboard_changed` refresh event (clipboard captures and the
  palette's own commands already have their own refresh paths). The
  host is fail-closed — it serves only after the
  persisted settings loaded and only when the single-instance lock is
  held — and an initial bind failure arms a backoff retry instead of
  aborting the app. `AppState::try_new_at`
  first takes the single-instance lock (`nagori_storage::ProcessLock`
  over the DB directory) before opening the store, so a second launch —
  or a standalone daemon sharing the same data directory — is refused
  rather than running migrations and a second capture loop against the
  same store. A duplicate launch surfaces the refusal in the startup
  fallback window; see [§11](#11-ipc-boundary) for the lock semantics
  shared with the daemon.
- **Out-of-process (daemon + CLI)** — `nagori daemon run` calls
  `nagori-daemon::serve::run_daemon`, which spawns the same kind of
  background tasks plus an IPC accept loop (Unix-domain socket on
  macOS / Linux, named pipe on Windows), then dispatches every request
  through `NagoriRuntime::handle_ipc`. Each long-running worker (capture,
  maintenance, semantic index, AI stale-request watchdog) runs under
  `supervise_worker`: a panic or
  unexpected early return — while shutdown was *not* requested — is logged
  and the worker is respawned after an exponential backoff, so a crashed
  loop can no longer leave the daemon serving with a dead worker and a
  stale health snapshot. The one-shot ngram backfill is supervised too,
  but only respawns on a panic (a clean completion is terminal). On
  shutdown each supervisor drains its worker within the grace window,
  force-aborting one wedged in an un-cancellable `spawn_blocking`. The IPC
  accept loop keeps its own supervisor (backoff restart + liveness probe).
  CLI calls with
  `--ipc <endpoint>` / `--auto-ipc` route through that transport;
  `--db <path>` is a read/write fallback that bypasses the daemon and
  is documented as **repair / offline mode** in
  [`docs/cli.md`](./docs/cli.md). Direct *writes* — via `--db` or the
  automatic routing when neither flag is given — first take the same
  store-directory `ProcessLock` the app and daemon hold (computed from
  the canonicalized DB path so a symlinked alias cannot dodge it), so
  they only proceed when nothing owns the store and can never desync a
  running instance's caches.

The two surfaces speak different DTOs on purpose: the daemon serves
`IpcRequest` / `IpcResponse` (`nagori-ipc::protocol`) wrapped in an
authenticated `IpcEnvelope`, while Tauri commands return camelCase
DTOs from `apps/desktop/src-tauri/src/dto.rs`. Both call the same
`NagoriRuntime` methods, so capture, search, paste, and AI behaviour
stay identical regardless of entry point.

---

## 4. Capture pipeline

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
  [section 8](#8-search) for why.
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

---

## 5. Domain model

Types live in `nagori-core` (`model.rs`, `settings.rs`, `policy.rs`,
`services/search.rs`).

**`ClipboardEntry`** — the unit of history. Wraps `ClipboardContent`,
`EntryMetadata`, `SearchDocument`, `Sensitivity`, and `EntryLifecycle`.

**`ClipboardContent`** — kind-tagged enum:
`Text` / `Url` / `Code` / `Image` / `FileList` / `RichText` / `Unknown`.

- `TextContent` / `UrlContent` / `CodeContent` carry plain strings plus
  derived metadata (counts, normalized URL, language hint). `CodeContent`'s
  `language_hint` is filled by `model::code_language::detect` at
  classification time (see [section 4](#4-capture-pipeline)); minified
  single-line JSON also tips `looks_like_code` so it lands as `Code` with a
  `json` hint rather than plain `Text`.
- `ImageContent` carries optional in-memory `pending_bytes` that flow
  from capture → factory → storage; after insertion the bytes live in
  `entry_representations.payload_blob` (the `role = 'primary'` row owned
  by the entry) and the field is always `None` post-deserialisation. Its
  `width`/`height` are populated by the capture-loop header probe (see
  [section 4](#4-capture-pipeline)), not the factory.
- `RichTextContent` keeps `plain_text` (for FTS / ngrams) and an optional
  `markup` payload tagged `Html` or `Rtf` for preview rendering.
- `FileListContent` flattens `NSPasteboardTypeFileURL` URLs into POSIX
  paths plus a `display_text` newline-joined form for search.

Payload storage is uniform: every captured representation (primary,
plain fallback, alternative) writes one row in `entry_representations`
with either inline `text_content` or a binary `payload_blob`. The
domain model no longer needs a per-kind storage discriminator — the
representation rows are the source of truth.

**`EntryMetadata`** — timestamps, source app (`bundle_id`, `name`,
`executable_path`), use count, `ContentHash` (SHA-256 over the primary
body — kept as a stable fingerprint for telemetry and for entries that
never built a representation set), and `representation_set_hash` (the
actual dedupe key the storage layer enforces). The set hash is SHA-256
over a canonical encoding of every persisted representation
(`role|mime|ordinal|sha256(payload)` rows, joined with newlines after
sorting), so dedup can recognise "same representation set" separately
from "same primary body". Snapshot-derived entries carry a canonical set
hash computed by `factory::compute_representation_set_hash`, even for a
single-representation set. Entries stored with nothing but their primary body
(CLI `add_text`, an edited body, and Secret entries whose alternatives were
cleared during classification, which also stops a redacted body from being
fingerprinted against the original markup) use `primary_only_set_hash`: for
text, URLs and code that is the hash a capture of the same text alone has, so
one plain text is one entry however it arrived, and an edit that would repeat
a copied text is refused. Rich text, file lists, images, and an entry whose
secret was only in its markup mirror `content_hash` there and never merge with
the plain text they read as.
Migration 112 moved the entries of earlier builds to this rule and folded
pairs that turned out to hold the same text into one: the pinned entry stays,
the other's name and aliases become aliases of it, and the stricter
sensitivity wins together with its redacted search text.

**`pending_representations`** (`Vec<StoredClipboardRepresentation>`) —
an in-memory-only field on `ClipboardEntry` (`#[serde(skip)]`) that
carries every allowlisted, magic-number-validated, non-empty
representation a snapshot produced. The factory fills it in
`EntryFactory::from_snapshot`; the storage layer drains it into
`entry_representations`; the field is always empty after a database
round-trip (the persisted rows are the source of truth). Each entry
records a `role` (`Primary` / `PlainFallback` / `Alternative`), a
canonical `mime_type`, an `ordinal`, and a typed `data` (`InlineText`,
`DatabaseBlob`, or `FilePaths`). The capture pipeline runs
`ClipboardEntry::trim_alternatives_to_budget` so each content kind's
representations fit its own budget — image reps against
`MAX_IMAGE_ENTRY_SIZE_BYTES`, text/rich/file reps against
`MAX_ENTRY_SIZE_BYTES` — over the full set; the primary is preserved even
if oversized — that case is rejected upstream by the `payload_bytes` guard
before classification.

**`SearchDocument`** — title, preview, `normalized_text`, tokens,
language. Indexed by both FTS5 and the ngram table.

**`Sensitivity`** + **`SensitivityReason`** — policy classification
(`Unknown` / `Public` / `Private` / `Secret` / `Blocked`) plus the
detector that triggered (`ApiKeyPattern`, `JwtPattern`, …).

**`EntryLifecycle`** — `pinned`, `archived`, `deleted_at`, `expires_at`.

**`RecognizedText`** / **`TextRecognizer`** — text recognized in an image,
line by line, each line with a `TextBounds` box as fractions of the image
size (top-left origin), and the on-device recognizer seam that produces it.
`nagori-ai-apple::AppleTextRecognizer` implements it over Vision's
`VNRecognizeTextRequest` (accurate level, Japanese and English, language
correction on) through a synchronous Swift export that hands the lines back
as a tab-separated frame.

**`EntryLabel`** — a user-given `name` plus `aliases` (extra words that should
find the entry), validated and tidied by `EntryLabel::new` (trimmed, inner
whitespace collapsed, duplicate aliases dropped, at most 80 characters each and
20 aliases). It is not part of `ClipboardEntry`: it lives in its own table so a
rename never rewrites the body index and a body edit never drops the name.
Naming an entry also pins it, in the same transaction as the name
(`SqliteStore::set_label`), since a name exists to recall the entry later: a
named entry is never left unprotected from retention or a history clear.
Clearing the name keeps the pin.

**`ClipboardSnapshot`** + **`ClipboardRepresentation`** — raw OS read.
The platform adapter returns this; the factory turns it into a domain
entry.

**`SearchQuery`** / **`SearchMode`** / **`SearchFilters`** /
**`SearchResult`** / **`RankReason`** — query DTOs and result scoring
metadata. `SearchMode::Auto` lets the planner pick an FTS, ngram, or
hybrid path.

**`AiAction`** / **`AiActionId`** / **`AiInputPolicy`** /
**`AiOutput`** — AI surface types. `AiInputPolicy` governs whether a
remote provider may see the raw entry, whether redaction is required,
and the maximum payload size.

Refer to the source for exact field shapes; this document does not
duplicate them.

---

## 6. Dependency rules

```text
apps/desktop ──► nagori-daemon ──┐
              ├► nagori-ai       │
              ├► nagori-core     ├──► nagori-core
              ├► nagori-ipc      │
              ├► nagori-platform │
              ├► nagori-search   │
              └► nagori-storage  │
                 nagori-platform-macos (target = macOS)
                                  │
nagori-cli ──► nagori-ipc ────────┤
            ├► nagori-daemon (only when hosting the daemon)
            └► nagori-core / storage / search / platform / ai

nagori-daemon ──► nagori-core / storage / search / platform / ai / ipc

nagori-storage / nagori-search / nagori-ai ──► nagori-core
nagori-platform-{macos,windows,linux} ──► nagori-platform ──► nagori-core
```

- `nagori-core` must not depend on Tauri, SQLite, OS APIs, or AI provider
  SDKs.
- `nagori-storage` and `nagori-search` both depend on `nagori-core`, and
  may depend on each other for FTS integration. The direction is one-way:
  domain logic stays unaware of SQLite specifics.
- `nagori-platform` defines traits only. Platform-specific code lives in
  `nagori-platform-{macos,windows,linux}` and is selected through target
  gates in the host's `Cargo.toml`.
- `nagori-daemon` composes everything. The desktop shell **also** depends
  directly on `nagori-core`, `nagori-storage`, `nagori-search`,
  `nagori-platform`, `nagori-ipc`, and `nagori-ai` because the Tauri
  command layer wires its own DTOs and uses platform traits (e.g.
  `state.window.activate_app()`) outside the runtime façade. CLI depends
  on `nagori-ipc` for the wire protocol and on `nagori-daemon` only when
  running as a daemon host.
- `nagori-ai` depends only on `nagori-core` so providers stay swappable.

---

## 7. Storage

**Engine:** SQLite via `rusqlite` with a single connection pool, WAL
journal mode, and `synchronous = NORMAL`. The `SqliteStore` exposes both
the repository trait impls and a `SearchCandidateProvider` for
`SearchService`.

A call that finds every connection in use waits at most 7 s, then fails with a
storage error that `is_wait_timeout` tells apart from SQLite's own busy error;
nothing has been read or written at that point, and a capture that hits it is
retried on the next tick. The limit is longer than the 5 s `busy_timeout`, so a
connection stuck behind the writer lock comes back first, and two such waits in
a row still end before the IPC client's 15 s deadline. It bounds the wait, not
the query. A search spends one limit across its admission slot and its
connection. The log records `db_wait_timed_out`, and `db_wait_slow` for a wait
of a second or more that was served, with the reason and duration only.

**Schema versioning:** `PRAGMA user_version` plus a static
`MIGRATIONS: &[(i64, &str)]` table inside `nagori-storage`. Migrations
are forward-only; downgrades are not supported.

**Timestamps:** every `*_at` column is written only through `format_time`,
as fixed-width UTC RFC 3339 text (`YYYY-MM-DDTHH:MM:SS.nnnnnnnnnZ`, always
nine fractional digits). Retention sweeps, period filters, and recency / LRU
ordering compare these columns as text, which matches instant order only
because every value shares one offset and one width. The compared columns
(`entries.created_at` / `updated_at` / `last_used_at`,
`entry_thumbnails.last_accessed_at`, `audit_events.created_at`) were
rewritten to that width on upgrade; the rest are only parsed back and may
still hold the older trimmed layout.

**Tables:**

| Table | Purpose |
|-------|---------|
| `entries` | Full entry rows. Owns metadata only; the payload bytes (text, image, etc.) live in `entry_representations`. The `representation_set_hash` column carries the joint hash of the entry's representations and is the unique dedupe key over live rows, so two snapshots with the same primary text but different HTML/RTF/file-list alternatives land in distinct rows. The denormalised `total_byte_count` column is maintained by triggers on `entry_representations` so the retention/byte-budget paths read a single column instead of joining and summing. |
| `entry_representations` | Per-representation payload rows owned by an entry (`entry_id` FK with `ON DELETE CASCADE`). Each row carries `role`, `mime_type`, `platform_format`, `ordinal`, exactly one of inline `text_content` or `payload_blob`, and a denormalised `byte_count` used by the retention budget. Snapshot captures persist one row per validated representation: `role = 'primary'` for the chosen body, `role = 'plain_fallback'` for the sibling `text/plain` of a paired `RichText`, and `role = 'alternative'` for the remainder (HTML, RTF, image bytes, file URLs). Synthesised entries (CLI `add_text`, redacted Secret rows) still write a single `primary` row. `(entry_id, role, ordinal)` is unique. |
| `entry_thumbnails` | Derived 512px raster previews for `Image`-kind entries (and file lists that carried an accompanying image render) (JPEG for opaque sources, PNG for sources carrying alpha so transparent pixels survive into the inline preview), keyed by `entry_id` with `ON DELETE CASCADE`. Strictly a cache: rows are generated lazily on the first preview request, are regenerable from the primary representation, and an LRU sweep keyed on `last_accessed_at` (touched on every `get_thumbnail` hit) enforces `AppSettings::max_thumbnail_total_bytes` (default 64 MiB). Kept in a dedicated table (rather than in `entry_representations`) so a paste / copy-back can never accidentally hand a downscaled raster to the host clipboard. |
| `entry_text_recognition` | Text recognized in image entries, keyed by `entry_id` with `ON DELETE CASCADE`. `content_hash` pins a row to the image bytes it was read from, `status` records an image that could not be read (`failed`) so the background indexer does not retry it, and `text` / `lines_json` hold the recognized text already shaped by the privacy policy. The same text is written into the image's `search_documents.normalized_text`, which is how an image is found by what it shows. |
| `entry_labels` | User-given name and aliases per entry (`EntryLabel`), keyed by `entry_id` with `ON DELETE CASCADE`. `search_text` holds the newline-delimited normalized name and aliases (with a leading and trailing newline), which the label search branch scans to classify a whole-term, prefix, or substring hit. Only the entries a user named have a row, so the scan needs no index. |
| `search_documents` | Title, preview, normalized text per entry — the source of truth for what FTS / trigram / ngrams index. Carries an explicit `doc_id INTEGER PRIMARY KEY` so the rowid is stable across `VACUUM` and the FTS5 external-content pointer remains valid. `ngram_index_version` records which gram-generator revision built the row's grams so an upgrade can rebuild stale rows in the background. |
| `search_fts` | FTS5 external-content virtual table (`content = 'search_documents'`, `content_rowid = 'doc_id'`) over `title` / `preview` / `normalized_text` (`unicode61`). Kept in sync by `AFTER INSERT/DELETE/UPDATE` triggers on `search_documents`; application code never writes to it directly. FTS5's `secure-delete` option is on (persisted in `search_fts_config`), so a delete rewrites the segment holding the removed tokens instead of only appending a delete marker that leaves them readable in `search_fts_data`. |
| `search_trigram` | FTS5 external-content `trigram` table (`content = 'search_documents'`, `content_rowid = 'doc_id'`) over `normalized_text`, with `detail = 'none'` and `columnsize = 0` because it only answers trigram-term `MATCH` probes. Kept in sync by its own `AFTER INSERT/DELETE/UPDATE OF normalized_text` triggers on `search_documents`, with `secure-delete` on like `search_fts`. Serves the substring branch for queries of three or more characters (see [section 8](#8-search)). |
| `ngrams` | `(gram, entry_id, position)` triples for CJK partial-match lookup, capped at `MAX_NGRAM_INPUT_CHARS` (4096) characters per entry. `entry_id` FK to `entries(id)` with `ON DELETE CASCADE` so hard-deletes don't leak posting rows. |
| `entry_embeddings` | On-device semantic-search vectors (`semantic-index` feature). One row per entry: a little-endian float32 `vector` BLOB ranked by `sqlite-vec`'s `vec_distance_cosine`, the runtime `dimension`, and the source `content_hash`. `entry_id` FK with `ON DELETE CASCADE`. A per-entry delete is *soft* (the vector stays in the file, filtered out at query time), while retention sweeps and clear-on-quit *hard-delete* the entry, so the cascade drops its vector in the same transaction. *Clear history* tombstones first and the deferred purge it kicks drops the vector moments later. |
| `semantic_index_meta` | Singleton row recording the embedding model (`model_identifier` / `revision` / `dimension` / `max_sequence_length` / `index_version`) and the privacy-policy fingerprint (`policy_hash`, from `AppSettings::semantic_policy_hash`) the stored vectors were produced with, so a model *or policy* change clears the index and triggers a rebuild instead of mixing incompatible spaces or serving vectors the current policy forbids. |
| `semantic_exclusions` | Tombstones for entries the semantic indexer refused to embed because the *current* policy re-assesses their stored text as `Secret` / `Blocked` (the capture-time `sensitivity` is frozen, so a later rule can't flip it). Keyed by `entry_id` (FK, `ON DELETE CASCADE`) with the refusing `content_hash`, so a rewritten entry is re-assessed; cleared together with the vectors on every rebuild. Keeps refused rows out of the pending backlog so backfill drains. |
| `settings` | Key/value persistence for `AppSettings`. |
| `audit_events` | Capture / policy events (block, redact, etc.). Never stores raw clipboard content. |

**Image bytes** stay inline (in the primary `entry_representations` row)
because typical clipboard images are sub-MiB and SQLite handles that
size cheaply; flowing them through a content-addressed file store was
not worth the extra failure modes for the size class. The frontend
streams them lazily via the `nagori-image://` Tauri custom URI scheme so
the WebView fetches `nagori-image://localhost/<entry_id>` like any other
`<img src>`. The handler returns 403 for
`Sensitivity::Private | Secret | Blocked` so secret imagery never
reaches the WebView.

**Source-app icons.** The palette's leading column and the preview footer
fetch `nagori-image://localhost/app-icon/<entry_id>`, the icon of the app the
entry was copied from (`apps/desktop/src-tauri/src/app_icon.rs`). On macOS
the shell locates the app bundle by the recorded bundle id, or by the
outermost `.app` around the recorded executable, and renders Finder's icon
for it to a 44px PNG on a blocking thread (`nagori_platform_macos::app_icon_png`,
bounded by a 2 s timeout). Each request reads only the entry's source and
sensitivity (`SqliteStore::get_entry_source`), never its body or search
document. The result — including "no bundle on disk" — is cached in memory
per app (bundle id, else executable path) for up to 256 apps in a shared
slot, so concurrent requests for rows from one app wait on a single render and
later ones are served without touching `AppKit`; rows request their icon
lazily, as they scroll into view.
The icon names only the app, never the entry's content, so it is served
whatever the sensitivity except for Blocked entries (403); eligibility is
checked again after a cold render, and responses are `no-store`, so an answer
never outlives the entry it was given for. Rendering runs inside an
autorelease pool, since the blocking worker has none of its own. Other platforms
answer 404, and the frontend does not ask off macOS; until an icon loads, or
when it cannot, the row keeps its kind glyph in the same 24px slot, so
rendering a result never waits for an icon.

**Thumbnails.** Inline preview rows fetch
`nagori-image://localhost/thumb/<entry_id>` instead of the original
payload — the daemon's `nagori-daemon::thumbnails` module decodes,
downscales to 512px, and re-encodes capped at 256 KiB per row. The
encoder branches on the source's alpha channel: opaque images take a
JPEG path (quality 85, then 60 on overflow); images carrying alpha
take a PNG path so transparent pixels survive into the inline
preview and the expanded view of the original payload shows the same
picture. A header-only dimension probe rejects encoded payloads whose
advertised canvas would breach `MAX_DECODED_IMAGE_PIXELS` so a forged
PNG IHDR cannot force the decoder to materialise a multi-GB buffer.
Generation is gated two ways before any task is spawned: an in-memory
`HashSet<EntryId>` collapses a burst of opens on the *same* entry to one
decoder, and a global decode-pool semaphore admits the request only if a slot
is free — both are acquired *before* `tokio::spawn`, so a burst of misses
against *distinct* entries (an image-heavy scroll, a prefetch sweep) is bounded
to the pool size instead of piling up detached tasks each parked on the
semaphore and each ready to allocate a large decode buffer. That pool is sized
at half the host's cores, capped at four: decoding is CPU-bound and shares the
blocking pool with the per-keystroke search fan-out and the capture tick, so
leaving half the cores to that latency-critical work keeps an image-heavy
scroll from lengthening the next keystroke, while the cap holds peak RSS down
however many cores the host has. A rejected request
is retried on the next fetch (the `503` path below) once a slot frees. The same
`is_text_safe_for_default_output` sensitivity check that gates the
original-payload scheme handler is re-asserted inside the generator
before the thumbnail is written so a Private / Secret / Blocked
entry never produces a derived artifact. The thumbnail source is
normally the entry's primary image payload; a file list keeps its
primary as the joined paths (text), so for that kind the generator
falls back to an `image/*` representation the clip carried alongside
the file URLs (e.g. a presentation copied from Finder that also placed
a slide render on the clipboard). The file-list preview pane surfaces
that as a small supplementary thumbnail; the fallback reuses the same
sensitivity gate and signature validation, so it adds no new exposure.
The scheme handler returns
`503 Service Unavailable` + `Retry-After: 1` on miss; the frontend
re-fetches once on a fixed cadence (the `<img onerror>` event exposes
neither the status code nor headers), and on a second miss falls
back to the original payload URL so the row still renders. The
`MaintenanceService` applies `enforce_thumbnail_budget` after the
regular retention sweep, evicting the least-recently-accessed rows
first.

**Retention budget.** `enforce_total_bytes` sums every live, unpinned
entry's denormalised `total_byte_count` (maintained by triggers on
`entry_representations`, so the budget total is a single-table
aggregate over the live partition rather than a JOIN+SUM) and evicts
oldest-first when the budget is exceeded. Pinned entries sit outside
`max_total_bytes` entirely, the same way `history_retention_count`
counts only unpinned rows: they are never evicted and their bytes are
not charged against the cap. Charging them would let a pinned set
larger than the cap empty the unpinned history on every sweep while
the total still stayed over budget. The on-disk total can therefore
exceed `max_total_bytes` by the size of the pinned set. Eviction — like the count /
age sweeps and clear-on-quit — **hard-deletes** the
parent `entries` row, so `ON DELETE CASCADE` (plus `recursive_triggers`
firing the `search_documents_ad_fts` sync trigger) drops the row's
representations, blobs, embeddings, thumbnails, and search / ngram
index in the same transaction. Retention therefore reclaims disk (a
later vacuum from the maintenance sweep then shrinks the file) rather
than tombstoning rows that grow it forever. The count and age sweeps
commit in rounds of at most `HARD_DELETE_BATCH` rows and the byte budget in
rounds of at most `TOTAL_BYTES_EVICTION_BATCH`, each on a freshly checked-out
connection opened with `BEGIN IMMEDIATE`, and pause for `HARD_DELETE_YIELD`
(longer than the busy handler's 100 ms retry ceiling) whenever they have held
the writer for `HARD_DELETE_HOLD` since the last pause, so a capture waiting on the writer is guaranteed its turn; a round that fails
still checkpoints the ones already committed. Shrinking a 20k-entry history
to one row in a single transaction measured ~25 s and made a concurrent
capture fail with `database is locked`, losing any clip copied before the
capture loop's retry. A round also stops at `HARD_DELETE_BATCH_BYTES`
(512 KiB) of payload, but always takes at least one row: the cost of a delete
follows the text the FTS indexes have to drop, and one 512 KB entry of dense
Japanese measured ~2.5 s, so a full row batch of large texts would outlast the
busy timeout by itself. Each round re-selects from the current table, so a
capture committed between rounds is trimmed or budgeted like any other
row. Per-entry deletes
(`delete_entry`) soft-delete by default, but
`permanent_delete_on_delete` switches that surface to the same immediate
hard-delete primitive. Secret rows are always hard-deleted immediately, and
`purge_deleted` / the desktop's **Purge deleted entries now** command reclaim
any remaining tombstones.

**Clear history is two-phase.** The hard delete above is far too slow to sit on
an interactive path: on a 100k-entry history the single cascading transaction
measures ~129 s (~13 s at 20k), and readers stay on the pre-commit snapshot for
its whole duration — the user clears their clipboard and the palette keeps
serving it. `tombstone_non_pinned` therefore stamps `deleted_at` on every
non-pinned row instead (~1 s at 100k, ~170 ms at 20k) and hard-deletes `Secret`
rows inline; every live query already filters `deleted_at IS NULL`, so the
history leaves the palette, the CLI, and search the moment it commits. The
runtime then fires a maintenance kick (a watch channel the maintenance
supervisor selects on beside its periodic timer) so the deferred
`purge_deleted` reclaims the rows within seconds rather than at the next
30-minute tick — and a sweep that *fails* retries in a minute rather than
leaving those bodies for the full interval. `purge_deleted` itself commits in the same
short rounds, so a 100k backlog cannot hold
the single writer for the whole reclaim and starve captures behind it. Unlike
`mark_deleted` — which drops a tombstoned row's search / ngram rows eagerly
because that tombstone can sit until the next sweep — the bulk tombstone leaves
them to the same cascade that drops the bodies, which is exactly the expensive
part being deferred. Clear-on-quit keeps the synchronous `clear_non_pinned`:
the app is exiting, so there is no later moment to run a purge in. The same goes
for `nagori clear --all` run against the store directly: `purge_history`
hard-deletes every unpinned and every tombstoned row in batches, by row state
alone, so a row stamped in the future does not survive a clock that was set
back. The maintenance sweep's vacuum is batched for the same reason. Databases run in
`auto_vacuum = INCREMENTAL`, so the sweep hands free pages back to the
filesystem with `incremental_vacuum` in 2048-page chunks, each its own short
write transaction, rather than rewriting the whole file under the single
writer. A database created before that mode is `auto_vacuum = NONE`; its first
vacuum is a one-time full `VACUUM` that switches the mode. That rebuild runs
with `temp_store = FILE` because `VACUUM` builds a complete temporary copy of
the database, and under the connections' usual `temp_store = MEMORY` that
copy sits in RAM (peak RSS ~790 MB for a 600 MB database, versus ~180 MB with
`FILE`). The vacuum is also deferred one round: the one-time rebuild holds the
writer long enough to push a concurrent capture past its `busy_timeout`, and
the sweep that would earn it is the one the user's clear just kicked. A
qualifying sweep arms the vacuum and the *next* one pays for it, typically
while the app is idle.

Hard-delete reclaims the rows; `secure_delete = ON` (set on every pooled
connection) zeroes their freed pages so the content is not recoverable
from the freelist, and the explicit purge paths (`clear_non_pinned`,
`clear_older_than`, `purge_history`, `purge_deleted`, `hard_delete_entry`) follow up with
`wal_checkpoint(TRUNCATE)` so the pre-deletion bytes do not survive in
historical WAL frames. This is residue reduction inside the file, **not**
encryption — see [section 19](#19-security-notes). The maintenance vacuum
ends with the same truncate, since it writes every page it moves through the
WAL. Outside those paths `journal_size_limit` (16 MiB) bounds the sidecar: a
checkpoint alone only rewinds the WAL and leaves the file at its high-water
mark, so without the limit one large image capture would pin a sidecar that
size for the life of the process.

**At-rest protection:** the database file mode is forced to `0600` and
the parent directory to `0700` on creation. The DB itself is **not**
encrypted — full-disk encryption is the at-rest baseline and app-level DB
encryption is intentionally deferred (see [section 19](#19-security-notes)
for the decision and its rationale). Encryption-at-rest migration is
therefore unscoped; if it is ever revisited, an export/import path is
preferred over an in-place plaintext→encrypted flip, which would have to
fold the WAL/SHM sidecars back into the main file before re-keying.
`MIGRATIONS` stays plaintext schema-only regardless — encryption would
live below the schema in `SqliteStore::open`, not in a migration.
`detect_cloud_sync` (`nagori-core::storage_location`) flags the one
at-rest leak a user can trip into without disk encryption — the data
directory sitting inside a cloud-sync folder — surfaced by the desktop
Privacy panel and `nagori doctor`'s local-DB arm (see
[section 19](#19-security-notes)).

---

## 8. Search

**Pipeline.** `SearchService` (in `nagori-core::services::search`)
orchestrates a `SearchCandidateProvider` (storage primitive) and a
`Ranker`. `SqliteStore` provides both an inherent `search()` shortcut
and the `SearchCandidateProvider` impl; `nagori-search::DefaultRanker`
supplies the scoring used by the daemon and tests.

**Plans.** `SearchPlan::resolve(mode, normalized)` chooses between
`Recent` (empty query), exact substring, FTS, ngram, and hybrid plans.
Hybrid plans fan substring / FTS / ngram candidate fetches out
concurrently via `tokio::try_join!`, and the storage layer hands each
branch its own pooled SQLite connection so they run truly in parallel
under WAL — readers do not block each other and an in-flight capture
write does not stall search.

**Pinned section.** The palette's unfiltered recent listing sets
`SearchQuery::pinned_section`. `SearchService` then fetches the pinned rows
(up to `MAX_RESULT_LIMIT`) and `limit` unpinned rows (`exclude_pinned`) as two
recent listings — read in one transaction (`recent_entries_sectioned`), so an
entry pinned or unpinned meanwhile lands in exactly one half — and returns them
in that order, so `limit` pages only the
history and a long pin list never pushes the newest copies off the page. The
palette keeps the pins in a section above the history whose header opens and
folds it. That header choice lasts for the app session (reopening, pasting,
clearing the search keep it; before any choice the section is open), while
openings the palette makes on its own — arrow-up into the pins, a pin in the
multi-selection, a list with nothing but pins — never change it. An open
section lists its first three pins (fewer when the palette shows few rows, and
none — the section opens folded — when it shows four or fewer) and offers the
rest from a *Show all* button beside the header; arrow-up from the newest
history row lists them all and lands on the last pin, and the header opens at
the first pin. Scrolling back to the top on a reopen keeps the selected row in
view. Every listing and reopening
selects the newest history row, so Enter keeps pasting the latest copy with
the pins on screen. The section cannot fold while the multi-selection holds
one of its pins, and its header says why.
An open section that reached the cap says so and points to
search for the rest. Typed queries and filtered listings rank pins with every
other row instead.

**Further pages.** A score depends on the clock, on use counts and on how many
candidates were fetched, so re-running a search for a later page could repeat
or skip entries. `SearchService::rank` instead orders everything a query
matches once (`Ranking`: ids plus the score and reasons, no rows), and
`SearchService::rows` reads any stretch of that order by id, so a row always
shows the entry as it is now. The first page stays the plain search above and
costs the same; the order is worked out only when a second page is asked for.
Each branch then contributes up to `MAX_RANKED_CANDIDATES` within a 64 MiB
budget that is freed as soon as the order is known, and a recent listing reads
ids only. A branch that filled its share marks the ranking `truncated`, so the
end of the list is never presented as the end of the matches. A use-count
order needs no special case, because no cursor is derived from the sort key.

`NagoriRuntime` keeps one search session (`search_session.rs`): the order of
the newest search that was continued, minus the rows already listed. An entry
that the wider candidate fetch ranks among the listed rows therefore opens the
next page rather than being lost. `search_rest` starts the session,
`search_next` reads on from a cursor (the same cursor answers the same stretch,
so a failed page can be retried, and entries deleted meanwhile are made up
for), and `search_rows` re-reads rows already on screen. Nothing holds a
database transaction between pages. A newer continuation replaces the session,
a new palette search or hiding the palette drops it, and a cursor into a session
that is gone fails with `NotFound`.

**Actions follow the pressed row.** A paste, copy, pin or delete settles any
pending search before it reads the selection. When the list on screen already
answered the typed query, the row highlighted at the key press is the target:
if a refresh landing meanwhile (a pin toggle, a capture, a delete elsewhere)
removed it, the cursor falls to a neighbour, so the action is dropped with a
status note instead of acting on an entry the user never picked. A pointer
click pastes the row it landed on by id, without waiting for a newer query's
results (a key activating a focused row keeps Enter's rule), and pastes
nothing if that row is no longer listed when the click is handled.

**Bounded candidate projection.** Search candidates never carry the stored
`normalized_text`. SQLite computes a typed `TextMatch` (`Exact`, `Prefix`,
`Substring`, or `None`) plus the document character count used by the long-text
penalty, and projects only a capped preview and capped display metadata. This
keeps a maximum-size clipboard body out of the thousands of branch hits that
can coexist before deduplication. Every text search has one 4 MiB budget for
the provider branch vectors; `SearchService` divides it evenly across the
active substring / FTS / ngram branches, and each provider stops collecting in
SQL order before its vector slots plus owned strings would exceed that share.
The merge step moves (never clones) candidates into one deduplicated vector,
so its extra cost is bounded by the slot and index-map overhead of at most the
same rows. Duplicate branch hits merge their strongest `TextMatch` while FTS
and ngram signals remain attached by entry id.

**Names.** Every text plan also runs a label branch
(`SearchCandidateProvider::label_candidates`) next to the substring / FTS /
ngram branches: it scans `entry_labels.search_text` for the normalized query
over the whole live history (names are few, so no recent window applies) and
tags each hit with a `label_match` (`Exact` for a whole name or alias, `Prefix`,
or `Substring`). The merge keeps the strongest `label_match` per entry, and the
ranker adds a name bonus large enough that a name hit outranks a body hit of the
same strength, with `RankReason::NameMatch`. Every candidate projection carries
the entry's name (a primary-key lookup), so named rows show it in recent
listings too.

**Image text.** With *Search text in images* on (`AiSettings::
image_text_index_enabled`, off by default), the daemon's background indexer
(`NagoriRuntime::run_text_recognition_indexer`, supervised together with the
semantic indexer and woken by captures) reads every Public / Unknown image
entry that has no recognition for its current bytes, newest first, through
the wired `TextRecognizer`, and `SqliteStore::record_text_recognition`
stores the result and rewrites the image's search document with the
normalized text — so every text plan (substring, FTS, CJK ngram) finds the
image without a separate branch. The recognized text runs through the
capture classifier first (`shape_recognized_text`): text that reads as
private or secret is redacted as a whole (so a secret spanning lines, such
as a PEM block, is caught) and split back over the recognized lines, and
because the picture itself still shows that content the entry's
sensitivity is raised to match (`Blocked` maps to `Secret`) and its cached
thumbnail is dropped — whether or not the text is stored — and the desktop
is told to refresh, so the preview stops showing the image. Each row
carries the content-policy fingerprint it was shaped under
(`AppSettings::semantic_policy_hash`): a policy edit un-indexes the stale
rows and the images are read again. Masked images are never read (the
payload read itself re-checks readability), an outcome recorded after the
entry's bytes or sensitivity changed is discarded, a failed duplicate read
never replaces a stored recognition, and turning the setting off erases
every row, restores the image documents, and truncates the WAL like other
purges. Storing and erasing are ordered by a runtime `RwLock` gate under
which a store re-checks the setting, so a read that finishes after the
setting was turned off is never written back. The explicit *Extract text*
action (`NagoriRuntime::recognize_entry_text`) works with the setting off
too: it answers from the stored recognition when there is one for the
current policy, reads the image otherwise, and stores the text only while
the setting is on.

**Match excerpts.** A stored preview is the head of the body, so rows that
share an opening (meeting notes, log dumps) all read the same even when each
matched further down. After ranking and truncation, `SearchService` asks the
provider's `match_windows` for the final page only — Public / Unknown rows of
the text-shaped kinds (`Text`, `Code`, `RichText`, `Unknown`) plus images,
whose text is their recognized text (an image has no head preview, so every
match in it yields an excerpt), for text plans
(never `Recent` or `Semantic`). For each row `SQLite` reads the plain body
once, looks for the whole normalized query and then up to three of its words
(longest first) with `instr(lower(body), term)`, and returns only a bounded
window around the first hit; a match within the first
`MATCH_EXCERPT_HEAD_CHARS` characters is already visible and is skipped.
`MatchWindow::excerpt` (core) compacts the window into a one-line excerpt
that leads with a little context (`…接続プールの上限を20に変更…`), narrowing
code to the line holding the match, and the excerpt replaces the row's
`preview`. Masked rows keep their redacted preview because the excerpt would
come from the stored body (the window query re-checks the row's current
sensitivity, since a re-capture can raise it after the candidate was read);
URL rows keep the URL the row parses; images and
file lists keep their own projections. `lower()` folds ASCII only, so
character offsets stay exact, and a match that exists only after NFKC
folding (full-width Latin) or kana folding simply keeps the head preview.
The lookup is cosmetic: a failure leaves the head previews in place.

**Bounded admission + cancellation.** Each candidate fetch runs through
`SqliteStore::run_search_blocking`, which adds two guards over the plain
blocking path. *Bounded admission*: a search-admission semaphore
(`POOL_CAPACITY - 1` permits) is held inside the blocking closure until the
pooled connection is returned, so concurrent — possibly superseded —
fan-outs can't claim every pooled connection and starve capture /
maintenance writes (the reservation holds even for an abandoned query whose
future was dropped). *Real cancellation*: `SearchService::search` owns a
`CancellationToken` whose drop guard fires when the search future is dropped
(a superseded keystroke, or a sibling branch failing the `try_join`); a
`sqlite3_progress_handler` installed on the connection polls that token
throughout statement execution and aborts the LIKE / FTS / ngram query so it
stops and releases its connection promptly instead of running to completion.
The handler is checked for the statement's whole life (closing the race an
after-the-fact `sqlite3_interrupt` would lose) and an RAII guard removes it
before the connection returns to the pool — even on a panic — so a later
borrower of the recycled connection is never aborted by a stale token.
The palette runs one search at a time and queues only the newest request
behind it; each `search_clipboard` call carries a request id, and queuing a
newer request sends `cancel_search` for the running id, so the desktop
command drops its search future (firing the token above) instead of making
the newer keystroke wait. A cancel that reaches the backend before the
search it names has registered is held for that registration, and a late
cancel for a finished search never matches the next request id.

**Hybrid ngram is CJK-scoped.** In the implicit `Hybrid` (Auto) plan the
ngram branch only fires for queries that carry a CJK character, and the
orchestrator passes `NgramQueryMode::CjkOnly` so the provider keeps just
the grams that contain a CJK char. ASCII recall is served by the bounded
substring scan plus safe FTS token-prefix queries for fragments of at least
three characters (the FTS branch runs the whole-token expression first and
lets the prefix expression fill only the remaining candidate budget, so dense
prefix expansions cannot evict exact tokens and every phase stays
`LIMIT`-bounded); shorter fragments stay whole-token queries so a common
one- or two-character prefix cannot expand across most of the FTS vocabulary
before `bm25` applies its result limit. Common ASCII bigrams have the same
posting-list problem in the ngram index, where their `gram IN (...)` union
explodes on large histories. Filtering to CJK grams preserves CJK and mixed-
script recall while shedding that cost; a pure-ASCII Auto query skips ngram
entirely. Auto therefore retains full-history ASCII token-prefix recall from
three characters onward, and the trigram path of the substring branch (see
*Substring scan window* below) adds full-history recall for any substring of
three or more characters that is not dense. One- and two-character ASCII
fragments and typos are limited to the bounded substring window unless they
are complete FTS tokens; explicit
`SearchMode::Fuzzy` remains the full-corpus option and runs the full gram set
(`NgramQueryMode::Full`; the provider still skips ngram for non-CJK queries
longer than eight characters, which substring already covers). Explicit
`FullText` queries keep whole-token FTS semantics.

**Frequent grams stay page-bounded.** A common Han character or a kana run
present in most rows owns a posting list as large as the history, so the
ngram branch never projects candidate columns (the `instr` text match over
the whole normalized body, the preview window) before `LIMIT`: it ranks ids
by gram overlap and recency first and projects only the returned page. When
every query gram has at least `DENSE_GRAM_POSTINGS` postings, it first
walks the recency index over the newest `DENSE_SCAN_WINDOW` live entries,
probing each gram by `(gram, entry_id)`, and stops as soon as the page holds
enough rows carrying every gram — those are exactly the rows the overlap
ranking puts first. A window with too few such rows falls back to the
ranked aggregate, so the walk costs at most one bounded index scan.

**Semantic plan.** `SearchMode::Semantic` resolves to its own plan but
needs a query embedding, so `NagoriRuntime::search` routes it ahead of the
text pipeline: it embeds the query through the wired `Embedder` and ranks
the stored vectors via `SqliteStore::semantic_search` (`sqlite-vec` cosine
distance). The embedder is macOS-only and the index is opt-in, so when it
is disabled or unavailable the runtime returns `Unsupported`; a direct
store/test caller with no embedder gets an empty result set rather than an
error. See [section 14](#14-quick-actions-and-ai-actions) for the index
build pipeline.

**Substring scan window.** The substring branch first tries the trigram
index. `search_trigram` is an FTS5 `trigram` table over each search
document's normalized text, built with `detail = 'none'` and
`columnsize = 0`, so it stays at about half the size of the text it covers.
A query of three or more characters is probed with an FTS5 `MATCH` that
`AND`s its quoted trigrams (up to 32), counting at most
`TRIGRAM_SPARSE_HITS` (2048) + 1 documents that hold all of them. Without
positions that is a superset of the substring matches, so the count caps the
documents the next step re-checks, not just the final matches. The `LIMIT`
cannot stop FTS5 from merging the terms' postings, though: trigrams that are
each common but rarely share a document make the probe walk those postings
to the end, inside FTS5 where the progress handler does not fire. That costs
time linear in the postings (about 2.3 ms at 100k documents), no more than
the window scan below costs on every such query. When the
count stays within the cap, the hits are joined, re-checked against the
escaped `LIKE` pattern the scan uses, and ordered by pin and recency over the
whole history. The probe and the candidate query share one read transaction,
so a capture landing between them cannot push the hits past the probe's
`LIMIT` and cut the newest match. That covers
every plan that runs the substring branch, so Auto finds a rare fragment
anywhere in the history and `Exact` gets the same rows without scanning.

A query the index can't narrow (one or two characters), or one with more
hits than the cap, takes the recency-ordered scan. Hybrid plans bound that
scan to the most recent `SUBSTRING_SCAN_WINDOW` (5000) live entries via a
CTE, so tail latency for typical typing-driven searches stays roughly
constant as the history grows. The window is the outer loop and the
result is ordered by the window's own columns, so `SQLite` reads it in
recency order without a sort and stops at `LIMIT`: a dense query touches
only as many window rows as it returns instead of projecting and sorting
every match. `SearchMode::Exact` and `SearchMode::Fuzzy` scan the full
corpus instead — they exist for explicit lookups where completeness beats
latency. `exact_search_recalls_old_entries_that_auto_misses` pins what the
window still costs for entries older than it: Auto recalls whole
identifiers, `::` paths, URL fragments, `snake_case` tails (`order_tot`),
camelCase middles (`UserProfile`) and multi-character CJK, but misses a
two-character ASCII infix (`rt`) and a single kana, both of which `Exact`
recalls. Dense queries also stay window-bounded in Auto. The palette
therefore offers a full-history `Exact` search, both when Auto comes back
empty and below a non-empty Auto result list (see the full-history bullet
in [section 12](#12-tauri-boundary-and-frontend)).

**Recent-search cache.** A bounded LRU
(`nagori-daemon::search_cache::RecentSearchCache`, default capacity 32)
sits in front of `SearchService` inside `NagoriRuntime::search`. Only
queries up to `CACHEABLE_QUERY_LEN` (8) characters — the empty `Recent`
plan and the first few keystrokes — are cached, so the working set stays
tiny while the hottest paths skip the SQLite round-trip. The cache key
normalises `SearchFilters.kinds` (sorted + deduped) so semantically
equivalent filter sets share a slot.

**Cache invalidation.** Every corpus mutation invalidates the cache
**before and after** the storage write. `add_text`, `copy_entry`
(use-count bump), `delete_entry`, `pin_entry`, and the `Clear` IPC
handler call `invalidate_search_cache` directly; the capture loop and
maintenance service are wired with `with_search_cache` so successful
captures and retention sweeps reach the same handle. Deletes that commit in
several rounds (the retention sweeps, `clear --older-than-days` over IPC) hold
a `CacheSuspension` instead: the cache stays empty and accepts nothing until
the last round, since a search between two rounds would otherwise cache rows
the next one deletes. To
reject stale `put`s from a `search()` that started before the mutation,
`RecentSearchCache` carries an `epoch: u64` counter that `invalidate`
bumps; `lookup` returns the current epoch on a miss and the runtime
threads it back into `put_if_epoch`, which refuses to publish results
pinned to an older epoch.

**Cache scope.** The cache is a daemon-internal optimisation. Direct DB
writes that bypass the daemon (`nagori --db <path>` against a shared
file while the daemon runs) cannot invalidate it, so the palette could
keep showing rows the CLI just deleted / unpinned until the next
mutation through the daemon. Use `--ipc` / `--auto-ipc` whenever the
daemon is alive.

**Ranker.** `DefaultRanker` combines the provider's typed text-match signal
with the index scores and metadata signals:

```text
score = name_match + exact_match + prefix + substring + fts + ngram
      + recency + frequency + pin + source_bonus
```

Pinned entries do not always dominate exact matches; recency is
saturated; use count is logarithmic; deleted and `Blocked` rows never
appear.

**CJK / Japanese.** Text is normalized with Unicode NFKC and lowercased
where applicable. CJK substrings are indexed as 2- and 3-grams capped at
`MAX_NGRAM_INPUT_CHARS` (4096) non-whitespace characters per entry,
which keeps a 512KB paste from exploding `ngrams` to ~1M rows. Queries
generate the same grams and rank by overlap before re-ranking with
exact substring + recency. In the Auto plan only CJK-bearing query grams
are used (see *Hybrid ngram is CJK-scoped* above); explicit `Fuzzy`
matches on the full gram set, which backs arbitrary ASCII infix and typo
recall beyond Auto's FTS token-prefix coverage.

Two refinements live in the gram generator (not in `normalize_text`, so
the stored `normalized_text`, FTS index, previews, and semantic embedding
input are untouched). **Kana folding:** Katakana is folded to Hiragana
before gramming, so a Katakana clip recalls against a Hiragana query and
vice versa (`クリップ` ⇄ `くりっぷ`); the prolonged sound mark, middle dot,
and the rare `ヷヸヹヺ` pass through. **Han 1-grams:** documents also index
a 1-gram for each Han ideograph, so a lone-kanji query (`検`) recalls
entries beyond the bounded substring window — `unicode61` FTS collapses a
CJK run to one token, and the 2/3-gram path needs ≥ 2 chars. The 1-grams
stop at Han: kana 1-grams would be near-universal posting lists (`の`/`は`),
made worse by the fold. A 2+ char query keeps only its 2/3-grams so the
overlap denominator is unchanged.

**Ngram index versioning.** `search_documents.ngram_index_version` records
which generator revision built a row's grams; fresh captures stamp the
current revision in the same transaction as the grams. When the generator
changes (the kana fold / Han 1-grams above), pre-upgrade rows default to
`0` and a one-shot daemon worker (spawned after serving starts, so startup
never blocks) regenerates them in small batches from the stored
`normalized_text`, restamping each row and yielding the writer lock between
batches. Each batch's write transaction takes the writer lock as it begins
(`IMMEDIATE`) and re-checks the row versions under it, so a capture holding
the lock is waited out rather than failing the upgrade of a read snapshot; a
batch still refused as busy is retried up to five times with doubling waits
before the worker gives up until the next start. CJK recall for not-yet-rebuilt rows is briefly incomplete and
self-heals as batches land. The direct/local CLI search path drains any
pending rebuild before querying (a single zero-row check once a daemon has
already run), so it never serves stale grams.

---

## 9. Sensitivity and redaction

**Detectors** (`nagori-core::policy`): API-key-like strings, JWTs,
private keys (PEM, OpenPGP and PuTTY `.ppk`; a missing closing marker
is tolerated), AWS access
keys, GitHub tokens, issuer-prefixed Luhn-valid credit-card runs,
OTP-like 6–8 digit short codes, source-app denylist matches (typed
identifiers from the bundled password-manager preset plus free-text
patterns — see
[`docs/privacy.md`](./docs/privacy.md#app-denylist)), and user-defined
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

---

## 10. Platform adapters

`nagori-platform` exposes traits only:

| Trait | Purpose |
|-------|---------|
| `ClipboardReader` | `current_snapshot()`, `current_sequence()`, bounded sequence/snapshot variants for the capture loop |
| `ClipboardWriter` | Restore an entry to the OS clipboard. `write_entry` / `write_plain` / `write_text` cover the primary-only contract; `write_representations` lets Preserve copy-back re-offer the publishable subset of captured MIMEs (text/plain, text/html, application/rtf, image/png, image/tiff, image/jpeg, image/gif, image/webp, text/uri-list) on adapters whose `clipboard_multi_representation_write` capability is `Available` (macOS — `clearContents` + `writeObjects` over an `NSPasteboardItem` batch under the arboard mutex, with inline reps sharing one item and each file URL fanning out to its own item so a multi-file list keeps every path; Linux Wayland — single-offer `copy::copy_multi` over `wlr_data_control` / `ext_data_control`; Windows — `OpenClipboard` + `EmptyClipboard` + N × `SetClipboardData` against `CF_UNICODETEXT` / `CF_HTML` / `Rich Text Format` / `CF_DIBV5` (plus a registered `"PNG"` companion) / `CF_HDROP` under the arboard mutex), with a default impl that falls back to `write_entry` on any adapter that does not advertise the capability. A companion `write_representation_exact` publishes exactly one chosen representation for the desktop "paste as <format>" picker: it validates the rep against the same per-adapter publishable table and, unlike `write_representations`, errors (`Unsupported`) instead of falling back to the primary, so the user never silently gets a different format than they picked. Every write path that copies back a `Secret` or `Private` entry (`conceals_copy_back`) adds the platform's do-not-record marker next to the payload — `org.nspasteboard.ConcealedType` on macOS, `ExcludeClipboardContentFromMonitorProcessing` plus `CanIncludeInClipboardHistory` / `CanUploadToCloudClipboard` = `0` on Windows, `x-kde-passwordManagerHint` on Wayland — so other clipboard managers and the OS clipboard history skip it; the exact-write methods take the entry's `Sensitivity` for that, the others read it off the entry. The marker never trails the payload: macOS publishes payload and marker as one `NSPasteboardItem` in a single `writeObjects` (`NSPasteboard` has no cross-process lock, so a follow-up `setString` would leave an unmarked window), every concealed Windows write (text and images included, not just the multi-format ones) goes through Nagori's own open-clipboard transaction that sets the marker handles before the payload, rather than arboard's, which adds its opt-outs after the payload, and Wayland offers both in one `copy_multi`. |
| `HotkeyManager` | Register / unregister palette and AI hotkeys |
| `PasteController` | Trigger Cmd+V / Ctrl+V into the frontmost app |
| `PermissionChecker` | Query / request Accessibility, Input Monitoring, Clipboard, Notifications, AutoLaunch |
| `WindowBehavior` | Frontmost-app metadata (bundle id, name, executable path) |

Implementations:

- **macOS** (`nagori-platform-macos`) — fully wired. `NSPasteboard`
  polling, `CGEventPost` / `CGEventPostToPid` for paste, `AXIsProcessTrusted` for
  Accessibility, frontmost-app metadata via the running-application
  list, and `open(1)` shelling for the `x-apple.systempreferences:`
  deep link.
- **Windows** (`nagori-platform-windows`) — daemon adapters are wired
  on top of `windows-sys` 0.61. The capture loop reads
  `GetClipboardSequenceNumber` plus arboard text (with a `CF_HDROP`
  file-list pass for file copies); auto-paste synthesises Ctrl+V via
  `SendInput`; frontmost-app metadata is collected through
  `GetForegroundWindow` + `QueryFullProcessImageNameW`. Preserve
  copy-back goes through `write_representations`, which pre-scans
  the stored rep set and then opens the clipboard once, calls
  `EmptyClipboard`, and walks a pre-allocated `(format, HGLOBAL)`
  list publishing `CF_UNICODETEXT` (NUL-terminated UTF-16), `CF_HTML`
  (with the `Version`/`StartHTML`/`EndHTML`/`StartFragment`/
  `EndFragment` header offsets), `Rich Text Format` (registered name,
  raw RTF bytes), `CF_DIBV5` (124-byte `BITMAPV5HEADER`, `BI_BITFIELDS`,
  BGRA, bottom-up, sRGB) with a registered `"PNG"` companion for
  apps that prefer the original PNG, and `CF_HDROP` (`DROPFILES` +
  wide-char path buffer) under the same arboard mutex used for text /
  image writes; handles whose `SetClipboardData` succeed are owned by
  the OS, while the failing handle and any not-yet-transferred
  successors are `GlobalFree`d so a partial transaction never leaks.
  Global hotkey registration is intentionally delegated to the Tauri
  shell's `global-shortcut` plugin (same MVP arrangement as macOS), so
  the daemon-side `HotkeyManager` reports `Unsupported`. Windows has
  no TCC-style user permissions for clipboard / synthetic input, so
  the `PermissionChecker` reports `Granted` for those kinds and
  `Unsupported` for `InputMonitoring`, `Notifications`, and
  `AutoLaunch` (managed elsewhere).
- **Linux** (`nagori-platform-linux`) — Wayland-only and reported as
  `SupportTier::Experimental`: the adapter cannot start on X11 or GNOME
  Wayland, pure Wayland has no in-app global hotkey, and synthetic paste
  is off by default (`LinuxAutoPaste::Disabled`) because the compositor
  cannot confirm which surface receives the keystroke — the session opts
  in with `NAGORI_LINUX_AUTO_PASTE=1`, and the capability report follows
  the same switch so the UI never advertises a paste the controller
  refuses. Wired for the
  daemon (`nagori daemon run` and `nagori-cli` in-process mode). The
  clipboard adapter speaks the `wlr_data_control` / `ext_data_control`
  protocols directly (reads) and through `wl-clipboard-rs` (writes);
  arboard is deliberately not used because its Linux backend silently
  falls back to X11 when the Wayland feature is missing or
  initialisation fails. Construction starts a selection watcher: one
  persistent Wayland connection, dispatched on its own thread, that
  binds the data-control manager (ext preferred) and the first seat and
  follows the device's `selection` events. It refuses to start if
  neither protocol is exposed or no Wayland connection is reachable;
  `WAYLAND_DISPLAY` is the supported signalling channel because
  `wayland-client` consumes the inherited `WAYLAND_SOCKET` fd on first
  connect (the watcher would take it from the writes, which open their
  own connections). There is no X11 code path inside this crate. Each
  `selection` event carries a fresh offer object whose MIME types were
  announced just before it, and the watcher numbers them with a
  monotonic generation — the adapter's `ClipboardSequence::Native`.
  `current_sequence()` returns that generation without asking the
  clipboard owner for anything, so an unchanged clipboard costs no
  transfer per poll, a `wl-copy --paste-once` offer is not spent on
  change detection, owners that encode on demand (GIMP, Krita) are not
  woken every tick, and re-copying identical bytes still reads as a
  change. The capture path reads the representations it cares about
  (image PNG/JPEG/GIF/WebP/TIFF in that priority order — mirroring the
  `nagori-core` factory allowlist — `text/uri-list` file lists, and a
  plain-text MIME: `text/plain;charset=utf-8`, `UTF8_STRING`,
  `text/plain`, the X11 `STRING` / `TEXT` atoms, else another
  `text/plain` spelling, never markup such as `text/html`) by calling
  `receive` on the offer the generation names, so one pass can never
  stitch two clips. If the generation moves on while the pass is
  reading, the replaced owner may have stopped writing early, so the
  result is discarded and the read retried against the new offer
  (bounded by `SNAPSHOT_CAPTURE_MAX_RETRIES`, and no retry starts once
  3 s have elapsed; after that the pass reports an empty clip and the next tick reads the
  newer generation). If the watcher's connection drops (compositor
  restart), reads error until a replacement watcher connects (at most
  one attempt per 5 s); the replacement continues the generation count
  so the clip on the clipboard at reconnect reads as a change. Each
  representation is gated against its kind budget while streaming and
  the pipe is closed as soon as one crosses it; a per-MIME 3 s read
  deadline bounds an owner that stops writing, and both surface as
  `Oversized` anchored to that generation. Copy-back routes through `write_entry`, which
  publishes the matching MIME via `copy::MimeType::Specific` (selected
  with `image::guess_format` so the offer label matches the bytes) for
  image rows, serialises `text/uri-list` payloads from
  `ClipboardData::FilePaths` via `url::Url::from_file_path` (RFC 2483 —
  CRLF-separated `file://` URIs, absolute paths only), and falls back
  to the text rep otherwise. Preserve copy-back goes through
  `write_representations`, which pre-scans the stored rep set and then
  hands a single `copy::copy_multi` batch (text/plain, text/html,
  application/rtf, image/png|jpeg|gif|webp|tiff, text/uri-list) to the
  compositor so a paste target receives every advertised MIME alongside
  the plain-text fallback in one offer. The source app participates in
  every body transfer per the data-control protocol, so one capture of a
  clip is one request per captured MIME; the capture interval
  (`AppSettings::poll_interval_ms`) only paces how soon a new
  generation is noticed. Auto-paste shells out
  to `wtype -M ctrl v -m ctrl`, which drives `zwp_virtual_keyboard_v1`;
  if the binary is missing or the compositor refuses the protocol the
  controller returns an error — the same shape as macOS when
  Accessibility is revoked. The clipboard write in `paste_entry` runs
  *before* the keystroke synthesis, so the entry is on the system
  clipboard regardless of the paste result and the user can complete
  the paste manually. `WindowBehavior::frontmost_app()` returns
  `Ok(None)` because Wayland has no portable frontmost-app query (the
  closest extensions — `zwlr_foreign_toplevel_management_v1`,
  `ext_foreign_toplevel_list_v1` — are compositor-specific). Hotkey
  registration on the daemon side is `Unsupported`. The Tauri desktop
  shell now wires the same `LinuxClipboard` + `LinuxPasteController` +
  `LinuxPermissionChecker` adapters through `AppState::build` and runs
  the in-process capture loop against them; a missing data-control
  protocol surfaces at startup as an `AppError::Platform` with an
  explicit Wayland/X11 hint instead of silently degrading to a no-op
  runtime. The Tauri plugin surface — tray (via the StatusNotifierItem /
  `libayatana-appindicator` shipped in the deb dependency list),
  autostart (`~/.config/autostart/<bundle>.desktop`), global-shortcut
  registration, and updater — is wired on every OS; the global-shortcut
  backend is X11-only upstream, so pure Wayland sessions surface
  `nagori://hotkey_register_failed` and the UI falls back to the in-app
  open button.
  `PermissionChecker`
  reports `Granted` / `Denied` for `Clipboard` (probing the same
  `wl-clipboard-rs` entry point the capture loop uses) and
  `Accessibility` (probing `wtype --help` on PATH), and `Unsupported`
  for `InputMonitoring`, `Notifications`, and `AutoLaunch`. GNOME
  Wayland does not currently expose either data-control protocol; the
  error message points users at Sway, KDE Plasma 5.27+, Hyprland, or
  river.

**Permission model.** The platform layer exposes:

```rust
enum PermissionKind { Accessibility, InputMonitoring, Clipboard,
                       Notifications, AutoLaunch }

enum PermissionState { Granted, Limited, Denied, NotDetermined, Unsupported }
enum PasteGrantFlow { None, AccessibilityList, ProtectionOverride }
```

**macOS 27.3 grants.** From macOS 27.3 the grant moved from *Privacy &
Security → Accessibility* to *System & App Protection Override*
(the same `Privacy_Accessibility` pane anchor), where the user adds the app
with "+" → *Choose App…* and then lets it control the apps they pick (each
*Always* or *Ask First*) or the whole Mac. `AXIsProcessTrusted()` there
answers `true` as soon as one app is allowed, so it no longer means "auto-paste
works everywhere". `nagori-platform-macos::paste_grant` is the one place that
tells the releases apart: it looks up `kAXTrustedCheckOptionTargetBundleIdentifier`
and `kAXTrustedCheckTargetAllApplications` at run time (the build also runs
on macOS 26), and their presence selects `PasteGrantFlow::ProtectionOverride`
over `AccessibilityList`. On that flow the checker reads the whole-Mac answer
beside `AXIsProcessTrusted()` and reports a grant per app as `Limited`
(`reason_code: accessibility_limited`) — which includes apps added but left
at *Ask First*, where no app is allowed yet: on 27.3 `AXIsProcessTrusted()`
and the per-app answer differ exactly there, while `CGPreflightPostEventAccess()`
stays false even for an app at *Always* that does receive the paste, so it is
not consulted, which counts as granted for
the first-grant marker, the tray item and the permissions window's assist;
asking the window to open the list again then only opens it, with no watch
or docking, since a change of apps does not change the answer.
The ⌘V synthesis then asks, just before its last frontmost check (which also
covers the app the grant was checked for), whether that app is allowed (`AXIsProcessTrustedWithOptions` with the target's
bundle id, never prompting); a target that is not allowed, set to *Ask First*,
or cannot be identified is refused with `PasteFailureReason::TargetNotAllowed`
before any key is sent, leaving the copy on the clipboard for a manual ⌘V.

The grant also decides where the keys are posted (`paste_grant::PasteRoute`).
With a grant for the whole Mac, and before 27.3, enigo posts ⌘V to the
system-wide event stream (`CGEventPost` at the HID tap). Under a grant limited
to chosen apps the window server drops every event posted there, even with an
allowed app in front (measured on 27.3; the unified log shows it as
`EventQuarantine: reject a post at the HID tap`), so ⌘V goes to the target's
process with `CGEventPostToPid`. The pid is read together with the bundle id in
the last frontmost check, so it is the process that was checked; without one
the paste is refused, never retried on the event stream. Neither call reports
delivery: a successful paste, in `PasteResult` and in the logs, means *posted*
(`paste_keystroke_posted route=…`), and nothing resends the keys, which would
paste twice wherever the first ones did arrive.

`PermissionChecker::check(&ctx)` returns the live state for every
kind. The context carries
`settings.onboarding.accessibilityPromptedAt` so the macOS adapter can
distinguish `NotDetermined` (we have never asked the OS to surface
the TCC dialog) from `Denied` (we have asked and `AXIsProcessTrusted`
still returns `false`). `PermissionStatus` also carries an optional
`reason_code` / `setup_route` / `docs_url` triplet that downstream
scripts and the desktop UI branch on without parsing the message string.
The capture loop and copy paths only need `Clipboard`. The auto-paste
path needs `Accessibility`; when it is missing, the desktop and CLI
both fall back to **copy-only** behaviour (palette `Enter` and
`nagori paste` write to the clipboard but skip the Cmd+V synthesis).
The palette's auto-paste chip, Settings' auto-paste row and `nagori
doctor` surface the missing permission so the user can fix it. On macOS
the ⌘V synthesis itself only checks the grant
(`AXIsProcessTrustedWithOptions(prompt:NO)`) and never raises the TCC
dialog, so a paste without the grant fails with the
`accessibilityMissing` reason and the palette's chip points at the
permissions window, which opens System Settings on the Accessibility
list rather than asking the OS for its dialog.

**Capability model.** Permissions answer "does this work right now";
capabilities answer "could this OS ever do it". The two are intentionally
separate surfaces:

```rust
struct PlatformCapabilities {
    platform: Platform, tier: SupportTier,
    capture_text: Capability, capture_image: Capability,
    capture_files: Capability, write_text: Capability,
    write_image: Capability,
    clipboard_multi_representation_write: Capability,
    auto_paste: Capability,
    global_hotkey: Capability, frontmost_app: Capability,
    permissions_ui: Capability, update_check: Capability,
    preview_quick_look: Capability, ai_actions: Capability,
    image_text_recognition: Capability,
}

enum Capability {
    Available,
    Unsupported { reason: String },
    RequiresPermission { permission: PermissionKind, message: String },
    RequiresExternalTool { tool: String, install_hint: Option<String> },
    Experimental { message: String },
}
```

`nagori_platform_native::capabilities()` aggregates per-OS reporters
(`nagori_platform_{macos,windows,linux}`) at build time and caches the
matrix on the `NagoriRuntime`. Two rows are reconciled rather than static:
`NagoriRuntimeBuilder` overwrites `ai_actions` from whether an `ai_engine`
is actually wired (`Available` if so, else `Unsupported`), and
`image_text_recognition` the same way from whether a `TextRecognizer` is
wired (Vision on macOS, through `nagori-platform-native`). That keeps the
matrix honest about a host's *real* AI backend — it is the single switch,
so a host that gains one (today macOS; a future cross-OS provider) lights
the desktop's AI surfaces up with no second edit, and a host with none
never advertises a backend it lacks. Live model readiness (Apple
Intelligence downloaded, etc.) stays on the separate `AiAvailabilityReport`
channel. The result is exposed on three surfaces:

- `runtime.capabilities()` — in-process access for the daemon and the
  Tauri shell.
- IPC `IpcRequest::Capabilities` → `IpcResponse::Capabilities(Box<…>)`
  — a control request that bypasses the `cli_ipc_enabled` gate so
  external diagnostics work even when scripted access is off.
- CLI `nagori capabilities` — in the default local path (no `--ipc` /
  `--auto-ipc`) the command short-circuits before the local DB open,
  so the probe still answers on machines with a misconfigured SQLite
  path. Honours `--json` / `--jsonl`.

The desktop shell additionally exposes the matrix as a `get_capabilities`
Tauri command, rendered read-only under Settings → Advanced. Wayland
`frontmost_app`, Windows `update_check`, and Linux Wayland `auto_paste`
(unsupported until `NAGORI_LINUX_AUTO_PASTE=1`, then gated on `wtype`) are the canonical examples of where capability state
diverges from permission state — the UI can render an actionable hint
("install `wtype`", "switch to a wlroots compositor") instead of a
generic "feature unavailable" toast.

**Preserve copy-back hydration.** `ClipboardWriter::write_representations`
takes the stored representation set for the entry being re-copied and
replays the reps whose MIME has a known platform mapping in one
clipboard transaction. The macOS adapter
(`clipboard_multi_representation_write = Available`) publishes the
intersection of {`text/plain`, `text/html`, `application/rtf`,
`image/png`, `image/tiff`, `image/jpeg`, `image/gif`, `image/webp`,
`text/uri-list`} with the stored set. The reps are assembled into
`NSPasteboardItem`s off-pasteboard and then published in one
`clearContents` + `writeObjects` transaction: the inline reps (text /
HTML / RTF / image) share a single item — one value per type, set via
`setString:forType:` / `setData:forType:`, with JPEG/GIF/WebP declared
via dynamic UTIs (`public.jpeg` / `com.compuserve.gif` /
`org.webmproject.webp`) — while a `text/uri-list` rep fans out to one
item per file URL, the Apple-documented way to put multiple files on
the pasteboard. A multi-file copy-back therefore keeps every path
(Finder pastes all of them) instead of collapsing to the last URL the
way the earlier per-rep `setString_forType` loop on the implicit item
did. The `write_entry` FileList branch uses the same per-file
`NSPasteboardItem` batch (an empty path list is refused rather than
blanking the clipboard), so a primary-only copy-back of a file list
republishes as file URLs instead of pasting the paths as plain text.
Because the batch is built before `clearContents`, a rep set every item
of which AppKit rejects leaves the clipboard untouched. The Windows adapter
(`clipboard_multi_representation_write = Available`) builds every
`HGLOBAL` first — `CF_UNICODETEXT` for `text/plain`, `CF_HTML` (with
the documented `Version` / `StartHTML` / `EndHTML` / `StartFragment` /
`EndFragment` header) for `text/html`, the registered `Rich Text
Format` for `application/rtf`, `CF_DIBV5` (124-byte `BITMAPV5HEADER`
+ BGRA bottom-up pixels + sRGB colour space) for `image/png` (with a
registered `"PNG"` companion so apps that prefer the original byte
stream still get it) and for `image/jpeg` / `image/gif` / `image/webp`
/ `image/tiff` (decoded once via the `image` crate), and `CF_HDROP`
for `text/uri-list` — then opens the clipboard, calls `EmptyClipboard`,
and walks the handle list. Successful `SetClipboardData` calls transfer
ownership to the OS; on a mid-sequence failure the remaining
not-yet-transferred handles are `GlobalFree`d so a partial transaction
never leaks. The Linux Wayland adapter
(`clipboard_multi_representation_write = Available`) issues a single
`copy::copy_multi` over `wlr_data_control` / `ext_data_control` with
the same `MimeSource` set, so a Wayland paste target that prefers
`text/html` still sees it alongside the `text/plain` fallback. To
avoid clearing the clipboard for nothing, every adapter pre-scans the
rep set before touching the OS: when every entry falls outside the
publishable table the call falls back to `write_entry` *before* the
clear, so the existing primary-only path either restores the entry or
surfaces the same `AppError::Unsupported` it would have raised on a
direct `write_entry` call. Either way the previous clipboard contents
survive instead of being wiped out for a publish attempt that was
going to error anyway. Adapters whose capability is `Unsupported`
(`MemoryClipboard` in the daemon's in-process tests, plus the
fallback path used when no host adapter could be built) inherit the
default impl that delegates back to `write_entry`, so Preserve still
publishes the primary content there — just without the rich-MIME set.
The daemon-side wiring lives in `NagoriRuntime::copy_entry_with_format`:
the Preserve branch reads the persisted rows via
`EntryRepository::list_representations` and only falls back to
`write_entry` when the entry has no stored set (older history or
`add_text`-style synthesised rows). PlainText copy-back keeps its
existing `write_plain` path so plain-text-only targets always get the
plain fallback the capture pipeline normalised on insert.

**Paste as <format>.** A copied item that carries several representations
(a file that also offers a rendered image and a text label, say) can be
re-pasted as just one of them. `NagoriRuntime::list_paste_options` reads
the stored set and returns the distinct pasteable MIMEs (deduped, in
canonical role/ordinal order) via the shared `model::paste_option` helper,
and the desktop surfaces them from the alternate-format chord
(`Cmd/Ctrl+Shift+Enter`) as a small picker, shown only when there is a real
choice (≥2 distinct formats). With a single format the chord leaves a status
note ("no other format to choose") and a failed listing leaves a different one;
neither pastes in another format, so the palette and the clipboard stay as they
were and a single-format entry (an image, say) is never pasted as plain text.
The result-row right-click menu (`EntryContextMenu.svelte`) exposes the same
picker through its *Paste as…* row, gated the same way (the row appears only
for ≥2 formats, via `offersPasteFormatChoice`, and the backend listing stays
the authority). With auto-paste off the menu row, the picker title and the
shortcut setting read *Copy as…*, and the picker's key guide says Enter
copies. The picker shows the entry it acts on under its title (the row's own
preview text, or an image's dimensions) and gives each row a glyph, a format
badge where the label alone is ambiguous (HTML / RTF, PNG / JPEG) and a short
description of what lands in the target app (every original format, the files
themselves, the picture, text only, or formatted text), exposed through
`aria-describedby` so the accessible name stays the short label. Only the row
list scrolls, so the title and the ↑↓ / ↵ / Esc key guide stay in view in a
short window. It owns the keyboard while open: focus starts on the first row
and paints it like the palette's selected result, arrows and Tab /
Shift+Tab cycle the rows without leaving the picker, and closing it without a
choice returns focus to where it was. Choosing one runs `copy_entry_representation`,
which re-reads the representation set (so a concurrent eviction can't make
the picker's snapshot stale), resolves the MIME to its single canonical row,
and publishes it through `write_representation_exact`. Default output,
picker rows, and the alternate-format fallback all honour
`auto_paste_enabled`: they copy, hide the palette, and restore source focus,
then synthesise ⌘/Ctrl+V only when the setting is enabled. With auto-paste
disabled, the menu and picker describe copying instead, and the user pastes
manually. A synthesis failure surfaces the usual "copy succeeded — paste
manually" diagnostic. Sensitivity is unchanged from Preserve — `Blocked` is
refused and the chosen rep is a subset of what Preserve already offers — and
the wire contract stays desktop-local (the IPC/CLI search result keeps its flat
`preview`).

**Publish-then-paste atomicity.** Putting an entry on the clipboard and
synthesising ⌘/Ctrl+V are two side effects on shared OS state, and the
front-ends deliberately split them — the palette hides its window, restores the
source app's focus, and waits `paste_delay_ms` in between. Several requests can
be in flight at once (the IPC server handles connections concurrently, a hotkey
press can land mid-request), so interleaved the pair pastes the wrong content:
request A publishes, request B publishes over it, A synthesises the keystroke,
and B's clip — possibly a secret — lands in A's target app. The daemon makes
the pair one serialised operation:

- `NagoriRuntime::clipboard_lease()` hands out a process-wide
  `ClipboardLease`. Every clipboard write in the runtime goes through it
  (`copy_entry*`, `copy_entries_combined`, `paste_entry`), so no second publish
  can interleave between a publish and its paste. A front-end that splits the
  two steps — `paste_entry` / `run_palette_paste` in the Tauri layer — holds
  **one** lease across the hide, the focus restore, and the delay.
- The lease guards the clipboard, not the target window, so the Tauri layer
  passes the restore target captured at palette open through
  `ClipboardLease::paste_frontmost_into` to
  `PasteController::paste_frontmost_into`. The macOS and Windows adapters
  compare it with the foreground inside the blocking synthesis call itself —
  the frontmost bundle id on macOS (after enigo is ready), the foreground
  HWND + owning PID on Windows — right before the key events are posted, so
  no await or blocking-pool hop sits between the check and the keystroke.
  If the user or another app moved focus during the delay, the paste stops
  with a `PreviousAppLost` failure and the copy is kept, rather than typing
  the clipboard into whatever took focus. Linux Wayland records no restore
  target and relies on the compositor's own focus handoff.
- The restore target belongs to one *showing* of the palette, not to the
  app. `AppState::begin_palette_session` captures it and starts a new
  generation whenever the palette opens; every dismissal (Escape, blur, the
  close action, hiding for Settings) calls `end_palette_session`. A palette
  paste or copy takes a `PaletteTicket` when it starts and acts only while
  that showing is still open: it is dropped with `cancelled` when the showing
  ended before the clipboard write (settings load, lease wait, reading and
  preparing the entry — the last checked through
  `ClipboardLease::require_before_publish` right before the write), it
  neither hides, re-focuses nor pastes when the showing ended during the write
  itself (the copy has landed; a reopened palette is a different showing),
  and it skips the keystroke with
  `PreviousAppLost` when the palette was shown again after the hide — the
  reopened palette would take the keys, which Linux cannot otherwise detect.
  That last check is passed to `ClipboardLease::paste_frontmost_into_checked`,
  which runs it after the clipboard probe as the final step before the adapter
  call. The paste ends the showing itself and takes the target *before*
  hiding, so its own hide cannot clear the target first. On macOS and Windows
  a showing without a target, or with one missing the identity the adapter
  re-checks (bundle id / window handle), means the capture failed, and
  auto-paste is skipped rather than typing into whatever is in front. The
  palette webview keeps a matching generation (`stores/paletteSession`) so an action still
  settling its search when the user dismisses the palette never sends the
  command at all.
- A showing can be *kept open* (`set_palette_kept_open`): its pastes and
  copies neither hide the palette nor end the showing, and the target follows
  the app the user activates instead of staying the one captured at open —
  `NSWorkspace` activation notifications on macOS, an `EVENT_SYSTEM_FOREGROUND`
  WinEvent hook on Windows, both observed for the life of the process and fed
  to `AppState::note_app_activated`. Nagori's own process is told apart by
  pid and never becomes the target (a palette opened over Settings has none
  until the user moves to another app). The kept paths fail closed, keeping
  the copy and reporting `PreviousAppLost`: while the feed is not reporting
  (never started, or its hook thread ended), after an activation the feed
  could not identify, and when the target changed (or the showing was closed
  or released) between the request and the keystroke — checked after the copy
  and again as the lease's last precheck — and always on Linux, which has no
  target. The palette stays in front, so
  re-focusing the target is the only thing that moves the keystroke out of it.
- Each publish mints a `ClipboardPublish` token naming both the lease and the
  publish within it, and `ClipboardLease::paste_frontmost(publish)` refuses
  anything else. A caller that copies under one lease and pastes under another
  therefore fails closed instead of resurrecting the interleave — including
  when nothing published in between, since holding the lease across both steps
  is the contract being enforced.
- Every OS-side step runs on a task that owns the lease guard
  (`ClipboardLease::guarded`). An IPC handler future is dropped on peer
  disconnect and on the server deadline (`run_handler_bounded`). Storage reads
  and adapter preparation (notably Windows image / CF_DIBV5 decode) stay on the
  caller future and are cancelled with it; only a `PreparedClipboardWrite`
  whose next step is the OS publish crosses into the guarded task. Once that
  write or a synthesis has handed uncancellable work to the blocking pool,
  owning the guard on the step's task keeps "the lease is held" and "my side
  effect is in flight" the same statement, so the next request cannot publish
  underneath a late clipboard write or a keystroke that has not landed yet.
- Every blocking OS call the capture loop reaches *on a tick* is both bounded
  by a timeout and single-flight (`nagori_platform::SingleFlightGate`). A
  `spawn_blocking` closure cannot be aborted, so a call whose OS side never
  returns keeps its blocking thread (and any lock it holds); the loop would
  otherwise re-drive it every tick and leak one more thread each time until the
  tokio blocking pool — shared with every write, paste, DB job and the shutdown
  path — ran dry. While a previous closure is still in flight the gate refuses
  the next one with `BlockingError::Busy` before spawning, and clears when the
  wedged call finally unwinds. Three call sites carry a gate: the clipboard
  snapshot read (`CLIPBOARD_OP_TIMEOUT`, 3 s — a refusal counts as a failed
  tick and the loop backs off) and, on macOS, the frontmost-app probe and the
  secure-focus AX walk (`WINDOW_OP_TIMEOUT`, 3 s). The two window probes matter
  because the fail-closed recovery state sets `force_content_check`, which
  bypasses the sequence dedup that would otherwise skip them, so they genuinely
  run once per tick while AX is blind; a `Busy` refusal stays an `Err` there,
  which is the same "AX is blind" signal a timeout gives and keeps the
  fail-closed threshold advancing. They hold separate gates because the capture
  loop joins them concurrently. Gates are for polled paths only: focus restore
  before a synthesised paste runs once per user action, so refusing it would
  only abort a paste the user asked for. The cheap sequence-only read takes no
  mutex and stays off the snapshot gate, so change detection keeps running
  through a hung body read. It has a `SharedReadGate` instead, because the
  capture poll and the check before a paste both make it: at most four of those
  reads occupy a thread at once, a call that finds no room waits within its
  deadline rather than being refused, and each caller gets a value read after
  its own request.
- Immediately before the keystroke the lease re-reads the OS clipboard sequence
  and confirms it is still this process's own write
  (`ClipboardReader::current_sequence` + `matches_self_write`). That catches the
  one writer the lease cannot lock out: the user copying in another app during
  the hide → refocus → delay window. `ClipboardReader::self_write_tracking`
  describes whether the adapter is `Untracked`, `Stable` (Windows
  `GetClipboardSequenceNumber`), or `MayLapAfterHostPause` (macOS
  `changeCount`); the Wayland adapter (which does not record its writes) and
  any host without a wired reader report *unverifiable* and the paste
  proceeds as before. A verified sequence travels on to the adapter
  (`PasteController::paste_frontmost_checked`): the macOS adapter still starts
  input synthesis and asks the OS about the grant and the frontmost app before
  its first key event, so it compares the pasteboard `changeCount` with that
  sequence after the grant query and posts nothing on a mismatch; the
  frontmost-app check stays the very last step, so focus moving during the
  clipboard read stops the paste too. A copy
  landing between that read and the target app reading the clipboard remains
  out of reach. A macOS
  publish whose wall-clock age reaches the same 30 s host-pause threshold used
  by capture is refused even when its sequence still matches: `changeCount` can
  lap across sleep and make a foreign post-wake clip look like the pre-sleep
  self-write. A backwards wall-clock step makes that age unknowable and is
  refused on macOS for the same reason. Windows' stable sequence is not subject
  to either age rule.
  A probe that *fails* on a host that can normally answer is a refusal too, not
  an "unverifiable": a clipboard too wedged to report its sequence is exactly
  where an unnoticed foreign write is plausible, and the copy has already
  landed, so re-copying costs the user less than typing someone else's clip.

  The check is not airtight, and three windows stay open by construction. No OS
  exposes an atomic write-and-return-sequence, so the adapter records its
  write's sequence a few instructions after the write lands and a foreign write
  inside that window is recorded as ours (the bounded race `SelfWriteTracker`
  already documents for capture). The probe and the keystroke are separate
  calls, so a write between them is invisible — the probe runs on the same task
  as the synthesis, immediately before it, to keep that gap to one
  `spawn_blocking` hop. And `CGEventPost` / `SendInput` only *post* the
  keystroke: the target app reads the clipboard when it processes it, which is
  after the call returns, so the lease is held a further
  `PASTE_CONSUMPTION_GRACE` (60ms, the same settle the palette waits on the
  other side of the handoff) before the next publish may proceed. What the
  check buys, then, is moving the exposure out of the ~1s hide → refocus →
  delay window — where a human can realistically copy something else — and into
  windows measured in instructions and milliseconds. Closing those needs an OS
  primitive that acknowledges "the clipboard has been read", which does not
  exist.

A failed check never falls back to pasting anyway. The copy already landed, so
the paste is refused with `PasteFailureReason::ClipboardChanged` and the UI says
the clipboard changed and nothing was pasted — the one framing that does *not*
tell the user to press ⌘V, which would paste the new owner's content.

**Combined copy bounds.** The palette's bulk copy and paste join the selected
bodies, in the order the palette sends them and with its `CombineSeparator`,
into one clip through `NagoriRuntime::copy_entries_combined`, which admits the
selection *before* it reads anything: duplicate ids are collapsed, the
de-duplicated count is capped at `MAX_COMBINED_COPY_ENTRIES` (100), and each
body is appended to a single buffer with a `checked_add` against
`MAX_ENTRY_SIZE_BYTES`. The joined text is classified before the write and
stored only after it lands, so a copy or paste dropped by the publish check
(the palette dismissed meanwhile) leaves no history row. An over-limit
selection leaves both the database and the clipboard untouched, and peak memory is one buffer plus one entry rather than
the whole selection twice over (the earlier shape collected every body into a
`Vec<String>` and joined it, so a large selection of maximum-size entries
reserved hundreds of megabytes only to fail the same limit at the end).

---

## 11. IPC boundary

**Transport.** Newline-delimited JSON over a per-platform stream
transport: Unix-domain sockets on macOS / Linux, Win32 named pipes on
Windows. The client writes one `IpcEnvelope { version, token, request:
IpcRequest }` line and reads one `IpcResponse` line. `version` is the
wire-protocol version (currently `1`); the daemon refuses a request that
names another one, or none, before it looks at the rest. Defaults:

- **Unix.** Socket at
  `~/Library/Application Support/nagori/nagori.sock` (macOS) or the
  equivalent XDG location on Linux. The bind sets a tight umask so the
  socket inode is born owner-only (`0o700`); the owner-execute bit is
  irrelevant for a socket, and there is no follow-up `chmod` to avoid a
  symlink-follow race in a shared parent.
- **Windows.** Named pipe `\\.\pipe\nagori`. The first instance is
  bound synchronously during daemon startup with
  `ServerOptions::first_pipe_instance(true)` so a second daemon trying
  to publish the same name fails the launch (rather than only logging a
  warn line from a background task). The accept loop then chains fresh
  `NamedPipeServer` instances after each connect, mirroring the Unix
  `accept` semantics. Every instance — first and chained alike — is
  created with an explicit DACL whose single ACE grants only the daemon's
  user (`GENERIC_READ | GENERIC_WRITE`), and `reject_remote_clients(true)`
  closes the UNC/SMB surface, so the pipe ACL and the sibling token file
  act as two independent gates.

**Single-instance & stale-socket handling.** A daemon takes a
process-lifetime advisory lock (`nagori_storage::ProcessLock`, an
`flock(LOCK_EX)` / `LockFileEx` over a `nagori.lock` file) on the
**directory that holds its SQLite store**, acquired *before* it opens
the store (`acquire_data_dir_lock`, called from the CLI's `daemon run`)
and held for its whole run. The desktop shell locks the same directory
in `AppState::try_new_at`, so on **every** platform a second daemon — or
a daemon vs. the desktop app — against the same store refuses to start
rather than co-owning it and double-capturing. (Windows additionally
gets daemon-vs-daemon exclusion from the named pipe's
`first_pipe_instance(true)`, but the store-directory lock is the gate
that also covers the app.) The store lock is the authoritative
single-instance gate for the **store**. Every host — the desktop, the
daemon, and the CLI's direct writes and clear-on-quit recovery — derives
the directory from `nagori_storage::store_lock_dir`, the parent of the
symlink-resolved DB path, so two hosts that reached one store through
different aliases (a symlinked DB file or data directory) still contend
for a single `nagori.lock`.

Binding the IPC endpoint is gated by a *second*, independent
process-lifetime lock keyed on the **endpoint** rather than the store
directory: `ProcessLock::try_acquire_at` over a `<token>.lock` file
(the token path is already derived per endpoint and lives under the
per-user app-data dir, so it is filesystem-backed even where the socket
is a Windows pipe name). `spawn_ipc_server` takes it before binding and
the bound server holds it for its lifetime, releasing it only *after*
shutdown has removed the socket / token files — so the next owner cannot
bind mid-cleanup. Only the endpoint-lock holder may bind, which is what
makes `bind_unix_replacing_stale` sound: `bind_unix` (the conservative
primitive used by `serve_unix` and tests) refuses any pre-existing
socket, while `bind_unix_replacing_stale` reclaims one only when the
socket is **dead** — a crashed predecessor's, or its own after a
supervisor restart. Re-holding the endpoint lock (not a fragile
`connect()` probe, which a dead process can fool) is what proves no live
peer owns it, so the leftover socket is known-stale; this holds even when
the store lock lives in a *different* directory (custom `--db` /
`NAGORI_DB_PATH`). A socket with a *live* listener is still refused
rather than unlinked as defense in depth, so removal never hinges on a
connect failure alone. The kernel drops both locks on process exit —
including a crash — so there is no stale-lock file to clean up.

> **Local storage only.** Both locks rely on the kernel honouring
> `flock` / `LockFileEx`, which holds on local filesystems but is *not*
> guaranteed across hosts (or even across processes on one host) on NFS —
> older `nolock` mounts especially — and some SMB/CIFS configurations.
> Pointing the data directory at a network share is therefore unsupported:
> two owners could both acquire the lock and double-capture. There is no
> portable code-level mitigation.

An auth-token file is written into the daemon's private per-user app-data
directory (`0o700` on Unix). On Unix it is `0600` (created `O_CREAT|O_EXCL`
under a `0o077` umask, then `rename(2)`d into place, so it is never
world-readable for an instant and a planted symlink is replaced rather than
followed); on Windows it lives under `dirs::data_local_dir()/nagori/` with an
explicit DACL granting the current user, `BUILTIN\Administrators`, and
`NT AUTHORITY\SYSTEM` (forced onto every launch via a `CREATE_NEW` temp file
with the descriptor attached plus an atomic `MoveFileExW`, since a plain
`CREATE_ALWAYS` write would truncate but inherit whatever descriptor a prior
launch left behind). On Unix the default endpoint's socket lives in that same
directory (token and socket side by side), while a custom `--ipc` socket can
sit in a world-writable parent — the token stays in the app-data dir rather
than following it there, keeping its symlink / ownership guarantees
independent of where the endpoint lives. (A Windows pipe name has no
filesystem location, so the token directory is always the app-data dir.)
When the user passes `--ipc <custom>` to either the daemon or the CLI, both
sides derive the token filename from the endpoint with one scheme on every
platform: the default endpoint keeps the historic `nagori.token`, while every
other endpoint becomes `<sanitised>-<8 hex>.token` — the endpoint's last
path / pipe segment with filesystem-unsafe characters replaced, plus the
first eight hex characters of `SHA-256(<full endpoint>)`. So `…/dev.sock`
becomes `dev.sock-<8 hex>.token` and `\\.\pipe\nagori-dev` becomes
`nagori-dev-<8 hex>.token`; without the hash, two endpoints whose sanitised
tail collides (e.g. `\\.\pipe\a:b` and `\\.\pipe\a?b`, both reducing to
`a_b`) would race for the same token file. The server rejects envelopes
whose token does not match via constant-time comparison.

Two checks come before the token. On Unix the client compares the peer's
effective uid (`SO_PEERCRED` / `getpeereid`) with its own and sends nothing to
a socket another user serves, since the envelope would hand over the token. The
server reads the envelope's `version` on its own first and refuses anything but
`IPC_PROTOCOL_VERSION` with `unsupported_protocol_version`, so a client from an
incompatible release learns that instead of a parse error about a request this
build does not know. There is no negotiation and no older format to fall back
to. An added field that has a default does not change the version.

`cli_ipc_enabled` is enforced live, not only at daemon startup. The
daemon supervises the IPC server from the settings watch channel: enabling
the toggle binds the endpoint and writes a fresh token, while disabling it
drains the accept loop and removes the socket/token files. The runtime
also rejects non-control IPC requests while the toggle is off; `Health`,
`Doctor`, `Capabilities`, and `Shutdown` remain available to support
diagnostics and orderly exit.

**Hosts.** The IPC server is not daemon-only: the desktop shell runs the
same supervisor (`spawn_cli_ipc_supervisor`) against its in-process
runtime, so the CLI reaches whichever surface currently owns the store —
both serve byte-identical IPC on the same default endpoint, and the
store-directory lock guarantees at most one of them runs per store. One
caveat when `NAGORI_DB_PATH` / `--db` point a process at a non-default
store: the store lock is per store directory while the default endpoint
is one per system, so a custom-store desktop and a default-store daemon
can run concurrently and both want the endpoint. The endpoint-ownership
lock makes that deterministic: whichever binds first owns the endpoint,
the other is refused at the lock and retries with backoff, and when the
owner exits (releasing the lock after its files are cleaned) the waiter
takes over cleanly — a race-free hand-off rather than a `connect()`-probe
contest. Which store the CLI reaches is still "whichever process owns the
endpoint", so to address two instances *intentionally* start the
*daemon* with a custom `--ipc <endpoint>` and point the CLI at it; the
desktop always serves the default endpoint (it is not configurable) and
then owns it uncontended. Because reaching the endpoint does not identify
the store behind it, both hosts report the canonical path of the store
they opened in `Health`, and the CLI checks it before routing a
lock-gated write: a write aimed at a `NAGORI_DB_PATH` store that another
instance serves the endpoint for is refused (pass `--ipc` for the owner of
that store) instead of landing in the wrong history, and an `--auto-ipc`
read in the same situation reads the targeted store locally.

`Shutdown` means "stop the process that serves this endpoint" on both
hosts. The daemon exits; the desktop routes the cancelled runtime into
its normal quit path (the same `ExitRequested` cleanup as tray Quit, so
workers drain, the socket / token files are removed, and `clear_on_quit`
is honoured). A desktop that kept its tray and palette up over a stopped
runtime would look healthy while capturing nothing, so it never stays
running after `nagori daemon stop`.

**Request / response types** (`nagori-ipc::protocol`):

```rust
enum IpcRequest {
    Search, GetEntry, ListRecent, ListPinned,
    AddEntry, CopyEntry, PasteEntry,
    DeleteEntry, PinEntry, Clear,
    RunQuickAction, RunAiAction,
    GetSettings, UpdateSettings,
    Doctor, Health, Capabilities, Shutdown,
}

enum IpcResponse {
    Search, Entry, Entries, Settings,
    AiOutput, Cleared,
    Doctor, Health, Capabilities,
    Ack, Error,
}
```

Permissions are not exposed over IPC; CLI clients query them through
`nagori doctor`, which is a separate request that aggregates version,
paths, daemon status, and `PermissionChecker::check()` output.

**Backpressure & limits.** `MAX_IPC_BYTES` caps per-message size. The
server uses an `accept_loop` over a `bind_unix` listener; each
connection runs on a tokio task and shares the same `NagoriRuntime`.
Beyond the read/write timeouts, the handler itself runs under a
`HANDLER_DEADLINE` backstop and a concurrent peer-disconnect watch: while a
handler runs the read half is watched for EOF, so when a client gives up and
closes (its own request timeout is far shorter than the deadline) the handler
future is dropped — cancelling its in-flight work and freeing the connection
permit, the AI permit, and any pending DB query — instead of finishing a
response no one will read. The deadline only fires for the degenerate case where
the peer neither reads nor closes while a handler is wedged; it is sized above
the longest legitimate handler (a `RunAiAction` bounded by its own absolute
deadline). Because every handler is bounded this way, an accept loop parked on
a saturated permit pool is busy rather than wedged: it keeps refreshing the
liveness timestamp while it waits, so the supervisor's wedge probe does not
abort a healthy server that is serving a long request (e.g. an AI action under
`--ipc-max-connections 1`).

**Error model.** `IpcError` carries a stable `code` (English) plus a
human-readable `message`. The desktop frontend maps `code` to
localized copy; the CLI prints `message` directly.

See [`docs/ipc.md`](./docs/ipc.md) for the full request/response
schema.

---

## 12. Tauri boundary and frontend

**Command layer (`apps/desktop/src-tauri`).** Tauri commands are thin:
deserialize → call `NagoriRuntime` → serialize a DTO. Direct SQL,
ranking, or AI logic in a `#[tauri::command]` is a regression.

```rust
#[tauri::command]
async fn search_clipboard(
    state: tauri::State<'_, AppState>,
    query: String,
) -> Result<Vec<SearchResultDto>, CommandError> {
    state.runtime.search(query.into()).await.map_err(Into::into)
}
```

**Window / shell exception.** Two narrow categories of platform call
**do** live in the command layer because they coordinate desktop
focus, not domain logic:

- `state.window.activate_app(bundle_id)` (via the
  `WindowBehavior` trait) — reactivates the app that was frontmost
  before the palette stole focus, so Cmd+V lands in the right window.
  The palette-confirm path runs this **regardless of the `auto_paste`
  setting**: with auto-paste on, focus must return before the synthesised
  Cmd+V; with auto-paste off, every palette output format leaves the user to
  paste manually, and restoring focus means their next Cmd+V hits the source
  window without first clicking to re-activate it. Linux Wayland captures no
  frontmost handle, so this is a no-op there and the compositor's own post-hide
  focus handoff returns focus to the source surface.

Both are deliberately scoped to UI focus / shell integration and do
not duplicate runtime logic.

**Frontend layout** (`apps/desktop/src/app/components/`):

- `Palette.svelte` — top-level container. Stacks `SearchBox` (with the
  `FilterMenu` trigger and a settings button at the field's trailing edge) →
  `FilterChips` → (`ResultList` + `PreviewPane`) → `StatusBar`. The window
  is transparent and undecorated, so the palette draws its own rounded,
  hairline-edged frame over an opaque surface; its `--palette-*` colour tokens
  (one set per theme in `app.css`) are remapped onto the shared tokens for the
  palette subtree only, leaving the Settings window's look alone. The action
  menu (`ActionInspector.svelte`) floats over the palette rather than taking
  a column, and its work view covers the whole frame, so the list and the
  preview stay as they were underneath. The selection is an index into
  the result list, so each result set decides where the cursor lands
  (`searchQuery.svelte.ts`): a new query starts at the top, while a same-query
  refresh — a background capture's `clipboard_changed`, a pin toggle, a
  delete, a filter change — keeps the cursor on the selected entry by id (or
  on its neighbour at the same position when that entry left the list). A
  capture landing mid-browse therefore can't swap the target of the next
  Enter, the preview, or the inspector for the newest entry. Palette
  bindings are resolved by a window-level keydown listener, so a chord that
  doubles as a text-editing gesture is left to the search box while it holds
  text (`yieldsToTextField` in `keybindings.ts`): the word-delete chords
  (Ctrl+Backspace / Ctrl+Delete on Windows/Linux — where the primary-modifier
  swap turns the ⌘⌫ delete into Ctrl+Backspace — and ⌥⌫ on macOS) and
  Home / End. From an empty query they fire their palette actions as usual,
  and an auto-repeated deletion chord never does, so holding Ctrl+Backspace
  to wipe the query cannot roll on into deleting entries. ⌘⌫ on macOS stays
  a palette chord even while typing, matching the Finder / Maccy convention.
  The defaults live in one table (`PALETTE_BINDINGS`); an entry with a `slot`
  is the one binding a `paletteHotkeys` setting stands for (`buildBindings`):
  an absent setting keeps it, an empty string switches it off, any other
  value replaces it. Entries without a slot are fixed, so the "Next item" /
  "Previous item" settings change only the extra cursor keys (Ctrl+N /
  Ctrl+P, shipped on macOS only because Ctrl+P is the pin chord elsewhere)
  and ↑↓ always move the cursor. Settings refuses a value whose chord —
  resolved per platform, so `CmdOrCtrl+P` and `Ctrl+P` are one chord off
  macOS — another binding or a global shortcut already holds, or that types
  into the search field
  (`paletteHotkeyProblem`), names the holder, and changes nothing else; a
  return to the default is checked the same way, and switching a key off
  frees it for a swap. `validate_for_save` refuses the same shapes among the
  stored values. A stored collision (a value saved before a newer default
  took its key, or one edited by hand) still loads: a user value takes over
  a modified default as it did when saved, two user values on one chord are
  both left unbound, the unmodified fixed keys (arrows, Home / End, Enter,
  Escape) always win, a stored key that types into the search field stays
  unbound, and Settings notes the problem under each setting involved. The open menus step with the same `select-next` / `select-prev`
  bindings (`menuStepChord`), so a changed cursor key works there too.
  Plain Enter / Space on a focused native control belong to that control
  (`yieldsToControlActivation`), so activating a filter, disclosure, or settings
  button cannot also confirm a result. The search input and enabled result
  options retain palette confirmation; Space confirms a focused result without
  consuming spaces typed into search. During multi-selection a plain row click
  clears the group and selects the clicked row without executing it; confirm
  pastes the joined selection (`paste_entries_combined`, through the same
  hide → restore-focus → auto-paste path as a single entry) and copy copies
  it. Both join in the order and with the separator the combined preview
  sets (`stores/combine.svelte.ts`). Shift+↑/↓
  (`multi-extend-next` / `multi-extend-prev`) grows or shrinks a contiguous
  range from the cursor (`extendMultiSelect`). Every way of growing the
  selection stops at `MAX_MULTI_SELECTION` (100, mirroring
  `MAX_COMBINED_COPY_ENTRIES`): select-all takes the first rows, a range fills
  from its anchor, a toggle or range step past it is refused, and the footer
  says the limit was reached. The range is held by entry id —
  anchor, moving end, and the selection that existed before it started, which
  always survives shrinking. Any other selection change, plain navigation
  (arrows, Home / End, hovering onto another row), showing the palette again,
  or a new result set
  (`reconcileMultiSelect`) ends the range, and the next press anchors afresh at
  the cursor. An auto-repeated press never starts a range, so holding the chord
  while a capture lands stops instead of sweeping the new row in. The chord does
  nothing while the expanded preview hides the list, and, like Home / End, it
  belongs to the search box's text selection while the query holds text
  (`targetHoldsText`, checked after the chord resolved to the range, so a user
  remap of Shift+↑/↓ still fires there).
- `SearchEmptyState.svelte` — replaces an empty result list with distinct
  loading, search-error, no-query-match, no-filter-match, paused-capture, and
  first-capture guidance. Search errors offer retry; query/filter misses offer
  one reset that clears both the query and filters and returns focus to search.
  Loading and guidance use
  `role="status"`, while a settled error uses `role="alert"`.
- `FilterMenu.svelte` — one trigger at the search field's trailing edge
  opens a panel holding every filter, so the resting palette spends no row on
  them. Filters compose freely: a single-select date window (*Today* /
  *Yesterday* / *Last 7 days* / *Last 30 days*, re-clicking the active one
  clears it), multi-select content kinds (*Text* / *URL* / *Code* / *Image* /
  *Files*, each mapping to one `ContentKind`), a single-select source app, and
  a *Pinned* toggle. Choosing the source-app row swaps the panel's content for
  the app list (with a back button, and a search field once there are more
  than eight apps) instead of opening a second menu below it, so every row
  stays inside the panel; the panel is capped to the window below the search
  field and scrolls in a short window. A condition in force reads as an
  accent-tinted chip, and the chosen app carries a check mark. The source-app options come from the
  `list_source_apps` command — every distinct source app in the live
  (non-blocked) history, most recently seen first, grouped over the partial
  `idx_entries_source_app_name_live` index — rather than from the result
  page, which only holds the rows that matched and collapses to the active app
  once the filter applies. The list refreshes each time the panel or the app
  list opens; the active app and any app on screen that the last fetch
  predates are folded in, and a leading *All apps* row clears the selection.
  The trigger shows how many conditions are in force. ↓ on the trigger opens
  the panel on the first condition in force, arrows move between its
  controls, Escape steps back from the app list and otherwise closes the panel
  and returns focus to the trigger, and focus or a click leaving it closes
  it. While open, every keydown in the menu — the trigger included — is
  stopped so it never reaches the palette's window-level bindings, and an
  Enter that commits an IME candidate picks nothing. All filters feed
  `currentFilters()` into every `searchClipboard` call; the daemon's
  search-cache key compares the full `SearchFilters` struct, so each
  combination caches independently.
- `FilterChips.svelte` — the conditions in force, shown under the search
  field only while there are any: one chip per condition (the date window,
  *Pinned*, each kind, the source app) with its own remove button, plus a
  *Clear all* button once there are several and the "kept from last time"
  note. Removing a chip moves focus to its neighbour; removing the last one
  returns focus to the search field.
- `lib/tooltip.ts` — the label for the palette's icon-only buttons (filter
  menu, settings, pin, preview copy / expand / details, match stepping, chip
  remove), in place of `title`, whose webview tooltip waits about a second.
  It shows after 350ms (or on focus reached with Tab), at once for a
  neighbour right after one was shown, from one body-level element kept
  inside the window; it hides on scroll or when the window loses focus, and
  is `aria-hidden` since it repeats the button's accessible name.
- `StatusBar.svelte` — one 44px line: the recording state (which doubles as
  the capture toggle, shown as a warning while paused), the number of rows
  shown (worded as "shown", since the palette only knows the page it fetched,
  not the size of the history), and diagnostic notices on the left; on the
  right, what Enter will do and the action menu. The search timing is not
  shown. Other shortcuts (pin, preview, multi-select, settings) keep working
  without a hint; the mouse reaches them through the row, the search field's
  settings button and the action menu, and the full-width preview gets a
  footer button only while the side preview is not on screen. Shortcut hints
  use the same effective `buildBindings` result as the palette matcher,
  including remaps and collision removal. The confirmation verb follows the
  current behavior: paste, copy and return, or opening a URL confirmation.
  During multi-selection the right side swaps to the combined paste, the
  combined copy (described as saving the joined rows as a new item) and
  clearing the selection, and the left side counts the selection and the rows
  the join leaves out. The paste / copy labels count the rows the join takes
  (`combineCounts`), a bulk delete the whole selection; with nothing
  joinable, or a join the preview says is too large, paste and copy are
  disabled everywhere (footer, keys, right-click menu) with the reason in the
  user's language, and the message goes away with the selection. A bulk
  action acts on the selection as it stood at the key press: if it changed
  while the action waited for a search, the action is dropped with a note. The
  right-click menu on a selection acts on the rows it was opened for; if any
  of them left the list before a paste, copy or delete runs, the action is
  dropped with a note rather than run on what remains. The preview is keyed to
  the selection, order, separator and entry size limit, and asked again when
  the list refreshes (a selected body may have been edited), keeping the
  previous answer on screen until the new one arrives. The preview
  pane gives way to the combined preview: the daemon's own join
  (`preview_entries_combined`, sharing `walk_combined` with the copy, read
  only, the first 4,000 characters with line breaks and indentation as
  stored, checked by the copy's policy and shown redacted wherever it is
  sensitive — under `StoreFull` too, which copies the raw join — with no
  audit row or entry written, nothing for a join over the
  limit, latest request wins), an order toggle (list order / reversed — the
  recent listing is newest first, so reversed is the copy order) and the
  separator choice; with the side pane hidden the `open-preview` chord shows
  it full width. The
  Accessibility indicator opens the permissions window
  (`open_permissions_window`; from the palette it only shows the window and
  never starts the grant). It uses the shared 5-state
  `resolvePermissionUiState`, shows only while auto-paste is on and the
  permission read succeeded, and hides once the grant lands and on
  `Unavailable` platforms (everything but macOS) where there is no grant
  to request. A paste-failure notice links to *Advanced*, or to *General*
  when the helper tool is missing. Persistent
  paste-failure and capture-skipped notices expand to show their localized
  reason and a settings link; a separate × button dismisses them. Paste
  diagnostics take priority over Accessibility warnings, followed by
  capture-skipped notices; an `accessibilityMissing` failure folds into the
  Accessibility indicator. Warnings never hide the actions.
- `ResultItem.svelte` — kind-aware row renderer. Every row is one 40px line
  with a 24px leading column, so the text starts at the same x whatever the
  kind: the column holds a picture when there is one (an image thumbnail, or
  the swatch of a lone six-digit hex colour on a Public / Unknown row, see
  `lib/colorCode`), otherwise the icon of the app the entry was copied from
  (`SourceAppIcon.svelte`, macOS; see *Source-app icons*), and a kind glyph
  of the same size while that loads or where there is none. The selected
  row is an inset, rounded band with a hairline edge, distinct from the
  lighter hover wash and from the focus ring drawn while the list holds
  keyboard focus. A row shows its pin in one place, the pin toggle after the
  time: filled gold on a pinned row, and on other rows an outline only while
  the pointer is on the selected row, so a row reached with the keyboard
  stays clean. Clicking it toggles the pin without pasting the row. A named
  entry leads with its name. URL rows show the host and path only — a
  service name would read like the app the entry came from. Code rows show
  their first line with text on it. Hover selects a row only
  when the pointer actually moves over it (`mousemove`, de-duplicated on screen
  position in `ResultList`), never on `mouseenter`: engines dispatch a
  synthetic move at the unchanged position when content scrolls under a
  resting pointer, so an arrow-key scroll or a capture landing at the top
  would otherwise hand the selection to whatever row sits under the cursor.
  Focusing a row selects it;
  arrow navigation moves DOM focus with the selection once focus is inside the
  result list, while navigation from search retains input focus. Rows and pin
  buttons are disabled while the action inspector locks the list. Without the
  preview pane, code rows show a language badge sourced from the backend
  `language` (the same canonical
  id the preview highlighter uses), falling back to a client-side sniff
  (`lib/codeLanguage`) only for legacy rows that predate detection. Image
  rows — which carry no body text — surface the probed `width×height`
  dimensions, the primary payload's byte size, and a *Screenshot* badge
  when the source app looks like a screenshot tool (`lib/screenshotSource`).
  Public / Unknown image rows show a small cropped thumbnail in the leading
  column, from the same `/thumb/<id>` endpoint the preview uses
  (`EntryThumbnail.svelte`, shared with the file-list preview): consecutive
  screenshots share a source, size and age, so the picture is the quickest
  way to tell them apart. The image is lazy-loaded, so only rows scrolled
  into view request (and, on a cache miss, generate) a thumbnail; it retries
  the endpoint's 503 a couple of times and falls back to the kind glyph; the
  glyph holds the slot until the picture has loaded, so a pending or failed
  thumbnail never shows a broken-image placeholder.
  Other sensitivities keep the glyph, since the endpoint refuses them.
  A small reason chip surfaces the strongest *match* signal (*Exact* /
  *Prefix* / *Match* / *Text* / *Fuzzy* / *Semantic*) for query-driven
  rows; recent-listing rows stay chip-free since their only reason is
  recency. Semantic / fuzzy hits get a distinct hue so they read as a
  deliberate match type rather than a weaker one. Rows stay one line and
  give the width to the content: while the preview pane is showing they are
  *compact*, keeping only the privacy marker and the age in the trailing
  metadata, and the source app and match reason rest in the pane's footer
  instead (both return to the row when the pane is turned off). Each row has a
  checkbox (a sibling button, like the pin toggle) that adds it to the
  multi-selection without pasting: before anything is selected it shows only
  on the hovered selected row, in place of the source icon so the row never
  shifts, and once a selection exists every row reserves a leading column for
  it. The right-click menu offers the same entry (*Select*) and, on the
  selection, *Clear selection*. A
  selected row that grows to two lines was considered and rejected: the rows
  below would shift under a stationary pointer (and hover selects), the list
  height is sized from a fixed per-row height, and the pane already shows
  the extra detail for the highlighted row. For a query-driven row the
  preview text is the backend's match excerpt when the match sits past the
  head of the body (see *Match excerpts* in [section 8](#8-search)), so the
  row shows the matched passage instead of a shared opening. The row's preview text
  is run through the shared `lib/highlightQuery` helper — a
  case-insensitive raw-substring scan (one pass per whitespace term,
  overlapping ranges merged) — so exact / substring / CJK hits are marked
  in place via `HighlightedText.svelte`; FTS / semantic hits that have no
  literal substring simply show no marks and lean on the reason chip. The
  query is `searchState.appliedQuery` (the query the visible results were
  produced for), threaded through `ResultList`, and the same helper marks
  the preview pane body, so list and preview stay in lockstep. Only the
  rows near the viewport are in the DOM (`lib/listWindow`): every row is
  `ROW_HEIGHT_PX` tall, so the scroll offset alone says which rows those are,
  and the rest are margins of the right height. What a search, a cursor
  move or a refresh renders therefore does not grow with the number of loaded
  rows.
  Two rows stay rendered wherever the list is scrolled to: the selected one,
  which `aria-activedescendant` names and DOM focus may be on, and the first
  history row, which carries the heading below the pins. `aria-posinset` /
  `aria-setsize` tell assistive technology about the rows that are left out.
- Palette focus model (`Palette.svelte`, `SearchBox.svelte`,
  `ResultList.svelte`). The search input is a labelled `combobox` that keeps
  focus while typing; ↑/↓ move the highlighted result, which the input exposes
  through `aria-activedescendant` (the option ids are keyed by entry id so they
  survive re-ranking). The result list is a labelled, `aria-multiselectable`
  listbox. Only the highlighted row is tabbable (roving `tabindex`), so Tab
  moves from the search box and filters into the list in one step, and arrows
  then carry DOM focus with the cursor. `aria-selected` reports the
  multi-selection only, never the cursor, so a screen reader does not hear
  every highlighted row as selected. A single visually hidden polite live
  region announces the result count when a new query or filter set lands
  (`searchState.resultScopeVersion`; background refreshes and paging keep the
  version and stay silent) and multi-selection changes. Empty results are left
  to the empty state's own status message, and paging to the list footer, so
  no change is announced twice. While rows are multi-selected, the status bar
  shows the count, an explicit *Copy in list order (n)* button (the join runs
  top to bottom as listed, which can be the reverse of copy order) and *Clear
  selection*; each selected row shows a check in its leading column.
- Placement and size (`commands/window_commands.rs`, `Palette.svelte`). Each
  open centres the palette on the monitor under the cursor — not the active
  window's: that needs per-platform window-list access (and Wayland withholds
  it), while the cursor is where the user's attention is when they press the
  hotkey, and the two agree in the common case. It centres within the
  monitor's *work area* (`Monitor::work_area`), so it never opens under the
  menu bar, the Dock or a taskbar, and shrinks to fit a work area smaller than
  the window (`fit_centered`, unit-tested). With `palettePosition: pointer`
  it opens instead with the pointer over the highlighted row's text — the row
  Enter or a click without moving acts on — moved in from the work area's
  edges only as far as needed (`fit_at`, unit-tested), and a later height fit
  keeps that corner rather than re-centring. The window is first placed from
  the last measured anchor (`DEFAULT_POINTER_ANCHOR` before there is one);
  once the rows it opened with are laid out, the palette measures the
  highlighted row's text (`getBoundingClientRect`, so a pin header, kept
  filters or a resumed search are accounted for) and
  `align_palette_to_pointer` moves the window to put it under the pointer and
  keeps the measurement. The request names the showing it was measured in (the
  backend palette session number) and is dropped for any other; it aligns to
  the pointer position recorded when the showing was placed (also reused by a
  compact-layout width change), never a fresh read; and the palette skips it
  once a key, wheel or pointer movement shows the user has started, so
  the window never jumps under a hand already on its way. Until the placement
  puts the row under the pointer (or fails), or a key, pointer movement or
  scroll shows the user has started, a click on a row (or on its pin toggle or
  selection box) does nothing: the window first shows where the last placement
  left it, and a pin header or kept filters that changed since shift every row
  under a resting pointer. `align_palette_to_pointer` answers whether the row
  landed there; a window moved aside to stay on screen leaves another row
  under the pointer, so the hold stays until the pointer moves. A press
  neither ends the hold nor stops the placement, and a press on a row does not
  focus (and so select) it, since the placement measures the selected row;
  only the primary button's press counts; keys are never held. Whether a
  showing was placed at the pointer comes from the backend
  (`palette_placed_at_pointer`, asked as the showing starts), not the
  palette's copy of the settings, which can lag a change just made; a centred
  showing is released as soon as it answers, and so is one when the question
  fails. On Windows the
  anchor and the window size are taken at the target monitor's scale, since
  the window may still carry the one it was hidden on and is resized by the
  ratio when it moves (`rescale`); it is moved before it is resized, so that
  ratio is not applied twice. The pointer is read outside the session lock,
  since the read can wait on the UI thread. Hover selection already ignores a pointer that has not moved, so the
  row under a resting pointer is not picked by opening there. The *Visible rows* setting is a
  height: on mount, whenever the setting changes, and on every show the
  palette measures its chrome (search box, filters, status bar) and asks
  `fit_palette_height` for that plus `rows × 40px` (twelve rows by default;
  an upgrade moves a setting still at the old default of eight, sized for
  48px rows, to twelve); the backend clamps it to the work area and
  re-centres, so the configured rows show without scrolling
  where the screen has room, a tall setting on a small screen still fits, and
  a window shrunk on a small screen grows back on a larger one. A notice
  appearing in the status bar does not re-fit the window. With four rows or
  fewer the preview pane drops its footer details and tightens its padding,
  so the body keeps some of the little height there is; the compact footer
  hides its key guide while a status note shows, so the note reads whole.
  The user can move the palette by pressing on the frame around the search
  field or its glyph (`SearchBox.svelte`), kept open or not: the palette
  sends `drag_palette` with its showing's number, and the backend notes the
  move on that showing before starting the native drag, so the palette needs
  no core window permission. For the rest of that showing the height and
  width fits keep the top-left corner instead of centring again,
  `align_palette_to_pointer` stands down, and a kept-open palette brought
  back by the hotkey stays put; the next showing opens where *Where the
  palette opens* says. Only with *Where you last moved it*
  (`palettePosition: last`) is a position stored: while a dragged showing
  moves, each `WindowEvent::Moved` records the window's top-left corner in
  memory as an offset from its monitor's work-area origin, keyed by the
  monitor's name and its origin in the arrangement (so two displays of one
  model keep their own places), and the file write is coalesced over
  300 ms (`state/palette_place.rs`, up to 8 monitors, in
  `<database file>.palette-place.json` beside the database). A showing opens at the offset
  saved for the monitor under the pointer, moved in from the edges by
  `plan_open` when the work area, scale, row count or layout width changed
  since, and the height fit keeps that corner; a monitor never dragged on
  (or one unplugged and replaced) gets the centred placement. Keeping the
  palette open is independent of this setting.
- Narrow layout (`Palette.svelte`, `FilterChips.svelte`). The window can be
  as narrow as 480px while the side preview pane takes 38% of the palette
  width (clamped to 260–360px, so ~270px in the default 720px window), so below a
  measured palette width of 680px (`bind:clientWidth`) the list takes the
  full width: the side preview steps aside (the expanded preview stays one
  deliberate toggle away — the `open-preview` chord or the status-bar
  *Preview* button) and the four date chips fold into one *Date* menu with an
  *Any time* reset, which keeps the filter row on one line in the longer
  translations (German / French date labels). The *Kept from last time* note
  is the first thing to shrink when the row is full. An unmeasured width (0)
  keeps the wide layout.
- Layouts (`paletteLayout`, picked from pictures in Settings ▸ Appearance).
  `split` (the default) shows the list and the preview side by side,
  `list_only` gives the list the full width (the preview stays one toggle
  away as the expanded view), and `compact` is described next.
- Compact layout (`paletteLayout: compact`, `Palette.svelte`,
  `fit_palette_width`). An opt-in alternative to the side-by-side default:
  the palette shows a 480px list alone (the window's minimum width) and widens
  the window by 320px to the right while the preview is asked for (the
  `open-preview` chord or the status-bar *Preview* toggle, closed again by
  Escape; the pane's own header button still opens the full-width view) or
  rows are multi-selected (the combined preview). The window keeps its left edge
  (`resize_from_left`, shifting left only to stay in the work area) and the
  list keeps its width, so opening the pane never moves the rows. Every
  showing starts with the list alone, centred, and without a full-width preview left over; leaving the layout restores the
  740px split width, centred. The action menu is an overlay and needs no pane.
  The footer stays one 44px line at 480px: live capture shows as its dot (a
  pause keeps its words), the count is short (the full wording is its
  tooltip), and secondary actions show their keys with the names as tooltips
  and accessible names.
- Reopen behaviour (`stores/paletteSession`, `Palette.svelte`). The palette
  window hides on blur, so a window `focus` means it was shown again, and how
  the previous showing ended decides what the new one does. One that ended
  with an action that hides the palette (a paste or copy of an entry or a
  representation, or pasting an action result — the IPCs run through
  `runSessionEndingAction`) starts a new paste: the query, filters, and
  multi-selection are cleared, the inspector and expanded preview close, and
  the recent list shows. One dismissed without acting (Escape, clicking away,
  the hotkey) resumes: the query, filters, and multi-selection are kept, and
  the query text is selected so typing starts a new search while ↑/↓ and Enter
  continue the kept one. Active filters that survive a resume get a *Kept
  from last time* note beside the clear control until a filter changes. An
  action counts as an ending once its IPC succeeds, or when the backend's
  `paste_failed` event — sent only after the palette hid and the copy landed —
  arrives while one is in flight; a bare rejection (a copy that failed before
  the hide, or one the user clicked away from) does not, so it resumes. An
  action's result only speaks for the showing it started in: reopening while
  one is still running (a paste waiting out its delay after the hide) starts
  fresh, and that action's late result no longer decides the reopen after
  that. The showing's identity is the backend's palette session number
  (`PaletteTicket::id`), which the palette learns on each show
  (`current_palette_session`): `paste_failed` notices carry the number of the
  showing their paste started in, so a late notice from an earlier showing is
  not taken for the current one. The same number travels with every palette
  copy and paste command, and the backend drops one whose showing is no longer
  the open one, so a request still on its way when the palette was dismissed
  and shown again never acts for the new showing; a failure that comes back
  after the palette was shown again is reported as cancelled, not in the new
  showing's status bar. Escape and the close action let go of the actions
  still running (the backend drops them), so the next opening resumes; a
  click away cannot be told from the hide after a paste and keeps the fresh
  rule. Either
  way focus lands in the search box and the cursor on the first row with the
  list scrolled to the top: the entries copied since the last showing are the
  likeliest target, while the row highlighted back then has been pushed down by
  them. A same-query refresh otherwise keeps the cursor on the selected entry,
  so the reopen's search carries a `cursorToTop` flag that also covers a
  capture refresh superseding it; moving the cursor before it lands drops the
  flag, so Enter acts on the row the user picked. Every hide closes the action inspector,
  cancelling its run, so nothing from the dismissed session comes back.
- Result paging (`stores/searchPages`, `ResultList.svelte`). A search asks for
  50 rows. Once the user nears the end of the list, by scrolling or with the
  cursor, the next 100 are read through `search_rest` / `search_next` and added
  below, until every match is listed; a list nobody reads through costs one
  page. Down on the last row waits for the next rows instead of wrapping while
  there are more. The footer below the listbox (outside it, so the listbox only
  owns options) says how many entries are shown and offers *Show more* as well;
  when a page fails the list stays, the footer says so, and only that button
  (or Down on the last row) asks again. If too many entries match to order them
  all, the end of the list suggests narrowing the search instead of claiming
  that everything is shown. The count lives in a live region that stays mounted
  once the list was paged; when the last page removes a focused *Show more*,
  focus moves to the first newly loaded row. An answer for a list that has been
  replaced is dropped, and a continuation the backend let go of is started
  again behind the rows already listed.
- Keeping a list current (`stores/searchPages`). The unpaged recent listing is
  simply searched again on every change. Any other list keeps its order until
  the next search, so nothing jumps while the user reads on, and picks changes
  up by re-reading its rows by id (`refresh_search_rows`): a row shows the
  entry's current text, pin, name and sensitivity, and leaves when the entry is
  gone or no longer passes the filters. An edit that no longer matches the query
  keeps its row until the next search. A change that names its entry re-reads
  that entry only; one that does not (a mutation over IPC) marks every listed
  row: those in view, selected or multi-selected are re-read first, the others
  right after, so no deleted text waits to be scrolled to. An action reads its
  rows again before it acts if they are still marked, and is refused when that
  fails; the status bar then shows the error. A paged recent listing also reads its
  first page again, so new copies appear on top, and starts afresh when more
  than a page arrived at once. Changing the query, a filter or the order,
  clearing the history, or reopening the palette is a new search.
- Full-history search (`stores/searchQuery`, `SearchEmptyState.svelte`,
  `ResultList.svelte`). When the fast Auto search for a non-empty query
  returns nothing, the empty state says the quick search found nothing and
  offers *Search all history*, which re-runs the query as
  `SearchMode::Exact` — an unbounded substring scan that also finds
  fragments the bounded window misses. A non-empty Auto result list offers
  the same search in a footer (*Not in this list?*), so an old identifier
  or URL fragment stays reachable while recent look-alikes fill the list;
  the search box takes focus first, because the footer unmounts once the
  wider results land. The choice is scoped to the query and filters:
  refreshes keep the wider search, a new query or filter change returns to
  Auto. The status bar marks results that came from it, and an
  empty full-history result says no entry contains the text instead of
  offering the search again.
- `PreviewPane.svelte` — hydrates full preview lazily through
  `get_entry_preview` (head+tail-truncated at 128 KiB / 4 000 lines so the
  end of large bodies stays visible). The palette asks
  `stores/searchPreview` for the selected row's preview on every selection
  change, held arrow keys included, with no debounce: the store answers from
  a 32-entry cache at once (keyed by entry and sensitivity, plus the query
  for a truncated body; dropped on an edit, an image's text recognition, a
  settings save or a history clear, and for a fetch started before any of
  them; everything — cache, body on screen, fetches on their way — is
  forgotten when the palette hides, and the next showing fetches afresh; a
  palette kept open ignores its webview's `blur` and learns of a real hide
  from the native `nagori://palette_hidden` notice), and otherwise keeps at most two fetches in
  flight, the newest selection replacing any that waits, so the pane follows
  the cursor at the backend's pace. An answer for a row the user has left
  only fills the cache; until the selected row's body is shown the pane
  falls back to the row's own list snippet. The pane's chrome keeps the
  arrow cursor and is not selectable; each body that is (text and code,
  recognized image text, URL host and path, file paths, a swatch value,
  the combined preview) shows the text cursor over its whole box. The header names what the body is
  (the language for code, otherwise the kind) and carries a copy button —
  copy only, never a paste, whatever the auto-paste setting; it calls
  `copy_entry_in_palette`, the palette copy without the hide (same session
  check), so the palette stays open and the button turns into a check for a
  moment instead; hidden during
  multi-selection and for Blocked entries — beside the full-width preview
  toggle. The header names a
  localized kind rather than the preview's title, which is derived from the
  body. The body sits on the pane without a card of its own, so a short entry
  leaves the space below it empty, and the source app and age rest at the
  bottom of the pane. The technical fields (id, sensitivity, the size summary
  — lines and bytes, image dimensions and format, file count — and the match
  reasons) are opened from a button at the end of that row.
  A lone six-digit hex colour on a Public / Unknown entry is shown as a large
  swatch with its value. Includes a token-based syntax
  highlighter for `code` kinds. The same query match the result row marks
  is visible in the full body: `lib/highlightQuery` computes the match
  ranges (capping its own scan at 32 KiB so a large body stays bounded),
  non-code bodies render them directly, and code bodies overlay them on the
  token stream (`markSpans` splits tokens at match edges), so a match inside
  a keyword or string keeps its grammar colour under the mark. Every mark
  carries its match ordinal; when there are several matches, or one in a
  body longer than 20 lines, a stepper (*N matches*, ↑ / ↓ buttons with a
  polite position readout) scrolls to the previous / next match and styles
  it as current. A new body or query scrolls the body's own scroller so the
  first match is in view when it lies outside it, leaving a body whose first
  match is already visible at its start. A failed preview fetch shows its error with *Try again*
  (`retryPreview`, which forces `hydratePreview` past its settled-state
  guard — a failed query-only refetch keeps the old body on screen, which the
  guard would otherwise treat as done). When a search query matches text
  inside the elided middle, the DTO's `elidedContainsMatch` flag surfaces a
  warning. The flag is decided against the entry's stored normalized text
  (a term is hidden when the whole body holds more of it than the visible
  head and tail), so only the bounded visible part is normalized per
  keystroke, and an untruncated preview is kept across query-only changes
  instead of being fetched again. For Public text entries the truncation notice offers *Show full
  body*, which fetches the body up to 1 MiB via `get_entry_preview_full`;
  used from the side pane it also opens the full-width preview, where a
  body that size is readable. Non-Public entries hide the affordance
  because the IPC enforces the same gate.
  URL entries use a dedicated three-tier layout (`host_display` on top,
  `scheme` + `path_and_query` muted below) sourced from the
  `PreviewBodyDto::Url` fields populated via `url::Url::parse` +
  `idna::domain_to_unicode`. When the displayed Unicode host differs from
  its ASCII (`xn--…`) form a `role="status"` punycode badge surfaces the
  ASCII via `title`. The pane registers an Enter-key handler in
  `expanded` mode that opens a confirm modal and only then invokes
  `open_url_external(entry_id, url)`. The backend command re-fetches the
  entry, verifies the URL matches the stored claim, enforces
  `Sensitivity::Public`, restricts the scheme allowlist to `https` /
  `http`, and dispatches via `open --` (macOS), `ShellExecuteW` (Windows
  — avoids the `cmd.exe` argument parser), or `xdg-open` (Linux).
  Non-Public entries hide both the Enter hint and the open button. The
  full-width expanded preview is toggled by the `open-preview` binding
  (default `CmdOrCtrl+E`, remappable via `paletteHotkeys`, also reachable
  from the status-bar **Preview** hint button); the status bar surfaces the
  resolved accelerator so the feature is discoverable rather than buried.
  Image kinds render through `PreviewBodyImage.svelte`, whose summary chip
  shows `dimensions · format · size`; in the expanded preview it zooms the
  original payload. The primary gestures are pointer-driven — a trackpad
  pinch (WebKit delivers this as the non-standard `gesturechange` event with
  a cumulative `event.scale`, since wry leaves WKWebView's native
  magnification off), `Ctrl`/`Cmd` + wheel (the cross-platform / Chromium
  pinch path), and double-click to toggle fit ↔ 2×. A keyboard chord
  (`CmdOrCtrl` + `=` / `+` in, `-` out, `0` refit) is the secondary,
  keyboard-first path — a *chord* rather than a bare key because the search
  box keeps focus across the palette, so a bare `0` / `-` would be an
  ordinary search character, whereas a modifier chord types nothing into the
  field and lets the `window` listener stay correct no matter where focus
  sits (Tauri ships with webview zoom hotkeys disabled, so the chord reaches
  the app instead of resizing the whole UI). Each gesture anchors on its own
  point: after the zoom the scroll offset is re-pinned so the pixel under the
  pointer (or the frame centre, for the keyboard chord) stays put, rather than
  growing the image off the top-left corner. Zoom sizes a scroll *stage* in
  CSS rather than applying a `transform`, so the frame's `overflow: auto`
  becomes real scroll-to-pan once the image is larger than the pane; the stage
  scales by the *continuous* (unrounded) zoom so its size matches the
  re-pin ratio exactly — a sub-percent step that left the stage put would
  otherwise drift the anchored point. The frame sets `user-select: none` so the
  double-click toggle never leaves an OS text/range selection behind
  (`dblclick`'s `preventDefault` can't undo a selection the preceding mousedown
  already made). A small percentage readout (a `role="status"` live region,
  rounded to a whole percent) stays visible the whole time the preview is
  expanded — including at 100 %, where it doubles as a hint that the image is
  zoomable.
  `fileList` bodies render through `PreviewBodyFileList.svelte` from the
  backend-supplied `FileEntry[]` (basename, home-folded parent, extension,
  kind) plus a hoisted `commonParentDisplay`: a single file becomes a
  basename heading over a `Location` row, while multiple files share the
  common-parent header with each row dimmed relative to it. The renderer no
  longer splits raw paths — the `nagori-core` `file_path` module does that
  server-side (basename / parent / longest-common-parent / `~` folding /
  extension), the same width-independent rules `lib/filePath.ts` keeps for
  the palette badge and colour dot.
  The footer keeps the resting identification aids visible — the *source*
  line, and *additional clipboard data* when present: the coarse, user-facing
  categories (Image / Text / Files) a clip kept *beyond* its primary kind,
  rather than the raw MIME list (result rows no longer carry that chip at all,
  as it was an internal-format dump with little bearing on selection). That
  row is informational, not a paste-format picker affordance — the ⇧⌘⏎ picker
  opens only for ≥2 pasteable formats. The header carries a resting privacy
  badge for `Secret` / `Blocked` entries, mirroring the row chip; its absence
  is deliberately not a "Public" claim. Neither chip shows the classifier's
  raw name: `lib/privacyOutcome` maps the sensitivity to what it means for
  the user — *Masked* (a secret: the preview masks it and deleting erases it
  at once), *Private* (masked preview, no image thumbnail), *Hidden* (blocked:
  the content is hidden and cannot be pasted) — with the sentence as the
  chip's tooltip and, in the preview, as a note under the header (Private
  entries get the note without a row chip, keeping the row for content). The remaining technical fields — id,
  sensitivity (the full value, every entry), size, and *rank* (the entry's
  `RankReason`s as localised labels, the same vocabulary as the row chip, so
  the full "why it matched / why it ranked here" set including the recency /
  frequency / pin boosts the row chip omits is recoverable) — fold into a
  collapsed **Details** disclosure so the resting pane leads with the body
  rather than diagnostics.
- `ActionInspector.svelte` — the actions for the selected entry, in two
  views of one non-modal surface inside the palette (never a separate
  window, so the palette's focus, paste target and session stay as they
  are). The **menu** opens on the `open-actions` binding as a 330px popover
  in the palette's lower right, free to cover the footer and the end of the
  search field so a dozen 34px rows fit without scrolling, while the list
  stays in sight (the menu repeats neither a title nor the target, which
  the selected row already shows): one column of rows, each with its own
  line glyph, focused on the first action that can run. ↑/↓, Home and End move between the runnable
  rows, Enter runs one, Escape or a press outside closes the menu, and
  closing hands the focus back to where it was when the menu opened (the
  footer button, the search field), so a following Enter cannot reach the
  palette's confirm. With a dozen actions at most there is no search
  field. Once an action has something to show — a run, a result, an
  error, a form — the **work view** covers the whole palette with a back
  button and the action's name: a transform result sits beside the
  original body (the preview's text, or the image for text recognition),
  while editing the entry's own body, a filled template and the naming
  form use the full width. The original is the preview's text, so when
  the preview had to cut the body down it is marked *Partly shown* (the
  action itself ran on the whole body). Escape in the work view cancels a running
  stream first, then returns to the menu, focused on the action it came
  from (a cancelled stream with nothing to show lands there too). Tab
  cycles within the open view, and a key that still reaches the palette
  from outside it (focus dropped to the body) is sent back to it rather
  than moving the selection or pasting; only Escape and the
  `open-actions` chord act from there. While either view is open the
  result list is a read-only reference surface — hover, row clicks, and
  the per-row pin button are inert, so a stray mouse move or click can't
  silently re-target (and cancel a running action or discard a finished
  result) or tear down the palette. It
  composes `CompactPreview.svelte` (the target's localized kind, source and
  time with a short snippet), `ActionPicker.svelte` (the rows, mixing the
  deterministic quick actions — Summarize first sentence, Format JSON,
  Extract tasks, Redact secrets — with the availability-gated,
  model-backed AI actions — *Summarize*, *Rewrite*, *Format as Markdown*,
  *Organize tasks*, *Explain code* — each AI row marked with a small `AI`
  badge). Only actions that apply are listed: one that does not fit the
  target's content kind is left out, so an image shows image actions and
  code shows code actions, and the AI actions are left out altogether when
  AI is turned off (or not set up) in Settings — read from the settings
  already loaded, so those rows never show as *checking* first and then
  vanish under the pointer when the availability probe answers. One that applies but cannot
  run for now — a masked body, AI still getting ready or unavailable on the
  system — is listed after the rest, disabled, with its reason under its
  label (said once under the list when every AI row shares it). It also uses
  `ActionRunPanel.svelte` (a single `idle / running / result / error` work
  area that grows to fill the view). Streaming AI partials and the final
  result land in that one area, so the output never jumps position on
  completion; the AI actions stream over the run's own IPC channel, and a
  fast deterministic run skips the running indicator (shown only once it
  outlives ~120 ms). While the availability probe is in flight the AI
  buttons read *checking* and keep their place, so the list does not
  reshuffle when it answers. An AI button that cannot run gives the
  backend's remediation hint when there is one, otherwise one derived from
  the per-action status (the on-device model still getting ready, an
  unsupported language, or generally unavailable). Either view is a focusable
  non-modal `role="dialog"` that stops keydowns from leaking into the
  palette's window handler while focused; pressing the `open-actions` chord
  again closes it outright (cancelling any run, unlike Escape's step back).
  Opening is not keyboard-only: the status bar's actions button (which
  toggles the menu) and the row context menu's *Actions…* item call the same
  open path. The result shows *Paste*, *Copy* and *Save as new entry*.
  *Paste* (`paste_text_from_palette`) and *Copy* (`copy_text_from_palette`)
  publish the text through the daemon's clipboard lease
  (`ClipboardLease::publish_text`) instead of `navigator.clipboard`: the
  write goes through the adapter, whose self-write tracking makes the
  capture loop skip it, so the result reaches the clipboard (and, for
  *Paste*, the source app via the palette's hide → restore-focus →
  auto-paste path) without becoming a history row. *Save as new entry*
  (`save_ai_result`) stays the one way to keep it. On Wayland, where the
  adapter does not track its own writes, the capture loop still records
  the copied result. The last result of the palette session is kept
  (`stores/actionResult`): after closing the menu or stepping to another row
  and back, the menu offers it as its first row, *Previous result*, which
  reopens it under that heading; the palette forgets it when it hides.
  Copy/save failures appear as separate inline `role="alert"` messages while
  the result and its buttons stay available for retry. Retrying clears that
  operation's error; going back to the menu, starting another action,
  changing target, or closing clears the feedback. Run and attempt tokens prevent late
  copy/save completions or success timers from changing a newer result's state.
  A settled result can be edited in place: *Edit* swaps the result for a
  textarea whose text the result buttons then use, so a translated name or a
  SQL value can be fixed before pasting without leaving the palette. Two
  picker items work on the entry itself rather than transforming it. *Edit
  text* loads the entry's full body (`get_editable_entry_text`, refused for
  masked and non-text entries, so the button is disabled with a reason for
  those) straight into the editor; *Paste* then pastes the edited copy once,
  and *Update item* (`update_entry_text`) replaces the stored body instead —
  the new body is classified and policy-checked like a new entry, and the
  entry keeps its id, pin, name, use count and source while its
  representations, search document, thumbnail and embedding are rebuilt or
  dropped (`SqliteStore::replace_content`; an embedding still being computed
  for the old body is not written back, since vector writes require the
  entry's current content hash), turning it into a plain text entry, and the
  preview on screen is re-read (`reloadPreview`).
  *Update item* is offered only for the entry's own body, never for a
  transform result. *Extract text* (shown where the
  `image_text_recognition` capability is available, enabled for readable
  image entries) reads the image on device (`recognize_image_text`) and
  lands the text in the same editable work area, so a line of a screenshot
  can be copied, pasted or saved as a new item; an image with no text says
  so. In the preview, an image's recognized lines that match the query are
  outlined on the inline picture (the expanded view letterboxes the image
  and skips them), and the recognized text is listed under it as
  selectable text that opens on its own when it holds the match; image
  result rows show the matched passage of that text next to the pixel
  dimensions. *Settings → AI → Search text in images* turns the background
  indexer on. The preview pane's header offers the same edit in one click
  (`PreviewPane.svelte`'s edit button, `ActionInspector`'s `startWith`):
  for a Public / Unknown text or code entry it opens the panel straight
  into *Edit text*, and for a named pin into *Fill in fields…* when its
  whole body (read on the click, not the possibly cut preview) has
  `{{fields}}`, else into the editor; the button's label follows the
  shown body. The menu never shows on the way; Escape
  closes the panel rather than stepping back to the menu, and the focus
  returns to the search field with the query and the selected row as they
  were. Masked entries, images, file lists and URLs get no button, nor do
  multi-selected rows; an entry the menu would refuse falls back to the
  menu with its reason. *Name…* (`EntryLabelForm.svelte`) opens a small form for
  the name and comma-separated aliases (`get_entry_label` /
  `set_entry_label`); saving pins the entry and refreshes the list, where
  `ResultItem.svelte` leads a named row with its name in bold. A named
  text pin also offers *Fill in fields…* (`TemplateFillForm.svelte`,
  `lib/templateFields.ts`): `{{name}}` placeholders in its body (one line,
  no braces inside, at most 64 characters, trimmed) are asked once each, in
  order of first appearance — at most 32 distinct fields, beyond which the
  pin is refused rather than opening an unwieldy form — and every occurrence is substituted in a single
  literal pass — values are never re-expanded, evaluated, or looked up from
  the environment or clipboard. Fields are read only by this explicit action,
  so a plain paste always uses the stored text and braces in ordinary code
  are never interpreted. An empty field blocks filling (a lone space or line
  break counts as a value, since values are inserted literally), and a result over
  the text-entry ceiling (`MAX_ENTRY_SIZE_BYTES`) is refused. The filled text opens in the editor as
  a one-off output: *Paste* / *Copy* go through the palette's own clipboard
  path (so the write is not captured back into the history, except on
  Wayland, whose adapter does not recognise its own writes yet), while
  *Update item* and *Save as new entry* are not offered and the text is not
  kept as the session's remembered result. The size limit is computed before
  the text is built and re-checked when an edited fill is pasted or copied,
  and starting any other action drops the filled text at once. The editor's
  own copy / cut of a filled text is routed through the same path as *Copy*,
  so it is size-checked and kept out of the history like the button; a cut
  removes the selection only after the copy succeeded. Closing the form hands
  focus to the filled text's editor (or, on cancel, to the menu's first
  action), so the next Enter stays inside the inspector instead of reaching
  the palette's paste. Cancelling, re-targeting, or closing the
  inspector drops the typed values.
  Clearing the whole history is not offered here — that destructive action
  lives on the tray menu and the palette's own `clear-history` chord, both
  behind the confirmation dialog described below.
- `EntryContextMenu.svelte` — a right-click context menu on a result row that
  surfaces the per-entry actions for mouse-driven use: *Paste*, *Copy*, *Paste
  as…*, *Pin* / *Unpin*, *Actions…* (opens `ActionInspector.svelte` on that
  row, re-anchored by id), and *Delete*. The *Paste as…* row appears only when the entry
  has ≥2 distinct pasteable formats (`offersPasteFormatChoice`, derived
  synchronously from the row's `representationSummary` so the menu opens without
  an IPC) and opens the same representation picker as the ⇧⌘⏎ chord; neither
  falls back to pasting another format. The target id(s) are captured when the menu opens (in an
  `entryContextMenu` store) and every item acts on them directly, never on the
  live selection, so a background `refreshCurrent` / `runQuery` landing between
  opening the menu and clicking an item can't redirect the action. Right-clicking
  a row that is part of the multi-selection acts on the whole selection (combined
  copy / bulk delete); otherwise it acts on that single row without disturbing the
  selection. It is a plain DOM popover, not a native menu: the palette hides on
  `window` blur (`App.svelte`), and a native popup would steal key focus and fire
  that blur, tearing the palette down the instant the menu opened. It clamps into
  the window, focuses itself and swallows its own keydowns (so Escape closes only
  the menu rather than leaking to the window handler that hides the palette — with
  a matching guard in `App.svelte` as belt-and-suspenders), and dismisses on
  outside click / Escape / blur through document-capture listeners (capture so an
  outside right-click can immediately re-open the menu on another row). While the
  action menu is open the list is a read-only reference surface, so a
  right-click there is suppressed entirely (mirrors the frozen hover / click).
  With auto-paste disabled, the output labels become *Copy and return* and
  *Copy as…*; both keep the same format-selection behavior and respect the setting.
  Each row leads with a glyph, *Delete* is drawn in the danger colour, a
  disabled row says why under its label, and the menu is capped to the window
  height and scrolls, so every row stays reachable in a short palette.
- `ClearHistoryConfirmDialog.svelte` — the confirmation in front of *Clear
  history*, the palette's one irreversible bulk action. Reached by the ⌘⌥⌫
  chord (the single-row ⌘⌫ delete plus a modifier) and by the tray item, which
  shows the palette and emits `nagori://clear_history_requested` rather than
  clearing on the click — one dialog for both surfaces, so they cannot drift on
  what the user is asked. It is always shown: there is no setting or
  "don't ask again" box to skip it (clearing on quit is a separate,
  explicit setting). The dialog guards against a
  mistyped chord, not against a compromised webview: the palette already holds
  `delete_entries`, which reaches the same rows. Focus starts on *Cancel*, so
  an Enter pressed right after the chord backs out; only the *Clear history*
  button clears, and a failed clear keeps the dialog open with the reason.
- `ConfirmDialog.svelte` — the frame shared by the in-app confirmations (clear
  history, open a previewed URL, store secrets in plaintext): icon, title,
  description, an optional tinted callout for the consequence, an error line
  and a *Cancel* / confirm pair, in a default or danger tone. It keeps keys
  and Tab focus inside the dialog (`lib/dialogFocus.ts`), so nothing reaches
  the palette's window shortcuts behind it, parks focus on the dialog while a
  request runs, and hands focus back on close. Each dialog keeps its own
  request and error handling; only the URL dialog lets Enter on the dialog
  confirm, matching the *Enter to open* hint that raised it. An
  auto-repeated Enter is never taken as a decision (the Enter that opened
  the URL dialog may still be held), and an Enter or Escape still held when
  a dialog closes is kept from repeating into the palette. Hiding the window
  cancels an open dialog unless its request is already running. When the window is too
  short for the body, the body scrolls above the always-visible buttons; the
  arrow, Page and Home / End keys scroll it from anywhere in the dialog, and
  it joins the Tab order only while it overflows.
- **Quick Look (macOS only).** Cmd+Y on a selected palette row invokes
  the `preview_entry` Tauri command, which is gated to the desktop
  process because the daemon does not host an AppKit event loop. The
  command rejects non-`Public` entries up front, then materialises the
  entry payload under `std::env::temp_dir()/nagori-preview/<entry_id>.<ext>`
  through `nagori_storage::ensure_private_directory` (restrictive perms)
  and spawns `/usr/bin/qlmanage -p` via the `PreviewController` adapter
  (`MacosPreviewController`). `qlmanage` was chosen over an in-process
  `QLPreviewPanel` to avoid the ObjC data-source protocol — the on-screen
  affordance is identical. Windows and Linux Wayland report
  `preview_quick_look = Unsupported` (Windows has no OS-provided
  overlay; Linux lacks a desktop-environment-agnostic equivalent), and
  the palette gates the keybinding on the capability snapshot so the
  shortcut becomes inert outside macOS. The `<entry_id>.<ext>` temp files
  are a plaintext cache, so they are scrubbed on every history-erasure
  surface rather than left to accumulate: the desktop `setup` hook wipes
  the whole `nagori-preview/` dir at launch (clearing a crashed session's
  leftovers), `delete_entry` / `delete_entries` remove the matching
  `<entry_id>.*` file, `clear_history` purges the whole dir, and the
  `clear_on_quit` exit path purges it again. A regenerate-on-demand cache
  means a pinned entry's temp file removed by `clear_history` is simply
  rebuilt on its next preview.
- Settings and permissions window placement (macOS) — both windows join
  the active Space when ordered front (`NSWindowCollectionBehavior`
  `MoveToActiveSpace` + `FullScreenAuxiliary`, never `CanJoinAllSpaces`),
  so opening one never switches the user to the Space it was last shown on
  and it can appear over a full-screen app. Before each show they are put on
  the display of the window they were opened from (the palette, which may
  have been dragged off the pointer's display, or the permissions window),
  or under the pointer from the tray and first launch; a frame lying wholly
  inside that display's work area is kept, anything else is centred and
  shrunk to fit (another display, an unplugged one, a resolution change).
  The permissions window is placed only when it is not already showing, so
  docking beside System Settings is left alone. Windows and Linux keep the
  OS placement.
- `SettingsView.svelte` — the Settings window: a sidebar of pages
  (*General* / *Appearance* / *Shortcuts*, then *Privacy* / *AI* / *CLI* /
  *Advanced*) that turns into a page menu below 680px, and the selected
  page built from the grouped-row parts in `components/settings/`
  (`SettingsSection`, `SettingsRow`, `SettingsToggle`). While auto-paste is
  on, the *General* auto-paste row says what it still needs: on macOS that
  the Accessibility grant is missing (or could not be checked), with an
  "Allow…" that opens the permissions window below and starts the grant;
  on Linux (Wayland) that the `wtype` helper is missing, with "Check
  again"; on Windows nothing. *Advanced*'s capability list offers the same
  "Allow…" on macOS and keeps the install hint as text elsewhere. Denylists are edited as
  multi-line textareas serialised back into `string[]`; capture kinds,
  paste format, recent ordering, total storage limit, and appearance
  are exposed as structured controls.
- `lib/permissions.ts` — derives the 5-value `PermissionUiState`
  (`NotRequested` / `PromptShownNotGranted` / `Granted` /
  `RevokedAfterGranted` / `Unavailable`) from the `PermissionStatus`
  snapshot, the `OnboardingSettings` sticky markers and the platform tag
  (only macOS ever leaves `Unavailable`), for the palette chip, the
  *General* auto-paste row and the palette's grant toast, plus a one-shot
  `refreshPermissionsOnce` that Settings runs on focus. It holds no poller:
  the permissions window's watch runs in Rust.
- Permissions window wording and steps. The window leads with what the
  permission is for (auto-paste into the app in use) and that copying works
  without it, and names System Settings' own list only inside the steps.
  The steps come as a checklist chosen by the snapshot's `grantFlow`
  (`nagori_platform::PasteGrantFlow`, decided in the platform layer, so the
  page never checks OS versions): before macOS 27.3 *open the Accessibility
  list → drag the icon in → turn the switch on*, with the drag banner and the
  "without dragging" route; from 27.3 *open System & App Protection
  Override → "+" → Choose App… → choose the apps to paste into*, without a
  drag source (the backend offers one only on the older flow) and without
  asking for the whole Mac. A step is ticked only from what needs no further
  permission: System Settings opened (the assist opened it and watches its
  window) and the grant read back: any grant ticks adding the app, but
  choosing the targets ticks only for the whole Mac. A grant per app
  (`limited`) may still have no app at *Always* — a newly added app starts at
  *Ask First*, and `AXIsProcessTrusted()` is already true then while no
  per-app answer is (measured on 27.3) — so that step is neither ticked nor
  left as the next to do: it becomes *Check each app you paste into*, saying
  the app cannot tell *Always* from *Ask First* and that the whole Mac is not
  needed, so a user whose apps are already at *Always* is not pushed further.
  The window, Settings' auto-paste row and *Advanced*'s capability list say
  "Allowed per app" (auto-paste in the apps set to *Always*, a copy in those
  at *Ask First*) with *Change apps…*. That link opens the pane through the
  same launch as the assisted grant (never once the window closed meanwhile);
  when the pane cannot open, the grant stays limited and the window shows the
  failure, a retry and the path to open it by hand. An unknown answer ticks
  nothing past opening. The
  palette chip, the grant toast, the failure hints, the tray item ("Set Up
  Auto-Paste…") and the update note use the same purpose-first wording.
- Permissions window (`routes/PermissionsRoute.svelte`, Rust in
  `src-tauri/src/permission_assist/`, native parts in
  `nagori-platform-macos::permission_assist`) — a small window, label
  `permissions`, created on first use, that grants Accessibility in one
  step. macOS only (`assists_with`: auto-paste must need a permission, not
  a helper tool); elsewhere every way in is a no-op and no check or watch
  runs. It opens from *General*'s and *Advanced*'s "Allow…" (assist starts
  at once), from the palette's chip (window only), from the tray's "Set Up Auto-Paste…" item — present only while auto-paste is on and the last
  definite check (the window's own, or any `get_permissions` read) found
  the grant missing — and, as a welcome, on first launch:
  `surface_first_launch_setup` waits for the persisted settings, and when
  auto-paste is on and neither `onboarding.completedAt` nor
  `onboarding.accessibilityFirstGrantedAt` is set, shows the welcome only
  after a check confirms the grant is missing. Closing the welcome stamps
  `completedAt`, so it shows once. `begin_permission_assist` checks without prompting
  (the runtime's `request_accessibility(false)`; a `probe_timed_out` answer counts as
  "could not tell", not "denied"), opens System Settings on the
  Accessibility list when the grant is missing, and starts two tasks: a
  2 s watch capped at 60 s, and a 300 ms docking loop that finds System
  Settings' main window from the window list (owner pid, layer and bounds
  only — no Screen Recording), keeps the permissions window beside it in the
  screen's visible frame (right, else left, top-aligned), floats it only
  while System Settings or Nagori is in front, and stops following once the
  user moves it or System Settings closes. A transparent `NSView` laid over
  the page's app icon starts a real drag of the `.app` bundle from
  `mouseDragged:` (dropping it on the Accessibility list adds and enables
  the app); the grant is judged by polling, never by the drop. All state
  lives in a Rust session (`SessionState`), and the page only renders the
  snapshots it receives on a `tauri::ipc::Channel` — the webview has no event
  permission — while every command it sends carries the session
  `generation`. Closing (buttons, Esc, the window's close button) ends the
  session: tasks cancelled, drag source removed, always-on-top cleared.

The `stores/settings.svelte.ts` store is the single source for
`captureEnabled()`, `accessibilityState()`, and
`accessibilityGranted()`; status bar and onboarding banner subscribe
to it.

**DTOs** (`apps/desktop/src-tauri/src/dto.rs`):

```ts
type SearchResultDto = {
  id: string;
  kind: "text" | "url" | "code" | "image" | "fileList" | "richText" | "unknown";
  preview: string;
  score: number;
  createdAt: string;
  sourceAppName?: string;
  pinned: boolean;
  sensitivity: "Unknown" | "Public" | "Private" | "Secret" | "Blocked";
  rankReasons: string[];
  // Basename-first projection for fileList rows so the palette leads with
  // filenames + a home-folded location instead of a shared absolute prefix.
  // Hydrated from the canonical paths only for Public/Unknown rows; absent for
  // other kinds and for sensitive file lists (those fall back to `preview`).
  fileSummary?: {
    total: number;
    representativeNames: string[];
    commonParentDisplay?: string;
    locationCount?: number;
  };
};

type EntryDto = {
  id: string; kind: string; text?: string;
  preview: string; createdAt: string; updatedAt: string;
  lastUsedAt?: string; useCount: number; pinned: boolean;
  sourceAppName?: string; sensitivity: string;
};
```

**Sanitized errors.** `CommandError { code, message, recoverable }` is
the only error shape the frontend sees. File system paths, raw OS
errors, and clipboard content never cross this boundary.

---

## 13. CLI

`nagori-cli` should stay **thin**: argument parsing, output formatting,
and a choice between IPC client and direct DB access. Capture, search,
and AI logic stay in `nagori-daemon` / `nagori-core`.

**Modes.**

- `--ipc <socket>` — talk to a running daemon.
- `--auto-ipc` — probe the default socket and fall back to direct DB
  access when the daemon is not running.
- `--db <path>` — repair / offline mode. Bypasses the daemon and
  cannot invalidate its in-memory search cache; documented as such.

**Output formats.**

- Plain text (default) for humans.
- `--json` — single document per command.
- `--jsonl` — one record per line for streaming and agent pipelines.
- CLI surface stays English-only on purpose (see
  [section 15](#15-internationalization)).

**Stable exit codes.** `0` success, `2` invalid input, `4` not found,
`5` policy denied, `6` permission denied, `7` unsupported, `8`
internal error; `daemon status` adds `3` degraded and `9` unhealthy. Agents and scripts can branch on these without parsing
text. See [`docs/cli.md`](./docs/cli.md) for the full command list.

**Doctor.** `nagori doctor` prints version, paths, daemon status,
permission states (Accessibility, Input Monitoring, Notifications,
AutoLaunch), and three background-health rows: `maintenance` for the
retention loop, `capture` for the steady-state capture loop, and
`startup` for the capture loop's pre-poll initialisation. The
canonical first step for support tickets.

**Startup health.** `NagoriRuntime::startup_health()` returns a
shared `StartupHealth` snapshot. The host loads persisted settings
once, up front — the daemon in `run_daemon`, the desktop in a single
settings-load coordinator (`state/startup.rs`) — and records either
`record_capture_ready()` on success or `record_capture_failed(reason)`
on the silent-abort path that used to leave the user staring at a
"Clipboard history is ready." notification while capture quietly never
started. On the desktop the coordinator broadcasts the outcome through a
startup gate: the capture loop, the CLI IPC host, and the settings
subscriber each wait on the gate rather than re-reading the store, so
they observe one consistent snapshot and all stay down together if the
load fails (a coordinator that dies before publishing resolves every
waiter to failed, fail-closed). The snapshot is sticky after the first
outcome, so transient re-inits cannot mask the original failure — both
`nagori doctor` and the desktop's gated startup notification read the
same signal.

**Capture health.** `NagoriRuntime::capture_health()` returns a shared
`CaptureHealth` snapshot covering the capture loop's *steady-state*
polling (where `StartupHealth` covers one-shot pre-poll init). It resolves
to one `CaptureState`, which `Health`, `doctor`, `daemon status`, and the
tray tooltip all show, worst first:

| State      | Source                                                       | `degraded` |
|------------|--------------------------------------------------------------|------------|
| `stalled`  | no tick for the planned sleep plus a minute, or never started | yes        |
| `failing`  | `CAPTURE_DEGRADED_THRESHOLD` `record_error` ticks in a row   | yes        |
| `held`     | `record_held`: a copy waits for an Accessibility answer      | yes        |
| `paused`   | `record_paused`: capture is switched off                     | no         |
| `starting` | no tick finished yet                                         | no         |
| `running`  | `record_success`, whatever the tick decided about a copy     | no         |

A held tick is neither a failure nor a success: it adds nothing to the
failure counter and slows nothing down, but leaves `last_success_at` alone.
The fail-closed rule itself is unchanged, and no body or source app goes into
the report. The hold ends with the next tick that decides the clipboard.
Intentional refusals go through `record_drop` with a `Policy` /
`OversizedDrop` category, apart from the failure counter, so a burst of
policy drops cannot mask a real adapter outage.

A loop that hangs or dies posts nothing, so `CaptureHealth::watch` runs next
to its supervisor and counts five-second samples since the last tick. Counting
samples instead of reading a clock is what keeps a machine that slept from
looking stalled on any OS. The loop announces each sleep before it starts, so
a long capture interval or a backoff is not a stall either.

The startup-ready notification body switches to "Nagori is running, but
clipboard capture is currently degraded." instead of falsely claiming
readiness when the state is degraded.

**Distribution.** The `nagori` binary is **not shipped as a separate
download** — it rides inside the desktop bundle as a Tauri
`bundle.externalBin` sidecar so there is a single artifact to install
and version. `scripts/build-cli-sidecar.mjs` (run from
`beforeBuildCommand`) compiles `nagori-cli` for the target triple and
copies it to `apps/desktop/src-tauri/binaries/nagori-<triple>`; Tauri
strips the triple and lands it at `Contents/MacOS/nagori` inside the
`.app`. Because `tauri-build`'s `build.rs` validates `externalBin`
existence on *every* `cargo` compile, the `externalBin` key lives in a
bundle-only `tauri.bundle.conf.json` that is merged via
`tauri build --config` (the `desktop-build` Makefile target and
`release.yaml`) rather than the base `tauri.conf.json` — plain `cargo
check` / CI jobs that never build the sidecar stay green.

Getting that bundled binary onto a user's PATH has two paths. The
Homebrew cask emits a `binary "#{appdir}/Nagori.app/Contents/MacOS/nagori"`
stanza (see `.github/workflows/brew-bump.yaml`) so a cask install links
it automatically. For direct `.dmg` installs — where Finder-launched
apps inherit only launchd's minimal PATH — the desktop exposes an
in-app installer (`commands::install_cli` /
`commands::cli_install_status`, surfaced in **Settings → CLI**) that
symlinks the sidecar into `~/.local/bin` without an admin prompt. The
status command probes the user's *login + interactive* shell PATH (via
`$SHELL -lic`) rather than the GUI process environment, so the UI can
tell the user when `~/.local/bin` still needs adding to PATH.

---

## 14. Quick actions and AI actions

Two distinct, type-separated families:

- **Quick actions** (`QuickActionId`: `FormatJson`, `ExtractTasks`,
  `RedactSecrets`, `SummarizeFirstSentence`) are deterministic on-device
  transforms run by `nagori-ai`'s `QuickActionRunner`. They never touch a
  language model and are always available, independent of the AI provider
  configuration. `NagoriRuntime::run_quick_action` shapes the input through the
  settings-aware redaction classifier and the per-action `max_bytes` cap before
  the runner sees it. Both action families operate on the entry's text
  representation, so content with none (an image) is refused with `InvalidInput`
  rather than run on an empty string — `shape_ai_input` and the quick-action path
  share the same `actionable_text` guard.
- **AI actions** (`AiActionId`: `Summarize`, `Translate`, `Rewrite`,
  `FormatMarkdown`, `ExtractTasks`, `ExplainCode`) are model-backed and resolved
  through the `AiActionEngine`. On macOS the text-generation actions
  (`Summarize`, `Rewrite`, `FormatMarkdown`, `ExtractTasks`, `ExplainCode`) run
  on Apple's `TextGenerator` and `Translate` on the Apple `Translator`; on other
  platforms no engine is wired, so every AI action reports a capability mismatch.
  The text-generation actions differ only by their system prompt; `ExtractTasks`
  prompts for a Markdown checklist (guided generation via Apple's `@Generable`
  needs the macro compiler plugin, which ships only with full Xcode, not the
  Command Line Tools the bridge builds against). Each prompt closes with an
  explicit output-language directive naming the UI-language setting
  (`AiRequestOptions::output_language`, filled by the daemon from
  `settings.locale`, with the `system` sentinel resolved to the OS language);
  an indirect "keep the original language" hint does not hold the on-device
  model, which then defaults to English even on non-English input, so every
  action names the target language instead. The trade-off is that input in a
  different language than the setting is translated rather than preserved —
  reliably keeping a foreign input's language would need per-input detection
  the bridge does not expose.

**Engine layering.** `nagori-ai` is provider-agnostic. `AiEngine` resolves an
action to a backend family via the static `(action, provider) → backend` table,
then dispatches to a `TextGenerator` / `Translator` / `Embedder` backend. The
Apple backends (`nagori-ai-apple::AppleFoundationBackend` for text generation,
`AppleTranslateBackend` for translation, `AppleEmbedderBackend` for embeddings)
are injected by `nagori-platform-native` on macOS; other platforms wire no
engine, so AI actions are refused there while quick actions keep working.

**Desktop gating.** Refusal is the backstop, not the user-facing story: the
desktop hides every AI surface where no engine is wired rather than offering
controls that can only fail. The wired-engine fact reaches the frontend as the
`ai_actions` capability (see §11), and `aiActionsSupported()` gates on it — the
Settings *AI* tab and the action menu's AI actions disappear on a backendless
host. Because the gate reads the capability, not a hardcoded platform, a host
that wires an engine later restores those surfaces automatically. Actions are
also gated by the focused entry's `ContentKind`: `ActionInspector` disables (with
a reason hint) every action on an image or file list, and on a bare URL all but
`RedactSecrets` — the one transform that is meaningful on a token-bearing URL.
This is a UX layer over the daemon's `actionable_text` refusal, not the safety
boundary. The auto-paste prerequisite is gated on the `auto_paste`
capability, not the platform: `RequiresPermission` (macOS) gets the
permissions window, `RequiresExternalTool` (Linux `wtype`) a hint on the
*General* auto-paste row, and anything else (Windows) no prompt at all.

**Translation.** `AppleTranslateBackend` wraps the `Translation` framework's
`TranslationSession`, detecting the source language with `NLLanguageRecognizer`
when the caller does not pass one and translating into the requested target
(`AiRequestOptions::target_language`). Translation is one-shot, so the engine
adapts the single `TranslationOutput` into a terminal `Done` event; a missing
language pack surfaces as an `AssetMissing` error carrying a download
remediation. `nagori ai translate <id> --to <lang> [--from <lang>]` drives it
from the CLI. The framework requires the app-bundle runtime context, so live
translation is exercised in the desktop app (Nightly), not the headless CLI.

**Semantic search.** A separate, opt-in toggle (`ai.semantic_index_enabled`,
distinct from the AI master switch) builds an on-device embedding index so
search can match by meaning. `AppleEmbedderBackend` wraps `NLContextualEmbedding`
via the Swift bridge, mean-pooling per-token vectors into one L2-normalised
document vector; it is pinned to one language/model (the user's preferred
language) so every stored vector shares a comparable embedding space. The
embedder's runtime metadata (`model_identifier` / `revision` / `dimension` /
`max_sequence_length`) is persisted alongside the vectors; a mismatch (model,
revision, or dimension change) clears the index and rebuilds it rather than
mixing incompatible spaces. Vectors live in `nagori-storage` as little-endian
float32 BLOBs ranked by `sqlite-vec`'s `vec_distance_cosine` (a Cargo feature so
the native extension stays optional). A background worker
(`nagori-daemon::semantic_index`) embeds freshly-captured clips and backfills
history in bounded batches, guarded by a battery check (AC-only by default), the
embedding concurrency permit, and rate-limit backoff; the settings UI exposes a
*Rebuild index* control plus live progress. The index is sensitivity-aware: the
`semantic_pending` query excludes `Secret` entries outright (so even a
`StoreFull` secret's raw body never reaches the embedding model), and the worker
runs every `Private` body through the settings-aware redactor
(`SensitivityClassifier::redact`) before embedding so private content is never
sent verbatim; `Public` / `Unknown` bodies embed as-is. The capture-time
verdict is only a floor, not the gate: before embedding, the worker re-assesses
every persisted text projection of each entry — the normalized search text,
the raw body, the rich-text markup, and the stored text-shaped
representations (normalization folds case, so a case-sensitive rule would
otherwise miss it; a rule can also match a markup / alternative payload that
never reached the plain projection) — against the *current* policy via
`SensitivityClassifier::assess_semantic_texts`, so a `regex_denylist` /
app-denylist rule added after capture still applies to rows frozen as
`Public`; a body that fails to parse back for re-checking is refused (fail
closed), and a settings change observed while a batch is in flight drops the
batch before its vectors persist. The entry-size ceiling is charged to the
same payloads `classify` sums at capture — the plain body, the markup, and
the inline-text representations — and not to what it merely scans (the joined
paths of a file-list representation) or to the normalized projection derived
from them, so an entry that fit under the limit at capture cannot
re-classify as `Oversized` here and be tombstoned out of the index. The
atomicity anchor is the
settings write itself: a save whose policy fingerprint differs erases the
vectors, tombstones, and metadata row *in the same transaction*
(`invalidate_semantic_index_on_policy_change`), and the indexer's guarded
upsert / exclusion writes re-check
the fingerprint against `semantic_index_meta` inside their own write
transactions — so a batch racing the save either commits before it (and the
save's erase covers it) or aborts, and no interleaving leaves old-policy
vectors or tombstones past the settings commit. The rebuild itself
(`semantic_rebuild_index_meta`) clears and re-records the metadata in one
transaction validated against the committed settings row, so a pass shaped
under the previous settings can never resurrect the old fingerprint after the
save erased it.
A re-assessment of `Secret` / `Blocked` refuses the entry: a tombstone in
`semantic_exclusions` (keyed by `content_hash`, like the vectors) drops any
leftover vector and keeps the row out of the pending backlog until its content
or the policy changes. Policy edits themselves are tracked by a fingerprint
(`AppSettings::semantic_policy_hash` over the denylists and OTP detection)
stored in `semantic_index_meta.policy_hash`: a mismatch is
a privacy migration, so the worker purges the stored vectors *before* the
enabled / availability / battery guards — even with the index toggled off or no
embedder on the host — and rebuilds under the new policy once indexing is
possible. Code-revision changes to the shaping are recorded in
`INDEX_VERSION` — bumping it (it was raised when the Secret/Private gate
landed) is treated the same way. At query time `SearchMode::Semantic`
embeds the query and ranks the stored vectors, pinning the ranking SQL to the
policy fingerprint it validated (re-checked inside the query's own snapshot,
so a policy edit racing the query yields no rows instead of forbidden
vectors); the embedder is macOS-only, so on
other platforms (or when the model is unavailable) semantic search reports
`Unsupported` and the text plans keep working.

**Effective policy.** `NagoriRuntime::start_ai_action` builds one
`EffectiveAiPolicy` up front by tightening the per-request `AiRequestOptions`
against the `AiSettings` (and the model's hard input cap): the timeout is
`min(settings, request)`, the input-token cap is the model cap lowered by any
override, the output-token cap is the request's value (no settings counterpart),
and streaming is `allow_streaming && request`. That single value then drives the
input-shaping guard, the deadline, the options stamped onto the request handed
to the backend, and the stream wrapper — so a "tightening only" override is
actually applied rather than documented and ignored, and no limit is re-derived
(and drifts) between those sites. Timeout, the input-token cap, and streaming
are enforced daemon-side before the backend runs; the output-token cap is
*forwarded* (output length is only knowable mid-generation), so a backend caps
on it where it supports a max-output control — the on-device Apple generator
does not yet, so that value is carried but not honoured there. The timeout is
*also* forwarded to the Apple bridge's per-call wedge watchdog: the text
generator and translator each derive their Swift-side backstop from the
request's remaining deadline (plus slack, clamped to the settings ceiling)
rather than a fixed cap, so a call the user's `request_timeout_ms` allows is no
longer silently cancelled by the bridge before the consumer deadline.

**Streaming + cancellation.** `NagoriRuntime::start_ai_action` gates on the
`ai.enabled` master toggle, the allow-list, and the selected provider; shapes
the input (redaction, byte cap, and the effective token budget — a ~3,500-token
model cap, tightened by any per-request `max_input_tokens` — that refuses
oversized input rather than letting the model silently truncate); acquires the
backend's concurrency permit (text generation is serialised to one, matching
Apple's single-request model); and registers the request in the
`AiRequestRegistry`, which owns the `CancellationToken`. An **absolute
deadline** is anchored at registration (`now + effective timeout`) and bounds
*every* phase — the permit wait, `engine.start`, and the streamed generation all
draw down the same budget — so a wedged predecessor holding the single
text-generation permit, or a stalled `engine.start`, can no longer keep a
request (and its permit) alive past the configured timeout; previously the
timeout armed only after start. When streaming is not allowed (the
`allow_streaming` UI toggle off, or the request opting out) the daemon suppresses
intermediate `Delta` / `Replace` snapshots server-side and surfaces only the
terminal result, so the toggle holds for every surface regardless of whether the
backend itself streams. The returned stream of `AiEvent`s
(`Delta` / `Replace` / `Done` / `Cancelled`, with errors as `Err(AiError)`
items) releases the permit and removes the registry entry — and cancels the run
— when dropped. That cleanup is poll-driven, so a dedicated **AI watchdog**
(`run_ai_request_watchdog`, supervised in both the daemon and the desktop)
sweeps the registry every minute and reaps any handle still alive past its
absolute deadline — the polling-independent backstop for a stream that is
returned but never polled or dropped. Reaping on each request's own deadline
(rather than a flat TTL riding on the 30-minute maintenance cadence) reclaims a
short request's permit promptly while leaving a long-but-legitimate one alone
for its full budget. The desktop drives the engine in-process and streams each
run's messages (coalesced deltas, then one terminal message) on a Tauri IPC
`Channel` the `start_ai_action` call itself carries. Unlike an app event —
which any webview listening without a target receives, even when sent to one
label — a channel answers only that invoke, so the generated text never reaches
the settings or permissions windows. The channel exists before the run starts,
so even the fastest terminal message cannot be missed; one that arrives before
the request id is held and replayed. The CLI's `nagori ai` streams in-process to stdout (`Ctrl-C` cancels).
The IPC `RunAiAction` envelope carries the same `AiRequestOptions` (so a CLI
`ai translate --from/--to` keeps its languages over the wire), drives the engine
to completion, and returns a single `AiOutput`; `RunQuickAction` runs the
one-shot quick path.

**Privacy contract.** Apple's on-device models run fully local
(`AiInputPolicy::allow_remote` is always `false`). The input-policy pipeline
(`require_redaction`, the secret/blocked sensitivity rules, the `max_bytes` cap)
runs before any backend sees the text, and the settings-aware
`SensitivityClassifier::redact` — **not** the bare `Redactor` — is the caller
surface for redaction (see [section 9](#9-sensitivity-and-redaction)).

**Output.** When the user clicks *Save as new entry* in
`ActionInspector.svelte`, the frontend invokes the separate `save_ai_result`
Tauri command which writes
the text via `runtime.add_text()` and returns the resulting `EntryDto`. The
persistence is intentionally a second user-driven step rather than a side effect
of the action. Copying or pasting a result does not store it either (see the
`ActionInspector.svelte` bullet in
[section 12](#12-tauri-boundary-and-frontend)).

---

## 15. Internationalization

Nagori ships globally but originated from a Japanese-speaking team, so
locale handling is part of the product contract.

**Surface map:**

| Surface | Localized? | Where strings live |
|---------|------------|--------------------|
| Tauri WebView UI | yes | `apps/desktop/src/app/lib/i18n/locales/<tag>.ts` |
| CLI help / output | no (English only) | `clap` attributes in `nagori-cli` |
| IPC error / audit | no (stable codes) | `IpcError.code`, `AuditEvent::event_kind` |
| Domain enums | no (stable variants) | `nagori-core` (`Sensitivity`, `RankReason`, …) |
| Tracing logs | no (English only) | `tracing` events |

The Rust core never holds user-facing translated copy. Classifiers and
rankers return enums or stable codes; the frontend (or any future
consumer) maps those to human-readable strings per locale.

**Frontend module.** `apps/desktop/src/app/lib/i18n/`

- `index.svelte.ts` — reactive locale store (`preference` + resolved
  `locale`), `messages()`, `setLocale`, `detectInitialLocale` /
  `detectSystemLocale`, locale negotiation.
- `locales/{en,ja,ko,zh-Hans,zh-Hant,de,fr,es}.ts` — English is the
  source of truth and defines the `Messages` interface; every other
  locale must satisfy it structurally.

Rules:

- No runtime fallback per key. A missing translation is a TypeScript
  compile error.
- Plural / count-aware strings are exposed as functions
  (`(count: number) => string`); per-locale files decide rendering.
  No ICU MessageFormat dependency.
- Date formatting goes through `Intl.DateTimeFormat` with a tag
  derived from the active locale (`en-US`, `ja-JP`, …).

**Persistence.** `AppSettings` carries a `Locale` enum
(`System` / `En` / `Ja` / `Ko` / `ZhHans` / `ZhHant` / `De` / `Fr` /
`Es`) serialized as a BCP-47-ish tag (`"system"` / `"en"` / `"ja"` /
`"ko"` / `"zh-Hans"` / `"zh-Hant"` / `"de"` / `"fr"` / `"es"`) and an
`Appearance` enum (`Light` / `Dark` / `System`). The casing of
`zh-Hans` / `zh-Hant` is preserved because the script subtag is the
canonical disambiguator for Simplified vs. Traditional Chinese.
`Locale::System` is the **default**: it is a persisted *preference*,
not a dictionary key — the frontend resolves it to a concrete locale
on every load by re-reading the OS / WebView language preferences, so
changing the OS language follows through without touching settings.
`Appearance::System` follows the OS theme; explicit light or dark sets
`<html data-theme>` directly. System mode paints from
`prefers-color-scheme` on first load, then pins the concrete OS theme
read via Tauri's `Window.theme()` and re-applies it on every
`onThemeChanged` event. The Tauri path is what makes a live OS light/dark
switch land on Windows, where WebView2 only samples
`prefers-color-scheme` when the webview is created — so the media query
alone went stale until the app was restarted.

**Negotiation.** Whenever the resolved locale is needed (`'system'`
preference or first paint with no settings yet), read
`navigator.languages`, strip region, lowercase, and pick the first
match in `SUPPORTED_LOCALES`. `zh-*` splits on the script subtag —
`zh-Hant` and the region-only Traditional tags (`zh-TW`, `zh-HK`,
`zh-MO`) route to Traditional; every other `zh-*` (including bare
`zh`) routes to Simplified. Unmatched preferences fall through to
`en`. `document.documentElement.lang` is updated whenever `setLocale`
is called so WebView accessibility / spellcheck behave correctly.

**Live propagation across webviews.** Settings runs in its own webview
with its own module stores, so a change made there reaches the palette
only through the `nagori://settings_changed` broadcast (the same
`AppSettings` watch-channel snapshot the tray / hotkey reconcile
consumes). On each broadcast `App.svelte` re-applies `appearance` and
`locale` straight from the payload — both live *outside* `settingsState`
(the theme is `<html data-theme>` / CSS state, the locale is the i18n
module's own `$state`) — and adopts the rest of the snapshot into
`settingsState` via `applySettingsSnapshot` (no extra `getSettings`
round-trip), so the `$derived` palette surfaces (row count, preview
pane, palette hotkeys, paste-format default) update live instead of
staying pinned to the launch-time values. `recentOrder` is applied
backend-side as a search runs, so the palette re-issues the current
query when it changes to re-sort the visible list. A generation counter
guards the adoption: a slow in-flight `refreshSettings` (kicked off at
palette mount or on window focus) discards its own stale settings
write-back rather than clobbering a fresher broadcast.

**Optimistic concurrency on settings writes.** The `settings` row carries
a monotonic `revision` token (migration `102`), bumped on every persisted
write. Single-field mutations (`set_capture_enabled`, onboarding markers)
go through `mutate_settings`, a read-modify-write under the runtime's
`settings_write_lock` that is inherently safe. The full-blob path the
settings window uses (`update_settings`) is the lost-update risk: it
edits a snapshot loaded earlier, so a concurrent tray pause/resume could
be silently reverted when the stale blob lands. `update_settings`
therefore carries the `revision` the window last observed as a
compare-and-swap base; `save_settings_checked` rejects the write with
`AppError::Conflict` (`settings_conflict`) when the stored revision has
moved. The settings window keeps that base fresh from the
`settings_changed` broadcast (which stamps the live revision), so a
conflict only occurs in the narrow window between dispatch and the
broadcast and is cleared transparently by the autosave retry. The
revision is tracked outside the autosave snapshot and pinned to `0` in
the dedup JSON so it never churns the idempotent-IPC guard.

**Adding a locale.**

1. Add `apps/desktop/src/app/lib/i18n/locales/<tag>.ts` typed
   `Messages`.
2. Add the tag to `SUPPORTED_LOCALES`, `MESSAGES`, and `DATE_TAGS` in
   `index.svelte.ts`; extend `negotiateOne` so OS-derived BCP-47
   variants route to it.
3. Add `Locale::<Tag>` in `nagori-core/src/settings.rs` and to
   `LocaleDto` (both `From` arms) in the Tauri DTO module.
4. Extend the `Messages.locales` type (in `en.ts`) and add the
   human-readable name under `locales.<tag>` in every existing
   dictionary so the picker can render it.
5. Add the new tag to `LocaleSetting` in
   `apps/desktop/src/app/lib/types.ts`.

CLI output, tracing events, and IPC / command error codes stay English
on purpose: agents and shell scripts are the primary consumers of
those surfaces, and English is the lowest-friction contract. Each
error code may carry a localized message on the frontend keyed off the
code.

---

## 16. Desktop shell integration

Wired in `apps/desktop/src-tauri/src/lib.rs`, all reacting to a single
`tokio::sync::watch` channel that broadcasts every `AppSettings`
change.

- **Tray (`tauri::tray::TrayIcon`)** — system tray icon (macOS menu
  bar, Windows notification area, Linux StatusNotifierItem /
  `libayatana-appindicator`) with *Show Palette*, *Capture Clipboard*
  (a `CheckMenuItem` whose checkmark tracks `capture_enabled`; the tray
  glyph also dims to a paused variant — the same icon with its alpha
  scaled down — while capture is off, so the state reads at a glance
  without opening the menu), *Settings…*,
  *Clear History* (shows the palette and emits
  `nagori://clear_history_requested` so the palette's confirmation dialog —
  the only one either surface has — always asks first), *Quit Nagori*. The settings entry emits the Tauri event
  `nagori://navigate` with payload `"settings"`; the frontend listens
  via `@tauri-apps/api/event` and switches its route. Visibility is
  gated by `AppSettings.show_in_menu_bar`; toggling the setting hides
  or re-shows the tray icon at runtime. The tray and the palette shortcut
  are the only ways back into the app (there is no Dock / taskbar
  presence), so while the palette shortcut is not bound — a pure Wayland
  session, an accelerator another app holds, a cleared binding — the tray
  stays visible regardless of the setting (`tray_should_be_visible`), and
  Settings locks the toggle with an explanation. Install failures on Linux
  sessions without `StatusNotifierItem` support are logged and the rest
  of the app stays usable through the in-window controls.
- **macOS activation policy** — when `tray::install` succeeds,
  `setup()` calls `app.set_activation_policy(ActivationPolicy::Accessory)`
  on macOS so no Dock icon ever appears and the app is hidden from
  Cmd+Tab, matching the per-window `skipTaskbar: true` intent. The
  Dock entry is controlled per-process by NSApp's activation policy
  (not per-window), so without `Accessory` it would flicker in and
  out every time the palette is shown / hidden. The flip is gated on
  tray install actually succeeding: a session that has neither tray
  nor Dock icon would leave the (hidden) main window reachable only
  through the palette hotkey, which is a poor recovery path if the
  hotkey itself failed to register. The fallback branch returns
  early before this call, leaving the default `Regular` policy in
  place so the error window stays reachable via the Dock and
  Cmd+Tab even though tray installation is skipped there.
- **Auto-launch (`tauri-plugin-autostart`)** — wires the platform-native
  launcher: a `LaunchAgent` plist under `~/Library/LaunchAgents` on
  macOS, an `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`
  registry entry on Windows, and a `~/.config/autostart/<bundle>.desktop`
  file on Linux. The settings subscriber keeps the launcher in sync
  with `AppSettings.auto_launch`; toggling the checkbox enables /
  disables the entry without a relaunch.
- **Secondary hotkeys** — `AppSettings.secondary_hotkeys`
  (`SecondaryHotkeyAction → accelerator`) is reconciled by the same
  watch channel. `RepasteLast` re-pastes the most recent entry. Only
  non-destructive actions are eligible: a global shortcut fires with no
  palette open and no confirmation in front of it, so *Clear history* is a
  palette chord (⌘⌥⌫) rather than a global one. A binding stored for it by an
  older build is dropped on load instead of failing the settings row.
  Conflicts surface via the same `nagori://hotkey_register_failed` event used
  by the primary hotkey.
- **Clear-on-quit** — when `AppSettings.clear_on_quit` is true,
  `perform_exit_cleanup` (run from `RunEvent::ExitRequested` — i.e. tray
  Quit, `Cmd`/`Ctrl+Q`, dock-menu Quit, or `nagori daemon stop` against the
  desktop-hosted endpoint) deletes non-pinned entries and purges the
  `nagori-preview/` plaintext temp cache before the tokio runtime tears
  down. Pinned entries are always preserved. The lifecycle itself lives in
  `nagori_daemon::clear_on_quit` and is shared with the standalone daemon
  and the CLI, so every host that owns the store gives the same guarantee:
  * **Quit** — `clear_history_on_quit` writes a
    `<db>.clear-on-quit.pending` marker (a sentinel file beside the DB's
    symlink-resolved path, so every alias of one store shares it) *before*
    the delete and removes it only once the purge completes. The desktop
    bounds the wait at 1 s so a wedged DB cannot freeze the quit path and
    exits right after; the daemon runs the purge after its workers drain on
    `daemon stop`, SIGTERM, or Ctrl-C and waits for it while still holding
    its instance lock, so an abandoned purge can never keep deleting after a
    new owner has started recording.
  * **Open** — `finish_pending_clear_on_quit` finishes the purge fail-closed
    whenever the marker survived (a timed-out / crashed / killed purge),
    before any history is served or captured and under the single-instance
    lock: the desktop runs it during `setup` before any window can show a
    row, `run_daemon` before any worker starts, and the CLI each time it
    opens the store directly (a read takes the lock just for the purge, and
    is refused while a running owner holds it, since that owner is the one
    finishing the purge). Whichever host opens the store next completes the
    purge, so the cleared history is never shown again and nothing recorded
    afterwards is swept by a late purge.
  The marker lives on the filesystem (not in the DB) so it survives even when
  the DB is the contended resource that timed the purge out.
  `WindowEvent::CloseRequested` is *not* a delete trigger: the same
  handler intercepts it on every OS, calls `prevent_close` and hides the
  main window so a `Cmd+W` / `Alt+F4` keystroke keeps the daemon (and the
  webview handle a later palette toggle relies on) alive.
- **Notifications (`tauri-plugin-notification`)** — one-shot "ready"
  alert after setup, plus a state-change toast when `capture_enabled`
  flips. Auto-paste failures emit `nagori://paste_failed`, which
  `emit_paste_failed` always routes to the palette (`"main"`) webview —
  toasts are palette-only, so the Settings window never subscribes. The
  payload carries a classified `reason`
  (`nagori_core::PasteFailureReason` → camelCase token:
  `accessibilityMissing` / `toolMissing` (+ `tool`) / `timeout` /
  `synthUnsupported` / `previousAppLost` / `clipboardChanged` /
  `targetNotAllowed` / `unknown`)
  alongside the curated `error` string. Platform adapters raise
  `AppError::Paste { reason, message }` so the classification survives the
  `AppError → CommandError` collapse (which otherwise genericises
  `Platform` detail); the desktop command layer adds `PreviousAppLost`
  for a focus-restore failure that lives above the adapter. App.svelte
  records every failure in the `pasteDiagnostics` store so the StatusBar
  can leave a persistent diagnostic chip that expands to show localized
  per-reason remediation (e.g. "install `wtype`") and a settings link. A
  separate × button dismisses it; the chip is also cleared on the next successful
  paste or an Accessibility grant. An `accessibilityMissing` reason folds into
  the dedicated accessibility chip rather than stacking a second one. The
  palette has usually hidden by the time a synthesis failure arrives (it
  hides before the keystroke), so when its window does not have focus the
  palette also raises an OS notification through `notify_paste_failure`,
  composed from the same localized per-reason hint. Notifications never take
  focus from the app the user is pasting into. The title separates the two
  outcomes: *Copied, but not pasted* (the clip landed, a manual paste works)
  versus *Nothing was pasted* (`clipboardChanged`: the clipboard holds
  something else now). The command caps the title and body length. The
  palette suppresses the *toast* only for an `accessibilityMissing`
  failure in the not-yet-granted states the StatusBar accessibility chip
  already explains (`NotRequested` / `PromptShownNotGranted`); every other
  reason — and a genuine failure after a passive revoke
  (`RevokedAfterGranted`, whose detection is itself silent) — still
  renders, so the toast stays tied to a real paste attempt. A brief ✓
  toast confirms a fresh grant on the NotGranted→Granted transition,
  seeded from the first *hydrated* state (gated on `settingsState.loaded`)
  so an already-granted cold start does not flash a spurious
  confirmation. No-op silently if notification permission is not granted.
- **Startup fallback window** — when `AppState::try_new()` fails in
  `setup()` (Linux session whose compositor lacks `wlr_data_control` /
  `ext_data_control`, denied data directory, corrupted SQLite file),
  the setup closure builds a small `WebviewWindow` labelled `fallback`
  whose contents are an inline `data:text/html;base64,...` document
  rendered by `fallback::build_fallback_html`. The page surfaces the
  annotated `AppError` (the same wording the CLI's
  `annotate_startup_error` / `annotate_linux_clipboard_error` emit on
  stderr) and links to `docs/platforms.md`. The error string is
  HTML-escaped before embedding so a crafted DB path cannot inject
  markup. `AppState` is intentionally left unmanaged in this branch,
  background tasks / tray / settings subscribers are skipped, and the
  fallback arm of `on_run_event` exits the process via
  `handle.exit(0)` when the user closes the window so the hidden main
  window cannot keep the app alive on macOS.
- **Permissions deep link** — the permissions window opens System
  Settings on the Accessibility list itself (`open(1)` with the
  `x-apple.systempreferences:` URL) instead of asking the OS for its TCC
  dialog. A launch that fails is shown in the window with the manual path
  and a retry rather than swallowed.
- **Updater (`tauri-plugin-updater`)** — registered on every OS so
  `app.updater()` is always wired. `release.yaml` builds bundles for
  macOS arm64, Windows x86_64 (NSIS), and Linux x86_64
  (`deb` + `AppImage`), and a dedicated `updater` job emits one
  consolidated signed `latest.json` covering every row in the matrix,
  so the availability probe runs on every supported OS. Intel macOS is
  not a release target, so the manifest carries no `darwin-x86_64`
  entry. The plugin resolves the host's key in `get_urls` *before* it
  compares versions, so an Intel install from v0.1.1 or earlier gets
  `TargetsNotFound` from `check()` rather than an arm64 bundle it
  cannot launch; `spawn_startup_update_probe` logs that and stays
  quiet, and only the manual check reports it as a failed check. Checking
  never installs anything: bundles the updater can swap in place
  (`.app` / `.dmg`, NSIS, `AppImage`) show an **Install and restart**
  button next to the "View release" link, and only that click runs the
  `commands::install_update` command. It re-runs `updater.check()` and
  refuses when the feed no longer offers the version the user
  confirmed, downloads the bundle (streaming progress to the settings
  webview on `nagori://update_progress`), lets the plugin verify its
  minisign signature, installs it on a blocking thread, and restarts
  through `AppHandle::request_restart`, so the normal
  `RunEvent::ExitRequested` cleanup (worker drain, IPC socket removal,
  `clear_on_quit`) runs first. The Windows NSIS path exits the process
  itself after launching the installer, so the same cleanup is wired
  through the updater's `on_before_exit` hook there; if the installer
  then fails to launch, the command restarts into the current version
  instead of leaving a process whose workers are already stopped. Tauri
  spawns the restarted instance before the old one exits, and the old
  one holds the single-instance lock until the kernel releases it, so
  every restart first writes a `nagori.restart-pending` marker beside the
  lock (`state::restart_handoff`). A launch that finds the lock held and
  a marker younger than a minute waits up to 10 s for it instead of
  showing the "already running" fallback. Only the launch that ends up
  with the lock (or gives up waiting) removes the marker, so a second
  launch racing the restart cannot consume it, and a held lock without
  one is refused at once as before. The bundle swap runs on a blocking
  thread the quit cleanup does not wait for, so a quit requested while
  it runs is prevented and carried out once the swap returns (exiting
  instead of restarting), and a swap is not started once the app is
  already quitting; otherwise a quit could cut an `AppImage` write short
  or, on Windows, exit before the installer launches. On Windows a
  successful swap never returns and the installer's relaunch flag is set
  before it starts, so a quit deferred there still ends with the
  installer starting the updated app. The
  macOS bundle
  is ad-hoc signed, so its designated requirement is the binary's
  cdhash: every update looks like a new app to TCC and the
  Accessibility grant may have to be given again, which the button's
  help text says up front. `deb` installs show "Download manually"
  instead of the button, since the GitHub artefact has to be
  re-installed by hand (no in-app `dpkg` prompt). The release page link
  goes through `commands::open_release_page`, which builds the GitHub
  URL from the version in Rust, because the webview ignores
  `target="_blank"` links. The Homebrew cask declares
  `auto_updates true` so `brew upgrade` does not fight an in-app
  update. The Rust side computes the medium gate
  in `commands::in_place_update_supported()` by delegating to
  `tauri::utils::platform::bundle_type()` — the same signal the
  plugin uses to pick a `latest.json` entry, so the UI advertisement
  and the underlying selection stay aligned — and exposes the result
  as `UpdateInfoDto.download_supported`. The plugin reads its
  endpoint and signing pubkey from `tauri.conf.json`
  (`plugins.updater`); the endpoint resolves
  `https://github.com/mhiro2/nagori/releases/latest/download/latest.json`
  via GitHub's "always points at the newest release asset" redirect,
  so no manifest needs to be edited per release. The bundle config sets
  `createUpdaterArtifacts: true` so the matching `.sig` sidecars land
  next to each bundle. The `bundle` matrix runs in parallel with
  `uploadUpdaterJson: false` on `tauri-action@v1.0.0`, because that
  action's `latest.json` step does an unlocked read-modify-write on a
  single shared release asset and parallel rows would race it; instead
  the downstream `updater` job assembles the manifest once from the
  uploaded signatures, and `publish` depends on `updater`. The `commands::check_for_updates` Tauri command
  wraps `updater.check()` and is surfaced as the "Check for updates
  now" button under Settings → Advanced.
  `AppSettings.auto_update_check`, when enabled, drives the one-shot
  startup probe in `spawn_startup_update_probe`, which surfaces
  availability via an OS notification (the same path used by
  capture/AI state changes). It is also the single network-affecting
  toggle the daemon honours: `nagori doctor` reports it under
  `auto_update_check` so operators can see at a glance whether any
  background network call is permitted. The manual "Check for updates
  now" button bypasses the toggle by design — it is an explicit user
  action.
  `AppSettings.update_channel` (currently fixed to `Stable`) is
  persisted so future Beta/Nightly channels can land without a
  settings migration. The signing keypair is generated once per
  release line via
  `pnpm --dir apps/desktop exec tauri signer generate`; the private
  half lives in the GitHub Actions secrets `TAURI_SIGNING_PRIVATE_KEY`
  / `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`, the public half is committed
  into `tauri.conf.json`. `release.yaml` fails fast when that pubkey
  is empty so an unverifiable bundle never ships. The macOS `.app` /
  `.dmg` are not codesigned (Gatekeeper warns on first launch) and the
  Windows NSIS bundle is not Authenticode-signed (SmartScreen warns on
  first launch), even though the Tauri-side `minisign` signature
  verifies on every platform.

---

## 17. Observability

Tracing is the single source of truth. The stable event vocabulary on
the hot paths (one event per outcome, carrying enum/static fields plus
`elapsed_ms` — never the typed or captured text):

```
capture:  entry_inserted · capture_skipped · entry_blocked ·
          secret_blocked · secret_redacted_dropped · capture_failed
search:   runtime_search          (mode · cache_hit · row_count)
paste:    paste_entry · paste_frontmost      (result_code)
actions:  quick_action · ai_action_started   (action slug · provider)
desktop:  command_error           (command · error code)
```

Failure diagnostics around these (worker drains, IPC accept errors,
permission probes, …) use ad-hoc `*_failed` event names; the list above
is the contract grep recipes can rely on.

**Never log full clipboard content by default.** Previews are
truncated; `Sensitivity::Secret | Blocked` payloads are referenced by
`entry_id` only. Tracing events are English-only; operator-facing logs
are intentionally not localized to keep grep recipes portable.

`audit_events` rows reuse the same machine-readable `event_kind`
tokens where the two overlap (`capture_skipped` / `entry_blocked` /
`secret_blocked` / `secret_redacted_dropped`; retention sweeps add
`retention_count` / `retention_age` / `retention_size`), so the desktop UI
and operators see one vocabulary. `capture_skipped` carries the reason as
its detail: `kind_disabled`, `oversized` (raw bytes over the per-kind
budget), `oversized_escaped` (fits storage, would not fit an IPC frame once
JSON-escaped), the owner-marker exclusions `concealed_marker` /
`transient_marker`, and `password_manager_extension` (a copy from an
excluded password-manager browser extension).

---

## 18. Testing

**Unit.** Domain conversions, deduplication, sensitivity classification,
search normalization, n-gram generation, ranking, retention policy,
redaction parity.

**Integration.** SQLite repositories, FTS5 + ngram search, capture
→ index pipeline, CLI against a test database, IPC request / response
round-trips, search-cache invalidation under concurrent
mutation/search, settings watcher fan-out.

**Platform.** macOS permission rows are unit-tested against injected
accessibility probe results. Tests that overwrite the system pasteboard
and the live Apple Intelligence tests are `#[ignore]` opt-in
(`cargo nextest run --run-ignored only`) and fail, rather than pass
silently, when their prerequisites are missing. The `scripts/e2e-{macos,linux,windows}` harnesses drive the CLI daemon
and real OS clipboards; they do not launch a Tauri shell or WebView.
Their auto-paste checks observe command completion and clipboard
contents, not text arriving in another application's focused field.

**Desktop.** Vitest runs components, stores, and helpers in jsdom with
mocked Tauri commands and events. Rust tests exercise DTOs, command
helpers, image response builders, startup workers, and the static
command ACL configuration. These are not full native UI E2E tests.

**Benchmarks.** Run by hand, never in CI, and on synthetic data only.
`cargo bench -p nagori-storage --bench storage_search` times searches over
one kind of content at a time and over a `mixed` history (Japanese and English
text, code, URLs, long logs, images, pins, masked rows). Target: p95 under
80 ms for the first 50 results at up to 100k entries on a developer machine.
`make bench-palette` (macOS) drives the real palette against an in-memory
backend in WKWebView, the engine the app renders with, and times typing, cursor
moves, previews and the refresh after a copy at several list lengths.

---

## 19. Security notes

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
  window exposure are tabulated in [`docs/command-surface.md`](docs/command-surface.md).
- **CLI** — `--include-sensitive` is required to print secret bodies;
  default `--json` output redacts them. Mutating commands have stable
  exit codes so agents fail loudly.

---

## 20. Product evolution

```text
clipboard history → per-app filters → embedding / semantic recall
   → editor & browser integrations → multi-device sync (opt-in)
```

The crate boundaries assume daemon separation, action-runner
plurality, and a stable IPC schema so this path can be walked
without rewriting the core.

Concrete near-term extensions: embedding index, local vector
database, per-project clipboard scopes, app-specific history filters,
editor integrations, browser extension, clipboard workflows, plugin
API, opt-in cloud sync, team vaults, mobile companion app.

---

## 21. Checklist for new work

- Does it keep **core logic target-agnostic** (no Tauri / SQLite / OS
  APIs in `nagori-core`)?
- Are surfaces **thin** (CLI / Tauri command / IPC handler all just
  call into `NagoriRuntime`)?
- Is it **deterministically testable** (fixtures, snapshot output,
  no real clipboard or network)?
- Are **public types** Nagori-owned, not leaked third-party internals
  (`rusqlite::Row`, `NSPasteboard`, etc.)?
- Does **business logic** land in `nagori-core` / `nagori-search` /
  `nagori-storage` rather than the desktop shell or CLI?
- Does it respect the **privacy contract** (no remote calls without
  opt-in, classifier runs first, secret bodies redacted by default)?
- Does it **invalidate the search cache** on every corpus mutation,
  before and after the storage write?
