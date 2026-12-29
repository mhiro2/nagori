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
Windows / Linux APIs outside platform adapters, no SQLite dependency in domain
code. This leads to four design rules:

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
| `nagori-core` | Domain model, sensitivity policy, repository traits, `SearchService`, settings, errors |
| `nagori-storage` | SQLite repositories, FTS5 / n-gram tables, migrations, and the embedding index |
| `nagori-search` | Text normalization, CJK n-gram tokenizer, default ranker |
| `nagori-platform` | Traits for clipboard, paste, hotkeys, permissions, and the frontmost window |
| `nagori-platform-{macos,windows,linux}` | One adapter per OS |
| `nagori-platform-native` | Picks the adapter at compile time and wires it into a `NagoriRuntime`, for the CLI and the desktop alike |
| `nagori-ai` | AI engine, backend traits, quick actions. No platform dependency |
| `nagori-ai-apple` | The Apple on-device backends, behind a Swift static library so that no other crate needs the Swift toolchain |
| `nagori-ipc` | The wire protocol and its transports |
| `nagori-daemon` | `NagoriRuntime`, capture loop, maintenance, background indexers, IPC server, search cache |
| `nagori-cli` | The `nagori` binary |
| `apps/desktop` | Tauri 2 shell and Svelte 5 frontend |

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
docs/                       # Principles, threat model, references
  architecture/             # One document per subsystem
```

---

## Runtime topology

`NagoriRuntime` is the shared façade: it holds the SQLite store, the
search-cache handle, the settings broadcast channel (`tokio::sync::watch`), and
the AI / clipboard / paste adapters built through `NagoriRuntimeBuilder`.
Long-running work (capture loop, maintenance jobs, settings subscribers, IPC
accept loop) is spawned by the **host** — the Tauri shell
(`apps/desktop/src-tauri/src/state/startup.rs`) or `run_daemon` in
`nagori-daemon::serve` — onto the host's tokio executor, with the runtime
handed in by reference. Surfaces attach to the same runtime instance:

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

**In-process (desktop).** The Tauri shell builds a runtime and calls it
directly. It also hosts the IPC endpoint, so `nagori` commands reach the
running app and show up in the palette at once. Capture and IPC start only
after the persisted settings loaded. Until then the settings in memory are the
defaults, so work that deletes data reads the saved ones first.

**Out-of-process (daemon + CLI).** `nagori daemon run` hosts the same runtime
behind the IPC endpoint without a UI.

Both hosts share these rules:

- One process owns a store. Each host takes the store lock before it opens the
  database, and a second one refuses to start; see [IPC
  server](./docs/architecture/ipc.md#single-instance--stale-socket-handling).
- Long-running workers (capture, maintenance, indexers, the AI watchdog) run
  under `supervise_worker`. One that panics or returns early is restarted after
  a backoff, so the process never keeps serving with a dead loop behind it.
- The two surfaces speak different DTOs on purpose: `IpcRequest` /
  `IpcResponse` over the socket, and camelCase DTOs between Tauri and the
  frontend. Both call the same `NagoriRuntime` methods.

---

## Domain model

Types live in `nagori-core` (`model/`, `settings.rs`, `policy.rs`,
`services/search.rs`).

| Type | What it is |
|------|------------|
| `ClipboardSnapshot`, `ClipboardRepresentation` | The raw read from an adapter |
| `ClipboardEntry` | The unit of history: content, metadata, search document, sensitivity, lifecycle |
| `ClipboardContent` | `Text` / `Url` / `Code` / `Image` / `FileList` / `RichText` / `Unknown` |
| `StoredClipboardRepresentation` | One stored payload with its role, MIME type and order |
| `SearchDocument` | Title, preview, normalized text and language: what the indexes see |
| `Sensitivity`, `SensitivityReason` | `Unknown` / `Public` / `Private` / `Secret` / `Blocked`, and the detector that decided |
| `EntryLabel` | A user-given name and aliases |
| `RecognizedText` | Text read from an image, line by line with its position |
| `SearchQuery`, `SearchFilters`, `SearchResult`, `RankReason` | Query and result DTOs |
| `AiAction`, `AiInputPolicy`, `AiOutput` | AI surface types |

**Payloads live in one place.** Every representation of an entry, the primary
included, is one row in `entry_representations`. `pending_representations`
carries them from the factory to storage and is always empty after a read.
Before the insert they are trimmed to a budget per kind; the primary is never
trimmed, since an oversized one was refused earlier.

**What makes two copies the same.** `representation_set_hash`, over all
representations, is the dedupe key, so the same text with different HTML is a
different entry. An entry that has nothing but a plain text body uses the hash
a copy of that text would have, so one text is one entry whether it was copied,
added or edited. Rich text, images and file lists never merge with plain text.
`content_hash` covers the primary body alone.

**Names.** `EntryLabel` is stored apart from the entry, so renaming does not
rewrite the index and editing does not lose the name. Naming an entry also pins
it: a name exists to find the entry later, so retention must not remove it.

Refer to the source for exact field shapes; this document does not duplicate
them.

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

- `nagori-core` must not depend on Tauri, SQLite, OS APIs, or AI provider SDKs.
- `nagori-storage` and `nagori-search` both depend on `nagori-core`, and may
  depend on each other for FTS integration. The direction is one-way: domain
  logic stays unaware of SQLite specifics.
- `nagori-platform` defines traits only. Platform-specific code lives in
  `nagori-platform-{macos,windows,linux}` and is selected through target gates
  in the host's `Cargo.toml`.
- `nagori-daemon` composes everything. The desktop shell **also** depends
  directly on `nagori-core`, `nagori-storage`, `nagori-search`,
  `nagori-platform`, `nagori-ipc`, and `nagori-ai` because the Tauri command
  layer wires its own DTOs and uses platform traits (e.g.
  `state.window.activate_app()`) outside the runtime façade. CLI depends on
  `nagori-ipc` for the wire protocol and on `nagori-daemon` only when running
  as a daemon host.
- `nagori-ai` depends only on `nagori-core` so backends stay swappable.

---

## Observability

Tracing is the single source of truth. The stable event vocabulary on the hot
paths (one event per outcome, carrying enum/static fields plus `elapsed_ms` —
never the typed or captured text):

```
capture:  entry_inserted · capture_skipped · entry_blocked ·
          secret_blocked · secret_redacted_dropped · capture_failed
search:   runtime_search          (mode · cache_hit · row_count)
paste:    paste_entry · paste_frontmost      (result_code)
actions:  quick_action · ai_action_started   (action slug)
desktop:  command_error           (command · error code)
```

Failure diagnostics around these (worker drains, IPC accept errors, permission
probes, …) use ad-hoc `*_failed` event names; the list above is the contract
grep recipes can rely on.

**Never log full clipboard content by default.** Previews are truncated;
`Sensitivity::Secret | Blocked` payloads are referenced by `entry_id` only.
Tracing events are English-only; operator-facing logs are intentionally not
localized to keep grep recipes portable.

`audit_events` rows reuse the same machine-readable `event_kind` tokens where
the two overlap (`capture_skipped` / `entry_blocked` / `secret_blocked` /
`secret_redacted_dropped`; retention sweeps add `retention_count` /
`retention_age` / `retention_size`), so the desktop UI and operators see one
vocabulary. `capture_skipped` carries the reason as its detail:
`kind_disabled`, `oversized` (raw bytes over the per-kind budget),
`oversized_escaped` (fits storage, would not fit an IPC frame once
JSON-escaped), the owner-marker exclusions `concealed_marker` /
`transient_marker`, and `password_manager_extension` (a copy from an excluded
password-manager browser extension).

---

## Testing

**Unit.** Domain conversions, deduplication, sensitivity classification, search
normalization, n-gram generation, ranking, retention policy, redaction parity.

**Integration.** SQLite repositories, FTS5 + ngram search, capture → index
pipeline, CLI against a test database, IPC request / response round-trips,
search-cache invalidation under concurrent mutation/search, settings watcher
fan-out.

**Platform.** macOS permission rows are unit-tested against injected
accessibility probe results. Tests that overwrite the system pasteboard and the
live Apple Intelligence tests are `#[ignore]` opt-in (`cargo nextest run
--run-ignored only`) and fail, rather than pass silently, when their
prerequisites are missing. The `scripts/e2e-{macos,linux,windows}` harnesses
drive the CLI daemon and real OS clipboards; they do not launch a Tauri shell
or WebView. Their auto-paste checks observe command completion and clipboard
contents, not text arriving in another application's focused field.

**Desktop.** Vitest runs components, stores, and helpers in jsdom with mocked
Tauri commands and events. Rust tests exercise DTOs, command helpers, image
response builders, startup workers, and the static command ACL configuration.
These are not full native UI E2E tests.

**Benchmarks.** Run by hand, never in CI, and on synthetic data only. `cargo
bench -p nagori-storage --bench storage_search` times searches over one kind of
content at a time and over a `mixed` history (Japanese and English text, code,
URLs, long logs, images, pins, masked rows). Target: p95 under 80 ms for the
first 50 results at up to 100k entries on a developer machine. `make
bench-palette` (macOS) drives the real palette against an in-memory backend in
WKWebView, the engine the app renders with, and times typing, cursor moves,
previews and the refresh after a copy at several list lengths.

---

## Checklist for new work

- Does it keep **core logic target-agnostic** (no Tauri / SQLite / OS APIs in
  `nagori-core`)?
- Are surfaces **thin** (CLI / Tauri command / IPC handler all just call into
  `NagoriRuntime`)?
- Is it **deterministically testable** (fixtures, snapshot output, no real
  clipboard or network)?
- Are **public types** Nagori-owned, not leaked third-party internals
  (`rusqlite::Row`, `NSPasteboard`, etc.)?
- Does **business logic** land in `nagori-core` / `nagori-search` /
  `nagori-storage` rather than the desktop shell or CLI?
- Does it respect the **privacy contract** (no remote calls without opt-in,
  classifier runs first, secret bodies redacted by default)?
- Does it keep the [product principles](./docs/product.md) and the [threat
  model](./docs/threat-model.md)?
- Does it **invalidate the search cache** on every corpus mutation, before and
  after the storage write?
