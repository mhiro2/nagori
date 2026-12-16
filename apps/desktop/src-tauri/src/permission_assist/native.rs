//! Main-thread hops into `nagori_platform_macos::permission_assist`, with
//! inert stand-ins elsewhere (only macOS ever starts an assisted grant).

use tauri::{AppHandle, WebviewWindow};

use super::geometry::Rect;

/// One look at the screen for the docking loop. Only produced on macOS.
#[derive(Debug, Clone)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) struct DockSample {
    /// System Settings' window id and bounds, when it is on screen.
    pub target: Option<(u32, Rect)>,
    pub work_areas: Vec<Rect>,
    /// System Settings or Nagori is in front.
    pub ours_or_settings_in_front: bool,
}

/// The icon's rectangle in CSS pixels from the top-left of the page.
#[derive(Debug, Clone, Copy, PartialEq, serde::Deserialize)]
pub(crate) struct IconRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl IconRect {
    /// Reject what no layout produces, before it reaches `AppKit`.
    pub(crate) fn is_sane(&self) -> bool {
        let finite = [self.x, self.y, self.width, self.height]
            .iter()
            .all(|v| v.is_finite());
        finite
            && (0.0..=4096.0).contains(&self.x)
            && (0.0..=4096.0).contains(&self.y)
            && (1.0..=512.0).contains(&self.width)
            && (1.0..=512.0).contains(&self.height)
    }
}

/// Who may put the drag source up: the owning session (0: none) and the
/// sequence number of the latest update. A main-thread placement or clear
/// checks both when it finally runs, so an update queued earlier — from an
/// ended session or superseded within the same one — changes nothing.
#[derive(Debug, Clone, Default)]
pub(crate) struct DragGate {
    pub owner: std::sync::Arc<std::sync::atomic::AtomicU64>,
    pub seq: std::sync::Arc<std::sync::atomic::AtomicU64>,
}

impl DragGate {
    pub(crate) fn admits(&self, generation: u64, seq: u64) -> bool {
        use std::sync::atomic::Ordering;
        self.owner.load(Ordering::SeqCst) == generation && self.seq.load(Ordering::SeqCst) == seq
    }

    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn is_latest(&self, seq: u64) -> bool {
        self.seq.load(std::sync::atomic::Ordering::SeqCst) == seq
    }
}

/// Drag notices, tagged with the session that placed the view, delivered in
/// order to one consumer task.
pub(crate) type DragNotices =
    tokio::sync::mpsc::UnboundedSender<(u64, crate::permission_assist::DragNotice)>;

#[cfg(target_os = "macos")]
mod imp {
    use nagori_platform_macos::permission_assist as pa;
    use tauri::{AppHandle, WebviewWindow};

    use super::{DockSample, DragGate, DragNotices, IconRect, Rect};
    use crate::permission_assist::DragNotice;

    const fn to_rect(r: pa::GlobalRect) -> Rect {
        Rect {
            x: r.x,
            y: r.y,
            width: r.width,
            height: r.height,
        }
    }

    pub(crate) async fn dock_sample(app: &AppHandle, pinned: Option<u32>) -> Option<DockSample> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        app.run_on_main_thread(move || {
            let Some(mtm) = pa::MainThread::new() else {
                return;
            };
            let target =
                pa::find_system_settings_window(pinned).map(|w| (w.window_id, to_rect(w.bounds)));
            let work_areas = pa::screen_work_areas(mtm)
                .into_iter()
                .map(to_rect)
                .collect();
            let own_pid = i32::try_from(std::process::id()).unwrap_or(-1);
            let ours_or_settings_in_front = pa::frontmost_app().is_some_and(|(bundle, pid)| {
                pid == own_pid || pa::is_system_settings(bundle.as_deref())
            });
            let _ = tx.send(DockSample {
                target,
                work_areas,
                ours_or_settings_in_front,
            });
        })
        .ok()?;
        rx.await.ok()
    }

    pub(crate) fn bundle_available() -> bool {
        pa::running_app_bundle().is_some()
    }

    pub(crate) fn open_pane() -> std::io::Result<()> {
        pa::open_accessibility_pane()
    }

    /// Place (or move) the drag source over the icon for session
    /// `generation`. The placement runs only if that session still owns the
    /// drag source when the main thread gets to it. Resolves to `false` when
    /// it could not be placed.
    pub(crate) async fn place_drag_source(
        app: &AppHandle,
        window: &WebviewWindow,
        rect: IconRect,
        generation: u64,
        seq: u64,
        gate: DragGate,
        notices: DragNotices,
    ) -> bool {
        let Some(bundle) = pa::running_app_bundle() else {
            return false;
        };
        let (tx, rx) = tokio::sync::oneshot::channel();
        let window = window.clone();
        let scheduled = app.run_on_main_thread(move || {
            if !gate.admits(generation, seq) {
                // Superseded while queued; report "placed" so the caller does
                // not mark the drag as unavailable.
                let _ = tx.send(true);
                return;
            }
            let Some(mtm) = pa::MainThread::new() else {
                let _ = tx.send(false);
                return;
            };
            let Ok(ns_window) = window.ns_window() else {
                let _ = tx.send(false);
                return;
            };
            // Called on the main thread: only queue the notice; one task
            // applies them in order, off the main thread.
            let on_event = Box::new(move |event: pa::DragEvent| {
                let notice = match event {
                    pa::DragEvent::Began => DragNotice::Began,
                    pa::DragEvent::Ended { accepted } => DragNotice::Ended { accepted },
                };
                let _ = notices.send((generation, notice));
            });
            let rect = pa::ContentRect {
                x: rect.x,
                y: rect.y,
                width: rect.width,
                height: rect.height,
            };
            // SAFETY: `ns_window` is Tauri's `NSWindow *` for a window that is
            // alive (we hold its handle), and this closure runs on the main
            // thread, as `mtm` proves.
            #[allow(unsafe_code)]
            let placed = unsafe {
                pa::place_drag_source(mtm, ns_window, &bundle, rect, generation, on_event)
            };
            let _ = tx.send(placed);
        });
        if scheduled.is_err() {
            return false;
        }
        rx.await.unwrap_or(false)
    }

    /// Remove the drag source session `generation` placed, if it is still
    /// up — and, with `latest`, only if no newer update came since.
    pub(crate) fn clear_drag_source(
        app: &AppHandle,
        generation: u64,
        latest: Option<(DragGate, u64)>,
    ) {
        let _ = app.run_on_main_thread(move || {
            if latest.is_some_and(|(gate, seq)| !gate.is_latest(seq)) {
                return;
            }
            if let Some(mtm) = pa::MainThread::new() {
                pa::clear_drag_source(mtm, generation);
            }
        });
    }
}

/// The inert implementation used off macOS. Compiled everywhere (and
/// checked against the macOS one below), so a signature drift fails the
/// macOS build instead of surfacing only in a Linux or Windows CI job.
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod stub {
    use tauri::{AppHandle, WebviewWindow};

    use super::{DockSample, DragGate, DragNotices, IconRect};

    #[allow(clippy::unused_async)]
    pub(crate) async fn dock_sample(_app: &AppHandle, _pinned: Option<u32>) -> Option<DockSample> {
        None
    }

    pub(crate) const fn bundle_available() -> bool {
        false
    }

    pub(crate) fn open_pane() -> std::io::Result<()> {
        Err(std::io::Error::other(
            "the Accessibility pane exists only on macOS",
        ))
    }

    #[allow(clippy::unused_async, clippy::needless_pass_by_value)]
    pub(crate) async fn place_drag_source(
        _app: &AppHandle,
        _window: &WebviewWindow,
        _rect: IconRect,
        _generation: u64,
        _seq: u64,
        _gate: DragGate,
        _notices: DragNotices,
    ) -> bool {
        false
    }

    #[allow(clippy::needless_pass_by_value)]
    pub(crate) fn clear_drag_source(
        _app: &AppHandle,
        _generation: u64,
        _latest: Option<(DragGate, u64)>,
    ) {
    }
}

#[cfg(not(target_os = "macos"))]
use stub as imp;

/// Never called: makes the compiler check that `stub` accepts exactly the
/// calls made to the macOS implementation.
#[cfg(target_os = "macos")]
#[allow(dead_code, clippy::let_underscore_future)]
fn stub_matches_macos(
    app: &AppHandle,
    window: &WebviewWindow,
    rect: IconRect,
    gate: &DragGate,
    notices: &DragNotices,
) {
    let _ = stub::dock_sample(app, None);
    let _ = imp::dock_sample(app, None);
    let _: bool = stub::bundle_available() || imp::bundle_available();
    let _ = stub::open_pane().or_else(|_| imp::open_pane());
    let _ = stub::place_drag_source(app, window, rect, 0, 0, gate.clone(), notices.clone());
    let _ = imp::place_drag_source(app, window, rect, 0, 0, gate.clone(), notices.clone());
    stub::clear_drag_source(app, 0, Some((gate.clone(), 0)));
    imp::clear_drag_source(app, 0, Some((gate.clone(), 0)));
}

pub(crate) async fn dock_sample(app: &AppHandle, pinned: Option<u32>) -> Option<DockSample> {
    imp::dock_sample(app, pinned).await
}

// Only the macOS implementation does real work; off macOS this forwards to a
// `const fn` stub, which clippy would otherwise ask to make const here too.
#[cfg_attr(not(target_os = "macos"), allow(clippy::missing_const_for_fn))]
pub(crate) fn bundle_available() -> bool {
    imp::bundle_available()
}

pub(crate) fn open_pane() -> std::io::Result<()> {
    imp::open_pane()
}

/// Boxed as `Send`, which keeps the future's type nameable for the callers
/// that await it from spawned tasks.
pub(crate) fn place_drag_source(
    app: &AppHandle,
    window: &WebviewWindow,
    rect: IconRect,
    generation: u64,
    seq: u64,
    gate: DragGate,
    notices: DragNotices,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send>> {
    let app = app.clone();
    let window = window.clone();
    Box::pin(async move {
        imp::place_drag_source(&app, &window, rect, generation, seq, gate, notices).await
    })
}

/// Remove session `generation`'s drag source. With `latest`, skip it if a
/// newer update for the same session came in meanwhile.
pub(crate) fn clear_drag_source(app: &AppHandle, generation: u64, latest: Option<(DragGate, u64)>) {
    imp::clear_drag_source(app, generation, latest);
}
