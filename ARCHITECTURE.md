# Architecture

How Nagori is structured: crate boundaries, runtime topology, and rules for
keeping the desktop palette, CLI, and capture daemon aligned. Each subsystem
has its own document:

| Document | Contents |
|----------|----------|
| [Capture pipeline](./docs/architecture/capture.md) | How a copy becomes a history entry, and every check that can drop it on the way. |
| [Storage](./docs/architecture/storage.md) | The SQLite schema, thumbnails and source icons, retention, and how deletes reach the disk. |
| [Search](./docs/architecture/search.md) | Query planning, indexes, ranking, paging and the search cache. |
| [Security](./docs/architecture/security.md) | Detection and redaction of secrets, and the defences behind the [threat model](./docs/threat-model.md). |
| [Platform adapters](./docs/architecture/platform.md) | The per-OS adapters, permissions, capabilities, and the copy-back and paste path. |
| [IPC server](./docs/architecture/ipc.md) | Who serves the endpoint, the locks and the token around it. The wire protocol is in [`docs/ipc.md`](./docs/ipc.md). |
| [Desktop app](./docs/architecture/desktop.md) | The Tauri command layer, the Svelte frontend, and the tray, hotkeys, updater and other shell integration. |
| [CLI and health reports](./docs/architecture/cli.md) | How the CLI reaches the store, the health snapshots behind `nagori doctor`, and how the binary ships. The command reference is in [`docs/cli.md`](./docs/cli.md). |
| [Quick actions and AI actions](./docs/architecture/ai.md) | The two action families, the engine layers and the semantic index. |
| [Internationalization](./docs/architecture/i18n.md) | What is translated, how a locale is chosen, and how settings changes reach every window. |

What the product is for and what it will not do are in
[`docs/product.md`](./docs/product.md); who it defends against is in
[`docs/threat-model.md`](./docs/threat-model.md).

---

## Goals and constraints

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

## Layers and crates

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

## Runtime topology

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
  fallback window; see [IPC boundary](./docs/architecture/ipc.md) for the lock semantics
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

## Domain model

Types live in `nagori-core` (`model.rs`, `settings.rs`, `policy.rs`,
`services/search.rs`).

**`ClipboardEntry`** — the unit of history. Wraps `ClipboardContent`,
`EntryMetadata`, `SearchDocument`, `Sensitivity`, and `EntryLifecycle`.

**`ClipboardContent`** — kind-tagged enum:
`Text` / `Url` / `Code` / `Image` / `FileList` / `RichText` / `Unknown`.

- `TextContent` / `UrlContent` / `CodeContent` carry plain strings plus
  derived metadata (counts, normalized URL, language hint). `CodeContent`'s
  `language_hint` is filled by `model::code_language::detect` at
  classification time (see [Capture pipeline](./docs/architecture/capture.md)); minified
  single-line JSON also tips `looks_like_code` so it lands as `Code` with a
  `json` hint rather than plain `Text`.
- `ImageContent` carries optional in-memory `pending_bytes` that flow
  from capture → factory → storage; after insertion the bytes live in
  `entry_representations.payload_blob` (the `role = 'primary'` row owned
  by the entry) and the field is always `None` post-deserialisation. Its
  `width`/`height` are populated by the capture-loop header probe (see
  [Capture pipeline](./docs/architecture/capture.md)), not the factory.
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

## Dependency rules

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

## Observability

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

## Testing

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

## Checklist for new work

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
- Does it keep the [product principles](./docs/product.md) and the
  [threat model](./docs/threat-model.md)?
- Does it **invalidate the search cache** on every corpus mutation,
  before and after the storage write?
