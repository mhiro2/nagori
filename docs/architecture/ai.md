# Quick actions and AI actions

The two action families, the engine layers and the semantic index.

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
`ai_actions` capability (see [Platform adapters](./platform.md)), and `aiActionsSupported()` gates on it — the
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
surface for redaction (see [Sensitivity and redaction](./security.md#sensitivity-and-redaction)).

**Output.** When the user clicks *Save as new entry* in
`ActionInspector.svelte`, the frontend invokes the separate `save_ai_result`
Tauri command which writes
the text via `runtime.add_text()` and returns the resulting `EntryDto`. The
persistence is intentionally a second user-driven step rather than a side effect
of the action. Copying or pasting a result does not store it either (see the
`ActionInspector.svelte` bullet in
[Tauri boundary and frontend](./desktop.md#tauri-boundary-and-frontend)).
