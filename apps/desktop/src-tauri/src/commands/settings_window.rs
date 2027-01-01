//! The Settings window, which exists only while it is used.
//!
//! Its page takes about as much memory as the rest of the shell, for a window
//! most sessions never open. It is created on first use and destroyed a while
//! after it was closed: the delay lets a debounced save or its retry finish,
//! and keeps reopening instant.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tauri::webview::PageLoadEvent;
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow,
};
use tokio::sync::Notify;

use super::hide_palette_window;
use super::updater::update_install_in_flight;
use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

pub(crate) const LABEL: &str = "settings";

/// How long a closed window is kept.
const KEEP_CLOSED: Duration = Duration::from_mins(1);

/// How long to wait for a new page before showing the window regardless.
const LOAD_TIMEOUT: Duration = Duration::from_secs(3);

type Frame = (PhysicalPosition<i32>, PhysicalSize<u32>);

#[derive(Debug, Default)]
pub struct SettingsWindow {
    /// Held while the window is created or destroyed, so an opening gets either
    /// a live window or a new one.
    lifecycle: tokio::sync::Mutex<()>,
    /// Counts openings, so a close can tell that it was followed by another.
    openings: AtomicU64,
    /// Where the destroyed window was.
    frame: Mutex<Option<Frame>>,
}

impl SettingsWindow {
    /// The window, with its page loaded and told to show `page`.
    async fn ensure(&self, app: &AppHandle, page: Option<&str>) -> CommandResult<WebviewWindow> {
        let _lifecycle = self.lifecycle.lock().await;
        self.openings.fetch_add(1, Ordering::SeqCst);
        if let Some(window) = app.get_webview_window(LABEL) {
            if let Some(page) = page {
                // Scoped to this window: the palette reads the same event as
                // a view name.
                let _ = app.emit_to(LABEL, crate::NAVIGATE_EVENT, page);
            }
            return Ok(window);
        }
        self.create(app, page).await
    }

    async fn create(&self, app: &AppHandle, page: Option<&str>) -> CommandResult<WebviewWindow> {
        let mut config = app
            .config()
            .app
            .windows
            .iter()
            .find(|window| window.label == LABEL)
            .cloned()
            .ok_or_else(|| CommandError::internal("the settings window is not configured"))?;
        config.url = WebviewUrl::App(page_url(page).into());

        let loaded = Arc::new(Notify::new());
        let on_loaded = loaded.clone();
        let window = tauri::WebviewWindowBuilder::from_config(app, &config)
            .map(|builder| {
                builder.on_page_load(move |_, payload| {
                    if payload.event() == PageLoadEvent::Finished {
                        on_loaded.notify_one();
                    }
                })
            })
            .and_then(tauri::WebviewWindowBuilder::build)
            .map_err(|err| {
                CommandError::internal(format!("the settings window failed to open: {err}"))
            })?;
        #[cfg(target_os = "macos")]
        super::join_active_space(&window);
        let frame = *self.frame.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((position, size)) = frame {
            let _ = window.set_position(position);
            let _ = window.set_size(size);
        }
        // Shown once it has something to show, not as an empty frame.
        if tokio::time::timeout(LOAD_TIMEOUT, loaded.notified())
            .await
            .is_err()
        {
            tracing::warn!("settings_page_load_timed_out");
        }
        Ok(window)
    }

    /// Destroy the window unless it was opened again since `opening`.
    /// Returns false to be asked again later.
    async fn release(&self, app: &AppHandle, opening: u64) -> bool {
        let _lifecycle = self.lifecycle.lock().await;
        if self.openings.load(Ordering::SeqCst) != opening {
            return true;
        }
        let Some(window) = app.get_webview_window(LABEL) else {
            return true;
        };
        // Opened while it was being closed: the close counted that opening as
        // its own.
        if window.is_visible().unwrap_or(false) {
            return true;
        }
        // The page shows the progress of an update and how it ended.
        if update_install_in_flight() {
            return false;
        }
        if let (Ok(position), Ok(size)) = (window.outer_position(), window.inner_size()) {
            *self.frame.lock().unwrap_or_else(PoisonError::into_inner) = Some((position, size));
        }
        if let Err(err) = window.destroy() {
            tracing::warn!(error = %err, "settings_window_destroy_failed");
            return true;
        }
        drop(window);
        // The label stays taken until the event loop has handled it, and an
        // opening must not be given the window that is on its way out.
        while app.get_webview_window(LABEL).is_some() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        true
    }
}

/// The page is in the URL because a new window has no listener yet. Page names
/// are lowercase words; anything else is left out rather than escaped.
fn page_url(page: Option<&str>) -> String {
    page.filter(|page| page.bytes().all(|byte| byte.is_ascii_lowercase()))
        .map_or_else(
            || "index.html".to_owned(),
            |page| format!("index.html?page={page}"),
        )
}

/// Show Settings on the display the user works on (see
/// `place_on_working_display`) — placed before it is ordered front, so it
/// never flashes on the old display or Space — then end the palette's
/// showing. `source` is the window it was opened from, `None` from the tray.
/// `page` is a `SettingsView` page name.
///
/// Async because creating a window from a synchronous command or a menu
/// handler deadlocks on Windows.
pub(crate) async fn show(
    app: &AppHandle,
    source: Option<&WebviewWindow>,
    page: Option<&str>,
) -> CommandResult<()> {
    let target = app.state::<SettingsWindow>().ensure(app, page).await?;
    #[cfg(not(target_os = "macos"))]
    let _ = source;
    #[cfg(target_os = "macos")]
    super::place_on_working_display(&target, source);
    target
        .show()
        .and_then(|()| target.unminimize())
        .and_then(|()| target.set_focus())
        .map_err(|err| CommandError::internal(err.to_string()))?;
    if let Some(palette) = app.get_webview_window("main") {
        // Hiding the palette here ends its showing like any other dismissal.
        if let Some(state) = app.try_state::<AppState>() {
            state.end_palette_session();
        }
        let _ = hide_palette_window(&palette);
    }
    Ok(())
}

/// Hide the window and let go of it after [`KEEP_CLOSED`].
pub(crate) fn close(app: &AppHandle) -> CommandResult<()> {
    let Some(window) = app.get_webview_window(LABEL) else {
        return Ok(());
    };
    window
        .hide()
        .map_err(|err| CommandError::internal(err.to_string()))?;
    let opening = app
        .state::<SettingsWindow>()
        .openings
        .load(Ordering::SeqCst);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(KEEP_CLOSED).await;
            if app.state::<SettingsWindow>().release(&app, opening).await {
                return;
            }
        }
    });
    Ok(())
}

#[tauri::command]
pub async fn open_settings(window: WebviewWindow, route: Option<String>) -> CommandResult<()> {
    show(window.app_handle(), Some(&window), route.as_deref()).await
}

#[allow(clippy::needless_pass_by_value)]
#[tauri::command]
pub fn close_settings(window: WebviewWindow) -> CommandResult<()> {
    close(window.app_handle())
}

#[cfg(test)]
mod tests {
    use super::{LABEL, page_url};

    #[test]
    fn a_new_window_gets_its_page_in_the_url() {
        assert_eq!(page_url(None), "index.html");
        assert_eq!(page_url(Some("privacy")), "index.html?page=privacy");
        assert_eq!(page_url(Some("privacy&x=1")), "index.html");
    }

    #[test]
    fn the_window_is_configured_but_not_created_at_launch() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
        let window = config["app"]["windows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|window| window["label"] == LABEL)
            .unwrap();
        assert_eq!(window["create"], false);
        assert_eq!(window["visible"], false);
    }
}
