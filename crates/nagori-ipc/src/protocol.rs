use nagori_core::{
    AiActionId, AiAvailabilityReport, AiOutput, AiRequestOptions, AppSettings, ClipboardEntry,
    ContentKind, EntryId, MAX_DTO_LABEL_BYTES, MAX_DTO_LANGUAGE_BYTES, MAX_DTO_MIME_BYTES,
    MAX_DTO_REPRESENTATION_SUMMARIES, MAX_DTO_SOURCE_APP_NAME_BYTES, PREVIEW_MAX_CHARS,
    PasteFormat, QuickActionId, RankReason, RepresentationRole, RepresentationSummary,
    RetentionDays, SearchResult, Sensitivity, safe_preview_for_dto, truncate_on_char_boundary,
};
use nagori_platform::PlatformCapabilities;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

/// Wire-protocol version stamped onto every outgoing [`IpcEnvelope`].
///
/// Reserved ahead of the v0.1.0 wire freeze so the envelope can evolve
/// without an ambiguous "version 0" (the `#[serde(default)]` value a
/// pre-versioning client serialises). The server tolerates any value today —
/// it does not gate on it — but a future breaking change can branch on this
/// to distinguish a current client from a pre-version one (`0`) instead of
/// guessing from the payload shape. Bump only on a wire-incompatible change.
pub const IPC_PROTOCOL_VERSION: u32 = 1;

/// Wire-level envelope wrapping every IPC request with the per-launch auth token.
///
/// Every connection ships a single line of JSON whose shape is
/// `{"version": <u32>, "token": "<hex>", "request": <IpcRequest>}`. The daemon
/// validates `token` in constant time before dispatching `request`; clients
/// without the per-launch token cannot reach any handler — including `Health`
/// and `Shutdown`. Adding the wrapper at the protocol layer (vs the server
/// layer) keeps tests, traces, and any future transports honest.
#[derive(Clone, Serialize, Deserialize)]
pub struct IpcEnvelope {
    /// Wire-protocol version (see [`IPC_PROTOCOL_VERSION`]). `#[serde(default)]`
    /// so a pre-versioning client (which omits the field) deserialises as `0`
    /// rather than failing the parse — the field is additive and the server
    /// does not currently reject on it.
    #[serde(default)]
    pub version: u32,
    pub token: String,
    pub request: IpcRequest,
}

// Manual `Debug` so the wrapped auth token is redacted: the envelope is the one
// place the raw token travels as a plain `String`, and a derived `{:?}` (e.g.
// in a trace or a connection-handling panic) would print it verbatim.
impl std::fmt::Debug for IpcEnvelope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IpcEnvelope")
            .field("version", &self.version)
            .field("token", &"[redacted]")
            .field("request", &self.request)
            .finish()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum IpcRequest {
    Search(SearchRequest),
    GetEntry(GetEntryRequest),
    ListRecent(ListRecentRequest),
    ListPinned(ListPinnedRequest),
    CopyEntry(CopyEntryRequest),
    PasteEntry(PasteEntryRequest),
    AddEntry(AddEntryRequest),
    DeleteEntry(DeleteEntryRequest),
    PinEntry(PinEntryRequest),
    /// Run a deterministic on-device quick action (one-shot).
    RunQuickAction(RunQuickActionRequest),
    /// Run a model-backed AI action, driven to completion server-side and
    /// returned as a single [`AiOutputDto`]. Streaming AI runs in-process in the
    /// desktop and CLI rather than over this one-shot envelope.
    RunAiAction(RunAiActionRequest),
    GetSettings,
    UpdateSettings(UpdateSettingsRequest),
    Clear(ClearRequest),
    Doctor,
    Health,
    /// Static report of what the host adapter can do (clipboard /
    /// paste / hotkey / etc.). Read-only and cheap to answer; the
    /// daemon's dispatcher treats it as a control request, so CLI
    /// callers can probe it even when `cli_ipc_enabled` is false.
    Capabilities,
    Shutdown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum IpcResponse {
    Search(SearchResponse),
    Entry(EntryDto),
    Entries(Vec<EntryDto>),
    Settings(SettingsResponse),
    AiOutput(AiOutputDto),
    Cleared(ClearResponse),
    Doctor(DoctorReport),
    Capabilities(Box<PlatformCapabilities>),
    Ack,
    Error(IpcError),
    Health(HealthResponse),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchRequest {
    pub query: String,
    /// Requested result count. The daemon clamps this to its internal read
    /// ceiling (200) before any allocation or query work, so an absurd wire
    /// value (`usize::MAX`) cannot drive an unbounded fetch — see
    /// `MAX_RESULT_LIMIT` in `nagori-core`'s search service.
    pub limit: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResponse {
    pub results: Vec<SearchResultDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GetEntryRequest {
    pub id: EntryId,
    pub include_sensitive: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListRecentRequest {
    /// Requested row count. Clamped storage-side to `MAX_READ_LIMIT` (200)
    /// before the SQL `LIMIT` binds, so a wire value of `usize::MAX` cannot
    /// trigger an unbounded scan or `Vec` allocation in the daemon.
    pub limit: usize,
    #[serde(default)]
    pub include_sensitive: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ListPinnedRequest {
    /// Whether to include the raw text body for `Private`/`Secret` entries.
    /// Defaults to `false` so a client that omits the field still gets the
    /// safe "preview only" behaviour — matching the default `ListRecent`
    /// treatment of sensitive payloads.
    #[serde(default)]
    pub include_sensitive: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CopyEntryRequest {
    pub id: EntryId,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PasteEntryRequest {
    pub id: EntryId,
    #[serde(default)]
    pub format: Option<PasteFormat>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AddEntryRequest {
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeleteEntryRequest {
    pub id: EntryId,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PinEntryRequest {
    pub id: EntryId,
    pub pinned: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunQuickActionRequest {
    pub id: EntryId,
    pub action: QuickActionId,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunAiActionRequest {
    pub id: EntryId,
    pub action: AiActionId,
    /// Per-request overrides (translate's source/target language, tightening
    /// caps, …). Without this the daemon ran every wire request with
    /// `AiRequestOptions::default()`, so `nagori ai translate --from/--to` lost
    /// its languages on the wire and the daemon failed for want of a target.
    /// `#[serde(default)]` keeps the field optional for older clients.
    #[serde(default)]
    pub options: AiRequestOptions,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettingsResponse {
    /// The current persisted settings blob.
    pub value: AppSettings,
    /// The settings row's optimistic-concurrency token. Echo it back through
    /// [`UpdateSettingsRequest::expected_revision`] for a compare-and-swap
    /// write that a concurrent single-field change can't be silently reverted.
    pub revision: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateSettingsRequest {
    pub value: serde_json::Value,
    /// Optional optimistic-concurrency token. When set, the daemon persists
    /// only if the stored settings revision still equals it, returning
    /// `Conflict` otherwise — so a client whose loaded snapshot was
    /// invalidated by a concurrent single-field change (e.g. a tray
    /// capture-enabled toggle) cannot silently revert it with a stale
    /// full-blob write. Omitted (`None`) keeps the unconditional
    /// last-writer-wins save for simple clients that don't track revisions.
    /// `#[serde(default)]` keeps the field optional for older clients.
    #[serde(default)]
    pub expected_revision: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ClearRequest {
    /// Wipe every unpinned entry.
    All,
    /// Wipe unpinned entries older than `days` days.
    ///
    /// [`RetentionDays`] rejects `0` and anything past
    /// `MAX_RETENTION_DAYS` while decoding, so the handler cannot be handed
    /// a window that means "everything" without the caller asking for
    /// [`ClearRequest::All`], nor one whose cutoff would overflow the
    /// timestamp type.
    OlderThanDays { days: RetentionDays },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClearResponse {
    pub deleted: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoctorReport {
    pub version: String,
    pub db_path: String,
    pub socket_path: String,
    pub capture_enabled: bool,
    pub auto_paste_enabled: bool,
    pub ai_enabled: bool,
    /// Surfaces the only background network-touching setting the daemon
    /// honours today. Doctor prints it so operators can see at a glance
    /// what (if anything) is allowed to reach the network. `false` means
    /// neither the startup probe nor doctor's `latest_version` lookup
    /// run; the manual "Check for updates now" button still works.
    #[serde(default = "default_auto_update_check_report")]
    pub auto_update_check: bool,
    pub ai_provider: String,
    /// Point-in-time AI availability snapshot (provider, overall status, and
    /// per-action availability). `None` when the daemon could not produce one
    /// — e.g. a legacy daemon that predates the field, or a probe failure.
    #[serde(default)]
    pub ai_availability: Option<AiAvailabilityReport>,
    pub permissions: Vec<DoctorPermission>,
    /// Health snapshot of the background maintenance loop. Surfaced here
    /// so `nagori doctor` flags retention pauses without the operator
    /// having to grep tracing logs.
    #[serde(default)]
    pub maintenance: MaintenanceHealthReport,
    /// Steady-state health snapshot of the capture loop. Where `startup`
    /// covers the one-shot pre-poll init, this row captures per-tick
    /// outcomes once the loop is polling: degraded counter, last
    /// success / non-success timestamps, and the category of the most
    /// recent non-success outcome. Surfaced here so a silently filtering
    /// loop is visible in `nagori doctor` without grepping logs.
    #[serde(default)]
    pub capture: CaptureHealthReport,
    /// Health snapshot of the IPC server's per-connection handlers.
    /// Mirrors the field on `HealthResponse` so operators running
    /// `nagori doctor` get the same panic visibility as automated
    /// `nagori health` probes.
    #[serde(default)]
    pub ipc: IpcHealthReport,
    /// Outcome of desktop startup's settings-load gate. Covers both the
    /// capture loop's pre-poll initialisation and the settings subscriber's
    /// initial `get_settings()` — either one aborting on a failed load
    /// degrades the gated "ready" notification. `ready` stays `false`
    /// until the runtime hosting these tasks posts its outcome, and is
    /// first-outcome-wins so a subscriber-only failure sticks even if
    /// the capture task later loads settings on its own retry. The
    /// desktop's `setup()` fires the "ready" notification only after
    /// this flips to `ready=true`, so `nagori doctor` and the
    /// notification share one source of truth instead of drifting.
    #[serde(default)]
    pub startup: StartupHealthReport,
    /// Active update channel (e.g. `"stable"`).
    #[serde(default)]
    pub update_channel: String,
    /// Latest released version discovered by the daemon, if a probe
    /// against the GitHub Releases API succeeded. `None` when the probe
    /// is disabled (offline mode), times out, or fails — `nagori doctor`
    /// surfaces that as "(unknown)".
    #[serde(default)]
    pub latest_version: Option<String>,
    /// Aggregate byte count currently held in the `entry_thumbnails`
    /// derived cache. Surfaced here so operators can verify the LRU
    /// budget is being respected without dropping to SQL. `None` when
    /// the daemon could not read the stat (e.g. legacy schema).
    #[serde(default)]
    pub thumbnail_total_bytes: Option<u64>,
    /// Configured upper bound for `thumbnail_total_bytes`. `None` means
    /// the operator disabled the LRU sweep; positive values are the
    /// active budget in bytes.
    #[serde(default)]
    pub thumbnail_budget_bytes: Option<u64>,
    /// Set when the data directory appears to live inside a cloud-sync
    /// folder (iCloud Drive, Dropbox, `OneDrive`, …), which would copy the
    /// plaintext clipboard history off-device. A human-readable summary
    /// (`"Dropbox (/Users/x/Dropbox)"`); `None` when the directory is not
    /// under a recognised sync root. Best-effort lexical detection — see
    /// `nagori_core::storage_location`.
    #[serde(default)]
    pub data_dir_sync_warning: Option<String>,
}

const fn default_auto_update_check_report() -> bool {
    // A legacy daemon reply that predates this field still drove the
    // updater probe by default — match that here so the absence in JSON
    // doesn't surface as "network disabled" in `nagori doctor`.
    true
}

/// Categorisation of the most recent non-success outcome observed by the
/// capture loop.
///
/// The values cover the failure surfaces that drive silent data loss
/// differently — adapter / settings-load / storage errors mean the loop
/// lost a clip even though it tried to land one, while policy /
/// oversized drops mean the loop saw the clip but refused it. The UI
/// uses the category to render a tailored hint (re-grant Accessibility,
/// loosen `regex_denylist`, check disk
/// space, …) instead of a generic "degraded".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureEventCategory {
    /// Settings could not be loaded / a runtime `SensitivityClassifier`
    /// rebuild failed (e.g. uncompilable `regex_denylist`). Treated as
    /// an error: the loop will keep retrying but every clip is silently
    /// failing classification.
    SettingsLoad,
    /// Reader / window adapter call returned an error (pasteboard read,
    /// AX query, snapshot capture). The loop cannot tell whether
    /// anything is on the clipboard, so this is the worst-case silent
    /// data loss.
    Adapter,
    /// Storage layer (`SqliteStore::insert` / blocking task) returned an
    /// error. The loop saw the clip and classified it successfully but
    /// could not persist it — disk full, DB locked, schema migration
    /// blocker. Surfaced separately from `Adapter` so the UI can point
    /// at storage diagnostics rather than re-granting clipboard
    /// permissions.
    Storage,
    /// Capture policy refused the clip — `Blocked` sensitivity, secret
    /// handling = `block`, or a `kind_disabled` filter. Not an error;
    /// the loop did its job. Surfaced so the UI can explain "we saw
    /// the clip but it matched your denylist".
    Policy,
    /// Payload exceeded the fixed entry-size ceiling (either at pre-read or
    /// after the body landed). Not an error; the loop deliberately
    /// dropped the clip. Surfaced so the UI can say why a clip the user
    /// expected did not land.
    OversizedDrop,
}

/// What the capture loop is doing right now.
///
/// Intentional exclusions — a password field, the user's denylist, a
/// clipboard owner's "do not record" marker — leave the loop `Running`: it
/// saw the copy and decided it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureState {
    /// Nobody reported one: the report was built without a running instance.
    #[default]
    Unknown,
    /// The loop has not finished its first tick yet.
    Starting,
    /// Watching the clipboard, whether or not anything was copied lately.
    Running,
    /// The user switched capture off.
    Paused,
    /// A copy waits because the focused field could not be checked for a
    /// password. It is recorded once a check succeeds, unless another copy
    /// replaces it first.
    Held,
    /// Several ticks in a row failed; see `last_error`.
    Failing,
    /// The loop stopped, or finished no tick for far longer than it should.
    Stalled,
}

impl CaptureState {
    /// The token used on the wire and in CLI output.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Paused => "paused",
            Self::Held => "held",
            Self::Failing => "failing",
            Self::Stalled => "stalled",
        }
    }

    /// Whether copies the user expects in the history are not arriving.
    #[must_use]
    pub const fn is_degraded(self) -> bool {
        matches!(self, Self::Held | Self::Failing | Self::Stalled)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureHealthReport {
    /// What the loop is doing right now.
    #[serde(default)]
    pub state: CaptureState,
    /// Wall-clock time the most recent tick finished, whatever its outcome.
    /// `None` until the first one does.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub last_tick_at: Option<OffsetDateTime>,
    /// Since when a copy has been waiting; set while `state` is `held`.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub held_since: Option<OffsetDateTime>,
    /// Wall-clock time of the most recent tick that decided everything it
    /// saw: neither an error nor a held copy. `None` until the first one
    /// lands.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub last_success_at: Option<OffsetDateTime>,
    /// Consecutive error-class outcomes (`Adapter` / `SettingsLoad` /
    /// `Storage`). Reset on the next success. Drops (`Policy` /
    /// `OversizedDrop`) do not contribute because they're intentional.
    pub consecutive_failures: u32,
    /// [`CaptureState::is_degraded`] for `state`.
    pub degraded: bool,
    /// Most recent error-class message, if any. Cleared on the next
    /// success so the UI can stop showing a stale error after a flake
    /// recovers.
    pub last_error: Option<String>,
    /// Category of the most recent non-success outcome (error *or*
    /// drop). Stable across the degraded window so the UI keeps showing
    /// a consistent "why" until a non-success outcome of a different
    /// kind lands.
    pub last_event_category: Option<CaptureEventCategory>,
    /// Wall-clock time of the most recent non-success outcome.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub last_event_at: Option<OffsetDateTime>,
}

/// Wire-format snapshot of IPC server-side handler outcomes.
///
/// The IPC dispatcher runs per-connection handlers on a `JoinSet`; without
/// an explicit observer, the `join_next()` reap drops the `Result`, so a
/// panicking handler would otherwise be invisible to operators. This
/// report exposes the cumulative panic count (and most-recent panic
/// message) so a degraded IPC surface is visible in `nagori health` and
/// `nagori doctor` without grepping logs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IpcHealthReport {
    /// Cumulative count of IPC handler tasks observed to panic since the
    /// daemon started. Saturating add so a permanent panic loop plateaus
    /// at `u64::MAX` instead of wrapping back to zero.
    pub handler_panic_count: u64,
    /// Most recent panic message (Display of `tokio::task::JoinError`),
    /// already routed through the daemon's hex-token redactor so
    /// auth-token-shaped substrings never surface here. Sticky after
    /// the first panic so transient log pressure cannot erase it — a
    /// follow-up panic overwrites with the latest message.
    pub last_panic_message: Option<String>,
    /// Number of IPC handler panics observed inside the most recent
    /// 5-minute window. Lets dashboards distinguish "panic loop still
    /// firing" from "one fluke an hour ago" — the cumulative
    /// `handler_panic_count` alone collapses both into a single number.
    #[serde(default)]
    pub panics_last_5m: u32,
    /// Active ceiling on concurrent IPC handlers (the semaphore size
    /// the daemon was started with). `0` indicates a legacy daemon
    /// that did not populate this field, or that the local accept loop
    /// has not yet stamped its config — readers should render that as
    /// "(unknown)" rather than treating it as a real limit.
    #[serde(default)]
    pub max_concurrent_connections: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MaintenanceHealthReport {
    /// Consecutive failed runs of the maintenance loop. Resets to zero
    /// on the next successful run.
    pub consecutive_failures: u32,
    /// `true` once `consecutive_failures` crosses the daemon's degraded
    /// threshold; cleared on the next successful run.
    pub degraded: bool,
    /// Most recent failure message, if any. Kept stable across the
    /// degraded window so doctor / health output is reproducible.
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StartupHealthReport {
    /// `true` once the desktop's startup gate posts a successful
    /// outcome (today: the capture loop loaded settings and entered
    /// polling). `false` while initialisation is still pending and
    /// after a recorded failure — callers should treat `!ready &&
    /// last_error.is_none()` as "still initialising".
    pub ready: bool,
    /// Most recent startup-init failure message, if any. Sticky after
    /// the first outcome so transient retries can't mask the original
    /// abort reason (see `StartupHealth::record_capture_failed`). A
    /// subscriber-side failure can land here even if the capture task
    /// itself never aborted, because either failure means the desktop
    /// isn't fully running.
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoctorPermission {
    pub kind: String,
    pub state: String,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IpcError {
    pub code: String,
    pub message: String,
    pub recoverable: bool,
}

/// Overall verdict over a [`HealthResponse`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HealthStatus {
    Ok,
    /// Something needs attention but the instance is still at work.
    Degraded,
    /// The capture loop is not working at all.
    Unhealthy,
}

impl HealthStatus {
    /// The token used in CLI output.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Degraded => "degraded",
            Self::Unhealthy => "unhealthy",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HealthResponse {
    /// Neither the maintenance nor the capture loop is degraded.
    pub ok: bool,
    pub version: String,
    /// Canonical path of the database this instance holds, or empty when
    /// the host did not report one (or the path is not valid Unicode and
    /// could not be carried losslessly). The CLI compares it against the store
    /// it means to write before routing a write here: every instance
    /// shares the default endpoint, so reaching it alone does not prove it
    /// holds the `NAGORI_DB_PATH` store the command targets.
    #[serde(default)]
    pub db_path: String,
    /// Health snapshot of the background maintenance loop. Cheap to
    /// serialise even when nothing is wrong (default-zero), and gives
    /// callers (`nagori doctor`, dashboards, oncall checks) a single
    /// place to learn that retention has stopped advancing.
    #[serde(default)]
    pub maintenance: MaintenanceHealthReport,
    /// Health snapshot of the capture loop's steady-state polling.
    /// Lets dashboards distinguish "retention is wedged" from "every
    /// clip is being dropped" without a second IPC roundtrip.
    #[serde(default)]
    pub capture: CaptureHealthReport,
    /// Health snapshot of the IPC server's per-connection handlers.
    /// Surfaces handler panics that would otherwise be silently dropped
    /// by `JoinSet::join_next()` so dashboards can distinguish a healthy
    /// daemon from one whose IPC dispatchers are panicking on a hot
    /// request shape.
    #[serde(default)]
    pub ipc: IpcHealthReport,
}

impl HealthResponse {
    #[must_use]
    pub fn status(&self) -> HealthStatus {
        if self.capture.state == CaptureState::Stalled {
            HealthStatus::Unhealthy
        } else if self.ok {
            HealthStatus::Ok
        } else {
            HealthStatus::Degraded
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResultDto {
    pub id: EntryId,
    pub kind: ContentKind,
    pub preview: String,
    pub score: f32,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub pinned: bool,
    #[serde(default)]
    pub sensitivity: Sensitivity,
    #[serde(default)]
    pub rank_reasons: Vec<RankReason>,
    #[serde(default)]
    pub source_app_name: Option<String>,
    /// Canonical code language id (`json`, `rust`, …) for `Code` rows; mirrors
    /// the core `SearchResult` field so IPC/CLI JSON keeps parity with the
    /// desktop DTO instead of silently dropping the metadata.
    #[serde(default)]
    pub language: Option<String>,
    /// Pixel dimensions for `Image` rows when a capture-time header probe
    /// recorded them.
    #[serde(default)]
    pub image_width: Option<u32>,
    #[serde(default)]
    pub image_height: Option<u32>,
    /// User-given name (see `nagori_core::EntryLabel`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default)]
    pub representation_summary: Vec<RepresentationSummaryDto>,
}

impl From<SearchResult> for SearchResultDto {
    fn from(value: SearchResult) -> Self {
        Self {
            id: value.entry_id,
            kind: value.content_kind,
            preview: bounded_preview(&value.preview),
            score: value.score,
            created_at: value.created_at,
            pinned: value.pinned,
            sensitivity: value.sensitivity,
            rank_reasons: value.rank_reason,
            source_app_name: value
                .source_app_name
                .as_deref()
                .map(bounded_source_app_name),
            language: value
                .language
                .as_deref()
                .map(|tag| truncate_on_char_boundary(tag, MAX_DTO_LANGUAGE_BYTES).to_owned()),
            image_width: value.image_width,
            image_height: value.image_height,
            label: value
                .label
                .as_deref()
                .map(|label| truncate_on_char_boundary(label, MAX_DTO_LABEL_BYTES).to_owned()),
            representation_summary: Vec::new(),
        }
    }
}

impl SearchResultDto {
    #[must_use]
    pub fn with_representation_summaries(mut self, summaries: &[RepresentationSummary]) -> Self {
        self.representation_summary = summaries_within_wire_caps(summaries);
        self
    }
}

/// Wire-safe projection of one row from `entry_representations`.
///
/// Bytes and text never cross the IPC boundary — the desktop frontend only
/// needs to know what flavours the entry preserved (so it can render
/// "HTML + Plain" badges, "Preserved formats:" lists, etc.) and how big
/// each one was. The blob itself is fetched lazily through the dedicated
/// preview / image-scheme paths when the user actually selects an entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepresentationSummaryDto {
    pub mime_type: String,
    pub role: RepresentationRole,
    pub byte_count: u64,
}

impl RepresentationSummaryDto {
    pub fn from_summary(summary: &RepresentationSummary) -> Self {
        Self {
            // The MIME string comes from a clipboard type another process
            // declared, so nothing upstream bounds it. Truncating here is what
            // makes `IPC_ROW_OVERHEAD_BYTES` an honest ceiling rather than an
            // assumption — see `summaries_within_wire_caps`.
            mime_type: truncate_on_char_boundary(&summary.mime_type, MAX_DTO_MIME_BYTES).to_owned(),
            role: summary.role,
            byte_count: summary.byte_count,
        }
    }
}

/// Project at most [`MAX_DTO_REPRESENTATION_SUMMARIES`] summaries, each with a
/// bounded MIME string. Real captures carry a handful; the cap keeps a
/// hand-edited row from making the summary list the dominant cost of a
/// response.
fn summaries_within_wire_caps(
    summaries: &[RepresentationSummary],
) -> Vec<RepresentationSummaryDto> {
    summaries
        .iter()
        .take(MAX_DTO_REPRESENTATION_SUMMARIES)
        .map(RepresentationSummaryDto::from_summary)
        .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EntryDto {
    pub id: EntryId,
    pub kind: ContentKind,
    pub text: Option<String>,
    pub preview: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_used_at: Option<OffsetDateTime>,
    pub use_count: u32,
    pub pinned: bool,
    pub source_app_name: Option<String>,
    #[serde(default)]
    pub sensitivity: Sensitivity,
    #[serde(default)]
    pub representation_summary: Vec<RepresentationSummaryDto>,
}

impl EntryDto {
    pub fn from_entry(entry: ClipboardEntry, include_text: bool) -> Self {
        let preview = bounded_preview(&safe_preview_for_dto(&entry));
        Self {
            id: entry.id,
            kind: entry.content_kind(),
            text: include_text.then(|| entry.plain_text().unwrap_or_default().to_owned()),
            preview,
            created_at: entry.metadata.created_at,
            updated_at: entry.metadata.updated_at,
            last_used_at: entry.metadata.last_used_at,
            use_count: entry.metadata.use_count,
            pinned: entry.lifecycle.pinned,
            source_app_name: entry
                .metadata
                .source
                .and_then(|source| source.name)
                .map(|name| bounded_source_app_name(&name)),
            sensitivity: entry.sensitivity,
            representation_summary: Vec::new(),
        }
    }

    #[must_use]
    pub fn with_representation_summaries(mut self, summaries: &[RepresentationSummary]) -> Self {
        self.representation_summary = summaries_within_wire_caps(summaries);
        self
    }
}

/// Truncate an OS-supplied application name to [`MAX_DTO_SOURCE_APP_NAME_BYTES`].
///
/// macOS hands over `localizedName` and Windows an executable name; neither is
/// length-bounded upstream, and an unbounded name repeated across a full page
/// of rows would push a budget-approved response past the frame.
fn bounded_source_app_name(name: &str) -> String {
    truncate_on_char_boundary(name, MAX_DTO_SOURCE_APP_NAME_BYTES).to_owned()
}

/// Hold the preview to [`PREVIEW_MAX_CHARS`] characters' worth of bytes.
///
/// Previews are built capped, but a hand-edited `search_documents` row is not
/// bound by that, and the row-overhead allowance is derived from this ceiling.
fn bounded_preview(preview: &str) -> String {
    truncate_on_char_boundary(preview, PREVIEW_MAX_CHARS * 4).to_owned()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiOutputDto {
    pub text: String,
    pub created_entry: Option<EntryId>,
    pub warnings: Vec<String>,
}

impl From<AiOutput> for AiOutputDto {
    fn from(value: AiOutput) -> Self {
        Self {
            text: value.text,
            created_entry: value.created_entry,
            warnings: value.warnings,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelope_debug_redacts_token() {
        let envelope = IpcEnvelope {
            version: IPC_PROTOCOL_VERSION,
            token: "deadbeef".repeat(8),
            request: IpcRequest::Health,
        };
        let rendered = format!("{envelope:?}");
        assert!(
            !rendered.contains("deadbeef"),
            "Debug leaked the raw token: {rendered}"
        );
        assert!(rendered.contains("[redacted]"));
        // The request payload must still be visible for debugging.
        assert!(rendered.contains("Health"));
    }

    /// Pre-`startup`-field `DoctorReport` JSON must still deserialize against
    /// the current shape so a newer CLI can read a `Doctor` reply from an
    /// older daemon without a wire break. The reverse direction (newer daemon,
    /// older CLI) is covered by `deserializes_unknown_startup_field_is_ignored`.
    #[test]
    fn deserializes_doctor_report_without_startup_field() {
        let legacy_json = r#"{
            "version": "0.1.0",
            "db_path": "/tmp/db.sqlite",
            "socket_path": "/tmp/sock",
            "capture_enabled": true,
            "auto_paste_enabled": false,
            "ai_enabled": false,
            "local_only_mode": false,
            "ai_provider": "none",
            "permissions": []
        }"#;
        let report: DoctorReport =
            serde_json::from_str(legacy_json).expect("legacy DoctorReport must still deserialize");
        assert!(!report.startup.ready);
        assert!(report.startup.last_error.is_none());
        assert!(!report.maintenance.degraded);
        assert_eq!(report.maintenance.consecutive_failures, 0);
    }

    /// `DoctorReport` must keep accepting unknown JSON fields so a newer
    /// daemon can ship extra health rows without breaking older CLI
    /// builds — this pins the *current* type's behaviour rather than a
    /// hypothetical frozen legacy shape. If someone later adds
    /// `#[serde(deny_unknown_fields)]` to `DoctorReport`, this test
    /// trips and forces a deliberate wire-break decision.
    #[test]
    fn doctor_report_ignores_unknown_top_level_fields() {
        let future_json = r#"{
            "version": "0.3.0",
            "db_path": "/tmp/db.sqlite",
            "socket_path": "/tmp/sock",
            "capture_enabled": true,
            "auto_paste_enabled": false,
            "ai_enabled": false,
            "local_only_mode": false,
            "ai_provider": "none",
            "permissions": [],
            "future_health_row": {"foo": "bar"},
            "another_unknown": 42
        }"#;
        let report: DoctorReport = serde_json::from_str(future_json)
            .expect("DoctorReport must silently ignore unknown fields");
        assert_eq!(report.version, "0.3.0");
        assert!(!report.startup.ready);
    }

    /// Equivalent guard for the nested `StartupHealthReport`: extra
    /// fields within `startup` must be tolerated so the inner schema
    /// can grow (e.g. an `error_code` companion to `last_error`).
    #[test]
    fn startup_health_report_ignores_unknown_inner_fields() {
        let future_json = r#"{
            "ready": false,
            "last_error": "settings load failed",
            "error_code": "storage_error",
            "retries": 3
        }"#;
        let parsed: StartupHealthReport = serde_json::from_str(future_json)
            .expect("StartupHealthReport must silently ignore unknown fields");
        assert!(!parsed.ready);
        assert_eq!(parsed.last_error.as_deref(), Some("settings load failed"));
    }

    /// An image entry whose payload dwarfs the IPC line cap must still
    /// serialise to a DTO well under [`MAX_IPC_BYTES`]: image bytes never ride
    /// inline (the DTO carries only a `representation_summary` of mime +
    /// `byte_count`), so the wire size is independent of the image's size.
    /// This is the invariant that lets the image budget exceed the IPC ceiling.
    #[test]
    fn image_entry_dto_stays_under_ipc_ceiling() {
        use nagori_core::{
            ClipboardData, ClipboardRepresentation, ClipboardSequence, ClipboardSnapshot,
            ContentHash, EntryFactory, MAX_IPC_BYTES,
        };

        // A 4 MiB image (valid PNG magic + padding so it survives signature
        // validation) — four times the IPC line cap.
        let mut bytes = vec![137u8, 80, 78, 71, 13, 10, 26, 10];
        bytes.resize(4 * 1024 * 1024, 0);
        let snapshot = ClipboardSnapshot {
            sequence: ClipboardSequence::content_hash(ContentHash::sha256(&bytes).value),
            captured_at: OffsetDateTime::UNIX_EPOCH,
            source: None,
            representations: vec![ClipboardRepresentation {
                mime_type: "image/png".to_owned(),
                data: ClipboardData::Bytes(bytes),
            }],
        };
        let entry = EntryFactory::from_snapshot(snapshot).expect("image snapshot yields an entry");
        let summary = RepresentationSummary {
            role: RepresentationRole::Primary,
            mime_type: "image/png".to_owned(),
            byte_count: 4 * 1024 * 1024,
        };
        let dto = EntryDto::from_entry(entry, true).with_representation_summaries(&[summary]);
        let encoded = serde_json::to_vec(&dto).expect("EntryDto serialises");
        assert!(
            encoded.len() < MAX_IPC_BYTES,
            "image EntryDto must not inline the payload (got {} bytes)",
            encoded.len()
        );
    }

    /// The admission contract, end to end: any text the daemon will store
    /// (`entry_text_fits_wire`) must serialise into a single-entry response
    /// that fits the frame. Uses the worst case — a body made entirely of
    /// `\u0001` control characters, which escape sixfold — sized to sit right
    /// at the admission ceiling.
    #[test]
    fn a_maximally_escaped_admissible_entry_fits_one_ipc_frame() {
        use nagori_core::{
            EntryFactory, MAX_ENTRY_TEXT_WIRE_BYTES, MAX_IPC_BYTES, entry_text_fits_wire,
        };

        // Six wire bytes per raw character, so the largest admissible
        // control-character body is a sixth of the ceiling.
        let text = "\u{1}".repeat(MAX_ENTRY_TEXT_WIRE_BYTES / 6);
        assert!(
            entry_text_fits_wire(&text),
            "the fixture must sit inside the admission ceiling"
        );
        let entry = EntryFactory::from_text(text);
        let envelope = IpcResponse::Entry(EntryDto::from_entry(entry, true));
        let encoded = serde_json::to_vec(&envelope).expect("response serialises");
        assert!(
            encoded.len() <= MAX_IPC_BYTES,
            "an admissible entry must fit the frame (got {} bytes)",
            encoded.len()
        );
    }

    /// One entry past the admission ceiling is exactly what would breach the
    /// frame — the ceiling is not merely conservative, it is the boundary.
    #[test]
    fn an_entry_just_over_the_admission_ceiling_would_breach_the_frame() {
        use nagori_core::{EntryFactory, MAX_IPC_BYTES, entry_text_fits_wire};

        let text = "\u{1}".repeat(MAX_IPC_BYTES / 6);
        assert!(!entry_text_fits_wire(&text), "the fixture must be refused");
        let entry = EntryFactory::from_text(text);
        let envelope = IpcResponse::Entry(EntryDto::from_entry(entry, true));
        let encoded = serde_json::to_vec(&envelope).expect("response serialises");
        assert!(
            encoded.len() > MAX_IPC_BYTES,
            "the refused fixture must be the one that would not fit"
        );
    }

    /// `IPC_ROW_OVERHEAD_BYTES` is the headroom the admission ceiling reserves
    /// for one row's non-text JSON. Prove it holds against a worst case built
    /// from every cap at its most expensive escaping: a full-length preview,
    /// source-app name and MIME strings made entirely of control characters
    /// (six wire bytes each), and the maximum number of summaries.
    #[test]
    fn one_rows_non_text_json_never_exceeds_the_reserved_overhead() {
        use nagori_core::{
            ClipboardEntry, EntryFactory, IPC_ROW_OVERHEAD_BYTES, MAX_DTO_MIME_BYTES,
            MAX_DTO_REPRESENTATION_SUMMARIES, MAX_DTO_SOURCE_APP_NAME_BYTES, PREVIEW_MAX_CHARS,
            SourceApp,
        };

        let mut entry: ClipboardEntry = EntryFactory::from_text("x".to_owned());
        entry.search.preview = "\u{1}".repeat(PREVIEW_MAX_CHARS * 4 + 64);
        entry.metadata.source = Some(SourceApp {
            name: Some("\u{1}".repeat(MAX_DTO_SOURCE_APP_NAME_BYTES + 64)),
            bundle_id: None,
            executable_path: None,
        });
        let summaries: Vec<_> = (0..MAX_DTO_REPRESENTATION_SUMMARIES + 4)
            .map(|_| RepresentationSummary {
                role: RepresentationRole::Alternative,
                mime_type: "\u{1}".repeat(MAX_DTO_MIME_BYTES + 32),
                byte_count: u64::MAX,
            })
            .collect();

        let mut dto = EntryDto::from_entry(entry, true).with_representation_summaries(&summaries);
        // Measure the row without its text: the text is budgeted separately.
        dto.text = None;
        let encoded = serde_json::to_vec(&dto).expect("row serialises");
        assert!(
            encoded.len() <= IPC_ROW_OVERHEAD_BYTES,
            "a row's non-text JSON must fit the reserved overhead (got {} bytes, reserve {})",
            encoded.len(),
            IPC_ROW_OVERHEAD_BYTES
        );
    }

    /// The same overhead bound for the search row shape, which additionally
    /// carries a language tag and rank reasons.
    #[test]
    fn one_search_rows_json_never_exceeds_the_reserved_overhead() {
        use nagori_core::{
            ContentKind, EntryId, IPC_ROW_OVERHEAD_BYTES, MAX_DTO_LANGUAGE_BYTES,
            MAX_DTO_MIME_BYTES, MAX_DTO_REPRESENTATION_SUMMARIES, MAX_DTO_SOURCE_APP_NAME_BYTES,
            PREVIEW_MAX_CHARS, SearchResult, Sensitivity,
        };

        let result = SearchResult {
            entry_id: EntryId::new(),
            content_kind: ContentKind::Code,
            preview: "\u{1}".repeat(PREVIEW_MAX_CHARS * 4 + 64),
            score: 1.0,
            created_at: OffsetDateTime::UNIX_EPOCH,
            pinned: true,
            sensitivity: Sensitivity::Public,
            rank_reason: Vec::new(),
            source_app_name: Some("\u{1}".repeat(MAX_DTO_SOURCE_APP_NAME_BYTES + 64)),
            language: Some("\u{1}".repeat(MAX_DTO_LANGUAGE_BYTES + 64)),
            image_width: Some(u32::MAX),
            image_height: Some(u32::MAX),
            label: None,
        };
        let summaries: Vec<_> = (0..MAX_DTO_REPRESENTATION_SUMMARIES + 4)
            .map(|_| RepresentationSummary {
                role: RepresentationRole::Alternative,
                mime_type: "\u{1}".repeat(MAX_DTO_MIME_BYTES + 32),
                byte_count: u64::MAX,
            })
            .collect();

        let dto = SearchResultDto::from(result).with_representation_summaries(&summaries);
        let encoded = serde_json::to_vec(&dto).expect("row serialises");
        assert!(
            encoded.len() <= IPC_ROW_OVERHEAD_BYTES,
            "a search row must fit the reserved overhead (got {} bytes, reserve {})",
            encoded.len(),
            IPC_ROW_OVERHEAD_BYTES
        );
    }

    /// The envelope's reserved `version` field must be additive: a
    /// pre-versioning client (which omits it) deserialises as `0` rather than
    /// failing the parse, and a current client stamps [`IPC_PROTOCOL_VERSION`].
    /// This pins the backward-compatibility contract so the field can't later
    /// be made mandatory without a deliberate wire break.
    #[test]
    fn envelope_version_is_additive_and_defaults_to_zero() {
        // A legacy envelope with no `version` key still parses, defaulting to 0.
        let legacy = r#"{"token":"abcd","request":"Health"}"#;
        let parsed: IpcEnvelope =
            serde_json::from_str(legacy).expect("a pre-versioning envelope must still parse");
        assert_eq!(parsed.version, 0);

        // A current envelope carries the stamped version and round-trips.
        let envelope = IpcEnvelope {
            version: IPC_PROTOCOL_VERSION,
            token: "abcd".to_owned(),
            request: IpcRequest::Health,
        };
        let json = serde_json::to_string(&envelope).expect("envelope must serialize");
        assert!(json.contains(&format!("\"version\":{IPC_PROTOCOL_VERSION}")));
        let round_tripped: IpcEnvelope =
            serde_json::from_str(&json).expect("envelope must round-trip");
        assert_eq!(round_tripped.version, IPC_PROTOCOL_VERSION);
    }

    /// The `Clear` request's on-the-wire JSON must match what `docs/ipc.md`
    /// documents: `ClearRequest` is an externally-tagged enum nested under the
    /// `IpcRequest::Clear` variant, so `All` is `{"Clear":"All"}` and
    /// `OlderThanDays` is `{"Clear":{"OlderThanDays":{"days":N}}}`. A
    /// hand-rolled client copying the doc example must round-trip; the historic
    /// doc shape (`{"Clear":{"older_than_days":N}}`) must be rejected so the
    /// docs and the parser cannot drift apart again.
    #[test]
    fn clear_request_wire_format_matches_docs() {
        let all = serde_json::to_string(&IpcRequest::Clear(ClearRequest::All))
            .expect("Clear(All) must serialize");
        assert_eq!(all, r#"{"Clear":"All"}"#);

        let older = serde_json::to_string(&IpcRequest::Clear(ClearRequest::OlderThanDays {
            days: RetentionDays::new(30).expect("30 days"),
        }))
        .expect("Clear(OlderThanDays) must serialize");
        assert_eq!(older, r#"{"Clear":{"OlderThanDays":{"days":30}}}"#);

        // Both documented shapes parse back to the matching request.
        assert!(matches!(
            serde_json::from_str::<IpcRequest>(r#"{"Clear":"All"}"#).expect("parse All"),
            IpcRequest::Clear(ClearRequest::All)
        ));
        assert!(matches!(
            serde_json::from_str::<IpcRequest>(r#"{"Clear":{"OlderThanDays":{"days":7}}}"#)
                .expect("parse OlderThanDays"),
            IpcRequest::Clear(ClearRequest::OlderThanDays { days }) if days.get() == 7
        ));

        // A window outside `1..=MAX_RETENTION_DAYS` is refused here, at the
        // decode boundary, rather than reaching the handler that turns it
        // into a cutoff instant.
        for raw in [
            r#"{"Clear":{"OlderThanDays":{"days":0}}}"#,
            r#"{"Clear":{"OlderThanDays":{"days":4294967295}}}"#,
        ] {
            assert!(
                serde_json::from_str::<IpcRequest>(raw).is_err(),
                "{raw} must be rejected while decoding"
            );
        }

        // The pre-fix doc shape is *not* valid and must fail rather than
        // silently decode to a default — that mismatch is the bug this guards.
        assert!(
            serde_json::from_str::<IpcRequest>(r#"{"Clear":{"older_than_days":30}}"#).is_err(),
            "the historic doc shape must be rejected, not silently accepted"
        );
    }

    /// Full round-trip of a populated `startup` field — ensures the
    /// serialized shape matches the schema embedded in `nagori doctor`
    /// JSON output and the desktop notification gate.
    #[test]
    fn startup_health_report_round_trips() {
        let original = StartupHealthReport {
            ready: false,
            last_error: Some("settings load failed".to_owned()),
        };
        let json = serde_json::to_string(&original).expect("StartupHealthReport must serialize");
        assert!(json.contains("\"ready\":false"));
        assert!(json.contains("\"last_error\":\"settings load failed\""));
        let parsed: StartupHealthReport =
            serde_json::from_str(&json).expect("StartupHealthReport must round-trip");
        assert!(!parsed.ready);
        assert_eq!(parsed.last_error.as_deref(), Some("settings load failed"));
    }
}
