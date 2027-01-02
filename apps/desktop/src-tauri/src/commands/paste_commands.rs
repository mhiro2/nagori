//! Paste and palette-copy commands plus the shared auto-paste orchestration.

use std::time::Duration;

use nagori_core::{
    AppError, CombinePart, CombineSeparator, EntryId, MAX_PASTE_DELAY_MS, PasteFailureReason,
    PasteFormat,
};
use nagori_daemon::{ClipboardLease, ClipboardPublish};
use nagori_platform::RestoreTarget;
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};

use crate::dto::{CombinedPreviewDto, PasteFormatDto, PasteOptionDto};
use crate::error::{CommandError, CommandResult};
use crate::state::{AppState, PaletteTicket, RESTORE_TARGET_EXPECTED};

use super::parse_entry_id;
use super::window_commands::hide_main_palette;

#[tauri::command]
pub async fn paste_entry(
    state: State<'_, AppState>,
    window: WebviewWindow,
    id: String,
    format: Option<PasteFormatDto>,
) -> CommandResult<()> {
    let entry_id = parse_entry_id(&id)?;
    // The palette showing this paste belongs to; a request that arrives after
    // the palette was dismissed has nothing to paste into.
    let Some(session) = state.palette_ticket() else {
        return Err(CommandError::cancelled());
    };
    // Serialize the entire focus handoff with clipboard publication. Acquiring
    // the lease before hiding the palette prevents a concurrent paste from
    // changing focus while this command waits to publish its entry.
    let mut lease = state.runtime.clipboard_lease().await;
    // Waiting for the lease leaves time to dismiss (or dismiss and reopen) the
    // palette; only the showing the request came from may hand over its
    // restore target.
    let Ok(restore_target) = state.finish_palette_session(session) else {
        return Err(CommandError::cancelled());
    };
    // Self-paste guard: hide the palette and re-activate the user's previous
    // frontmost app *before* we send the paste keystroke. Without this the
    // synthesised keystroke lands on Nagori's webview because its window
    // still owns focus, and we paste straight into our own search field.
    //
    // On Linux Wayland the restore target is always `None` (the compositor
    // refuses to expose a portable foreground-surface query), so we hide
    // our window and let `wtype` target whatever the compositor considers
    // focused afterwards. On Windows the snapshot now carries the HWND in
    // `native_handle`, so `activate_restore_target` re-foregrounds the
    // exact window the user came from via `SetForegroundWindow` instead
    // of relying on the OS to guess.
    let app = window.app_handle().clone();
    if let Some(target) = app.get_webview_window("main") {
        let _ = super::hide_palette_window(&target);
    }
    // Capture the restore result rather than discarding it: if re-focusing the
    // source window fails (no native handle, stale HWND, `SetForegroundWindow`
    // denied) we must not synthesise the paste below, or the keystroke lands in
    // whatever window currently holds focus — the self-paste accident. Mirrors
    // `run_palette_paste`; checked at the auto-paste gate so the clipboard write
    // still happens (the user can paste manually).
    let restored = restore_focus(&state, restore_target.as_ref()).await;
    // Give the OS a tick to re-focus the target app before we send the
    // synthesised paste. 60ms is the empirical sweet spot reported by
    // the Maccy / Paste community on macOS; on Windows the same value
    // covers the SetForegroundWindow → IME settle path without making
    // the keystroke feel laggy. Linux Wayland still skips: `wtype`
    // targets whatever the compositor considers focused at send time
    // and the compositor's focus handoff is already synchronous.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    tokio::time::sleep(std::time::Duration::from_millis(60)).await;
    // The palette window was hidden above so a returned `Err` would
    // strand the error inside the now-invisible `searchState.errorMessage`
    // — emit `nagori://paste_failed` first so the App-level toast can
    // surface it on the next open / Settings window, matching the
    // palette path's behaviour.
    //
    // `runtime.paste_entry` collapses copy + synthesis into one call,
    // which makes a `NotFound` / blocked / clipboard-write failure look
    // identical to a synthesis failure to the caller. Inline the two
    // steps here so we can scope the "auto-paste failed — paste
    // manually" hint to genuine synthesis failures: a copy failure
    // means the clipboard never received the entry, so telling the
    // user to "paste manually" would just paste whatever was there
    // before. Splitting them is only safe under one `ClipboardLease`
    // held across both: it locks out any other publish, and the
    // `ClipboardPublish` token it mints is what authorises the paste
    // below to act on *this* clip.
    // `get_settings` runs after the palette is hidden, so a settings-load
    // failure would otherwise strand inside the invisible webview. Emit
    // `nagori://paste_failed` first so the App-level toast (Settings
    // window or palette on re-open) still surfaces the failure.
    let settings = match state.runtime.get_settings().await {
        Ok(s) => s,
        Err(err) => {
            tracing::warn!(error = %err, "paste_entry_settings_failed");
            // Compose the toast from the *sanitized* `cmd_err.message`, not the
            // raw `{err}` Display: an `AppError::Storage`/`Search`/`Platform`
            // detail can carry DB paths, SQL fragments, or OS diagnostics, and
            // the bare interpolation would leak them straight into the UI toast.
            let cmd_err: CommandError = err.into();
            let message = format!(
                "paste failed: could not load settings — {}",
                cmd_err.message
            );
            emit_paste_failed(&app, &message);
            return Err(CommandError { message, ..cmd_err });
        }
    };
    let paste_format = format.map_or(settings.paste_format_default, Into::into);
    let publish = match lease.copy_entry_with_format(entry_id, paste_format).await {
        Ok(publish) => publish,
        Err(err) => {
            tracing::warn!(error = %err, "paste_entry_copy_failed");
            let cmd_err: CommandError = err.into();
            let message = format!("copy failed: {}", cmd_err.message);
            emit_paste_failed(&app, &message);
            return Err(CommandError { message, ..cmd_err });
        }
    };
    if settings.auto_paste_enabled {
        // A restore failure means the synthesised paste would land in the
        // wrong window, so surface it and skip synthesis. The clipboard write
        // already succeeded, so the user can still paste manually — same
        // "copy succeeded" framing as `run_palette_paste`.
        if let Err(err) = restored {
            tracing::warn!(error = %err, "paste_entry_previous_app_restore_failed");
            let cmd_err: CommandError = err.into();
            let message = format!(
                "auto-paste skipped: failed to restore frontmost app — copy succeeded, paste manually. Underlying error: {}",
                cmd_err.message
            );
            emit_paste_failed_with_reason(
                &app,
                &message,
                &PasteFailureReason::PreviousAppLost,
                None,
            );
            return Err(CommandError { message, ..cmd_err });
        }
        // The settle delay and the copy above leave room for focus to move
        // on, and the keystroke goes to whatever is in front, so the restored
        // target is re-checked inside the synthesis call, right before the
        // key events are posted, after making sure the palette was not shown
        // again in the meantime.
        if let Err(err) = lease
            .paste_frontmost_into_checked(
                publish,
                restore_target,
                unless_palette_reopened(&state, session),
            )
            .await
        {
            tracing::warn!(error = %err, "paste_entry_synth_failed");
            let reason = paste_failure_reason(&err);
            let cmd_err: CommandError = err.into();
            let message = synthesis_failure_message(&reason, &cmd_err.message);
            emit_paste_failed_with_reason(&app, &message, &reason, None);
            return Err(CommandError { message, ..cmd_err });
        }
    } else if let Err(err) = restored {
        // No synthesis step to abort; a restore failure only costs the user one
        // manual click, so log it but do not raise a hard error.
        tracing::warn!(error = %err, "paste_entry_previous_app_restore_failed");
    }
    state.record_last_pasted(entry_id);
    Ok(())
}

/// Emit the `nagori://paste_failed` toast event with a curated message.
///
/// Both `paste_entry` and `paste_entry_from_palette` hide the originating
/// window before performing the paste, so a returned `Err` alone strands
/// the message inside an invisible store. The repaste-last secondary
/// hotkey (`dispatch_secondary_hotkey` in `lib.rs`) takes the same path.
///
/// Toasts are palette-only: the Settings window surfaces permission and
/// error state through its own inline surfaces (the auto-paste row, the
/// Capability table) and deliberately renders no toast stack. So route
/// the emit to the main palette webview unconditionally — it is hidden
/// between sessions but never destroyed, so the toast surfaces on the
/// next palette open. Targeting "settings" here would strand the message
/// in a window that no longer subscribes to the event.
///
/// Emits a toast-only failure with **no** `reason`, for paste-command errors
/// that are not auto-paste-synthesis failures — a clipboard-write (copy)
/// failure or a settings-load failure, where the clipboard was never updated
/// so "copy succeeded — paste manually" would be wrong. The renderer toasts
/// these but does not leave a `StatusBar` diagnostic chip. Genuine synthesis
/// failures use [`emit_paste_failed_with_reason`] instead.
pub(crate) fn emit_paste_failed(app: &AppHandle, message: &str) {
    let _ = app.emit_to(
        "main",
        crate::PASTE_FAILED_EVENT,
        serde_json::json!({ "error": message }),
    );
}

/// Like [`emit_paste_failed`] but carries the classified failure `reason` so
/// the renderer can show a per-reason hint (and the `StatusBar` can leave a
/// persistent diagnostic chip) instead of only a generic toast. The payload
/// is `{ error, reason, tool? }`: `reason` is the stable machine token,
/// `tool` is present only for `ToolMissing` (e.g. `wtype`).
///
/// `session` names the palette showing the paste was started in (see
/// `PaletteTicket::id`), so the palette can tell a late failure of an earlier
/// showing's paste from one of its own; pastes not started from the palette
/// (the re-paste hotkey, IPC) carry none.
pub(crate) fn emit_paste_failed_with_reason(
    app: &AppHandle,
    message: &str,
    reason: &PasteFailureReason,
    session: Option<PaletteTicket>,
) {
    let mut payload = serde_json::json!({ "error": message, "reason": reason.token() });
    if let PasteFailureReason::ToolMissing { tool } = reason {
        payload["tool"] = serde_json::Value::String(tool.clone());
    }
    if let Some(session) = session {
        payload["session"] = serde_json::Value::from(session.id());
    }
    let _ = app.emit_to("main", crate::PASTE_FAILED_EVENT, payload);
}

/// Longest notification title / body the palette may raise. Generous for any
/// localized paste-failure wording, small enough that a misbehaving webview
/// cannot push a wall of text into the OS notification centre.
const MAX_NOTICE_TITLE_CHARS: usize = 120;
const MAX_NOTICE_BODY_CHARS: usize = 500;

/// Raise an OS notification for an auto-paste failure that happened while the
/// palette was hidden. The palette composes the localized wording (it already
/// owns the per-reason hints); notifications never take focus from the app the
/// user is in. Best-effort like every other notification here: without
/// permission (or a Linux notification daemon) it silently does nothing.
// Tauri injects `AppHandle` by value into command parameters.
#[allow(clippy::needless_pass_by_value)]
#[tauri::command]
pub fn notify_paste_failure(app: AppHandle, title: String, body: String) -> CommandResult<()> {
    use tauri_plugin_notification::NotificationExt;

    if title.trim().is_empty()
        || title.chars().count() > MAX_NOTICE_TITLE_CHARS
        || body.chars().count() > MAX_NOTICE_BODY_CHARS
    {
        return Err(CommandError::invalid_input(
            "paste failure notice must have a short, non-empty title and body",
        ));
    }
    let _ = app.notification().builder().title(title).body(body).show();
    Ok(())
}

/// The user-facing message for a failed paste synthesis.
///
/// Every reason but one shares the "copy succeeded, paste manually" framing —
/// the clipboard write landed, so a manual ⌘V still does what the user wanted.
/// [`PasteFailureReason::ClipboardChanged`] is the exception: the clipboard no
/// longer holds the entry, so telling the user to paste manually would tell
/// them to paste someone else's content. That case says what happened and
/// leaves the next step to them.
fn synthesis_failure_message(reason: &PasteFailureReason, detail: &str) -> String {
    if matches!(reason, PasteFailureReason::ClipboardChanged) {
        format!(
            "auto-paste cancelled: the clipboard changed after the copy, so nothing was pasted. \
             Underlying error: {detail}"
        )
    } else if matches!(reason, PasteFailureReason::PreviousAppLost) {
        format!(
            "auto-paste skipped: focus moved away from the target app — copy succeeded, paste \
             manually. Underlying error: {detail}"
        )
    } else {
        format!("auto-paste failed — copy succeeded, paste manually. Underlying error: {detail}")
    }
}

/// Pull the classified [`PasteFailureReason`] out of an auto-paste failure.
/// The platform adapters raise `AppError::Paste { reason, .. }`; anything else
/// reaching a paste site is unexpected, so it falls back to `Unknown`.
pub(crate) fn paste_failure_reason(err: &AppError) -> PasteFailureReason {
    match err {
        AppError::Paste { reason, .. } => reason.clone(),
        _ => PasteFailureReason::Unknown,
    }
}

/// The palette window's part in a palette paste: hiding it once the copy has
/// landed, and the `nagori://paste_failed` notice for failures that happen
/// after the hide. The running app implements it on [`AppHandle`]; tests drive
/// [`run_palette_paste`] with a recorder instead of a Tauri app.
trait PaletteWindow: Sync {
    fn hide_palette(&self) -> CommandResult<()>;
    fn paste_failed(&self, message: &str, reason: &PasteFailureReason, session: PaletteTicket);
}

impl PaletteWindow for AppHandle {
    fn hide_palette(&self) -> CommandResult<()> {
        hide_main_palette(self)
    }

    fn paste_failed(&self, message: &str, reason: &PasteFailureReason, session: PaletteTicket) {
        emit_paste_failed_with_reason(self, message, reason, Some(session));
    }
}

/// Re-focus the app the palette was opened from. A missing target is only
/// expected on Linux Wayland, where the compositor hands focus back by itself
/// once the palette hides; on macOS / Windows it means the capture at open
/// failed, so it is reported like any other failed restore — a synthesised
/// paste would otherwise go to whichever window happens to be in front. The
/// same goes for a target missing the identity the platform re-focuses and
/// re-checks it by (the bundle id on macOS, the window handle on Windows):
/// the restore would do nothing and the pre-keystroke check would be skipped.
async fn restore_focus(
    state: &AppState,
    target: Option<&RestoreTarget>,
) -> nagori_core::Result<()> {
    match target {
        Some(target) if identifies_paste_target(target) => {
            state.window.activate_restore_target(target).await
        }
        Some(_) => Err(AppError::Platform(
            "the recorded paste target cannot be identified".to_owned(),
        )),
        None if RESTORE_TARGET_EXPECTED => Err(AppError::Platform(
            "no paste target was recorded when the palette opened".to_owned(),
        )),
        None => Ok(()),
    }
}

/// [`restore_focus`] for a palette kept open. The palette stays in front, so
/// nothing hands focus back by itself: without a target to re-focus (always
/// the case on Linux Wayland) the keystroke would land in the palette's own
/// search box, so the paste stops at the copy instead.
async fn restore_kept_open_focus(
    state: &AppState,
    target: Option<&RestoreTarget>,
) -> nagori_core::Result<()> {
    if target.is_none() {
        return Err(AppError::Platform(
            "the palette is kept open and the app to paste into is not known".to_owned(),
        ));
    }
    restore_focus(state, target).await
}

/// Whether `target` carries what this platform needs to re-focus it and to
/// confirm it is still in front right before the keystroke.
const fn identifies_paste_target(target: &RestoreTarget) -> bool {
    if cfg!(target_os = "macos") {
        target.source.bundle_id.is_some()
    } else if cfg!(target_os = "windows") {
        target.native_handle.is_some()
    } else {
        true
    }
}

/// The check a palette copy hands to the clipboard lease to run right before
/// the write: refuse once the palette it was started from has been dismissed,
/// so a slow read does not land over whatever the user copied since.
fn unless_palette_dismissed(
    state: &AppState,
    session: PaletteTicket,
) -> impl Fn() -> nagori_core::Result<()> + Send + Sync + 'static {
    let open = state.palette_session_probe(session);
    move || {
        if open() {
            Ok(())
        } else {
            Err(AppError::Conflict(
                "the palette was dismissed before the copy; nothing was copied".to_owned(),
            ))
        }
    }
}

/// A failed palette copy: `cancelled` once the palette is gone (whether the
/// check above refused the write or the copy failed after a dismissal — there
/// is nothing left to report into), otherwise the copy's own error.
fn copy_failure(state: &AppState, session: PaletteTicket, err: AppError) -> CommandError {
    if state.palette_session_is_current(session) {
        err.into()
    } else {
        CommandError::cancelled()
    }
}

/// The precheck a palette paste hands to the clipboard lease: refuse when the
/// palette was shown again between hiding for this paste and posting its
/// keystroke. The reopened palette holds focus, so the paste is skipped like
/// any other loss of the target.
fn unless_palette_reopened(
    state: &AppState,
    session: PaletteTicket,
) -> impl FnOnce() -> nagori_core::Result<()> + Send + 'static {
    let reopened = state.palette_reopen_probe(session);
    move || {
        if reopened() {
            return Err(AppError::Paste {
                reason: PasteFailureReason::PreviousAppLost,
                message: "the palette was opened again before the paste; nothing was pasted"
                    .to_owned(),
            });
        }
        Ok(())
    }
}

/// The precheck a paste from a palette kept open hands to the clipboard lease:
/// refuse unless the showing is still kept open with the target the paste took
/// (`expected`). The palette was never hidden for the paste, so there is no
/// reopening to look for; instead a close (Escape, the shortcut), a release,
/// the user moving to another app, or the activation feed stopping or losing
/// track of the app in front all stop the keystroke.
fn unless_kept_target_moved(
    state: &AppState,
    session: PaletteTicket,
    expected: Option<RestoreTarget>,
) -> impl FnOnce() -> nagori_core::Result<()> + Send + 'static {
    let current = state.kept_open_target_probe(session);
    move || {
        if current().is_ok_and(|now| now == expected) {
            return Ok(());
        }
        Err(AppError::Paste {
            reason: PasteFailureReason::PreviousAppLost,
            message: "the palette was closed or the app to paste into changed before the \
                      paste; nothing was pasted"
                .to_owned(),
        })
    }
}

/// Which representation a palette paste should write back to the clipboard.
///
/// Both palette paste commands share the same hide → restore-focus →
/// auto-paste → diagnostics orchestration ([`run_palette_paste`]); they differ
/// only in this copy step. `Format` is the default Enter / alternate-format
/// paste (Preserve copy-back of the publishable set, or plain text); the
/// `Option` resolves to the user's `paste_format_default` when absent.
/// `Representation` is the "paste as <format>" picker, publishing exactly the
/// chosen MIME. `Text` is a quick-action result: published as plain text and
/// never stored, so it has no entry to record as the last paste.
enum PaletteCopyTarget {
    Format(PickedEntry, Option<PasteFormat>),
    Representation(PickedEntry, String),
    Text(String),
    Combined(Vec<CombinePart>, CombineSeparator),
}

/// The entry a palette command acts on, with the content hash its row carried.
/// The copy is refused if the entry holds another body by then. Rows that
/// cannot be edited (images, files, masked entries) carry no hash.
struct PickedEntry {
    id: EntryId,
    content_hash: Option<String>,
}

impl PickedEntry {
    fn parse(id: &str, content_hash: Option<String>) -> CommandResult<Self> {
        Ok(Self {
            id: parse_entry_id(id)?,
            content_hash,
        })
    }
}

/// The palette showing a palette command acts for. `requested` is the showing
/// the palette sent the command from (`PaletteTicket::id`, learned through
/// `current_palette_session`); a command for a showing that is no longer the
/// open one — the palette was dismissed, or dismissed and shown again, while
/// the request was on its way — gets none and is dropped, so it can never act
/// for (paste into, hide, or copy over) a later showing. Without a number (the
/// palette had not learned it yet) the open showing is used.
fn palette_command_ticket(state: &AppState, requested: Option<u64>) -> Option<PaletteTicket> {
    match requested {
        Some(id) => {
            let ticket = PaletteTicket::from_id(id);
            state.palette_session_is_current(ticket).then_some(ticket)
        }
        None => state.palette_ticket(),
    }
}

#[tauri::command]
pub async fn paste_entry_from_palette(
    app: AppHandle,
    state: State<'_, AppState>,
    entry_id: String,
    format: Option<PasteFormatDto>,
    session: Option<u64>,
    content_hash: Option<String>,
) -> CommandResult<()> {
    let entry = PickedEntry::parse(&entry_id, content_hash)?;
    run_palette_paste(
        &app,
        &state,
        PaletteCopyTarget::Format(entry, format.map(Into::into)),
        session,
    )
    .await
}

/// Paste a single chosen representation of an entry from the palette (the
/// "paste as PNG / plain text / files" picker). Shares the focus-restore /
/// auto-paste / diagnostics path with [`paste_entry_from_palette`]; only the
/// clipboard write differs (exactly the picked MIME, never the primary).
#[tauri::command]
pub async fn paste_entry_representation_from_palette(
    app: AppHandle,
    state: State<'_, AppState>,
    entry_id: String,
    mime: String,
    session: Option<u64>,
    content_hash: Option<String>,
) -> CommandResult<()> {
    let entry = PickedEntry::parse(&entry_id, content_hash)?;
    run_palette_paste(
        &app,
        &state,
        PaletteCopyTarget::Representation(entry, mime),
        session,
    )
    .await
}

/// Paste a quick-action result into the app the palette was opened from,
/// through the same hide → restore-focus → auto-paste path as an entry. The
/// result is not added to the history; keeping it stays the explicit
/// "save" action.
#[tauri::command]
pub async fn paste_text_from_palette(
    app: AppHandle,
    state: State<'_, AppState>,
    text: String,
    session: Option<u64>,
) -> CommandResult<()> {
    run_palette_paste(&app, &state, PaletteCopyTarget::Text(text), session).await
}

/// Copy a quick-action result to the clipboard without adding it to the
/// history. The palette stays open so the result can still be saved.
/// `selected_from` is the whole text when `text` is only a selected part of it.
#[tauri::command]
pub async fn copy_text_from_palette(
    state: State<'_, AppState>,
    text: String,
    selected_from: Option<String>,
    session: Option<u64>,
) -> CommandResult<()> {
    copy_text_while_palette_open(&state, text, selected_from, session).await
}

/// The flow behind [`copy_text_from_palette`]. Same rule as the palette paste
/// and copy: once the palette is dismissed (before the request, while it waits
/// for the lease, or while the write is prepared) the result is not written
/// over what the user copied since.
async fn copy_text_while_palette_open(
    state: &AppState,
    text: String,
    selected_from: Option<String>,
    requested: Option<u64>,
) -> CommandResult<()> {
    let Some(session) = palette_command_ticket(state, requested) else {
        return Err(CommandError::cancelled());
    };
    let mut lease = state.runtime.clipboard_lease().await;
    lease.require_before_publish(unless_palette_dismissed(state, session));
    let published = match selected_from {
        Some(source) => lease.publish_selection(text, source).await,
        None => lease.publish_text(text).await,
    };
    published
        .map(drop)
        .map_err(|err| copy_failure(state, session, err))
}

/// List the distinct representations the selected entry can be pasted as,
/// driving the desktop "paste as <format>" picker. Returns an empty list for
/// entries with nothing extra to offer (or `Blocked` rows); the caller then
/// tells the user there is no other format rather than pasting.
#[tauri::command]
pub async fn list_paste_options(
    state: State<'_, AppState>,
    entry_id: String,
) -> CommandResult<Vec<PasteOptionDto>> {
    let entry_id = parse_entry_id(&entry_id)?;
    let options = state.runtime.list_paste_options(entry_id).await?;
    Ok(options.iter().map(PasteOptionDto::from_option).collect())
}

/// The copy step of [`run_palette_paste`]. Returns the publish and the entry it
/// was for, if it was for one.
async fn copy_palette_target(
    lease: &mut ClipboardLease,
    copy: PaletteCopyTarget,
    default_format: PasteFormat,
) -> nagori_core::Result<(ClipboardPublish, Option<EntryId>)> {
    match copy {
        PaletteCopyTarget::Format(entry, format) => {
            lease.expect_content(entry.content_hash);
            lease
                .copy_entry_with_format(entry.id, format.unwrap_or(default_format))
                .await
                .map(|publish| (publish, Some(entry.id)))
        }
        PaletteCopyTarget::Representation(entry, mime) => {
            lease.expect_content(entry.content_hash);
            lease
                .copy_entry_representation(entry.id, &mime)
                .await
                .map(|publish| (publish, Some(entry.id)))
        }
        PaletteCopyTarget::Text(text) => lease.publish_text(text).await.map(|p| (p, None)),
        PaletteCopyTarget::Combined(parts, separator) => lease
            .copy_entries_combined(&parts, separator)
            .await
            .map(|(publish, id)| (publish, Some(id))),
    }
}

/// The shared palette-paste flow: copy the chosen representation, hide the
/// palette, restore the source app's focus, then — when auto-paste is on —
/// synthesise the keystroke, emitting `nagori://paste_failed` for the failures
/// that strand behind the now-hidden window. The copy runs *before* the palette
/// hides so a copy error still surfaces in the visible palette.
async fn run_palette_paste(
    app: &impl PaletteWindow,
    state: &AppState,
    copy: PaletteCopyTarget,
    requested: Option<u64>,
) -> CommandResult<()> {
    // The palette showing this paste belongs to. A request that arrives after
    // the palette was dismissed (or reopened) is dropped: there is no target
    // to restore, and pasting anyway would type into whatever the user moved
    // on to.
    let Some(session) = palette_command_ticket(state, requested) else {
        return Err(CommandError::cancelled());
    };
    // A palette kept open pastes into the app the user was in last when the
    // request came in. Taken now, before any wait: switching apps while the
    // copy is prepared moves the target, and must stop this paste rather than
    // send it to the app the user went to next.
    let kept_target = state.kept_open_palette_target(session).ok();
    // A failure here leaves the palette up with its session intact, so the
    // user can retry against the same restore target.
    let settings = state.runtime.get_settings().await?;
    // One lease spans the copy, the window hide, the focus restore, the paste
    // delay, and the synthesis. Nothing else in the process can publish to the
    // clipboard inside that window, and the `ClipboardPublish` it mints is what
    // authorises the synthesis below to act on this clip — see
    // `nagori_daemon::ClipboardLease`.
    let mut lease = state.runtime.clipboard_lease().await;
    // Loading settings and waiting for the lease (another paste may hold it)
    // leave time to press Escape or click away; drop the paste before touching
    // the clipboard when that happened.
    if !state.palette_session_is_current(session) {
        return Err(CommandError::cancelled());
    }
    // Reading the entry and preparing the write (a large image) take time as
    // well; the lease asks once more right before writing.
    lease.require_before_publish(unless_palette_dismissed(state, session));
    let copied = copy_palette_target(&mut lease, copy, settings.paste_format_default).await;
    let (publish, entry_id) = copied.map_err(|err| copy_failure(state, session, err))?;
    // The write itself can take a while (a large image). If the palette was
    // dismissed while it ran, the clipboard keeps the entry but nothing else
    // happens: no hide (a reopened palette is a new showing), no focus change,
    // no keystroke. Otherwise this paste ends the showing and takes its target
    // before the hide, so the hide's own dismissal cannot clear it first.
    //
    // A showing the user kept open stays up instead: the paste borrows its
    // current target (the app the user was in last) and leaves the showing
    // open for the next paste. The palette is not hidden, so re-focusing the
    // target is what moves the keystroke out of the palette, and a target the
    // platform cannot re-focus stops the paste (see `restore_kept_open_focus`).
    let kept_open = kept_target.is_some();
    let restore_target = if let Some(target) = kept_target {
        // Released or closed while the copy ran: nothing more for this paste.
        let Ok(now) = state.kept_open_palette_target(session) else {
            return Err(CommandError::cancelled());
        };
        if now != target {
            let message = "auto-paste skipped: another app came to the front while the entry was \
                           copied — copy succeeded, paste manually"
                .to_owned();
            app.paste_failed(&message, &PasteFailureReason::PreviousAppLost, session);
            return Err(CommandError::from(AppError::Paste {
                reason: PasteFailureReason::PreviousAppLost,
                message,
            }));
        }
        target
    } else {
        let Ok(target) = state.finish_palette_session(session) else {
            return Err(CommandError::cancelled());
        };
        app.hide_palette()?;
        target
    };

    // Re-focus the app the user came from *regardless* of the auto-paste
    // setting. The snapshot was taken at `open_palette` time, so it is the
    // source they copied from / want to paste back into.
    //   * auto-paste ON  — focus must be back on the target before we
    //     synthesise ⌘V, or the keystroke lands in Nagori's own webview.
    //   * auto-paste OFF — the user pastes manually, so handing focus back
    //     means their next ⌘V lands in the right window without first
    //     clicking to re-activate it. Skipping the restore here (the
    //     previous behaviour) left the user's source window in the
    //     background, so ⌘V did nothing until they clicked it — the poor
    //     UX this restore fixes.
    // macOS dispatches on `bundle_id`; Windows re-foregrounds the HWND
    // captured in `native_handle` via `SetForegroundWindow`; Linux Wayland
    // recorded `None`, so this is a no-op and the compositor's own
    // post-hide focus handoff already returns focus to the source surface.
    let restored = if kept_open {
        restore_kept_open_focus(state, restore_target.as_ref()).await
    } else {
        restore_focus(state, restore_target.as_ref()).await
    };

    // Default, alternate, and explicit representation output share this policy.
    // Focus is already handed back, so a manual ⌘V works when auto-paste is off.
    if !settings.auto_paste_enabled {
        // Copy succeeded and we tried to restore focus. A restore failure
        // here only costs the user one manual click, so log it but do not
        // raise a hard error — there is no auto-paste step to "skip".
        if let Err(err) = restored {
            tracing::warn!(error = %err, "palette_previous_app_restore_failed");
        }
        return Ok(());
    }

    // Synthesising: a restore failure means the synthesised paste would
    // land in nagori itself, so surface it. The palette window is already
    // hidden above, so a returned `Err` only reaches the now-invisible
    // `searchState.errorMessage` — emit `nagori://paste_failed` so the
    // App-level toast (Settings window or palette on re-open) shows the
    // failure with the "copy succeeded" framing.
    if let Err(err) = restored {
        tracing::warn!(error = %err, "palette_previous_app_restore_failed");
        // Sanitize before surfacing: the bare `{err}` Display can leak
        // platform diagnostics into the toast. Convert through `CommandError`
        // and reuse its curated `message`, preserving the underlying
        // `code`/`recoverable` so the frontend's i18n + retry policy still
        // see the real cause (same contract as the auto-paste block below).
        // The failure mode here is specifically "couldn't re-focus the source
        // app", so tag it `PreviousAppLost` regardless of the underlying
        // adapter error. (A `None` target is the normal Wayland path and never
        // reaches here; on macOS / Windows it means the capture failed.)
        let cmd_err: CommandError = err.into();
        let message = format!(
            "auto-paste skipped: failed to restore frontmost app — copy succeeded, paste manually. Underlying error: {}",
            cmd_err.message
        );
        app.paste_failed(&message, &PasteFailureReason::PreviousAppLost, session);
        return Err(CommandError { message, ..cmd_err });
    }

    // Defensive clamp at the use site: `save_settings` already rejects values
    // above `MAX_PASTE_DELAY_MS`, but a stale settings row written by an
    // older daemon, a hand-edited DB, or a future field-rename refactor
    // could still surface `u64::MAX` here. Clamping locally keeps the
    // palette responsive even when the persistence-layer guard is bypassed.
    let delay_ms = settings.paste_delay_ms.min(MAX_PASTE_DELAY_MS);
    tokio::time::sleep(Duration::from_millis(delay_ms)).await;

    // Surface paste failures (Accessibility revoked, Noop controller on
    // unsupported platforms, etc.) — the palette previously rendered them
    // as silent successes which made "auto-paste did nothing" undebuggable
    // for users. The clipboard write itself already succeeded above, so
    // the user can still ⌘V manually after dismissing the error toast.
    // The palette window is hidden by this point, so a returned `Err`
    // alone strands the error inside the now-invisible
    // `searchState.errorMessage`. Emit `nagori://paste_failed` so the
    // App-level toast surfaces it on re-open (or in the open Settings
    // window) with the "copy succeeded" framing intact.
    //
    // Focus was handed back before the delay, and anything can take it during
    // the wait — the user clicking another window, an app raising a dialog —
    // so the synthesis call confirms the restored target is still in front
    // right before posting the keys and falls back to copy-only otherwise.
    // Reopening the palette is checked as well, as the last step before the
    // keystroke: the platform check cannot catch it on Linux, where there is
    // no target to compare against and the keys would land in the palette's
    // own search box.
    // A palette kept open is never hidden or reopened, so what must still
    // hold is that it is still kept open with the target this paste took.
    let precheck: Box<dyn FnOnce() -> nagori_core::Result<()> + Send> = if kept_open {
        Box::new(unless_kept_target_moved(
            state,
            session,
            restore_target.clone(),
        ))
    } else {
        Box::new(unless_palette_reopened(state, session))
    };
    if let Err(err) = lease
        .paste_frontmost_into_checked(publish, restore_target, precheck)
        .await
    {
        tracing::warn!(error = %err, "palette_auto_paste_failed");
        // Preserve the original `code`/`recoverable` so the frontend's
        // i18n routing and retry policy still see the underlying cause,
        // but build the user-facing message from the *sanitized*
        // `cmd_err.message` (not the bare `AppError` Display, which can
        // leak storage/platform diagnostics) and keep the "copy succeeded"
        // framing so the user knows the clipboard write already landed.
        let reason = paste_failure_reason(&err);
        let cmd_err: CommandError = err.into();
        let message = synthesis_failure_message(&reason, &cmd_err.message);
        app.paste_failed(&message, &reason, session);
        return Err(CommandError { message, ..cmd_err });
    }
    if let Some(entry_id) = entry_id {
        state.record_last_pasted(entry_id);
    }
    Ok(())
}

#[tauri::command]
pub async fn copy_entry_from_palette(
    app: AppHandle,
    state: State<'_, AppState>,
    entry_id: String,
    session: Option<u64>,
    content_hash: Option<String>,
) -> CommandResult<()> {
    let entry = PickedEntry::parse(&entry_id, content_hash)?;
    // Same session rule as the paste path: a copy requested from a palette
    // that has since been dismissed is dropped, and one whose palette was
    // dismissed (or reopened) during the copy must not hide what is on screen.
    copy_from_palette(&app, &state, entry, session).await
}

/// The palette copy flow behind [`copy_entry_from_palette`], over the
/// [`PaletteWindow`] seam so tests can drive it without a Tauri app.
async fn copy_from_palette(
    app: &impl PaletteWindow,
    state: &AppState,
    entry: PickedEntry,
    requested: Option<u64>,
) -> CommandResult<()> {
    // A showing kept open when the copy is asked for stays up on it, with its
    // focus where it is. Decided now, like a paste's target, so the palette's
    // own record of how the showing ends agrees with what happens here.
    let kept_open = palette_command_ticket(state, requested)
        .is_some_and(|ticket| state.palette_kept_open(ticket));
    let session = copy_entry_while_palette_open(state, entry, requested).await?;
    if kept_open {
        return Ok(());
    }
    if state.finish_palette_session(session).is_err() {
        return Err(CommandError::cancelled());
    }
    app.hide_palette()
}

/// Copy an entry and leave the palette open on it, for the preview's copy
/// button. Same session rule as [`copy_entry_from_palette`], without the hide.
#[tauri::command]
pub async fn copy_entry_in_palette(
    state: State<'_, AppState>,
    entry_id: String,
    session: Option<u64>,
    content_hash: Option<String>,
) -> CommandResult<()> {
    let entry = PickedEntry::parse(&entry_id, content_hash)?;
    copy_entry_while_palette_open(&state, entry, session)
        .await
        .map(drop)
}

/// The copy shared by [`copy_from_palette`] and [`copy_entry_in_palette`].
/// Returns the palette session it copied for, which a caller that goes on to
/// hide the palette must still find current.
async fn copy_entry_while_palette_open(
    state: &AppState,
    entry: PickedEntry,
    requested: Option<u64>,
) -> CommandResult<PaletteTicket> {
    let Some(session) = palette_command_ticket(state, requested) else {
        return Err(CommandError::cancelled());
    };
    // Take the lease here rather than through `runtime.copy_entry`, so the
    // showing can be re-checked after waiting for it (another paste may hold
    // it): a copy whose palette was dismissed meanwhile must not overwrite
    // whatever the user copied since.
    let mut lease = state.runtime.clipboard_lease().await;
    if !state.palette_session_is_current(session) {
        return Err(CommandError::cancelled());
    }
    lease.require_before_publish(unless_palette_dismissed(state, session));
    lease.expect_content(entry.content_hash);
    // Copy-only: no paste follows, so the publish token is not needed.
    lease
        .copy_entry_with_format(entry.id, PasteFormat::Preserve)
        .await
        .map(drop)
        .map_err(|err| copy_failure(state, session, err))?;
    Ok(session)
}

/// Concatenate the text of the selected entries in the given order with
/// `separator` between them, store the result as one entry, and publish it to
/// the system clipboard. Used by the palette's bulk copy action.
///
/// The admission rules — duplicate ids collapsed, the selection capped at
/// `nagori_core::MAX_COMBINED_COPY_ENTRIES`, the join refused once it would
/// exceed `MAX_ENTRY_SIZE_BYTES`, or once a part is not the entry the palette
/// showed any more — live in `NagoriRuntime::copy_entries_combined` so the join
/// is bounded before any body is read. The palette names only the entries it
/// expects in the join, each with the content hash its row carried.
#[tauri::command]
pub async fn copy_entries_combined(
    state: State<'_, AppState>,
    parts: Vec<CombinePart>,
    separator: CombineSeparator,
    session: Option<u64>,
) -> CommandResult<()> {
    copy_combined_while_palette_open(&state, &parts, separator, session).await
}

/// Join the selected entries like [`copy_entries_combined`] and paste the
/// joined text into the app the palette was opened from, through the same
/// hide → restore-focus → auto-paste path as a single entry.
#[tauri::command]
pub async fn paste_entries_combined(
    app: AppHandle,
    state: State<'_, AppState>,
    parts: Vec<CombinePart>,
    separator: CombineSeparator,
    session: Option<u64>,
) -> CommandResult<()> {
    run_palette_paste(
        &app,
        &state,
        PaletteCopyTarget::Combined(parts, separator),
        session,
    )
    .await
}

/// What a combined copy / paste of `parts` would produce, for the palette's
/// combined preview: the start of the joined text with its line breaks and
/// indentation, how many entries the join takes, and whether it would be
/// refused for size. Reads only; nothing is stored or published.
#[tauri::command]
pub async fn preview_entries_combined(
    state: State<'_, AppState>,
    parts: Vec<CombinePart>,
    separator: CombineSeparator,
) -> CommandResult<CombinedPreviewDto> {
    let preview = state
        .runtime
        .preview_entries_combined(&parts, separator)
        .await?;
    Ok(preview.into())
}

/// The flow behind [`copy_entries_combined`]. A bulk copy reads every selected
/// entry first; like the single copy, it is dropped when the palette is
/// dismissed before the write, without storing the combined clip.
async fn copy_combined_while_palette_open(
    state: &AppState,
    parts: &[CombinePart],
    separator: CombineSeparator,
    requested: Option<u64>,
) -> CommandResult<()> {
    let Some(session) = palette_command_ticket(state, requested) else {
        return Err(CommandError::cancelled());
    };
    let mut lease = state.runtime.clipboard_lease().await;
    lease.require_before_publish(unless_palette_dismissed(state, session));
    lease
        .copy_entries_combined(parts, separator)
        .await
        .map(drop)
        .map_err(|err| copy_failure(state, session, err))
}

/// Re-paste the entry the user most recently pasted via the palette,
/// falling back to the recency-list head when no paste has happened yet
/// or the tracked id has been retention-swept. The shared `AppState`
/// helper backs both this command and the `RepasteLast` secondary hotkey.
#[tauri::command]
pub async fn repaste_last(state: State<'_, AppState>) -> CommandResult<()> {
    match state.repaste_last_or_recency().await {
        Ok(()) => Ok(()),
        Err(AppError::NotFound) => Err(CommandError::invalid_input("no recent entry to re-paste")),
        Err(err) => Err(err.into()),
    }
}

#[cfg(test)]
mod palette_session_tests {
    //! A palette paste must belong to the palette showing it started in. Each
    //! test dismisses (or dismisses and reopens) the palette at one of the
    //! points where the paste awaits — before it starts, on the clipboard
    //! lease, during the copy, during the paste delay — and checks that
    //! nothing is copied, hidden or typed for a showing that has ended.

    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use async_trait::async_trait;
    use nagori_core::{ClipboardEntry, ClipboardSequence, ClipboardSnapshot, SourceApp};
    use nagori_platform::{
        ClipboardReader, ClipboardWriter, MemoryClipboard, PasteController, PasteResult,
        PreparedClipboardWrite, SelfWriteTracking,
    };
    use tokio::sync::Notify;

    use super::*;
    use crate::state::Frontmost;
    use crate::state::test_support::build_test_state_with;

    #[derive(Default)]
    struct RecordingWindow {
        hidden: AtomicUsize,
        hid: Notify,
        failures: Mutex<Vec<&'static str>>,
        failure_sessions: Mutex<Vec<u64>>,
    }

    impl PaletteWindow for RecordingWindow {
        fn hide_palette(&self) -> CommandResult<()> {
            self.hidden.fetch_add(1, Ordering::SeqCst);
            self.hid.notify_one();
            Ok(())
        }

        fn paste_failed(
            &self,
            _message: &str,
            reason: &PasteFailureReason,
            session: PaletteTicket,
        ) {
            self.failures.lock().unwrap().push(reason.token());
            self.failure_sessions.lock().unwrap().push(session.id());
        }
    }

    impl RecordingWindow {
        fn hidden(&self) -> usize {
            self.hidden.load(Ordering::SeqCst)
        }

        fn failures(&self) -> Vec<&'static str> {
            self.failures.lock().unwrap().clone()
        }

        fn failure_sessions(&self) -> Vec<u64> {
            self.failure_sessions.lock().unwrap().clone()
        }
    }

    /// Records the target each synthesised paste was aimed at.
    #[derive(Default)]
    struct RecordingPaste {
        targets: Mutex<Vec<Option<String>>>,
    }

    #[async_trait]
    impl PasteController for RecordingPaste {
        async fn paste_frontmost(&self) -> nagori_core::Result<PasteResult> {
            self.paste_frontmost_into(None).await
        }

        async fn paste_frontmost_into(
            &self,
            target: Option<&RestoreTarget>,
        ) -> nagori_core::Result<PasteResult> {
            self.targets
                .lock()
                .unwrap()
                .push(target.and_then(|target| target.source.bundle_id.clone()));
            Ok(PasteResult {
                pasted: true,
                message: None,
            })
        }
    }

    impl RecordingPaste {
        fn targets(&self) -> Vec<Option<String>> {
            self.targets.lock().unwrap().clone()
        }
    }

    /// A memory clipboard whose writes can be held until the test lets them
    /// through, standing in for a slow copy. With `hold_preparation` it holds
    /// the step before the write instead (reading a large entry), and with
    /// `hold_probe` it reports tracked self-writes and holds the
    /// pre-keystroke sequence probe.
    #[derive(Default)]
    struct HeldClipboard {
        inner: MemoryClipboard,
        hold: bool,
        hold_preparation: bool,
        entered: Notify,
        release: Notify,
        hold_probe: bool,
        probe_entered: Notify,
        probe_release: Notify,
    }

    impl HeldClipboard {
        fn held() -> Self {
            Self {
                hold: true,
                ..Self::default()
            }
        }

        fn held_preparation() -> Self {
            Self {
                hold_preparation: true,
                ..Self::default()
            }
        }

        fn held_probe() -> Self {
            Self {
                hold_probe: true,
                ..Self::default()
            }
        }

        async fn gate(&self) {
            if self.hold {
                self.entered.notify_one();
                self.release.notified().await;
            }
        }
    }

    #[async_trait]
    impl ClipboardReader for HeldClipboard {
        async fn current_snapshot(&self) -> nagori_core::Result<ClipboardSnapshot> {
            self.inner.current_snapshot().await
        }

        async fn current_sequence(&self) -> nagori_core::Result<ClipboardSequence> {
            if self.hold_probe {
                self.probe_entered.notify_one();
                self.probe_release.notified().await;
            }
            self.inner.current_sequence().await
        }

        fn matches_self_write(&self, _sequence: &ClipboardSequence) -> bool {
            self.hold_probe
        }

        fn self_write_tracking(&self) -> SelfWriteTracking {
            if self.hold_probe {
                SelfWriteTracking::Stable
            } else {
                SelfWriteTracking::Untracked
            }
        }
    }

    #[async_trait]
    impl ClipboardWriter for HeldClipboard {
        async fn write_entry(&self, entry: &ClipboardEntry) -> nagori_core::Result<()> {
            self.gate().await;
            self.inner.write_entry(entry).await
        }

        async fn write_plain(&self, entry: &ClipboardEntry) -> nagori_core::Result<()> {
            self.gate().await;
            self.inner.write_plain(entry).await
        }

        async fn write_text(&self, text: &str) -> nagori_core::Result<()> {
            self.gate().await;
            self.inner.write_text(text).await
        }

        async fn prepare_plain(
            self: Arc<Self>,
            entry: ClipboardEntry,
        ) -> nagori_core::Result<PreparedClipboardWrite> {
            if self.hold_preparation {
                self.entered.notify_one();
                self.release.notified().await;
            }
            Ok(PreparedClipboardWrite::new(async move {
                self.write_plain(&entry).await
            }))
        }
    }

    struct Harness {
        state: AppState,
        window: RecordingWindow,
        clipboard: Arc<HeldClipboard>,
        paste: Arc<RecordingPaste>,
    }

    async fn harness(clipboard: HeldClipboard, paste_delay_ms: u64) -> Harness {
        let clipboard = Arc::new(clipboard);
        let paste = Arc::new(RecordingPaste::default());
        let state = build_test_state_with(clipboard.clone(), Some(paste.clone()));
        let mut settings = state.runtime.get_settings().await.expect("settings");
        settings.auto_paste_enabled = true;
        settings.paste_delay_ms = paste_delay_ms;
        state
            .runtime
            .save_settings(settings)
            .await
            .expect("save settings");
        // As in the running app, where the platform's activation feed is
        // reporting; tests of a silent feed switch it off.
        state.set_activation_feed_live(true);
        Harness {
            state,
            window: RecordingWindow::default(),
            clipboard,
            paste,
        }
    }

    fn target(bundle_id: &str) -> RestoreTarget {
        RestoreTarget {
            source: SourceApp {
                bundle_id: Some(bundle_id.to_owned()),
                name: None,
                executable_path: None,
            },
            // Windows identifies the target by its window handle.
            native_handle: Some(1),
            snapshot_pid: Some(1),
        }
    }

    fn text(value: &str) -> PaletteCopyTarget {
        PaletteCopyTarget::Text(value.to_owned())
    }

    fn assert_cancelled(result: CommandResult<()>) {
        let err = result.expect_err("the paste should have been dropped");
        assert_eq!(err.code, "cancelled");
    }

    /// Drive `paste` until it is parked on something the test controls.
    async fn run_until_parked<F: Future + Unpin>(paste: &mut F) {
        assert!(
            tokio::time::timeout(Duration::from_millis(50), paste)
                .await
                .is_err(),
            "the paste finished instead of waiting"
        );
    }

    #[tokio::test]
    async fn pastes_into_the_target_its_showing_opened_with() {
        let h = harness(HeldClipboard::default(), 0).await;
        h.state
            .begin_palette_session_with(Some(target("com.example.editor")));

        run_palette_paste(&h.window, &h.state, text("hello"), None)
            .await
            .expect("paste");

        assert_eq!(h.clipboard.inner.current_text().as_deref(), Some("hello"));
        assert_eq!(h.window.hidden(), 1);
        assert_eq!(h.paste.targets(), [Some("com.example.editor".to_owned())]);
        assert_eq!(h.state.palette_ticket(), None);
    }

    #[tokio::test]
    async fn a_palette_kept_open_pastes_into_the_app_the_user_was_in_last_and_stays_up() {
        let h = harness(HeldClipboard::default(), 0).await;
        h.state
            .begin_palette_session_with(Some(target("com.example.editor")));
        let ticket = h.state.palette_ticket().expect("open");
        assert!(h.state.set_palette_kept_open(ticket, true));

        run_palette_paste(&h.window, &h.state, text("first"), None)
            .await
            .expect("paste");
        // The user moves on to another app and comes back to the palette.
        h.state
            .note_app_activated(Frontmost::Other(target("com.example.browser")));
        h.state.note_app_activated(Frontmost::Own);
        run_palette_paste(&h.window, &h.state, text("second"), Some(ticket.id()))
            .await
            .expect("paste");

        assert_eq!(h.clipboard.inner.current_text().as_deref(), Some("second"));
        assert_eq!(h.window.hidden(), 0);
        assert_eq!(
            h.paste.targets(),
            [
                Some("com.example.editor".to_owned()),
                Some("com.example.browser".to_owned())
            ]
        );
        // The showing is still the open one, still kept open.
        assert_eq!(h.state.palette_ticket(), Some(ticket));
        assert!(h.state.palette_kept_open(ticket));
    }

    #[tokio::test]
    async fn a_palette_kept_open_without_a_known_target_copies_and_asks_for_a_manual_paste() {
        let h = harness(HeldClipboard::default(), 0).await;
        h.state.begin_palette_session_with(None);
        let ticket = h.state.palette_ticket().expect("open");
        assert!(h.state.set_palette_kept_open(ticket, true));

        let result = run_palette_paste(&h.window, &h.state, text("hello"), None).await;

        assert!(result.is_err());
        assert_eq!(h.clipboard.inner.current_text().as_deref(), Some("hello"));
        assert!(h.paste.targets().is_empty());
        assert_eq!(h.window.failures(), ["previousAppLost"]);
        assert_eq!(h.window.hidden(), 0);
        assert!(h.state.palette_kept_open(ticket));
    }

    #[tokio::test]
    async fn a_kept_palette_paste_stops_when_another_app_comes_to_the_front_meanwhile() {
        let h = harness(HeldClipboard::default(), 0).await;
        h.state
            .begin_palette_session_with(Some(target("com.example.editor")));
        let ticket = h.state.palette_ticket().expect("open");
        assert!(h.state.set_palette_kept_open(ticket, true));
        let lease = h.state.runtime.clipboard_lease().await;
        let paste = run_palette_paste(&h.window, &h.state, text("hello"), None);
        tokio::pin!(paste);
        run_until_parked(&mut paste).await;

        // The user switches apps while the paste waits.
        h.state
            .note_app_activated(Frontmost::Other(target("com.example.browser")));
        drop(lease);

        assert!(paste.await.is_err());
        assert_eq!(h.clipboard.inner.current_text().as_deref(), Some("hello"));
        assert!(h.paste.targets().is_empty());
        assert_eq!(h.window.failures(), ["previousAppLost"]);
        assert!(h.state.palette_kept_open(ticket));
    }

    #[tokio::test]
    async fn a_kept_palette_closed_during_the_paste_delay_sends_no_keystroke() {
        let h = harness(HeldClipboard::default(), 400).await;
        h.state
            .begin_palette_session_with(Some(target("com.example.editor")));
        let ticket = h.state.palette_ticket().expect("open");
        assert!(h.state.set_palette_kept_open(ticket, true));
        let paste = run_palette_paste(&h.window, &h.state, text("hello"), None);
        tokio::pin!(paste);
        run_until_parked(&mut paste).await;

        h.state.end_palette_session();

        assert!(paste.await.is_err());
        assert!(h.paste.targets().is_empty());
        assert_eq!(h.window.failures(), ["previousAppLost"]);
    }

    #[tokio::test]
    async fn a_kept_palette_does_not_paste_while_the_activation_feed_is_silent() {
        let h = harness(HeldClipboard::default(), 0).await;
        h.state.set_activation_feed_live(false);
        h.state
            .begin_palette_session_with(Some(target("com.example.editor")));
        let ticket = h.state.palette_ticket().expect("open");
        assert!(h.state.set_palette_kept_open(ticket, true));

        let result = run_palette_paste(&h.window, &h.state, text("hello"), None).await;

        // The copy lands; the keystroke does not go to a target that may be
        // stale, and the user is asked to paste by hand.
        assert!(result.is_err());
        assert_eq!(h.clipboard.inner.current_text().as_deref(), Some("hello"));
        assert!(h.paste.targets().is_empty());
        assert_eq!(h.window.failures(), ["previousAppLost"]);
        assert_eq!(h.window.hidden(), 0);
    }

    #[tokio::test]
    async fn an_ordinary_paste_does_not_need_the_activation_feed() {
        let h = harness(HeldClipboard::default(), 0).await;
        h.state.set_activation_feed_live(false);
        h.state
            .begin_palette_session_with(Some(target("com.example.editor")));

        run_palette_paste(&h.window, &h.state, text("hello"), None)
            .await
            .expect("paste");

        assert_eq!(h.paste.targets(), [Some("com.example.editor".to_owned())]);
        assert_eq!(h.window.hidden(), 1);
    }

    #[tokio::test]
    async fn a_kept_palette_paste_stops_when_the_feed_falls_silent_during_the_delay() {
        let h = harness(HeldClipboard::default(), 400).await;
        h.state
            .begin_palette_session_with(Some(target("com.example.editor")));
        let ticket = h.state.palette_ticket().expect("open");
        assert!(h.state.set_palette_kept_open(ticket, true));
        let paste = run_palette_paste(&h.window, &h.state, text("hello"), None);
        tokio::pin!(paste);
        run_until_parked(&mut paste).await;

        h.state.set_activation_feed_live(false);

        assert!(paste.await.is_err());
        assert!(h.paste.targets().is_empty());
        assert_eq!(h.window.failures(), ["previousAppLost"]);
        assert!(h.state.palette_kept_open(ticket));
    }

    #[tokio::test]
    async fn a_kept_palette_paste_stops_when_the_app_in_front_is_lost_during_the_delay() {
        let h = harness(HeldClipboard::default(), 400).await;
        h.state
            .begin_palette_session_with(Some(target("com.example.editor")));
        let ticket = h.state.palette_ticket().expect("open");
        assert!(h.state.set_palette_kept_open(ticket, true));
        let paste = run_palette_paste(&h.window, &h.state, text("hello"), None);
        tokio::pin!(paste);
        run_until_parked(&mut paste).await;

        h.state.note_app_activated(Frontmost::Unidentified);

        assert!(paste.await.is_err());
        assert!(h.paste.targets().is_empty());
        assert_eq!(h.window.failures(), ["previousAppLost"]);
    }

    #[tokio::test]
    async fn a_paste_after_the_kept_palette_was_released_hides_it_again() {
        let h = harness(HeldClipboard::default(), 0).await;
        h.state
            .begin_palette_session_with(Some(target("com.example.editor")));
        let ticket = h.state.palette_ticket().expect("open");
        assert!(h.state.set_palette_kept_open(ticket, true));
        assert!(!h.state.set_palette_kept_open(ticket, false));

        run_palette_paste(&h.window, &h.state, text("hello"), None)
            .await
            .expect("paste");

        assert_eq!(h.window.hidden(), 1);
        assert_eq!(h.state.palette_ticket(), None);
    }

    #[tokio::test]
    async fn drops_a_paste_that_arrives_after_the_palette_closed() {
        let h = harness(HeldClipboard::default(), 0).await;
        h.state
            .begin_palette_session_with(Some(target("com.example.editor")));
        h.state.end_palette_session();

        assert_cancelled(run_palette_paste(&h.window, &h.state, text("hello"), None).await);

        assert_eq!(h.clipboard.inner.current_text(), None);
        assert_eq!(h.window.hidden(), 0);
        assert!(h.paste.targets().is_empty());
    }

    #[tokio::test]
    async fn drops_a_paste_whose_palette_closes_while_it_waits_for_the_lease() {
        let h = harness(HeldClipboard::default(), 0).await;
        h.state
            .begin_palette_session_with(Some(target("com.example.editor")));
        let lease = h.state.runtime.clipboard_lease().await;
        let paste = run_palette_paste(&h.window, &h.state, text("hello"), None);
        tokio::pin!(paste);
        run_until_parked(&mut paste).await;

        h.state.end_palette_session();
        drop(lease);

        assert_cancelled(paste.await);
        assert_eq!(h.clipboard.inner.current_text(), None);
        assert_eq!(h.window.hidden(), 0);
        assert!(h.paste.targets().is_empty());
    }

    #[tokio::test]
    async fn a_reopened_palette_does_not_adopt_a_paste_from_its_last_showing() {
        let h = harness(HeldClipboard::default(), 0).await;
        h.state
            .begin_palette_session_with(Some(target("com.example.editor")));
        let lease = h.state.runtime.clipboard_lease().await;
        let paste = run_palette_paste(&h.window, &h.state, text("hello"), None);
        tokio::pin!(paste);
        run_until_parked(&mut paste).await;

        h.state.end_palette_session();
        h.state
            .begin_palette_session_with(Some(target("com.example.browser")));
        drop(lease);

        assert_cancelled(paste.await);
        assert_eq!(h.clipboard.inner.current_text(), None);
        assert_eq!(h.window.hidden(), 0);
        // The new showing keeps its own target for its own actions.
        let ticket = h.state.palette_ticket().expect("reopened palette");
        assert_eq!(
            h.state
                .finish_palette_session(ticket)
                .expect("current showing")
                .and_then(|t| t.source.bundle_id),
            Some("com.example.browser".to_owned())
        );
    }

    #[tokio::test]
    async fn leaves_the_palette_alone_when_it_closes_during_the_copy() {
        let h = harness(HeldClipboard::held(), 0).await;
        h.state
            .begin_palette_session_with(Some(target("com.example.editor")));
        let paste = run_palette_paste(&h.window, &h.state, text("hello"), None);
        tokio::pin!(paste);
        tokio::select! {
            _ = &mut paste => panic!("the paste finished before its copy was released"),
            () = h.clipboard.entered.notified() => {}
        }

        // Dismissed and shown again while the copy was being written.
        h.state.end_palette_session();
        h.state
            .begin_palette_session_with(Some(target("com.example.browser")));
        h.clipboard.release.notify_one();

        assert_cancelled(paste.await);
        // The copy itself landed, but the new showing is not hidden, nothing
        // is typed, and its target is untouched.
        assert_eq!(h.clipboard.inner.current_text().as_deref(), Some("hello"));
        assert_eq!(h.window.hidden(), 0);
        assert!(h.paste.targets().is_empty());
        assert!(h.state.palette_ticket().is_some());
    }

    #[tokio::test]
    async fn drops_a_paste_whose_palette_closes_while_its_copy_is_prepared() {
        let h = harness(HeldClipboard::held_preparation(), 0).await;
        h.state
            .begin_palette_session_with(Some(target("com.example.editor")));
        let paste = run_palette_paste(&h.window, &h.state, text("hello"), None);
        tokio::pin!(paste);
        tokio::select! {
            _ = &mut paste => panic!("the paste finished before its copy was prepared"),
            () = h.clipboard.entered.notified() => {}
        }

        h.state.end_palette_session();
        h.clipboard.release.notify_one();

        assert_cancelled(paste.await);
        // The user may have copied something else since dismissing the
        // palette; the prepared write must not land over it.
        assert_eq!(h.clipboard.inner.current_text(), None);
        assert_eq!(h.window.hidden(), 0);
        assert!(h.paste.targets().is_empty());
    }

    #[tokio::test]
    async fn drops_a_paste_sent_for_a_showing_that_was_replaced() {
        let h = harness(HeldClipboard::default(), 0).await;
        h.state
            .begin_palette_session_with(Some(target("com.example.editor")));
        let sent_from = h.state.palette_ticket().expect("the palette is open");
        // Dismissed and shown again (for another app) before the command ran.
        h.state.end_palette_session();
        h.state
            .begin_palette_session_with(Some(target("com.example.other")));

        let result =
            run_palette_paste(&h.window, &h.state, text("hello"), Some(sent_from.id())).await;

        assert_cancelled(result);
        assert_eq!(h.clipboard.inner.current_text(), None);
        assert_eq!(h.window.hidden(), 0);
        assert!(h.paste.targets().is_empty());
        // The newer showing is untouched and can still paste.
        assert!(h.state.palette_ticket().is_some());
    }

    #[tokio::test]
    async fn skips_the_keystroke_when_the_palette_reopens_during_the_paste_delay() {
        let h = harness(HeldClipboard::default(), 500).await;
        h.state
            .begin_palette_session_with(Some(target("com.example.editor")));
        let started_in = h.state.palette_ticket().expect("the palette is open");
        let paste = run_palette_paste(&h.window, &h.state, text("hello"), None);
        tokio::pin!(paste);
        tokio::select! {
            _ = &mut paste => panic!("the paste finished before hiding the palette"),
            () = h.window.hid.notified() => {}
        }

        h.state
            .begin_palette_session_with(Some(target("com.example.editor")));

        let err = paste.await.expect_err("the keystroke should be skipped");
        assert_eq!(err.code, "paste_error");
        assert_eq!(h.window.failures(), ["previousAppLost"]);
        // The notice names the showing the paste started in, not the one the
        // palette was reopened as, so that showing is not taken for acted on.
        assert_eq!(h.window.failure_sessions(), [started_in.id()]);
        assert!(h.paste.targets().is_empty());
        // Copy-only: the user can still paste by hand.
        assert_eq!(h.clipboard.inner.current_text().as_deref(), Some("hello"));
    }

    #[tokio::test]
    async fn a_showing_without_a_target_pastes_only_where_none_is_expected() {
        let h = harness(HeldClipboard::default(), 0).await;
        h.state.begin_palette_session_with(None);

        let result = run_palette_paste(&h.window, &h.state, text("hello"), None).await;

        assert_eq!(h.clipboard.inner.current_text().as_deref(), Some("hello"));
        if RESTORE_TARGET_EXPECTED {
            // macOS / Windows: the capture at open failed, so the keystroke
            // would go to whatever is in front. Copy only.
            assert_eq!(result.expect_err("no blind paste").code, "platform_error");
            assert_eq!(h.window.failures(), ["previousAppLost"]);
            assert!(h.paste.targets().is_empty());
        } else {
            // Linux Wayland never has a target and pastes into whatever the
            // compositor focuses after the hide.
            result.expect("paste");
            assert_eq!(h.paste.targets(), [None]);
        }
    }

    #[tokio::test]
    async fn skips_the_keystroke_when_the_palette_reopens_during_the_clipboard_probe() {
        // The reopen check runs after the last await before the keystroke —
        // here the check that the clipboard still holds this copy.
        let h = harness(HeldClipboard::held_probe(), 0).await;
        h.state
            .begin_palette_session_with(Some(target("com.example.editor")));
        let paste = run_palette_paste(&h.window, &h.state, text("hello"), None);
        tokio::pin!(paste);
        tokio::select! {
            _ = &mut paste => panic!("the paste finished before its probe was released"),
            () = h.clipboard.probe_entered.notified() => {}
        }

        h.state
            .begin_palette_session_with(Some(target("com.example.editor")));
        h.clipboard.probe_release.notify_one();

        let err = paste.await.expect_err("the keystroke should be skipped");
        assert_eq!(err.code, "paste_error");
        assert_eq!(h.window.failures(), ["previousAppLost"]);
        assert!(h.paste.targets().is_empty());
    }

    #[tokio::test]
    async fn a_target_without_its_identity_pastes_only_where_none_is_expected() {
        let h = harness(HeldClipboard::default(), 0).await;
        // Captured, but without the bundle id (macOS) or window handle
        // (Windows) the restore and the pre-keystroke check go by.
        h.state.begin_palette_session_with(Some(RestoreTarget {
            source: SourceApp {
                bundle_id: None,
                name: Some("Untitled".to_owned()),
                executable_path: None,
            },
            native_handle: None,
            snapshot_pid: None,
        }));

        let result = run_palette_paste(&h.window, &h.state, text("hello"), None).await;

        assert_eq!(h.clipboard.inner.current_text().as_deref(), Some("hello"));
        if RESTORE_TARGET_EXPECTED {
            assert_eq!(
                result.expect_err("no unchecked paste").code,
                "platform_error"
            );
            assert_eq!(h.window.failures(), ["previousAppLost"]);
            assert!(h.paste.targets().is_empty());
        } else {
            result.expect("paste");
            assert_eq!(h.paste.targets().len(), 1);
        }
    }

    #[tokio::test]
    async fn copies_and_hides_for_the_open_showing() {
        let h = harness(HeldClipboard::default(), 0).await;
        let id = h
            .state
            .runtime
            .add_text("kept".to_owned())
            .await
            .expect("add entry");
        h.state
            .begin_palette_session_with(Some(target("com.example.editor")));

        copy_from_palette(&h.window, &h.state, picked(id), None)
            .await
            .expect("copy");

        assert_eq!(h.clipboard.inner.current_text().as_deref(), Some("kept"));
        assert_eq!(h.window.hidden(), 1);
        assert_eq!(h.state.palette_ticket(), None);
    }

    fn picked(id: nagori_core::EntryId) -> PickedEntry {
        PickedEntry {
            id,
            content_hash: None,
        }
    }

    #[tokio::test]
    async fn a_row_whose_entry_was_edited_since_is_neither_copied_nor_pasted() {
        let h = harness(HeldClipboard::default(), 0).await;
        let runtime = &h.state.runtime;
        let id = runtime
            .add_text("shown".to_owned())
            .await
            .expect("add entry");
        let shown = runtime.editable_entry_text(id).await.expect("text");
        runtime
            .update_entry_text(id, shown.content_hash.clone(), "edited".to_owned())
            .await
            .expect("edit entry");
        h.state
            .begin_palette_session_with(Some(target("com.example.editor")));
        let row = || PickedEntry {
            id,
            content_hash: Some(shown.content_hash.clone()),
        };

        let refused = [
            copy_from_palette(&h.window, &h.state, row(), None).await,
            run_palette_paste(
                &h.window,
                &h.state,
                PaletteCopyTarget::Format(row(), None),
                None,
            )
            .await,
            run_palette_paste(
                &h.window,
                &h.state,
                PaletteCopyTarget::Representation(row(), "text/plain".to_owned()),
                None,
            )
            .await,
        ];

        for result in refused {
            assert_eq!(result.expect_err("refused").code, "entries_changed");
        }
        assert_eq!(h.clipboard.inner.current_text(), None);
        assert_eq!(h.window.hidden(), 0);
        assert!(h.state.palette_ticket().is_some(), "the palette stays open");
    }

    #[tokio::test]
    async fn a_copy_leaves_a_palette_kept_open_up() {
        let h = harness(HeldClipboard::default(), 0).await;
        let id = h
            .state
            .runtime
            .add_text("kept".to_owned())
            .await
            .expect("add entry");
        h.state
            .begin_palette_session_with(Some(target("com.example.editor")));
        let ticket = h.state.palette_ticket().expect("open");
        assert!(h.state.set_palette_kept_open(ticket, true));

        copy_from_palette(&h.window, &h.state, picked(id), None)
            .await
            .expect("copy");

        assert_eq!(h.clipboard.inner.current_text().as_deref(), Some("kept"));
        assert_eq!(h.window.hidden(), 0);
        assert!(h.state.palette_kept_open(ticket));
    }

    #[tokio::test]
    async fn drops_a_quick_action_copy_whose_palette_closes_while_it_waits_for_the_lease() {
        let h = harness(HeldClipboard::default(), 0).await;
        h.state
            .begin_palette_session_with(Some(target("com.example.editor")));
        let lease = h.state.runtime.clipboard_lease().await;
        let copy = copy_text_while_palette_open(&h.state, "result".to_owned(), None, None);
        tokio::pin!(copy);
        run_until_parked(&mut copy).await;

        h.state.end_palette_session();
        drop(lease);

        assert_cancelled(copy.await);
        assert_eq!(h.clipboard.inner.current_text(), None);
    }

    #[tokio::test]
    async fn copies_a_quick_action_result_and_keeps_the_palette_open() {
        let h = harness(HeldClipboard::default(), 0).await;
        h.state
            .begin_palette_session_with(Some(target("com.example.editor")));

        copy_text_while_palette_open(&h.state, "result".to_owned(), None, None)
            .await
            .expect("copy");

        assert_eq!(h.clipboard.inner.current_text().as_deref(), Some("result"));
        assert!(h.state.palette_ticket().is_some());
    }

    #[tokio::test]
    async fn drops_a_combined_copy_whose_palette_closes_while_it_waits_for_the_lease() {
        let h = harness(HeldClipboard::default(), 0).await;
        let mut parts = Vec::new();
        for text in ["first", "second"] {
            parts.push(CombinePart {
                id: h
                    .state
                    .runtime
                    .add_text(text.to_owned())
                    .await
                    .expect("add entry"),
                content_hash: nagori_core::ContentHash::sha256(text.as_bytes()).value,
            });
        }
        h.state
            .begin_palette_session_with(Some(target("com.example.editor")));
        let lease = h.state.runtime.clipboard_lease().await;
        let copy =
            copy_combined_while_palette_open(&h.state, &parts, CombineSeparator::Newline, None);
        tokio::pin!(copy);
        run_until_parked(&mut copy).await;

        h.state.end_palette_session();
        drop(lease);

        assert_cancelled(copy.await);
        assert_eq!(h.clipboard.inner.current_text(), None);
        // The combined clip is not stored either.
        let entries = h.state.runtime.list_recent(10).await.expect("list");
        assert_eq!(entries.len(), 2);
    }

    #[tokio::test]
    async fn copies_an_entry_and_keeps_the_palette_open() {
        let h = harness(HeldClipboard::default(), 0).await;
        let id = h
            .state
            .runtime
            .add_text("kept open".to_owned())
            .await
            .expect("add entry");
        h.state
            .begin_palette_session_with(Some(target("com.example.editor")));

        copy_entry_while_palette_open(&h.state, picked(id), None)
            .await
            .expect("copy");

        assert_eq!(
            h.clipboard.inner.current_text().as_deref(),
            Some("kept open")
        );
        assert_eq!(h.window.hidden(), 0);
        assert!(h.state.palette_ticket().is_some());
    }

    #[tokio::test]
    async fn drops_an_in_place_copy_once_the_palette_is_closed() {
        let h = harness(HeldClipboard::default(), 0).await;
        let id = h
            .state
            .runtime
            .add_text("late".to_owned())
            .await
            .expect("add entry");

        assert_cancelled(
            copy_entry_while_palette_open(&h.state, picked(id), None)
                .await
                .map(drop),
        );
        assert_eq!(h.clipboard.inner.current_text(), None);
    }

    #[tokio::test]
    async fn drops_a_copy_whose_palette_closes_while_it_waits_for_the_lease() {
        let h = harness(HeldClipboard::default(), 0).await;
        let id = h
            .state
            .runtime
            .add_text("stale".to_owned())
            .await
            .expect("add entry");
        h.state
            .begin_palette_session_with(Some(target("com.example.editor")));
        let lease = h.state.runtime.clipboard_lease().await;
        let copy = copy_from_palette(&h.window, &h.state, picked(id), None);
        tokio::pin!(copy);
        run_until_parked(&mut copy).await;

        h.state.end_palette_session();
        drop(lease);

        assert_cancelled(copy.await);
        // Whatever the user copied after closing the palette stays put.
        assert_eq!(h.clipboard.inner.current_text(), None);
        assert_eq!(h.window.hidden(), 0);
    }
}
