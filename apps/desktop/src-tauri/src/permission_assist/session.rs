//! The permissions window's state, as plain data with the transitions the
//! orchestration in `mod.rs` applies. Kept free of Tauri and async so every
//! transition is unit-tested.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum AssistMode {
    Welcome,
    Manage,
}

/// What the OS reports, as the window shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum PermissionView {
    /// No answer yet.
    Checking,
    /// The check failed or timed out; not the same as "not granted".
    Unknown,
    Missing,
    Granted,
    /// Granted for the apps the user chose only (macOS 27.3): auto-paste
    /// works there and stays a copy elsewhere. Counts as granted for the
    /// assist, which stops; the user may still widen it in System Settings.
    Limited,
    /// Nothing to set up on this host.
    Unavailable,
}

impl PermissionView {
    /// Auto-paste works in at least some apps.
    pub(crate) const fn is_granted(self) -> bool {
        matches!(self, Self::Granted | Self::Limited)
    }
}

/// Where the assisted grant stands, independent of the OS answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum AssistPhase {
    Idle,
    OpeningPane,
    Assisting,
    PaneFailed,
    /// System Settings was closed while assisting.
    PaneClosed,
    /// The 60 s watch ended without a grant; the icon still drags.
    TimedOut,
}

/// Rejected drops in a row before the manual steps open by themselves.
const REJECTIONS_BEFORE_MANUAL: u8 = 2;

#[derive(Debug, Clone)]
pub(crate) struct SessionState {
    pub generation: u64,
    pub revision: u64,
    pub mode: AssistMode,
    pub permission: PermissionView,
    pub assist: AssistPhase,
    /// Sitting beside System Settings right now.
    pub docked: bool,
    /// A drag source can be offered (running from an `.app`, view placed).
    pub drag_available: bool,
    /// Latched once per session after repeated rejected drops; the page
    /// opens the manual steps on the rising edge only.
    pub expand_manual: bool,
    rejected_in_row: u8,
}

impl SessionState {
    pub(crate) const fn new() -> Self {
        Self {
            generation: 0,
            revision: 0,
            mode: AssistMode::Manage,
            permission: PermissionView::Checking,
            assist: AssistPhase::Idle,
            docked: false,
            drag_available: false,
            expand_manual: false,
            rejected_in_row: 0,
        }
    }

    /// A fresh session for a window that was hidden.
    pub(crate) const fn start(&mut self, mode: AssistMode, drag_available: bool) {
        let generation = self.generation + 1;
        *self = Self {
            generation,
            revision: self.revision,
            mode,
            drag_available,
            ..Self::new()
        };
    }

    /// Asked to show while already showing: a welcome stays a welcome.
    pub(crate) fn request_mode(&mut self, mode: AssistMode) {
        if self.mode != AssistMode::Welcome {
            self.mode = mode;
        }
    }

    /// Whether "Allow…" may open System Settings now: only for a grant known
    /// to be missing (not granted meanwhile, not a check that could not
    /// tell) and not while an assist is already under way.
    pub(crate) const fn may_open_pane(&self) -> bool {
        matches!(
            self.permission,
            PermissionView::Missing | PermissionView::Limited
        ) && !self.is_assisting()
    }

    pub(crate) const fn is_assisting(&self) -> bool {
        matches!(
            self.assist,
            AssistPhase::OpeningPane | AssistPhase::Assisting
        )
    }

    /// Whether the icon should be a drag source now: while assisting, and
    /// still after the watch timed out, but not once System Settings closed
    /// (there is nothing to drop onto until it is reopened).
    pub(crate) const fn wants_drag_source(&self) -> bool {
        self.drag_available
            && !self.permission.is_granted()
            && matches!(self.assist, AssistPhase::Assisting | AssistPhase::TimedOut)
    }

    /// Apply a check result. Returns `true` when the grant just landed.
    pub(crate) const fn apply_check(&mut self, view: PermissionView) -> bool {
        let was_granted = self.permission.is_granted();
        self.permission = view;
        match view {
            PermissionView::Granted | PermissionView::Limited if !was_granted => {
                self.assist = AssistPhase::Idle;
                self.docked = false;
                true
            }
            // Widened to the whole Mac: a failed "Change apps…" no longer
            // matters.
            PermissionView::Granted if matches!(self.assist, AssistPhase::PaneFailed) => {
                self.assist = AssistPhase::Idle;
                false
            }
            // Revoked after a grant: back to the plain "Allow…" state, without
            // reopening the OS on our own.
            PermissionView::Missing if was_granted => {
                self.assist = AssistPhase::Idle;
                false
            }
            // A failed check while assisting keeps the drag and the docking.
            _ => false,
        }
    }

    pub(crate) const fn begin_opening(&mut self) {
        self.assist = AssistPhase::OpeningPane;
        self.rejected_in_row = 0;
    }

    pub(crate) const fn pane_opened(&mut self) {
        self.assist = AssistPhase::Assisting;
    }

    pub(crate) const fn pane_failed(&mut self) {
        self.assist = AssistPhase::PaneFailed;
    }

    /// "Change apps…" on a grant for chosen apps opened System Settings, or
    /// failed to. There is no grant to wait for, so nothing is watched: a
    /// failure is shown beside the limited grant (which stays as it is) with
    /// a retry, and a later success clears it. Returns `true` when the
    /// snapshot changed.
    pub(crate) fn change_apps_finished(&mut self, opened: bool) -> bool {
        let next = if opened {
            AssistPhase::Idle
        } else {
            AssistPhase::PaneFailed
        };
        let changed = self.assist != next;
        self.assist = next;
        changed
    }

    pub(crate) fn pane_closed(&mut self) {
        if self.assist == AssistPhase::Assisting {
            self.assist = AssistPhase::PaneClosed;
        }
        self.docked = false;
    }

    pub(crate) fn timed_out(&mut self) {
        if self.assist == AssistPhase::Assisting {
            self.assist = AssistPhase::TimedOut;
        }
        self.docked = false;
    }

    /// "Check again" after the watch ended resumes it.
    pub(crate) const fn resume_watch(&mut self) -> bool {
        if matches!(self.assist, AssistPhase::TimedOut) && !self.permission.is_granted() {
            self.assist = AssistPhase::Assisting;
            return true;
        }
        false
    }

    /// A drag ended. Returns `true` when the snapshot changed.
    pub(crate) const fn drag_ended(&mut self, accepted: bool) -> bool {
        if accepted {
            self.rejected_in_row = 0;
            return false;
        }
        self.rejected_in_row = self.rejected_in_row.saturating_add(1);
        if !self.expand_manual && self.rejected_in_row >= REJECTIONS_BEFORE_MANUAL {
            self.expand_manual = true;
            return true;
        }
        false
    }

    /// Retire the current generation, so anything still in flight for it is
    /// recognised as stale. The next `start` moves on from here.
    pub(crate) const fn invalidate(&mut self) {
        self.generation += 1;
    }

    /// Stop whatever was running; the window is about to hide.
    pub(crate) const fn end(&mut self) {
        if self.is_assisting()
            || matches!(self.assist, AssistPhase::TimedOut | AssistPhase::PaneClosed)
        {
            self.assist = AssistPhase::Idle;
        }
        self.docked = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assisting() -> SessionState {
        let mut s = SessionState::new();
        s.start(AssistMode::Manage, true);
        s.apply_check(PermissionView::Missing);
        s.begin_opening();
        s.pane_opened();
        s
    }

    #[test]
    fn only_a_known_missing_grant_opens_the_pane() {
        let mut s = SessionState::new();
        s.start(AssistMode::Manage, true);
        s.apply_check(PermissionView::Unknown);
        assert!(!s.may_open_pane(), "a check that could not tell");
        s.apply_check(PermissionView::Granted);
        assert!(!s.may_open_pane(), "already granted");
        s.apply_check(PermissionView::Missing);
        assert!(s.may_open_pane());
        assert!(!assisting().may_open_pane(), "already assisting");
    }

    #[test]
    fn each_session_gets_a_new_generation_and_a_clean_state() {
        let mut s = assisting();
        s.drag_ended(false);
        s.drag_ended(false);
        let first = s.generation;
        s.start(AssistMode::Welcome, false);
        assert_eq!(s.generation, first + 1);
        assert_eq!(s.assist, AssistPhase::Idle);
        assert_eq!(s.permission, PermissionView::Checking);
        assert!(!s.expand_manual);
        assert_eq!(s.mode, AssistMode::Welcome);
    }

    #[test]
    fn a_welcome_is_not_turned_into_manage() {
        let mut s = SessionState::new();
        s.start(AssistMode::Welcome, true);
        s.request_mode(AssistMode::Manage);
        assert_eq!(s.mode, AssistMode::Welcome);
    }

    #[test]
    fn the_grant_ends_the_assist_once() {
        let mut s = assisting();
        assert!(s.apply_check(PermissionView::Granted));
        assert_eq!(s.assist, AssistPhase::Idle);
        assert!(!s.wants_drag_source());
        assert!(
            !s.apply_check(PermissionView::Granted),
            "a second grant is not news"
        );
    }

    #[test]
    fn a_failed_check_keeps_dragging_and_docking() {
        let mut s = assisting();
        s.docked = true;
        assert!(!s.apply_check(PermissionView::Unknown));
        assert_eq!(s.assist, AssistPhase::Assisting);
        assert!(s.docked);
        assert!(s.wants_drag_source());
    }

    #[test]
    fn a_grant_for_chosen_apps_ends_the_assist_but_can_be_widened() {
        let mut s = assisting();
        assert!(s.apply_check(PermissionView::Limited));
        assert_eq!(s.assist, AssistPhase::Idle);
        assert!(!s.wants_drag_source());
        assert!(s.may_open_pane());
        // Widening it to the whole Mac is no second landing.
        assert!(!s.apply_check(PermissionView::Granted));
    }

    #[test]
    fn changing_the_apps_of_a_limited_grant_shows_a_failure_and_clears_it_on_retry() {
        let mut s = assisting();
        s.apply_check(PermissionView::Limited);
        assert!(s.may_open_pane());
        assert!(s.change_apps_finished(false));
        assert_eq!(s.assist, AssistPhase::PaneFailed);
        assert_eq!(s.permission, PermissionView::Limited, "still limited");
        assert!(s.may_open_pane(), "can be retried");
        assert!(!s.wants_drag_source());
        assert!(s.change_apps_finished(true));
        assert_eq!(s.assist, AssistPhase::Idle);
        assert!(!s.change_apps_finished(true), "nothing new");
    }

    #[test]
    fn widening_a_limited_grant_drops_a_failed_change_of_apps() {
        let mut s = assisting();
        s.apply_check(PermissionView::Limited);
        s.change_apps_finished(false);
        s.apply_check(PermissionView::Limited);
        assert_eq!(s.assist, AssistPhase::PaneFailed, "a repeat check keeps it");
        s.apply_check(PermissionView::Granted);
        assert_eq!(s.assist, AssistPhase::Idle);
    }

    #[test]
    fn a_revoke_after_the_grant_returns_to_allow() {
        let mut s = assisting();
        s.apply_check(PermissionView::Granted);
        s.apply_check(PermissionView::Missing);
        assert_eq!(s.permission, PermissionView::Missing);
        assert_eq!(s.assist, AssistPhase::Idle);
    }

    #[test]
    fn the_icon_still_drags_after_the_watch_times_out_and_check_again_resumes_it() {
        let mut s = assisting();
        s.docked = true;
        s.timed_out();
        assert_eq!(s.assist, AssistPhase::TimedOut);
        assert!(!s.docked);
        assert!(s.wants_drag_source());
        assert!(s.resume_watch());
        assert_eq!(s.assist, AssistPhase::Assisting);
    }

    #[test]
    fn closing_system_settings_is_its_own_state() {
        let mut s = assisting();
        s.docked = true;
        s.pane_closed();
        assert_eq!(s.assist, AssistPhase::PaneClosed);
        assert!(!s.docked);
        assert!(
            !s.wants_drag_source(),
            "nothing to drop onto until it is reopened"
        );
    }

    #[test]
    fn manual_steps_open_once_after_two_rejected_drops_in_a_row() {
        let mut s = assisting();
        assert!(!s.drag_ended(false));
        assert!(!s.drag_ended(true), "an accepted drop resets the count");
        assert!(!s.drag_ended(false));
        assert!(s.drag_ended(false));
        assert!(s.expand_manual);
        assert!(!s.drag_ended(false), "latched once per session");
    }

    #[test]
    fn no_drag_source_without_a_bundle() {
        let mut s = SessionState::new();
        s.start(AssistMode::Manage, false);
        s.apply_check(PermissionView::Missing);
        s.begin_opening();
        s.pane_opened();
        assert!(!s.wants_drag_source());
    }

    #[test]
    fn invalidating_retires_the_generation_and_the_next_start_moves_past_it() {
        let mut s = assisting();
        let live = s.generation;
        s.invalidate();
        assert_ne!(s.generation, live);
        let retired = s.generation;
        s.start(AssistMode::Manage, true);
        assert!(s.generation > retired);
    }

    #[test]
    fn ending_stops_the_assist_but_keeps_the_answer() {
        let mut s = assisting();
        s.end();
        assert_eq!(s.assist, AssistPhase::Idle);
        assert_eq!(s.permission, PermissionView::Missing);
    }
}
