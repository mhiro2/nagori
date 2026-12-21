//! The permissions window and its assisted Accessibility grant.
//!
//! One click on "Allow…" opens System Settings on the Accessibility list,
//! docks the small permissions window beside it, turns the window's app icon
//! into a drag source for the app bundle, and watches the permission until
//! the OS reports it granted. All of that state lives here, in Rust: the
//! window keeps watching while System Settings is in front (where a webview
//! poller would pause), and the page only renders the snapshots it is sent.
//!
//! The permissions webview has no event permission. Snapshots reach it over a
//! `tauri::ipc::Channel` handed in by `watch_permission_assist`, so none of
//! the app-wide broadcasts (settings, clipboard, AI output) can reach it.
//!
//! Locking rules:
//! - Nothing that waits for the main thread — a Tauri window getter,
//!   `dock_sample`, any `.await` — runs while `inner` is held. Window setters
//!   (which only post to the event loop from a worker) may.
//! - The main thread never takes `inner`: every command is async, window
//!   events hand off to a task, and the drag source's callbacks only queue
//!   notices for one consumer task, which applies them in order. So holding
//!   `inner` on a worker (even across launching System Settings) can delay
//!   other workers but never the UI.

pub(crate) mod commands;
pub(crate) mod geometry;
mod native;
mod session;

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use nagori_platform::{Capability, PermissionState};
use serde::Serialize;
use tauri::ipc::Channel;
use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, WebviewUrl, WebviewWindow};
use tokio_util::sync::CancellationToken;

use crate::dto::{AppearanceDto, LocaleDto, PlatformDto};
use crate::error::{CommandError, CommandResult};
use crate::state::AppState;
pub(crate) use native::IconRect;
pub(crate) use session::AssistMode;
use session::{AssistPhase, PermissionView, SessionState};

pub(crate) const WINDOW_LABEL: &str = "permissions";
/// Tells the palette and Settings that the permission changed, so their own
/// copies refresh. No payload.
pub(crate) const PERMISSIONS_CHANGED_EVENT: &str = "nagori://permissions_changed";

const WINDOW_WIDTH: f64 = 420.0;
const INITIAL_HEIGHT: f64 = 480.0;
const MIN_HEIGHT: f64 = 320.0;
const MAX_HEIGHT: f64 = 640.0;
const POLL_INTERVAL: Duration = Duration::from_secs(2);
const WATCH_BUDGET: Duration = Duration::from_mins(1);
/// Outer bound on one check. The macOS probe has its own 2 s limit and
/// reports `probe_timed_out` first; this only guards a wedged runtime.
const CHECK_TIMEOUT: Duration = Duration::from_secs(3);
const DOCK_TICK: Duration = Duration::from_millis(300);
/// How long to wait for System Settings' window to appear.
const DOCK_FIND_BUDGET: Duration = Duration::from_secs(10);
/// A window more than this far from where we put it was moved by hand.
const MOVE_TOLERANCE: f64 = 2.0;
/// After we move or resize the window ourselves, positions read within this
/// long may still show the old frame; they are not taken for a hand move.
const SETTLE_TIME: Duration = Duration::from_millis(500);

/// What the drag source over the icon reports. Only the macOS view
/// produces these.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) enum DragNotice {
    Began,
    Ended { accepted: bool },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PermissionAssistSnapshot {
    pub generation: u64,
    pub revision: u64,
    pub mode: AssistMode,
    pub platform: PlatformDto,
    pub permission: PermissionView,
    pub assist: AssistPhase,
    /// How this OS grants auto-paste, so the page shows the steps that
    /// apply without checking OS versions itself.
    pub grant_flow: crate::dto::PasteGrantFlowDto,
    pub docked: bool,
    pub drag_available: bool,
    pub expand_manual: bool,
    /// The palette shortcut when one is registered, for the welcome row.
    pub palette_shortcut: Option<String>,
    /// Applied before the page first paints; the window gets no settings
    /// command.
    pub locale: LocaleDto,
    pub appearance: AppearanceDto,
}

#[derive(Debug, Default)]
struct DockControl {
    pinned: Option<u32>,
    /// Where we last put the window (logical top-left).
    placed: Option<(f64, f64)>,
    on_top: bool,
    dragging: bool,
    /// Placing the window beside System Settings. Off once the user moves it
    /// by hand; the loop then only watches for System Settings closing.
    following: bool,
    /// Until when position reads may lag our own move or resize.
    settle_until: Option<Instant>,
}

impl DockControl {
    fn settling(&self) -> bool {
        self.settle_until
            .is_some_and(|until| Instant::now() < until)
    }

    fn settle(&mut self) {
        self.settle_until = Some(Instant::now() + SETTLE_TIME);
    }
}

struct Inner {
    state: SessionState,
    /// The window is showing (as far as the session goes; the OS hides it
    /// asynchronously). Decides whether `show` starts a new session.
    shown: bool,
    channel: Option<Channel<PermissionAssistSnapshot>>,
    watch: Option<CancellationToken>,
    dock: Option<CancellationToken>,
    dock_ctl: DockControl,
    icon_rect: Option<IconRect>,
}

/// The window's frame as read from Tauri, in logical points.
#[derive(Debug, Clone, Copy)]
struct Frame {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

/// Managed state behind the permissions window.
pub(crate) struct PermissionAssist {
    inner: Mutex<Inner>,
    /// The current generation, mirrored outside the lock so the main thread
    /// can note which session a window event belongs to without locking.
    live_generation: AtomicU64,
    /// Which session, and which update of it, may put the drag source up.
    drag_gate: native::DragGate,
    /// Drag notices from the native view, applied in order by one task.
    drag_notices: native::DragNotices,
    drag_notices_rx: Mutex<Option<tokio::sync::mpsc::UnboundedReceiver<(u64, DragNotice)>>>,
    /// Serialises window creation so two callers never build it twice.
    create_lock: tokio::sync::Mutex<()>,
    /// Serializes `show`'s placement and showing, so two opens racing from a
    /// hidden window cannot both place it: the second sees it shown. Never
    /// taken on the main thread.
    show_lock: tokio::sync::Mutex<()>,
    /// One permission check at a time, whoever asks.
    check_lock: tokio::sync::Mutex<()>,
}

impl PermissionAssist {
    pub(crate) fn new() -> Self {
        let (drag_notices, drag_notices_rx) = tokio::sync::mpsc::unbounded_channel();
        Self {
            inner: Mutex::new(Inner {
                state: SessionState::new(),
                shown: false,
                channel: None,
                watch: None,
                dock: None,
                dock_ctl: DockControl::default(),
                icon_rect: None,
            }),
            live_generation: AtomicU64::new(0),
            drag_gate: native::DragGate::default(),
            drag_notices,
            drag_notices_rx: Mutex::new(Some(drag_notices_rx)),
            create_lock: tokio::sync::Mutex::new(()),
            show_lock: tokio::sync::Mutex::new(()),
            check_lock: tokio::sync::Mutex::new(()),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Whether this host has a grant for the window to assist with.
    fn assists(app: &AppHandle) -> bool {
        app.try_state::<AppState>()
            .is_some_and(|state| assists_with(&state.runtime.capabilities().auto_paste))
    }

    /// Read the window's frame. Blocks on the main thread: never call it
    /// with `inner` held.
    fn read_frame(window: &WebviewWindow) -> Option<Frame> {
        let scale = window.scale_factor().ok()?;
        let position = window.outer_position().ok()?;
        let size = window.outer_size().ok()?;
        Some(Frame {
            x: f64::from(position.x) / scale,
            y: f64::from(position.y) / scale,
            width: f64::from(size.width) / scale,
            height: f64::from(size.height) / scale,
        })
    }

    /// Start the task that applies drag notices, once.
    fn ensure_drag_consumer(&self, app: &AppHandle) {
        let rx = self
            .drag_notices_rx
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        let Some(mut rx) = rx else {
            return;
        };
        let Some(mut shutdown) = app
            .try_state::<AppState>()
            .map(|state| state.runtime.shutdown_handle())
        else {
            return;
        };
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            loop {
                let next = tokio::select! {
                    () = shutdown.cancelled() => return,
                    next = rx.recv() => next,
                };
                let Some((generation, notice)) = next else {
                    return;
                };
                // Apply the notice now; the follow-up check runs on its own
                // task so the next notice (a new drag starting) is not held
                // behind it.
                if app.state::<Self>().on_drag(&app, generation, notice) {
                    let app = app.clone();
                    tauri::async_runtime::spawn(async move {
                        app.state::<Self>().check_and_apply(&app, generation).await;
                    });
                }
            }
        });
    }

    // ---- window -----------------------------------------------------------

    async fn ensure_window(&self, app: &AppHandle) -> CommandResult<WebviewWindow> {
        let _guard = self.create_lock.lock().await;
        if let Some(window) = app.get_webview_window(WINDOW_LABEL) {
            return Ok(window);
        }
        let builder = tauri::WebviewWindowBuilder::new(
            app,
            WINDOW_LABEL,
            WebviewUrl::App("index.html".into()),
        )
        .title("Nagori")
        .inner_size(WINDOW_WIDTH, INITIAL_HEIGHT)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .visible(false)
        .center();
        #[cfg(target_os = "macos")]
        let builder = builder
            .title_bar_style(tauri::TitleBarStyle::Overlay)
            .hidden_title(true);
        let window = builder.build().map_err(|err| {
            CommandError::internal(format!("the permissions window failed to open: {err}"))
        })?;
        #[cfg(target_os = "macos")]
        crate::commands::join_active_space(&window);
        Ok(window)
    }

    /// Show the window, starting a fresh session if it was hidden. With
    /// `start`, the assisted grant begins straight away, so the user does
    /// not press "Allow…" twice. `source` is the window it was opened from:
    /// a hidden window is placed on that window's display, or with none (the
    /// tray, first launch) on the display under the pointer.
    pub(crate) async fn show(
        &self,
        app: &AppHandle,
        mode: AssistMode,
        start: bool,
        source: Option<&WebviewWindow>,
    ) -> CommandResult<()> {
        if !Self::assists(app) {
            return Ok(());
        }
        self.ensure_drag_consumer(app);
        let window = self.ensure_window(app).await?;
        let _showing = self.show_lock.lock().await;
        // Placed before the session lock: the window getters wait for the
        // main thread. A window already showing (docked beside System
        // Settings, or moved by hand) stays where it is.
        #[cfg(target_os = "macos")]
        if !self.lock().shown {
            crate::commands::place_on_working_display(&window, source);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = source;
        // The session, not the window, says whether it is showing: the OS
        // hides a closed window asynchronously, so its visibility can lag.
        let (generation, stale_drag, shown) = {
            let mut inner = self.lock();
            let stale_drag = if inner.shown {
                inner.state.request_mode(mode);
                None
            } else {
                let ended = self.end_session_locked(app, &mut inner);
                // The drag into the list is the grant only before macOS 27.3;
                // there the app is added with "+", so no drag is offered.
                let drag_into_list = crate::dto::paste_grant_flow()
                    == nagori_platform::PasteGrantFlow::AccessibilityList;
                inner
                    .state
                    .start(mode, native::bundle_available() && drag_into_list);
                let generation = inner.state.generation;
                Self::spawn_watch(app, &mut inner, generation);
                self.live_generation
                    .store(inner.state.generation, Ordering::SeqCst);
                inner.shown = true;
                Some(ended)
            };
            Self::publish(app, &mut inner);
            // Posted in the same transition as the session change (the
            // setters only post), so a close cannot hide the window between
            // the two and leave it visible with no session behind it.
            let shown = window.show().and_then(|()| window.set_focus());
            (inner.state.generation, stale_drag, shown)
        };
        if let Some(ended) = stale_drag {
            native::clear_drag_source(app, ended, None);
        }
        if let Err(err) = shown {
            // The window went away under us: do not leave a session running.
            // (A window destroyed after this point ends its session through
            // the `Destroyed` event.)
            self.close(app, generation).await;
            return Err(CommandError::internal(err.to_string()));
        }
        // The always-on-top palette would sit over it; showing the window
        // ends the palette's showing like any other dismissal.
        if let Some(palette) = app.get_webview_window("main") {
            if let Some(state) = app.try_state::<AppState>() {
                state.end_palette_session();
            }
            let _ = crate::commands::hide_palette_window(&palette);
        }
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let assist = app.state::<Self>();
            if start {
                assist.begin(&app, generation).await;
            } else {
                assist.check_and_apply(&app, generation).await;
            }
        });
        Ok(())
    }

    /// First launch: show the welcome only once a check confirms that auto-paste
    /// still needs the grant. A granted host, a check that cannot tell and a
    /// host with no grant to assist with get no window.
    /// `still_wanted` is asked again once the check returns, so turning
    /// auto-paste off while it runs keeps the welcome away.
    pub(crate) async fn show_welcome_if_needed(
        &self,
        app: &AppHandle,
        still_wanted: impl Fn() -> bool + Send,
    ) {
        if self.check(app).await != PermissionView::Missing || !still_wanted() {
            return;
        }
        if let Err(err) = self.show(app, AssistMode::Welcome, false, None).await {
            tracing::warn!(error = ?err, "first_launch_welcome_failed");
        }
    }

    /// Check once so the tray's grant item matches the current permission.
    pub(crate) async fn refresh_tray(&self, app: &AppHandle) {
        self.check(app).await;
    }

    // ---- snapshots ----------------------------------------------------------

    fn build_snapshot(app: &AppHandle, state: &SessionState) -> PermissionAssistSnapshot {
        let (platform, settings, bound) = app.try_state::<AppState>().map_or_else(
            || (PlatformDto::Unsupported, None, false),
            |s| {
                (
                    s.runtime.capabilities().platform.into(),
                    Some(s.runtime.current_settings()),
                    s.palette_shortcut_bound.load(Ordering::SeqCst),
                )
            },
        );
        let settings = settings.unwrap_or_default();
        let shortcut = settings.global_hotkey.trim();
        PermissionAssistSnapshot {
            generation: state.generation,
            revision: state.revision,
            mode: state.mode,
            platform,
            permission: state.permission,
            assist: state.assist,
            grant_flow: crate::dto::paste_grant_flow().into(),
            docked: state.docked,
            drag_available: state.drag_available,
            expand_manual: state.expand_manual,
            palette_shortcut: (bound && !shortcut.is_empty()).then(|| shortcut.to_owned()),
            locale: settings.locale.into(),
            appearance: settings.appearance.into(),
        }
    }

    fn publish(app: &AppHandle, inner: &mut Inner) {
        inner.state.revision += 1;
        let snapshot = Self::build_snapshot(app, &inner.state);
        if let Some(channel) = &inner.channel {
            let _ = channel.send(snapshot);
        }
    }

    /// Subscribe the page. The channel lives as long as the webview (it is
    /// replaced when the page subscribes again), so a window that is hidden
    /// and shown again keeps receiving snapshots.
    pub(crate) fn watch(
        &self,
        app: &AppHandle,
        channel: Channel<PermissionAssistSnapshot>,
    ) -> PermissionAssistSnapshot {
        let mut inner = self.lock();
        inner.channel = Some(channel);
        Self::build_snapshot(app, &inner.state)
    }

    pub(crate) fn current_generation(&self) -> u64 {
        self.lock().state.generation
    }

    /// The current generation without taking the lock (for the main thread).
    pub(crate) fn live_generation(&self) -> u64 {
        self.live_generation.load(Ordering::SeqCst)
    }

    // ---- permission checks ----------------------------------------------------

    async fn check(&self, app: &AppHandle) -> PermissionView {
        if !Self::assists(app) {
            return PermissionView::Unavailable;
        }
        let _serial = self.check_lock.lock().await;
        let sample = crate::tray::begin_permission_sample();
        let runtime = app.state::<AppState>().runtime.clone();
        let result =
            tokio::time::timeout(CHECK_TIMEOUT, runtime.request_accessibility(false)).await;
        let view = match result {
            Ok(Ok(status)) if status.state == PermissionState::Granted => PermissionView::Granted,
            Ok(Ok(status)) if status.state == PermissionState::Limited => PermissionView::Limited,
            // The macOS probe reports its own timeout as `Denied` with this
            // code; it means "could not tell", never "not granted".
            Ok(Ok(status)) if status.reason_code.as_deref() == Some("probe_timed_out") => {
                PermissionView::Unknown
            }
            Ok(Ok(_)) => PermissionView::Missing,
            Ok(Err(err)) => {
                tracing::warn!(error = %err, "permission_assist_check_failed");
                PermissionView::Unknown
            }
            Err(_) => PermissionView::Unknown,
        };
        // The tray follows definite answers only: a check that could not
        // tell leaves its grant item as it was.
        let missing = match view {
            PermissionView::Missing => Some(true),
            PermissionView::Granted | PermissionView::Limited | PermissionView::Unavailable => {
                Some(false)
            }
            PermissionView::Checking | PermissionView::Unknown => None,
        };
        if let Some(missing) = missing {
            crate::tray::set_accessibility_missing(app, sample, missing);
        }
        view
    }

    async fn check_and_apply(&self, app: &AppHandle, generation: u64) {
        let view = self.check(app).await;
        let notify = {
            let mut inner = self.lock();
            if inner.state.generation != generation {
                return;
            }
            let before = inner.state.permission;
            let granted_now = inner.state.apply_check(view);
            if granted_now {
                // Stop following and floating, but keep watching while the
                // window shows, so a revoke turns the row back to "Allow…".
                if let Some(dock) = inner.dock.take() {
                    dock.cancel();
                }
                inner.dock_ctl.placed = None;
                Self::drop_on_top(app, &mut inner);
            }
            let changed = before != inner.state.permission;
            if changed || granted_now {
                Self::publish(app, &mut inner);
            }
            granted_now || (changed && before != PermissionView::Checking)
        };
        if notify {
            let _ = app.emit(PERMISSIONS_CHANGED_EVENT, ());
        }
        self.sync_drag_source(app).await;
    }

    // ---- the assisted grant -----------------------------------------------------

    pub(crate) async fn begin(&self, app: &AppHandle, generation: u64) {
        {
            let inner = self.lock();
            if inner.state.generation != generation
                || inner.state.is_assisting()
                || !Self::assists(app)
            {
                return;
            }
        }
        // Open System Settings only for a grant known to be missing: not when
        // it was granted meanwhile, and not when the check could not tell
        // (the page then offers "Check again" instead).
        self.check_and_apply(app, generation).await;
        // Changing the apps of a grant for chosen apps: just open the list.
        // There is no grant to wait for (the answer stays limited while apps
        // are added), so no watch or docking runs.
        let change_apps = {
            let inner = self.lock();
            if inner.state.generation != generation || !inner.state.may_open_pane() {
                return;
            }
            inner.state.permission == PermissionView::Limited
        };
        if change_apps {
            // Launched like the assisted grant: not once the window closed
            // while this waited, and a failure is shown, with the grant still
            // limited, so the user can retry or open the pane by hand.
            let Some(opened) = Self::open_pane_for(app, generation).await else {
                return;
            };
            let mut inner = self.lock();
            if inner.state.generation == generation && inner.state.change_apps_finished(opened) {
                Self::publish(app, &mut inner);
            }
            return;
        }
        {
            let mut inner = self.lock();
            if inner.state.generation != generation || !inner.state.may_open_pane() {
                return;
            }
            inner.state.begin_opening();
            Self::publish(app, &mut inner);
        }
        let opened = Self::open_pane_for(app, generation).await;
        {
            let mut inner = self.lock();
            // Closed while the pane was opening: the session is gone, start
            // nothing.
            if inner.state.generation != generation {
                return;
            }
            if opened == Some(true) {
                inner.state.pane_opened();
            } else {
                inner.state.pane_failed();
            }
            if inner.state.assist == AssistPhase::Assisting {
                Self::spawn_watch(app, &mut inner, generation);
                Self::spawn_dock(app, &mut inner, generation);
            }
            Self::publish(app, &mut inner);
        }
        self.sync_drag_source(app).await;
    }

    /// Open the Accessibility pane for session `generation` on a blocking
    /// thread. `None` when the session ended before the launch (the window
    /// closed while this waited), so System Settings never comes up after the
    /// window is gone; otherwise whether the pane opened.
    async fn open_pane_for(app: &AppHandle, generation: u64) -> Option<bool> {
        let app_for_open = app.clone();
        let opened = tauri::async_runtime::spawn_blocking(move || {
            app_for_open
                .state::<Self>()
                .launch_pane(generation, native::open_pane)
        })
        .await;
        match opened {
            Ok(None) => None,
            Ok(Some(Ok(()))) => Some(true),
            Ok(Some(Err(err))) => {
                tracing::warn!(error = %err, "permission_assist_pane_failed");
                Some(false)
            }
            Err(err) => {
                tracing::warn!(error = %err, "permission_assist_pane_task_failed");
                Some(false)
            }
        }
    }

    /// Run `open` if session `generation` is still the current one, holding
    /// the lock across it (a short fork and exec on a blocking thread;
    /// nothing waits for the main thread here), so a close cannot slip in
    /// between the check and the launch. `None` when the session had ended.
    fn launch_pane(
        &self,
        generation: u64,
        open: impl FnOnce() -> std::io::Result<()>,
    ) -> Option<std::io::Result<()>> {
        let inner = self.lock();
        (inner.state.generation == generation).then(open)
    }

    /// Check once. With `resume` ("Check again"), a watch that timed out
    /// starts again, docking included; a check on refocus only looks.
    pub(crate) async fn recheck(&self, app: &AppHandle, generation: u64, resume: bool) {
        self.check_and_apply(app, generation).await;
        if !resume {
            return;
        }
        let mut inner = self.lock();
        if inner.state.generation == generation && inner.state.resume_watch() {
            Self::spawn_watch(app, &mut inner, generation);
            Self::spawn_dock(app, &mut inner, generation);
            Self::publish(app, &mut inner);
        }
    }

    fn spawn_watch(app: &AppHandle, inner: &mut Inner, generation: u64) {
        if let Some(old) = inner.watch.take() {
            old.cancel();
        }
        let token = CancellationToken::new();
        inner.watch = Some(token.clone());
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let started = Instant::now();
            loop {
                tokio::select! {
                    () = token.cancelled() => return,
                    () = tokio::time::sleep(POLL_INTERVAL) => {}
                }
                let assist = app.state::<Self>();
                assist.check_and_apply(&app, generation).await;
                // The watch runs as long as the window shows (it also notices
                // a revoke, or a grant made in System Settings directly); only
                // the wait for a grant during an assist has a budget.
                let mut inner = assist.lock();
                if token.is_cancelled() || inner.state.generation != generation {
                    return;
                }
                if inner.state.assist != AssistPhase::Assisting
                    || inner.state.permission.is_granted()
                    || started.elapsed() < WATCH_BUDGET
                {
                    continue;
                }
                // Budget spent: stop watching and following, keep the icon
                // draggable; "Check again" resumes.
                inner.state.timed_out();
                if let Some(dock) = inner.dock.take() {
                    dock.cancel();
                }
                Self::drop_on_top(&app, &mut inner);
                inner.watch = None;
                Self::publish(&app, &mut inner);
                return;
            }
        });
    }

    fn spawn_dock(app: &AppHandle, inner: &mut Inner, generation: u64) {
        if let Some(old) = inner.dock.take() {
            old.cancel();
        }
        inner.dock_ctl = DockControl {
            dragging: inner.dock_ctl.dragging,
            following: true,
            ..DockControl::default()
        };
        let token = CancellationToken::new();
        inner.dock = Some(token.clone());
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let started = Instant::now();
            loop {
                tokio::select! {
                    () = token.cancelled() => return,
                    () = tokio::time::sleep(DOCK_TICK) => {}
                }
                let assist = app.state::<Self>();
                let pinned = assist.lock().dock_ctl.pinned;
                // Both of these wait for the main thread: no lock held.
                let Some(sample) = native::dock_sample(&app, pinned).await else {
                    return;
                };
                let Some(window) = app.get_webview_window(WINDOW_LABEL) else {
                    return;
                };
                let Some(frame) = Self::read_frame(&window) else {
                    continue;
                };
                let step =
                    assist.dock_tick(&app, &window, &token, generation, &sample, frame, started);
                if matches!(step, DockStep::Stop) {
                    return;
                }
            }
        });
    }

    /// One step of following System Settings, decided and applied under the
    /// lock (setters only post to the event loop). Size and position change
    /// only here and in `fit`.
    #[allow(clippy::too_many_arguments)]
    fn dock_tick(
        &self,
        app: &AppHandle,
        window: &WebviewWindow,
        token: &CancellationToken,
        generation: u64,
        sample: &native::DockSample,
        frame: Frame,
        started: Instant,
    ) -> DockStep {
        let mut inner = self.lock();
        // Cancellation happens under this lock, so a tick that raced a grant,
        // a timeout or a close sees it here and changes nothing.
        if token.is_cancelled() || inner.state.generation != generation {
            return DockStep::Stop;
        }
        let Some((window_id, bounds)) = sample.target else {
            if inner.dock_ctl.pinned.is_some() {
                // System Settings went away: stop following, say so.
                inner.state.pane_closed();
                Self::drop_on_top(app, &mut inner);
                inner.dock = None;
                Self::publish(app, &mut inner);
                return DockStep::Stop;
            }
            if started.elapsed() > DOCK_FIND_BUDGET {
                // Never found: carry on undocked, as an ordinary window.
                inner.dock = None;
                return DockStep::Stop;
            }
            return DockStep::Continue;
        };
        inner.dock_ctl.pinned.get_or_insert(window_id);
        if inner.dock_ctl.dragging || !inner.dock_ctl.following {
            return DockStep::Continue;
        }
        let away = inner.dock_ctl.placed.is_some_and(|placed| {
            (frame.x - placed.0).abs() > MOVE_TOLERANCE
                || (frame.y - placed.1).abs() > MOVE_TOLERANCE
        });
        if away && inner.dock_ctl.settling() {
            // Away from the spot right after a move or resize of ours: the
            // read may lag, or the user may have taken it. Do not move it
            // either way; decide once the frame has settled.
            return DockStep::Continue;
        }
        if away {
            // Moved by hand: leave it there, stop following and floating, and
            // forget the docked spot so a later resize keeps it where it is.
            // Keep watching for System Settings closing.
            inner.state.docked = false;
            inner.dock_ctl.placed = None;
            inner.dock_ctl.following = false;
            Self::drop_on_top(app, &mut inner);
            Self::publish(app, &mut inner);
            return DockStep::Continue;
        }
        match geometry::dock_origin(bounds, frame.width, frame.height, &sample.work_areas) {
            Some(origin) => {
                let off =
                    |a: (f64, f64)| (a.0 - origin.0).abs() > 0.5 || (a.1 - origin.1).abs() > 0.5;
                if inner.dock_ctl.placed.is_none_or(off) || off((frame.x, frame.y)) {
                    let _ = window.set_position(LogicalPosition::new(origin.0, origin.1));
                    inner.dock_ctl.settle();
                }
                inner.dock_ctl.placed = Some(origin);
                if !inner.state.docked {
                    inner.state.docked = true;
                    Self::publish(app, &mut inner);
                }
            }
            None => {
                // No spot that leaves the list visible: stop floating over it.
                if inner.state.docked {
                    inner.state.docked = false;
                    inner.dock_ctl.placed = None;
                    Self::publish(app, &mut inner);
                }
            }
        }
        let want_on_top = inner.state.docked && sample.ours_or_settings_in_front;
        if want_on_top != inner.dock_ctl.on_top {
            let _ = window.set_always_on_top(want_on_top);
            inner.dock_ctl.on_top = want_on_top;
        }
        DockStep::Continue
    }

    fn drop_on_top(app: &AppHandle, inner: &mut Inner) {
        if inner.dock_ctl.on_top {
            if let Some(window) = app.get_webview_window(WINDOW_LABEL) {
                let _ = window.set_always_on_top(false);
            }
            inner.dock_ctl.on_top = false;
        }
    }

    fn stop_tasks(inner: &mut Inner) {
        if let Some(token) = inner.watch.take() {
            token.cancel();
        }
        if let Some(token) = inner.dock.take() {
            token.cancel();
        }
    }

    // ---- the drag source --------------------------------------------------------

    /// A drag began or ended over the icon. Applied in order by the notice
    /// consumer (the native callback only queues), ignoring a drag that
    /// belongs to an earlier session. Returns whether to check the
    /// permission again — a drop is a good moment, accepted or not.
    pub(crate) fn on_drag(&self, app: &AppHandle, generation: u64, notice: DragNotice) -> bool {
        let mut inner = self.lock();
        if inner.state.generation != generation {
            return false;
        }
        match notice {
            DragNotice::Began => {
                inner.dock_ctl.dragging = true;
                false
            }
            DragNotice::Ended { accepted } => {
                inner.dock_ctl.dragging = false;
                inner.dock_ctl.settle();
                if inner.state.drag_ended(accepted) {
                    Self::publish(app, &mut inner);
                }
                true
            }
        }
    }

    pub(crate) async fn set_icon_rect(
        &self,
        app: &AppHandle,
        generation: u64,
        rect: Option<IconRect>,
    ) {
        {
            let mut inner = self.lock();
            if inner.state.generation != generation {
                return;
            }
            inner.icon_rect = rect.filter(IconRect::is_sane);
        }
        self.sync_drag_source(app).await;
    }

    /// Put the drag source over the icon while it should be one, remove it
    /// otherwise. The owning session is recorded first, so a placement queued
    /// on the main thread is dropped if its session has ended meanwhile.
    async fn sync_drag_source(&self, app: &AppHandle) {
        let (wanted, generation, seq) = {
            let inner = self.lock();
            let rect = inner.icon_rect.filter(|_| inner.state.wants_drag_source());
            let generation = inner.state.generation;
            let seq = self.drag_gate.seq.fetch_add(1, Ordering::SeqCst) + 1;
            self.drag_gate.owner.store(
                if rect.is_some() { generation } else { 0 },
                Ordering::SeqCst,
            );
            (rect, generation, seq)
        };
        let Some(rect) = wanted else {
            native::clear_drag_source(app, generation, Some((self.drag_gate.clone(), seq)));
            return;
        };
        let Some(window) = app.get_webview_window(WINDOW_LABEL) else {
            return;
        };
        let placed = native::place_drag_source(
            app,
            &window,
            rect,
            generation,
            seq,
            self.drag_gate.clone(),
            self.drag_notices.clone(),
        )
        .await;
        if !placed {
            let mut inner = self.lock();
            if inner.state.generation == generation
                && inner.state.drag_available
                && self.drag_gate.admits(generation, seq)
            {
                inner.state.drag_available = false;
                Self::publish(app, &mut inner);
            }
        }
    }

    // ---- size and closing --------------------------------------------------------

    /// Size the window to its content. `AppKit` keeps the bottom-left corner
    /// when the size changes, so the top-left is put back: the docked spot
    /// when there is one (so a fit never undoes a dock move), else where the
    /// window is.
    pub(crate) fn fit(&self, app: &AppHandle, generation: u64, height: f64) {
        let Some(window) = app.get_webview_window(WINDOW_LABEL) else {
            return;
        };
        if !height.is_finite() {
            return;
        }
        // Read before locking: the getters wait for the main thread.
        let frame = Self::read_frame(&window);
        let mut inner = self.lock();
        if inner.state.generation != generation || inner.dock_ctl.dragging {
            return;
        }
        let height = height.clamp(MIN_HEIGHT, MAX_HEIGHT);
        let current = frame.map(|f| (f.x, f.y));
        // The docked spot applies only while still following and the window
        // is still there; otherwise keep it where it is. A window found away
        // from the spot was moved by hand: stop following, as a tick would.
        let near = |spot: (f64, f64), at: (f64, f64)| {
            (at.0 - spot.0).abs() <= MOVE_TOLERANCE && (at.1 - spot.1).abs() <= MOVE_TOLERANCE
        };
        let top_left = match (inner.dock_ctl.placed, current) {
            (Some(spot), Some(at)) if inner.dock_ctl.following && near(spot, at) => Some(spot),
            // Right after our own move the read may still show the old
            // frame: trust the spot we just set. (A hand move made within
            // that moment is put back once; accepted as a known limit.)
            (Some(spot), Some(_)) if inner.dock_ctl.following && inner.dock_ctl.settling() => {
                Some(spot)
            }
            (Some(_), _) => {
                inner.dock_ctl.following = false;
                inner.dock_ctl.placed = None;
                inner.state.docked = false;
                Self::drop_on_top(app, &mut inner);
                Self::publish(app, &mut inner);
                current
            }
            (None, at) => at,
        };
        let _ = window.set_size(LogicalSize::new(WINDOW_WIDTH, height));
        if let Some((x, y)) = top_left {
            let _ = window.set_position(LogicalPosition::new(x, y));
        }
        inner.dock_ctl.settle();
    }

    /// Stop everything the current session started and invalidate it, so
    /// anything still in flight for it (a probe, the pane opening, a queued
    /// placement) is dropped. Returns the ended generation, whose drag source
    /// the caller removes once the lock is released.
    fn end_session_locked(&self, app: &AppHandle, inner: &mut Inner) -> u64 {
        let ended = inner.state.generation;
        Self::stop_tasks(inner);
        Self::drop_on_top(app, inner);
        inner.state.end();
        inner.state.invalidate();
        self.live_generation
            .store(inner.state.generation, Ordering::SeqCst);
        inner.dock_ctl = DockControl::default();
        inner.icon_rect = None;
        // Retire any placement still queued for the ended session.
        self.drag_gate.owner.store(0, Ordering::SeqCst);
        self.drag_gate.seq.fetch_add(1, Ordering::SeqCst);
        Self::publish(app, inner);
        ended
    }

    /// The user closed the window (a page button with its `generation`, or
    /// the window's own close button with the generation current when it was
    /// pressed). A request for an earlier showing is ignored. Hides the
    /// window; closing a welcome records that it was seen, and a failure to
    /// save that is only logged.
    pub(crate) async fn close(&self, app: &AppHandle, generation: u64) {
        let (ended, welcome) = {
            let mut inner = self.lock();
            if inner.state.generation != generation {
                return;
            }
            let welcome = inner.state.mode == AssistMode::Welcome;
            let ended = self.end_session_locked(app, &mut inner);
            inner.shown = false;
            // Hidden in the same transition, so a `show` that follows sees a
            // hidden window and starts afresh. (The setter only posts.)
            if let Some(window) = app.get_webview_window(WINDOW_LABEL) {
                let _ = window.hide();
            }
            (ended, welcome)
        };
        native::clear_drag_source(app, ended, None);
        if welcome
            && let Some(state) = app.try_state::<AppState>()
            && let Err(err) = state.runtime.dismiss_onboarding().await
        {
            tracing::warn!(error = %err, "onboarding_dismiss_persist_failed");
        }
    }

    /// The window was destroyed: end the session and drop the channel to its
    /// webview.
    pub(crate) fn destroyed(&self, app: &AppHandle) {
        let ended = {
            let mut inner = self.lock();
            let ended = self.end_session_locked(app, &mut inner);
            inner.shown = false;
            inner.channel = None;
            ended
        };
        native::clear_drag_source(app, ended, None);
    }
}

/// The window assists with one thing: the macOS Accessibility grant. Linux
/// auto-paste waits on installing the `wtype` helper, which Settings explains
/// on the auto-paste row; Windows needs nothing.
pub(crate) const fn assists_with(auto_paste: &Capability) -> bool {
    matches!(auto_paste, Capability::RequiresPermission { .. })
}

enum DockStep {
    Continue,
    Stop,
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use nagori_platform::{Capability, PermissionKind};

    use super::{PermissionAssist, assists_with};

    #[test]
    fn the_pane_is_not_launched_for_a_session_closed_while_it_waited() {
        let assist = PermissionAssist::new();
        let generation = {
            let mut inner = assist.lock();
            inner.state.start(super::AssistMode::Manage, false);
            inner.state.generation
        };
        // The window closes while the launch waits for a blocking thread.
        assist.lock().state.invalidate();
        let launched = Cell::new(false);
        let opened = assist.launch_pane(generation, || {
            launched.set(true);
            Ok(())
        });
        assert!(opened.is_none());
        assert!(!launched.get());
    }

    #[test]
    fn the_pane_is_launched_for_the_current_session_and_its_failure_returned() {
        let assist = PermissionAssist::new();
        let generation = {
            let mut inner = assist.lock();
            inner.state.start(super::AssistMode::Manage, false);
            inner.state.generation
        };
        let opened = assist.launch_pane(generation, || Err(std::io::Error::other("no pane")));
        assert!(matches!(opened, Some(Err(_))));
    }

    #[test]
    fn only_the_macos_accessibility_grant_is_assisted() {
        // macOS: auto-paste waits on the Accessibility grant.
        assert!(assists_with(&Capability::RequiresPermission {
            permission: PermissionKind::Accessibility,
            message: String::new(),
        }));
        // Linux (Wayland): installing `wtype` is not a grant; Settings
        // explains it on the auto-paste row.
        assert!(!assists_with(&Capability::RequiresExternalTool {
            tool: "wtype".to_owned(),
            install_hint: None,
        }));
        // Windows and hosts without auto-paste: nothing to assist with.
        assert!(!assists_with(&Capability::Available));
        assert!(!assists_with(&Capability::Unsupported {
            reason: String::new(),
        }));
        assert!(!assists_with(&Capability::Experimental {
            message: String::new(),
        }));
    }
}
