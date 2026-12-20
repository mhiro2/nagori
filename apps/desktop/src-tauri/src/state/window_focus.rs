//! The palette session: one showing of the palette, together with the
//! frontmost app captured when it opened, so a paste re-focuses the user's
//! prior app before synthesising the keystroke. macOS / Windows capture a real
//! restore target; Linux Wayland records `None` (no portable foreground query).
//!
//! A paste awaits settings, the clipboard lease and the copy before it hides
//! the palette, and the user can dismiss (or dismiss and reopen) the palette
//! at any of those points. Each showing therefore gets a generation number: a
//! palette action takes a [`PaletteTicket`] when it starts and only acts while
//! that showing is still the open one, so a request that outlives its palette
//! is dropped instead of pasting into whatever the user moved on to.
//!
//! A showing can also be *kept open*: the palette then stays up after a paste
//! or a copy and while the user works in other apps, so one search serves
//! several input fields in turn. The app captured at open goes stale as soon
//! as the user moves on, so while kept open the target follows the app the
//! user activates (`NSWorkspace` activation notifications on macOS,
//! `EVENT_SYSTEM_FOREGROUND` on Windows, both observed for the life of the
//! process), and each paste goes to the app the user was in last before coming
//! back to the palette.

use nagori_platform::RestoreTarget;
#[cfg(target_os = "macos")]
use nagori_platform_macos::MacosWindowBehavior;
#[cfg(target_os = "windows")]
use nagori_platform_windows::WindowsWindowBehavior;

use super::AppState;

/// Whether this platform records a restore target when the palette opens. On
/// macOS and Windows a missing target means the capture failed, and the
/// synthesised paste must not go out blind; Linux Wayland never has one, and
/// relies on the compositor handing focus back once the palette hides.
pub const RESTORE_TARGET_EXPECTED: bool = cfg!(any(target_os = "macos", target_os = "windows"));

/// Which showing of the palette a palette action was started in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaletteTicket(u64);

impl PaletteTicket {
    /// The showing's number, which the palette learns when it is shown
    /// (`current_palette_session`) and which ties a paste failure notice or a
    /// placement request back to the showing it belongs to.
    pub const fn id(self) -> u64 {
        self.0
    }

    /// The ticket for the showing the palette names by [`Self::id`].
    pub const fn from_id(id: u64) -> Self {
        Self(id)
    }
}

/// The showing a [`PaletteTicket`] belongs to is no longer the open one: the
/// palette was dismissed, or dismissed and shown again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaletteSessionEnded;

/// State of the palette's current (or last) showing.
#[derive(Debug, Default)]
pub struct PaletteSession {
    generation: u64,
    open: bool,
    target: Option<RestoreTarget>,
    /// Where the pointer was when this showing was placed, so a later
    /// placement for the same showing (the palette's measured alignment, a
    /// width change) lines up with where the user summoned it, not with
    /// wherever the pointer has wandered since.
    open_pointer: Option<(f64, f64)>,
    /// Whether this showing was placed with the pointer over its rows. The
    /// palette asks rather than going by its own copy of the settings, which
    /// can lag a change just made in the Settings window.
    placed_at_pointer: bool,
    /// The user dragged this showing somewhere else. Its later size changes
    /// then keep it there instead of placing it again; the next showing opens
    /// where the settings say.
    moved_by_user: bool,
    /// `target` is Nagori itself: the palette was opened while one of its own
    /// windows (Settings) was in front. Kept as the target of an ordinary
    /// paste, as before; a showing kept open never pastes into it, as the
    /// palette would stay in front and take the keystroke.
    target_is_own: bool,
    /// The user kept this showing open: pastes and copies leave it up, and
    /// `target` follows the app the user works in (see [`Frontmost`]). Never
    /// carried over to the next showing.
    kept_open: bool,
    /// The platform's activation feed is reporting (see
    /// [`AppState::set_activation_feed_live`]). Process-wide, not reset per
    /// showing. Without it `target` cannot follow the user, so a showing kept
    /// open has no target to paste into.
    activation_feed_live: bool,
}

/// An app coming to the front, as the kept-open tracking sees it.
// Linux has no activation feed and no frontmost probe: only `Unknown` occurs.
#[cfg_attr(
    not(any(target_os = "macos", target_os = "windows", test)),
    allow(dead_code)
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Frontmost {
    /// Nagori itself (the palette, or the Settings window): not a paste
    /// target, and says nothing about where the user was before.
    Own,
    /// Another app, which becomes the paste target. One missing the identity
    /// the platform re-focuses it by (a bundle id on macOS, a window handle on
    /// Windows) still replaces the old target: a paste then stops short with a
    /// "paste manually" notice instead of going to the app the user left.
    Other(RestoreTarget),
    /// An app came to the front but the feed could not say which: the user
    /// is somewhere the target cannot name, so the old target is dropped and
    /// a paste stops at the copy.
    Unidentified,
    /// The probe had no answer (no app in front during a switch): keep the
    /// last target.
    Unknown,
}

impl PaletteSession {
    /// A new showing begins with `target` as the app to paste back into.
    fn begin(&mut self, target: Option<RestoreTarget>) {
        self.generation += 1;
        self.open = true;
        self.target = target;
        self.open_pointer = None;
        self.placed_at_pointer = false;
        self.moved_by_user = false;
        self.target_is_own = false;
        self.kept_open = false;
    }

    /// The showing ends without handing its target to an action.
    fn end(&mut self) {
        self.open = false;
        self.target = None;
        self.kept_open = false;
    }

    /// Keep the ticket's showing open, or let it go back to closing after an
    /// action. Returns whether it is kept open now: `false` when released, or
    /// when the showing already ended.
    const fn keep_open(&mut self, ticket: PaletteTicket, kept: bool) -> bool {
        if !self.is_current(ticket) {
            return false;
        }
        self.kept_open = kept;
        kept
    }

    const fn kept_open_for(&self, ticket: PaletteTicket) -> bool {
        self.is_current(ticket) && self.kept_open
    }

    const fn kept_open_now(&self) -> bool {
        self.open && self.kept_open
    }

    /// An app came to the front: while the open showing is kept open, another
    /// app becomes its paste target.
    fn note_frontmost(&mut self, seen: Frontmost) {
        if !self.kept_open_now() {
            return;
        }
        match seen {
            Frontmost::Other(target) => {
                self.target = Some(target);
                self.target_is_own = false;
            }
            Frontmost::Unidentified => {
                self.target = None;
                self.target_is_own = false;
            }
            Frontmost::Own | Frontmost::Unknown => {}
        }
    }

    /// The paste target of a showing kept open, leaving the showing open.
    /// `None` when there is none to paste into: Nagori itself, or any target
    /// while the activation feed is not reporting, as it may be an app the
    /// user has since left.
    fn kept_open_target(
        &self,
        ticket: PaletteTicket,
    ) -> Result<Option<RestoreTarget>, PaletteSessionEnded> {
        if !self.kept_open_for(ticket) {
            return Err(PaletteSessionEnded);
        }
        Ok(if self.target_is_own || !self.activation_feed_live {
            None
        } else {
            self.target.clone()
        })
    }

    fn ticket(&self) -> Option<PaletteTicket> {
        self.open.then_some(PaletteTicket(self.generation))
    }

    const fn is_current(&self, ticket: PaletteTicket) -> bool {
        self.open && self.generation == ticket.0
    }

    /// End the ticket's showing on behalf of the action holding it and hand
    /// over the restore target, or refuse when that showing already ended.
    const fn finish(
        &mut self,
        ticket: PaletteTicket,
    ) -> Result<Option<RestoreTarget>, PaletteSessionEnded> {
        if !self.is_current(ticket) {
            return Err(PaletteSessionEnded);
        }
        self.open = false;
        Ok(self.target.take())
    }

    const fn shown_since(&self, ticket: PaletteTicket) -> bool {
        self.generation != ticket.0
    }
}

impl AppState {
    fn with_palette_session<T>(&self, f: impl FnOnce(&mut PaletteSession) -> T) -> T {
        let mut session = self
            .palette_session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        f(&mut session)
    }

    /// Start a new palette showing, snapshotting the current frontmost app as
    /// its restore target — call this immediately *before* showing the palette
    /// so the snapshot reflects the source the user copied from / wants to
    /// paste back into. macOS uses `AppKit`, Windows uses
    /// `GetForegroundWindow` (and stamps the HWND into `native_handle`
    /// so `SetForegroundWindow` can re-foreground the *original* window
    /// at paste time), Linux Wayland records `None` because the
    /// compositor does not expose a portable foreground-surface query.
    pub fn begin_palette_session(&self) {
        let (snapshot, own) = match frontmost_for_kept_open() {
            Frontmost::Other(target) => (Some(target), false),
            Frontmost::Own => (capture_restore_target_blocking(), true),
            Frontmost::Unidentified | Frontmost::Unknown => (None, false),
        };
        self.with_palette_session(|session| {
            session.begin(snapshot);
            session.target_is_own = own;
        });
    }

    /// [`Self::begin_palette_session`] with a given restore target instead of
    /// probing the host's frontmost app.
    #[cfg(test)]
    pub(crate) fn begin_palette_session_with(&self, target: Option<RestoreTarget>) {
        self.with_palette_session(|session| session.begin(target));
    }

    /// The palette is being hidden without an action: discard its restore
    /// target and stop any action still in flight for this showing.
    pub fn end_palette_session(&self) {
        self.with_palette_session(PaletteSession::end);
    }

    /// The showing a palette action starts in, or `None` when the palette is
    /// not open (the request arrived after it was dismissed).
    pub fn palette_ticket(&self) -> Option<PaletteTicket> {
        self.with_palette_session(|session| session.ticket())
    }

    /// Whether the ticket's showing is still the open one.
    pub fn palette_session_is_current(&self, ticket: PaletteTicket) -> bool {
        self.with_palette_session(|session| session.is_current(ticket))
    }

    /// The pointer position the open showing was placed at, recording `read()`
    /// as that position the first time it is asked for. `None` while the
    /// palette is not open.
    ///
    /// `read` runs without the session lock held: reading the pointer can wait
    /// on the UI thread, which may itself be waiting for this lock (showing or
    /// hiding the palette), so holding it across the read could deadlock.
    pub fn open_pointer_or(&self, read: impl FnOnce() -> Option<(f64, f64)>) -> Option<(f64, f64)> {
        let (generation, recorded) = self.with_palette_session(|session| {
            (
                session.open.then_some(session.generation),
                session.open_pointer,
            )
        });
        let generation = generation?;
        if recorded.is_some() {
            return recorded;
        }
        let point = read()?;
        self.with_palette_session(|session| {
            // Kept only for the showing it was read for; a recording made
            // meanwhile (another placement of the same showing) wins.
            (session.open && session.generation == generation)
                .then(|| *session.open_pointer.get_or_insert(point))
        })
    }

    /// The pointer position the ticket's showing was placed at, if that
    /// showing is still open and was placed at the pointer.
    /// Note that the open showing was placed with the pointer over its rows.
    pub fn note_placed_at_pointer(&self) {
        self.with_palette_session(|session| {
            if session.open {
                session.placed_at_pointer = true;
            }
        });
    }

    /// Whether the ticket's showing is the open one and was placed with the
    /// pointer over its rows.
    pub fn placed_at_pointer(&self, ticket: PaletteTicket) -> bool {
        self.with_palette_session(|session| session.is_current(ticket) && session.placed_at_pointer)
    }

    /// The user starts dragging the ticket's showing. Returns `false`,
    /// noting nothing, when that showing is no longer the open one.
    pub fn note_palette_moved(&self, ticket: PaletteTicket) -> bool {
        self.with_palette_session(|session| {
            let current = session.is_current(ticket);
            if current {
                session.moved_by_user = true;
            }
            current
        })
    }

    /// Whether the open showing was dragged by the user.
    pub fn palette_moved_by_user(&self) -> bool {
        self.with_palette_session(|session| session.open && session.moved_by_user)
    }

    pub fn open_pointer(&self, ticket: PaletteTicket) -> Option<(f64, f64)> {
        self.with_palette_session(|session| {
            session
                .is_current(ticket)
                .then_some(session.open_pointer)
                .flatten()
        })
    }

    /// Keep the ticket's showing open (`kept`) or let it close after its next
    /// action again. Returns whether the showing is kept open now; `false`
    /// when it already ended. While kept open, the paste target follows the
    /// activation feed (see [`Self::note_app_activated`]).
    pub fn set_palette_kept_open(&self, ticket: PaletteTicket, kept: bool) -> bool {
        self.with_palette_session(|session| session.keep_open(ticket, kept))
    }

    /// An app came to the front (the platform's activation feed, observed for
    /// the life of the process). Moves the paste target of a showing kept
    /// open; ignored otherwise.
    pub fn note_app_activated(&self, seen: Frontmost) {
        self.with_palette_session(|session| session.note_frontmost(seen));
    }

    /// The platform's activation feed started (`true`) or stopped (`false`)
    /// reporting. A palette kept open only pastes while it reports.
    #[cfg_attr(
        not(any(target_os = "macos", target_os = "windows", test)),
        allow(dead_code)
    )]
    pub fn set_activation_feed_live(&self, live: bool) {
        self.with_palette_session(|session| session.activation_feed_live = live);
    }

    /// Whether the ticket's showing is the open one and kept open.
    pub fn palette_kept_open(&self, ticket: PaletteTicket) -> bool {
        self.with_palette_session(|session| session.kept_open_for(ticket))
    }

    /// Whether the open showing, whichever it is, is kept open.
    pub fn open_palette_kept_open(&self) -> bool {
        self.with_palette_session(|session| session.kept_open_now())
    }

    /// Re-read the frontmost app for a showing kept open, before the palette
    /// takes focus back (the shortcut pressed from another app): the paste
    /// target becomes the app the user is in right now.
    pub fn retarget_kept_open_palette(&self) {
        if !self.open_palette_kept_open() {
            return;
        }
        // Probed without the session lock held: the probe is a blocking call
        // into the window server.
        let seen = frontmost_for_kept_open();
        self.note_app_activated(seen);
    }

    /// The paste target of the ticket's showing while it is kept open. The
    /// showing stays open; fails when it ended or is no longer kept open.
    pub fn kept_open_palette_target(
        &self,
        ticket: PaletteTicket,
    ) -> Result<Option<RestoreTarget>, PaletteSessionEnded> {
        self.with_palette_session(|session| session.kept_open_target(ticket))
    }

    /// Close the ticket's showing for the action about to hide the palette and
    /// take its restore target. Fails when the palette was dismissed (or
    /// reopened) after the action started, in which case the action must stop
    /// short of hiding, re-focusing, or pasting.
    pub fn finish_palette_session(
        &self,
        ticket: PaletteTicket,
    ) -> Result<Option<RestoreTarget>, PaletteSessionEnded> {
        self.with_palette_session(|session| session.finish(ticket))
    }

    /// [`Self::palette_session_is_current`] detached from `self`, so the
    /// clipboard lease can ask it as the last step before a palette copy is
    /// written: reading a large entry gives the user time to dismiss the
    /// palette and copy something else.
    pub fn palette_session_probe(
        &self,
        ticket: PaletteTicket,
    ) -> impl Fn() -> bool + Send + Sync + 'static {
        let session = std::sync::Arc::clone(&self.palette_session);
        move || {
            session
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .is_current(ticket)
        }
    }

    /// [`Self::kept_open_palette_target`] detached from `self`, so a paste from
    /// a palette kept open can ask it as the last step before the keystroke.
    pub fn kept_open_target_probe(
        &self,
        ticket: PaletteTicket,
    ) -> impl Fn() -> Result<Option<RestoreTarget>, PaletteSessionEnded> + Send + Sync + 'static
    {
        let session = std::sync::Arc::clone(&self.palette_session);
        move || {
            session
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .kept_open_target(ticket)
        }
    }

    /// A check for whether the palette was shown again after the ticket's
    /// showing, detached from `self` so it can run as the paste's last step
    /// before the keystroke: a reopened palette holds focus, so the keys would
    /// land in it.
    pub fn palette_reopen_probe(
        &self,
        ticket: PaletteTicket,
    ) -> impl FnOnce() -> bool + Send + 'static {
        let session = std::sync::Arc::clone(&self.palette_session);
        move || {
            session
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .shown_since(ticket)
        }
    }
}

/// The frontmost app, with Nagori's own process told apart by process id
/// (which holds in an unbundled development build too).
#[cfg(target_os = "macos")]
fn frontmost_for_kept_open() -> Frontmost {
    match MacosWindowBehavior::capture_restore_target_with_pid_blocking() {
        None => Frontmost::Unknown,
        Some((_, pid)) if pid == std::process::id() => Frontmost::Own,
        Some((target, _)) => Frontmost::Other(target),
    }
}

#[cfg(target_os = "windows")]
fn frontmost_for_kept_open() -> Frontmost {
    match WindowsWindowBehavior::capture_restore_target_blocking() {
        None => Frontmost::Unknown,
        Some(target) if target.snapshot_pid == Some(std::process::id()) => Frontmost::Own,
        Some(target) => Frontmost::Other(target),
    }
}

/// Linux Wayland has no foreground query; the tracker never runs there.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const fn frontmost_for_kept_open() -> Frontmost {
    Frontmost::Unknown
}

/// Cross-platform synchronous restore-target probe used to seed the palette
/// session. The helper avoids dragging a `tokio` runtime
/// into Tauri command callbacks (some are sync, e.g. `open_palette`) by
/// going through each platform crate's `_blocking` accessor. Linux
/// Wayland has no portable equivalent, so the helper returns `None`
/// without erroring — see `LinuxWindowBehavior` for the trade-off.
#[cfg(target_os = "macos")]
fn capture_restore_target_blocking() -> Option<RestoreTarget> {
    MacosWindowBehavior::capture_restore_target_blocking()
}

#[cfg(target_os = "windows")]
fn capture_restore_target_blocking() -> Option<RestoreTarget> {
    WindowsWindowBehavior::capture_restore_target_blocking()
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const fn capture_restore_target_blocking() -> Option<RestoreTarget> {
    None
}

#[cfg(test)]
mod tests {
    use nagori_core::SourceApp;

    use super::*;

    fn target(bundle_id: &str) -> RestoreTarget {
        RestoreTarget {
            source: SourceApp {
                bundle_id: Some(bundle_id.to_owned()),
                name: None,
                executable_path: None,
            },
            native_handle: None,
            snapshot_pid: None,
        }
    }

    /// A session whose activation feed is reporting, as in the running app.
    fn followed_session() -> PaletteSession {
        PaletteSession {
            activation_feed_live: true,
            ..PaletteSession::default()
        }
    }

    fn bundle(target: Option<RestoreTarget>) -> Option<String> {
        target.and_then(|t| t.source.bundle_id)
    }

    #[test]
    fn placed_at_pointer_belongs_to_the_showing_it_was_noted_in() {
        let state = crate::state::test_support::build_test_state();
        state.begin_palette_session_with(None);
        let first = state.palette_ticket().expect("open");
        assert!(!state.placed_at_pointer(first));
        state.note_placed_at_pointer();
        assert!(state.placed_at_pointer(first));

        // A new showing starts unplaced, and the old ticket no longer answers.
        state.begin_palette_session_with(None);
        let second = state.palette_ticket().expect("open");
        assert!(!state.placed_at_pointer(second));
        assert!(!state.placed_at_pointer(first));

        // Nothing is noted for a palette that is not open.
        state.end_palette_session();
        state.note_placed_at_pointer();
        assert!(!state.placed_at_pointer(second));
    }

    #[test]
    fn a_drag_belongs_to_the_showing_it_moved() {
        let state = crate::state::test_support::build_test_state();
        state.begin_palette_session_with(None);
        let first = state.palette_ticket().expect("open");
        assert!(!state.palette_moved_by_user());
        assert!(state.note_palette_moved(first));
        assert!(state.palette_moved_by_user());

        // The next showing opens where the settings say again, and a drag
        // reported for the old one is ignored.
        state.begin_palette_session_with(None);
        assert!(!state.palette_moved_by_user());
        assert!(!state.note_palette_moved(first));
        assert!(!state.palette_moved_by_user());

        // A palette that is not open was not moved.
        let second = state.palette_ticket().expect("open");
        assert!(state.note_palette_moved(second));
        state.end_palette_session();
        assert!(!state.palette_moved_by_user());
    }

    #[test]
    fn a_showing_keeps_the_pointer_it_was_placed_at() {
        let state = crate::state::test_support::build_test_state();
        state.begin_palette_session_with(None);
        let first = state.palette_ticket().expect("open");
        assert_eq!(
            state.open_pointer_or(|| Some((10.0, 20.0))),
            Some((10.0, 20.0))
        );
        // Later placements of the same showing reuse it instead of a new read.
        assert_eq!(
            state.open_pointer_or(|| Some((99.0, 99.0))),
            Some((10.0, 20.0))
        );
        assert_eq!(state.open_pointer(first), Some((10.0, 20.0)));

        // A new showing records its own; the old ticket no longer reaches it.
        state.begin_palette_session_with(None);
        assert_eq!(state.open_pointer(first), None);
        assert_eq!(state.open_pointer_or(|| Some((5.0, 6.0))), Some((5.0, 6.0)));
        let second = state.palette_ticket().expect("open");
        assert_eq!(first.id() + 1, second.id());
        assert_eq!(crate::state::PaletteTicket::from_id(second.id()), second);

        // Closed: nothing is recorded or handed out.
        state.end_palette_session();
        assert_eq!(state.open_pointer(second), None);
        assert_eq!(state.open_pointer_or(|| Some((1.0, 1.0))), None);
    }

    #[test]
    fn reads_the_pointer_without_holding_the_session_lock() {
        // Reading the pointer can wait on the UI thread, which may be waiting
        // for this lock; the read must find it free.
        let state = crate::state::test_support::build_test_state();
        state.begin_palette_session_with(None);
        let point = state.open_pointer_or(|| {
            assert!(
                state.palette_session.try_lock().is_ok(),
                "the session lock is held across the pointer read",
            );
            Some((3.0, 4.0))
        });
        assert_eq!(point, Some((3.0, 4.0)));
    }

    #[test]
    fn no_ticket_before_the_palette_opens_or_after_it_hides() {
        let mut session = PaletteSession::default();
        assert_eq!(session.ticket(), None);
        session.begin(Some(target("com.example.editor")));
        assert!(session.ticket().is_some());
        session.end();
        assert_eq!(session.ticket(), None);
    }

    #[test]
    fn the_action_finishing_its_showing_takes_the_target() {
        let mut session = PaletteSession::default();
        session.begin(Some(target("com.example.editor")));
        let ticket = session.ticket().expect("open palette");
        assert_eq!(
            bundle(session.finish(ticket).expect("still open")),
            Some("com.example.editor".to_owned())
        );
        // The showing is over: a second action from it gets nothing.
        assert_eq!(session.finish(ticket), Err(PaletteSessionEnded));
        assert!(!session.shown_since(ticket));
    }

    #[test]
    fn a_dismissal_while_the_action_waits_stops_it() {
        let mut session = PaletteSession::default();
        session.begin(Some(target("com.example.editor")));
        let ticket = session.ticket().expect("open palette");
        session.end();
        assert!(!session.is_current(ticket));
        assert_eq!(session.finish(ticket), Err(PaletteSessionEnded));
    }

    #[test]
    fn a_reopened_palette_is_a_different_showing() {
        let mut session = PaletteSession::default();
        session.begin(Some(target("com.example.editor")));
        let stale = session.ticket().expect("open palette");
        session.end();
        session.begin(Some(target("com.example.browser")));
        // The old request must not take the new showing's target.
        assert!(!session.is_current(stale));
        assert_eq!(session.finish(stale), Err(PaletteSessionEnded));
        let fresh = session.ticket().expect("reopened palette");
        assert_eq!(
            bundle(session.finish(fresh).expect("current showing")),
            Some("com.example.browser".to_owned())
        );
    }

    #[test]
    fn a_showing_kept_open_follows_the_app_the_user_works_in() {
        let mut session = followed_session();
        session.begin(Some(target("com.example.editor")));
        let ticket = session.ticket().expect("open palette");
        // Activations before the keep change nothing.
        session.note_frontmost(Frontmost::Other(target("com.example.mail")));
        assert!(session.keep_open(ticket, true));
        assert!(session.kept_open_for(ticket));
        // The palette in front says nothing about where the user was.
        session.note_frontmost(Frontmost::Own);
        session.note_frontmost(Frontmost::Unknown);
        assert_eq!(
            bundle(session.kept_open_target(ticket).expect("kept")),
            Some("com.example.editor".to_owned())
        );
        // Moving to another app retargets the paste, and the showing stays
        // open across it.
        session.note_frontmost(Frontmost::Other(target("com.example.browser")));
        assert_eq!(
            bundle(session.kept_open_target(ticket).expect("kept")),
            Some("com.example.browser".to_owned())
        );
        assert_eq!(
            bundle(session.kept_open_target(ticket).expect("still kept")),
            Some("com.example.browser".to_owned())
        );
        assert!(session.is_current(ticket));
    }

    #[test]
    fn a_showing_opened_over_nagori_itself_has_no_target_while_kept_open() {
        let mut session = followed_session();
        session.begin(Some(target("dev.nagori.app")));
        session.target_is_own = true;
        let ticket = session.ticket().expect("open palette");
        assert!(session.keep_open(ticket, true));
        assert_eq!(session.kept_open_target(ticket), Ok(None));
        // Once the user works in another app, that app is the target.
        session.note_frontmost(Frontmost::Other(target("com.example.editor")));
        assert_eq!(
            bundle(session.kept_open_target(ticket).expect("kept")),
            Some("com.example.editor".to_owned())
        );
    }

    #[test]
    fn keeping_open_ends_with_the_showing() {
        let mut session = followed_session();
        session.begin(Some(target("com.example.editor")));
        let ticket = session.ticket().expect("open palette");
        assert!(session.keep_open(ticket, true));
        session.end();
        assert!(!session.kept_open_for(ticket));
        assert_eq!(session.kept_open_target(ticket), Err(PaletteSessionEnded));
        // The next showing closes after an action again, and an old ticket
        // cannot keep it open.
        session.begin(None);
        let next = session.ticket().expect("reopened");
        assert!(!session.kept_open_for(next));
        assert!(!session.keep_open(ticket, true));
        assert!(!session.kept_open_for(next));
        // Activations for a showing that is not kept open are ignored.
        session.note_frontmost(Frontmost::Other(target("com.example.browser")));
        assert_eq!(session.target, None);
    }

    #[test]
    fn a_released_keep_stops_following_activations() {
        let state = crate::state::test_support::build_test_state();
        state.set_activation_feed_live(true);
        state.begin_palette_session_with(Some(target("com.example.editor")));
        let ticket = state.palette_ticket().expect("open");
        assert!(state.set_palette_kept_open(ticket, true));
        assert!(state.open_palette_kept_open());
        assert!(!state.set_palette_kept_open(ticket, false));
        assert!(!state.open_palette_kept_open());
        state.note_app_activated(Frontmost::Other(target("com.example.browser")));
        assert!(state.set_palette_kept_open(ticket, true));
        assert_eq!(
            bundle(state.kept_open_palette_target(ticket).expect("kept")),
            Some("com.example.editor".to_owned())
        );
        state.note_app_activated(Frontmost::Other(target("com.example.terminal")));
        state.note_app_activated(Frontmost::Own);
        assert_eq!(
            bundle(state.kept_open_palette_target(ticket).expect("kept")),
            Some("com.example.terminal".to_owned())
        );
    }

    #[test]
    fn a_showing_kept_open_has_no_target_while_the_feed_is_not_reporting() {
        let mut session = PaletteSession::default();
        session.begin(Some(target("com.example.editor")));
        let ticket = session.ticket().expect("open palette");
        assert!(session.keep_open(ticket, true));
        // Never started (the hook could not be set up): fail closed.
        assert_eq!(session.kept_open_target(ticket), Ok(None));
        session.activation_feed_live = true;
        assert_eq!(
            bundle(session.kept_open_target(ticket).expect("kept")),
            Some("com.example.editor".to_owned())
        );
        // Stopped later: whatever it last saw may be an app the user left.
        session.activation_feed_live = false;
        assert_eq!(session.kept_open_target(ticket), Ok(None));
    }

    #[test]
    fn an_unidentified_app_in_front_drops_the_target() {
        let mut session = followed_session();
        session.begin(Some(target("com.example.editor")));
        let ticket = session.ticket().expect("open palette");
        assert!(session.keep_open(ticket, true));
        session.note_frontmost(Frontmost::Unidentified);
        assert_eq!(session.kept_open_target(ticket), Ok(None));
        // The palette coming back to the front does not bring the old one
        // back; the next app the user moves to does become the target.
        session.note_frontmost(Frontmost::Own);
        assert_eq!(session.kept_open_target(ticket), Ok(None));
        session.note_frontmost(Frontmost::Other(target("com.example.browser")));
        assert_eq!(
            bundle(session.kept_open_target(ticket).expect("kept")),
            Some("com.example.browser".to_owned())
        );
    }

    #[test]
    fn reopening_after_a_paste_hid_the_palette_is_detected() {
        let mut session = PaletteSession::default();
        session.begin(None);
        let ticket = session.ticket().expect("open palette");
        // Linux: the showing carries no target on purpose, which is not a
        // dismissal.
        assert_eq!(session.finish(ticket), Ok(None));
        assert!(!session.shown_since(ticket));
        session.begin(None);
        assert!(session.shown_since(ticket));
    }
}
