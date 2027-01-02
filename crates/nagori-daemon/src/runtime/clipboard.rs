//! Runtime-wide serialisation of clipboard publishes and the synthetic pastes
//! that follow them.
//!
//! A "paste an entry" action is two side effects on shared OS state: write the
//! entry to the system clipboard, then synthesise ⌘/Ctrl+V into whichever app
//! now holds focus. The front-ends deliberately split them — the palette hides
//! its window, re-focuses the source app, and waits `paste_delay_ms` in
//! between — and several requests can be in flight at once (the IPC server
//! handles connections concurrently, and a hotkey press can land while an IPC
//! `PasteEntry` is mid-flight).
//!
//! Interleaved, those two side effects paste the wrong content: request A
//! publishes, request B publishes over it, then A synthesises the keystroke
//! and B's clip — possibly a secret — lands in A's target app. This module
//! makes the pair one serialised operation:
//!
//! * [`ClipboardLease`] is a process-wide mutual-exclusion token. Every
//!   clipboard write in the runtime goes through it, so no second publish can
//!   interleave between a publish and its paste.
//! * [`ClipboardPublish`] identifies the publish that a paste is allowed to
//!   act on. `paste_frontmost` refuses a token that is not the lease's most
//!   recent publish, so a front-end that copies under one lease and pastes
//!   under another cannot resurrect the interleaving the lease prevents.
//! * Right before the keystroke, the lease re-reads the OS clipboard sequence
//!   and confirms it is still the app's own write. That is the only way to
//!   catch the third writer the lease cannot lock out — the user copying in
//!   another app during the hide → re-focus → delay window.
//!
//! A failed check is not a fallback-to-paste-anyway: the copy already
//! happened, so the lease stops with [`PasteFailureReason::ClipboardChanged`]
//! and the user re-copies rather than having unknown content typed into their
//! editor.
//!
//! The hold is short and bounded: one clipboard write, at most
//! `paste_delay_ms` (capped at [`nagori_core::MAX_PASTE_DELAY_MS`], 1s) of
//! focus-handoff wait, and one synthesis call. Requests that arrive inside it
//! queue rather than racing — which is the point, and no worse than the
//! per-adapter clipboard mutex they already queued on.
//!
//! **Cancellation.** Dropping the lease has to mean "no side effect of mine is
//! still in flight", and an IPC handler future *is* dropped on peer disconnect
//! or the server deadline (`run_handler_bounded`). Database reads and adapter
//! preparation stay on that caller future, so cancellation during a Windows
//! image decode cannot publish stale content later. Only a
//! [`PreparedClipboardWrite`](nagori_platform::PreparedClipboardWrite) whose
//! next step touches the OS crosses into the task that owns the guard
//! ([`ClipboardLease::guarded`]). If the caller then goes away mid-write or
//! mid-keystroke, that task keeps the lease until the OS call returns, so the
//! next request cannot publish underneath either side effect.
//!
//! **What the sequence check cannot see.** Three windows stay open by
//! construction, and the check is documented as a mitigation rather than a
//! guarantee because of them:
//!
//! 1. No OS exposes an atomic write-and-return-sequence, so an adapter records
//!    the sequence a few instructions *after* its write lands (see
//!    `nagori_platform::SelfWriteTracker`). A foreign write inside that window
//!    is recorded as ours and the later check reports `Confirmed`.
//! 2. The probe and the keystroke are separate calls. The probe runs on the
//!    same task as the synthesis, immediately before it, so the gap is one
//!    `spawn_blocking` hop — but it is not zero.
//! 3. `CGEventPost` / `SendInput` only *post* the keystroke; the target app
//!    reads the clipboard when it processes it. The lease is therefore held a
//!    further [`PASTE_CONSUMPTION_GRACE`] so a queued publish cannot overwrite
//!    the clip in that gap — which shrinks it, since nothing acknowledges the
//!    read.
//!
//! What the check buys is moving the exposure out of the whole hide → refocus →
//! delay window (up to ~1s of wall clock, entirely under the user's fingers)
//! and into windows measured in instructions and milliseconds. The first race
//! is already accepted on the capture side; closing the third needs an OS
//! primitive that does not exist.

use std::collections::HashSet;
use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use nagori_core::{
    AppError, ClipboardContent, ClipboardEntry, ClipboardSequence, CombinePart, CombineSeparator,
    EntryFactory, EntryId, EntryRepository, MAX_COMBINED_COPY_ENTRIES, MAX_ENTRY_SIZE_BYTES,
    MAX_ENTRY_TEXT_WIRE_BYTES, PasteFailureReason, PasteFormat, RepresentationDataRef,
    RepresentationRole, Result, Sensitivity, StoredClipboardRepresentation, joins_as_text,
    json_escaped_len, select_representation,
};
use nagori_platform::{PreparedClipboardWrite, RestoreTarget, SelfWriteTracking};
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard, oneshot};

use crate::capture_loop::RESYNC_GAP_THRESHOLD;
use crate::ipc_handler::result_code;

use super::{NagoriRuntime, elapsed_ms};

/// How long the lease is held after the synthesis call returns.
///
/// `CGEventPost` / `SendInput` post the keystroke into the OS input stream;
/// the target app reads the clipboard whenever it processes that keystroke,
/// which is after the call returns. 60ms is the same settle the palette already
/// waits on the other side of the handoff (the empirical macOS value the Maccy
/// / Paste community reports, and enough for the Windows
/// `SetForegroundWindow` → IME path).
const PASTE_CONSUMPTION_GRACE: Duration = Duration::from_millis(60);

/// A publish with every database read already done, ready to hand to the
/// adapter. Adapter-specific preparation still runs in the caller after this
/// value is built; only its resulting OS-only write crosses into the guarded
/// task.
///
/// Storage preparation stays with the caller so a cancelled request stops
/// instead of finishing its queries long afterwards.
enum PreparedPublish {
    /// Preserve copy-back. An empty set means the entry has no stored
    /// representations (older history, or a synthesised `add_text` row), so the
    /// primary-only `write_entry` path applies.
    Preserve {
        entry: ClipboardEntry,
        representations: Vec<StoredClipboardRepresentation>,
    },
    /// `PlainText` copy-back: the plain fallback the capture pipeline normalised
    /// on insert.
    Plain(ClipboardEntry),
    /// Exactly one chosen representation, for the "paste as <format>" picker,
    /// with the owning entry's sensitivity so the adapter can mark a
    /// sensitive publish as concealed.
    Exact {
        representation: StoredClipboardRepresentation,
        sensitivity: Sensitivity,
    },
}

/// Process-wide serialiser for clipboard publishes. Cheap to clone — every
/// [`NagoriRuntime`] clone shares one ledger, which is what makes the
/// exclusion process-wide rather than per-handle.
#[derive(Debug, Clone, Default)]
pub(crate) struct ClipboardCoordinator {
    ledger: Arc<AsyncMutex<PublishLedger>>,
}

impl ClipboardCoordinator {
    /// Wait for the lease and hand out the ledger guard.
    async fn acquire(&self) -> OwnedMutexGuard<PublishLedger> {
        Arc::clone(&self.ledger).lock_owned().await
    }
}

/// The publish history the lease guards: monotonic counters of the leases
/// handed out and the publishes made. Only the identity of the newest lease /
/// publish matters, so neither counter needs to be persisted or bounded.
#[derive(Debug, Default)]
struct PublishLedger {
    leases: u64,
    generation: u64,
}

/// Identity of one clipboard publish, minted by the [`ClipboardLease`] method
/// that performed it and consumed by [`ClipboardLease::paste_frontmost`].
///
/// Carrying the identity in the type is what stops a "copy now, paste later"
/// front-end from pasting a clip it did not publish. The token names both the
/// lease that minted it and the publish within that lease, so neither a
/// superseding publish nor a re-acquired lease can authorise the keystroke —
/// the paste is refused instead of typing whatever the newest publish left on
/// the clipboard. (The lease half matters on its own: without it, dropping the
/// lease and taking a fresh one with no publish in between would leave the
/// stale token valid, and the front-end contract this type enforces is exactly
/// "one lease across both steps".)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub struct ClipboardPublish {
    lease: u64,
    generation: u64,
    /// Wall-clock instant immediately before the prepared OS write began.
    /// Used only for adapters whose sequence may lap across suspend/resume.
    write_started_at: SystemTime,
}

#[cfg(test)]
impl ClipboardPublish {
    pub(super) fn with_write_started_at(mut self, write_started_at: SystemTime) -> Self {
        self.write_started_at = write_started_at;
        self
    }
}

/// An exclusive hold on the system clipboard for the duration of one
/// publish-then-paste operation.
///
/// Obtained from [`NagoriRuntime::clipboard_lease`] and released on drop. Hold
/// it across the *whole* operation — including a front-end's window hide,
/// focus restore, and paste delay — so nothing else in the process can publish
/// in the gap. Every other clipboard entry point in the runtime takes the same
/// lease for the length of its own publish, so a caller that only needs a copy
/// does not have to reach for this type.
pub struct ClipboardLease {
    runtime: NagoriRuntime,
    /// Identity of this lease, stamped into every [`ClipboardPublish`] it
    /// mints.
    lease: u64,
    /// The held guard. `None` only while an OS-side step owns it on its own
    /// task (see [`Self::guarded`]) and after a step's task died with it — a
    /// lost guard fails every later step closed rather than proceeding
    /// unserialised.
    ledger: Option<OwnedMutexGuard<PublishLedger>>,
    /// Asked right before each publish whether it may still go ahead; set by
    /// [`Self::require_before_publish`].
    publish_check: Option<Box<dyn Fn() -> Result<()> + Send + Sync>>,
    /// See [`Self::expect_content`].
    expected_content: Option<String>,
}

impl std::fmt::Debug for ClipboardLease {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClipboardLease")
            .field("lease", &self.lease)
            .field("held", &self.ledger.is_some())
            .field("publish_check", &self.publish_check.is_some())
            .finish_non_exhaustive()
    }
}

/// What the pre-paste re-read of the OS clipboard could establish.
#[derive(Debug, Clone, PartialEq, Eq)]
enum PublishVerification {
    /// The clipboard still holds this process's most recent write, at this
    /// sequence. The adapter compares it again right before the keystroke.
    Confirmed(ClipboardSequence),
    /// Something else wrote to the clipboard after the publish.
    Changed,
    /// The adapter's counter may have lapped while the host was paused, so an
    /// equality match can no longer prove that this is still our clip.
    PossibleHostPause,
    /// The host can normally answer, but this probe failed. Treated as a
    /// refusal rather than as `Unverifiable`: a clipboard too wedged to report
    /// its sequence is exactly where an unnoticed foreign write is plausible.
    ProbeFailed,
    /// The host cannot answer the question at all — no clipboard reader is
    /// wired, or the adapter does not track its own writes (see
    /// `ClipboardReader::self_write_tracking`).
    Unverifiable,
}

impl ClipboardLease {
    /// Have every later publish on this lease ask `check` whether it may still
    /// go ahead, as the last step before the clipboard write — after the
    /// entry has been read from storage and the write prepared, which can take
    /// a while for a large image.
    ///
    /// A front-end whose own state can make the copy unwanted while it is
    /// being prepared (the desktop palette being dismissed, so the user may
    /// have copied something else since) passes that check here; an `Err`
    /// stops the publish without touching the clipboard and is returned as is.
    pub fn require_before_publish(
        &mut self,
        check: impl Fn() -> Result<()> + Send + Sync + 'static,
    ) {
        self.publish_check = Some(Box::new(check));
    }

    /// Have every later copy of an entry on this lease refuse with
    /// [`AppError::EntriesChanged`] unless the entry still has the body
    /// `content_hash` names; `None` takes whatever the entry holds.
    ///
    /// For a front-end that shows the entry before it is picked: an edit that
    /// lands in between must not put another text on the clipboard than the
    /// one on screen.
    pub fn expect_content(&mut self, content_hash: Option<String>) {
        self.expected_content = content_hash;
    }

    fn check_before_publish(&self) -> Result<()> {
        self.publish_check.as_ref().map_or(Ok(()), |check| check())
    }

    /// Copy an entry back to the clipboard, re-offering every stored
    /// representation ([`PasteFormat::Preserve`]) or just its plain text.
    ///
    /// See [`NagoriRuntime::copy_entry_with_format`] for the representation
    /// contract; the difference here is only that the publish is recorded on
    /// the lease so a paste can prove it is acting on this clip.
    pub async fn copy_entry_with_format(
        &mut self,
        id: EntryId,
        format: PasteFormat,
    ) -> Result<ClipboardPublish> {
        // Prepare (every database read) in the caller, where a cancelled
        // request simply stops. Only the adapter call crosses onto the guarded
        // task, so what survives a cancellation is one clipboard write already
        // under way — never a request that times out mid-query and publishes
        // over the user's clipboard much later.
        let prepared = self
            .runtime
            .prepare_entry_publish(id, format, self.expected_content.as_deref())
            .await?;
        let write = self.runtime.prepare_clipboard_write(prepared).await?;
        self.check_before_publish()?;
        let write_started_at = SystemTime::now();
        self.guarded(move |_, _| write.publish()).await?;
        let publish = self.record_publish(write_started_at)?;
        self.runtime.record_reuse(id).await;
        Ok(publish)
    }

    /// Publish exactly one stored representation of an entry, with no fallback
    /// to its primary content. See
    /// [`NagoriRuntime::copy_entry_representation`].
    pub async fn copy_entry_representation(
        &mut self,
        id: EntryId,
        mime: &str,
    ) -> Result<ClipboardPublish> {
        let prepared = self
            .runtime
            .prepare_representation_publish(id, mime, self.expected_content.as_deref())
            .await?;
        let write = self.runtime.prepare_clipboard_write(prepared).await?;
        self.check_before_publish()?;
        let write_started_at = SystemTime::now();
        self.guarded(move |_, _| write.publish()).await?;
        let publish = self.record_publish(write_started_at)?;
        self.runtime.record_reuse(id).await;
        Ok(publish)
    }

    /// Join the text of several entries into one clip and publish it,
    /// returning the publish and the id of the entry stored for the joined
    /// text. See [`NagoriRuntime::copy_entries_combined`] for the admission
    /// rules.
    pub async fn copy_entries_combined(
        &mut self,
        parts: &[CombinePart],
        separator: CombineSeparator,
    ) -> Result<(ClipboardPublish, EntryId)> {
        let combined = self.runtime.build_combined_copy(parts, separator).await?;
        // Classify and admit the joined text before writing anything, so a
        // policy that refuses it leaves both the clipboard and the history
        // untouched. The clone is bounded by `MAX_ENTRY_SIZE_BYTES`
        // (`build_combined_copy` refuses anything larger), so it costs one
        // buffer, not one per selected entry.
        let entry = self.runtime.prepare_text_entry(combined).await?;
        refuse_blocked(&entry)?;
        // Publish the classified entry — its body as the secret policy left it
        // (redacted under `StoreRedacted`) and its sensitivity for the
        // adapter's concealed marker — exactly as copying it back from the
        // history would, never the raw join: two harmless halves can join into
        // a secret.
        let write = self
            .runtime
            .prepare_clipboard_write(PreparedPublish::Preserve {
                entry: entry.clone(),
                representations: Vec::new(),
            })
            .await?;
        // Store only after the write landed: the publish check runs right
        // before writing, and a copy or paste dropped there (the palette
        // dismissed meanwhile) must not leave the joined text in the history.
        self.check_before_publish()?;
        let write_started_at = SystemTime::now();
        self.guarded(move |_, _| write.publish()).await?;
        let publish = self.record_publish(write_started_at)?;
        let id = self.runtime.insert_prepared(entry).await?;
        self.runtime.record_reuse(id).await;
        Ok((publish, id))
    }

    /// Publish text that is not a history entry, such as a quick-action
    /// result, as plain text.
    ///
    /// Nothing is stored: the write goes through the adapter like every
    /// copy-back, so the capture loop recognises it as the app's own write and
    /// skips it (on adapters that track self-writes; see
    /// `nagori_platform::SelfWriteTracker`). Keeping a result in the history
    /// stays an explicit, separate action.
    ///
    /// The text is published as it is, since the user asked for exactly this
    /// text. What the capture policy would mask or refuse gets the adapter's
    /// "do not record" marker, as a sensitive entry does.
    pub async fn publish_text(&mut self, text: String) -> Result<ClipboardPublish> {
        self.publish_one_off(text, None).await
    }

    /// [`Self::publish_text`] for a part the user selected in `source`.
    ///
    /// The marker is also set when `source` as a whole needs it: a password
    /// copied out of `password=…` no longer looks like one by itself.
    pub async fn publish_selection(
        &mut self,
        text: String,
        source: String,
    ) -> Result<ClipboardPublish> {
        self.publish_one_off(text, Some(source)).await
    }

    async fn publish_one_off(
        &mut self,
        text: String,
        selected_from: Option<String>,
    ) -> Result<ClipboardPublish> {
        if text.is_empty() {
            return Err(AppError::InvalidInput("nothing to copy".to_owned()));
        }
        if text.len() > MAX_ENTRY_SIZE_BYTES {
            return Err(AppError::InvalidInput(format!(
                "text exceeds the {MAX_ENTRY_SIZE_BYTES}-byte clipboard limit"
            )));
        }
        let mut entry = EntryFactory::from_text(text);
        entry.sensitivity = self.runtime.one_off_sensitivity(&entry).await;
        if let Some(source) = selected_from
            && !nagori_platform::conceals_copy_back(entry.sensitivity)
        {
            let source = EntryFactory::from_text(source);
            entry.sensitivity = self.runtime.one_off_sensitivity(&source).await;
        }
        let write = self
            .runtime
            .prepare_clipboard_write(PreparedPublish::Plain(entry))
            .await?;
        self.check_before_publish()?;
        let write_started_at = SystemTime::now();
        self.guarded(move |_, _| write.publish()).await?;
        self.record_publish(write_started_at)
    }

    /// Synthesise the paste keystroke for `publish`.
    ///
    /// Refuses — without synthesising anything — when the clip `publish`
    /// identifies is no longer what the OS would paste, either because a later
    /// publish superseded it or because the OS clipboard moved on under an
    /// external writer. The copy has already landed in that case, so the
    /// caller surfaces "the clipboard changed, nothing was pasted" and the
    /// user re-copies; typing the new owner's content into their app is the
    /// one outcome this must never produce.
    pub async fn paste_frontmost(&mut self, publish: ClipboardPublish) -> Result<()> {
        self.paste_frontmost_into(publish, None).await
    }

    /// [`Self::paste_frontmost`] into `target`: the window focus was handed
    /// back to before the paste.
    ///
    /// A front-end that restores focus and then waits before pasting cannot
    /// stop the user (or another app) from moving focus during the wait, and
    /// the keystroke goes to whatever is in front. The adapter compares
    /// `target` with the foreground inside the synthesis call itself, after
    /// every await on this path, and refuses with
    /// [`PasteFailureReason::PreviousAppLost`] when focus has moved on; the
    /// copy has already landed, so the user can paste manually.
    pub async fn paste_frontmost_into(
        &mut self,
        publish: ClipboardPublish,
        target: Option<RestoreTarget>,
    ) -> Result<()> {
        self.paste_frontmost_into_checked(publish, target, || Ok(()))
            .await
    }

    /// [`Self::paste_frontmost_into`] that also asks `precheck` whether the
    /// paste may still go ahead, as the last step before the adapter call —
    /// after the clipboard probe and every other await on this path.
    ///
    /// A front-end whose own state can make the keystroke wrong while the
    /// paste is in flight (the desktop palette being shown again, so it would
    /// take the keys) passes that check here; an `Err` stops the paste without
    /// synthesising anything and is returned as is.
    pub async fn paste_frontmost_into_checked(
        &mut self,
        publish: ClipboardPublish,
        target: Option<RestoreTarget>,
        precheck: impl FnOnce() -> Result<()> + Send + 'static,
    ) -> Result<()> {
        // Same completion-event wrap as `NagoriRuntime::paste_entry`: the
        // palette drives synthesis through here after its own copy step, and
        // ARCHITECTURE.md's grep recipes need a success signal too.
        // `result_code` collapses to a static label, so the event never
        // carries clipboard content. `ok` means the keystroke was posted; the
        // OS does not report whether the target received it.
        let started = Instant::now();
        let result = self.paste_frontmost_inner(publish, target, precheck).await;
        tracing::debug!(
            result_code = result_code(&result),
            elapsed_ms = elapsed_ms(started),
            "paste_frontmost"
        );
        result
    }

    async fn paste_frontmost_inner(
        &mut self,
        publish: ClipboardPublish,
        target: Option<RestoreTarget>,
        precheck: impl FnOnce() -> Result<()> + Send + 'static,
    ) -> Result<()> {
        let ledger = self.held()?;
        if publish.lease != self.lease || publish.generation != ledger.generation {
            return Err(clipboard_changed(
                "this copy is no longer the clipboard's most recent publish; nothing was pasted",
            ));
        }
        self.guarded(move |runtime, mut caller| async move {
            // Verify inside the task that owns the lease, immediately before
            // the adapter call, so the probe and the keystroke sit as close
            // together as the platform API allows.
            let verified = match runtime.verify_own_publish(publish.write_started_at).await {
                PublishVerification::Changed => {
                    return Err(clipboard_changed(
                        "the system clipboard changed after the copy; nothing was pasted",
                    ));
                }
                PublishVerification::ProbeFailed => {
                    // Fail closed on a host that *can* answer but didn't: a
                    // wedged clipboard is exactly the state where an unnoticed
                    // foreign write is plausible, and the copy has already
                    // landed, so "copy again" costs the user far less than
                    // typing someone else's clip. Reuses the
                    // `ClipboardChanged` classification — its hint tells the
                    // user to re-copy, which is right either way, where "paste
                    // manually" would not be.
                    return Err(clipboard_changed(
                        "could not verify that the clipboard still holds this copy; nothing was \
                         pasted",
                    ));
                }
                PublishVerification::PossibleHostPause => {
                    return Err(clipboard_changed(
                        "the paste request crossed a possible sleep/wake gap; nothing was pasted",
                    ));
                }
                PublishVerification::Confirmed(sequence) => Some(sequence),
                PublishVerification::Unverifiable => None,
            };
            // The probe is an await, so the request can go away during it.
            // Nothing has been synthesised yet, and the window that was in
            // front when the request arrived may not be in front now — so stop
            // rather than type into whatever holds focus. (The write step needs
            // no such check: its side effect is the first thing it does.)
            if !caller.still_waiting() {
                return Err(AppError::Paste {
                    reason: PasteFailureReason::Unknown,
                    message: "the paste request was abandoned before the keystroke was \
                              synthesised"
                        .to_owned(),
                });
            }
            precheck()?;
            // The adapter still initialises input synthesis and asks the OS
            // about the grant and the frontmost app before the first key
            // event; hand it the verified sequence so a copy made by another
            // app meanwhile stops the paste there too.
            let outcome = runtime
                .paste
                .paste_frontmost_checked(target.as_ref(), verified.as_ref())
                .await
                .and_then(ensure_pasted);
            // Keep the lease a beat past the synthesis call, *whatever* it
            // returned. `CGEventPost` / `SendInput` only post the keystroke —
            // the target app reads the clipboard when it gets round to
            // processing it — and a synthesis that fails part-way (a released
            // modifier, a partially inserted `SendInput` batch) may already
            // have posted enough to trigger a paste. Releasing the lease the
            // instant the call returns would let a queued publish overwrite the
            // clip before it is read. This does not close that window —
            // nothing acknowledges the read — it keeps the queue out of its
            // first `PASTE_CONSUMPTION_GRACE`.
            tokio::time::sleep(PASTE_CONSUMPTION_GRACE).await;
            outcome
        })
        .await
    }

    /// Stamp a completed publish and hand back its identity.
    fn record_publish(&mut self, write_started_at: SystemTime) -> Result<ClipboardPublish> {
        let lease = self.lease;
        let ledger = self.held_mut()?;
        // Wrapping is unreachable in practice (one publish per user action)
        // and harmless if reached: only equality against the newest token
        // matters, and a stale token would have to survive 2^64 publishes to
        // collide.
        ledger.generation = ledger.generation.wrapping_add(1);
        Ok(ClipboardPublish {
            lease,
            generation: ledger.generation,
            write_started_at,
        })
    }

    /// Run one OS-side step on a task that owns the lease guard.
    ///
    /// The caller's future may be dropped at any await point — an IPC handler
    /// is cancelled on peer disconnect and on the server deadline — while the
    /// step it is awaiting has already handed uncancellable work to the
    /// blocking pool. Owning the guard on the step's own task is what keeps
    /// "the lease is held" and "my side effect is still in flight" the same
    /// statement: if the caller goes away, the guard travels to the task and is
    /// released only once the OS call returns, so the next request cannot
    /// publish underneath it.
    async fn guarded<T, F, Fut>(&mut self, step: F) -> Result<T>
    where
        F: FnOnce(NagoriRuntime, CallerWaiting) -> Fut + Send + 'static,
        Fut: Future<Output = Result<T>> + Send,
        T: Send + 'static,
    {
        let guard = self.ledger.take().ok_or_else(lost_lease)?;
        let runtime = self.runtime.clone();
        let (tx, rx) = oneshot::channel();
        // `alive` is dropped with this future — including when the caller is
        // cancelled — which is how the step learns its request went away. Held
        // explicitly until after the step has reported back.
        let (alive, waiting) = CallerWaiting::new();
        tokio::spawn(async move {
            let outcome = step(runtime, waiting).await;
            // A closed receiver means the caller was dropped; the guard then
            // falls out of scope here — after the step finished, never during
            // it.
            drop(tx.send((guard, outcome)));
        });
        let received = rx.await;
        drop(alive);
        let (guard, outcome) = received.map_err(|_| lost_lease())?;
        self.ledger = Some(guard);
        outcome
    }

    fn held(&self) -> Result<&PublishLedger> {
        self.ledger.as_deref().ok_or_else(lost_lease)
    }

    fn held_mut(&mut self) -> Result<&mut PublishLedger> {
        self.ledger.as_deref_mut().ok_or_else(lost_lease)
    }
}

impl NagoriRuntime {
    /// Take the process-wide clipboard lease, waiting for any publish-then-
    /// paste operation already in flight.
    ///
    /// Front-ends that split the copy from the paste (the palette hides its
    /// window and restores focus in between) must hold one lease across both
    /// steps. Callers that only copy can use the convenience methods on
    /// [`NagoriRuntime`], which take and release the lease themselves.
    pub async fn clipboard_lease(&self) -> ClipboardLease {
        let mut ledger = self.clipboard_coordinator.acquire().await;
        ledger.leases = ledger.leases.wrapping_add(1);
        let lease = ledger.leases;
        ClipboardLease {
            runtime: self.clone(),
            lease,
            ledger: Some(ledger),
            publish_check: None,
            expected_content: None,
        }
    }

    /// Read everything a format copy-back needs out of storage, leaving only
    /// the adapter call. Only reachable under a held lease, via
    /// [`ClipboardLease::copy_entry_with_format`].
    async fn prepare_entry_publish(
        &self,
        id: EntryId,
        format: PasteFormat,
        expected_content: Option<&str>,
    ) -> Result<PreparedPublish> {
        let (mut entry, representations) =
            self.load_publishable_entry(id, expected_content).await?;
        hydrate_image(&mut entry, &representations);
        match format {
            // Re-offer every stored representation so a receiver that
            // understands HTML / RTF / image bytes can pick the richest
            // representation the source originally advertised, while a
            // plain-text target still finds the matching `text/plain`
            // fallback. Adapters whose
            // `clipboard_multi_representation_write` capability is
            // `Unsupported` (e.g. `MemoryClipboard`, or any host adapter not
            // built into this binary) inherit the trait's default impl, which
            // delegates to `write_entry`.
            PasteFormat::Preserve => Ok(PreparedPublish::Preserve {
                entry,
                representations,
            }),
            PasteFormat::PlainText => Ok(PreparedPublish::Plain(entry)),
        }
    }

    /// Resolve a requested MIME to the single representation to publish. Only
    /// reachable under a held lease, via
    /// [`ClipboardLease::copy_entry_representation`].
    async fn prepare_representation_publish(
        &self,
        id: EntryId,
        mime: &str,
        expected_content: Option<&str>,
    ) -> Result<PreparedPublish> {
        let (entry, representations) = self.load_publishable_entry(id, expected_content).await?;
        let representation = select_representation(&representations, mime).ok_or_else(|| {
            // Deliberately MIME- and payload-free: the error reaches the UI
            // toast, and the requested format is the only safe detail.
            AppError::InvalidInput(
                "the requested clipboard format is not available for this entry".to_owned(),
            )
        })?;
        Ok(PreparedPublish::Exact {
            representation: representation.clone(),
            sensitivity: entry.sensitivity,
        })
    }

    /// Complete adapter-specific, non-OS preparation for one publish.
    ///
    /// This stays on the caller future, alongside the database reads above,
    /// so cancellation during an image decode cannot later overwrite the
    /// clipboard. Only the returned OS write crosses into the guarded task.
    async fn prepare_clipboard_write(
        &self,
        prepared: PreparedPublish,
    ) -> Result<PreparedClipboardWrite> {
        match prepared {
            PreparedPublish::Preserve {
                entry,
                representations,
            } => {
                if representations.is_empty() {
                    Arc::clone(&self.clipboard).prepare_entry(entry).await
                } else {
                    Arc::clone(&self.clipboard)
                        .prepare_representations(entry, representations)
                        .await
                }
            }
            PreparedPublish::Plain(entry) => Arc::clone(&self.clipboard).prepare_plain(entry).await,
            PreparedPublish::Exact {
                representation,
                sensitivity,
            } => {
                Arc::clone(&self.clipboard)
                    .prepare_representation_exact(representation, sensitivity)
                    .await
            }
        }
    }

    /// Load an entry and its representations for a copy-back: refused if
    /// `Blocked`, or if its body is not the one `expected_content` names.
    ///
    /// Both come from one read, so an edit landing meanwhile can neither mix
    /// two bodies nor offer a secret one under the old body's sensitivity.
    async fn load_publishable_entry(
        &self,
        id: EntryId,
        expected_content: Option<&str>,
    ) -> Result<(ClipboardEntry, Vec<StoredClipboardRepresentation>)> {
        let (entry, representations) = self
            .store
            .get_with_representations(id)
            .await?
            .ok_or(AppError::NotFound)?;
        refuse_blocked(&entry)?;
        if expected_content.is_some_and(|hash| hash != entry.metadata.content_hash.value) {
            return Err(AppError::EntriesChanged);
        }
        Ok((entry, representations))
    }

    /// Record that an entry was re-used, so the ranker reflects the copy-back.
    ///
    /// The ranker scores by `metadata.use_count` (see nagori-search), so
    /// bumping it changes which results win.
    ///
    /// Runs after the clipboard write has landed, so a failure here only costs
    /// the ranking signal: it is logged and swallowed rather than turning a
    /// copy that succeeded into an error, which would also stop the paste that
    /// follows it. The entry being deleted meanwhile is the common cause. The
    /// log line carries the error only, never the entry's content.
    async fn record_reuse(&self, id: EntryId) {
        let store = self.store.clone();
        let counted = self
            .change_entries(async move { store.increment_use_count(id).await })
            .await;
        if let Err(err) = counted {
            tracing::warn!(error = %err, "use_count_update_failed");
        }
    }

    /// Whether the OS clipboard still holds this process's most recent write.
    ///
    /// Answerable only where a reader is wired *and* the adapter records its
    /// own writes against a native sequence; see
    /// `ClipboardReader::self_write_tracking`. A host that cannot answer at
    /// all reports [`PublishVerification::Unverifiable`] and pastes as before;
    /// a host that can normally answer but whose probe failed reports
    /// [`PublishVerification::ProbeFailed`], which the paste path refuses.
    /// macOS additionally refuses a publish old enough to have crossed the
    /// capture loop's host-pause threshold because `changeCount` may lap over
    /// sleep and collide with the recorded self-write sequence. A backwards
    /// wall-clock step is refused there too because the age is unknowable.
    ///
    /// `Confirmed` means "no write landed since the sequence the adapter
    /// recorded for its own write" — which is not quite "the clipboard holds my
    /// clip", because that recording is not atomic with the write itself. See
    /// the module docs for the instruction-level window that leaves open, and
    /// why it is the best the platform APIs allow.
    async fn verify_own_publish(&self, write_started_at: SystemTime) -> PublishVerification {
        let Some(reader) = self.clipboard_reader.as_ref() else {
            return PublishVerification::Unverifiable;
        };
        let tracking = reader.self_write_tracking();
        if tracking == SelfWriteTracking::Untracked {
            return PublishVerification::Unverifiable;
        }
        match reader.current_sequence().await {
            Ok(sequence) => {
                // Sample after the async probe. If the host slept while that
                // probe was in flight, a pre-probe timestamp could incorrectly
                // authorise a lapped post-wake changeCount.
                if tracking == SelfWriteTracking::MayLapAfterHostPause {
                    match SystemTime::now().duration_since(write_started_at) {
                        Ok(age) if age >= RESYNC_GAP_THRESHOLD => {
                            tracing::warn!(age_secs = age.as_secs(), "clipboard_publish_wake_gap");
                            return PublishVerification::PossibleHostPause;
                        }
                        // A backwards wall-clock step makes the publish's age
                        // unknowable. Fail closed on a lapping sequence rather
                        // than treating it as the freshest possible token.
                        Err(err) => {
                            tracing::warn!(error = %err, "clipboard_publish_clock_rollback");
                            return PublishVerification::PossibleHostPause;
                        }
                        Ok(_) => {}
                    }
                }
                if reader.matches_self_write(&sequence) {
                    PublishVerification::Confirmed(sequence)
                } else {
                    PublishVerification::Changed
                }
            }
            Err(err) => {
                tracing::warn!(error = %err, "clipboard_publish_verify_failed");
                PublishVerification::ProbeFailed
            }
        }
    }

    /// Build the single joined buffer a combined copy publishes.
    ///
    /// Bounded on three axes *before* anything is written: the de-duplicated
    /// selection may not exceed [`MAX_COMBINED_COPY_ENTRIES`], the joined text
    /// may not exceed [`MAX_ENTRY_SIZE_BYTES`], and each body is
    /// appended to one buffer instead of being collected into a `Vec<String>`
    /// and joined afterwards. Reading N bodies into a vector and joining them
    /// allocated the selection twice over, so a large multi-selection of
    /// maximum-size entries reserved hundreds of megabytes only to fail the
    /// same limit at the end.
    ///
    /// Every part is taken or the join is refused with
    /// [`AppError::EntriesChanged`]; see [`Self::walk_combined`].
    async fn build_combined_copy(
        &self,
        parts: &[CombinePart],
        separator: CombineSeparator,
    ) -> Result<String> {
        let budget = MAX_ENTRY_SIZE_BYTES;
        let mut combined = String::new();
        let mut size = JoinSize::default();
        self.walk_combined(parts, separator, |separator, text| {
            // `InvalidInput` rather than the `Policy` that `add_text`
            // raises for the same ceiling: this is the user's selection
            // being too large, and a byte count is safe to show, so the
            // palette can say what to do about it instead of the generic
            // "blocked by policy".
            match size.grow(separator, text, budget) {
                JoinFit::OverBudget => Err(AppError::InvalidInput(format!(
                    "the selected entries join to more than the {budget}-byte entry limit; \
                         select fewer entries"
                ))),
                JoinFit::OverTransport => Err(AppError::InvalidInput(format!(
                    "the selected entries join to more than the \
                         {MAX_ENTRY_TEXT_WIRE_BYTES}-byte transport limit once JSON-escaped; \
                         select fewer entries"
                ))),
                JoinFit::Fits => {
                    combined.push_str(separator);
                    combined.push_str(text);
                    Ok(())
                }
            }
        })
        .await?;
        Ok(combined)
    }

    /// What a combined copy of `parts` would produce, without writing anything:
    /// the joined text (at most [`COMBINED_PREVIEW_MAX_CHARS`] characters,
    /// with line breaks and indentation as stored), how many entries the join
    /// takes, and whether the join would be refused for size. Shares the admission rules and the walk with
    /// [`Self::build_combined_copy`], so the preview never shows a join the
    /// copy would not make.
    pub async fn preview_entries_combined(
        &self,
        parts: &[CombinePart],
        separator: CombineSeparator,
    ) -> Result<CombinedPreview> {
        let budget = MAX_ENTRY_SIZE_BYTES;
        let mut joined = String::new();
        let mut size = JoinSize::default();
        let mut over_limit = false;
        let included = self
            .walk_combined(parts, separator, |separator, text| {
                if over_limit {
                    return Ok(());
                }
                if matches!(size.grow(separator, text, budget), JoinFit::Fits) {
                    joined.push_str(separator);
                    joined.push_str(text);
                } else {
                    over_limit = true;
                }
                Ok(())
            })
            .await?;
        let mut preview = CombinedPreview {
            included,
            over_limit,
            ..CombinedPreview::default()
        };
        if over_limit {
            return Ok(preview);
        }
        // Two harmless bodies can join into a secret, so the join goes through
        // the copy's own policy check (refused where the copy would be, with
        // nothing recorded) and is shown redacted wherever it is sensitive —
        // also under `StoreFull`, which copies the raw body.
        let classified = self
            .classify_text_entry(joined, super::entries::PolicyAudit::Skip)
            .await?;
        let shown = classified.display_text();
        preview.text = shown.chars().take(COMBINED_PREVIEW_MAX_CHARS).collect();
        preview.truncated = shown.chars().nth(COMBINED_PREVIEW_MAX_CHARS).is_some();
        Ok(preview)
    }

    /// Walk a combined selection in order: collapse duplicate ids, refuse a
    /// selection over [`MAX_COMBINED_COPY_ENTRIES`] before any body is read,
    /// and hand each body to `append` with the separator that goes before it
    /// (empty for the first). Returns how many bodies were handed over.
    ///
    /// The caller names only entries it expects in the join, as it read them.
    /// One that was deleted, turned sensitive or was edited since stops the
    /// walk with [`AppError::EntriesChanged`]: leaving it out, or taking its
    /// new body, would put something else on the clipboard than the user
    /// picked.
    async fn walk_combined(
        &self,
        parts: &[CombinePart],
        separator: CombineSeparator,
        mut append: impl FnMut(&str, &str) -> Result<()>,
    ) -> Result<usize> {
        if parts.is_empty() {
            return Err(AppError::InvalidInput("no entries selected".to_owned()));
        }
        // De-duplicate before counting so a selection that repeats an id (a
        // stale UI set, a hand-built request) neither doubles the body nor
        // eats into the entry budget twice. Cap the count *before* the first
        // body is read, so an over-large selection costs one pass over the
        // ids instead of N reads of up to `MAX_ENTRY_SIZE_BYTES` each. The
        // capacities are bounded by the cap rather than by `parts.len()` so
        // the caller cannot make the daemon reserve for a selection it is
        // about to refuse.
        let capacity = parts.len().min(MAX_COMBINED_COPY_ENTRIES + 1);
        let mut seen = HashSet::with_capacity(capacity);
        let mut unique = Vec::with_capacity(capacity);
        for part in parts {
            if seen.insert(part.id) {
                unique.push(part);
                if unique.len() > MAX_COMBINED_COPY_ENTRIES {
                    return Err(AppError::InvalidInput(format!(
                        "combined copy accepts at most {MAX_COMBINED_COPY_ENTRIES} entries"
                    )));
                }
            }
        }
        for (index, part) in unique.iter().enumerate() {
            let entry = self
                .store
                .get(part.id)
                .await?
                .ok_or(AppError::EntriesChanged)?;
            if entry.metadata.content_hash.value != part.content_hash {
                return Err(AppError::EntriesChanged);
            }
            // Checked here whatever the caller believed: only `Public` /
            // `Unknown` text may be joined into the clipboard without an
            // explicit opt-in, or a bulk copy would silently carry a body the
            // single-row path shows as a masked preview only.
            let text = joinable_text(&entry).ok_or(AppError::EntriesChanged)?;
            append(if index == 0 { "" } else { separator.as_str() }, text)?;
        }
        Ok(unique.len())
    }
}

/// Put the bytes of an image back into its entry, which is stored without
/// them: they live in the primary representation, and the platform writer
/// needs them.
fn hydrate_image(entry: &mut ClipboardEntry, representations: &[StoredClipboardRepresentation]) {
    let ClipboardContent::Image(image) = &mut entry.content else {
        return;
    };
    if image.pending_bytes.is_some() {
        return;
    }
    let primary = representations
        .iter()
        .filter(|representation| representation.role == RepresentationRole::Primary)
        .find_map(|representation| match &representation.data {
            RepresentationDataRef::DatabaseBlob(bytes) => Some((bytes, &representation.mime_type)),
            _ => None,
        });
    if let Some((bytes, mime)) = primary {
        image.pending_bytes = Some(bytes.clone());
        image.mime_type.get_or_insert_with(|| mime.clone());
    }
}

/// How many characters of the joined text a combined preview carries.
pub const COMBINED_PREVIEW_MAX_CHARS: usize = 4_000;

/// What [`NagoriRuntime::preview_entries_combined`] reports.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CombinedPreview {
    /// The start of the joined text, as the copy would write it.
    pub text: String,
    /// The joined text goes on past `text`.
    pub truncated: bool,
    /// Entries the join takes.
    pub included: usize,
    /// The join would exceed the entry or transport limit, so a copy or
    /// paste of it would be refused.
    pub over_limit: bool,
}

/// The running size of a join against the entry budget and the transport
/// ceiling the joined text occupies once JSON-escaped.
#[derive(Default)]
struct JoinSize {
    raw: usize,
    escaped: usize,
}

enum JoinFit {
    Fits,
    OverBudget,
    OverTransport,
}

impl JoinSize {
    /// Grow by `separator` + `text` if the result still fits both limits.
    fn grow(&mut self, separator: &str, text: &str, budget: usize) -> JoinFit {
        let raw = self
            .raw
            .checked_add(separator.len())
            .and_then(|len| len.checked_add(text.len()));
        if raw.is_none_or(|len| len > budget) {
            return JoinFit::OverBudget;
        }
        let escaped = self
            .escaped
            .checked_add(json_escaped_len(separator))
            .and_then(|len| len.checked_add(json_escaped_len(text)));
        if escaped.is_none_or(|len| len > MAX_ENTRY_TEXT_WIRE_BYTES) {
            return JoinFit::OverTransport;
        }
        self.raw = raw.unwrap_or(self.raw);
        self.escaped = escaped.unwrap_or(self.escaped);
        JoinFit::Fits
    }
}

/// The plain body a combined copy can append for this entry, borrowed from the
/// entry so the join never clones a body it may end up refusing. `None` for
/// what a join never takes (see [`joins_as_text`]).
const fn joinable_text(entry: &ClipboardEntry) -> Option<&str> {
    if !joins_as_text(entry.content_kind(), entry.sensitivity) {
        return None;
    }
    match &entry.content {
        ClipboardContent::Text(text) => Some(text.text.as_str()),
        ClipboardContent::Url(url) => Some(url.raw.as_str()),
        ClipboardContent::Code(code) => Some(code.text.as_str()),
        ClipboardContent::RichText(rich) => Some(rich.plain_text.as_str()),
        _ => None,
    }
}

/// Refuse a copy-back of a `Blocked` entry, on every publish path.
fn refuse_blocked(entry: &ClipboardEntry) -> Result<()> {
    if matches!(entry.sensitivity, Sensitivity::Blocked) {
        return Err(AppError::Policy(
            "blocked entries cannot be copied".to_owned(),
        ));
    }
    Ok(())
}

/// A guarded step's link back to the request that started it.
///
/// The step runs on its own task so a cancelled caller cannot release the lease
/// mid-side-effect, which also means the step keeps running when nobody is
/// waiting for it any more. A step with a decision point *before* its side
/// effect — the paste probes the clipboard before synthesising — asks here
/// whether it should still go ahead.
struct CallerWaiting(oneshot::Receiver<()>);

impl CallerWaiting {
    /// The sentinel the caller holds, and the handle the step polls.
    fn new() -> (oneshot::Sender<()>, Self) {
        let (tx, rx) = oneshot::channel();
        (tx, Self(rx))
    }

    /// Whether the request that started this step is still waiting for it.
    fn still_waiting(&mut self) -> bool {
        !matches!(self.0.try_recv(), Err(oneshot::error::TryRecvError::Closed))
    }
}

/// The lease guard went missing: a step's task died holding it (a panic in the
/// clipboard adapter, or a runtime shutting down under it). Every later step on
/// that lease fails with this rather than proceeding unserialised.
fn lost_lease() -> AppError {
    AppError::Platform("the clipboard lease was lost by a failed clipboard task".to_owned())
}

/// The paste-refused error, classified so the UI can say "the clipboard
/// changed" instead of the generic "auto-paste failed — paste manually" hint
/// (which would tell the user to paste the *new* owner's content).
fn clipboard_changed(message: &str) -> AppError {
    AppError::Paste {
        reason: PasteFailureReason::ClipboardChanged,
        message: message.to_owned(),
    }
}

/// Convert a `PasteResult` into an explicit success/failure.
///
/// `PasteController::paste_frontmost` reports OS-level outcomes via
/// `PasteResult { pasted, message }` and historically the daemon discarded
/// `pasted == false` as success. That hid both the unsupported-platform
/// branch (Noop on Linux/Windows) and any future "we tried but the OS
/// blocked it" path. We now treat `pasted=false` as a real failure and
/// promote `message` to the error so it surfaces in IPC / Tauri responses.
fn ensure_pasted(result: nagori_platform::PasteResult) -> Result<()> {
    if result.pasted {
        Ok(())
    } else {
        // `pasted == false` is the no-op controller branch (Noop on a host
        // without a wired paste adapter), i.e. synthetic paste is not
        // available here at all — classify it as such so the UI hint matches.
        Err(AppError::Paste {
            reason: PasteFailureReason::SynthUnsupported,
            message: result.message.unwrap_or_else(|| {
                "auto-paste did not run; OS paste controller reported pasted=false".to_owned()
            }),
        })
    }
}
