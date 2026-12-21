//! Commands behind the permissions window. Each checks the calling webview's
//! label on top of the capability files, and every command that changes
//! state carries the session `generation` it was issued in: a request left
//! over from an earlier showing of the window is ignored.

use serde::Deserialize;
use tauri::ipc::Channel;
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};

use super::{AssistMode, IconRect, PermissionAssist, PermissionAssistSnapshot, WINDOW_LABEL};
use crate::error::{CommandError, CommandResult};

fn require_label(window: &WebviewWindow, label: &str) -> CommandResult<()> {
    if window.label() == label {
        Ok(())
    } else {
        Err(CommandError::forbidden(format!(
            "this command is not available to the `{}` window",
            window.label()
        )))
    }
}

/// Open the permissions window. From Settings, `start` begins the assisted
/// grant right away; the palette may only bring the window up (its chip is
/// a pointer to the window, not a request to open System Settings), so
/// `start` is ignored there.
#[tauri::command]
pub async fn open_permissions_window(
    app: AppHandle,
    window: WebviewWindow,
    assist: State<'_, PermissionAssist>,
    start: bool,
) -> CommandResult<()> {
    let start = match window.label() {
        "settings" => start,
        "main" => false,
        other => {
            return Err(CommandError::forbidden(format!(
                "this command is not available to the `{other}` window"
            )));
        }
    };
    assist
        .show(&app, AssistMode::Manage, start, Some(&window))
        .await
}

/// The current snapshot; later ones arrive on `on_update`. Replaces any
/// earlier subscription.
// Async, like every command here, so none runs on the main thread: the
// session lock is never taken there (see the locking rule in `mod.rs`).
#[allow(clippy::unused_async)]
#[tauri::command]
pub async fn watch_permission_assist(
    app: AppHandle,
    window: WebviewWindow,
    assist: State<'_, PermissionAssist>,
    on_update: Channel<PermissionAssistSnapshot>,
) -> CommandResult<PermissionAssistSnapshot> {
    require_label(&window, WINDOW_LABEL)?;
    Ok(assist.watch(&app, on_update))
}

#[tauri::command]
pub async fn begin_permission_assist(
    app: AppHandle,
    window: WebviewWindow,
    assist: State<'_, PermissionAssist>,
    generation: u64,
) -> CommandResult<()> {
    require_label(&window, WINDOW_LABEL)?;
    assist.begin(&app, generation).await;
    Ok(())
}

#[tauri::command]
pub async fn recheck_permission(
    app: AppHandle,
    window: WebviewWindow,
    assist: State<'_, PermissionAssist>,
    generation: u64,
    resume: bool,
) -> CommandResult<()> {
    require_label(&window, WINDOW_LABEL)?;
    assist.recheck(&app, generation, resume).await;
    Ok(())
}

#[tauri::command]
pub async fn set_drag_source_rect(
    app: AppHandle,
    window: WebviewWindow,
    assist: State<'_, PermissionAssist>,
    generation: u64,
    rect: Option<IconRect>,
) -> CommandResult<()> {
    require_label(&window, WINDOW_LABEL)?;
    assist.set_icon_rect(&app, generation, rect).await;
    Ok(())
}

// Async so it runs off the main thread, like the docking loop it shares the
// session lock with.
#[tauri::command]
pub async fn fit_permissions_window(
    app: AppHandle,
    window: WebviewWindow,
    assist: State<'_, PermissionAssist>,
    generation: u64,
    height: f64,
) -> CommandResult<()> {
    require_label(&window, WINDOW_LABEL)?;
    assist.fit(&app, generation, height);
    Ok(())
}

/// How the user closed the window. Every way ends the same; the reason is
/// only logged.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CloseReason {
    Later,
    Done,
    Close,
}

#[tauri::command]
pub async fn close_permissions_window(
    app: AppHandle,
    window: WebviewWindow,
    assist: State<'_, PermissionAssist>,
    generation: u64,
    reason: CloseReason,
) -> CommandResult<()> {
    require_label(&window, WINDOW_LABEL)?;
    tracing::debug!(?reason, "permissions_window_closed");
    // The generation is checked inside the same transition that ends the
    // session, so a late close cannot end a newer showing.
    assist.close(&app, generation).await;
    Ok(())
}

/// Open Settings on its Shortcuts page (the welcome row's "Set shortcut…").
/// The destination is fixed.
#[allow(clippy::unused_async)]
#[tauri::command]
pub async fn open_shortcut_settings(
    app: AppHandle,
    window: WebviewWindow,
    assist: State<'_, PermissionAssist>,
    generation: u64,
) -> CommandResult<()> {
    require_label(&window, WINDOW_LABEL)?;
    if assist.current_generation() != generation {
        return Ok(());
    }
    crate::commands::show_settings_window(&app, Some(&window))?;
    let _ = app.emit_to("settings", crate::NAVIGATE_EVENT, "shortcuts");
    Ok(())
}

/// The window's own close button (and ⌘W) ends the session like the page's
/// buttons do — the session current when it was pressed, noted here without
/// the lock (this runs on the main thread) and handed to a task.
pub(crate) fn on_close_requested(app: &AppHandle) {
    let Some(generation) = app
        .try_state::<PermissionAssist>()
        .map(|assist| assist.live_generation())
    else {
        return;
    };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Some(assist) = app.try_state::<PermissionAssist>() {
            assist.close(&app, generation).await;
        }
    });
}

/// The window is gone: end its session and release what it held. Handed
/// off like the close request, to keep the main thread off the lock.
pub(crate) fn on_destroyed(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Some(assist) = app.try_state::<PermissionAssist>() {
            assist.destroyed(&app);
        }
    });
}
