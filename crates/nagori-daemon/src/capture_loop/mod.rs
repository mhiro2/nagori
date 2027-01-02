use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

use nagori_core::{
    AppError, AppSettings, AuditLog, CAPTURE_READ_BUDGET, ClipboardContent, ClipboardSequence,
    ContentKind, EntryFactory, EntryId, EntryRepository, MAX_ENTRY_TEXT_WIRE_BYTES, ReadBudget,
    Result, SecretAction, SecretDropReason, Sensitivity, SensitivityClassifier, SensitivityReason,
    StoredClipboardRepresentation, entry_text_fits_wire, factory::compute_representation_set_hash,
    json_escaped_len,
};
use nagori_ipc::CaptureEventCategory;
use nagori_platform::{
    CapturedSnapshot, ClipboardExclusionKind, ClipboardReader, SecureFocus, WindowBehavior,
};
use time::OffsetDateTime;
use tokio::sync::watch;
use tracing::{info, warn};

use crate::health::CaptureHealth;
use crate::search_cache::{SharedSearchCache, lock_or_recover};

/// Minimum gap between two consecutive warnings of the same error kind.
///
/// The OS-level clipboard read can fail repeatedly (e.g. after a
/// permission revocation) at the polling cadence, which would flood the
/// log if we warned on every tick. One warn per minute is enough to
/// make the failure visible without burying everything else. The
/// suppression is now keyed on the error variant so a sudden second
/// failure mode (e.g. AX permission drop on top of a pasteboard read
/// failure) still surfaces immediately instead of being shadowed by an
/// in-flight platform suppression.
const ERROR_WARN_INTERVAL: Duration = Duration::from_mins(1);

/// Number of consecutive `capture_once` failures after which the
/// polling loop starts pacing itself with an exponential backoff.
///
/// Below this threshold a transient hiccup just retries on the next
/// tick (the loop's normal cadence is short enough that one missed
/// poll is invisible to the user). Above it we treat the failure as
/// persistent — a permission revocation, a wedged `AppKit`, a corrupted
/// DB write — and stretch the inter-tick wait to avoid flooding logs
/// and burning CPU on something that isn't going to recover this
/// second.
const BACKOFF_AFTER_CONSECUTIVE_FAILURES: u32 = 3;

/// Cap for the exponential backoff applied to the capture loop's
/// inter-tick sleep when failures persist.
///
/// 30 seconds keeps the loop responsive once the underlying problem
/// (permission re-grant, transient FFI failure) clears, while still
/// giving long-running outages enough headroom that the daemon isn't
/// hammering the OS clipboard subsystem several times a second.
const MAX_BACKOFF: Duration = Duration::from_secs(30);

/// Discriminator for `note_capture_error` rate-limiting buckets.
///
/// Suppression is per-kind so a sudden second failure mode surfaces
/// immediately even if the existing suppression interval for another
/// kind hasn't elapsed.
///
/// We enumerate every `AppError` variant rather than collapsing the
/// long tail into a generic `Other`: previously a `Storage` error and
/// an `InvalidInput` error fell into the same suppression bucket, so a
/// burst of one would shadow the other for a full `ERROR_WARN_INTERVAL`.
/// Note that this only sub-divides errors *across* `AppError` variants;
/// disambiguating *within* `Platform` (e.g. pasteboard vs. AX) would
/// require structured context on the error itself, which would be a
/// cross-crate refactor of the error type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CaptureErrorKind {
    Storage,
    Search,
    Platform,
    Permission,
    Ai,
    Policy,
    NotFound,
    InvalidInput,
    Unsupported,
    Configuration,
}

impl CaptureErrorKind {
    /// Number of distinct buckets — used to size the per-kind warn
    /// state arrays. Keep in sync with the variants above.
    const COUNT: usize = 10;

    const fn from_error(err: &AppError) -> Self {
        match err {
            AppError::Storage { .. } => Self::Storage,
            AppError::Search { .. } => Self::Search,
            // Auto-paste never runs inside the capture loop, so a `Paste` error
            // here would only be a wiring mistake; bucket it with the other
            // adapter-level failures rather than adding a dead variant.
            AppError::Platform(_) | AppError::Paste { .. } => Self::Platform,
            AppError::Permission(_) => Self::Permission,
            AppError::Ai(_) => Self::Ai,
            AppError::Policy(_) => Self::Policy,
            AppError::NotFound => Self::NotFound,
            AppError::InvalidInput(_) => Self::InvalidInput,
            AppError::Unsupported(_) => Self::Unsupported,
            // A `Conflict` is the settings compare-and-swap rejecting a stale
            // write and `EntriesChanged` a refused combined copy; neither can
            // originate inside the capture loop, so — like `Paste` above —
            // bucket them with the other wiring-mistake errors rather than
            // adding a dead variant.
            AppError::Configuration(_) | AppError::Conflict(_) | AppError::EntriesChanged => {
                Self::Configuration
            }
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Storage => "storage",
            Self::Search => "search",
            Self::Platform => "platform",
            Self::Permission => "permission",
            Self::Ai => "ai",
            Self::Policy => "policy",
            Self::NotFound => "not_found",
            Self::InvalidInput => "invalid_input",
            Self::Unsupported => "unsupported",
            Self::Configuration => "configuration",
        }
    }

    /// Map an internal error bucket onto the public `CaptureHealth`
    /// category. `Configuration` lands as `SettingsLoad` because the only
    /// in-loop site that returns `AppError::Configuration` is
    /// `SensitivityClassifier::try_new` (uncompilable `regex_denylist`),
    /// which means classification is silently failing on every clip.
    /// `Storage` is broken out so the doctor hint points at disk / DB
    /// rather than clipboard permissions. Everything else collapses to
    /// `Adapter`: from the user's perspective the loop has lost
    /// visibility into the clipboard regardless of which sub-component
    /// broke.
    const fn capture_event_category(self) -> CaptureEventCategory {
        match self {
            Self::Configuration => CaptureEventCategory::SettingsLoad,
            Self::Storage => CaptureEventCategory::Storage,
            _ => CaptureEventCategory::Adapter,
        }
    }
}

/// Number of consecutive `frontmost_focused_is_secure` failures after
/// which we flip from fail-open (`unwrap_or(false)`) to fail-closed
/// (treat focus as secure and skip capture).
///
/// One transient AX error is normal — accessibility queries can fail
/// during app switches, sleep/wake transitions, or briefly after a
/// permission grant. A sustained run of failures, however, means we've
/// genuinely lost visibility into whether the user is typing into a
/// password field, and the safer default is to refuse to capture rather
/// than silently letting password keystrokes through. 3 picks up "AX
/// subsystem stuck" without triggering on a single hiccup. A missing
/// Accessibility grant is not a failure: the macOS adapter then answers from
/// the system's secure keyboard input state instead.
const SECURE_FOCUS_FAIL_CLOSED_THRESHOLD: u32 = 3;

/// Bundle identifiers of system password / authentication UIs.
///
/// These windows host secure text fields whose state isn't always
/// reachable through the public AX API (the OS deliberately scrubs them
/// to defeat keyloggers). Treating them as secure regardless of what
/// `frontmost_focused_is_secure` returns means we don't have to trust
/// AX visibility for the cases that matter most.
const SECURE_FOCUS_BUNDLE_OVERRIDES: &[&str] = &[
    "com.apple.SecurityAgent",
    "com.apple.LocalAuthentication.UIService",
    "com.apple.loginwindow",
];

/// Inter-tick wall-clock gap that we treat as "the host paused" (sleep,
/// suspend, lid close, container freeze).
///
/// **Capability: macOS-specific defence; harmless on Windows/Linux.** On
/// macOS the pasteboard `changeCount` can lap silently across a sleep
/// cycle, so a post-wake clip whose sequence happens to collide with the
/// pre-sleep value would be skipped as a duplicate — the resync forces a
/// content-hash recheck above the threshold to defeat that lap. Windows'
/// `GetClipboardSequenceNumber` is a 32-bit monotonic counter that does
/// not lap across sleep, and Linux's content-hash sequence is the SHA-256
/// of the body itself (impossible to "lap" without an actual content
/// collision), so the resync logic is structurally a no-op on those
/// platforms: the next tick's sequence either matches `last_sequence`
/// (genuine duplicate) or differs (genuine new content). Forcing one
/// extra body read on those platforms after a 30 s gap costs nothing in
/// the steady state.
///
/// We deliberately use `SystemTime` (wall clock) rather than `Instant`:
/// Rust's `Instant` on Darwin is `CLOCK_UPTIME_RAW` and does **not**
/// advance while the system is asleep, so a monotonic-clock heuristic
/// would never see a sleep gap on the very platform we care about.
/// `SystemTime` jitters under NTP and is theoretically vulnerable to
/// manual clock changes, but the false-positive cost is just one extra
/// body read and content-hash comparison. The 30-second threshold sits
/// well above any normal scheduling jitter at the default 500 ms cadence
/// (60x headroom) yet small enough to catch even short naps.
pub(crate) const RESYNC_GAP_THRESHOLD: Duration = Duration::from_secs(30);

/// Cheap, non-cryptographic entropy source for the backoff jitter in
/// [`CaptureFailurePolicy::jittered_backoff`]. The wall clock is already imported
/// for the gap-detection path; jitter only needs enough variation that
/// two co-tenant daemons crashing at the same shared event (sleep wake,
/// network re-attach) don't retry on identical ticks. We deliberately
/// avoid pulling in `getrandom`/`rand` for this — the threat model is
/// "synchronised retry storm", not adversarial prediction.
fn jitter_entropy() -> u64 {
    SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX))
}

/// Empty reads of one sequence that are re-read on the very next tick before
/// the re-reads start to space out (see [`EmptyRead`]).
const EMPTY_REREAD_EAGER: u32 = 4;
/// The most ticks skipped between two re-reads of a sequence that keeps
/// reading empty.
const EMPTY_REREAD_MAX_SKIP: u32 = 16;

/// A sequence whose body read empty, or was not read at all because the
/// clipboard kept changing under the read ([`CapturedSnapshot::Torn`]).
///
/// An empty read can be a copy caught between its owner clearing the
/// clipboard and writing to it — on macOS the clear and the write are a
/// *single* changeCount bump, so the content lands at the sequence already
/// anchored and the cheap dedup would skip it — or a clipboard that really is
/// empty. The body is read again at that same sequence: on the next few
/// ticks, then at doubling intervals up to [`EMPTY_REREAD_MAX_SKIP`] ticks
/// apart, so late content is still caught while a clipboard that stays empty
/// is not re-read on every poll.
///
/// Kept apart from `force_content_check` on purpose. That flag distrusts the
/// sequence altogether (a sleep/wake resync, an accessibility outage) and so
/// bypasses the self-write check too; a re-read of an empty sequence trusts
/// it, so a *new* sequence — the app's own copy-back included — goes through
/// the usual checks, and the content-hash cross-check of a resync does not
/// apply to the late content.
#[derive(Clone, Debug)]
struct EmptyRead {
    sequence: ClipboardSequence,
    /// The source the first empty read of this sequence was attributed to.
    /// The content that lands later is attributed to it too, not to whatever
    /// is frontmost by the re-read: the copy started in the app that cleared
    /// the clipboard, and the source denylist must see that app.
    source: Option<nagori_core::SourceApp>,
    /// The sequence appeared while an older clip was being read, after
    /// `source` was sampled. The copy can then come from that app or from the
    /// one in front at the re-read, so a denylisted one of the two wins.
    torn: bool,
    /// Empty reads of this sequence so far.
    reads: u32,
    /// Ticks still to skip before the next re-read.
    skip: u32,
}

impl EmptyRead {
    /// The state after `sequence` read empty with `source` as its source,
    /// counting on from `previous` (and keeping its source) when it was the
    /// same sequence.
    fn after(
        previous: Option<Self>,
        sequence: ClipboardSequence,
        source: Option<nagori_core::SourceApp>,
    ) -> Self {
        let previous = previous.filter(|previous| previous.sequence == sequence);
        let source = previous
            .as_ref()
            .filter(|previous| !previous.torn)
            .map_or(source, |previous| previous.source.clone());
        let torn = previous.as_ref().is_some_and(|previous| previous.torn);
        let reads = previous
            .map_or(0, |previous| previous.reads)
            .saturating_add(1);
        let skip = if reads <= EMPTY_REREAD_EAGER {
            0
        } else {
            1_u32
                .checked_shl(reads - EMPTY_REREAD_EAGER)
                .map_or(EMPTY_REREAD_MAX_SKIP, |skip| {
                    skip.min(EMPTY_REREAD_MAX_SKIP)
                })
        };
        Self {
            sequence,
            source,
            torn,
            reads,
            skip,
        }
    }

    /// The state after a read that tore at `sequence`.
    fn after_tear(
        previous: Option<Self>,
        sequence: ClipboardSequence,
        source: Option<nagori_core::SourceApp>,
    ) -> Self {
        Self {
            torn: true,
            ..Self::after(previous, sequence, source)
        }
    }
}

/// Dedup / baseline state the capture loop uses to decide whether a tick's
/// snapshot is new content.
///
/// The fields move together: once a snapshot read succeeds the loop refreshes
/// them *optimistically*, and a transient failure between that refresh and
/// the durable insert must restore **all** of them to their pre-clip values —
/// see [`DedupState::begin_clip`] / [`DedupState::rollback`]. Restoring only
/// `last_sequence` is not enough: after an empty read the real content lands
/// at the *same* changeCount, so the retry relies on `empty_read` still
/// naming that sequence (and on `force_content_check` when a resync armed it)
/// to get past the cheap dedup.
struct DedupState {
    /// Sequence of the last snapshot we acted on. `None` until the first
    /// observation (or after [`CaptureLoop::reset_sequence_baseline`]).
    last_sequence: Option<ClipboardSequence>,
    /// Representation-set hash of the most recent snapshot we observed
    /// (captured or otherwise). Used to confirm a post-resync sequence
    /// collision is a genuine duplicate before re-inserting the same
    /// content. Mirrors the storage dedupe key (`representation_set_hash`
    /// in `entries`), with a fallback to the primary content hash for
    /// snapshot-less entries — so a wake-gap that lands two snapshots
    /// with the same primary text but different HTML/RTF alternatives
    /// is not silently squelched here before storage gets to record
    /// them as distinct rows.
    last_content_hash: Option<String>,
    /// One-shot flag that survives across one tick boundary. When set, the
    /// next `capture_once` invocation bypasses the cheap sequence-based
    /// dedup short-circuit and instead reads the body so the content hash
    /// can be compared against `last_content_hash`. We set this on a
    /// detected wake gap to defend against a potentially lapped pasteboard
    /// `changeCount`.
    force_content_check: bool,
    /// Sequence of the last clip skipped because a secure field positively
    /// had focus. Its body was never read, so `last_content_hash` cannot
    /// recognise it: without this marker a later wake-gap resync (which
    /// distrusts the sequence and re-reads the body) would capture the
    /// still-unchanged password once focus had left the field. Every path
    /// that anchors a different clip retires it, and a rolled-back clip
    /// restores it, so a stale marker can never claim a later clip whose
    /// lapped sequence happens to collide with it.
    secure_skipped_sequence: Option<ClipboardSequence>,
    /// The anchored sequence whose body read empty, re-read until content
    /// lands or another sequence is decided. See [`EmptyRead`].
    empty_read: Option<EmptyRead>,
    /// `true` until the loop has observed and acted on its first sequence.
    /// The first observed sequence only seeds the dedup baseline
    /// (`last_sequence` plus a content hash): whatever was already on the
    /// pasteboard at startup, copied while Nagori was not running, never
    /// reaches storage. The OS clipboard itself is left untouched.
    pristine: bool,
    /// Set whenever capture is paused (`capture_enabled == false`) and
    /// consumed by the first enabled tick. That tick re-anchors the dedup
    /// baseline to whatever is on the clipboard at resume — the same
    /// non-capturing seed the pristine phase uses — instead of capturing it.
    /// Without this, `last_sequence` stays frozen at its pre-pause value
    /// (paused ticks never read the pasteboard), so the first tick after
    /// resume would see a changed sequence and record a clip the user copied
    /// precisely *because* capture was paused (a password, say).
    reseed_on_resume: bool,
}

/// Count of settings publishes that left capture paused, shared between the
/// runtime (which bumps it) and the capture loop (which compares it every
/// tick).
///
/// The loop learns about settings through a `watch` channel, which keeps only
/// the latest value: a pause and resume published while the loop is busy in
/// one tick coalesce into a single "still enabled" observation, and the loop
/// would never know the clipboard changed hands during a pause. The counter
/// is bumped *before* the paused settings are sent, so any tick that runs
/// after a pause was published sees it advance even when the paused value
/// itself was never observed.
#[derive(Clone, Debug, Default)]
pub struct CapturePauseEpoch(Arc<AtomicU64>);

impl CapturePauseEpoch {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Record that a settings snapshot with capture paused is about to be
    /// published.
    pub fn note_pause(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }

    pub(crate) fn current(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// Pre-clip snapshot of [`DedupState`], returned by
/// [`DedupState::begin_clip`] so a failure after the optimistic refresh can
/// undo it.
struct DedupRollback {
    sequence: Option<ClipboardSequence>,
    content_hash: Option<String>,
    force_content_check: bool,
    secure_skipped_sequence: Option<ClipboardSequence>,
    empty_read: Option<EmptyRead>,
}

impl DedupState {
    const fn new() -> Self {
        Self {
            last_sequence: None,
            last_content_hash: None,
            force_content_check: false,
            secure_skipped_sequence: None,
            empty_read: None,
            pristine: true,
            reseed_on_resume: false,
        }
    }

    /// Optimistically anchor the accepted snapshot's sequence, consume the
    /// one-shot content-check flag, and leave the pristine phase.
    ///
    /// Returns the pre-clip state. The clip is only truly finalised once it
    /// is persisted or intentionally dropped by policy; a transient failure
    /// after this point (denylist regex that won't compile, or a durable
    /// insert that hits DB busy / disk full) must hand the snapshot back to
    /// [`Self::rollback`] so the next tick re-reads and retries the same
    /// clip instead of dedup-skipping it and losing it forever.
    ///
    /// `force_flag_at_tick_start` is the `force_content_check` value read at
    /// the top of the tick (it already folds in any wake-gap arming) — that,
    /// not the just-cleared field, is what a rollback must restore.
    fn begin_clip(
        &mut self,
        sequence: ClipboardSequence,
        force_flag_at_tick_start: bool,
    ) -> DedupRollback {
        self.force_content_check = false;
        self.pristine = false;
        DedupRollback {
            sequence: self.last_sequence.replace(sequence),
            content_hash: self.last_content_hash.clone(),
            force_content_check: force_flag_at_tick_start,
            secure_skipped_sequence: self.secure_skipped_sequence.take(),
            empty_read: self.empty_read.take(),
        }
    }

    /// Restore the pre-clip dedup state captured by [`Self::begin_clip`].
    ///
    /// `pristine` is deliberately *not* restored: the loop has acted on an
    /// observation by the time a clip can fail, and re-entering the pristine
    /// phase would re-run the skip-pre-launch-clipboard logic against a clip
    /// the user copied after launch.
    fn rollback(&mut self, saved: DedupRollback) {
        self.last_sequence = saved.sequence;
        self.last_content_hash = saved.content_hash;
        self.force_content_check = saved.force_content_check;
        self.secure_skipped_sequence = saved.secure_skipped_sequence;
        self.empty_read = saved.empty_read;
    }

    /// Anchor `sequence` as a decided clip without capturing it, retiring a
    /// secure-skip marker that belonged to an earlier clip.
    fn anchor_decided(&mut self, sequence: ClipboardSequence) {
        if self.secure_skipped_sequence.as_ref() != Some(&sequence) {
            self.secure_skipped_sequence = None;
        }
        self.empty_read = None;
        self.last_sequence = Some(sequence);
    }

    /// Whether the anchored `sequence`, which read empty before, is due for
    /// another body read on this tick. Counts down the ticks to skip.
    fn empty_reread_due(&mut self, sequence: &ClipboardSequence) -> bool {
        let Some(empty) = self
            .empty_read
            .as_mut()
            .filter(|empty| &empty.sequence == sequence)
        else {
            return false;
        };
        if empty.skip > 0 {
            empty.skip -= 1;
            return false;
        }
        true
    }

    /// Whether `sequence` is the clip a positive secure-field skip anchored
    /// and nothing has been anchored since.
    fn is_secure_skipped(&self, sequence: &ClipboardSequence) -> bool {
        self.secure_skipped_sequence.as_ref() == Some(sequence)
            && self.last_sequence.as_ref() == Some(sequence)
    }
}

/// Failure reporting and pacing for the polling loop: per-kind rate-limited
/// warns, the consecutive-failure counter, and the exponential backoff (with
/// jitter) that counter drives.
///
/// Earlier the loop kept a single `last_platform_warn_at` and any
/// non-platform error logged unconditionally; the consequence was that two
/// distinct platform failures within the suppression window collapsed to one
/// log line and AX-permission losses on top of pasteboard outages were
/// effectively invisible. Suppression is therefore per
/// [`CaptureErrorKind`] bucket.
struct CaptureFailurePolicy {
    /// Per-kind timestamp of the last emitted warn, for rate limiting.
    last_warn_at: [Option<Instant>; CaptureErrorKind::COUNT],
    /// Counter of suppressed warnings since the last emitted log line,
    /// reset on every emit. Surfaced as a tracing field so suppressed
    /// runs are still observable (the original cadence dropped them
    /// silently).
    suppressed_warns: [u32; CaptureErrorKind::COUNT],
    /// Number of consecutive `capture_once` failures (any kind) that
    /// we've observed. Drives the exponential backoff in
    /// `run_polling[_with_settings]` and resets to zero on the next
    /// successful tick.
    consecutive_failures: u32,
}

impl CaptureFailurePolicy {
    const fn new() -> Self {
        Self {
            last_warn_at: [None; CaptureErrorKind::COUNT],
            suppressed_warns: [0; CaptureErrorKind::COUNT],
            consecutive_failures: 0,
        }
    }

    /// Record a failed tick: bump the failure counter, emit (or suppress)
    /// the rate-limited warn for the error's kind, and reflect the error in
    /// the shared health snapshot when one is wired.
    fn note_error(&mut self, err: &AppError, health: Option<&CaptureHealth>) {
        // Track persistent failure for the polling-loop backoff. Any
        // tick that reaches `note_error` has, by definition, failed; the
        // counter is reset only on a successful `capture_once`.
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);

        let kind = CaptureErrorKind::from_error(err);
        let slot = kind as usize;
        let now = Instant::now();
        let should_warn = self.last_warn_at[slot]
            .is_none_or(|prev| now.duration_since(prev) >= ERROR_WARN_INTERVAL);
        if should_warn {
            let suppressed = std::mem::take(&mut self.suppressed_warns[slot]);
            warn!(
                error = %err,
                kind = kind.label(),
                consecutive_failures = self.consecutive_failures,
                suppressed_since_last_warn = suppressed,
                "capture_failed",
            );
            self.last_warn_at[slot] = Some(now);
        } else {
            self.suppressed_warns[slot] = self.suppressed_warns[slot].saturating_add(1);
        }
        if let Some(health) = health {
            health.record_error(
                kind.capture_event_category(),
                err.to_string(),
                OffsetDateTime::now_utc(),
            );
        }
    }

    /// Record a tick that did not fail: reset the backoff counter and reflect
    /// what the tick was in the shared health snapshot when one is wired.
    fn note_completed(&mut self, kind: TickKind, health: Option<&CaptureHealth>) {
        self.consecutive_failures = 0;
        if let Some(health) = health {
            let now = OffsetDateTime::now_utc();
            match kind {
                TickKind::Watched => health.record_success(now),
                TickKind::Paused => health.record_paused(now),
                TickKind::Held => health.record_held(now),
            }
        }
    }

    /// The inter-tick sleep for the polling loop given the current failure
    /// streak: the jittered backoff below.
    fn next_sleep(&self, base: Duration) -> Duration {
        Self::jittered_backoff(base, self.consecutive_failures)
    }

    /// Compute the inter-tick sleep applied after a failed
    /// `capture_once`. Below `BACKOFF_AFTER_CONSECUTIVE_FAILURES` we
    /// keep the user-configured cadence; above it we apply an
    /// exponential backoff capped at `MAX_BACKOFF`. Deterministic so
    /// the ladder is easy to test; the polling loop adds jitter on top
    /// via [`Self::jittered_backoff`] before the actual sleep.
    fn backoff_for_failures(base: Duration, consecutive_failures: u32) -> Duration {
        if consecutive_failures < BACKOFF_AFTER_CONSECUTIVE_FAILURES {
            return base;
        }
        // `consecutive_failures` is at least the threshold here; the
        // first overshoot doubles the base sleep, the next quadruples
        // it, and so on, until the cap is reached.
        let overshoot = consecutive_failures - BACKOFF_AFTER_CONSECUTIVE_FAILURES + 1;
        let shift = overshoot.min(20); // 2^20 * base ≫ MAX_BACKOFF; clamp before the multiply.
        let multiplier = 1u64 << shift;
        let scaled = base.saturating_mul(u32::try_from(multiplier).unwrap_or(u32::MAX));
        scaled.min(MAX_BACKOFF)
    }

    /// Polling-loop wrapper around [`Self::backoff_for_failures`] that
    /// adds `±10%` jitter once the loop is actually backing off. Without
    /// it, every co-tenant daemon that crashes during a shared event
    /// (sleep wake, network re-attach, OS service restart) would retry
    /// in lockstep at exactly the next doubled interval. Jitter is only
    /// applied above [`BACKOFF_AFTER_CONSECUTIVE_FAILURES`] because the
    /// pre-backoff cadence is the user's configured capture interval —
    /// scrambling that would visibly slow first-tick capture. The
    /// post-jitter sleep is re-capped at [`MAX_BACKOFF`] so the ceiling
    /// stays a true hard limit (a saturated `+10%` swing would otherwise
    /// push a 30 s cap to 33 s).
    fn jittered_backoff(base: Duration, consecutive_failures: u32) -> Duration {
        Self::jittered_backoff_with_entropy(base, consecutive_failures, jitter_entropy())
    }

    /// [`Self::jittered_backoff`] with the entropy passed in, so tests can
    /// drive the saturated `+10%` swing through the same cap the loop uses.
    fn jittered_backoff_with_entropy(
        base: Duration,
        consecutive_failures: u32,
        entropy: u64,
    ) -> Duration {
        let scaled = Self::backoff_for_failures(base, consecutive_failures);
        if consecutive_failures < BACKOFF_AFTER_CONSECUTIVE_FAILURES {
            return scaled;
        }
        Self::apply_jitter(scaled, entropy).min(MAX_BACKOFF)
    }

    /// Pure jitter math, split out so tests can pin `entropy` and assert
    /// the result stays within `±10%` of the input.
    fn apply_jitter(d: Duration, entropy: u64) -> Duration {
        let nanos = u64::try_from(d.as_nanos()).unwrap_or(u64::MAX);
        let range = nanos / 10; // ±10%
        if range == 0 {
            return d;
        }
        // Map `entropy % span` (with span = 2*range + 1) into the symmetric
        // window `[-range, +range]` by translating up before subtracting,
        // avoiding any signed-integer intermediate.
        let span = range.saturating_mul(2).saturating_add(1);
        let offset_abs = entropy % span;
        let jittered = nanos.saturating_add(offset_abs).saturating_sub(range);
        Duration::from_nanos(jittered)
    }
}

/// What a tick that returned without an error did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TickKind {
    /// Looked at the clipboard and decided whatever was new on it, a refusal
    /// included.
    Watched,
    /// Left the clipboard alone because capture is switched off.
    Paused,
    /// Left a copy waiting — see [`SecureOutcome::VisibilityLost`].
    Held,
}

/// Outcome of [`CaptureLoop::admit_entry`]'s policy / admission stage.
enum Admission {
    /// Entry passed every gate, was classified, and is ready for the
    /// durable insert. Boxed because `ClipboardEntry` carries the full
    /// payload and the enum would otherwise be its size on every return.
    Ready(Box<nagori_core::ClipboardEntry>),
    /// The loop intentionally dropped the clip (kind filter, size budget,
    /// policy block, secret drop, empty payload). The dedup state stays
    /// anchored — the clip is decided, not retried.
    Dropped,
}

/// Outcome of [`CaptureLoop::resolve_secure_focus`].
///
/// The two skip variants differ in *why* we skip, which decides whether the
/// skipped clip can be recovered once visibility returns:
///
/// * `Secure` — we positively know the focus is a secure field (AX reported
///   `AXSecureTextField`, or it had no answer and secure keyboard input is on)
///   or the frontmost is a system password UI on the
///   bundle-override list. The clip is deliberately kept out of history even
///   after focus leaves the field, so the caller anchors `last_sequence` and
///   never reconsiders it. This is the password-protection contract.
/// * `VisibilityLost` — we *cannot tell* whether the focus is secure because
///   AX has been erroring past the fail-closed threshold. Skipping is the safe
///   default while blind, but a foreign clip the user copied during the outage
///   is otherwise stranded — still on the OS clipboard, never in history. So
///   the caller arms `force_content_check` (and does *not* anchor
///   `last_sequence`) instead, mirroring the wake-gap resync: the first sighted
///   tick re-reads the body and content-hash-checks it, recovering a genuinely
///   new clip while still suppressing a duplicate of the last captured one.
enum SecureOutcome {
    Open,
    Secure,
    VisibilityLost,
}

/// The clip skipped on the most recent fail-closed
/// ([`SecureOutcome::VisibilityLost`]) tick, kept so the recovery tick can
/// attribute it to the app that was frontmost when it was *copied* rather than
/// whatever is frontmost once AX answers again.
///
/// Without this, a clip copied from a password-manager (denylisted) source
/// during an AX outage would be recovered and classified against the
/// recovery-tick frontmost — silently bypassing the source denylist. The
/// source is sampled via `frontmost_app` (`NSWorkspace`), which does not depend
/// on Accessibility, so it stays reliable even while the secure-field AX probe
/// is the thing erroring. Keyed by sequence so it is only applied to a clip at
/// the same sequence; it is read non-consumingly (the recovery body read may
/// abort to a retry and re-read at the same sequence) and dropped on the next
/// non-forced tick, once the clip it described is decided or superseded.
struct SecureRecovery {
    sequence: ClipboardSequence,
    source: Option<nagori_core::SourceApp>,
}

/// Why a capture was silently dropped by a built-in privacy rule.
///
/// Deliberately covers ONLY drops the user did not explicitly configure
/// per-rule — built-in Secret classification, and a copy from a
/// password-manager browser extension (which the user sees come from their
/// browser, so its absence would otherwise look like a lost copy):
/// `entry_blocked` stems from the user's own
/// denylist/regex/opt-in settings and are not notified.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureSkipKind {
    /// `StoreRedacted` reduced the body to `[REDACTED]` markers only; the
    /// entry was dropped instead of persisting a zero-information row.
    SecretRedactedDropped,
    /// `SecretHandling::Block` refused the Secret entry.
    SecretBlocked,
    /// The clip was copied by a password-manager browser extension and
    /// skipped before its body was read.
    PasswordManagerExtension,
}

impl CaptureSkipKind {
    /// Stable `snake_case` wire token for this skip kind. Mirrors the audit
    /// `event_kind` recorded for the same drop, so a UI shell and the audit
    /// log agree on the identifier.
    #[must_use]
    pub const fn token(&self) -> &'static str {
        match self {
            Self::SecretRedactedDropped => "secret_redacted_dropped",
            Self::SecretBlocked => "secret_blocked",
            Self::PasswordManagerExtension => "password_manager_extension",
        }
    }
}

/// Payload handed to the capture-skip notifier so a UI shell can tell the
/// user their copy was NOT stored (and why) without exposing the content.
#[derive(Debug, Clone)]
pub struct CaptureSkipNotice {
    pub kind: CaptureSkipKind,
    /// `SensitivityReason::token()` values that led to the Secret verdict.
    pub reasons: Vec<&'static str>,
}

/// Map classification reasons to their stable `snake_case` wire tokens.
///
/// These tokens — not the `Debug` formatting — are the contract shared by
/// audit-event messages and the capture-skip notice payload.
fn reason_tokens(reasons: &[SensitivityReason]) -> Vec<&'static str> {
    reasons.iter().map(SensitivityReason::token).collect()
}

pub struct CaptureLoop<R, E, A> {
    reader: R,
    entries: E,
    audit: A,
    /// `Arc` so the per-tick snapshot in `capture_once_at` is a refcount bump
    /// rather than a deep clone of the whole `AppSettings` (denylist `Vec`s
    /// included) on every poll.
    settings: Arc<AppSettings>,
    /// Classifier rebuilt only when settings change, not on every admitted
    /// clip — building it recompiles every `regex_denylist` pattern, so doing
    /// it per capture made a steady copy stream pay that cost repeatedly. `Err`
    /// preserves the fail-closed contract: while a denylist pattern won't
    /// compile, no clip can be admitted (the caller rolls back and retries),
    /// because silently dropping the broken rule would let secret matches the
    /// user asked us to redact slip into history.
    classifier: std::result::Result<SensitivityClassifier, String>,
    /// Per-kind byte budgets each clip is read and trimmed against: the fixed
    /// entry ceilings ([`CAPTURE_READ_BUDGET`]). A field so tests can exercise
    /// the oversized paths without megabyte fixtures.
    read_budget: ReadBudget,
    /// Dedup / baseline state. Grouped so the optimistic refresh and its
    /// failure rollback stay a single operation instead of three hand-kept
    /// fields — see [`DedupState`].
    dedup: DedupState,
    window: Option<Arc<dyn WindowBehavior>>,
    /// Failure reporting + backoff pacing for the polling loop — see
    /// [`CaptureFailurePolicy`].
    failures: CaptureFailurePolicy,
    /// What the tick in progress, or else the last one, turned out to be.
    tick_kind: TickKind,
    /// Number of consecutive `frontmost_focused_is_secure` errors. Once
    /// this crosses `SECURE_FOCUS_FAIL_CLOSED_THRESHOLD` the loop flips
    /// to fail-closed (assume the focus is secure) so a sustained AX
    /// outage can't silently let password keystrokes through. Reset on
    /// the next successful AX query.
    consecutive_secure_ax_failures: u32,
    /// Clip skipped on the most recent fail-closed tick, awaiting recovery once
    /// AX answers again — see [`SecureRecovery`]. `None` outside an AX outage.
    secure_recovery: Option<SecureRecovery>,
    search_cache: Option<SharedSearchCache>,
    /// Wall-clock anchor for the previous `capture_once` invocation. Used to
    /// spot host-paused gaps (sleep / suspend) and resync the dedup baseline.
    /// `SystemTime` rather than `Instant` because Darwin's `Instant` is
    /// `CLOCK_UPTIME_RAW` and freezes during sleep — see the
    /// `RESYNC_GAP_THRESHOLD` doc comment for details.
    last_tick_at: Option<SystemTime>,
    /// When `false`, sustained AX errors no longer flip the loop to
    /// fail-closed: the loop keeps treating an AX-errored tick as
    /// "unknown → not secure" indefinitely. Production runs leave this
    /// `true` (the default) so that a wedged AX subsystem can't silently let
    /// password keystrokes through history. Test harnesses on hosts where AX
    /// may not answer (notably `scripts/e2e-macos.sh` running against a
    /// freshly built binary) flip it off so the rest of the capture
    /// pipeline can be exercised end-to-end. The bundle-id override list
    /// still fires regardless: those system password UIs are positively
    /// identified, not assumed.
    secure_focus_fail_closed_enabled: bool,
    /// Optional shared snapshot for steady-state capture health. When
    /// wired (production via `with_capture_health`), every `capture_once`
    /// outcome — success, intentional drop, error — is reflected here so
    /// `nagori doctor` and the desktop tray can flag a silently filtering
    /// loop. `None` in unit tests keeps the loop independent of the
    /// daemon's shared-state plumbing.
    capture_health: Option<CaptureHealth>,
    /// Optional hook invoked after a new entry has been durably inserted.
    /// Desktop uses this to wake the palette without coupling the daemon
    /// crate to Tauri; CLI/server callers leave it unset.
    capture_notifier: Option<Arc<dyn Fn(EntryId) + Send + Sync>>,
    /// Optional hook invoked when a capture is silently dropped by the
    /// built-in secret policy (redacted-away or `SecretHandling::Block`).
    /// Desktop uses this to surface a "not stored" toast without coupling
    /// the daemon crate to Tauri; CLI/server callers leave it unset.
    capture_skip_notifier: Option<Arc<dyn Fn(CaptureSkipNotice) + Send + Sync>>,
    /// Shared pause counter and the last value this loop acted on. `None` in
    /// unit tests that drive pauses through `update_settings` directly. The
    /// seen value starts at zero rather than the counter's current value, so a
    /// loop built (or restarted by its supervisor) after any pause in this
    /// runtime's lifetime re-anchors on its first enabled tick instead of
    /// capturing whatever is on the clipboard.
    pause_epoch: Option<(CapturePauseEpoch, u64)>,
}

impl<R, E, A> CaptureLoop<R, E, A>
where
    R: ClipboardReader,
    E: EntryRepository,
    A: AuditLog,
{
    pub fn new(reader: R, entries: E, audit: A, settings: AppSettings) -> Self {
        let classifier = build_classifier(&settings);
        reader.set_excluded_browser_extensions(&settings.excluded_browser_extensions());
        let mut dedup = DedupState::new();
        // A loop that starts paused has never seen the clipboard, so the first
        // enabled tick must re-anchor even if no paused tick ran in between.
        dedup.reseed_on_resume = !settings.capture_enabled;
        Self {
            reader,
            entries,
            audit,
            settings: Arc::new(settings),
            classifier,
            read_budget: CAPTURE_READ_BUDGET,
            dedup,
            window: None,
            failures: CaptureFailurePolicy::new(),
            tick_kind: TickKind::Watched,
            consecutive_secure_ax_failures: 0,
            secure_recovery: None,
            search_cache: None,
            last_tick_at: None,
            secure_focus_fail_closed_enabled: true,
            capture_health: None,
            capture_notifier: None,
            capture_skip_notifier: None,
            pause_epoch: None,
        }
    }

    /// Disable the AX-error fail-closed escalation. See the field doc on
    /// `secure_focus_fail_closed_enabled` for the production vs. test
    /// trade-off; the bundle-id override list still applies.
    #[must_use]
    pub const fn without_secure_focus_fail_closed(mut self) -> Self {
        self.secure_focus_fail_closed_enabled = false;
        self
    }

    /// Reset the dedup baseline so the next observed sequence is treated as
    /// fresh content. Useful after macOS sleep/wake when the pasteboard
    /// counter can lap silently and we'd otherwise skip a real change as a
    /// duplicate.
    pub fn reset_sequence_baseline(&mut self) {
        self.dedup.last_sequence = None;
    }

    fn note_capture_error(&mut self, err: &AppError) {
        self.failures.note_error(err, self.capture_health.as_ref());
    }

    fn note_capture_completed(&mut self) {
        self.failures
            .note_completed(self.tick_kind, self.capture_health.as_ref());
    }

    /// Run one tick and account for its outcome.
    async fn poll(&mut self) {
        self.tick_kind = TickKind::Watched;
        match self.capture_once().await {
            Ok(_) => self.note_capture_completed(),
            Err(err) => self.note_capture_error(&err),
        }
    }

    /// How long to sleep before the next tick, announced to the health
    /// snapshot so a long but planned wait does not read as a stall.
    fn plan_sleep(&self, interval: Duration) -> Duration {
        let sleep_for = self.failures.next_sleep(interval);
        if let Some(health) = &self.capture_health {
            health.expect_tick_after(sleep_for);
        }
        sleep_for
    }

    /// Record an intentional in-loop drop (oversized payload, policy /
    /// secret refusal). Does not bump the failure counter — the loop did
    /// its job — but updates the shared `CaptureHealth` snapshot so the
    /// UI can distinguish "we lost visibility" from "we're rejecting on
    /// purpose".
    fn note_capture_drop(&self, category: CaptureEventCategory) {
        if let Some(health) = &self.capture_health {
            health.record_drop(category, OffsetDateTime::now_utc());
        }
    }

    /// Audit and notify a built-in secret-policy drop, then account it as a
    /// policy drop in the capture-health snapshot. Shared by the redacted-away
    /// (`FullyRedacted`) and refused (`BlockedBySetting`) cases so the audit
    /// `event_kind`, the tracing event, the skip-notice kind, and the token
    /// list stay in lockstep.
    async fn record_secret_drop(
        &self,
        entry_id: EntryId,
        reason: SecretDropReason,
        reasons: &[SensitivityReason],
    ) {
        let tokens = reason_tokens(reasons);
        let skip_kind = match reason {
            SecretDropReason::BlockedBySetting => CaptureSkipKind::SecretBlocked,
            SecretDropReason::FullyRedacted => CaptureSkipKind::SecretRedactedDropped,
        };
        let audit_kind = skip_kind.token();
        info!(?reasons, "{audit_kind}");
        let _ = self
            .audit
            .record(audit_kind, Some(entry_id), Some(&tokens.join(",")))
            .await;
        self.note_capture_drop(CaptureEventCategory::Policy);
        self.note_capture_skip(CaptureSkipNotice {
            kind: skip_kind,
            reasons: tokens,
        });
    }

    /// Fan out a capture-skip notice to the optional UI hook. Like the
    /// post-insert `capture_notifier`, a panic in the desktop-side hook is
    /// contained here — the drop is already decided and notification is
    /// auxiliary.
    fn note_capture_skip(&self, notice: CaptureSkipNotice) {
        if let Some(notifier) = &self.capture_skip_notifier {
            let notifier = Arc::clone(notifier);
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || notifier(notice)))
                .is_err()
            {
                tracing::warn!("capture_skip_notifier_panicked");
            }
        }
    }

    #[must_use]
    pub fn with_window(mut self, window: Arc<dyn WindowBehavior>) -> Self {
        self.window = Some(window);
        self
    }

    /// Wire a [`SharedSearchCache`] so successful captures invalidate stale
    /// hits in front of `SearchService`. Without this, the runtime cache
    /// would keep serving pre-capture results until another mutation
    /// (delete / pin / clear) eventually flushed it.
    #[must_use]
    pub fn with_search_cache(mut self, cache: SharedSearchCache) -> Self {
        self.search_cache = Some(cache);
        self
    }

    /// Wire a shared [`CaptureHealth`] handle so every `capture_once`
    /// outcome is reflected in the daemon's per-tick health snapshot.
    /// Production callers (`serve/lifecycle.rs` for the daemon, `state/startup.rs` for the
    /// desktop) wire this from `runtime.capture_health()` so the
    /// `nagori doctor` capture row and the desktop tray see one source
    /// of truth; tests omit it and exercise the capture path in
    /// isolation.
    #[must_use]
    pub fn with_capture_health(mut self, health: CaptureHealth) -> Self {
        self.capture_health = Some(health);
        self
    }

    /// Wire a callback that runs after every successful capture insert.
    #[must_use]
    pub fn with_capture_notifier(mut self, notifier: Arc<dyn Fn(EntryId) + Send + Sync>) -> Self {
        self.capture_notifier = Some(notifier);
        self
    }

    /// Wire a callback that runs whenever a capture is silently dropped by
    /// the built-in secret policy. See [`CaptureSkipNotice`] for the payload
    /// and [`CaptureSkipKind`] for the covered drops.
    #[must_use]
    pub fn with_capture_skip_notifier(
        mut self,
        notifier: Arc<dyn Fn(CaptureSkipNotice) + Send + Sync>,
    ) -> Self {
        self.capture_skip_notifier = Some(notifier);
        self
    }

    /// Wire the runtime's [`CapturePauseEpoch`] so a pause the settings
    /// watch coalesced away still re-anchors the baseline on resume.
    #[must_use]
    pub fn with_pause_epoch(mut self, epoch: CapturePauseEpoch) -> Self {
        self.pause_epoch = Some((epoch, 0));
        self
    }

    /// Arm the resume re-anchor if a pause was published since the last call.
    /// Returns whether one was.
    fn observe_pause_epoch(&mut self) -> bool {
        let Some((epoch, seen)) = &mut self.pause_epoch else {
            return false;
        };
        let current = epoch.current();
        if current == *seen {
            return false;
        }
        *seen = current;
        self.dedup.reseed_on_resume = true;
        true
    }

    pub fn update_settings(&mut self, settings: AppSettings) {
        // Rebuild the cached classifier in lockstep with the settings snapshot
        // so admission always classifies against the live `regex_denylist` /
        // `app_denylist` — and never recompiles those patterns on the capture
        // hot path.
        self.classifier = build_classifier(&settings);
        // The extension exclusion is decided in the reader, before the body
        // read, so it has to follow the denylist there as well.
        self.reader
            .set_excluded_browser_extensions(&settings.excluded_browser_extensions());
        // Arm the resume re-anchor here as well as at the paused tick gate: a
        // pause shorter than one poll interval never reaches a paused tick,
        // yet a clip copied inside it must not be captured on resume either.
        if !settings.capture_enabled {
            self.dedup.reseed_on_resume = true;
        }
        self.settings = Arc::new(settings);
    }

    pub async fn capture_once(&mut self) -> Result<Option<EntryId>> {
        self.capture_once_at(SystemTime::now()).await
    }

    /// Detect a host-paused gap (sleep / suspend / lid close) since the
    /// previous tick. We do not clear `last_sequence` here — clearing the
    /// baseline outright would re-capture the unchanged pre-launch clipboard
    /// the launch baseline had already discarded. Instead, arm a one-shot `force_content_check` flag that
    /// makes the next tick's dedup decision content-aware.
    async fn detect_wake_gap(&mut self, now: SystemTime) {
        if let Some(prev) = self.last_tick_at {
            // `duration_since` is `Err` if the wall clock was rolled back
            // (NTP step backwards, manual change). Treat that as zero gap
            // rather than a wake signal — the user changing their clock is
            // not a sleep cycle.
            let gap = now.duration_since(prev).unwrap_or(Duration::ZERO);
            if gap >= RESYNC_GAP_THRESHOLD {
                let gap_secs = gap.as_secs();
                info!(gap_secs, "wake_gap_resync");
                // Persist the resync in `audit_events` so a support
                // investigation into "why did my clip not get captured
                // after lunch" can correlate the missing entry with
                // either a sleep cycle (legitimate) or an NTP forward
                // jump (spurious force_content_check). Failure to log
                // is non-fatal — the resync still proceeds.
                let _ = self
                    .audit
                    .record(
                        "wake_gap_resync",
                        None,
                        Some(&format!("gap_secs={gap_secs}")),
                    )
                    .await;
                self.dedup.force_content_check = true;
            }
        }
        self.last_tick_at = Some(now);
    }

    /// Anchor the dedup baseline to whatever was on the clipboard before
    /// launch (or before capture resumed from a pause), without capturing it.
    ///
    /// Reads through the bounded path rather than the unbounded
    /// `current_snapshot`, so a huge pre-launch text/image isn't fully
    /// materialised just to seed the dedup state and blow up startup
    /// latency / memory. Bound each kind by its internal hard limit
    /// (`MAX_ENTRY_SIZE_BYTES` for text, `MAX_IMAGE_ENTRY_SIZE_BYTES` for
    /// images), *not* the live user settings: since both settings are
    /// validated to never exceed their hard limits, any clip that could ever
    /// become capturable (even after the user later raises a setting) is
    /// within this read and gets its dedup hash anchored here. Without that,
    /// a baseline left unhashed because it was over the *current* setting
    /// would be re-captured on a post-raise wake-resync instead of being
    /// recognised as the pre-launch clip. Using the image hard cap here also
    /// means a large pre-launch screenshot is hashed (up to 64 MiB read)
    /// rather than skipped. `current_snapshot_with_max` also enforces the
    /// internal decoded-pixel cap, so a forged-dimension image can't OOM the
    /// probe.
    ///
    /// The baseline *replaces* the dedup state: when the clipboard yields no
    /// hashable body (oversized, excluded, empty) `last_content_hash` is
    /// cleared rather than left at the last captured clip's hash, so a later
    /// wake-resync cannot mistake a fresh copy of that earlier content for the
    /// baseline and drop it.
    ///
    /// `pristine` flips only after the snapshot read succeeds — a transient
    /// platform error propagates first, keeping us in the pristine state so
    /// the next tick retries instead of stranding the loop with no baseline.
    /// Returns `false`, with nothing changed, when the clipboard kept changing
    /// under the read: the caller seeds again on the next tick.
    async fn seed_baseline(&mut self) -> Result<bool> {
        // The same per-kind ceilings every capture reads against.
        match self
            .reader
            .current_snapshot_with_max(self.read_budget)
            .await?
        {
            CapturedSnapshot::Captured(snapshot) => {
                let snapshot_sequence = snapshot.sequence.clone();
                self.dedup.anchor_decided(snapshot.sequence.clone());
                self.dedup.last_content_hash = EntryFactory::from_snapshot(snapshot)
                    .map(|entry| effective_dedupe_hash(&entry));
                // An empty read may be the middle of a copy (clear, then
                // write, under one sequence on macOS). Re-read the body at
                // this sequence, as the capture path does, so content landing
                // there is not dedup-skipped; while the clipboard really is
                // empty the re-reads space out.
                if self.dedup.last_content_hash.is_none() {
                    self.dedup.empty_read = Some(EmptyRead::after(None, snapshot_sequence, None));
                }
            }
            CapturedSnapshot::Oversized { sequence, .. } => {
                // Larger than the hard limit, so it can never be captured
                // under any setting — there's no body worth hashing. Anchor
                // the sequence so the next poll skips it without re-probing;
                // a later wake-resync re-reads through the bounded steady-state
                // path, hits the same oversize guard, and skips it again.
                self.dedup.anchor_decided(sequence);
                self.dedup.last_content_hash = None;
            }
            CapturedSnapshot::Excluded { sequence, .. } => {
                // The pre-launch clipboard carries an owner exclusion marker
                // (concealed / transient), so its body was never read and
                // there is nothing to hash. Anchor the sequence like the
                // oversized case so the next poll skips it without re-probing.
                self.dedup.anchor_decided(sequence);
                self.dedup.last_content_hash = None;
            }
            // Nothing was read to anchor. Seed again next tick.
            CapturedSnapshot::Torn { .. } => return Ok(false),
        }
        self.dedup.pristine = false;
        Ok(true)
    }

    /// Apply the pause gate for one tick. Returns `true` when the tick must
    /// end here without capturing.
    ///
    /// While paused there is deliberately no pasteboard access — not even the
    /// sequence read, which on some adapters touches the body — so the first
    /// enabled tick re-anchors instead (see `DedupState::reseed_on_resume`):
    /// whatever is on the clipboard at resume was put there while capture was
    /// off, so its sequence and content hash are anchored without capturing
    /// it. The flag is consumed only after the seed read succeeds, so a
    /// transient platform error retries the re-anchor next tick rather than
    /// capturing the paused-era clip. Any armed one-shot content check
    /// belonged to a clip the pause already decided, so it is cleared with
    /// the new baseline.
    async fn hold_for_pause(&mut self, capture_enabled: bool) -> Result<bool> {
        self.observe_pause_epoch();
        if !capture_enabled {
            self.tick_kind = TickKind::Paused;
            self.dedup.reseed_on_resume = true;
            return Ok(true);
        }
        if !self.dedup.reseed_on_resume {
            return Ok(false);
        }
        if self.seed_baseline().await? {
            self.dedup.force_content_check = false;
            self.dedup.empty_read = None;
            self.dedup.reseed_on_resume = false;
        }
        Ok(true)
    }

    /// Resolve the frontmost app and whether a secure text field has focus.
    ///
    /// Runs both AX queries concurrently — each spawns its own system-wide
    /// AX walk via `spawn_blocking`, so the wall-clock cost is parallel
    /// rather than additive on the per-tick hot path.
    ///
    /// A *single* error from `frontmost_focused_is_secure` degrades to
    /// `false` so a transient FFI hiccup or in-flight permission grant
    /// doesn't strand the capture loop; the `SensitivityClassifier` secret
    /// detector and password-manager bundle denylist still run downstream
    /// as the second line of defence. But a *sustained* run of AX failures
    /// means we've genuinely lost visibility, and the safer default at that
    /// point is to fail closed and skip the next clip — see
    /// `SECURE_FOCUS_FAIL_CLOSED_THRESHOLD`. Likewise, a frontmost bundle
    /// id matching `SECURE_FOCUS_BUNDLE_OVERRIDES` (system password UIs)
    /// forces secure regardless of the AX result, so we don't depend on AX
    /// accurately reporting on windows whose entire purpose is to defeat
    /// keyloggers.
    async fn resolve_secure_focus(
        &mut self,
        sequence: &ClipboardSequence,
    ) -> (Option<nagori_core::SourceApp>, SecureOutcome) {
        let Some(window) = &self.window else {
            return (None, SecureOutcome::Open);
        };
        let (front_res, secure_res) =
            tokio::join!(window.frontmost_app(), window.frontmost_focused_is_secure(),);
        let source = front_res.ok().flatten().map(|front| front.source);
        let bundle_override = source
            .as_ref()
            .and_then(|src| src.bundle_id.as_deref())
            .is_some_and(|bid| SECURE_FOCUS_BUNDLE_OVERRIDES.contains(&bid));
        // A timed-out probe is a failure like any other.
        let focus = secure_res.unwrap_or(SecureFocus::Failed {
            secure_input: false,
        });
        match focus {
            SecureFocus::Element(_) => self.consecutive_secure_ax_failures = 0,
            SecureFocus::Failed { .. } => {
                self.consecutive_secure_ax_failures =
                    self.consecutive_secure_ax_failures.saturating_add(1);
            }
            // AX was not asked, so its failure streak neither grows nor ends.
            SecureFocus::NotAllowed { .. } => {}
        }
        let outcome = match focus {
            // The frontmost on the override list is a *positively identified*
            // system password UI, so honour it as a genuine secure skip even
            // while AX is blind — its secret must never be recovered later.
            _ if bundle_override => SecureOutcome::Secure,
            SecureFocus::Element(true)
            | SecureFocus::NotAllowed { secure_input: true }
            | SecureFocus::Failed { secure_input: true } => SecureOutcome::Secure,
            // A clip held back because AX failed waits for AX to answer.
            // Moving to an app AX may not be asked about is no such answer.
            SecureFocus::NotAllowed {
                secure_input: false,
            } if self.is_held_for_visibility(sequence) => SecureOutcome::VisibilityLost,
            // Sustained AX outage: skip while blind, but recoverable — we
            // can't tell this clip is actually secret. The warn + audit are
            // emitted once per skipped clip in `skip_for_secure_focus`, not
            // here: this branch runs every tick while blind (the recovery path
            // arms `force_content_check`, which bypasses the cheap dedup), so
            // logging here would flood at the poll cadence.
            SecureFocus::Failed {
                secure_input: false,
            } if self.secure_focus_fail_closed_enabled
                && self.consecutive_secure_ax_failures >= SECURE_FOCUS_FAIL_CLOSED_THRESHOLD =>
            {
                SecureOutcome::VisibilityLost
            }
            // Not a password field, or nothing that says it might be one.
            SecureFocus::Element(false)
            | SecureFocus::NotAllowed {
                secure_input: false,
            }
            | SecureFocus::Failed {
                secure_input: false,
            } => SecureOutcome::Open,
        };
        (source, outcome)
    }

    /// Whether the clip at `sequence` was skipped while AX was failing and
    /// still waits to be re-examined — see [`SecureRecovery`].
    fn is_held_for_visibility(&self, sequence: &ClipboardSequence) -> bool {
        self.dedup.force_content_check
            && self
                .secure_recovery
                .as_ref()
                .is_some_and(|held| &held.sequence == sequence)
    }

    /// Apply a [`SecureOutcome`] to the dedup state, returning `true` when the
    /// clip must be skipped (the caller then returns `Ok(None)`).
    ///
    /// The two skip variants take deliberately different dedup actions — see
    /// [`SecureOutcome`]: a positively-secure clip is anchored and gone for
    /// good, while a fail-closed (visibility-lost) clip arms
    /// `force_content_check` so it is re-examined and recoverable once AX
    /// answers again. `frontmost_source` is the app frontmost *now* — for a
    /// visibility-lost skip we stash it so a later recovery attributes the clip
    /// to where it was copied, not to wherever focus has since moved.
    async fn skip_for_secure_focus(
        &mut self,
        outcome: SecureOutcome,
        sequence: &ClipboardSequence,
        frontmost_source: Option<&nagori_core::SourceApp>,
    ) -> bool {
        match outcome {
            SecureOutcome::Open => false,
            SecureOutcome::Secure => {
                // Positively secure (AX reported `AXSecureTextField`, or the
                // frontmost is a system password UI). Anchor `last_sequence`
                // so a steady-state focus on the same field doesn't loop the
                // AX query every poll for the same clip, and so the clip stays
                // out of history even after focus leaves the field. Clear
                // `force_content_check` (and drop any pending fail-closed
                // recovery): a positively-secure clip must never be re-read
                // and recovered, so we must not let a still-armed wake-gap /
                // fail-closed one-shot reintroduce it once focus leaves the
                // field. The narrow cost is that a wake-gap resync coinciding
                // with a secure field loses its content-hash recheck for the
                // *next* clip — astronomically rarer than leaking a password.
                info!("capture_skipped reason=secure_field");
                let _ = self
                    .audit
                    .record("capture_skipped", None, Some("secure_field"))
                    .await;
                self.dedup.last_sequence = Some(sequence.clone());
                self.dedup.secure_skipped_sequence = Some(sequence.clone());
                self.dedup.force_content_check = false;
                self.dedup.empty_read = None;
                self.dedup.pristine = false;
                self.secure_recovery = None;
                true
            }
            SecureOutcome::VisibilityLost => {
                self.tick_kind = TickKind::Held;
                // AX has been erroring past the fail-closed threshold, so we
                // skip while blind — but we cannot tell this clip is actually
                // secret. Arm the one-shot body re-read instead of anchoring
                // `last_sequence` (the wake-gap pattern), so the first tick
                // after AX recovers re-examines whatever is still on the
                // clipboard and captures a foreign clip the user copied during
                // the outage — otherwise stranded: present on the OS clipboard,
                // never in history. The content-hash cross-check on the
                // recovery tick still suppresses a genuine duplicate of the
                // last captured clip.
                //
                // Remember this clip's source + sequence on its first blind
                // sighting so the recovery tick attributes it to where it was
                // copied (keeping it subject to the source denylist) rather
                // than to the recovery-tick frontmost. The same first-sighting
                // guard coalesces the warn + audit: this branch runs every poll
                // while blind (force_content_check bypasses the cheap dedup),
                // so logging unconditionally would flood the log and
                // `audit_events` at the poll cadence.
                let first_sighting = self
                    .secure_recovery
                    .as_ref()
                    .is_none_or(|rec| &rec.sequence != sequence);
                if first_sighting {
                    warn!(
                        consecutive_failures = self.consecutive_secure_ax_failures,
                        "capture_skipped reason=secure_field_fail_closed"
                    );
                    let _ = self
                        .audit
                        .record("capture_skipped", None, Some("secure_field_fail_closed"))
                        .await;
                    self.secure_recovery = Some(SecureRecovery {
                        sequence: sequence.clone(),
                        source: frontmost_source.cloned(),
                    });
                }
                self.dedup.force_content_check = true;
                self.dedup.pristine = false;
                true
            }
        }
    }

    /// Decide a body read as the app's own write when the probe saw an
    /// earlier sequence but the read landed on one of our writes (a copy-back
    /// finishing while the frontmost app was asked about), exactly as the
    /// probe would have. Not under a resync, which distrusts sequences.
    /// Returns `true` when the tick ends here.
    fn skip_own_write_read(
        &mut self,
        probed: &ClipboardSequence,
        read: &ClipboardSequence,
        force_content_check: bool,
    ) -> bool {
        if force_content_check || read == probed || !self.reader.matches_self_write(read) {
            return false;
        }
        info!("capture_skipped reason=self_write");
        self.dedup.pristine = false;
        self.dedup.anchor_decided(read.clone());
        true
    }

    /// Leave the clip at `read` for the next tick: the clipboard kept changing
    /// while it was read, so nothing that was read can be trusted to belong to
    /// it. Handled like an empty read, which reads the sequence again and keeps
    /// this tick's source for it.
    fn defer_torn_read(
        &mut self,
        probed: &ClipboardSequence,
        read: ClipboardSequence,
        force_content_check: bool,
        frontmost_source: Option<nagori_core::SourceApp>,
    ) {
        if self.skip_own_write_read(probed, &read, force_content_check) {
            return;
        }
        info!("capture_deferred reason=clipboard_changed_during_read");
        let rollback = self.dedup.begin_clip(read.clone(), force_content_check);
        let source = self.capture_source(&rollback, &read, frontmost_source);
        self.dedup.empty_read = Some(EmptyRead::after_tear(rollback.empty_read, read, source));
    }

    /// The source to attribute the clip read at `read_sequence` to: the
    /// source of an earlier empty or torn read of the same sequence (see
    /// [`EmptyRead`]), else [`Self::recovered_capture_source`]. After a torn
    /// read the app in front now wins if it is denylisted.
    fn capture_source(
        &self,
        rollback: &DedupRollback,
        read_sequence: &ClipboardSequence,
        frontmost_source: Option<nagori_core::SourceApp>,
    ) -> Option<nagori_core::SourceApp> {
        let earlier = rollback
            .empty_read
            .as_ref()
            .filter(|empty| &empty.sequence == read_sequence);
        if earlier.is_some_and(|read| read.torn)
            && let (Ok(classifier), Some(source)) = (&self.classifier, &frontmost_source)
            && classifier.source_denylisted(source)
        {
            return frontmost_source;
        }
        earlier
            .and_then(|empty| empty.source.clone())
            .or_else(|| self.recovered_capture_source(read_sequence, frontmost_source))
    }

    /// The source to attribute a freshly-read clip to.
    ///
    /// Prefers the source remembered when this clip was first skipped during an
    /// AX outage (see [`SecureRecovery`]) so a clip the user copied while blind
    /// is attributed to — and denylist-checked against — where it was copied,
    /// not the recovery-tick frontmost. Read non-consumingly: the body read may
    /// still abort to a retry (empty snapshot mid-write, or a dedup rollback)
    /// and the re-read at the same sequence must see the same source; a stale
    /// entry (different sequence) is dropped on the next non-forced tick. A
    /// `Some(None)` — remembered-but-unknown source — stays unknown rather than
    /// falling back to the recovery-tick frontmost.
    fn recovered_capture_source(
        &self,
        snapshot_sequence: &ClipboardSequence,
        frontmost_source: Option<nagori_core::SourceApp>,
    ) -> Option<nagori_core::SourceApp> {
        self.secure_recovery
            .as_ref()
            .filter(|rec| &rec.sequence == snapshot_sequence)
            .map_or(frontmost_source, |rec| rec.source.clone())
    }

    /// Record a clip the bounded read refused for its size, and anchor its
    /// sequence so the next poll skips it without re-probing clipboard sizes.
    /// An oversized pre-read is a decided outcome, so there is nothing to roll
    /// back.
    async fn skip_oversized_read(
        &mut self,
        sequence: ClipboardSequence,
        observed_bytes: usize,
        limit: usize,
    ) {
        warn!(
            bytes = observed_bytes,
            limit, "capture_skipped reason=oversized stage=pre_read"
        );
        let _ = self
            .audit
            .record(
                "capture_skipped",
                None,
                Some(&format!("oversized:pre_read:{observed_bytes}>{limit}")),
            )
            .await;
        self.note_capture_drop(CaptureEventCategory::OversizedDrop);
        self.dedup.force_content_check = false;
        self.dedup.pristine = false;
        self.dedup.anchor_decided(sequence);
    }

    /// Honour an owner-declared exclusion marker (nspasteboard.org Concealed /
    /// Transient) surfaced by the bounded read.
    ///
    /// The adapter detected the marker before reading the body, so no secret
    /// reached us; we record the skip reason and count it as an intentional
    /// policy drop — not a lost-visibility failure — then anchor the dedup
    /// sequence so the next poll doesn't re-probe the same marked clip.
    async fn skip_owner_exclusion(
        &mut self,
        sequence: ClipboardSequence,
        kind: ClipboardExclusionKind,
    ) {
        let reason = match kind {
            ClipboardExclusionKind::Concealed => "concealed_marker",
            ClipboardExclusionKind::Transient => "transient_marker",
            ClipboardExclusionKind::PasswordManagerExtension => "password_manager_extension",
        };
        info!(?kind, "capture_skipped reason=clipboard_exclusion");
        let _ = self
            .audit
            .record("capture_skipped", None, Some(reason))
            .await;
        self.note_capture_drop(CaptureEventCategory::Policy);
        // The owner of a marked clip asked for it not to be kept, so there is
        // nothing to tell the user. An extension copy carries no such request:
        // say why the copy is missing from the history.
        if kind == ClipboardExclusionKind::PasswordManagerExtension {
            self.note_capture_skip(CaptureSkipNotice {
                kind: CaptureSkipKind::PasswordManagerExtension,
                reasons: Vec::new(),
            });
        }
        self.dedup.force_content_check = false;
        self.dedup.pristine = false;
        self.dedup.anchor_decided(sequence);
    }

    /// Run the admission gates and policy classification for one
    /// snapshot-derived entry.
    ///
    /// Covers, in order: the `capture_kinds` filter, the storage-payload
    /// size budget, sensitivity classification (fail closed if the persisted
    /// `regex_denylist` contains an uncompilable pattern — silently dropping
    /// it would let secret matches the user explicitly asked us to redact
    /// slip into history), the Blocked / secret-drop refusals, the
    /// alternatives trim, and the image-dimension probe. Intentional drops
    /// resolve to [`Admission::Dropped`] with the dedup state left anchored
    /// (the clip is decided); only a config failure propagates as `Err`, and
    /// the caller owns the dedup rollback for that case.
    /// Whether `entry`'s text still fits an IPC frame once JSON-escaped.
    ///
    /// The text-entry size gate bounds what storage holds; this one
    /// bounds what a client can read back. `EntryDto` carries the plain text
    /// inline as a JSON string and escaping is not length-preserving, so a
    /// control-character body well under the raw ceiling can still exceed the
    /// frame once escaped. Admitting it would leave a row the daemon stores
    /// and neither the desktop nor the CLI can fetch.
    ///
    /// Image primaries are exempt: their bytes never ride the line inline.
    async fn text_survives_transport(&self, entry: &nagori_core::ClipboardEntry) -> bool {
        if matches!(entry.content_kind(), ContentKind::Image) {
            return true;
        }
        let Some(text) = entry.plain_text() else {
            return true;
        };
        if entry_text_fits_wire(text) {
            return true;
        }
        warn!(
            bytes = text.len(),
            escaped_bytes = json_escaped_len(text),
            limit = MAX_ENTRY_TEXT_WIRE_BYTES,
            "capture_skipped reason=oversized_escaped"
        );
        let _ = self
            .audit
            .record("capture_skipped", Some(entry.id), Some("oversized_escaped"))
            .await;
        self.note_capture_drop(CaptureEventCategory::OversizedDrop);
        false
    }

    async fn admit_entry(
        &self,
        mut entry: nagori_core::ClipboardEntry,
        settings: &AppSettings,
    ) -> Result<Admission> {
        if !settings.capture_kinds.contains(&entry.content_kind()) {
            info!(kind = ?entry.content_kind(), "capture_skipped reason=kind_disabled");
            let _ = self
                .audit
                .record("capture_skipped", Some(entry.id), Some("kind_disabled"))
                .await;
            self.note_capture_drop(CaptureEventCategory::Policy);
            return Ok(Admission::Dropped);
        }
        let payload_bytes = primary_payload_bytes(&entry);
        if payload_bytes == 0 {
            return Ok(Admission::Dropped);
        }
        let size_limit = primary_size_limit(entry.content_kind(), self.read_budget);
        if payload_bytes > size_limit {
            warn!(
                bytes = payload_bytes,
                limit = size_limit,
                "capture_skipped reason=oversized"
            );
            let _ = self
                .audit
                .record("capture_skipped", Some(entry.id), Some("oversized"))
                .await;
            self.note_capture_drop(CaptureEventCategory::OversizedDrop);
            return Ok(Admission::Dropped);
        }
        // Use the classifier cached at the last settings change rather than
        // recompiling the `regex_denylist` for every admitted clip. A cached
        // build failure (an uncompilable pattern) fails closed exactly as the
        // per-call `try_new` did: the clip is not admitted, the caller rolls
        // back the dedup state, and the next tick retries.
        let classifier = self
            .classifier
            .as_ref()
            .map_err(|message| AppError::Policy(message.clone()))?;
        let classification = classifier.classify(&entry);
        entry.sensitivity = classification.sensitivity;
        if matches!(classification.sensitivity, Sensitivity::Blocked) {
            info!(reasons = ?classification.reasons, "entry_blocked");
            let _ = self
                .audit
                .record(
                    "entry_blocked",
                    Some(entry.id),
                    Some(&reason_tokens(&classification.reasons).join(",")),
                )
                .await;
            self.note_capture_drop(CaptureEventCategory::Policy);
            return Ok(Admission::Dropped);
        }
        if let Some(preview) = classification.redacted_preview {
            entry.search.preview = preview;
        }
        if let SecretAction::Drop(reason) =
            classifier.apply_secret_handling(&mut entry, settings.secret_handling)
        {
            self.record_secret_drop(entry.id, reason, &classification.reasons)
                .await;
            return Ok(Admission::Dropped);
        }

        // Transport gate, after redaction rather than before it: what has to
        // fit an IPC frame is the body that ends up *stored*, and
        // `StoreRedacted` can turn an escape-dense secret into a short one.
        // Checking the raw body would refuse clips whose durable form fits
        // comfortably.
        if !self.text_survives_transport(&entry).await {
            return Ok(Admission::Dropped);
        }

        // Secret entries had their `pending_representations` dropped (and the
        // set hash realigned to the primary) inside `apply_secret_handling`,
        // so the source's HTML / RTF / plain alternatives can no longer leak
        // the raw secret here. Non-secret entries keep their alternatives.

        // Enforce the per-kind size budgets across the full representation
        // set, not just the primary. The pre-classify guard above already
        // rejected entries whose primary exceeds its budget, so here we only
        // have to trim alternatives — image alternatives against the image
        // budget, text/rich/file ones against the text budget; when anything
        // is dropped the set hash has to be recomputed so dedupe matches what
        // storage actually wrote.
        if entry.trim_alternatives_to_budget(self.read_budget) {
            let new_hash = compute_representation_set_hash(&entry.pending_representations);
            entry.metadata.representation_set_hash = Some(new_hash);
        }

        // Record image pixel dimensions from a header-only probe so the
        // preview pane and result rows can show "1920×1080" without decoding
        // the full payload. Done here (just before insert) so dropped clips
        // never pay for the probe; the factory leaves `width`/`height` `None`
        // because `nagori-core` deliberately has no `image` dependency.
        if let ClipboardContent::Image(image) = &mut entry.content
            && image.width.is_none()
            && let Some(bytes) = image.pending_bytes.as_deref()
            && let Some((w, h)) = probe_image_dimensions(bytes)
        {
            image.width = Some(w);
            image.height = Some(h);
        }

        Ok(Admission::Ready(Box::new(entry)))
    }

    /// Test seam for `capture_once` that lets the caller pin the wall-clock
    /// "now" used for gap detection. Production callers should use
    /// `capture_once`; tests use this to simulate sleep gaps without driving
    /// real time.
    /// Decide the tick from the sequence alone, without reading the body.
    /// Returns `true` when the clip is already decided and the tick ends.
    fn skip_by_sequence(
        &mut self,
        sequence: &ClipboardSequence,
        force_content_check: bool,
    ) -> bool {
        // The cheap dedup and self-write paths are gated on
        // `!force_content_check`: when a wake-gap resync armed the flag we
        // deliberately distrust the sequence (a lapped macOS `changeCount` can
        // collide with a stale value) and fall through to the body read +
        // content-hash cross-check. A secure-skipped clip is the one exception.
        if !force_content_check {
            // Cheap dedup: the clip hasn't changed since the last tick —
            // unless its body read empty and is due to be read again, in
            // case the copy was caught between its clear and its write.
            if self.dedup.last_sequence.as_ref() == Some(sequence) {
                return !self.dedup.empty_reread_due(sequence);
            }
            // Self-write suppression: this exact clip was just written by the
            // app itself (a copy-back of an existing history entry on the paste
            // path), not copied from another app. Re-capturing it would
            // re-enter the entry as new content — bumping its `created_at` and
            // so hoisting it to the top of the recency list, or, when the
            // round-tripped representation set hashes differently from the
            // stored one, inserting an outright duplicate row. Anchor the dedup
            // baseline like the other skip paths (so the next poll
            // short-circuits on sequence equality) and drop the clip without
            // reading its body. The use-count bump that ranks re-used entries
            // already happened on the copy path; the capture loop adds nothing.
            // The probe is non-consuming, so an identical clip the user later
            // copies from another app lands at a fresh sequence and is
            // captured. Deliberately *not* run under `force_content_check`: a
            // post-wake external clip whose lapped sequence collides with our
            // last self-write must reach the body+hash check rather than
            // be dropped here as ours. The narrow cost is that an unchanged
            // copy-back still on the clipboard across a sleep is re-captured
            // (and re-hoisted) on wake — benign, and far rarer than a lost
            // foreign clip.
            if self.reader.matches_self_write(sequence) {
                info!("capture_skipped reason=self_write");
                self.dedup.pristine = false;
                self.dedup.anchor_decided(sequence.clone());
                return true;
            }
        } else if self.dedup.is_secure_skipped(sequence) {
            // A wake-gap resync distrusts the sequence and would re-read the
            // body, but the clip still on the clipboard is the one a secure
            // field positively covered: its body was never hashed, so the
            // content cross-check could not recognise it and the
            // password would be captured once focus had left the field. Keep
            // it decided instead. The narrow cost mirrors the secure skip
            // itself: a foreign clip whose lapped sequence collides with the
            // skipped one is dropped rather than leaking the secret.
            info!("capture_skipped reason=secure_field_resync");
            self.dedup.force_content_check = false;
            return true;
        }
        false
    }

    pub async fn capture_once_at(&mut self, now: SystemTime) -> Result<Option<EntryId>> {
        // Snapshot settings at the start of the tick. Today the polling
        // loop's `tokio::select!` already serialises `update_settings`
        // and `capture_once`, so settings can't actually change between
        // the `capture_enabled` check at the top and the secret-handling
        // check at the bottom. But a future refactor that adds an extra
        // `.await` boundary, or moves capture into its own task, would
        // re-open that race — and the consequence is observably wrong:
        // a tick could read the *new* `secret_handling` for one check
        // and the *old* `capture_kinds` for the post-read
        // filter, producing inconsistent admission decisions for one
        // clip. Take one snapshot and use it everywhere — an `Arc` bump,
        // so this is cheap to do every poll.
        let settings = Arc::clone(&self.settings);

        // Whether a retry was already armed *before* `detect_wake_gap` can set
        // `force_content_check` for an unrelated reason (a sleep/wake resync).
        // This — not the post-wake-gap flag — is what tells the stale
        // `secure_recovery` cleanup below whether the previous clip was decided
        // (clear) or is mid-retry (keep): a wake-gap tick landing right after a
        // decided fail-closed recovery must still drop the now-stale source, or
        // a lapped `changeCount` could re-apply it to a different clip.
        let retry_armed_at_tick_start =
            self.dedup.force_content_check || self.dedup.empty_read.is_some();

        self.detect_wake_gap(now).await;

        // Drop a stale fail-closed recovery source once the clip it described is
        // decided. A retry that must preserve it (an empty read being re-read,
        // a dedup rollback) is armed *before* this tick, so we gate on the
        // tick-start value rather than the post-`detect_wake_gap` one.
        // Placed before the `capture_enabled` check and the sequence read so an
        // early return there can't strand a stale source into the next tick,
        // where a lapped `changeCount` could re-apply it to a different clip (a
        // denylist bypass) — see [`SecureRecovery`].
        if !retry_armed_at_tick_start {
            self.secure_recovery = None;
        }

        if self.hold_for_pause(settings.capture_enabled).await? {
            return Ok(None);
        }

        // Detect the change cheaply via the pasteboard sequence first, then
        // capture the frontmost app *before* we incur the cost of reading
        // the clipboard body. On macOS `arboard::Clipboard::get_text` does
        // several pasteboard round-trips; if the user is fast enough to
        // switch apps between copy and our read, the frontmost we'd capture
        // afterwards would be the destination app rather than the source.
        // This lets the password-manager / app-denylist rules in
        // `SensitivityClassifier` actually fire for things like 1Password
        // ⌘C → ⌘Tab → paste flows.
        let sequence = self
            .reader
            .current_sequence_with_max(self.read_budget)
            .await?;
        // Peek without consuming. We only clear `force_content_check` after
        // the body read succeeds — otherwise a transient `current_snapshot`
        // failure between the gap-detection tick and the actual recheck
        // would drop the flag, and the next tick would dedup-skip the
        // colliding sequence again. Re-trying with the flag still set is
        // safe because the body-read path is idempotent.
        let force_content_check = self.dedup.force_content_check;
        if self.skip_by_sequence(&sequence, force_content_check) {
            return Ok(None);
        }
        // Never record whatever was on the clipboard before launch: the first
        // successful observation only anchors `last_sequence` (and
        // `last_content_hash`, so a future wake-resync can recognise the
        // unchanged pre-launch content). Without the hash anchor here, a sleep gap
        // entered before any user copy would force a body read on the next
        // tick and re-introduce the pre-launch clipboard. Flip `pristine`
        // last — only after the snapshot read succeeds — so a transient
        // platform error keeps us in the pristine state and we retry on
        // the next tick instead of stranding the loop with no baseline.
        if self.dedup.pristine {
            self.seed_baseline().await?;
            return Ok(None);
        }
        let (frontmost_source, secure_outcome) = self.resolve_secure_focus(&sequence).await;
        if self
            .skip_for_secure_focus(secure_outcome, &sequence, frontmost_source.as_ref())
            .await
        {
            return Ok(None);
        }

        let mut snapshot = match self
            .reader
            .current_snapshot_with_max(self.read_budget)
            .await?
        {
            CapturedSnapshot::Captured(snapshot) => snapshot,
            CapturedSnapshot::Oversized {
                sequence,
                observed_bytes,
                limit,
            } => {
                self.skip_oversized_read(sequence, observed_bytes, limit)
                    .await;
                return Ok(None);
            }
            CapturedSnapshot::Excluded { sequence, kind } => {
                // The clipboard owner published a "do not record" marker and
                // the adapter skipped the body read — honour the contract.
                self.skip_owner_exclusion(sequence, kind).await;
                return Ok(None);
            }
            CapturedSnapshot::Torn { sequence: read } => {
                self.defer_torn_read(&sequence, read, force_content_check, frontmost_source);
                return Ok(None);
            }
        };
        // Snapshot succeeded — only now is it safe to consume the wake-gap
        // flag and flip pristine. `begin_clip` refreshes the dedup state
        // *optimistically* so the paths below all observe it and hands back
        // the pre-clip snapshot; the failure paths below (uncompilable
        // denylist regex, durable insert hitting DB busy / disk full) feed it
        // to `DedupState::rollback` so the next tick re-reads and retries the
        // same clip instead of dedup-skipping it and losing it forever.
        if self.skip_own_write_read(&sequence, &snapshot.sequence, force_content_check) {
            return Ok(None);
        }
        let read_sequence = snapshot.sequence.clone();
        let rollback = self
            .dedup
            .begin_clip(snapshot.sequence.clone(), force_content_check);
        // An adapter sets a snapshot's source only to name where inside the
        // frontmost app the copy came from (see `with_origin_name`). Policy
        // sees the frontmost app as it is; the name is applied once the entry
        // is admitted. Content landing at a sequence that read empty before
        // keeps the source of that first read (see [`EmptyRead`]).
        let origin = snapshot.source.take();
        snapshot.source = self.capture_source(&rollback, &read_sequence, frontmost_source);
        let source_at_read = snapshot.source.clone();

        let Some(entry) = EntryFactory::from_snapshot(snapshot) else {
            // An empty snapshot can mean we read the pasteboard mid-write: an
            // external writer's `clearContents()` advanced the changeCount but
            // the following `writeObjects()` / `setData` hasn't landed yet, and
            // on macOS the whole clear-then-write is a *single* changeCount
            // bump. We anchored `last_sequence` to that changeCount above, so
            // without intervention the next tick would dedup-skip the real
            // content that lands at the *same* changeCount and the clip would
            // be stranded until some later, unrelated copy. Re-read the body
            // at this sequence on later ticks (see [`EmptyRead`]); a new
            // sequence is decided as usual, so a copy-back of our own is
            // still recognised as ours.
            self.dedup.empty_read = Some(EmptyRead::after(
                rollback.empty_read,
                read_sequence,
                source_at_read,
            ));
            return Ok(None);
        };
        // Wake-gap content cross-check: if a sleep gap forced the body read
        // and the resulting hash matches the last captured content, treat
        // the changeCount nudge as spurious and skip without inserting.
        // Compare via the same representation-set hash the storage layer
        // uses for dedupe so a snapshot whose primary text matches the
        // last copy but whose HTML/RTF alternatives differ is still
        // forwarded — otherwise storage never gets a chance to record
        // it as a distinct row. Refresh `last_content_hash` either way
        // so subsequent gaps still have something to compare against.
        let dedupe_hash = effective_dedupe_hash(&entry);
        if force_content_check
            && self.dedup.last_content_hash.as_deref() == Some(dedupe_hash.as_str())
        {
            return Ok(None);
        }
        self.dedup.last_content_hash = Some(dedupe_hash);

        let mut entry = match self.admit_entry(entry, &settings).await {
            Ok(Admission::Ready(entry)) => *entry,
            Ok(Admission::Dropped) => return Ok(None),
            Err(err) => {
                // A denylist regex that won't compile is a config failure,
                // not a decided outcome for this clip. Roll the dedup state
                // back so the next tick re-reads and retries rather than
                // treating the clip as already-seen and dropping it.
                self.dedup.rollback(rollback);
                return Err(err);
            }
        };

        entry.metadata.source = with_origin_name(entry.metadata.source.take(), origin);
        self.persist_entry(entry, rollback).await
    }

    /// Durably insert an admitted entry and fan out the post-insert
    /// notifications (search-cache invalidation, capture notifier).
    ///
    /// Invalidates the search cache before *and* after the insert. Without
    /// the pre-call, a concurrent `runtime.search()` could lock the cache
    /// between `SQLite` commit and our post-invalidate and serve a
    /// pre-insert hit even though the new row is already durable.
    ///
    /// A pause published while the tick was reading the clipboard wins and
    /// yields `Ok(None)`: the body may have been read after the user paused,
    /// so it is dropped rather than persisted. `observe_pause_epoch` has then
    /// armed the resume re-anchor, so the next enabled tick decides the clip
    /// afresh. The check sits after the body read on purpose and is not
    /// atomic with the insert: a pause landing between the two can only let
    /// through a body read *before* the pause, i.e. content copied before the
    /// user paused, which recording is still correct for.
    async fn persist_entry(
        &mut self,
        entry: nagori_core::ClipboardEntry,
        rollback: DedupRollback,
    ) -> Result<Option<EntryId>> {
        if self.observe_pause_epoch() {
            return Ok(None);
        }
        if let Some(cache) = &self.search_cache {
            lock_or_recover(cache).invalidate();
        }
        let id = match self.entries.insert(entry).await {
            Ok(id) => id,
            Err(err) => {
                // Durable insert failed (DB busy, disk full, …). Restore the
                // full pre-clip dedup state so the next tick re-reads and
                // retries this clip instead of dedup-skipping it and dropping
                // it permanently — including content that landed at the
                // sequence an earlier read found empty, whose retry needs the
                // empty read restored to get past the cheap dedup.
                self.dedup.rollback(rollback);
                return Err(err);
            }
        };
        info!(entry_id = %id, "entry_inserted");
        if let Some(cache) = &self.search_cache {
            lock_or_recover(cache).invalidate();
        }
        if let Some(notifier) = &self.capture_notifier {
            // A panic from the desktop-side hook (e.g. a Tauri emit on a
            // torn-down app handle) must not kill the capture loop —
            // notification is auxiliary; durable insert already succeeded.
            let notifier = Arc::clone(notifier);
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || notifier(id))).is_err()
            {
                tracing::warn!(entry_id = %id, "capture_notifier_panicked");
            }
        }
        Ok(Some(id))
    }

    pub async fn run_polling(
        &mut self,
        interval: std::time::Duration,
        shutdown: impl std::future::Future<Output = ()>,
    ) -> Result<()> {
        tokio::pin!(shutdown);
        loop {
            let sleep_for = self.plan_sleep(interval);
            tokio::select! {
                () = &mut shutdown => return Ok(()),
                () = tokio::time::sleep(sleep_for) => self.poll().await,
            }
        }
    }

    pub async fn run_polling_with_settings(
        &mut self,
        interval: std::time::Duration,
        mut settings_rx: watch::Receiver<AppSettings>,
        shutdown: impl std::future::Future<Output = ()>,
    ) -> Result<()> {
        tokio::pin!(shutdown);
        loop {
            let sleep_for = self.plan_sleep(interval);
            tokio::select! {
                () = &mut shutdown => return Ok(()),
                changed = settings_rx.changed() => {
                    if changed.is_err() {
                        return Ok(());
                    }
                    let next = settings_rx.borrow().clone();
                    self.update_settings(next);
                    if let Some(health) = &self.capture_health {
                        health.record_wait_restarted();
                    }
                }
                () = tokio::time::sleep(sleep_for) => self.poll().await,
            }
        }
    }
}

/// Build the cached [`SensitivityClassifier`] for the current settings,
/// collapsing the error to its message so the loop can hold it across ticks
/// ([`AppError`] is not `Clone`). `try_new` only ever fails with
/// [`AppError::Policy`] (an uncompilable `regex_denylist` pattern), so
/// `admit_entry` faithfully reconstructs that variant from the stored message.
fn build_classifier(settings: &AppSettings) -> std::result::Result<SensitivityClassifier, String> {
    SensitivityClassifier::try_new(settings.clone()).map_err(|err| err.to_string())
}

/// Effective dedupe key for the wake-gap cross-check.
///
/// Approximates the storage layer's `representation_set_hash` dedupe:
/// when the entry has a captured representation set, use its set hash;
/// otherwise (CLI `add_text`, synthesised rows) fall back to the
/// primary content hash. Without this fallback agreement, the loop
/// would key on `content_hash` while storage keys on
/// `representation_set_hash` and a snapshot whose alternatives differ
/// from the last copy would be silently skipped before storage saw it.
///
/// The hash is sampled before downstream secret-classification (which
/// may clear alternatives and reset `representation_set_hash` back to
/// `content_hash`) and the budget trim (which recomputes the set
/// hash). That's intentional for the wake-gap check — we want to
/// detect "the snapshot the user actually copied looks identical to
/// the last one we captured" using the as-captured representation set,
/// not the post-policy projection. The persisted dedupe key in storage
/// may therefore differ for Secret / over-budget entries; the storage
/// layer's own dedupe handles the persisted side.
/// Bytes that will actually land in storage for `entry`'s primary, used to
/// gate it against the per-kind size budget.
///
/// Sized by the stored payload, not the plain-text projection. `RichText`'s
/// primary is HTML/RTF markup, so a large markup body with short plain text
/// used to slip past this guard and write an oversized primary representation
/// row. Image entries don't carry plain text either, so size them by the
/// captured byte payload. Synthesised entries that never built a representation
/// set (CLI `add_text`, post-secret-clear rows) keep the legacy plain-text
/// length so existing oversize semantics hold.
fn primary_payload_bytes(entry: &nagori_core::ClipboardEntry) -> usize {
    match &entry.content {
        ClipboardContent::Image(img) => img.byte_count,
        _ => entry.pending_representations.first().map_or_else(
            || entry.plain_text().map_or(0, str::len),
            StoredClipboardRepresentation::byte_count,
        ),
    }
}

/// Byte budget gating an entry's primary payload, chosen by content kind.
///
/// Image primaries answer to the larger image budget because their bytes
/// never cross the IPC line inline (the desktop streams them via a custom
/// scheme; copy-back reads the BLOB in-process). Everything else stays bounded
/// by the IPC-tied text budget.
const fn primary_size_limit(kind: ContentKind, budget: ReadBudget) -> usize {
    match kind {
        ContentKind::Image => budget.image_bytes,
        _ => budget.text_bytes,
    }
}

fn effective_dedupe_hash(entry: &nagori_core::ClipboardEntry) -> String {
    entry.metadata.representation_set_hash.as_ref().map_or_else(
        || entry.metadata.content_hash.value.clone(),
        |hash| hash.value.clone(),
    )
}

/// Read an encoded image's pixel dimensions from its header alone.
///
/// Header-only (`into_dimensions`) so even a multi-MB screenshot costs a few
/// bytes, not a full decode. Returns `None` for formats `image` can't parse a
/// header for, or for a payload whose advertised canvas exceeds
/// [`MAX_DECODED_IMAGE_PIXELS`] — the same forged-dimension guard the
/// thumbnail pipeline applies, so a bogus IHDR can't poison the stored
/// metadata. Capture proceeds with `None` dimensions on any failure.
fn probe_image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    use std::io::Cursor;

    use image::ImageReader;

    let (width, height) = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()?;
    let pixels = u64::from(width).saturating_mul(u64::from(height));
    if pixels == 0 || pixels > nagori_core::MAX_DECODED_IMAGE_PIXELS {
        return None;
    }
    Some((width, height))
}

/// The source stored for an admitted capture: the frontmost `app`, named
/// after the copy's origin when the clipboard adapter could name one, as
/// `<origin> (<app name>)`.
///
/// An adapter sets a snapshot's source only to name where inside the
/// frontmost app the copy came from (a browser extension's popup, which runs
/// in the browser's process). The name is applied after classification, so
/// the source-app denylist — name patterns included — judges the browser
/// itself, and a forged origin cannot steer a copy around a rule. The stored
/// name keeps the app's own name inside it, so a name pattern that matches
/// the app still matches when the policy re-checks stored history (the
/// semantic index does), and the bundle ID and path stay the app's, which the
/// palette's icon keys on.
///
/// When the origin names the app it was found in, the name is applied only
/// if that is the recorded app: the adapter samples focus separately, and a
/// switch in between must not put one app's label on another.
fn with_origin_name(
    app: Option<nagori_core::SourceApp>,
    origin: Option<nagori_core::SourceApp>,
) -> Option<nagori_core::SourceApp> {
    let Some(origin) = origin else {
        return app;
    };
    let Some(name) = origin.name else {
        return app;
    };
    if let Some(origin_app) = origin.bundle_id.as_deref() {
        let same_app = app
            .as_ref()
            .and_then(|app| app.bundle_id.as_deref())
            .is_some_and(|recorded| recorded.eq_ignore_ascii_case(origin_app));
        if !same_app {
            return app;
        }
    }
    let name = match app.as_ref().and_then(|app| app.name.as_deref()) {
        Some(app_name) => format!("{name} ({app_name})"),
        None => name,
    };
    Some(nagori_core::SourceApp {
        name: Some(name),
        ..app.unwrap_or(nagori_core::SourceApp {
            bundle_id: None,
            name: None,
            executable_path: None,
        })
    })
}

#[cfg(test)]
mod tests;
