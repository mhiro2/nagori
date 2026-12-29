mod app_icon;
mod commands;
mod dto;
mod error;
mod fallback;
mod hotkey;
mod image_scheme;
mod permission_assist;
mod startup;
mod state;
mod tray;

use hotkey::{
    HotkeyFailureKind, clear_and_notify_hotkey_failure, reconcile_cached_hotkey_failures,
    record_and_emit_hotkey_failure, register_primary_hotkey, register_secondary_hotkeys,
};
use nagori_core::SecondaryHotkeyAction;
use state::AppState;
use tauri::Manager;

/// Event name emitted when an auto-paste path fails after the originating
/// window has already been hidden. The frontend subscribes via
/// `TAURI_EVENTS.pasteFailed` (App.svelte renders a toast). Keep in
/// lockstep with the frontend constant in `lib/tauri.ts`.
pub(crate) const PASTE_FAILED_EVENT: &str = "nagori://paste_failed";

/// Event emitted after the capture loop stores a new clipboard entry.
/// The palette subscribes via `TAURI_EVENTS.clipboardChanged` and refreshes
/// the active result set so a visible window does not wait for another
/// user-driven query/filter change before showing the newest row.
pub(crate) const CLIPBOARD_CHANGED_EVENT: &str = "nagori://clipboard_changed";
/// Asks the palette to run its clear-history flow — i.e. show the confirmation
/// dialog. Emitted by the tray item, which has no confirmation surface of its
/// own; the palette owns the dialog so the tray and the in-palette shortcut
/// cannot drift on what the user is asked.
pub(crate) const CLEAR_HISTORY_REQUESTED_EVENT: &str = "nagori://clear_history_requested";

/// Event emitted when the capture loop *drops* a copy the built-in secret
/// policy refuses to store (an OTP-shaped / fully-redacted body under the
/// default `store_redacted`, or `secret_handling = block`). The palette
/// subscribes via `TAURI_EVENTS.captureSkipped` and leaves a dismissible
/// `StatusBar` chip so the user learns their copy was NOT saved. Payload:
/// `{ kind: "secret_redacted_dropped" | "secret_blocked", reasons: string[] }`
/// where `reasons` are `SensitivityReason::token()` values. Keep the literal
/// in lockstep with `TAURI_EVENTS.captureSkipped` in `lib/tauri.ts`.
pub(crate) const CAPTURE_SKIPPED_EVENT: &str = "nagori://capture_skipped";

/// Event name emitted after every persisted settings change. The payload
/// is the full `AppSettingsDto`. The Settings view subscribes via
/// `TAURI_EVENTS.settingsChanged` so an external mutation (the tray's
/// "Pause capture" toggle, another window, an IPC client) merges into the
/// in-memory view instead of being silently clobbered by the next
/// full-snapshot autosave. Keep the literal in lockstep with
/// `TAURI_EVENTS.settingsChanged` in `lib/tauri.ts`.
const SETTINGS_CHANGED_EVENT: &str = "nagori://settings_changed";

/// Emitted when the palette shortcut becomes bound or unbound. Payload:
/// `{ "bound": bool }`. Settings uses it to lock the tray toggle while the tray
/// is the only way back into the app.
const PALETTE_SHORTCUT_CHANGED_EVENT: &str = "nagori://palette_shortcut_changed";

/// Event used to hand the Settings webview an initial page after
/// `open_settings` shows the window. Payload is a `SettingsView` page name
/// (e.g. `"privacy"` from the palette's notice chip, `"shortcuts"` from the
/// permissions window); the `SettingsView` subscribes via
/// `TAURI_EVENTS.navigate` and switches to it. Keep the literal in lockstep
/// with `TAURI_EVENTS.navigate` in `lib/tauri.ts`.
pub(crate) const NAVIGATE_EVENT: &str = "nagori://navigate";

/// Sent to the palette webview whenever the native code hides its window.
/// The webview's own `blur` cannot tell a hide from focus moving to another
/// app, and a palette kept open ignores that blur, so this is how it learns
/// to stop reading previews until it is shown again. No payload. Keep the
/// literal in lockstep with `TAURI_EVENTS.paletteHidden` in `lib/tauri.ts`.
pub(crate) const PALETTE_HIDDEN_EVENT: &str = "nagori://palette_hidden";

/// Sent to the palette webview in the compact layout when the pointer moves
/// onto what the palette painted or off it. Off it the window lets the pointer
/// through and so hears nothing of it. Payload: `bool`, whether it is on. Keep
/// the literal in lockstep with `TAURI_EVENTS.palettePointer`.
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub(crate) const PALETTE_POINTER_EVENT: &str = "nagori://palette_pointer";

/// Sent to the palette webview in the compact layout when its window moved, so
/// it looks again at the room around the list. No payload. Keep the literal in
/// lockstep with `TAURI_EVENTS.paletteMoved`.
pub(crate) const PALETTE_MOVED_EVENT: &str = "nagori://palette_moved";

#[cfg_attr(mobile, tauri::mobile_entry_point)]
#[allow(clippy::too_many_lines)]
// `generate_context!` embeds the (now per-command) ACL manifest and inlines a
// large initializer closure; with the app-command permission table declared in
// `build.rs` it trips `large_stack_frames`. The closure runs once at startup on
// the main thread, so the one-time frame size is not a concern.
#[allow(clippy::large_stack_frames)]
pub fn run() {
    nagori_core::panic_report::install_hook();
    let builder = tauri::Builder::default()
        .manage(permission_assist::PermissionAssist::new())
        // The sole log sink for this binary: it captures `log`-crate records,
        // and `tracing` events reach it via the `tracing/log` bridge (enabled
        // in Cargo.toml) since no `tracing` subscriber is installed here. That
        // is what keeps the desktop and embedded-daemon `tracing` diagnostics
        // (capture_skipped, command_error, …) out of the void.
        //
        // Keep our own `nagori_*` crates at Debug so the capture / maintenance
        // / command diagnostics stay captured, while dropping everything else
        // below Info: dependency crates (wry / hyper / reqwest / …) reach `log`
        // through the same bridge and would otherwise spill their trace/debug
        // into the bounded log file (the builder defaults to Trace for all
        // targets). `level_for` can't express this — fern matches module
        // targets on `::` boundaries, so `"nagori"` would not match the
        // underscore-named `nagori_core` / `nagori_desktop` / `nagori_daemon`
        // targets — so a target-prefix filter does the gating. The default
        // level stays at Debug so our crates' debug records clear the level
        // gate before the filter runs.
        .plugin(
            tauri_plugin_log::Builder::default()
                .level(tauri_plugin_log::log::LevelFilter::Debug)
                .filter(|metadata| {
                    metadata.target().starts_with("nagori")
                        || metadata.level() <= tauri_plugin_log::log::Level::Info
                })
                .build(),
        )
        .plugin(tauri_plugin_notification::init())
        // Per-shortcut handlers attach in `spawn_settings_subscribers`
        // (primary palette toggle and `register_secondary_hotkeys`) so
        // each accelerator only fires its own callback. Registering a
        // global `with_handler` here would additionally run the palette
        // toggle for *every* shortcut, hijacking secondary hotkeys.
        // The plugin uses `RegisterHotKey` on Windows and the X11
        // `XGrabKey` backend on Linux (via the upstream `global-hotkey`
        // crate). There is no XDG global-shortcut portal path in the
        // current upstream, so Wayland-only sessions register against
        // XWayland if present and fail outright otherwise. Failed
        // registrations surface via `nagori://hotkey_register_failed`
        // so the UI can prompt the user to fall back to the in-app
        // open button rather than leaving the feature silently
        // disabled.
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(autostart_plugin())
        // Updater plugin reads `plugins.updater.endpoints` and the
        // bundled signing pubkey from `tauri.conf.json`. `release.yaml`
        // builds `.app`/`.dmg` (macOS), NSIS `.exe` (Windows) and `deb`
        // + `AppImage` (Linux) bundles, and `bundle.createUpdaterArtifacts`
        // emits the signed `.tar.gz`/`.zip`/`AppImage.tar.gz` siblings
        // that `latest.json` references. The startup probe and the
        // manual `commands::check_for_updates` run on every OS;
        // whether the discovered update can be installed in place is
        // reported via `UpdateInfoDto::download_supported` so the UI
        // can fall back to the GitHub release link for `deb` users.
        .plugin(tauri_plugin_updater::Builder::new().build())
        .register_asynchronous_uri_scheme_protocol(
            "nagori-image",
            image_scheme::dispatch_image_request,
        );

    builder
        .setup(|app| {
            // Wipe any plaintext Quick Look preview temp files left by a
            // previous run before anything else. These are an ephemeral cache
            // (`preview_entry` regenerates them on demand), so clearing them
            // unconditionally at launch means a crashed / force-quit session
            // never leaves a previewed `Public` body lingering in `/tmp`.
            commands::purge_preview_temp_dir();

            #[cfg(target_os = "macos")]
            if let Some(settings) = app.get_webview_window("settings") {
                commands::join_active_space(&settings);
            }

            let state = match AppState::try_new() {
                Ok(state) => state,
                Err(err) => {
                    // The stderr/log lines stay so launchd / login items
                    // and `journalctl` keep seeing the failure; the
                    // fallback window then surfaces the same message in
                    // a GUI surface for users who never see the
                    // terminal output (the only path a clipboard
                    // manager normally has to its operator).
                    tracing::error!(error = %err, "startup_failed");
                    eprintln!("nagori: failed to start: {err}");
                    match fallback::show_startup_fallback_window(app.handle(), &err.to_string()) {
                        Ok(()) => {
                            // Keep the app alive so the event loop can
                            // render the fallback window. `AppState` is
                            // intentionally left unmanaged: every
                            // command's `State<'_, AppState>` extractor
                            // will reject, and `on_run_event` exits the
                            // process when the user closes the fallback
                            // window. Skipping the rest of setup keeps
                            // tray / background tasks / shortcuts from
                            // panicking against the missing state.
                            return Ok(());
                        }
                        Err(win_err) => {
                            tracing::warn!(
                                error = %win_err,
                                "startup_fallback_window_failed",
                            );
                            return Err(Box::new(err));
                        }
                    }
                }
            };
            app.manage(state);
            app.state::<AppState>()
                .spawn_background_tasks(app.handle().clone());
            spawn_exit_on_runtime_shutdown(app.handle());

            // A palette kept open pastes into the app the user was in last;
            // follow activations as they happen so a quick switch and return
            // is never missed. On macOS registered on the main thread, where
            // the notifications arrive; Windows runs its hook on a thread of
            // its own.
            #[cfg(target_os = "macos")]
            {
                let handle = app.handle().clone();
                nagori_platform_macos::observe_app_activations(move |activated| {
                    if let Some(state) = handle.try_state::<AppState>() {
                        state.note_app_activated(match activated {
                            Some((_, pid)) if pid == std::process::id() => state::Frontmost::Own,
                            Some((target, _)) => state::Frontmost::Other(target),
                            None => state::Frontmost::Unidentified,
                        });
                    }
                });
                app.state::<AppState>().set_activation_feed_live(true);
            }
            #[cfg(target_os = "windows")]
            {
                let handle = app.handle().clone();
                nagori_platform_windows::observe_foreground_changes(move |change| {
                    use nagori_platform_windows::ForegroundChange;
                    let Some(state) = handle.try_state::<AppState>() else {
                        return;
                    };
                    match change {
                        ForegroundChange::Observing => state.set_activation_feed_live(true),
                        ForegroundChange::Stopped => state.set_activation_feed_live(false),
                        ForegroundChange::Window(target)
                            if target.snapshot_pid == Some(std::process::id()) =>
                        {
                            state.note_app_activated(state::Frontmost::Own);
                        }
                        ForegroundChange::Window(target) => {
                            state.note_app_activated(state::Frontmost::Other(target));
                        }
                        ForegroundChange::Unidentified => {
                            state.note_app_activated(state::Frontmost::Unidentified);
                        }
                    }
                });
            }

            // Tray icon is installed on every platform. macOS exposes it in
            // the menu bar, Windows in the system notification area, and
            // Linux through StatusNotifierItem / `libayatana-appindicator`.
            // The menu items themselves (Show Palette / Capture Clipboard /
            // Settings / Quit) are platform-agnostic. If creation fails
            // (e.g. Linux session without StatusNotifierItem support) we
            // log and continue so the rest of the app stays usable.
            let tray_install_result = tray::install(app.handle());
            if let Err(err) = &tray_install_result {
                tracing::warn!(error = %err, "tray_install_failed");
            }

            // macOS: switch to the `Accessory` activation policy so no Dock
            // icon ever appears, matching the per-window `skipTaskbar: true`
            // intent and the tray-only UX (the menu-bar tray is the
            // primary entry point). The Dock icon is controlled per-process
            // by NSApp's activation policy, not per-window — without this,
            // the icon flickers in/out of the Dock every time the palette
            // is shown/hidden, and the app shows up in Cmd+Tab. Windows
            // and Linux honour `skipTaskbar` directly, so this is macOS-only.
            // Applied only on the success path: the fallback branch
            // returns early above, so a startup-error session keeps the
            // default `Regular` policy and stays Dock/Cmd+Tab-visible —
            // important because fallback mode skips tray install, leaving
            // the Dock as the sole way back to the error window. We also
            // only flip the policy when tray install actually succeeded:
            // a fresh macOS session with no tray *and* no Dock icon would
            // leave the user with the palette hotkey as the sole way to
            // reach the (hidden) main window, which is a poor recovery
            // path if the hotkey itself failed to register.
            #[cfg(target_os = "macos")]
            if tray_install_result.is_ok() {
                app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            }
            #[cfg(not(target_os = "macos"))]
            let _ = tray_install_result;

            spawn_settings_subscribers(app.handle());
            // Periodically refresh the tray tooltip from `CaptureHealth`
            // / `MaintenanceHealth` so a degraded loop visibly surfaces
            // without the user having to re-open `nagori doctor`. The
            // 5 s cadence is well under the capture loop's degraded
            // threshold latency (3 ticks * default 500 ms = 1.5 s) but
            // generous enough that the cost — two mutex locks plus a
            // tooltip write per tick — is negligible.
            spawn_tray_health_refresher(app.handle());

            // Defer the startup notification until the capture loop has
            // either entered polling or aborted, so the body matches the
            // truth instead of always claiming "Clipboard history is
            // ready." (the prior wording fired even when settings load
            // silently aborted the capture task). The probe polls
            // `runtime.startup_health()` rather than threading a oneshot
            // through every call site: the snapshot is sticky after the
            // first outcome, and `nagori doctor` reads from the same
            // surface so the two never disagree.
            startup::spawn_startup_ready_notification(app.handle());
            surface_first_launch_setup(app.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::entry_commands::search_clipboard,
            commands::entry_commands::cancel_search,
            commands::entry_commands::search_rest,
            commands::entry_commands::search_next,
            commands::entry_commands::refresh_search_rows,
            commands::entry_commands::list_recent_entries,
            commands::entry_commands::list_source_apps,
            commands::entry_commands::list_pinned_entries,
            commands::entry_commands::get_entry,
            commands::entry_commands::copy_entry,
            commands::paste_commands::paste_entry,
            commands::window_commands::open_palette,
            commands::window_commands::close_palette,
            commands::window_commands::fit_palette_height,
            commands::window_commands::current_palette_session,
            commands::window_commands::fit_palette_width,
            commands::window_commands::palette_room,
            commands::palette_stage::set_palette_regions,
            commands::window_commands::drag_palette,
            commands::window_commands::align_palette_to_pointer,
            commands::window_commands::palette_placed_at_pointer,
            commands::window_commands::set_palette_kept_open,
            commands::paste_commands::paste_entry_from_palette,
            commands::paste_commands::paste_entry_representation_from_palette,
            commands::paste_commands::list_paste_options,
            commands::paste_commands::copy_entry_from_palette,
            commands::paste_commands::copy_entry_in_palette,
            commands::paste_commands::copy_text_from_palette,
            commands::paste_commands::paste_text_from_palette,
            commands::paste_commands::notify_paste_failure,
            commands::preview::get_entry_preview,
            commands::preview::get_entry_preview_full,
            commands::preview::recognize_image_text,
            commands::preview::preview_entry,
            commands::entry_commands::add_entry,
            commands::entry_commands::delete_entry,
            commands::entry_commands::delete_entries,
            commands::entry_commands::purge_deleted_entries,
            commands::paste_commands::copy_entries_combined,
            commands::paste_commands::paste_entries_combined,
            commands::paste_commands::preview_entries_combined,
            commands::entry_commands::clear_history,
            commands::paste_commands::repaste_last,
            commands::entry_commands::pin_entry,
            commands::entry_commands::get_entry_label,
            commands::entry_commands::set_entry_label,
            commands::entry_commands::update_entry_text,
            commands::entry_commands::get_editable_entry_text,
            commands::ai_commands::run_quick_action,
            commands::ai_commands::start_ai_action,
            commands::ai_commands::cancel_ai_action,
            commands::ai_commands::get_ai_availability,
            commands::ai_commands::get_semantic_index_status,
            commands::ai_commands::rebuild_semantic_index,
            commands::ai_commands::save_ai_result,
            commands::settings_commands::get_settings,
            commands::settings_commands::password_manager_preset,
            commands::settings_commands::data_dir_sync_warning,
            commands::settings_commands::update_settings,
            commands::settings_commands::set_capture_enabled,
            commands::settings_commands::get_permissions,
            commands::settings_commands::get_capabilities,
            commands::settings_commands::last_hotkey_failure,
            commands::settings_commands::palette_shortcut_bound,
            commands::settings_commands::open_url_external,
            commands::window_commands::toggle_palette,
            commands::window_commands::hide_palette,
            commands::window_commands::open_settings,
            commands::window_commands::close_settings,
            commands::updater::check_for_updates,
            commands::updater::open_release_page,
            commands::updater::install_update,
            commands::installer::cli_install_status,
            commands::installer::install_cli,
            permission_assist::commands::open_permissions_window,
            permission_assist::commands::watch_permission_assist,
            permission_assist::commands::begin_permission_assist,
            permission_assist::commands::recheck_permission,
            permission_assist::commands::set_drag_source_rect,
            permission_assist::commands::fit_permissions_window,
            permission_assist::commands::close_permissions_window,
            permission_assist::commands::open_shortcut_settings,
        ])
        .build(tauri::generate_context!())
        .unwrap_or_else(|err| {
            // Replacing the previous `expect` so the user sees the
            // underlying error (DB path, permission, etc.) instead of
            // only the generic panic banner. Exit non-zero so launchd /
            // login items can detect the failure.
            tracing::error!(error = %err, "tauri_build_failed");
            eprintln!("nagori: tauri runtime failed: {err}");
            std::process::exit(1);
        })
        .run(|app_handle, event| {
            on_run_event(app_handle, &event);
        });
}

/// Build the autostart plugin with the launcher backend appropriate for
/// the current OS. macOS uses a `LaunchAgent` (the plugin generates a
/// `~/Library/LaunchAgents/<bundle>.plist`); Windows writes a registry
/// key under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`; Linux
/// drops a `~/.config/autostart/<bundle>.desktop` file. The plugin
/// internally dispatches on OS, but it requires the `MacosLauncher`
/// argument regardless of the target so the surrounding wiring stays
/// uniform — passing `LaunchAgent` is the documented default and is
/// ignored on Windows/Linux builds.
fn autostart_plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    use tauri_plugin_autostart::MacosLauncher;
    tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, None)
}

/// One-shot guard so multiple `RunEvent::ExitRequested` deliveries cannot
/// run shutdown cleanup twice. A second pass would race the tokio runtime
/// teardown that the first pass started.
static EXIT_CLEANUP_FIRED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

const BACKGROUND_TASK_SHUTDOWN_GRACE: std::time::Duration = std::time::Duration::from_secs(5);

/// Ceiling on the clear-on-quit purge at exit, so a wedged DB cannot freeze the
/// quit path; the purge-pending marker finishes the job on the next open.
const CLEAR_ON_QUIT_PURGE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(1);

/// Cross-platform run-event hook. Handles two distinct shutdown surfaces:
///
/// * `RunEvent::ExitRequested` fires for tray "Quit", `Cmd`/`Ctrl+Q`, and
///   dock/menu Quit — all of which actually tear the process down — so
///   it's the single right place to honour `clear_on_quit`.
/// * `WindowEvent::CloseRequested` on the main window is intercepted and
///   converted into a hide. Without this, pressing `Cmd+W` on macOS or
///   `Alt+F4` on Windows/Linux would destroy the (sole) webview window —
///   the next palette toggle would then resolve `get_webview_window("main")`
///   to `None` and silently no-op. We deliberately do **not** trigger any
///   soft-delete here: a previous version ran `clear_on_quit` from this
///   hook via `block_on` on the UI thread, freezing the user's desktop
///   for up to a second every time they closed the palette. Hiding is
///   strictly synchronous and safe to run inline.
fn on_run_event(handle: &tauri::AppHandle, event: &tauri::RunEvent) {
    match event {
        tauri::RunEvent::ExitRequested { api, code, .. } => {
            // A quit while an update replaces the bundle waits for the swap;
            // `install_update` exits once it is done.
            if commands::updater::defer_exit_for_update_install(
                *code == Some(tauri::RESTART_EXIT_CODE),
            ) {
                tracing::info!("exit_deferred_until_update_install_finishes");
                api.prevent_exit();
                return;
            }
            perform_exit_cleanup(handle);
        }
        tauri::RunEvent::WindowEvent {
            label,
            event: tauri::WindowEvent::CloseRequested { api, .. },
            ..
        } if label == "main" => {
            // Prevent destruction so the webview handle stays alive for
            // the next palette toggle. Hiding mirrors what
            // `hide_main_palette` does, and ending the palette session
            // matches the `close_palette` / `hide_palette` command paths so
            // a later open re-snapshots cleanly.
            api.prevent_close();
            if let Some(state) = handle.try_state::<AppState>() {
                state.end_palette_session();
            }
            if let Some(window) = handle.get_webview_window("main") {
                let _ = commands::hide_palette_window(&window);
            }
        }
        tauri::RunEvent::WindowEvent {
            label,
            event: tauri::WindowEvent::Moved(_),
            ..
        } if label == "main" => {
            commands::note_palette_moved(handle);
        }
        tauri::RunEvent::WindowEvent {
            label,
            event: tauri::WindowEvent::CloseRequested { api, .. },
            ..
        } if label == "settings" => {
            // Match the palette: intercept the OS close (red traffic-light
            // on macOS, Alt+F4 on Windows/Linux) and hide instead of
            // destroying, so re-opening Settings from the tray reuses the
            // already-loaded webview instead of paying the cold-load cost.
            api.prevent_close();
            if let Some(window) = handle.get_webview_window("settings") {
                let _ = window.hide();
            }
        }
        tauri::RunEvent::WindowEvent {
            label,
            event: tauri::WindowEvent::CloseRequested { api, .. },
            ..
        } if label == permission_assist::WINDOW_LABEL => {
            // Hide rather than destroy, and end the session the same way the
            // page's own buttons do.
            api.prevent_close();
            permission_assist::commands::on_close_requested(handle);
        }
        tauri::RunEvent::WindowEvent {
            label,
            event: tauri::WindowEvent::Destroyed,
            ..
        } if label == permission_assist::WINDOW_LABEL => {
            permission_assist::commands::on_destroyed(handle);
        }
        tauri::RunEvent::WindowEvent {
            label,
            event: tauri::WindowEvent::CloseRequested { .. },
            ..
        } if label == fallback::FALLBACK_WINDOW_LABEL => {
            // Fallback mode runs without `AppState` and without the
            // capture / maintenance loops, so there is nothing to
            // drain — but `perform_exit_cleanup` already guards on
            // `try_state` so calling `exit` here remains safe. The
            // user's only path out of the fallback is to close the
            // window, so closing it must terminate the process; the
            // hidden main window would otherwise keep the app alive
            // on macOS (and in the systray on Windows / Linux).
            handle.exit(0);
        }
        _ => {}
    }
}

/// Quit the app when its runtime is shut down from outside the quit path —
/// today an IPC `Shutdown` (`nagori daemon stop`) against the desktop-hosted
/// endpoint. Going through `exit` runs the same `ExitRequested` cleanup as a
/// tray Quit, so the workers drain, the IPC endpoint removes its socket /
/// token files, and `clear_on_quit` is honoured.
fn spawn_exit_on_runtime_shutdown(handle: &tauri::AppHandle) {
    let Some(state) = handle.try_state::<AppState>() else {
        return;
    };
    let mut shutdown = state.runtime.shutdown_handle();
    let app = handle.clone();
    tauri::async_runtime::spawn(async move {
        if state::runtime_shutdown_requires_app_exit(&mut shutdown, &EXIT_CLEANUP_FIRED).await {
            tracing::info!("runtime_shutdown_requested_exiting_app");
            app.exit(0);
        }
    });
}

/// Block the tauri runtime briefly so background workers and optional
/// soft-delete complete before it destroys the tokio runtime. The
/// background drain mirrors daemon shutdown; the clear-on-quit ceiling keeps
/// a wedged DB from freezing the quit path indefinitely.
pub(crate) fn perform_exit_cleanup(handle: &tauri::AppHandle) {
    use std::sync::atomic::Ordering;
    if EXIT_CLEANUP_FIRED.swap(true, Ordering::SeqCst) {
        return;
    }
    let Some(state) = handle.try_state::<AppState>() else {
        return;
    };
    // A drag made just before quitting may still be waiting out the settle
    // delay; write it now so the next launch opens where the user left it.
    state.palette_places.save_if_dirty();
    let runtime = state.runtime.clone();
    tauri::async_runtime::block_on(async move {
        state
            .shutdown_background_tasks(BACKGROUND_TASK_SHUTDOWN_GRACE)
            .await;
        // Bounded like the purge below, so a wedged DB cannot freeze quit.
        if tokio::time::timeout(CLEAR_ON_QUIT_PURGE_TIMEOUT, runtime.finish_writes())
            .await
            .is_err()
        {
            tracing::warn!("exit_with_unfinished_writes");
        }
        // The marker covers a timeout, so the short ceiling keeps a wedged DB
        // from freezing quit: an unfinished purge is completed by whichever
        // host opens the store next. The process exits right after, so an
        // abandoned purge never outlives the instance lock.
        let cleared = nagori_daemon::clear_history_on_quit(
            &runtime,
            state.clear_on_quit_marker(),
            Some(CLEAR_ON_QUIT_PURGE_TIMEOUT),
        )
        .await;
        if cleared {
            // `clear_on_quit` promises a clean slate on exit; extend that to
            // the plaintext Quick Look cache so a previewed Public body is not
            // left behind in `/tmp` for the next user of the machine.
            commands::purge_preview_temp_dir();
        }
    });
}

/// Record whether the palette shortcut is bound and tell Settings when that
/// changes.
fn publish_palette_shortcut_bound(app: &tauri::AppHandle, bound: bool) {
    use std::sync::atomic::Ordering;
    use tauri::Emitter;

    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    if state.palette_shortcut_bound.swap(bound, Ordering::SeqCst) != bound {
        let _ = app.emit(
            PALETTE_SHORTCUT_CHANGED_EVENT,
            serde_json::json!({ "bound": bound }),
        );
    }
}

/// Whether the tray icon should be shown.
///
/// The tray and the palette shortcut are the only ways back into a running
/// app once its windows are hidden (the app has no Dock / taskbar presence).
/// Hiding the tray while the shortcut is not bound — a pure Wayland session
/// where global shortcuts cannot register, an accelerator another app holds,
/// or a cleared binding — would leave nothing to reopen the palette or
/// Settings with, so the tray stays up regardless of `show_in_menu_bar` until
/// a shortcut binds.
const fn tray_should_be_visible(show_in_menu_bar: bool, palette_shortcut_bound: bool) -> bool {
    show_in_menu_bar || !palette_shortcut_bound
}

/// Spawn background tasks that subscribe to settings changes:
///   * keep the global hotkey in sync with `AppSettings.global_hotkey`,
///   * keep launch-at-login in sync with `AppSettings.auto_launch`,
///   * keep secondary global shortcuts in sync with
///     `AppSettings.secondary_hotkeys`,
///   * keep the system tray icon visible/hidden per
///     `AppSettings.show_in_menu_bar` (the macOS menu bar / Windows
///     notification area / Linux `StatusNotifierItem` entry),
///   * notify the user once when capture is paused / resumed,
///   * notify the user when the AI provider transitions into `enabled` so
///     they realise remote calls may now happen.
#[allow(clippy::too_many_lines)]
fn spawn_settings_subscribers(handle: &tauri::AppHandle) {
    use std::collections::BTreeMap;
    use tauri::Emitter;
    use tauri_plugin_global_shortcut::GlobalShortcutExt;
    use tauri_plugin_notification::NotificationExt;

    let app = handle.clone();
    let runtime = app.state::<AppState>().runtime.clone();
    let mut settings_rx = runtime.settings_subscribe();
    let mut settings_gate = app.state::<AppState>().settings_load_gate();

    tauri::async_runtime::spawn(async move {
        // Fail closed: wait for the one-shot startup settings load and abort
        // if it failed (or if shutdown beats it). The coordinator already
        // recorded the startup health; here we just bail, because registering
        // hotkeys / auto-launch from the compiled-in `Default` would clobber
        // the user-customised hotkey, capture flag and auto-launch state. On
        // success the loaded snapshot is already published to the runtime's
        // watch channel.
        let mut shutdown = runtime.shutdown_handle();
        if !state::settings_loaded_or_shutdown(&mut settings_gate, &mut shutdown).await {
            return;
        }
        let initial = runtime.current_settings();

        let mut current_hotkey = initial.global_hotkey.clone();
        let mut current_capture = initial.capture_enabled;
        let mut current_ai_enabled = initial.ai.enabled;
        let mut current_auto_launch = initial.auto_launch;
        let mut current_show_in_menu_bar = initial.show_in_menu_bar;
        let mut current_secondary: BTreeMap<SecondaryHotkeyAction, String> =
            initial.secondary_hotkeys.clone();
        // Whether the palette shortcut is bound right now. Together with
        // `show_in_menu_bar` it decides the tray's visibility — see
        // `tray_should_be_visible`.
        let mut primary_hotkey_bound = true;

        if let Err(err) = register_primary_hotkey(&app, current_hotkey.as_str()) {
            primary_hotkey_bound = false;
            tracing::warn!(error = %err, "global_shortcut_register_failed");
            // Surface to the UI so the settings page can prompt the user to
            // pick a different hotkey rather than silently leaving the
            // feature disabled. Caching on `AppState` covers the startup
            // race where the desktop webview attaches its listener after
            // this emit fires; the frontend re-hydrates via
            // `last_hotkey_failure`.
            record_and_emit_hotkey_failure(
                &app,
                current_hotkey.as_str(),
                &err.to_string(),
                HotkeyFailureKind::Primary,
                None,
            );
        } else {
            // Clear any prior cached failure so a stale toast doesn't
            // outlive a successful binding (e.g. a transient compositor
            // hiccup at first attempt followed by a clean rebind). The
            // emit on the resolved event also nudges any live frontend
            // store to drop its banner without waiting for dismiss.
            clear_and_notify_hotkey_failure(&app, HotkeyFailureKind::Primary, None);
        }

        // Reconcile auto-launch on startup so the LaunchAgent matches the
        // persisted preference even if the user toggled it via another
        // install.
        if let Err(err) = sync_auto_launch(&app, current_auto_launch) {
            tracing::warn!(error = %err, "auto_launch_sync_failed");
        }

        // Initial reconciliation for tray + secondary shortcuts. The active
        // map returned by the registrar reflects what actually bound — a
        // failure leaves the prior accelerator out of `current_secondary`
        // so later reconciles won't try to unregister something we never
        // registered (which would tear down a sibling action sharing the
        // same accelerator). Tray reconciliation runs on every OS; the
        // underlying `set_visible` is a no-op when the tray failed to
        // install (e.g. an unsupported Linux session).
        publish_palette_shortcut_bound(&app, primary_hotkey_bound);
        let mut tray_visible =
            tray_should_be_visible(current_show_in_menu_bar, primary_hotkey_bound);
        if !current_show_in_menu_bar && tray_visible {
            tracing::warn!("tray_kept_visible_without_palette_shortcut");
        }
        tray::set_visible(&app, tray_visible);
        current_secondary = register_secondary_hotkeys(&app, &BTreeMap::new(), &current_secondary);

        // Startup updater probe. Honours `auto_update_check` — a user
        // who has opted out of background network calls never sees a
        // request. `release.yaml` ships signed bundles for every target
        // (macOS `.app`/`.dmg`, Windows NSIS, Linux deb + AppImage) and
        // `latest.json` lists them all, so the probe runs on every OS.
        // The probe surfaces an OS notification on availability;
        // whether the result can be applied in place is decided per
        // install medium in `commands::check_for_updates`
        // (`download_supported`). Failures are logged at warn so a
        // transient network blip doesn't surface a banner.
        if initial.auto_update_check {
            startup::spawn_startup_update_probe(&app);
        }

        while settings_rx.changed().await.is_ok() {
            let snapshot = settings_rx.borrow().clone();

            // Broadcast the full snapshot to any open SettingsView so it
            // can merge external mutations (tray toggle, IPC client) into
            // its in-memory copy instead of silently overwriting them on
            // the next autosave. Serialized via `Into<AppSettingsDto>` so
            // the wire shape matches `get_settings`. Failures here are
            // best-effort — the receiving window may have just closed.
            //
            // Stamp the live revision so the receiving window advances its
            // compare-and-swap baseline as it adopts the snapshot; otherwise a
            // tray toggle from the palette would leave the settings window's
            // baseline stale and its next save would needlessly conflict.
            //
            // Read the body and revision as one consistent pair rather than
            // pairing the watch snapshot with a separate revision read: a write
            // landing between the two could broadcast body N with revision N+1,
            // and the window would then adopt N's values under N+1's token —
            // letting its next save pass the compare-and-swap and revert the
            // concurrent change. Re-reading the current pair may surface a value
            // a hair newer than the snapshot that woke this loop, which is fine
            // (it is still internally consistent and is the latest state). Fall
            // back to the watch snapshot only if the read fails.
            let dto = match runtime.get_settings_with_revision().await {
                Ok((settings, revision)) => {
                    let mut dto = dto::AppSettingsDto::from(settings);
                    dto.revision = revision;
                    dto
                }
                Err(_) => dto::AppSettingsDto::from(snapshot.clone()),
            };
            let _ = app.emit(SETTINGS_CHANGED_EVENT, dto);

            if snapshot.global_hotkey != current_hotkey {
                let next = snapshot.global_hotkey.clone();
                let _ = app.global_shortcut().unregister(current_hotkey.as_str());
                if let Err(err) = register_primary_hotkey(&app, next.as_str()) {
                    tracing::warn!(
                        error = %err,
                        new = %next,
                        "global_shortcut_reregister_failed"
                    );
                    record_and_emit_hotkey_failure(
                        &app,
                        next.as_str(),
                        &err.to_string(),
                        HotkeyFailureKind::Primary,
                        None,
                    );
                    // Roll back to the accelerator that was bound before this
                    // tick. The user-facing failure above already points at
                    // `next`; if the rollback *also* fails the palette toggle
                    // is now bound to nothing, so log it rather than swallow
                    // the dead-toggle signal. The cached failure stays keyed to
                    // `next` (the desired accelerator) so the end-of-tick
                    // reconcile doesn't clear it.
                    if let Err(revert_err) = register_primary_hotkey(&app, current_hotkey.as_str())
                    {
                        tracing::warn!(
                            error = %revert_err,
                            previous = %current_hotkey,
                            "global_shortcut_revert_failed"
                        );
                        primary_hotkey_bound = false;
                    } else {
                        primary_hotkey_bound = true;
                    }
                } else {
                    current_hotkey = next;
                    primary_hotkey_bound = true;
                    // Successful rebind — drop any cached failure so the
                    // toast/banner does not linger past the resolved
                    // conflict. The accompanying resolved event clears
                    // a live frontend store too.
                    clear_and_notify_hotkey_failure(&app, HotkeyFailureKind::Primary, None);
                }
            }

            // Idempotent: the tray edits its menu only when this flips.
            tray::set_auto_paste(&app, snapshot.auto_paste_enabled);

            if snapshot.capture_enabled != current_capture {
                current_capture = snapshot.capture_enabled;
                let body = if current_capture {
                    "Clipboard capture resumed."
                } else {
                    "Clipboard capture paused."
                };
                let _ = app
                    .notification()
                    .builder()
                    .title("Nagori")
                    .body(body)
                    .show();
                // Refresh the tray only when capture actually flipped. The
                // refresh now also swaps the menu-bar glyph (a synchronous
                // main-thread dispatch, plus a temp-PNG rewrite on Linux), so
                // running it every tick would charge that cost to unrelated
                // settings edits (theme, hotkeys, …). Runs on every OS so the
                // Windows / Linux trays stay in sync with the persisted flag.
                tray::refresh(&app, current_capture);
            }

            if snapshot.ai.enabled && !current_ai_enabled {
                current_ai_enabled = true;
                let _ = app
                    .notification()
                    .builder()
                    .title("Nagori AI")
                    .body("AI actions are now enabled.")
                    .show();
            } else if !snapshot.ai.enabled && current_ai_enabled {
                current_ai_enabled = false;
            }

            if snapshot.auto_launch != current_auto_launch {
                if let Err(err) = sync_auto_launch(&app, snapshot.auto_launch) {
                    tracing::warn!(error = %err, "auto_launch_sync_failed");
                } else {
                    current_auto_launch = snapshot.auto_launch;
                }
            }

            publish_palette_shortcut_bound(&app, primary_hotkey_bound);
            current_show_in_menu_bar = snapshot.show_in_menu_bar;
            let next_tray_visible =
                tray_should_be_visible(current_show_in_menu_bar, primary_hotkey_bound);
            if next_tray_visible != tray_visible {
                tray_visible = next_tray_visible;
                if !current_show_in_menu_bar && tray_visible {
                    tracing::warn!("tray_kept_visible_without_palette_shortcut");
                }
                tray::set_visible(&app, tray_visible);
            }

            if snapshot.secondary_hotkeys != current_secondary {
                current_secondary = register_secondary_hotkeys(
                    &app,
                    &current_secondary,
                    &snapshot.secondary_hotkeys,
                );
            }

            // Clear any cached failure whose accelerator is no longer
            // current after this tick — either because the user edited
            // the binding away (no register call would run to emit a
            // resolved event) or because the *same* accelerator just
            // bound successfully under a different action. Without
            // this, the toast/banner outlives both resolution paths.
            reconcile_cached_hotkey_failures(&app, &snapshot, &current_secondary);
        }
    });
}

fn sync_auto_launch(
    app: &tauri::AppHandle,
    enabled: bool,
) -> std::result::Result<(), Box<dyn std::error::Error>> {
    use tauri_plugin_autostart::ManagerExt;
    let manager = app.autolaunch();
    if enabled && !manager.is_enabled()? {
        manager.enable()?;
    } else if !enabled && manager.is_enabled()? {
        manager.disable()?;
    }
    Ok(())
}

/// Inter-tick cadence for the tray tooltip refresher. Short enough that
/// a degraded capture loop is visible within a few seconds of crossing
/// the threshold (the loop's degraded threshold is 3 ticks at the
/// default 500 ms cadence — 1.5 s — so 5 s buys us at most one missed
/// refresh between cliff and reveal), but long enough that the per-poll
/// cost (two `Mutex` locks + a tray FFI write) stays below the noise
/// floor.
const TRAY_HEALTH_REFRESH_INTERVAL: std::time::Duration = std::time::Duration::from_secs(5);

/// Spawn a background task that periodically refreshes the tray tooltip
/// from the live `CaptureHealth` / `MaintenanceHealth` snapshots so the
/// tray surfaces the same degraded state `nagori doctor` would. The
/// task exits when the runtime's shutdown signal fires.
fn spawn_tray_health_refresher(handle: &tauri::AppHandle) {
    let Some(state) = handle.try_state::<AppState>() else {
        return;
    };
    let mut shutdown = state.runtime.shutdown_handle();
    let app = handle.clone();
    tauri::async_runtime::spawn(async move {
        // Initial refresh so a fresh process whose capture loop already
        // tripped during init does not have to wait a full interval
        // before the tooltip catches up.
        tray::refresh_tooltip(&app);
        loop {
            tokio::select! {
                () = shutdown.cancelled() => return,
                () = tokio::time::sleep(TRAY_HEALTH_REFRESH_INTERVAL) => {
                    tray::refresh_tooltip(&app);
                }
            }
        }
    });
}

/// First launch: show the permissions window's welcome so the user meets the
/// auto-paste grant without having to find it in Settings.
///
/// macOS only: the window assists with the Accessibility grant alone (Linux
/// explains its `wtype` helper on Settings' auto-paste row, and Windows needs
/// nothing). Further gated on [`wants_first_launch_welcome`] and finally on a
/// check that confirms the grant is still missing — see
/// `PermissionAssist::show_welcome_if_needed`. The daemon / hotkey
/// registration keeps running either way; this only surfaces the window.
///
/// The onboarding markers live in `AppSettings`, whose watch channel starts
/// at the compiled-in default until the coordinator's one-shot startup load
/// publishes the persisted snapshot. Reading them synchronously from
/// `setup()` would race that load and see "never set up" on every launch for
/// a configured user, so the decision runs in a spawned task that awaits the
/// settings-load gate — fail-closed (no window) on load failure or shutdown,
/// like every other gated subscriber.
fn surface_first_launch_setup(handle: &tauri::AppHandle) {
    let Some(state) = handle.try_state::<AppState>() else {
        // No state means setup() bailed before `manage(state)` ran.
        return;
    };
    if !permission_assist::assists_with(&state.runtime.capabilities().auto_paste) {
        return;
    }
    let runtime = state.runtime.clone();
    let mut settings_gate = state.settings_load_gate();
    let mut shutdown = runtime.shutdown_handle();
    let app = handle.clone();
    tauri::async_runtime::spawn(async move {
        if !state::settings_loaded_or_shutdown(&mut settings_gate, &mut shutdown).await {
            return;
        }
        let assist = app.state::<permission_assist::PermissionAssist>();
        if wants_first_launch_welcome(&runtime.current_settings()) {
            let runtime = runtime.clone();
            assist
                .show_welcome_if_needed(&app, move || {
                    wants_first_launch_welcome(&runtime.current_settings())
                })
                .await;
        } else {
            // No welcome, but the tray still learns whether to offer the
            // grant.
            assist.refresh_tray(&app).await;
        }
    });
}

/// Whether the persisted settings still call for the first-launch welcome:
/// never closed, never granted, and auto-paste — the only thing the grant is
/// for — switched on. `completed_at` is stamped when the welcome is closed,
/// so it shows once rather than on every launch.
const fn wants_first_launch_welcome(settings: &nagori_core::AppSettings) -> bool {
    settings.auto_paste_enabled
        && settings.onboarding.completed_at.is_none()
        && settings.onboarding.accessibility_first_granted_at.is_none()
}

pub(crate) fn toggle_main_palette(app: &tauri::AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    if let Some(state) = app.try_state::<AppState>()
        && commands::refocus_kept_open_palette(app, &state)
    {
        return;
    }
    if window.is_visible().unwrap_or(false) {
        if let Some(state) = app.try_state::<AppState>() {
            state.end_palette_session();
        }
        let _ = commands::hide_palette_window(&window);
    } else {
        show_main_palette(app);
    }
}

/// Bring the palette up without toggling it away when it is already visible.
/// Used by surfaces that need the palette *shown* to carry a follow-up
/// interaction — today the tray's "Clear History" item, whose confirmation
/// dialog lives in the palette window.
pub(crate) fn show_main_palette(app: &tauri::AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    // A palette kept open is already up: bring it to the keyboard rather than
    // starting a new showing over it.
    if let Some(state) = app.try_state::<AppState>()
        && commands::refocus_kept_open_palette(app, &state)
    {
        return;
    }
    // Snapshot whichever app is frontmost *before* we steal focus —
    // the paste flow needs it to re-focus the user's source app. See
    // `AppState::begin_palette_session`.
    if let Some(state) = app.try_state::<AppState>() {
        state.begin_palette_session();
    }
    // Re-home the palette onto the monitor under the cursor before it
    // becomes visible — `tauri.conf.json`'s `center: true` only pins it to
    // the primary display once at creation. Done while hidden to avoid a
    // visible jump.
    commands::recenter_palette_on_cursor_monitor(&window);
    let _ = window.show();
    let _ = window.set_focus();
}

#[cfg(test)]
mod tests {
    use super::{tray_should_be_visible, wants_first_launch_welcome};
    use std::collections::BTreeMap;

    #[test]
    fn first_launch_welcome_needs_a_fresh_profile_with_auto_paste_on() {
        let fresh = nagori_core::AppSettings::default();
        assert!(wants_first_launch_welcome(&fresh));

        let mut paste_off = fresh.clone();
        paste_off.auto_paste_enabled = false;
        assert!(!wants_first_launch_welcome(&paste_off));

        let mut closed = fresh.clone();
        closed.onboarding.completed_at = Some(time::OffsetDateTime::UNIX_EPOCH);
        assert!(!wants_first_launch_welcome(&closed));

        let mut granted = fresh;
        granted.onboarding.accessibility_first_granted_at = Some(time::OffsetDateTime::UNIX_EPOCH);
        assert!(!wants_first_launch_welcome(&granted));
    }

    /// Drops `//` and `/* */` comments from TypeScript source while leaving
    /// string literals intact, so an event URL's `nagori://` survives.
    fn strip_ts_comments(source: &str) -> String {
        let mut out = String::with_capacity(source.len());
        let mut chars = source.chars().peekable();
        let mut quote: Option<char> = None;
        while let Some(ch) = chars.next() {
            if let Some(open) = quote {
                out.push(ch);
                if ch == '\\' {
                    if let Some(escaped) = chars.next() {
                        out.push(escaped);
                    }
                } else if ch == open {
                    quote = None;
                }
                continue;
            }
            match (ch, chars.peek()) {
                ('/', Some('/')) => while chars.next_if(|&next| next != '\n').is_some() {},
                ('/', Some('*')) => {
                    chars.next();
                    let mut prev = '\0';
                    for next in chars.by_ref() {
                        if prev == '*' && next == '/' {
                            break;
                        }
                        prev = next;
                    }
                    out.push(' ');
                }
                ('\'' | '"' | '`', _) => {
                    quote = Some(ch);
                    out.push(ch);
                }
                _ => out.push(ch),
            }
        }
        out
    }

    /// Parses the `TAURI_EVENTS` object literal of `lib/tauri.ts` into
    /// `key -> event name`.
    fn frontend_event_names(source: &str) -> BTreeMap<String, String> {
        let source = strip_ts_comments(source);
        let start = source
            .find("export const TAURI_EVENTS = {")
            .expect("lib/tauri.ts must declare TAURI_EVENTS");
        let body = &source[start + "export const TAURI_EVENTS = {".len()..];
        let end = body
            .find("} as const")
            .expect("TAURI_EVENTS must end with `} as const`");
        body[..end]
            .split(',')
            .map(str::trim)
            .filter(|entry| !entry.is_empty())
            .map(|entry| {
                let (key, value) = entry
                    .split_once(':')
                    .unwrap_or_else(|| panic!("unexpected TAURI_EVENTS entry: {entry}"));
                let value = value.trim();
                let unquoted = ['\'', '"'].into_iter().find_map(|quote| {
                    value
                        .strip_prefix(quote)
                        .and_then(|value| value.strip_suffix(quote))
                });
                let value = unquoted.unwrap_or_else(|| {
                    panic!("TAURI_EVENTS value must be a quoted literal: {entry}")
                });
                (key.trim().to_owned(), value.to_owned())
            })
            .collect()
    }

    #[test]
    fn frontend_event_parser_ignores_comments_but_not_urls() {
        let source = "export const TAURI_EVENTS = {\n  \
            // leading comment, with: a colon\n  \
            navigate: 'nagori://navigate', // trailing comment\n  \
            /* block\n     comment */ pasteFailed: \"nagori://paste_failed\",\n  \
            aiDone: 'nagori://ai/done' /* inline */,\n\
            } as const;\n";
        let expected: BTreeMap<String, String> = [
            ("navigate", "nagori://navigate"),
            ("pasteFailed", "nagori://paste_failed"),
            ("aiDone", "nagori://ai/done"),
        ]
        .into_iter()
        .map(|(key, name)| (key.to_owned(), name.to_owned()))
        .collect();
        assert_eq!(frontend_event_names(source), expected);
    }

    #[test]
    fn every_emitted_event_matches_the_frontend_subscription() {
        // The frontend subscribes through `TAURI_EVENTS`; a renamed literal on
        // either side compiles fine and silently drops the event. Compare the
        // whole table in both directions so a new frontend subscription
        // without an emitter (or vice versa) fails too.
        use crate::commands::updater::UPDATE_PROGRESS_EVENT;
        use crate::hotkey::{HOTKEY_REGISTER_FAILED_EVENT, HOTKEY_REGISTER_RESOLVED_EVENT};

        let frontend = frontend_event_names(include_str!("../../src/app/lib/tauri.ts"));
        let backend: BTreeMap<String, String> = [
            ("navigate", super::NAVIGATE_EVENT),
            ("clipboardChanged", super::CLIPBOARD_CHANGED_EVENT),
            ("captureSkipped", super::CAPTURE_SKIPPED_EVENT),
            ("pasteFailed", super::PASTE_FAILED_EVENT),
            (
                "clearHistoryRequested",
                super::CLEAR_HISTORY_REQUESTED_EVENT,
            ),
            ("hotkeyRegisterFailed", HOTKEY_REGISTER_FAILED_EVENT),
            ("hotkeyRegisterResolved", HOTKEY_REGISTER_RESOLVED_EVENT),
            (
                "paletteShortcutChanged",
                super::PALETTE_SHORTCUT_CHANGED_EVENT,
            ),
            ("settingsChanged", super::SETTINGS_CHANGED_EVENT),
            ("paletteHidden", super::PALETTE_HIDDEN_EVENT),
            ("palettePointer", super::PALETTE_POINTER_EVENT),
            ("paletteMoved", super::PALETTE_MOVED_EVENT),
            (
                "permissionsChanged",
                crate::permission_assist::PERMISSIONS_CHANGED_EVENT,
            ),
            ("updateProgress", UPDATE_PROGRESS_EVENT),
        ]
        .into_iter()
        .map(|(key, name)| (key.to_owned(), name.to_owned()))
        .collect();
        assert_eq!(frontend, backend);
    }

    #[test]
    fn tray_stays_visible_while_the_palette_shortcut_is_unbound() {
        // With a working shortcut the user's choice is honoured.
        assert!(tray_should_be_visible(true, true));
        assert!(!tray_should_be_visible(false, true));
        // Without one the tray is the only way back in, so it stays.
        assert!(tray_should_be_visible(true, false));
        assert!(tray_should_be_visible(false, false));
    }
}
