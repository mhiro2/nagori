use async_trait::async_trait;
use core_foundation::base::{CFRelease, CFType, TCFType};
use core_foundation::string::CFString;
use nagori_core::{Result, SourceApp};
use nagori_platform::{FrontmostApp, RestoreTarget, SecureFocus, SingleFlightGate, WindowBehavior};
use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication, NSWorkspace};
use objc2_foundation::NSString;

/// Make a decorated window (Settings, the permissions window) follow the user
/// across Spaces.
///
/// Ordered front, it moves to the active Space of its display instead of the
/// system switching to the Space it was last shown on, and it may appear over
/// a full-screen app. It is never shown on every Space.
///
/// # Safety
/// The caller must pass a live `AppKit` `NSWindow` on the main thread.
pub unsafe fn join_active_space(raw: *mut std::ffi::c_void) {
    use objc2_app_kit::{NSWindow, NSWindowCollectionBehavior as Behavior};
    // SAFETY: The caller owns the live window throughout this call.
    let window = unsafe { &*raw.cast::<NSWindow>() };
    let mut behavior = window.collectionBehavior();
    // `MoveToActiveSpace` excludes `CanJoinAllSpaces`, and only one of the
    // full-screen roles may be set.
    behavior.remove(
        Behavior::CanJoinAllSpaces | Behavior::FullScreenPrimary | Behavior::FullScreenNone,
    );
    behavior.insert(Behavior::MoveToActiveSpace | Behavior::FullScreenAuxiliary);
    window.setCollectionBehavior(behavior);
}

/// How high a page is drawn while nobody sees it, in points.
const UNSEEN_HEIGHT: f64 = 64.0;

/// Draw `webview` a few rows high, in its window put on screen fully clear and
/// without taking the focus.
///
/// `WebKit` replaces the large buffers of a page only while its window is on
/// screen. Returns `false`, doing nothing, when the window is on screen
/// already or this app is in front: closing its front window would then hand
/// the keyboard to the clear one. End it with [`end_unseen`] or
/// [`fill_window`].
///
/// # Safety
/// The caller must pass a live `WKWebView` on the main thread.
#[must_use]
pub unsafe fn draw_small_unseen(webview: *mut std::ffi::c_void) -> bool {
    // SAFETY: the caller keeps the view alive, and a `WKWebView` is an `NSView`.
    let view = unsafe { &*webview.cast::<objc2_app_kit::NSView>() };
    let Some(window) = view.window().filter(|window| !window.isVisible()) else {
        return false;
    };
    if NSRunningApplication::currentApplication().isActive() {
        return false;
    }
    window.setAlphaValue(0.0);
    window.setIgnoresMouseEvents(true);
    let mut frame = view.frame();
    frame.size.height = UNSEEN_HEIGHT;
    view.setFrame(frame);
    window.orderFrontRegardless();
    true
}

/// Take the clear window of [`draw_small_unseen`] off screen again. The page
/// stays small.
///
/// # Safety
/// As for [`draw_small_unseen`].
pub unsafe fn end_unseen(webview: *mut std::ffi::c_void) {
    // SAFETY: as in `draw_small_unseen`.
    let view = unsafe { &*webview.cast::<objc2_app_kit::NSView>() };
    if let Some(window) = view.window() {
        window.orderOut(None);
        window.setAlphaValue(1.0);
        window.setIgnoresMouseEvents(false);
    }
}

/// Let `webview` fill its window again, and the window be seen if it was
/// `unseen`, that is on screen for [`draw_small_unseen`].
///
/// # Safety
/// As for [`draw_small_unseen`].
pub unsafe fn fill_window(webview: *mut std::ffi::c_void, unseen: bool) {
    // SAFETY: as in `draw_small_unseen`.
    let view = unsafe { &*webview.cast::<objc2_app_kit::NSView>() };
    // SAFETY: the superview is read and used within this call.
    if let Some(parent) = unsafe { view.superview() } {
        let bounds = parent.bounds();
        if view.frame() != bounds {
            view.setFrame(bounds);
        }
    }
    if unseen {
        // SAFETY: as above.
        unsafe { end_unseen(webview) };
    }
}

/// Whether any mouse button is down right now, in whichever app it was
/// pressed.
#[must_use]
pub fn mouse_button_held() -> bool {
    objc2_app_kit::NSEvent::pressedMouseButtons() != 0
}

/// Thread-safety notes for the `AppKit` calls used here.
///
/// `NSWorkspace::sharedWorkspace`, `frontmostApplication`, and
/// `runningApplicationsWithBundleIdentifier` are documented as thread-safe:
/// they read snapshots of the workspace state under `AppKit`'s internal
/// locking and do not require a `CFRunLoop`. `activateWithOptions` is also
/// safe to call from a background thread — internally it posts to the main
/// thread via the `AppleEvent` dispatch.
///
/// We still hop to a blocking thread (rather than running on a tokio worker
/// directly) because each call can take a few ms when `AppKit`'s lock is
/// contended, and pinning a tokio worker for that long starves the IPC
/// handler. The blocking pool is the right place for short, sync FFI work.
///
/// Each hop is also bounded by [`WINDOW_OP_TIMEOUT`] so a *wedged* (not merely
/// contended) `AppKit` lock cannot leave the `spawn_blocking` pending forever —
/// the detached worker is leaked until the lock frees, but the async caller is
/// released within the window.
///
/// The timeout alone is not enough for the two probes the capture loop drives
/// on a *tick*. `spawn_blocking` cannot be aborted, so each timed-out call
/// leaks its worker until the OS unwedges; once the loop enters its
/// fail-closed recovery state it sets `force_content_check`, which bypasses
/// the sequence dedup that would otherwise skip these probes, so a permanently
/// wedged `AppKit` / AX would leak one worker *per tick* and eventually
/// exhaust the blocking pool — stalling every clipboard write, paste and DB
/// job behind it. `frontmost_app` and `frontmost_focused_is_secure` therefore
/// each carry a [`SingleFlightGate`], which caps the leak at one worker apiece
/// and refuses further calls with `Busy` until the wedged one returns. They
/// hold *separate* gates because the capture loop joins them concurrently on
/// every tick and must not have one refuse the other.
///
/// `activate_app` deliberately has no gate: it runs once per user-initiated
/// paste, not at a polling cadence, so there is nothing to accumulate, and
/// refusing a focus restore would abort a paste the user actually asked for.
#[derive(Debug, Default)]
pub struct MacosWindowBehavior {
    frontmost_gate: SingleFlightGate,
    secure_focus_gate: SingleFlightGate,
}

/// Upper bound on a blocking `NSWorkspace` / `activateWithOptions` call.
/// Frontmost-app probing happens at palette-open and focus restore happens
/// just before the synthesised ⌘V. A healthy frontmost probe answers in a few
/// ms; focus restore additionally polls up to [`ACTIVATION_VERIFY_DEADLINE`]
/// (500 ms) for the target to become frontmost, so 3 s leaves headroom for that
/// verification while still bounding a wedged `AppKit` lock.
const WINDOW_OP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);

impl MacosWindowBehavior {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Synchronous variant of `frontmost_app` so callers running in a
    /// non-async context (e.g. the Tauri global-shortcut handler) can
    /// snapshot the previous frontmost without spinning up a runtime.
    ///
    /// **Never call this from inside a tokio task / async fn.** The
    /// implementation acquires `AppKit`'s internal lock, which can be
    /// held for several ms under contention; running it on a tokio
    /// worker thread parks that worker for the duration and starves
    /// every other future scheduled on the same runtime (IPC handlers,
    /// capture loop ticks). The async [`WindowBehavior::frontmost_app`]
    /// impl deliberately hops through `spawn_blocking` for exactly this
    /// reason — call that path instead. This blocking entry point is
    /// intended for callers that are *already* off the tokio runtime
    /// (e.g. the global-shortcut callback, which is dispatched on a
    /// dedicated OS thread).
    #[must_use]
    pub fn frontmost_app_blocking() -> Option<FrontmostApp> {
        frontmost_app_sync()
    }

    /// Capture a [`RestoreTarget`] at palette-open time. On macOS the
    /// restore handle is always the bundle id carried by `SourceApp`, so
    /// `native_handle` stays `None` and the cross-platform default impl
    /// of `activate_restore_target` (which dispatches on `bundle_id`)
    /// does the right thing. We still ship the helper so callers in the
    /// desktop shell can stay platform-agnostic.
    #[must_use]
    pub fn capture_restore_target_blocking() -> Option<RestoreTarget> {
        frontmost_app_sync().map(|front| RestoreTarget {
            source: front.source,
            native_handle: None,
            snapshot_pid: None,
        })
    }

    /// [`Self::capture_restore_target_blocking`] together with the frontmost
    /// app's process id, read in one look so the two always describe the same
    /// app. Lets the desktop tell its own process apart from the app the user
    /// works in while the palette is kept open, which the bundle id cannot do
    /// in an unbundled build. Same blocking caveats as
    /// [`Self::frontmost_app_blocking`].
    #[must_use]
    pub fn capture_restore_target_with_pid_blocking() -> Option<(RestoreTarget, u32)> {
        let workspace = NSWorkspace::sharedWorkspace();
        let app = workspace.frontmostApplication()?;
        let pid = u32::try_from(app.processIdentifier()).ok()?;
        let target = RestoreTarget {
            source: SourceApp {
                bundle_id: app.bundleIdentifier().map(|s| s.to_string()),
                name: app.localizedName().map(|s| s.to_string()),
                executable_path: None,
            },
            native_handle: None,
            snapshot_pid: None,
        };
        Some((target, pid))
    }
}

#[async_trait]
impl WindowBehavior for MacosWindowBehavior {
    async fn frontmost_app(&self) -> Result<Option<FrontmostApp>> {
        // Hop off the tokio worker so a contended AppKit lock can't stall
        // IPC handlers running in parallel, and bound it so a *wedged* lock
        // (a frozen frontmost app) can't leave the hop pending forever. The
        // gate caps what a wedge costs at one leaked worker — see the type
        // docs; a `Busy` refusal surfaces as an `Err`, which the capture loop
        // degrades to "no source app" rather than treating as a capture
        // failure.
        self.frontmost_gate
            .run("frontmost_app", WINDOW_OP_TIMEOUT, frontmost_app_sync)
            .await
            .map_err(|err| nagori_core::AppError::Platform(err.to_string()))
    }

    // The Tauri shell controls the palette window directly via its own
    // commands; the daemon-side `WindowBehavior` only reports frontmost-app
    // metadata, so show / hide are no-ops here.
    async fn show_palette(&self) -> Result<()> {
        Ok(())
    }

    async fn hide_palette(&self) -> Result<()> {
        Ok(())
    }

    async fn activate_app(&self, bundle_id: &str) -> Result<()> {
        let bundle_id = bundle_id.to_owned();
        // Focus restore (`activateWithOptions`) runs after the palette hides
        // and before the synthesised ⌘V. Bound it so a wedged AppKit lock
        // can't hang the paste flow — on timeout we surface a platform error
        // and the desktop aborts the paste rather than letting ⌘V land in
        // whatever window kept focus.
        //
        // `activate_app_sync` also verifies the activation actually took: it
        // checks `activateWithOptions`' return value and then polls until the
        // workspace reports the target as frontmost. A terminated / unfocusable
        // target therefore surfaces as an `Err` instead of a silent success, so
        // the desktop's synthesise path aborts the ⌘V rather than typing the
        // clipboard into whatever window happened to keep focus.
        let outcome = nagori_platform::run_blocking_with_timeout(
            "activate_app",
            WINDOW_OP_TIMEOUT,
            move || activate_app_sync(&bundle_id),
        )
        .await
        .map_err(|err| nagori_core::AppError::Platform(err.to_string()))?;
        outcome.map_err(nagori_core::AppError::Platform)
    }

    async fn frontmost_focused_is_secure(&self) -> Result<SecureFocus> {
        // The AX round-trip can stall on a misbehaving frontmost process,
        // and the call is synchronous, so route through the blocking pool
        // for the same reason `frontmost_app` does.
        //
        // Bounded by [`WINDOW_OP_TIMEOUT`] like the other two window ops.
        // `frontmost_focused_is_secure_sync` already asks AX to bound each
        // per-element trip at 250 ms, but that is a best-effort request we
        // deliberately ignore the result of, and it only covers the messaging
        // layer — a hang anywhere else in the walk (the systemwide handle, a
        // `CFRelease` behind a wedged lock) would still leave the hop pending
        // forever. This is the outer guarantee: whatever AX does, the capture
        // tick is released within the window, and the timeout lands on the
        // fail-closed path below rather than stalling the loop.
        //
        // The gate then caps the cost of a *permanent* wedge at one leaked
        // worker: the fail-closed state re-runs this probe every tick, so
        // timeout-without-gate would leak one per tick. A `Busy` refusal stays
        // an `Err` — the same "AX is blind" signal a timeout gives — so the
        // fail-closed threshold keeps advancing while the wedge persists
        // rather than silently reading as "not a secure field".
        self.secure_focus_gate
            .run(
                "frontmost_focused_is_secure",
                WINDOW_OP_TIMEOUT,
                frontmost_focused_is_secure_sync,
            )
            .await
            .map_err(|err| nagori_core::AppError::Platform(err.to_string()))
    }
}

/// Report each app the workspace activates, for the life of the process.
///
/// `on_activate` gets its restore target and process id, or `None` when the
/// notice did not say which app it was. Event driven, so an app the user
/// switches to and straight away leaves is still seen, in order, which a
/// periodic look at the frontmost app can miss. Registration itself cannot
/// fail: once this returns, every activation is reported.
///
/// Register from the main thread: `NSWorkspace` posts the notification there,
/// and the block runs on the posting thread (no queue is given), so
/// `on_activate` runs on the main thread and must not block on it.
pub fn observe_app_activations(
    on_activate: impl Fn(Option<(RestoreTarget, u32)>) + Send + Sync + 'static,
) {
    use objc2_app_kit::NSWorkspaceDidActivateApplicationNotification;
    use objc2_foundation::NSNotification;

    let block = block2::RcBlock::new(move |note: std::ptr::NonNull<NSNotification>| {
        // SAFETY: the notification centre hands the block a live notification
        // for the duration of the call.
        on_activate(activated_app(unsafe { note.as_ref() }));
    });
    let workspace = NSWorkspace::sharedWorkspace();
    let center = workspace.notificationCenter();
    // SAFETY: only the shared workspace's notifications, and no queue: the
    // block runs on the posting thread, and `on_activate` is `Send + Sync`
    // for whichever thread that is. The centre copies the block and holds it
    // until the observer is removed, which it never is.
    let registration = unsafe {
        center.addObserverForName_object_queue_usingBlock(
            Some(NSWorkspaceDidActivateApplicationNotification),
            Some(&workspace),
            None,
            &block,
        )
    };
    // Never removed: the observation lasts as long as the process.
    std::mem::forget(registration);
}

/// The app an activation notice names, with its process id.
fn activated_app(note: &objc2_foundation::NSNotification) -> Option<(RestoreTarget, u32)> {
    use objc2::rc::Retained;
    use objc2_app_kit::NSWorkspaceApplicationKey;

    let info = note.userInfo()?;
    // SAFETY: an `AppKit`-provided constant, valid for the process.
    let key = unsafe { NSWorkspaceApplicationKey };
    let app = Retained::downcast::<NSRunningApplication>(info.objectForKey(key)?).ok()?;
    let pid = u32::try_from(app.processIdentifier()).ok()?;
    let target = RestoreTarget {
        source: SourceApp {
            bundle_id: app.bundleIdentifier().map(|s| s.to_string()),
            name: app.localizedName().map(|s| s.to_string()),
            executable_path: None,
        },
        native_handle: None,
        snapshot_pid: None,
    };
    Some((target, pid))
}

fn frontmost_app_sync() -> Option<FrontmostApp> {
    let workspace = NSWorkspace::sharedWorkspace();
    let app: objc2::rc::Retained<NSRunningApplication> = workspace.frontmostApplication()?;
    let bundle_id = app.bundleIdentifier().map(|s| s.to_string());
    let name = app.localizedName().map(|s| s.to_string());
    Some(FrontmostApp {
        source: SourceApp {
            bundle_id,
            name,
            executable_path: None,
        },
        window_title: None,
    })
}

/// How long to wait for `activateWithOptions` to actually move the frontmost
/// app to the target. The call returns immediately and posts the activation to
/// the main thread, so the frontmost app may not have changed yet on return. A
/// healthy hand-off lands in tens of ms; the desktop then sleeps a further
/// 60 ms before synthesising ⌘V. If the target never becomes frontmost within
/// this window we abort so the keystroke is not sent into the wrong window.
const ACTIVATION_VERIFY_DEADLINE: std::time::Duration = std::time::Duration::from_millis(500);
/// Poll cadence while waiting for the frontmost app to flip to the target.
const ACTIVATION_POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(20);

/// Activate the app identified by `bundle_id` and verify the activation took.
///
/// Returns `Err(reason)` when the target is no longer running, when
/// `activateWithOptions` reports failure, or when the target does not become
/// the frontmost app within [`ACTIVATION_VERIFY_DEADLINE`]. The caller maps the
/// reason onto `AppError::Platform` so the paste flow can abort the synthesised
/// ⌘V rather than send it into whatever window kept focus.
fn activate_app_sync(bundle_id: &str) -> std::result::Result<(), String> {
    let ns_id = NSString::from_str(bundle_id);
    let apps = NSRunningApplication::runningApplicationsWithBundleIdentifier(&ns_id);
    let Some(app) = apps.iter().next() else {
        return Err(format!(
            "focus restore target {bundle_id} is no longer running"
        ));
    };
    #[allow(deprecated)]
    let activated = app.activateWithOptions(NSApplicationActivationOptions::ActivateAllWindows);
    if !activated {
        return Err(format!(
            "activateWithOptions reported failure for {bundle_id} (target terminated or cannot be activated)"
        ));
    }
    // The activation is posted to the main thread, so poll the workspace until
    // it reports the target as frontmost before declaring success. `Instant`
    // is safe here: this is a sub-second active spin, not a wall-clock gap that
    // could span a system sleep.
    let deadline = std::time::Instant::now() + ACTIVATION_VERIFY_DEADLINE;
    loop {
        if frontmost_bundle_id().as_deref() == Some(bundle_id) {
            return Ok(());
        }
        if std::time::Instant::now() >= deadline {
            return Err(format!(
                "{bundle_id} did not become frontmost within {} ms after activation",
                ACTIVATION_VERIFY_DEADLINE.as_millis()
            ));
        }
        std::thread::sleep(ACTIVATION_POLL_INTERVAL);
    }
}

/// Bundle id of the workspace's current frontmost app, if any. A lean read used
/// to verify a focus restore actually moved the frontmost to the target.
pub(crate) fn frontmost_bundle_id() -> Option<String> {
    frontmost_process()?.bundle_id
}

/// The frontmost app's bundle id and process, read from one
/// `NSRunningApplication` so the two always describe the same process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FrontmostProcess {
    pub bundle_id: Option<String>,
    /// `None` when the OS has no process for the app (`AppKit` answers -1,
    /// e.g. once it has quit).
    pub pid: Option<i32>,
}

pub(crate) fn frontmost_process() -> Option<FrontmostProcess> {
    let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
    let pid = app.processIdentifier();
    Some(FrontmostProcess {
        bundle_id: app.bundleIdentifier().map(|s| s.to_string()),
        pid: (pid > 0).then_some(pid),
    })
}

/// Whether a password is being typed, as far as macOS lets us know.
fn frontmost_focused_is_secure_sync() -> SecureFocus {
    secure_focus(
        crate::paste_grant::may_query_app(frontmost_bundle_id().as_deref()),
        ax_focused_is_secure,
        secure_input_enabled,
    )
}

/// The rule behind [`frontmost_focused_is_secure_sync`], over the OS's answers.
///
/// Without the grant for the app in front, a missing AX answer is the normal
/// state and lasts, so it says nothing about the focused field: treating it as
/// a fault would stop recording history in every app the user did not allow.
/// Secure keyboard input stands in there. It needs no permission, and the
/// system password fields and the browsers turn it on while a password field
/// has focus. AX is not even asked, since asking makes macOS show its own
/// permission warning.
///
/// With the grant, AX stays authoritative: an app may hold secure input for
/// other reasons, as Terminal's *Secure Keyboard Entry* does.
fn secure_focus(
    may_query: bool,
    ax: impl FnOnce() -> Option<bool>,
    secure_input: impl FnOnce() -> bool,
) -> SecureFocus {
    if !may_query {
        return SecureFocus::NotAllowed {
            secure_input: secure_input(),
        };
    }
    ax().map_or_else(
        || SecureFocus::Failed {
            secure_input: secure_input(),
        },
        SecureFocus::Element,
    )
}

/// Whether any process has secure keyboard input on.
///
/// Deliberately not narrowed to the process holding it: the window server's
/// `kCGSSessionSecureInputPID` was seen naming another process than the one
/// that had turned it on.
fn secure_input_enabled() -> bool {
    #[link(name = "Carbon", kind = "framework")]
    unsafe extern "C" {
        fn IsSecureEventInputEnabled() -> u8;
    }
    // SAFETY: takes no arguments and only reads the session's state. The header
    // marks the API "not thread safe"; the one caller is the secure-focus
    // probe, whose gate lets a single call run at a time.
    unsafe { IsSecureEventInputEnabled() != 0 }
}

/// Walk the system-wide Accessibility tree to learn whether the frontmost
/// app's focused element is a secure text field. `None` when the query itself
/// failed (system-wide handle null, focused-element fetch errored,
/// role/subrole copy failed).
fn ax_focused_is_secure() -> Option<bool> {
    // Both the role and subrole forms of the constant resolve to the
    // same string ("AXSecureTextField"); checking each separately
    // covers apps that surface only one and keeps us forward-
    // compatible with hosts that promote secure-field semantics to
    // either slot.
    const SECURE: &str = "AXSecureTextField";
    // SAFETY: Each AX call below is documented thread-safe; the FFI
    // signatures match Apple's headers, and every Create-rule pointer
    // either flows into `wrap_under_create_rule` (which will release
    // through `Drop`) or is released explicitly with `CFRelease` before
    // we leave the unsafe block. We never deref a raw pointer past the
    // point we release it.
    unsafe {
        let systemwide = ax_ffi::AXUIElementCreateSystemWide();
        if systemwide.is_null() {
            return None;
        }
        // Bound the per-element AX trip so an unresponsive focused app
        // can't stall the capture loop's polling tick. Apple's docs note
        // 6 s is the default; 0.25 s is more than 100x what a healthy
        // app needs and small enough to absorb at our 500 ms cadence.
        // Errors here are non-fatal — we still proceed with the (longer)
        // default timeout.
        let _ = ax_ffi::AXUIElementSetMessagingTimeout(systemwide, 0.25);

        // The grant was checked before, so a failure here is a fault (or the
        // grant just went away), and we want that to surface as
        // `SecureFocus::Failed` so the capture-loop counter ticks. Returning
        // `Some(false)` here would silently fail-open.
        let Some(focused) = copy_element_attribute(systemwide, "AXFocusedUIElement") else {
            CFRelease(systemwide.cast());
            return None;
        };
        CFRelease(systemwide.cast());

        let role_outcome = copy_string_attribute(focused, "AXRole");
        let subrole_outcome = copy_string_attribute(focused, "AXSubrole");
        CFRelease(focused.cast());

        // `AXFocusedUIElement` already cleared the AX-permission gate,
        // so reaching here means the system handed us a valid focused
        // element. The role/subrole calls can still fail in two
        // qualitatively different ways:
        //
        //   * `AttrOutcome::Unsupported` — AX answered "this element
        //     doesn't expose this attribute" (kAXErrorAttributeUnsupported
        //     or kAXErrorNoValue). This is the thin-AX surface: an
        //     Electron window without proper AX wiring, a GPU-rendered
        //     game, a custom Cocoa control that never set
        //     `accessibilityRole`. A secure text field, by contrast, must
        //     vend AXRole = "AXSecureTextField"; the only safe reading is
        //     "not a secure field" — `Some(false)`. Anything else would
        //     tick `consecutive_secure_ax_failures` on every poll spent
        //     in a perfectly safe non-AX app.
        //
        //   * `AttrOutcome::Failed` — AX returned a transient error
        //     (kAXErrorCannotComplete timeout, kAXErrorInvalidUIElement
        //     stale handle, kAXErrorAPIDisabled mid-call, downcast
        //     mismatch). The element exists and *could* be secure;
        //     surfacing `None` lets the capture loop's fail-closed
        //     threshold absorb the failure.
        match (role_outcome, subrole_outcome) {
            (AttrOutcome::Failed, _) | (_, AttrOutcome::Failed) => None,
            (role, subrole) => {
                let role_secure = matches!(role, AttrOutcome::Value(ref s) if s == SECURE);
                let subrole_secure = matches!(subrole, AttrOutcome::Value(ref s) if s == SECURE);
                Some(role_secure || subrole_secure)
            }
        }
    }
}

/// String-attribute fetch outcome that preserves the distinction between
/// "AX said the attribute is unavailable" and "AX hit a transient error".
/// Collapsing both into `None` would force the caller to choose between
/// fail-open (drift the secret detector past every AX-poor regular app)
/// and fail-closed (escalate genuine permission flickers into snapshots
/// dropped at the threshold). The split lets the caller pick per case.
enum AttrOutcome {
    Value(String),
    /// AX reported the attribute is structurally unavailable on this
    /// element (`kAXErrorAttributeUnsupported` or `kAXErrorNoValue`).
    /// Read as "definitely not this attribute" for the SECURE check.
    Unsupported,
    /// AX returned a transient or coding error (timeout, stale element,
    /// API disabled, type mismatch). Treat as "unknown" upstream.
    Failed,
}

/// Copy a child `AXUIElementRef` attribute, transferring the +1 retain
/// to the caller. The returned pointer must be released with
/// `CFRelease` — we keep it raw rather than wrapping in `CFType`
/// because `AXUIElementRef` is an opaque type that the `core-foundation`
/// crate does not model.
unsafe fn copy_element_attribute(
    element: ax_ffi::AXUIElementRef,
    name: &str,
) -> Option<ax_ffi::AXUIElementRef> {
    let attr = CFString::new(name);
    let mut raw: ax_ffi::CFTypeRef = std::ptr::null();
    // SAFETY: `attr` is alive for the call; `&mut raw` is a valid out-
    // pointer for the +1-retained CF result.
    let err = unsafe {
        ax_ffi::AXUIElementCopyAttributeValue(
            element,
            attr.as_concrete_TypeRef().cast(),
            &raw mut raw,
        )
    };
    if err != ax_ffi::AX_ERROR_SUCCESS || raw.is_null() {
        return None;
    }
    // The opaque AX type the AX framework returns is conceptually a
    // mutable handle; cast away the const that CFTypeRef carries.
    Some(raw.cast_mut())
}

/// Copy a string-valued AX attribute, classifying the result so the
/// caller can tell a thin-AX surface from a transient AX failure.
///
/// `AttrOutcome::Unsupported` fires on `kAXErrorAttributeUnsupported`
/// and `kAXErrorNoValue` (and on success-with-null-pointer, which is
/// the same shape). `AttrOutcome::Failed` covers every other non-zero
/// AX error code plus the case where AX returned a non-string value.
/// The result is auto-released via `core_foundation::base::CFType`'s
/// `Drop`, so callers don't need to remember to free it.
unsafe fn copy_string_attribute(element: ax_ffi::AXUIElementRef, name: &str) -> AttrOutcome {
    let attr = CFString::new(name);
    let mut raw: ax_ffi::CFTypeRef = std::ptr::null();
    let err = unsafe {
        ax_ffi::AXUIElementCopyAttributeValue(
            element,
            attr.as_concrete_TypeRef().cast(),
            &raw mut raw,
        )
    };
    match err {
        ax_ffi::AX_ERROR_SUCCESS => {
            if raw.is_null() {
                return AttrOutcome::Unsupported;
            }
            // Take ownership of the +1 retain so the value drops at the
            // end of this scope no matter which arm runs.
            let value = unsafe { CFType::wrap_under_create_rule(raw) };
            value
                .downcast::<CFString>()
                .map_or(AttrOutcome::Failed, |s| AttrOutcome::Value(s.to_string()))
        }
        ax_ffi::AX_ERROR_ATTRIBUTE_UNSUPPORTED | ax_ffi::AX_ERROR_NO_VALUE => {
            AttrOutcome::Unsupported
        }
        _ => AttrOutcome::Failed,
    }
}

#[cfg(target_os = "macos")]
mod ax_ffi {
    use core::ffi::{c_int, c_void};

    pub type AXUIElementRef = *mut c_void;
    pub type CFTypeRef = *const c_void;
    pub type CFStringRef = *const c_void;
    pub type AXError = c_int;

    pub const AX_ERROR_SUCCESS: AXError = 0;
    /// `kAXErrorAttributeUnsupported`: element is well-formed but does
    /// not advertise this attribute.
    pub const AX_ERROR_ATTRIBUTE_UNSUPPORTED: AXError = -25205;
    /// `kAXErrorNoValue`: attribute is recognised but currently has no
    /// value (e.g. `AXFocusedUIElement` on a window with nothing focused).
    pub const AX_ERROR_NO_VALUE: AXError = -25212;

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        pub fn AXUIElementCreateSystemWide() -> AXUIElementRef;
        pub fn AXUIElementCopyAttributeValue(
            element: AXUIElementRef,
            attribute: CFStringRef,
            value: *mut CFTypeRef,
        ) -> AXError;
        pub fn AXUIElementSetMessagingTimeout(
            element: AXUIElementRef,
            timeout_in_seconds: f32,
        ) -> AXError;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_the_grant_secure_input_decides_and_ax_is_not_asked() {
        for secure_input in [true, false] {
            let answer = secure_focus(false, || panic!("AX must not be asked"), || secure_input);
            assert_eq!(answer, SecureFocus::NotAllowed { secure_input });
        }
    }

    #[test]
    fn with_the_grant_an_ax_answer_wins_over_secure_input() {
        for ax in [true, false] {
            for secure_input in [true, false] {
                assert_eq!(
                    secure_focus(true, || Some(ax), || secure_input),
                    SecureFocus::Element(ax),
                );
            }
        }
    }

    #[test]
    fn a_failed_ax_query_is_reported_as_a_failure() {
        for secure_input in [true, false] {
            assert_eq!(
                secure_focus(true, || None, || secure_input),
                SecureFocus::Failed { secure_input },
            );
        }
    }

    /// The probe runs on the blocking pool, and some `HIToolbox` calls abort the
    /// process off the main thread. The answer depends on the host.
    #[test]
    fn secure_input_can_be_read_off_the_main_thread() {
        std::thread::spawn(secure_input_enabled)
            .join()
            .expect("the call returns");
    }
}
