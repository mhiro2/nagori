//! The [`NagoriRuntime`] facade and its feature areas.
//!
//! The runtime is the single entry point every front-end (Tauri, IPC, CLI)
//! drives, so it accumulates many concerns. They live in submodules grouped by
//! responsibility; each adds an `impl NagoriRuntime` block for its methods:
//!
//! - [`entries`] — capture, copy/paste, list, delete, pin.
//! - [`clipboard`] — the lease that serialises clipboard publishes and pastes.
//! - [`search`] — the cached search entry point and cache handle.
//! - [`completion`] — writes that finish even when their caller is dropped.
//! - [`settings`] — settings read/write, onboarding markers, permission probes.
//! - [`actions`] — quick (deterministic) and model-backed AI actions.
//! - [`thumbnails`] — lazy thumbnail fetch + background generation.
//! - [`doctor`] — the GitHub release-version probe behind `nagori doctor`.
//!
//! This module keeps the struct definition, the builder, the shutdown handle,
//! and the infrastructure-handle getters that don't belong to any one feature.

use std::sync::Arc;
use std::time::Instant;

use nagori_ai::{AiActionEngine, QuickActionRunner};
use nagori_core::{AppError, AppSettings, TextRecognizer};
use nagori_ipc::IpcServerHealth;
use nagori_platform::{
    Capability, ClipboardReader, ClipboardWriter, MemoryClipboard, NO_AI_ENGINE_REASON,
    NO_TEXT_RECOGNIZER_REASON, NoopPasteController, PasteController, PermissionChecker,
    PlatformCapabilities, unsupported_capabilities,
};
use nagori_storage::SqliteStore;
use tokio::sync::{Mutex as AsyncMutex, watch};
use tokio_util::task::TaskTracker;

use crate::ai_registry::AiRequestRegistry;
use crate::capture_loop::CapturePauseEpoch;
use crate::health::{CaptureHealth, MaintenanceHealth, StartupHealth};
use crate::search_cache::{SharedSearchCache, new_shared_cache};
use crate::search_session::SearchSessions;
use crate::thumbnails::ThumbnailGate;

use self::clipboard::ClipboardCoordinator;
use self::doctor::UpdateProbeState;

pub use self::clipboard::{
    COMBINED_PREVIEW_MAX_CHARS, ClipboardLease, ClipboardPublish, CombinedPreview,
};
pub use self::entries::EditableText;

mod actions;
mod clipboard;
mod completion;
mod doctor;
mod entries;
mod search;
mod settings;
mod thumbnails;

#[cfg(test)]
mod tests;

#[derive(Clone)]
pub struct NagoriRuntime {
    pub(crate) store: SqliteStore,
    clipboard: Arc<dyn ClipboardWriter>,
    /// The same adapter as `clipboard` wherever the host wires one, held as a
    /// reader so the paste path can re-check that the clip it published is
    /// still the one the OS would paste (see [`ClipboardLease`]). `None` for
    /// hosts and tests that only wire a writer; the check then reports
    /// "unverifiable" and the paste proceeds as before.
    clipboard_reader: Option<Arc<dyn ClipboardReader>>,
    /// Serialises every clipboard publish — and the synthetic paste that may
    /// follow it — across the whole process. See [`clipboard`](self::clipboard)
    /// for why the pair has to be one operation.
    clipboard_coordinator: ClipboardCoordinator,
    paste: Arc<dyn PasteController>,
    /// Model-backed AI engine. `None` on platforms with no wired backend
    /// (currently everything but macOS); AI actions are refused there while
    /// quick actions stay available.
    ai_engine: Option<Arc<dyn AiActionEngine>>,
    /// Deterministic rule-based quick actions, always available.
    quick_runner: Arc<QuickActionRunner>,
    /// Tracks in-flight AI actions and owns their cancellation tokens.
    ai_registry: Arc<AiRequestRegistry>,
    pub(crate) permissions: Option<Arc<dyn PermissionChecker>>,
    shutdown_tx: watch::Sender<bool>,
    shutdown_rx: watch::Receiver<bool>,
    settings_tx: watch::Sender<AppSettings>,
    settings_rx: watch::Receiver<AppSettings>,
    /// Whether the settings watch channel has been published to at least
    /// once. The channel starts at `AppSettings::default()` until the
    /// startup `refresh_settings_from_store` lands, so readers that need a
    /// *persisted* value before then (the search hot path's `recent_order`)
    /// check this flag and fall back to a store read instead of serving the
    /// default. `Arc`ed so every runtime clone observes the same seed state.
    settings_seeded: Arc<std::sync::atomic::AtomicBool>,
    pub(crate) socket_path: Arc<std::path::PathBuf>,
    /// On-disk path of the database this runtime opened, surfaced by the IPC
    /// `Doctor` report so an operator can tell *which* store an IPC-connected
    /// daemon is holding — the daemon can be launched with `--db` /
    /// `NAGORI_DB_PATH` against a non-default store. Empty for hosts that don't
    /// thread a path (in-process callers, tests, the desktop, which surfaces
    /// its own data dir through the Privacy panel); the doctor report then
    /// leaves the `db` row out exactly as before.
    pub(crate) db_path: Arc<std::path::PathBuf>,
    /// Front-of-store LRU for recent search results. Hits skip the `SQLite`
    /// round-trip on the empty-query (`Recent`) and short-prefix paths;
    /// any corpus mutation invalidates it via [`Self::invalidate_search_cache`].
    search_cache: SharedSearchCache,
    /// Order of the search the palette is paging through, if any.
    search_sessions: Arc<SearchSessions>,
    /// Shared health snapshot of the background maintenance loop. The
    /// loop writes from `serve/lifecycle.rs` after each iteration; the IPC
    /// `Health` and `Doctor` handlers read it.
    pub(crate) maintenance_health: MaintenanceHealth,
    /// Shared one-shot health snapshot of the capture loop's pre-poll
    /// initialisation. Recorded by whichever process hosts the capture
    /// task (`serve/lifecycle.rs` for the daemon, `state/startup.rs` for the desktop) and
    /// read by `nagori doctor` plus the desktop's gated "ready"
    /// notification.
    pub(crate) startup_health: StartupHealth,
    /// Shared health snapshot of the capture loop's per-tick outcomes.
    /// Updated from the process hosting the capture task (`serve/lifecycle.rs` for
    /// the daemon, `state/startup.rs` for the desktop); read by the IPC `Health`
    /// and `Doctor` handlers so dashboards can distinguish "retention is
    /// wedged" from "every clip is being dropped".
    pub(crate) capture_health: CaptureHealth,
    /// Shared handle for the IPC server's per-handler panic counter.
    /// The accept loop in `serve/ipc.rs` increments it via
    /// `IpcServerHealth::record_panic` (through `observe_handler_outcome`);
    /// the IPC `Health` and `Doctor` handlers read it so a panicking
    /// dispatcher is visible in `nagori doctor` / `nagori health`
    /// instead of silently swallowed by `JoinSet::join_next()`.
    pub(crate) ipc_health: IpcServerHealth,
    /// Static report of what the host adapter can do. Populated by the
    /// caller (typically `nagori-platform-native::build_native_runtime`)
    /// so the daemon doesn't have to take a dep on the per-OS crates;
    /// the IPC `Capabilities` handler clones it on demand. Wrapped in
    /// `Arc` to keep `NagoriRuntime: Clone` cheap.
    capabilities: Arc<PlatformCapabilities>,
    /// Deduplicator for in-flight thumbnail generation. Frontend layouts
    /// often fire several `nagori-image://thumb/<id>` requests for the
    /// same row in quick succession; the gate keeps a single decode in
    /// flight per entry id so a burst of misses doesn't spawn redundant
    /// blocking-pool work or race two `put_thumbnail` writes.
    thumbnail_gate: ThumbnailGate,
    /// Rate limiter + result cache for `fetch_latest_release_version`.
    /// The doctor handler can be invoked at arbitrary cadence (CLI poll,
    /// dashboard tick), so without this every call would issue a fresh
    /// HTTP request to GitHub — flapping networks would hammer the API
    /// and a denylist response would cascade across every probe. The
    /// state caches the last successful tag, gates retries with a 24h
    /// floor, and hard-disables further attempts after a streak of
    /// failures so a permanently-broken probe stops making outbound
    /// requests.
    pub(crate) update_probe: Arc<UpdateProbeState>,
    /// Serializes all settings *writes* against each other so the
    /// daemon's sticky onboarding-marker writes (stamped from
    /// [`Self::permission_check`] / [`Self::request_accessibility`])
    /// can't race a frontend `update_settings` IPC and lose the marker.
    /// Reads are still lock-free via `settings_rx`/`store.get_settings`;
    /// the lock only spans the read-modify-write sequence below in
    /// `save_settings` and `mutate_onboarding`.
    settings_write_lock: Arc<AsyncMutex<()>>,
    /// Writes running in tasks of their own. See [`Self::run_to_completion`].
    writes: TaskTracker,
    /// Shared state for the background semantic-index worker: its current
    /// coarse state, a wake signal new captures fire, a rebuild flag, and the
    /// AC-power probe its battery guard reads. See `semantic_index.rs`.
    pub(crate) semantic: Arc<crate::semantic_index::SemanticState>,
    /// On-device image text recognizer (Vision on macOS), when the host
    /// has one, plus the wake signal captures fire for its background
    /// indexer. See `text_recognition.rs`.
    pub(crate) text_recognizer: Option<Arc<dyn TextRecognizer>>,
    pub(crate) text_recognition_wake: Arc<tokio::sync::Notify>,
    /// Orders storing recognized text against erasing it: a store holds it
    /// shared while it re-checks the setting and writes, the indexer holds
    /// it exclusively while it clears, so a read that finishes after the
    /// user turned image text search off can never write its text back.
    pub(crate) text_recognition_gate: Arc<tokio::sync::RwLock<()>>,
    /// Monotonic counter bumped whenever an external IPC client mutates the
    /// corpus (add / delete / pin / clear, plus the use-count bumps of
    /// copy / paste). A UI host subscribes via
    /// [`Self::external_mutations_subscribe`] to refresh its views: unlike
    /// clipboard captures (which the capture loop's notifier reports) and
    /// the host's own commands (whose initiating UI refreshes itself),
    /// nothing else tells an open palette that `nagori add` just landed.
    external_mutations_tx: watch::Sender<u64>,
    external_mutations_rx: watch::Receiver<u64>,
    /// Monotonic counter bumped when a caller needs the maintenance sweep to
    /// run now instead of at its next periodic tick. [`Self::clear_history`]
    /// fires it so the tombstones it just wrote are physically reclaimed
    /// within seconds rather than up to 30 minutes later. Routing the reclaim
    /// through the existing supervised worker keeps it serialised with the
    /// retention sweep, so two clears in a row cannot put two purge loops in
    /// contention for the single writer.
    maintenance_kick_tx: watch::Sender<u64>,
    maintenance_kick_rx: watch::Receiver<u64>,
    /// Bumped by [`Self::publish_settings`] ahead of every paused settings
    /// snapshot, so the capture loop re-anchors on resume even when the
    /// settings watch coalesced the pause away. See [`CapturePauseEpoch`].
    capture_pause_epoch: CapturePauseEpoch,
}

impl NagoriRuntime {
    pub fn builder(store: SqliteStore) -> NagoriRuntimeBuilder {
        NagoriRuntimeBuilder {
            store,
            clipboard: None,
            clipboard_reader: None,
            paste: None,
            ai_engine: None,
            permissions: None,
            socket_path: None,
            db_path: None,
            capabilities: None,
            power_probe: None,
            text_recognizer: None,
        }
    }

    pub const fn store(&self) -> &SqliteStore {
        &self.store
    }

    pub fn shutdown_handle(&self) -> ShutdownHandle {
        ShutdownHandle {
            tx: self.shutdown_tx.clone(),
            rx: self.shutdown_rx.clone(),
        }
    }

    /// Shared handle to the maintenance loop's health snapshot. The
    /// daemon's `serve/lifecycle.rs` calls `record_success` / `record_failure` on
    /// each iteration so the IPC `Health` / `Doctor` handlers can report
    /// degraded retention without round-tripping through the loop.
    pub fn maintenance_health(&self) -> MaintenanceHealth {
        self.maintenance_health.clone()
    }

    /// Shared handle to the capture loop's startup health snapshot.
    /// Whichever process hosts the capture task records `ready` or
    /// `failed(reason)` once initialisation settles; readers (`nagori
    /// doctor`, the desktop's gated notification) see the first
    /// definitive outcome.
    pub fn startup_health(&self) -> StartupHealth {
        self.startup_health.clone()
    }

    /// Shared handle to the capture loop's steady-state health snapshot.
    /// Whichever process hosts the capture task records per-tick outcomes
    /// (success / adapter error / oversized drop / policy refusal /
    /// settings-load error) on this handle; the IPC `Health` and `Doctor`
    /// handlers read it so a silently filtering loop is visible in
    /// `nagori doctor` without grepping logs.
    pub fn capture_health(&self) -> CaptureHealth {
        self.capture_health.clone()
    }

    /// Shared pause counter for the capture loop. Whichever process hosts
    /// the capture task wires it with `CaptureLoop::with_pause_epoch`.
    pub fn capture_pause_epoch(&self) -> CapturePauseEpoch {
        self.capture_pause_epoch.clone()
    }

    /// Shared handle to the IPC server's handler-panic counter. The
    /// daemon's `serve/ipc.rs` wires this into the accept loops so any
    /// panic surfaced by `JoinSet::join_next()` increments the counter
    /// and updates the most-recent panic message.
    pub fn ipc_health(&self) -> IpcServerHealth {
        self.ipc_health.clone()
    }

    /// Snapshot of the host adapter's capability matrix.
    ///
    /// Returned by clone (a `PlatformCapabilities` is a flat data
    /// struct, not an `Arc`-shared handle) so the IPC dispatcher and
    /// any in-process caller see the same static report regardless of
    /// how the runtime was constructed.
    #[must_use]
    pub fn capabilities(&self) -> PlatformCapabilities {
        (*self.capabilities).clone()
    }

    pub fn settings_subscribe(&self) -> watch::Receiver<AppSettings> {
        self.settings_rx.clone()
    }

    /// Subscribe to corpus mutations performed by external IPC clients.
    /// The value is a monotonic counter; only "it changed" matters. The
    /// desktop forwards each change to its palette-refresh event so a CLI
    /// `nagori add` shows up as immediately as a clipboard capture.
    pub fn external_mutations_subscribe(&self) -> watch::Receiver<u64> {
        self.external_mutations_rx.clone()
    }

    /// Subscribe to maintenance kicks. The maintenance supervisor selects on
    /// this alongside its periodic timer so an interactive clear's deferred
    /// purge starts immediately. The value is a monotonic counter; only "it
    /// changed" matters. The receiver is cloned from one that has never
    /// observed a value, so a kick that lands before the supervisor subscribes
    /// still wakes its first wait rather than being swallowed.
    pub fn maintenance_kick_subscribe(&self) -> watch::Receiver<u64> {
        self.maintenance_kick_rx.clone()
    }

    /// Ask the maintenance loop to sweep now. Fire-and-forget: `send_modify`
    /// never fails, and with no supervisor running (tests, a headless build
    /// without the serve loop) the tombstones simply wait for the next sweep.
    pub fn request_maintenance(&self) {
        self.maintenance_kick_tx
            .send_modify(|count| *count = count.wrapping_add(1));
    }

    /// Record that an IPC client mutated the corpus. Called from the IPC
    /// dispatcher's write arms after the mutation committed; `send_modify`
    /// never fails, and with no subscriber (headless daemon) it is a no-op.
    pub(crate) fn notify_external_mutation(&self) {
        self.external_mutations_tx
            .send_modify(|count| *count = count.wrapping_add(1));
    }

    pub fn current_settings(&self) -> AppSettings {
        self.settings_rx.borrow().clone()
    }

    /// Read a single field (or a small projection) from the settings watch
    /// without cloning the whole [`AppSettings`].
    ///
    /// Hot paths that only need one flag — the search order on every keystroke,
    /// the `cli_ipc_enabled` gate on every IPC request — used to call
    /// [`Self::current_settings`] and discard all but one field, paying a full
    /// clone (including the `regex_denylist` / `app_denylist` `Vec`s) each time.
    /// The closure runs while the cheap watch borrow is held, so only the
    /// projected value is copied out. `f` must not call back into a settings
    /// *write* (that would deadlock against the held borrow); it is meant for
    /// trivial field reads.
    pub(crate) fn with_settings<R>(&self, f: impl FnOnce(&AppSettings) -> R) -> R {
        f(&self.settings_rx.borrow())
    }

    /// Whether the settings watch has been published to at least once and
    /// therefore reflects persisted state rather than its
    /// `AppSettings::default()` starting value. See the `settings_seeded`
    /// field for the startup window this guards.
    pub(crate) fn settings_watch_seeded(&self) -> bool {
        self.settings_seeded
            .load(std::sync::atomic::Ordering::Acquire)
    }

    pub(crate) fn mark_settings_seeded(&self) {
        self.settings_seeded
            .store(true, std::sync::atomic::Ordering::Release);
    }

    /// The wired embedding backend, if any. The semantic index pipeline drives
    /// it directly (embedding is not an `AiActionId`-level streaming action).
    pub(crate) fn embedder(&self) -> Option<Arc<dyn nagori_ai::Embedder>> {
        self.ai_engine.as_ref().and_then(|engine| engine.embedder())
    }

    /// The semaphore that bounds concurrent embedding work, shared with the
    /// registry so on-demand semantic queries and the background indexer never
    /// run two embedding passes at once.
    pub(crate) fn embedding_semaphore(&self) -> Arc<tokio::sync::Semaphore> {
        Arc::clone(&self.ai_registry.semaphores().embedding)
    }
}

/// Conservative upper bound on AI input size, in estimated tokens.
///
/// Apple's Foundation Models cap a session at 4,096 tokens (instructions +
/// prompt + output) and silently truncate on overflow, so the daemon refuses
/// input above this budget rather than letting the model drop text. The margin
/// below 4,096 leaves room for the instructions and the generated summary.
const MAX_AI_INPUT_TOKENS: usize = 3_500;

/// Saturating `Instant`-since → whole-millisecond conversion for structured
/// log fields, mirroring the desktop command layer's helper so a pathological
/// duration can't panic the narrowing.
pub(crate) fn elapsed_ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

pub struct NagoriRuntimeBuilder {
    store: SqliteStore,
    clipboard: Option<Arc<dyn ClipboardWriter>>,
    clipboard_reader: Option<Arc<dyn ClipboardReader>>,
    paste: Option<Arc<dyn PasteController>>,
    ai_engine: Option<Arc<dyn AiActionEngine>>,
    permissions: Option<Arc<dyn PermissionChecker>>,
    socket_path: Option<std::path::PathBuf>,
    db_path: Option<std::path::PathBuf>,
    capabilities: Option<PlatformCapabilities>,
    power_probe: Option<crate::semantic_index::PowerProbe>,
    text_recognizer: Option<Arc<dyn TextRecognizer>>,
}

impl NagoriRuntimeBuilder {
    #[must_use]
    pub fn clipboard(mut self, clipboard: Arc<dyn ClipboardWriter>) -> Self {
        self.clipboard = Some(clipboard);
        self
    }

    /// Wires the read side of the same clipboard adapter passed to
    /// [`Self::clipboard`].
    ///
    /// Only the paste path uses it, and only to answer "is the clip I just
    /// published still the one the OS would paste" before synthesising the
    /// keystroke. Leave it unset and that check reports "unverifiable" — the
    /// paste still runs, exactly as it did before the check existed.
    #[must_use]
    pub fn clipboard_reader(mut self, reader: Arc<dyn ClipboardReader>) -> Self {
        self.clipboard_reader = Some(reader);
        self
    }

    #[must_use]
    pub fn paste(mut self, paste: Arc<dyn PasteController>) -> Self {
        self.paste = Some(paste);
        self
    }

    /// Wires the model-backed AI engine. Leave unset on platforms with no
    /// backend; AI actions are then refused while quick actions stay available.
    #[must_use]
    pub fn ai_engine(mut self, engine: Arc<dyn AiActionEngine>) -> Self {
        self.ai_engine = Some(engine);
        self
    }

    #[must_use]
    pub fn permissions(mut self, permissions: Arc<dyn PermissionChecker>) -> Self {
        self.permissions = Some(permissions);
        self
    }

    #[must_use]
    pub fn socket_path(mut self, path: std::path::PathBuf) -> Self {
        self.socket_path = Some(path);
        self
    }

    /// Record the on-disk database path so the IPC `Doctor` and `Health`
    /// reports can echo which store this instance is holding. Hosts that own
    /// a store (the daemon and the desktop app) pass the path they opened;
    /// tests may leave it unset and the reports then omit it.
    ///
    /// The path is canonicalized here (the store is already open, so it
    /// exists) so a relative `--db` or a symlinked data directory compares
    /// equal to the CLI's own resolution of the same file.
    #[must_use]
    pub fn db_path(mut self, path: std::path::PathBuf) -> Self {
        self.db_path = Some(std::fs::canonicalize(&path).unwrap_or(path));
        self
    }

    /// Set the host adapter's capability report.
    ///
    /// `nagori-platform-native::build_native_runtime` populates this
    /// with `nagori_platform_native::capabilities()` so the runtime
    /// and the IPC `Capabilities` handler return the same static
    /// matrix. Daemon-internal tests fall back to
    /// `nagori_platform::unsupported_capabilities()`.
    #[must_use]
    pub fn capabilities(mut self, capabilities: PlatformCapabilities) -> Self {
        self.capabilities = Some(capabilities);
        self
    }

    /// Set the AC-power probe the semantic indexer's battery guard reads.
    ///
    /// `nagori-platform-native::build_native_runtime` wires the host probe
    /// (`IOKit` on macOS); unset, the guard treats power as unknown and runs.
    #[must_use]
    pub fn power_probe(mut self, probe: crate::semantic_index::PowerProbe) -> Self {
        self.power_probe = Some(probe);
        self
    }

    /// Wire the host's on-device image text recognizer. Unset, the
    /// `image_text_recognition` capability reports `Unsupported` and image
    /// text extraction / search are refused.
    #[must_use]
    pub fn text_recognizer(mut self, recognizer: Arc<dyn TextRecognizer>) -> Self {
        self.text_recognizer = Some(recognizer);
        self
    }

    /// Build a production runtime.
    ///
    /// Requires `clipboard` and `paste` adapters — those are platform
    /// integrations whose absence would make the app silently inert
    /// (capture never fires, `paste_frontmost` always no-ops). Missing
    /// either returns `AppError::Configuration` so wiring drift surfaces
    /// at startup instead of as mysterious runtime behaviour.
    ///
    /// `ai`, `permissions`, and `socket_path` remain optional: AI falls
    /// back to a mock provider, permissions are genuinely platform-
    /// optional, and an empty socket path is meaningful for daemons that
    /// only serve in-process callers.
    ///
    /// Tests that need a runtime without real adapters should call
    /// [`Self::build_for_test`].
    pub fn build(mut self) -> std::result::Result<NagoriRuntime, AppError> {
        let clipboard = self.clipboard.take().ok_or_else(|| {
            AppError::Configuration(
                "clipboard adapter is required in production runtime".to_owned(),
            )
        })?;
        let paste = self.paste.take().ok_or_else(|| {
            AppError::Configuration("paste controller is required in production runtime".to_owned())
        })?;
        Ok(self.assemble(clipboard, paste))
    }

    /// Build a runtime suitable for tests, supplying dummy adapters
    /// (`MemoryClipboard`, `NoopPasteController`, and no AI engine)
    /// for anything the caller did not set explicitly.
    ///
    /// Production code must use [`Self::build`] so that adapter wiring
    /// gaps surface as `AppError::Configuration` instead of silently
    /// substituting in-memory stubs.
    #[must_use]
    pub fn build_for_test(mut self) -> NagoriRuntime {
        let clipboard = self
            .clipboard
            .take()
            .unwrap_or_else(|| Arc::new(MemoryClipboard::new()));
        let paste = self
            .paste
            .take()
            .unwrap_or_else(|| Arc::new(NoopPasteController));
        self.assemble(clipboard, paste)
    }

    fn assemble(
        self,
        clipboard: Arc<dyn ClipboardWriter>,
        paste: Arc<dyn PasteController>,
    ) -> NagoriRuntime {
        let (settings_tx, settings_rx) = watch::channel(AppSettings::default());
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let (external_mutations_tx, external_mutations_rx) = watch::channel(0_u64);
        let (maintenance_kick_tx, maintenance_kick_rx) = watch::channel(0_u64);
        // Headless callers (the CLI's `add` / `ai` paths, in-process
        // tests) never expose IPC, so the capability report is never
        // queried — default to `unsupported_capabilities()` rather than
        // forcing those sites to wire a value they don't need.
        // Production paths flow through `nagori-platform-native::
        // build_native_runtime`, which sets the host's real report.
        let mut capabilities = self.capabilities.unwrap_or_else(unsupported_capabilities);
        // Reconcile the AI capability with the *actually wired* engine so
        // the desktop's gate (and the capability matrix) can never claim
        // AI on a host with no backend, and lights up automatically on any
        // host that gains one — today macOS, a future runtime-configured
        // (e.g. OpenAI-compatible) provider tomorrow. This is the single
        // switch: wiring `ai_engine` is all it takes, with no per-OS edit
        // to the static report. Live model readiness stays on the separate
        // `AiAvailabilityReport` channel.
        capabilities.ai_actions = if self.ai_engine.is_some() {
            Capability::Available
        } else {
            Capability::Unsupported {
                reason: NO_AI_ENGINE_REASON.to_owned(),
            }
        };
        // Same single switch for image text recognition: the wired recognizer
        // decides, not the static per-OS report.
        capabilities.image_text_recognition = if self.text_recognizer.is_some() {
            Capability::Available
        } else {
            Capability::Unsupported {
                reason: NO_TEXT_RECOGNIZER_REASON.to_owned(),
            }
        };
        let capabilities = Arc::new(capabilities);
        NagoriRuntime {
            store: self.store,
            clipboard,
            clipboard_reader: self.clipboard_reader,
            clipboard_coordinator: ClipboardCoordinator::default(),
            paste,
            ai_engine: self.ai_engine,
            quick_runner: Arc::new(QuickActionRunner::new()),
            ai_registry: Arc::new(AiRequestRegistry::new()),
            permissions: self.permissions,
            shutdown_tx,
            shutdown_rx,
            settings_tx,
            settings_rx,
            settings_seeded: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            socket_path: Arc::new(self.socket_path.unwrap_or_default()),
            db_path: Arc::new(self.db_path.unwrap_or_default()),
            search_cache: new_shared_cache(),
            search_sessions: Arc::new(SearchSessions::default()),
            maintenance_health: MaintenanceHealth::new(),
            startup_health: StartupHealth::new(),
            capture_health: CaptureHealth::new(),
            ipc_health: IpcServerHealth::new(),
            capabilities,
            thumbnail_gate: ThumbnailGate::default(),
            update_probe: Arc::new(UpdateProbeState::default()),
            settings_write_lock: Arc::new(AsyncMutex::new(())),
            writes: TaskTracker::new(),
            semantic: Arc::new(crate::semantic_index::SemanticState::new(self.power_probe)),
            text_recognizer: self.text_recognizer,
            text_recognition_wake: Arc::new(tokio::sync::Notify::new()),
            text_recognition_gate: Arc::new(tokio::sync::RwLock::new(())),
            external_mutations_tx,
            external_mutations_rx,
            maintenance_kick_tx,
            maintenance_kick_rx,
            capture_pause_epoch: CapturePauseEpoch::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ShutdownHandle {
    tx: watch::Sender<bool>,
    rx: watch::Receiver<bool>,
}

impl ShutdownHandle {
    pub fn cancel(&self) {
        let _ = self.tx.send_replace(true);
    }

    /// Non-blocking check of whether shutdown has been signalled, for loops that
    /// poll between units of work rather than `select!`-ing on `cancelled`.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        *self.rx.borrow()
    }

    pub async fn cancelled(&mut self) {
        if *self.rx.borrow_and_update() {
            return;
        }
        loop {
            if self.rx.changed().await.is_err() {
                return;
            }
            if *self.rx.borrow_and_update() {
                return;
            }
        }
    }
}
