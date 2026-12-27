# Quick actions and AI actions

The two action families, the engine layers and the semantic index. What is sent
where, from the user's side, is in
[`docs/privacy.md`](../privacy.md#ai-actions-and-on-device-models-macos).

## Two families

- **Quick actions** (`QuickActionId`: `FormatJson`, `ExtractTasks`,
  `RedactSecrets`, `SummarizeFirstSentence`) are deterministic transforms. They
  use no model and are always available.
- **AI actions** (`AiActionId`: `Summarize`, `Translate`, `Rewrite`,
  `FormatMarkdown`, `ExtractTasks`, `ExplainCode`) are model-backed, opt-in,
  and macOS only.

Both work on the entry's text. An entry without any, such as an image, is
refused (`actionable_text`). Both have a size limit. Redaction goes through
`SensitivityClassifier::redact`; the bare `Redactor` does not know the user's
rules and is not the entry point. It runs before every AI action, and before
every quick action except `FormatJson` on a `Public` or `Unknown` entry, which
gets the text as it is because it only reformats it on the device. A quick
action other than `RedactSecrets` refuses a `Secret` entry.

A result is not stored. *Save as new entry* (`save_ai_result`) is a second,
explicit step.

## Engine

`nagori-ai` knows no vendor. `AiEngine` maps an action to a backend trait
(`TextGenerator` or `Translator`), and `nagori-platform-native` injects the
Apple backends on macOS. Other platforms have no engine, so AI actions are
refused there. The user chooses whether AI is on, not what runs it: every
backend that is wired works on the device, and an action whose backend is
missing fails instead of going anywhere else. Adding a remote backend would
need consent of its own, so it must not hide behind the existing switch.

The desktop hides AI controls where no engine is wired. It reads the
`ai_actions` capability (see [Capability
model](./platform.md#capability-model)) and not the platform, so a host that
gains an engine shows them without another change.

Notes on the Apple backends:

- Each prompt names the output language, taken from the UI language. With an
  indirect "keep the original language" the on-device model answers in English.
  The cost is that input in another language is translated.
- `ExtractTasks` asks for a Markdown list. Guided generation (`@Generable`)
  needs a compiler plugin that ships only with full Xcode.
- Translation needs the runtime context of an app bundle, so it is tested in
  the desktop app and not in the headless CLI.

## Limits, streaming and cancellation

`NagoriRuntime::start_ai_action` computes one `EffectiveAiPolicy` from the
settings, the request and the model's input cap. A request can only tighten it.
Everything after that reads this value, so no limit is worked out twice. The
output-token cap is passed on, but the Apple generator does not support one
yet.

- **One deadline** is set at registration and covers the wait for a permit, the
  start and the stream. A stuck predecessor cannot keep a request alive past
  its timeout. The Swift bridge derives its own backstop from what remains.
- **Text generation runs one at a time**, matching Apple's single-request
  model.
- **Oversized input is refused**, since the model would otherwise cut it
  silently.
- **Dropping the stream** cancels the run and releases the permit. A watchdog
  (`run_ai_request_watchdog`) covers a stream that is never polled or dropped.
- **Streaming off** is enforced in the daemon: only the final result leaves it.

The desktop receives a run on the IPC `Channel` of the call that started it. An
app event would reach every webview that listens, so generated text could end
up in the Settings window. The CLI streams in its own process, and
`RunAiAction` over IPC returns one final result.

## Semantic index

An opt-in index (`ai.semantic_index_enabled`, separate from the AI switch) for
search by meaning. `AppleEmbedderBackend` turns text into one normalized vector
with `NLContextualEmbedding`, tied to one language and model so that all
vectors are comparable. A background worker embeds new and old entries in small
batches, on AC power by default. `sqlite-vec` ranks them by cosine distance.

Without an embedder, `SearchMode::Semantic` returns `Unsupported` and text
search is unaffected. No client offers that mode in its search yet.

**What may be embedded.** `Secret` entries never are. `Private` ones are
redacted first. The verdict from capture time is only a floor: before
embedding, the worker checks every stored text form of the entry against the
*current* rules, including markup and alternatives that normalization or the
plain text would hide. An entry that is now `Secret` or `Blocked` is refused
and recorded in `semantic_exclusions`. A body that cannot be read back is
refused too.

**When the rules change.** The vectors carry a fingerprint of the rules
(`AppSettings::semantic_policy_hash`) and of the model. The transaction that
saves changed rules also erases the vectors. Every index write checks the
fingerprint again in its own transaction, and a query checks it in its own
snapshot, so no interleaving leaves or returns vectors made under old rules.
The erase happens even while the index is off. A change to the preparation code
is treated the same way by raising `INDEX_VERSION`.
