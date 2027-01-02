use std::fmt::Display;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use nagori_core::{
    AppError, ClipboardData, ClipboardEntry, ClipboardRepresentation, ClipboardSequence,
    ClipboardSnapshot, ContentHash, ReadBudget, RepresentationDataRef, Result, Sensitivity,
    StoredClipboardRepresentation,
};
use time::OffsetDateTime;

/// Maximum number of torn-read retries a polling clipboard adapter makes when
/// the change-count moves between the pre-read probe and the byte read.
///
/// macOS and Windows both re-probe up to this many times before reporting
/// [`CapturedSnapshot::Torn`]; sharing the bound here keeps the two adapters
/// from drifting apart.
pub const SNAPSHOT_CAPTURE_MAX_RETRIES: usize = 3;

/// How authoritative an adapter's self-write sequence is.
///
/// Native clipboard counters are not all equally stable. Windows' sequence
/// number remains usable across suspend/resume, while macOS `changeCount` can
/// lap and collide with an older value after the host wakes. Keeping that
/// distinction in one enum prevents a verifier from accidentally treating
/// "tracked" as "always monotonic".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelfWriteTracking {
    /// The adapter does not record self-writes against an authoritative
    /// sequence, so callers cannot verify ownership from the sequence alone.
    Untracked,
    /// The native sequence remains authoritative across host pauses.
    Stable,
    /// The native sequence can collide with an older value after a host pause.
    MayLapAfterHostPause,
}

/// A clipboard owner's explicit "do not record this in history" marker.
///
/// Producers that publish secrets or throwaway values onto the clipboard
/// flag them with a well-known marker type so cooperating clipboard
/// managers skip recording them. On macOS these are the nspasteboard.org
/// convention types `org.nspasteboard.ConcealedType` (passwords and other
/// secrets, set by password managers) and `org.nspasteboard.TransientType`
/// (content not meant to outlive the current paste). The kind is named
/// platform-neutrally rather than `PasteboardMarker` because the same
/// "owner-declared exclusion" contract has analogues every desktop adapter
/// now honours: the Windows adapter maps the `Clipboard Viewer Ignore` and
/// `ExcludeClipboardContentFromMonitorProcessing` formats (and
/// `CanIncludeInClipboardHistory` set to `0`), and the Linux (Wayland)
/// adapter maps KDE's `x-kde-passwordManagerHint` offer, onto this same skip
/// path — each meaning "refuse third-party history storage". The non-macOS
/// conventions have no transient analogue, so they surface as
/// [`Self::Concealed`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardExclusionKind {
    /// Concealed secret (e.g. a password). The strongest signal — when an
    /// owner publishes both markers this one wins.
    Concealed,
    /// Transient content the owner does not want persisted.
    Transient,
    /// Copied by a known password-manager browser extension, recognised from
    /// the browser's source-origin tag rather than an owner marker (see
    /// [`ClipboardReader::set_excluded_browser_extensions`]). Only adapters
    /// that can read such a tag report it.
    PasswordManagerExtension,
}

/// Outcome of [`ClipboardReader::current_snapshot_with_max`].
///
/// `Oversized` carries the change-count `sequence` so the capture loop can
/// still anchor `last_sequence` and avoid re-reading the same oversized clip
/// every poll, plus `observed_bytes` / `limit` for the overflowing content
/// kind for audit logging. The variant is intentionally separate from
/// [`AppError`] because exceeding the configured per-kind budget (text or
/// image, see [`ReadBudget`]) is a benign skip, not a platform-level failure.
///
/// `Excluded` is the same shape for an owner-declared exclusion marker (see
/// [`ClipboardExclusionKind`]): the adapter detects the marker and skips the
/// clip without emitting its body, normally without reading it at all. It
/// carries the `sequence` so the capture loop anchors dedup and skips the
/// clip without ever materialising it as an entry.
///
/// `Torn` means the clipboard changed during every attempt of the read, so
/// what was read (body, size or marker) may belong to different copies and
/// was discarded. `sequence` is the newest one seen: its copy is still
/// undecided and has to be read again.
#[derive(Debug)]
pub enum CapturedSnapshot {
    Captured(ClipboardSnapshot),
    Oversized {
        sequence: ClipboardSequence,
        observed_bytes: usize,
        limit: usize,
    },
    Excluded {
        sequence: ClipboardSequence,
        kind: ClipboardExclusionKind,
    },
    Torn {
        sequence: ClipboardSequence,
    },
}

/// The error an unbounded `current_snapshot` returns where the bounded read
/// reports [`CapturedSnapshot::Torn`].
#[must_use]
pub fn torn_snapshot_error() -> AppError {
    AppError::Platform("the clipboard kept changing while it was read".to_owned())
}

/// Tracks the clipboard sequence an adapter most recently *wrote itself*.
///
/// In production the only writes that flow through a [`ClipboardWriter`] are
/// the app's own copy-backs (selecting a history entry to paste); content
/// other apps copy never touches the writer, it only shows up on the next
/// read. So every adapter write records the resulting sequence here, and the
/// capture loop consults it via [`ClipboardReader::matches_self_write`] to
/// skip re-capturing that write — otherwise re-using an entry re-enters it as
/// a brand-new clipboard event, moving it to the top of (or duplicating it
/// in) the history.
///
/// The check is a non-consuming peek: it stays valid until the next write
/// overwrites it. Windows' monotonic `GetClipboardSequenceNumber` cannot
/// collide with an earlier self-write. macOS `changeCount` can *lap* across a
/// sleep/wake cycle, so consumers apply host-pause defences before trusting
/// it: capture re-reads the body while its wake-gap resync flag is armed, and
/// auto-paste refuses a publish old enough to have crossed that same gap.
/// The Wayland adapter's generation sequence is monotonic too, but it cannot
/// sample the generation of its own write (the selection event for it arrives
/// asynchronously on the watcher's connection); it is not wired yet and keeps
/// the default.
///
/// `record` samples the sequence the OS reports *after* the write; no OS
/// exposes an atomic write-and-return-sequence, so the marker is set a few
/// instructions after the clip lands. Two benign, sub-millisecond races live
/// in that window: a foreign writer landing in it can have its sequence
/// recorded as ours (suppressing that one foreign clip), and the capture
/// loop's own sequence probe — `current_sequence`, which does not take the
/// adapter lock — can read the post-write sequence before `record` runs, so it
/// fails to recognise the copy-back as ours and re-captures it. Adapters keep
/// the window as small as the platform allows — macOS reads `changeCount`
/// immediately after the write while still holding the arboard lock; on Windows
/// the OS clipboard lock is released by the write op before
/// `GetClipboardSequenceNumber`, so the window is a few instructions wider. The
/// race needs another write inside that window of a user-initiated copy-back,
/// so it is vanishingly rare and at worst re-hoists / re-captures a single
/// clip — never loses data.
#[derive(Debug, Default, Clone)]
pub struct SelfWriteTracker {
    last: Arc<Mutex<Option<ClipboardSequence>>>,
}

impl SelfWriteTracker {
    /// Record the sequence a just-completed write produced.
    pub fn record(&self, sequence: ClipboardSequence) {
        if let Ok(mut guard) = self.last.lock() {
            *guard = Some(sequence);
        }
    }

    /// Whether `sequence` is the most recent write this tracker recorded.
    #[must_use]
    pub fn matches(&self, sequence: &ClipboardSequence) -> bool {
        self.last
            .lock()
            .is_ok_and(|guard| guard.as_ref() == Some(sequence))
    }
}

#[async_trait]
pub trait ClipboardReader: Send + Sync {
    async fn current_snapshot(&self) -> Result<ClipboardSnapshot>;
    async fn current_sequence(&self) -> Result<ClipboardSequence>;

    /// Whether `sequence` identifies a clip this adapter wrote itself (a
    /// copy-back of an existing history entry on the paste path).
    ///
    /// The capture loop calls this after observing a sequence change so it can
    /// anchor the dedup baseline and skip re-capturing the app's own write.
    /// Without it, selecting an entry to paste re-enters that entry as a "new"
    /// clipboard event, moving it to the top of (or duplicating it in) the
    /// history even though the user only re-used an existing item. Defaults to
    /// `false` for adapters that do not track their own writes (see
    /// [`SelfWriteTracker`]).
    fn matches_self_write(&self, sequence: &ClipboardSequence) -> bool {
        let _ = sequence;
        false
    }

    /// How authoritative [`Self::matches_self_write`] is on this adapter.
    ///
    /// The daemon's clipboard coordinator verifies, right before it
    /// synthesises a paste, that the clipboard still holds the clip it just
    /// published — `current_sequence` + `matches_self_write`. That check is
    /// only meaningful where the adapter both maintains a
    /// [`SelfWriteTracker`] and reports a native sequence. Adapters that do
    /// not record their writes (Wayland) keep the
    /// [`SelfWriteTracking::Untracked`] default: without a recorded self-write
    /// the check would report "changed" for every paste and degrade
    /// auto-paste to copy-only. The coordinator treats that state as
    /// *unverifiable* and pastes anyway, preserving today's behaviour there.
    ///
    /// A tracked answer still is not exact: `record` samples the sequence a few
    /// instructions after the write lands, so the sub-millisecond race
    /// documented on [`SelfWriteTracker`] applies to the coordinator's check
    /// too, as does the gap between the probe and the keystroke it guards. It
    /// covers the window a person can act in, not the instructions and
    /// milliseconds around the write itself.
    fn self_write_tracking(&self) -> SelfWriteTracking {
        SelfWriteTracking::Untracked
    }

    /// Chromium extension IDs whose copies to skip before the body is read,
    /// as [`ClipboardExclusionKind::PasswordManagerExtension`].
    ///
    /// The capture loop sets this from
    /// `AppSettings::excluded_browser_extensions` whenever its settings
    /// change. Adapters compare the host of the copy's
    /// `chrome-extension://` source origin with these IDs by exact match; the
    /// default ignores the list, for platforms where the browser does not
    /// publish a source origin.
    fn set_excluded_browser_extensions(&self, ids: &[&'static str]) {
        let _ = ids;
    }

    /// Like [`Self::current_sequence`], but allows platforms that must read
    /// clipboard bytes to use the same per-kind pre-read budget as
    /// [`Self::current_snapshot_with_max`].
    async fn current_sequence_with_max(&self, _budget: ReadBudget) -> Result<ClipboardSequence> {
        self.current_sequence().await
    }

    /// Like [`Self::current_snapshot`] but rejects payloads that exceed the
    /// per-content-kind [`ReadBudget`] *before* materialising them into a Rust
    /// `Vec<u8>` / `String` whenever the platform exposes a cheap byte-length
    /// probe — image bytes against `budget.image_bytes`, everything else
    /// against `budget.text_bytes`.
    ///
    /// The default implementation falls back to the unbounded snapshot and
    /// inspects sizes after the fact; platform impls should override it to
    /// avoid loading huge clipboards into the daemon's address space at all.
    async fn current_snapshot_with_max(&self, budget: ReadBudget) -> Result<CapturedSnapshot> {
        let snapshot = self.current_snapshot().await?;
        if let Some((observed, limit)) = oversized_kind(&snapshot, budget) {
            Ok(CapturedSnapshot::Oversized {
                sequence: snapshot.sequence,
                observed_bytes: observed,
                limit,
            })
        } else {
            Ok(CapturedSnapshot::Captured(snapshot))
        }
    }
}

/// Per-kind byte total of a snapshot representation.
fn snapshot_rep_bytes(rep: &ClipboardRepresentation) -> usize {
    match &rep.data {
        ClipboardData::Text(text) => text.len(),
        ClipboardData::Bytes(bytes) => bytes.len(),
        ClipboardData::FilePaths(paths) => paths.iter().map(String::len).sum(),
    }
}

/// Whether a snapshot representation carries image bytes (mime `image/*` or a
/// raw byte payload), so it answers to the image budget rather than the text
/// budget.
fn is_image_snapshot_rep(rep: &ClipboardRepresentation) -> bool {
    rep.mime_type.starts_with("image/") || matches!(rep.data, ClipboardData::Bytes(_))
}

/// Report the first representation that overflows its content kind's budget,
/// as `(observed_bytes, limit)`.
///
/// Each representation is sized individually — image bytes against
/// `budget.image_bytes`, text / file-list bytes against `budget.text_bytes`.
/// Keeping the two budgets separate is what lets a screenshot survive a text
/// budget far smaller than its encoded size; sizing per representation (rather
/// than per-kind sum) leaves aggregate trimming to the capture loop's
/// `trim_alternatives_to_budget`, matching the per-platform adapters.
fn oversized_kind(snapshot: &ClipboardSnapshot, budget: ReadBudget) -> Option<(usize, usize)> {
    snapshot.representations.iter().find_map(|rep| {
        let bytes = snapshot_rep_bytes(rep);
        let limit = if is_image_snapshot_rep(rep) {
            budget.image_bytes
        } else {
            budget.text_bytes
        };
        (bytes > limit).then_some((bytes, limit))
    })
}

/// An adapter write whose cancellable preparation has completed.
///
/// Image decode and other CPU-only preparation belong before this value is
/// created. Once [`Self::publish`] starts, the future may already have handed
/// an uncancellable operation to the OS, so its caller must keep any
/// serialisation guard alive until it returns.
#[must_use]
pub struct PreparedClipboardWrite {
    publish: Pin<Box<dyn Future<Output = Result<()>> + Send + 'static>>,
}

impl std::fmt::Debug for PreparedClipboardWrite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreparedClipboardWrite")
            .finish_non_exhaustive()
    }
}

impl PreparedClipboardWrite {
    /// Wrap the OS-publish half of an adapter write.
    pub fn new<F>(publish: F) -> Self
    where
        F: Future<Output = Result<()>> + Send + 'static,
    {
        Self {
            publish: Box::pin(publish),
        }
    }

    /// Perform the prepared OS write.
    pub async fn publish(self) -> Result<()> {
        self.publish.await
    }
}

/// Whether a copy-back of an entry with `sensitivity` publishes the
/// platform's "do not record" marker next to its payload.
///
/// A `Secret` or `Private` entry the user pastes again would otherwise land
/// on the clipboard unmarked, and another clipboard manager or the OS
/// clipboard history would keep the body Nagori itself treats as sensitive.
/// Each adapter maps this onto the marker it also honours on capture:
/// `org.nspasteboard.ConcealedType` on macOS,
/// `ExcludeClipboardContentFromMonitorProcessing` (plus
/// `CanIncludeInClipboardHistory` and `CanUploadToCloudClipboard` set to `0`)
/// on Windows, and `x-kde-passwordManagerHint` on Wayland. `Blocked` entries
/// are never copied back, so they need no marker.
#[must_use]
pub const fn conceals_copy_back(sensitivity: Sensitivity) -> bool {
    matches!(sensitivity, Sensitivity::Secret | Sensitivity::Private)
}

#[async_trait]
pub trait ClipboardWriter: Send + Sync + 'static {
    async fn write_entry(&self, entry: &ClipboardEntry) -> Result<()>;
    async fn write_plain(&self, entry: &ClipboardEntry) -> Result<()>;
    async fn write_text(&self, text: &str) -> Result<()>;

    /// Publish every stored representation for `entry` in a single
    /// pasteboard transaction.
    ///
    /// Used by `PasteFormat::Preserve` copy-back so a receiver that
    /// understands HTML / RTF / image bytes can pick the richest
    /// representation the source originally offered, while a plain-text
    /// target still finds the matching `text/plain` fallback. All three
    /// desktop adapters (macOS / Windows / Linux Wayland) override this
    /// and report `clipboard_multi_representation_write = Available`; the
    /// default implementation here delegates back to `write_entry` and
    /// exists for any future adapter that cannot publish a
    /// multi-representation transaction, preserving the primary-only
    /// contract.
    async fn write_representations(
        &self,
        entry: &ClipboardEntry,
        representations: &[StoredClipboardRepresentation],
    ) -> Result<()> {
        let _ = representations;
        self.write_entry(entry).await
    }

    /// Publish exactly one stored representation, with no fallback to the
    /// entry's primary content.
    ///
    /// Backs the "paste as <format>" picker: the runtime resolves the
    /// chosen MIME to a single representation and asks the adapter to put
    /// only that on the clipboard. Unlike [`Self::write_representations`]
    /// (Preserve copy-back, which falls back to `write_entry` when nothing
    /// is publishable), this must never silently substitute a different
    /// representation — the user picked a specific format, so a request the
    /// adapter cannot honour is an error rather than a surprise paste of
    /// the primary. The default impl refuses; adapters that advertise
    /// `clipboard_multi_representation_write` override it.
    ///
    /// `sensitivity` is the owning entry's, so the adapter can mark the
    /// publish as concealed (see [`conceals_copy_back`]); the other write
    /// paths read it off the entry they are given.
    async fn write_representation_exact(
        &self,
        representation: &StoredClipboardRepresentation,
        sensitivity: Sensitivity,
    ) -> Result<()> {
        let _ = (representation, sensitivity);
        Err(AppError::Unsupported(
            "this clipboard adapter cannot publish a single representation".to_owned(),
        ))
    }

    /// Prepare a primary-content write without touching the OS clipboard.
    ///
    /// The default adapter has no asynchronous preparation. Platforms with a
    /// CPU-heavy conversion step override this method and complete it here,
    /// before returning the OS-only [`PreparedClipboardWrite`].
    async fn prepare_entry(
        self: Arc<Self>,
        entry: ClipboardEntry,
    ) -> Result<PreparedClipboardWrite> {
        Ok(PreparedClipboardWrite::new(async move {
            self.write_entry(&entry).await
        }))
    }

    /// Prepare a plain-text fallback write without touching the OS clipboard.
    async fn prepare_plain(
        self: Arc<Self>,
        entry: ClipboardEntry,
    ) -> Result<PreparedClipboardWrite> {
        Ok(PreparedClipboardWrite::new(async move {
            self.write_plain(&entry).await
        }))
    }

    /// Prepare a multi-representation write without touching the OS clipboard.
    async fn prepare_representations(
        self: Arc<Self>,
        entry: ClipboardEntry,
        representations: Vec<StoredClipboardRepresentation>,
    ) -> Result<PreparedClipboardWrite> {
        Ok(PreparedClipboardWrite::new(async move {
            self.write_representations(&entry, &representations).await
        }))
    }

    /// Prepare an exact-representation write without touching the OS clipboard.
    async fn prepare_representation_exact(
        self: Arc<Self>,
        representation: StoredClipboardRepresentation,
        sensitivity: Sensitivity,
    ) -> Result<PreparedClipboardWrite> {
        Ok(PreparedClipboardWrite::new(async move {
            self.write_representation_exact(&representation, sensitivity)
                .await
        }))
    }
}

#[async_trait]
impl<T: ClipboardReader + ?Sized> ClipboardReader for Arc<T> {
    async fn current_snapshot(&self) -> Result<ClipboardSnapshot> {
        (**self).current_snapshot().await
    }

    async fn current_sequence(&self) -> Result<ClipboardSequence> {
        (**self).current_sequence().await
    }

    fn matches_self_write(&self, sequence: &ClipboardSequence) -> bool {
        (**self).matches_self_write(sequence)
    }

    fn self_write_tracking(&self) -> SelfWriteTracking {
        (**self).self_write_tracking()
    }

    fn set_excluded_browser_extensions(&self, ids: &[&'static str]) {
        (**self).set_excluded_browser_extensions(ids);
    }

    async fn current_sequence_with_max(&self, budget: ReadBudget) -> Result<ClipboardSequence> {
        (**self).current_sequence_with_max(budget).await
    }

    async fn current_snapshot_with_max(&self, budget: ReadBudget) -> Result<CapturedSnapshot> {
        (**self).current_snapshot_with_max(budget).await
    }
}

#[async_trait]
impl<T: ClipboardWriter + ?Sized> ClipboardWriter for Arc<T> {
    async fn write_entry(&self, entry: &ClipboardEntry) -> Result<()> {
        (**self).write_entry(entry).await
    }

    async fn write_plain(&self, entry: &ClipboardEntry) -> Result<()> {
        (**self).write_plain(entry).await
    }

    async fn write_text(&self, text: &str) -> Result<()> {
        (**self).write_text(text).await
    }

    async fn write_representations(
        &self,
        entry: &ClipboardEntry,
        representations: &[StoredClipboardRepresentation],
    ) -> Result<()> {
        (**self).write_representations(entry, representations).await
    }

    async fn write_representation_exact(
        &self,
        representation: &StoredClipboardRepresentation,
        sensitivity: Sensitivity,
    ) -> Result<()> {
        (**self)
            .write_representation_exact(representation, sensitivity)
            .await
    }

    async fn prepare_entry(
        self: Arc<Self>,
        entry: ClipboardEntry,
    ) -> Result<PreparedClipboardWrite> {
        Self::clone(self.as_ref()).prepare_entry(entry).await
    }

    async fn prepare_plain(
        self: Arc<Self>,
        entry: ClipboardEntry,
    ) -> Result<PreparedClipboardWrite> {
        Self::clone(self.as_ref()).prepare_plain(entry).await
    }

    async fn prepare_representations(
        self: Arc<Self>,
        entry: ClipboardEntry,
        representations: Vec<StoredClipboardRepresentation>,
    ) -> Result<PreparedClipboardWrite> {
        Self::clone(self.as_ref())
            .prepare_representations(entry, representations)
            .await
    }

    async fn prepare_representation_exact(
        self: Arc<Self>,
        representation: StoredClipboardRepresentation,
        sensitivity: Sensitivity,
    ) -> Result<PreparedClipboardWrite> {
        Self::clone(self.as_ref())
            .prepare_representation_exact(representation, sensitivity)
            .await
    }
}

/// True when at least one stored rep has a mapping in the platform
/// publishers' shared MIME table.
///
/// Pre-scan used by every adapter's `write_representations` so an entry
/// whose stored reps are *all* outside the publisher's table (e.g. only
/// `application/json` without a plain fallback) falls back through
/// `write_entry` instead of clearing the OS clipboard and erroring after the
/// fact. `write_representation_exact` uses the same scan to refuse a MIME it
/// cannot publish without touching the clipboard.
///
/// All three desktop adapters publish the same table — plain text / HTML /
/// RTF as inline text, the allowlisted image formats (PNG / TIFF / JPEG /
/// GIF / WebP) as blobs, and non-empty file lists — so the scan is shared
/// here. If one platform's table ever diverges, parameterise the MIME sets
/// instead of forking the function back into the adapters.
#[must_use]
pub fn has_publishable_representation(reps: &[StoredClipboardRepresentation]) -> bool {
    reps.iter()
        .any(|rep| match (rep.mime_type.as_str(), &rep.data) {
            (
                "text/plain" | "text/html" | "application/rtf",
                RepresentationDataRef::InlineText(_),
            )
            | (
                "image/png" | "image/tiff" | "image/jpeg" | "image/gif" | "image/webp",
                RepresentationDataRef::DatabaseBlob(_),
            ) => true,
            ("text/uri-list", RepresentationDataRef::FilePaths(paths)) => !paths.is_empty(),
            _ => false,
        })
}

#[derive(Debug, Default)]
pub struct MemoryClipboard {
    state: Mutex<Option<String>>,
}

impl MemoryClipboard {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn current_text(&self) -> Option<String> {
        self.state.lock().ok().and_then(|guard| guard.clone())
    }
}

#[async_trait]
impl ClipboardReader for MemoryClipboard {
    async fn current_snapshot(&self) -> Result<ClipboardSnapshot> {
        let text = self
            .state
            .lock()
            .map_err(|err| lock_err(&err))?
            .clone()
            .unwrap_or_default();
        let sequence = ClipboardSequence::content_hash(ContentHash::sha256(text.as_bytes()).value);
        Ok(ClipboardSnapshot {
            sequence,
            captured_at: OffsetDateTime::now_utc(),
            source: None,
            representations: vec![ClipboardRepresentation {
                mime_type: "text/plain".to_owned(),
                data: ClipboardData::Text(text),
            }],
        })
    }

    async fn current_sequence(&self) -> Result<ClipboardSequence> {
        let text = self
            .state
            .lock()
            .map_err(|err| lock_err(&err))?
            .clone()
            .unwrap_or_default();
        Ok(ClipboardSequence::content_hash(
            ContentHash::sha256(text.as_bytes()).value,
        ))
    }
}

#[async_trait]
impl ClipboardWriter for MemoryClipboard {
    async fn write_entry(&self, entry: &ClipboardEntry) -> Result<()> {
        let text = entry
            .plain_text()
            .ok_or_else(|| AppError::Unsupported("non-text clipboard entry".to_owned()))?;
        self.write_text(text).await
    }

    async fn write_plain(&self, entry: &ClipboardEntry) -> Result<()> {
        self.write_entry(entry).await
    }

    async fn write_text(&self, text: &str) -> Result<()> {
        *self.state.lock().map_err(|err| lock_err(&err))? = Some(text.to_owned());
        Ok(())
    }

    async fn write_representation_exact(
        &self,
        representation: &StoredClipboardRepresentation,
        _sensitivity: Sensitivity,
    ) -> Result<()> {
        // The in-memory adapter is text-only, so it can honour an exact
        // paste of an inline-text representation but nothing binary; a
        // non-text request is refused rather than silently dropped.
        match &representation.data {
            RepresentationDataRef::InlineText(text) => self.write_text(text).await,
            _ => Err(AppError::Unsupported(
                "memory clipboard only stores text representations".to_owned(),
            )),
        }
    }
}

/// Wrap any displayable backend error as an [`AppError::Platform`].
///
/// Clipboard adapters call this for `arboard` failures. Keeping it generic
/// over [`Display`] lets `nagori-platform` own the helper without taking a
/// dependency on a specific clipboard backend crate.
#[must_use]
pub fn platform_err<E: Display + ?Sized>(err: &E) -> AppError {
    AppError::Platform(err.to_string())
}

/// Wrap a poisoned-lock error as an [`AppError::Platform`].
///
/// A distinct name from [`platform_err`] so the call site reads as "the mutex
/// guarding the clipboard was poisoned" rather than a generic backend failure.
#[must_use]
pub fn lock_err<T>(err: &std::sync::PoisonError<T>) -> AppError {
    AppError::Platform(err.to_string())
}

#[cfg(test)]
mod tests {
    use nagori_core::{
        EntryFactory, RepresentationDataRef, RepresentationRole, StoredClipboardRepresentation,
    };

    use super::*;

    #[test]
    fn copy_back_conceals_secret_and_private_only() {
        assert!(conceals_copy_back(Sensitivity::Secret));
        assert!(conceals_copy_back(Sensitivity::Private));
        assert!(!conceals_copy_back(Sensitivity::Public));
        assert!(!conceals_copy_back(Sensitivity::Unknown));
    }

    #[tokio::test]
    async fn write_representations_default_falls_back_to_write_entry() {
        // Adapters without `clipboard_multi_representation_write` keep the
        // default impl, which has to publish the entry's primary text
        // through `write_entry`. `MemoryClipboard` inherits that path —
        // exercising it locks the contract that the daemon's Preserve
        // copy-back stays functional on any adapter (test stub or future
        // host) that hasn't opted into multi-rep yet.
        let clipboard = MemoryClipboard::new();
        let entry = EntryFactory::from_text("primary body");
        let reps = vec![
            StoredClipboardRepresentation {
                role: RepresentationRole::Primary,
                mime_type: "text/html".to_owned(),
                ordinal: 0,
                data: RepresentationDataRef::InlineText("<p>primary body</p>".to_owned()),
            },
            StoredClipboardRepresentation {
                role: RepresentationRole::PlainFallback,
                mime_type: "text/plain".to_owned(),
                ordinal: 1,
                data: RepresentationDataRef::InlineText("primary body".to_owned()),
            },
        ];

        clipboard
            .write_representations(&entry, &reps)
            .await
            .expect("default fallback must succeed for text entries");
        assert_eq!(clipboard.current_text().as_deref(), Some("primary body"));
    }

    #[tokio::test]
    async fn write_representation_exact_publishes_text_and_refuses_binary() {
        // The memory adapter honours an inline-text exact paste verbatim
        // (the selected rep's body, not the entry's primary)...
        let clipboard = MemoryClipboard::new();
        let html = StoredClipboardRepresentation {
            role: RepresentationRole::Primary,
            mime_type: "text/html".to_owned(),
            ordinal: 0,
            data: RepresentationDataRef::InlineText("<p>just me</p>".to_owned()),
        };
        clipboard
            .write_representation_exact(&html, Sensitivity::Public)
            .await
            .expect("inline-text exact paste must succeed");
        assert_eq!(clipboard.current_text().as_deref(), Some("<p>just me</p>"));

        // ...and refuses a binary rep rather than falling back to anything.
        let image = StoredClipboardRepresentation {
            role: RepresentationRole::Alternative,
            mime_type: "image/png".to_owned(),
            ordinal: 1,
            data: RepresentationDataRef::DatabaseBlob(vec![0x89, 0x50].into()),
        };
        assert!(
            clipboard
                .write_representation_exact(&image, Sensitivity::Public)
                .await
                .is_err()
        );
        // The refused write left the prior contents untouched.
        assert_eq!(clipboard.current_text().as_deref(), Some("<p>just me</p>"));
    }

    #[test]
    fn has_publishable_representation_matches_known_mimes() {
        let plain = StoredClipboardRepresentation {
            role: RepresentationRole::Primary,
            mime_type: "text/plain".to_owned(),
            ordinal: 0,
            data: RepresentationDataRef::InlineText("hi".to_owned()),
        };
        let html = StoredClipboardRepresentation {
            role: RepresentationRole::Primary,
            mime_type: "text/html".to_owned(),
            ordinal: 1,
            data: RepresentationDataRef::InlineText("<p>hi</p>".to_owned()),
        };
        let png = StoredClipboardRepresentation {
            role: RepresentationRole::Primary,
            mime_type: "image/png".to_owned(),
            ordinal: 2,
            data: RepresentationDataRef::DatabaseBlob(vec![0x89, 0x50, 0x4e, 0x47].into()),
        };
        let paths = StoredClipboardRepresentation {
            role: RepresentationRole::Primary,
            mime_type: "text/uri-list".to_owned(),
            ordinal: 3,
            data: RepresentationDataRef::FilePaths(vec!["/tmp/one".to_owned()]),
        };
        assert!(has_publishable_representation(&[plain]));
        assert!(has_publishable_representation(&[html]));
        assert!(has_publishable_representation(&[png]));
        assert!(has_publishable_representation(&[paths]));
    }

    #[test]
    fn has_publishable_representation_rejects_unmapped_mimes() {
        let json = StoredClipboardRepresentation {
            role: RepresentationRole::Primary,
            mime_type: "application/json".to_owned(),
            ordinal: 0,
            data: RepresentationDataRef::InlineText("{}".to_owned()),
        };
        let empty_paths = StoredClipboardRepresentation {
            role: RepresentationRole::Primary,
            mime_type: "text/uri-list".to_owned(),
            ordinal: 1,
            data: RepresentationDataRef::FilePaths(Vec::new()),
        };
        assert!(!has_publishable_representation(&[]));
        assert!(!has_publishable_representation(&[json, empty_paths]));
    }
}
