use async_trait::async_trait;
#[cfg(target_os = "macos")]
use core_graphics::{
    event::{CGEvent, CGEventFlags},
    event_source::{CGEventSource, CGEventSourceStateID},
};
#[cfg(target_os = "macos")]
use enigo::{Direction, Enigo, Key, Keyboard, Settings};
use nagori_core::{AppError, ClipboardSequence, PasteFailureReason, Result};
use nagori_platform::{PasteController, PasteResult, RestoreTarget};
#[cfg(target_os = "macos")]
use tracing::{debug, warn};

#[cfg(target_os = "macos")]
use crate::{paste_grant::PasteRoute, window::FrontmostProcess};

#[derive(Debug, Default)]
pub struct MacosPasteController;

#[async_trait]
impl PasteController for MacosPasteController {
    #[cfg(target_os = "macos")]
    async fn paste_frontmost(&self) -> Result<PasteResult> {
        synthesize(None, None).await
    }

    #[cfg(target_os = "macos")]
    async fn paste_frontmost_into(&self, target: Option<&RestoreTarget>) -> Result<PasteResult> {
        self.paste_frontmost_checked(target, None).await
    }

    #[cfg(target_os = "macos")]
    async fn paste_frontmost_checked(
        &self,
        target: Option<&RestoreTarget>,
        clipboard: Option<&ClipboardSequence>,
    ) -> Result<PasteResult> {
        // macOS restores — and so recognises — the paste target by bundle id.
        // A target without one carries nothing to compare against.
        synthesize(
            target.and_then(|target| target.source.bundle_id.clone()),
            clipboard.cloned(),
        )
        .await
    }

    #[cfg(not(target_os = "macos"))]
    async fn paste_frontmost(&self) -> Result<PasteResult> {
        Err(AppError::Paste {
            reason: PasteFailureReason::SynthUnsupported,
            message: "macOS auto-paste is only available on macOS".to_owned(),
        })
    }

    #[cfg(not(target_os = "macos"))]
    async fn paste_frontmost_into(&self, _target: Option<&RestoreTarget>) -> Result<PasteResult> {
        self.paste_frontmost().await
    }

    #[cfg(not(target_os = "macos"))]
    async fn paste_frontmost_checked(
        &self,
        _target: Option<&RestoreTarget>,
        _clipboard: Option<&ClipboardSequence>,
    ) -> Result<PasteResult> {
        self.paste_frontmost().await
    }
}

/// Run the ⌘V synthesis on the blocking pool. With `expected_bundle_id` set,
/// the frontmost app is compared with it inside the same blocking call, after
/// enigo is ready and right before the key events are posted, so focus moving
/// at any earlier point stops the paste instead of typing into whatever took
/// focus. With `expected_clipboard` set, the pasteboard `changeCount` is
/// compared with it last of all, so a copy another app made while enigo
/// started or the OS answered the grant and focus queries stops the paste
/// too.
#[cfg(target_os = "macos")]
async fn synthesize(
    expected_bundle_id: Option<String>,
    expected_clipboard: Option<ClipboardSequence>,
) -> Result<PasteResult> {
    // enigo synthesises CGEvents to send Cmd+V to the focused app, which
    // requires the user to grant Accessibility permission to the running
    // process. Failures usually indicate the permission is missing.
    //
    // This is deliberately NOT bounded by a timeout the way focus-restore,
    // `frontmost_app`, and clipboard writes are. `spawn_blocking` cannot
    // cancel synthetic input: a timed-out synthesis would still post its
    // ⌘V once the wedge clears, landing the clipboard content in whatever
    // app is frontmost by then. A stray paste of (possibly sensitive)
    // history into an unrelated window is worse than the rare bounded
    // wait, and — unlike the Linux `wtype` path, which kills its
    // subprocess on timeout — the in-process `CGEvent` post has no safe
    // cancellation. Synthesis only runs on an explicit user paste, never
    // on a hot path, and a wedged WindowServer freezes the whole UI
    // anyway, so the user cannot move focus mid-wedge.
    let result = tokio::task::spawn_blocking(move || {
        synthesize_cmd_v(expected_bundle_id.as_deref(), expected_clipboard.as_ref())
    })
    .await
    .map_err(|err| AppError::Paste {
        reason: PasteFailureReason::Unknown,
        message: format!(
            "auto-paste failed: synthesis task did not run ({})",
            nagori_core::panic_report::describe_join_error(&err)
        ),
    })?;
    match result {
        // The keys were posted. Neither `CGEventPost` nor `CGEventPostToPid`
        // reports whether the window server took them or the app acted on
        // them, so this cannot promise that the text arrived.
        Ok(()) => Ok(PasteResult {
            pasted: true,
            message: None,
        }),
        // `synthesize_cmd_v` carries the reason so an environment
        // failure during enigo initialisation is not misreported as a
        // missing Accessibility grant, while enigo's own permission check
        // still routes to the permissions window.
        Err((reason, message)) => Err(AppError::Paste { reason, message }),
    }
}

/// Why a synthetic-paste step failed, paired with a human-readable message.
///
/// Splitting the reason out lets the caller tell an environment problem during
/// enigo *initialisation* (no window-server session, event source could not be
/// created) from a missing Accessibility grant (enigo's `NoPermission` check,
/// or a rejected `CGEvent` *post*). Collapsing every failure into
/// `AccessibilityMissing` would send users to the permissions window even
/// when the grant was present; collapsing every init failure into `Unknown`
/// would hide it exactly when the grant is missing.
#[cfg(target_os = "macos")]
type SynthError = (PasteFailureReason, String);

/// Build the `AccessibilityMissing` error for a failed `CGEvent` key post.
#[cfg(target_os = "macos")]
fn key_post_error(err: &enigo::InputError) -> SynthError {
    (
        PasteFailureReason::AccessibilityMissing,
        format!("auto-paste failed (Accessibility permission may be missing): {err}"),
    )
}

/// enigo settings for the ⌘V synthesis.
///
/// `open_prompt_to_get_permissions` defaults to `true`, which makes
/// `Enigo::new` call `AXIsProcessTrustedWithOptions(prompt: true)` and pop the
/// system TCC dialog on every paste while the grant is missing. Nagori owns
/// how the grant is asked for (the permissions window opens System Settings),
/// so the paste path only *checks* the grant and lets the UI steer the user.
#[cfg(target_os = "macos")]
fn synth_settings() -> Settings {
    Settings {
        open_prompt_to_get_permissions: false,
        ..Settings::default()
    }
}

/// Classify an `Enigo::new` failure.
///
/// enigo checks the Accessibility grant before opening the event source and
/// reports a missing grant as `NoPermission`; that is the one initialisation
/// failure the permissions window can fix. Every other variant is an environment
/// problem (no window-server session, event source could not be created), so
/// it stays `Unknown` rather than sending the user to a grant they already
/// have.
#[cfg(target_os = "macos")]
fn init_error(err: &enigo::NewConError) -> SynthError {
    match err {
        enigo::NewConError::NoPermission => (
            PasteFailureReason::AccessibilityMissing,
            format!("auto-paste failed: Accessibility permission is missing: {err}"),
        ),
        _ => (
            PasteFailureReason::Unknown,
            format!("auto-paste failed: could not initialise input synthesis: {err}"),
        ),
    }
}

/// What the last checks before the key events ask the OS. A seam so the
/// order of those checks, and that a failing one posts no key, is tested
/// without the window server.
#[cfg(target_os = "macos")]
trait PasteEnv {
    fn frontmost(&self) -> Option<FrontmostProcess>;
    /// How the keys have to be sent to `target`, or why a grant limited to
    /// chosen apps does not cover it.
    fn route_for_target(&self, target: Option<&str>) -> std::result::Result<PasteRoute, String>;
    fn clipboard_sequence(&self) -> ClipboardSequence;
}

#[cfg(target_os = "macos")]
struct SystemPasteEnv;

#[cfg(target_os = "macos")]
impl PasteEnv for SystemPasteEnv {
    fn frontmost(&self) -> Option<FrontmostProcess> {
        crate::window::frontmost_process()
    }

    fn route_for_target(&self, target: Option<&str>) -> std::result::Result<PasteRoute, String> {
        crate::paste_grant::route_for_target(target)
    }

    fn clipboard_sequence(&self) -> ClipboardSequence {
        crate::clipboard::pasteboard_sequence()
    }
}

/// `kVK_ANSI_V` from `<HIToolbox/Events.h>` — the *physical* keycode for the V
/// key on a US ANSI keyboard. On the enigo path it is sent via `Key::Other` so
/// enigo skips its Unicode→keycode lookup, which routes through
/// `TSMGetInputSourceProperty`; on macOS 26+ that API trips
/// `dispatch_assert_queue(main)` and aborts with SIGTRAP from any non-main
/// thread, including the tokio blocking pool we run on.
///
/// Layout caveat: macOS resolves ⌘-shortcuts via
/// `charactersIgnoringModifiers`, and Dvorak-QWERTY⌘ swaps back to QWERTY while
/// Command is held, so this keycode triggers Paste on the common QWERTY / JIS /
/// AZERTY / ISO layouts as well as the Dvorak-QWERTY⌘ variant. A user on plain
/// Dvorak whose physical V key produces a different character would not get
/// Paste from this synthesised keystroke; that case currently has to fall back
/// to manual ⌘V.
#[cfg(target_os = "macos")]
const KVK_ANSI_V: u16 = 0x09;

/// Posts key events. Implemented over enigo and `CoreGraphics`, and by a
/// recorder in tests.
#[cfg(target_os = "macos")]
trait KeyPoster {
    /// A ⌘V ready to be posted to one process.
    type CmdV;

    /// Post one key event to the system-wide event stream.
    fn post(
        &mut self,
        key: Key,
        direction: Direction,
    ) -> std::result::Result<(), enigo::InputError>;

    /// Build the ⌘V for [`Self::post_cmd_v_to`]. Separate from posting so all
    /// that can fail or take time happens before the last checks.
    fn prepare_cmd_v(&self) -> std::result::Result<Self::CmdV, SynthError>;

    /// Post a prepared ⌘V to the process `pid`.
    fn post_cmd_v_to(&mut self, cmd_v: Self::CmdV, pid: i32);
}

#[cfg(target_os = "macos")]
impl KeyPoster for Enigo {
    /// V down, then V up.
    type CmdV = [CGEvent; 2];

    fn post(
        &mut self,
        key: Key,
        direction: Direction,
    ) -> std::result::Result<(), enigo::InputError> {
        self.key(key, direction)
    }

    fn prepare_cmd_v(&self) -> std::result::Result<Self::CmdV, SynthError> {
        cmd_v_events()
    }

    fn post_cmd_v_to(&mut self, cmd_v: Self::CmdV, pid: i32) {
        for event in cmd_v {
            event.post_to_pid(pid);
        }
    }
}

/// ⌘V for [`KeyPoster::post_cmd_v_to`], as V down and V up. Enigo only posts
/// to the event stream, so these are built with `CoreGraphics` directly.
/// Command travels as a flag on the V events: no separate ⌘ press is
/// posted, so there is none to get stuck.
#[cfg(target_os = "macos")]
fn cmd_v_events() -> std::result::Result<[CGEvent; 2], SynthError> {
    let create_error = |()| {
        (
            PasteFailureReason::Unknown,
            "auto-paste failed: could not create the key events".to_owned(),
        )
    };
    let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState).map_err(create_error)?;
    let key_event = |down| {
        let event =
            CGEvent::new_keyboard_event(source.clone(), KVK_ANSI_V, down).map_err(create_error)?;
        event.set_flags(CGEventFlags::CGEventFlagCommand);
        Ok(event)
    };
    Ok([key_event(true)?, key_event(false)?])
}

#[cfg(target_os = "macos")]
fn synthesize_cmd_v(
    expected_bundle_id: Option<&str>,
    expected_clipboard: Option<&ClipboardSequence>,
) -> std::result::Result<(), SynthError> {
    let mut enigo = Enigo::new(&synth_settings()).map_err(|err| init_error(&err))?;
    paste_when_unchanged(
        &SystemPasteEnv,
        &mut enigo,
        expected_bundle_id,
        expected_clipboard,
    )
}

/// The checks that must all pass right before ⌘V is posted, then the post.
/// Nothing is posted when any check fails.
#[cfg(target_os = "macos")]
fn paste_when_unchanged(
    env: &impl PasteEnv,
    keys: &mut impl KeyPoster,
    expected_bundle_id: Option<&str>,
    expected_clipboard: Option<&ClipboardSequence>,
) -> std::result::Result<(), SynthError> {
    // A grant limited to chosen apps: the target must be one of them. Asked
    // first, as it is the slowest query, so the checks below stay the last
    // steps before the key events.
    let target = match expected_bundle_id {
        Some(expected) => Some(expected.to_owned()),
        None => env.frontmost().and_then(|front| front.bundle_id),
    };
    let route = env
        .route_for_target(target.as_deref())
        .map_err(|reason| (PasteFailureReason::TargetNotAllowed, reason))?;
    let cmd_v = match route {
        PasteRoute::EventStream => None,
        PasteRoute::TargetProcess => Some(keys.prepare_cmd_v()?),
    };
    // The clipboard still holds the publish the caller verified. Another app
    // copying while enigo started or the grant was asked about would
    // otherwise have its clip pasted. A copy landing between this read and
    // the target app reading the clipboard still gets through; nothing
    // closes that window.
    if let Some(expected) = expected_clipboard
        && env.clipboard_sequence() != *expected
    {
        return Err((
            PasteFailureReason::ClipboardChanged,
            "the system clipboard changed before the keystroke; nothing was pasted".to_owned(),
        ));
    }
    // Last check before any key event: the target — the restore target, or
    // the app the grant was checked for — must still be frontmost, so focus
    // moving during any query above stops the paste instead of typing into
    // whatever took focus.
    let front = env.frontmost();
    if let Some(expected) = target.as_deref()
        && front.as_ref().and_then(|front| front.bundle_id.as_deref()) != Some(expected)
    {
        return Err((
            PasteFailureReason::PreviousAppLost,
            "focus moved away from the paste target; nothing was pasted".to_owned(),
        ));
    }
    match cmd_v {
        None => post_cmd_v_to_event_stream(keys)?,
        Some(cmd_v) => {
            // The pid comes from the very read that confirmed the target, so
            // the keys go to the process that was checked. Without one there
            // is no fallback: the event stream would drop the keys silently.
            let Some(pid) = front.and_then(|front| front.pid) else {
                return Err((
                    PasteFailureReason::PreviousAppLost,
                    "the paste target has no running process; nothing was pasted".to_owned(),
                ));
            };
            keys.post_cmd_v_to(cmd_v, pid);
        }
    }
    // Posted, not delivered: see `synthesize`.
    debug!(?route, "paste_keystroke_posted");
    Ok(())
}

/// ⌘V as separate key events on the system-wide event stream.
#[cfg(target_os = "macos")]
fn post_cmd_v_to_event_stream(keys: &mut impl KeyPoster) -> std::result::Result<(), SynthError> {
    keys.post(Key::Meta, Direction::Press)
        .map_err(|err| key_post_error(&err))?;
    if let Err(err) = keys.post(Key::Other(KVK_ANSI_V.into()), Direction::Click) {
        // The click failed; release Meta so the user is not left with a
        // stuck modifier. A silent drop here previously meant a single
        // failed paste could leave Cmd held until the next OS-level event.
        let _ = release_meta_with_retry(keys);
        return Err(key_post_error(&err));
    }
    // The success path also has to release Meta — if this fails the user is
    // just as stuck as on the click-error path, so retry once before
    // surfacing the error.
    release_meta_with_retry(keys).map_err(|err| key_post_error(&err))
}

/// Best-effort Meta release: try once, then retry once on failure. Logs both
/// failures so a user reporting a stuck-Cmd UX bug has a breadcrumb. Returns
/// the second attempt's result so callers on the success path can surface a
/// release failure to the user instead of silently leaving ⌘ pressed.
#[cfg(target_os = "macos")]
fn release_meta_with_retry(
    keys: &mut impl KeyPoster,
) -> std::result::Result<(), enigo::InputError> {
    let Err(first) = keys.post(Key::Meta, Direction::Release) else {
        return Ok(());
    };
    warn!(
        target: "nagori::platform::paste",
        error = %first,
        "Meta key release failed; retrying"
    );
    keys.post(Key::Meta, Direction::Release)
        .inspect_err(|second| {
            warn!(
                target: "nagori::platform::paste",
                error = %second,
                "Meta key release retry failed; ⌘ may remain virtually pressed"
            );
        })
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use core_graphics::event::{CGEventType, EventField};

    #[test]
    fn synth_settings_never_opens_the_tcc_prompt() {
        // Asking for the grant belongs to the permissions window;
        // letting enigo raise it would re-open the dialog on every paste.
        assert!(!synth_settings().open_prompt_to_get_permissions);
    }

    #[test]
    fn missing_permission_maps_to_accessibility_missing() {
        let (reason, _) = init_error(&enigo::NewConError::NoPermission);
        assert_eq!(reason, PasteFailureReason::AccessibilityMissing);
    }

    use std::cell::{Cell, RefCell};

    const EDITOR_PID: i32 = 42;

    fn process(bundle_id: &str, pid: Option<i32>) -> FrontmostProcess {
        FrontmostProcess {
            bundle_id: Some(bundle_id.to_owned()),
            pid,
        }
    }

    /// An OS whose answers the test scripts. `copy_during_grant_query` makes
    /// another app copy while the grant is being asked about.
    struct FakeEnv {
        frontmost: RefCell<Option<FrontmostProcess>>,
        route: std::result::Result<PasteRoute, String>,
        sequence: Cell<i64>,
        copy_during_grant_query: bool,
        /// Focus moves to another app while the clipboard is read.
        focus_moves_during_clipboard_query: bool,
    }

    impl FakeEnv {
        fn new(frontmost: &str) -> Self {
            Self {
                frontmost: RefCell::new(Some(process(frontmost, Some(EDITOR_PID)))),
                route: Ok(PasteRoute::EventStream),
                sequence: Cell::new(7),
                copy_during_grant_query: false,
                focus_moves_during_clipboard_query: false,
            }
        }
    }

    impl PasteEnv for FakeEnv {
        fn frontmost(&self) -> Option<FrontmostProcess> {
            self.frontmost.borrow().clone()
        }

        fn route_for_target(
            &self,
            _target: Option<&str>,
        ) -> std::result::Result<PasteRoute, String> {
            if self.copy_during_grant_query {
                self.sequence.set(self.sequence.get() + 1);
            }
            self.route.clone()
        }

        fn clipboard_sequence(&self) -> ClipboardSequence {
            if self.focus_moves_during_clipboard_query {
                *self.frontmost.borrow_mut() = Some(process("com.example.other", Some(99)));
            }
            ClipboardSequence::native(self.sequence.get())
        }
    }

    #[derive(Debug, PartialEq, Eq)]
    enum Posted {
        EventStream(Key, Direction),
        CmdVTo(i32),
    }

    #[derive(Default)]
    struct RecordedKeys(RefCell<Vec<Posted>>);

    impl KeyPoster for &RecordedKeys {
        type CmdV = ();

        fn post(
            &mut self,
            key: Key,
            direction: Direction,
        ) -> std::result::Result<(), enigo::InputError> {
            self.0
                .borrow_mut()
                .push(Posted::EventStream(key, direction));
            Ok(())
        }

        fn prepare_cmd_v(&self) -> std::result::Result<(), SynthError> {
            Ok(())
        }

        fn post_cmd_v_to(&mut self, (): (), pid: i32) {
            self.0.borrow_mut().push(Posted::CmdVTo(pid));
        }
    }

    fn paste(
        env: &FakeEnv,
        target: Option<&str>,
        clipboard: i64,
    ) -> (Option<PasteFailureReason>, Vec<Posted>) {
        let keys = RecordedKeys::default();
        let result = paste_when_unchanged(
            env,
            &mut &keys,
            target,
            Some(&ClipboardSequence::native(clipboard)),
        );
        (result.err().map(|(reason, _)| reason), keys.0.into_inner())
    }

    #[test]
    fn posts_cmd_v_when_nothing_changed() {
        let env = FakeEnv::new("com.example.editor");
        assert_eq!(
            paste(&env, Some("com.example.editor"), 7),
            (
                None,
                vec![
                    Posted::EventStream(Key::Meta, Direction::Press),
                    Posted::EventStream(Key::Other(KVK_ANSI_V.into()), Direction::Click),
                    Posted::EventStream(Key::Meta, Direction::Release),
                ],
            ),
        );
    }

    /// Under a grant limited to chosen apps the window server drops whatever
    /// is posted to the event stream, so nothing may go there.
    #[test]
    fn a_limited_grant_posts_only_to_the_checked_process() {
        for target in [Some("com.example.editor"), None] {
            let env = FakeEnv {
                route: Ok(PasteRoute::TargetProcess),
                ..FakeEnv::new("com.example.editor")
            };
            assert_eq!(
                paste(&env, target, 7),
                (None, vec![Posted::CmdVTo(EDITOR_PID)]),
            );
        }
    }

    /// Built only, never posted.
    #[test]
    fn the_prepared_cmd_v_is_v_down_then_up_with_command_held() {
        let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState);
        if source.is_err() {
            return; // no window-server session (headless host)
        }
        let events = cmd_v_events().unwrap();
        for event in &events {
            assert_eq!(event.get_flags(), CGEventFlags::CGEventFlagCommand);
            assert_eq!(
                event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE),
                i64::from(KVK_ANSI_V),
            );
        }
        let types = events.map(|event| event.get_type() as u32);
        assert_eq!(
            types,
            [CGEventType::KeyDown as u32, CGEventType::KeyUp as u32]
        );
    }

    #[test]
    fn a_limited_grant_without_a_target_process_posts_no_key() {
        let env = FakeEnv {
            route: Ok(PasteRoute::TargetProcess),
            frontmost: RefCell::new(Some(process("com.example.editor", None))),
            ..FakeEnv::new("com.example.editor")
        };
        assert_eq!(
            paste(&env, Some("com.example.editor"), 7),
            (Some(PasteFailureReason::PreviousAppLost), vec![]),
        );
    }

    #[test]
    fn a_limited_grant_keeps_the_last_checks() {
        let limited = || FakeEnv {
            route: Ok(PasteRoute::TargetProcess),
            ..FakeEnv::new("com.example.editor")
        };
        let copied = FakeEnv {
            copy_during_grant_query: true,
            ..limited()
        };
        assert_eq!(
            paste(&copied, Some("com.example.editor"), 7),
            (Some(PasteFailureReason::ClipboardChanged), vec![]),
        );
        let refocused = FakeEnv {
            focus_moves_during_clipboard_query: true,
            ..limited()
        };
        assert_eq!(
            paste(&refocused, Some("com.example.editor"), 7),
            (Some(PasteFailureReason::PreviousAppLost), vec![]),
        );
    }

    #[test]
    fn a_copy_during_the_grant_query_posts_no_key() {
        let env = FakeEnv {
            copy_during_grant_query: true,
            ..FakeEnv::new("com.example.editor")
        };
        assert_eq!(
            paste(&env, Some("com.example.editor"), 7),
            (Some(PasteFailureReason::ClipboardChanged), vec![]),
        );
    }

    #[test]
    fn a_clipboard_changed_before_the_call_posts_no_key() {
        let env = FakeEnv::new("com.example.editor");
        assert_eq!(
            paste(&env, None, 6),
            (Some(PasteFailureReason::ClipboardChanged), vec![]),
        );
    }

    #[test]
    fn focus_moving_during_the_clipboard_query_posts_no_key() {
        let env = FakeEnv {
            focus_moves_during_clipboard_query: true,
            ..FakeEnv::new("com.example.editor")
        };
        assert_eq!(
            paste(&env, Some("com.example.editor"), 7),
            (Some(PasteFailureReason::PreviousAppLost), vec![]),
        );
    }

    #[test]
    fn focus_moving_away_posts_no_key() {
        let env = FakeEnv::new("com.example.other");
        assert_eq!(
            paste(&env, Some("com.example.editor"), 7),
            (Some(PasteFailureReason::PreviousAppLost), vec![]),
        );
    }

    #[test]
    fn a_target_outside_a_limited_grant_posts_no_key() {
        let env = FakeEnv {
            route: Err("not one of the chosen apps".to_owned()),
            ..FakeEnv::new("com.example.editor")
        };
        assert_eq!(
            paste(&env, Some("com.example.editor"), 7),
            (Some(PasteFailureReason::TargetNotAllowed), vec![]),
        );
    }

    #[test]
    fn other_init_failures_stay_unknown() {
        for err in [
            enigo::NewConError::EstablishCon("failed creating event source"),
            enigo::NewConError::Reply,
            enigo::NewConError::NoEmptyKeycodes,
        ] {
            let (reason, _) = init_error(&err);
            assert_eq!(reason, PasteFailureReason::Unknown, "{err:?}");
        }
    }
}
