use super::super::*;
use super::loop_for;

use nagori_core::MAX_ENTRY_SIZE_BYTES;

use nagori_platform::{ClipboardWriter, MemoryClipboard};
use nagori_storage::SqliteStore;

#[tokio::test]
async fn capture_once_invalidates_attached_search_cache() {
    // The runtime serves repeat empty-query searches from
    // `RecentSearchCache`, but a successful capture must drop those
    // hits — otherwise newly captured clips would not surface in the
    // palette until some other mutation flushed the cache.
    use crate::search_cache::{CacheKey, RecentSearchCache};
    use nagori_core::{
        ContentKind, EntryId, RankReason, SearchFilters, SearchMode, SearchResult, Sensitivity,
    };
    use std::sync::{Arc, Mutex};
    use time::OffsetDateTime;

    let cache = Arc::new(Mutex::new(RecentSearchCache::default()));
    cache.lock().unwrap().put(
        CacheKey {
            normalized: String::new(),
            mode: SearchMode::Auto,
            recent_order: nagori_core::RecentOrder::ByRecency,
            limit: 10,
            filters: SearchFilters::default(),
            pinned_section: false,
        },
        vec![SearchResult {
            entry_id: EntryId::new(),
            score: 1.0,
            rank_reason: vec![RankReason::Recent],
            preview: String::new(),
            content_kind: ContentKind::Text,
            created_at: OffsetDateTime::now_utc(),
            pinned: false,
            sensitivity: Sensitivity::Public,
            source_app_name: None,
            language: None,
            image_width: None,
            image_height: None,
            label: None,
            content_hash: None,
        }],
    );
    assert_eq!(cache.lock().unwrap().len(), 1);

    let clipboard = Arc::new(MemoryClipboard::new());
    let store = SqliteStore::open_memory().expect("memory store");
    let mut loop_ = CaptureLoop::new(
        clipboard.clone(),
        store.clone(),
        store,
        AppSettings::default(),
    )
    .with_search_cache(cache.clone());
    loop_.dedup.pristine = false;
    clipboard
        .write_text("captured value")
        .await
        .expect("clipboard write");

    loop_
        .capture_once()
        .await
        .expect("capture")
        .expect("entry inserted");

    assert!(
        cache.lock().unwrap().is_empty(),
        "successful capture must invalidate the attached search cache",
    );
}

#[tokio::test]
async fn capture_once_skips_existing_clipboard_on_launch() {
    // Whatever was on the pasteboard before Nagori started must be ignored,
    // but a *new* clip after that point should still be captured.
    let clipboard = Arc::new(MemoryClipboard::new());
    clipboard
        .write_text("preexisting clipboard value")
        .await
        .expect("seed clipboard");
    let store = SqliteStore::open_memory().expect("memory store");
    let settings = AppSettings::default();
    let mut loop_ = loop_for(clipboard.clone(), store.clone(), settings);

    // First tick observes the existing sequence and discards it.
    assert!(loop_.capture_once().await.unwrap().is_none());
    assert!(store.list_recent(10).await.unwrap().is_empty());

    // A user-initiated clip after launch must still flow through.
    clipboard
        .write_text("post launch clip")
        .await
        .expect("clipboard write");
    let id = loop_
        .capture_once()
        .await
        .unwrap()
        .expect("post-launch clip should be inserted");
    let stored = store.get(id).await.unwrap().expect("stored row");
    assert_eq!(stored.plain_text(), Some("post launch clip"));
}

#[tokio::test]
async fn first_copy_after_an_empty_launch_clipboard_is_captured() {
    // Nothing on the clipboard at launch: the baseline anchors the empty
    // state, and the first real copy afterwards is recorded.
    let clipboard = Arc::new(MemoryClipboard::new());
    let store = SqliteStore::open_memory().expect("memory store");
    let mut loop_ = loop_for(clipboard.clone(), store.clone(), AppSettings::default());

    assert!(loop_.capture_once().await.unwrap().is_none());
    clipboard
        .write_text("first copy")
        .await
        .expect("clipboard write");
    let id = loop_
        .capture_once()
        .await
        .unwrap()
        .expect("the first copy after launch is captured");
    let stored = store.get(id).await.unwrap().expect("stored row");
    assert_eq!(stored.plain_text(), Some("first copy"));
}

#[tokio::test]
async fn a_restart_does_not_record_the_unchanged_clipboard() {
    // The clipboard still holds a clip copied before a restart (captured or
    // not): the new loop's launch baseline skips it like any pre-launch clip.
    let clipboard = Arc::new(MemoryClipboard::new());
    let store = SqliteStore::open_memory().expect("memory store");
    let mut first = loop_for(clipboard.clone(), store.clone(), AppSettings::default());
    assert!(first.capture_once().await.unwrap().is_none());
    clipboard
        .write_text("copied before the restart")
        .await
        .expect("clipboard write");
    assert!(first.capture_once().await.unwrap().is_some());
    drop(first);

    let mut restarted = loop_for(clipboard.clone(), store.clone(), AppSettings::default());
    assert!(restarted.capture_once().await.unwrap().is_none());
    assert_eq!(store.list_recent(10).await.unwrap().len(), 1);
}

#[tokio::test]
async fn pristine_baseline_skips_pre_launch_clip_over_hard_limit() {
    // A pre-launch clip that exceeds the internal hard limit: the baseline read goes through the
    // bounded path (not the unbounded `current_snapshot`), recognises the
    // clip as oversized, anchors the sequence so it isn't re-probed, and
    // never inserts it. Such a clip can never be captured under any setting,
    // so leaving `last_content_hash` unset is correct. A later in-budget clip
    // must still flow through.
    let clipboard = Arc::new(MemoryClipboard::new());
    let oversized = "x".repeat(MAX_ENTRY_SIZE_BYTES + 1);
    clipboard
        .write_text(&oversized)
        .await
        .expect("seed clipboard");
    let store = SqliteStore::open_memory().expect("memory store");
    let settings = AppSettings::default();
    let mut loop_ = loop_for(clipboard.clone(), store.clone(), settings);

    // First tick: the over-hard-limit pre-launch clip is the baseline. It is
    // discarded without an insert, and `last_content_hash` is left unset
    // because no body within the hard limit was read.
    assert!(loop_.capture_once().await.unwrap().is_none());
    assert!(store.list_recent(10).await.unwrap().is_empty());
    assert!(loop_.dedup.last_sequence.is_some());
    assert!(loop_.dedup.last_content_hash.is_none());

    // A small post-launch clip is within budget and must be captured.
    clipboard
        .write_text("small")
        .await
        .expect("clipboard write");
    let id = loop_
        .capture_once()
        .await
        .unwrap()
        .expect("post-launch clip should be inserted");
    let stored = store.get(id).await.unwrap().expect("stored row");
    assert_eq!(stored.plain_text(), Some("small"));
}

#[tokio::test]
async fn capture_once_resyncs_dedup_baseline_after_long_gap() {
    // macOS pasteboard's `changeCount` can lap silently across a sleep
    // cycle, so a fresh post-wake clip may collide with `last_sequence`
    // and get skipped as a duplicate. Simulate that with a reader that
    // returns the *same* sequence value for two distinct payloads, then
    // drive a >30s wall-clock gap between two `capture_once` calls. The
    // first capture lands; without the gap-based resync the second
    // capture would dedupe out and storage would never see the new text.
    use std::sync::Mutex;

    use async_trait::async_trait;
    use nagori_core::{
        ClipboardData, ClipboardRepresentation, ClipboardSequence, ClipboardSnapshot,
    };
    use nagori_platform::ClipboardReader;
    use time::OffsetDateTime;

    struct StubReader {
        sequence: ClipboardSequence,
        text: Mutex<String>,
    }

    #[async_trait]
    impl ClipboardReader for StubReader {
        async fn current_snapshot(&self) -> Result<ClipboardSnapshot> {
            let text = self.text.lock().unwrap().clone();
            Ok(ClipboardSnapshot {
                sequence: self.sequence.clone(),
                captured_at: OffsetDateTime::now_utc(),
                source: None,
                representations: vec![ClipboardRepresentation {
                    mime_type: "text/plain".to_owned(),
                    data: ClipboardData::Text(text),
                }],
            })
        }
        async fn current_sequence(&self) -> Result<ClipboardSequence> {
            Ok(self.sequence.clone())
        }
    }

    let reader = StubReader {
        sequence: ClipboardSequence::content_hash("colliding-seq"),
        text: Mutex::new("pre-sleep clip".to_owned()),
    };
    let store = SqliteStore::open_memory().expect("memory store");
    let mut loop_ = CaptureLoop::new(reader, store.clone(), store.clone(), AppSettings::default());
    loop_.dedup.pristine = false;

    let t0 = SystemTime::now();
    let pre_id = loop_
        .capture_once_at(t0)
        .await
        .unwrap()
        .expect("pre-sleep capture should record an entry");

    // Swap in a different payload while keeping the sequence pinned —
    // the bug we're guarding against is that the platform-level dedup
    // counter has lapped, not that the content is the same.
    *loop_.reader.text.lock().unwrap() = "post-wake clip".to_owned();

    // Same sequence, no gap → still skipped (sanity check that the
    // dedup short-circuit is otherwise live).
    let no_gap = loop_.capture_once_at(t0 + Duration::from_secs(1)).await;
    assert!(
        no_gap.unwrap().is_none(),
        "without a gap the dedup must hold"
    );

    // Long gap → resync triggers, snapshot is read, fresh row lands.
    let post_id = loop_
        .capture_once_at(t0 + Duration::from_secs(45))
        .await
        .unwrap()
        .expect("post-wake capture should bypass the lapped sequence");
    assert_ne!(pre_id, post_id);

    let entries = store.list_recent(10).await.unwrap();
    assert_eq!(entries.len(), 2);
    let texts: Vec<_> = entries
        .iter()
        .filter_map(|e| e.plain_text().map(str::to_owned))
        .collect();
    assert!(texts.iter().any(|t| t == "pre-sleep clip"));
    assert!(texts.iter().any(|t| t == "post-wake clip"));
}

#[tokio::test]
async fn capture_once_skips_unchanged_pre_launch_clip_after_resync_gap() {
    // Regression for the privacy interaction between the launch baseline
    // and the wake-gap resync: if the user wakes the host without copying anything, the
    // resync must not promote the still-pre-launch clipboard into the
    // store. The pristine launch path now anchors `last_content_hash`
    // to the initial clip's hash so the post-gap content cross-check
    // recognises it as unchanged and skips.
    let clipboard = Arc::new(MemoryClipboard::new());
    clipboard
        .write_text("preexisting clipboard value")
        .await
        .expect("seed clipboard");
    let store = SqliteStore::open_memory().expect("memory store");
    let settings = AppSettings::default();
    let mut loop_ = loop_for(clipboard.clone(), store.clone(), settings);

    let t0 = SystemTime::now();
    // First tick anchors the pre-launch clipboard without inserting it.
    assert!(loop_.capture_once_at(t0).await.unwrap().is_none());
    assert!(store.list_recent(10).await.unwrap().is_empty());

    // Wake gap with no user copy in between — clipboard contents are
    // identical to the pre-launch value. The resync must not insert.
    assert!(
        loop_
            .capture_once_at(t0 + Duration::from_secs(45))
            .await
            .unwrap()
            .is_none(),
    );
    assert!(
        store.list_recent(10).await.unwrap().is_empty(),
        "wake-gap resync must not promote the unchanged pre-launch clip",
    );

    // A genuine post-wake copy still flows through.
    clipboard
        .write_text("post wake user copy")
        .await
        .expect("clipboard write");
    let id = loop_
        .capture_once_at(t0 + Duration::from_secs(46))
        .await
        .unwrap()
        .expect("a real post-wake copy must still be captured");
    let stored = store.get(id).await.unwrap().expect("stored row");
    assert_eq!(stored.plain_text(), Some("post wake user copy"));
}

#[tokio::test]
async fn pristine_skip_retries_on_snapshot_failure() {
    // Regression: the pristine launch path under
    // The launch baseline must not flip `pristine` until the snapshot read succeeds. Otherwise a single
    // platform-level read failure on tick 1 leaves the loop with no
    // baseline (pristine=false, last_sequence=None) and tick 2 happily
    // captures the still-pre-launch clipboard.
    use std::sync::Mutex;

    use async_trait::async_trait;
    use nagori_core::{
        ClipboardData, ClipboardRepresentation, ClipboardSequence, ClipboardSnapshot, ContentHash,
    };
    use nagori_platform::ClipboardReader;
    use time::OffsetDateTime;

    struct FlakyReader {
        text: String,
        snapshot_attempts: Mutex<u32>,
        fail_until_attempt: u32,
    }

    #[async_trait]
    impl ClipboardReader for FlakyReader {
        async fn current_snapshot(&self) -> Result<ClipboardSnapshot> {
            let attempt = {
                let mut guard = self.snapshot_attempts.lock().unwrap();
                *guard += 1;
                *guard
            };
            if attempt < self.fail_until_attempt {
                return Err(AppError::Platform(
                    "simulated transient read failure".to_owned(),
                ));
            }
            Ok(ClipboardSnapshot {
                sequence: ClipboardSequence::content_hash(
                    ContentHash::sha256(self.text.as_bytes()).value,
                ),
                captured_at: OffsetDateTime::now_utc(),
                source: None,
                representations: vec![ClipboardRepresentation {
                    mime_type: "text/plain".to_owned(),
                    data: ClipboardData::Text(self.text.clone()),
                }],
            })
        }
        async fn current_sequence(&self) -> Result<ClipboardSequence> {
            Ok(ClipboardSequence::content_hash(
                ContentHash::sha256(self.text.as_bytes()).value,
            ))
        }
    }

    let reader = FlakyReader {
        text: "preexisting clipboard value".to_owned(),
        snapshot_attempts: Mutex::new(0),
        fail_until_attempt: 2,
    };
    let store = SqliteStore::open_memory().expect("memory store");
    let settings = AppSettings::default();
    let mut loop_ = CaptureLoop::new(reader, store.clone(), store.clone(), settings);

    // Tick 1: snapshot fails. pristine must stay true so tick 2 retries
    // the launch-skip semantic instead of falling through to the
    // body-read path with no baseline.
    assert!(loop_.capture_once().await.is_err());
    assert!(store.list_recent(10).await.unwrap().is_empty());

    // Tick 2: snapshot succeeds. Pre-launch content anchored, no row.
    assert!(loop_.capture_once().await.unwrap().is_none());
    assert!(
        store.list_recent(10).await.unwrap().is_empty(),
        "after a failed launch-tick retry the pre-launch clip must still be skipped",
    );
}

#[tokio::test]
async fn force_content_check_survives_snapshot_failure() {
    // Regression: a wake gap arms `force_content_check` so the next
    // tick re-reads the body even if the sequence still matches. If
    // that read fails transiently, the flag must persist through to
    // the following tick — otherwise the colliding sequence would be
    // dedup-skipped again and the post-wake content lost.
    use std::sync::Mutex;

    use async_trait::async_trait;
    use nagori_core::{
        ClipboardData, ClipboardRepresentation, ClipboardSequence, ClipboardSnapshot,
    };
    use nagori_platform::ClipboardReader;
    use time::OffsetDateTime;

    struct ScriptedReader {
        sequence: ClipboardSequence,
        text: Mutex<String>,
        snapshot_attempts: Mutex<u32>,
        fail_attempt: u32,
    }

    #[async_trait]
    impl ClipboardReader for ScriptedReader {
        async fn current_snapshot(&self) -> Result<ClipboardSnapshot> {
            let attempt = {
                let mut guard = self.snapshot_attempts.lock().unwrap();
                *guard += 1;
                *guard
            };
            if attempt == self.fail_attempt {
                return Err(AppError::Platform("simulated flake".to_owned()));
            }
            Ok(ClipboardSnapshot {
                sequence: self.sequence.clone(),
                captured_at: OffsetDateTime::now_utc(),
                source: None,
                representations: vec![ClipboardRepresentation {
                    mime_type: "text/plain".to_owned(),
                    data: ClipboardData::Text(self.text.lock().unwrap().clone()),
                }],
            })
        }
        async fn current_sequence(&self) -> Result<ClipboardSequence> {
            Ok(self.sequence.clone())
        }
    }

    let reader = ScriptedReader {
        sequence: ClipboardSequence::content_hash("colliding-seq"),
        text: Mutex::new("pre-sleep clip".to_owned()),
        snapshot_attempts: Mutex::new(0),
        fail_attempt: 2,
    };
    let store = SqliteStore::open_memory().expect("memory store");
    let mut loop_ = CaptureLoop::new(reader, store.clone(), store.clone(), AppSettings::default());
    loop_.dedup.pristine = false;

    let t0 = SystemTime::now();
    // Tick 1 (attempt 1 of current_snapshot succeeds): pre-sleep clip
    // captured.
    loop_
        .capture_once_at(t0)
        .await
        .unwrap()
        .expect("pre-sleep capture");

    // Swap content but keep sequence pinned (the lapped-changeCount
    // case the resync defends against).
    *loop_.reader.text.lock().unwrap() = "post-wake clip".to_owned();

    // Tick 2 (attempt 2 fails): wake gap arms force; snapshot fails;
    // force must NOT be cleared.
    assert!(
        loop_
            .capture_once_at(t0 + Duration::from_secs(45))
            .await
            .is_err(),
    );

    // Tick 3 (attempt 3 succeeds): no fresh gap, but force from tick 2
    // is still set → body re-read despite sequence collision → captured.
    let post_id = loop_
        .capture_once_at(t0 + Duration::from_secs(46))
        .await
        .unwrap()
        .expect("post-wake clip should land on the retry tick");
    let stored = store.get(post_id).await.unwrap().expect("stored row");
    assert_eq!(stored.plain_text(), Some("post-wake clip"));
}

/// A reader whose pasteboard can be observed mid-write: `text: None` is the
/// empty window between an external writer's clear and its write, at the same
/// sequence the content then lands at.
mod mid_write {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use async_trait::async_trait;
    use nagori_core::{
        ClipboardData, ClipboardRepresentation, ClipboardSequence, ClipboardSnapshot, ReadBudget,
        Result, SourceApp,
    };
    use nagori_platform::{CapturedSnapshot, ClipboardReader, FrontmostApp, WindowBehavior};
    use time::OffsetDateTime;

    /// A window whose frontmost app the test switches by bundle ID.
    pub(super) struct SwitchingFrontmost(pub(super) std::sync::Arc<Mutex<&'static str>>);

    #[async_trait]
    impl WindowBehavior for SwitchingFrontmost {
        async fn frontmost_app(&self) -> Result<Option<FrontmostApp>> {
            Ok(Some(FrontmostApp {
                source: SourceApp {
                    bundle_id: Some((*self.0.lock().unwrap()).to_owned()),
                    name: None,
                    executable_path: None,
                },
                window_title: None,
            }))
        }
        async fn show_palette(&self) -> Result<()> {
            Ok(())
        }
        async fn hide_palette(&self) -> Result<()> {
            Ok(())
        }
    }

    pub(super) struct MidWriteReader {
        pub(super) sequence: Mutex<ClipboardSequence>,
        // `None` models the empty pasteboard observed mid-write.
        pub(super) text: Mutex<Option<String>>,
        /// Body reads so far.
        pub(super) reads: AtomicUsize,
        /// The sequence the app's own last write produced.
        pub(super) self_write: Mutex<Option<ClipboardSequence>>,
        /// The sequence a body read reports when it differs from the probe's
        /// (a write landing between the two).
        pub(super) snapshot_sequence: Mutex<Option<ClipboardSequence>>,
        /// The next bounded read is torn: it ends at this sequence, where the
        /// probe then finds the clipboard too.
        pub(super) torn_at: Mutex<Option<ClipboardSequence>>,
    }

    impl MidWriteReader {
        pub(super) fn new(sequence: &str, text: Option<&str>) -> Self {
            Self {
                sequence: Mutex::new(ClipboardSequence::content_hash(sequence)),
                text: Mutex::new(text.map(str::to_owned)),
                reads: AtomicUsize::new(0),
                self_write: Mutex::new(None),
                snapshot_sequence: Mutex::new(None),
                torn_at: Mutex::new(None),
            }
        }

        /// Another writer puts `text` on the clipboard, at `sequence`, while
        /// the next body read runs.
        pub(super) fn tear_next_read(&self, sequence: &str, text: &str) {
            *self.torn_at.lock().unwrap() = Some(ClipboardSequence::content_hash(sequence));
            *self.text.lock().unwrap() = Some(text.to_owned());
        }

        /// Another writer took the clipboard: a new sequence holding `text`.
        pub(super) fn set(&self, sequence: &str, text: Option<&str>) {
            *self.sequence.lock().unwrap() = ClipboardSequence::content_hash(sequence);
            *self.text.lock().unwrap() = text.map(str::to_owned);
        }

        pub(super) fn reads(&self) -> usize {
            self.reads.load(Ordering::SeqCst)
        }
    }

    #[async_trait]
    impl ClipboardReader for MidWriteReader {
        fn matches_self_write(&self, sequence: &ClipboardSequence) -> bool {
            self.self_write.lock().unwrap().as_ref() == Some(sequence)
        }

        async fn current_snapshot(&self) -> Result<ClipboardSnapshot> {
            self.reads.fetch_add(1, Ordering::SeqCst);
            let snapshot_text = self.text.lock().unwrap().clone();
            let representations = match snapshot_text {
                Some(text) => vec![ClipboardRepresentation {
                    mime_type: "text/plain".to_owned(),
                    data: ClipboardData::Text(text),
                }],
                None => Vec::new(),
            };
            let sequence = self
                .snapshot_sequence
                .lock()
                .unwrap()
                .clone()
                .unwrap_or_else(|| self.sequence.lock().unwrap().clone());
            Ok(ClipboardSnapshot {
                sequence,
                captured_at: OffsetDateTime::now_utc(),
                source: None,
                representations,
            })
        }
        async fn current_snapshot_with_max(&self, _: ReadBudget) -> Result<CapturedSnapshot> {
            let torn_at = self.torn_at.lock().unwrap().take();
            if let Some(sequence) = torn_at {
                *self.sequence.lock().unwrap() = sequence.clone();
                return Ok(CapturedSnapshot::Torn { sequence });
            }
            self.current_snapshot()
                .await
                .map(CapturedSnapshot::Captured)
        }
        async fn current_sequence(&self) -> Result<ClipboardSequence> {
            Ok(self.sequence.lock().unwrap().clone())
        }
    }
}

#[tokio::test]
async fn empty_midwrite_snapshot_does_not_strand_content_at_same_sequence() {
    // Regression: on macOS `clearContents()` + `writeObjects()` is a
    // *single* changeCount bump. If the capture loop polls between the two
    // — observing an empty pasteboard at the new changeCount — it anchors
    // that changeCount, and the real content then lands at the *same*
    // changeCount. Without the empty-snapshot body re-read, the next tick
    // dedup-skips it and the clip is stranded (the file-list E2E flake).
    use mid_write::MidWriteReader;
    use nagori_core::ClipboardSequence;

    let reader = MidWriteReader::new("seq-baseline", Some("baseline clip"));
    let store = SqliteStore::open_memory().expect("memory store");
    let mut loop_ = CaptureLoop::new(reader, store.clone(), store.clone(), AppSettings::default());
    loop_.dedup.pristine = false;

    let t0 = SystemTime::now();
    // Tick 1: baseline clip captured, anchoring `last_sequence`.
    loop_
        .capture_once_at(t0)
        .await
        .unwrap()
        .expect("baseline capture");

    // An external writer takes pasteboard ownership: the changeCount
    // advances, but we observe the brief empty window before the content
    // lands. Small time gaps keep the wake-resync from arming
    // `force_content_check`, so the only thing that can save tick 3 is the
    // empty-snapshot re-read under test.
    *loop_.reader.sequence.lock().unwrap() = ClipboardSequence::content_hash("seq-after-clear");
    *loop_.reader.text.lock().unwrap() = None;
    assert!(
        loop_
            .capture_once_at(t0 + Duration::from_secs(1))
            .await
            .unwrap()
            .is_none(),
        "an empty mid-write snapshot inserts nothing",
    );

    // The write lands at the SAME changeCount (single bump on macOS).
    *loop_.reader.text.lock().unwrap() = Some("file-url clip".to_owned());
    let id = loop_
        .capture_once_at(t0 + Duration::from_secs(2))
        .await
        .unwrap()
        .expect("content landing at the read-empty changeCount must be captured");
    let stored = store.get(id).await.unwrap().expect("stored row");
    assert_eq!(stored.plain_text(), Some("file-url clip"));
}

#[tokio::test]
async fn a_copy_landing_while_the_launch_read_saw_an_empty_clipboard_is_captured() {
    // The launch baseline can land in the empty window of a copy in progress
    // (macOS clears and writes under one changeCount). That copy is made
    // after launch, so the content landing at the same sequence is recorded
    // rather than dedup-skipped.
    use mid_write::MidWriteReader;

    let reader = MidWriteReader::new("seq-at-launch", None);
    let store = SqliteStore::open_memory().expect("memory store");
    let mut loop_ = CaptureLoop::new(reader, store.clone(), store.clone(), AppSettings::default());

    let t0 = SystemTime::now();
    assert!(loop_.capture_once_at(t0).await.unwrap().is_none());
    *loop_.reader.text.lock().unwrap() = Some("copied during launch".to_owned());
    let id = loop_
        .capture_once_at(t0 + Duration::from_secs(1))
        .await
        .unwrap()
        .expect("content landing at the launch sequence must be captured");
    let stored = store.get(id).await.unwrap().expect("stored row");
    assert_eq!(stored.plain_text(), Some("copied during launch"));
}

/// A loop over a [`mid_write::MidWriteReader`] that captured `baseline clip`
/// at `t0` and then saw the clipboard go empty at a new sequence.
async fn loop_after_an_empty_read(
    t0: SystemTime,
) -> (
    CaptureLoop<mid_write::MidWriteReader, SqliteStore, SqliteStore>,
    SqliteStore,
) {
    let reader = mid_write::MidWriteReader::new("seq-baseline", Some("baseline clip"));
    let store = SqliteStore::open_memory().expect("memory store");
    let mut loop_ = CaptureLoop::new(reader, store.clone(), store.clone(), AppSettings::default());
    loop_.dedup.pristine = false;
    loop_
        .capture_once_at(t0)
        .await
        .unwrap()
        .expect("baseline capture");
    loop_.reader.set("seq-cleared", None);
    assert!(
        loop_
            .capture_once_at(t0 + Duration::from_secs(1))
            .await
            .unwrap()
            .is_none()
    );
    (loop_, store)
}

#[tokio::test]
async fn an_empty_clipboard_is_read_less_often_the_longer_it_stays_empty() {
    // Every poll re-reading a clipboard that simply stays empty costs a body
    // read per tick for as long as it stays so. The re-reads of one empty
    // sequence start every tick and then space out.
    let t0 = SystemTime::now();
    let (mut loop_, _store) = loop_after_an_empty_read(t0).await;
    let before = loop_.reader.reads();
    // One-second steps stay below the wake-resync threshold.
    for tick in 2..=40 {
        assert!(
            loop_
                .capture_once_at(t0 + Duration::from_secs(tick))
                .await
                .unwrap()
                .is_none()
        );
    }
    let reads = loop_.reader.reads() - before;
    assert!(
        reads > EMPTY_REREAD_EAGER as usize && reads < 12,
        "39 empty ticks read the body {reads} times",
    );
}

#[tokio::test]
async fn content_landing_late_after_a_long_empty_spell_is_still_captured() {
    let t0 = SystemTime::now();
    let (mut loop_, store) = loop_after_an_empty_read(t0).await;
    for tick in 2..=30 {
        loop_
            .capture_once_at(t0 + Duration::from_secs(tick))
            .await
            .unwrap();
    }
    *loop_.reader.text.lock().unwrap() = Some("late clip".to_owned());
    let mut captured = None;
    for tick in 31..=31 + u64::from(EMPTY_REREAD_MAX_SKIP) {
        captured = loop_
            .capture_once_at(t0 + Duration::from_secs(tick))
            .await
            .unwrap();
        if captured.is_some() {
            break;
        }
    }
    let id = captured.expect("content landing at the empty sequence is captured");
    let stored = store.get(id).await.unwrap().expect("stored row");
    assert_eq!(stored.plain_text(), Some("late clip"));
}

#[tokio::test]
async fn the_apps_own_write_after_an_empty_read_is_not_captured() {
    // An empty read re-reads its own sequence only: Nagori copying an entry
    // back next lands at a new sequence that it recognises as its own write,
    // and re-capturing that would hoist the entry or duplicate it.
    let t0 = SystemTime::now();
    let (mut loop_, store) = loop_after_an_empty_read(t0).await;
    loop_.reader.set("seq-own-write", Some("baseline clip"));
    *loop_.reader.self_write.lock().unwrap() = Some(nagori_core::ClipboardSequence::content_hash(
        "seq-own-write",
    ));
    let reads = loop_.reader.reads();
    assert!(
        loop_
            .capture_once_at(t0 + Duration::from_secs(2))
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        loop_.reader.reads(),
        reads,
        "the body of our own write is not read"
    );
    assert_eq!(store.list_recent(10).await.unwrap().len(), 1);
}

#[tokio::test]
async fn the_apps_own_write_landing_during_the_re_read_is_not_captured() {
    // The sequence probe still sees the empty sequence, but Nagori's own
    // copy-back lands before the body is read: the body belongs to our write.
    let t0 = SystemTime::now();
    let (mut loop_, store) = loop_after_an_empty_read(t0).await;
    let own = nagori_core::ClipboardSequence::content_hash("seq-own-write");
    *loop_.reader.self_write.lock().unwrap() = Some(own.clone());
    *loop_.reader.snapshot_sequence.lock().unwrap() = Some(own);
    *loop_.reader.text.lock().unwrap() = Some("copied back".to_owned());
    assert!(
        loop_
            .capture_once_at(t0 + Duration::from_secs(2))
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(store.list_recent(10).await.unwrap().len(), 1);
}

#[tokio::test]
async fn late_content_keeps_the_source_of_the_app_that_cleared_the_clipboard() {
    // A password manager clears the clipboard and the copy is read empty
    // while it is in front; by the time its content lands at the same
    // sequence the user is in another app. The content is still the
    // password manager's, so its denylist rule applies.
    let frontmost = Arc::new(std::sync::Mutex::new("com.example.editor"));
    let reader = mid_write::MidWriteReader::new("seq-baseline", Some("baseline clip"));
    let store = SqliteStore::open_memory().expect("memory store");
    let mut loop_ = CaptureLoop::new(reader, store.clone(), store.clone(), AppSettings::default())
        .with_window(Arc::new(mid_write::SwitchingFrontmost(frontmost.clone())));
    loop_.dedup.pristine = false;
    let t0 = SystemTime::now();
    loop_
        .capture_once_at(t0)
        .await
        .unwrap()
        .expect("baseline capture");

    *frontmost.lock().unwrap() = "com.agilebits.onepassword7";
    loop_.reader.set("seq-cleared", None);
    assert!(
        loop_
            .capture_once_at(t0 + Duration::from_secs(1))
            .await
            .unwrap()
            .is_none()
    );
    *frontmost.lock().unwrap() = "com.example.editor";
    *loop_.reader.text.lock().unwrap() = Some("vault secret".to_owned());
    for tick in 2..=5 {
        assert!(
            loop_
                .capture_once_at(t0 + Duration::from_secs(tick))
                .await
                .unwrap()
                .is_none(),
            "the password manager's content is not recorded",
        );
    }
    assert_eq!(store.list_recent(10).await.unwrap().len(), 1);
}

/// A loop past its launch baseline, its window and the store it writes to.
fn loop_with_frontmost(
    bundle_id: &'static str,
) -> (
    CaptureLoop<mid_write::MidWriteReader, SqliteStore, SqliteStore>,
    Arc<std::sync::Mutex<&'static str>>,
    SqliteStore,
) {
    let frontmost = Arc::new(std::sync::Mutex::new(bundle_id));
    let reader = mid_write::MidWriteReader::new("seq-old", Some("older copy"));
    let store = SqliteStore::open_memory().expect("memory store");
    let mut loop_ = CaptureLoop::new(reader, store.clone(), store.clone(), AppSettings::default())
        .with_window(Arc::new(mid_write::SwitchingFrontmost(frontmost.clone())));
    loop_.dedup.pristine = false;
    (loop_, frontmost, store)
}

#[tokio::test]
async fn a_copy_that_lands_during_a_torn_read_is_captured_on_the_next_tick() {
    let (mut loop_, _frontmost, store) = loop_with_frontmost("com.example.editor");
    loop_.reader.tear_next_read("seq-new", "newer copy");
    let t0 = SystemTime::now();
    assert!(
        loop_.capture_once_at(t0).await.unwrap().is_none(),
        "a torn read stores nothing",
    );
    let id = loop_
        .capture_once_at(t0 + Duration::from_secs(1))
        .await
        .unwrap()
        .expect("the newer copy is read again, not dedup-skipped");
    let stored = store.get(id).await.unwrap().expect("stored row");
    assert_eq!(stored.plain_text(), Some("newer copy"));
    assert!(
        loop_
            .capture_once_at(t0 + Duration::from_secs(2))
            .await
            .unwrap()
            .is_none(),
        "once captured, the sequence is decided",
    );
}

#[tokio::test]
async fn a_copy_after_a_torn_read_keeps_the_source_of_the_torn_tick() {
    // The user copies in the password manager and switches away before the
    // clip is read again. Its denylist rule still has to apply.
    let (mut loop_, frontmost, store) = loop_with_frontmost("com.agilebits.onepassword7");
    loop_.reader.tear_next_read("seq-new", "vault secret");
    let t0 = SystemTime::now();
    assert!(loop_.capture_once_at(t0).await.unwrap().is_none());
    *frontmost.lock().unwrap() = "com.example.editor";
    for tick in 1..=3 {
        loop_
            .capture_once_at(t0 + Duration::from_secs(tick))
            .await
            .unwrap();
    }
    assert!(store.list_recent(10).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_copy_that_tears_a_read_is_judged_by_the_app_now_in_front_too() {
    // The frontmost app is sampled, then the user switches to the password
    // manager and its copy lands during the read. The re-read still finds it
    // in front, and its denylist rule applies even if the content lands later.
    for content_is_late in [false, true] {
        let (mut loop_, frontmost, store) = loop_with_frontmost("com.example.editor");
        loop_.reader.tear_next_read("seq-new", "vault secret");
        let t0 = SystemTime::now();
        assert!(loop_.capture_once_at(t0).await.unwrap().is_none());
        *frontmost.lock().unwrap() = "com.agilebits.onepassword7";
        if content_is_late {
            loop_.reader.set("seq-new", None);
            let t1 = t0 + Duration::from_secs(1);
            assert!(loop_.capture_once_at(t1).await.unwrap().is_none());
            *frontmost.lock().unwrap() = "com.example.editor";
            loop_.reader.set("seq-new", Some("vault secret"));
        }
        for tick in 2..=5 {
            loop_
                .capture_once_at(t0 + Duration::from_secs(tick))
                .await
                .unwrap();
        }
        assert!(store.list_recent(10).await.unwrap().is_empty());
    }
}

#[tokio::test]
async fn the_apps_own_write_that_tears_a_read_is_not_captured() {
    let (mut loop_, _frontmost, store) = loop_with_frontmost("com.example.editor");
    loop_.reader.tear_next_read("seq-own-write", "copied back");
    *loop_.reader.self_write.lock().unwrap() = Some(nagori_core::ClipboardSequence::content_hash(
        "seq-own-write",
    ));
    let t0 = SystemTime::now();
    for tick in 0..=2 {
        loop_
            .capture_once_at(t0 + Duration::from_secs(tick))
            .await
            .unwrap();
    }
    assert!(store.list_recent(10).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_torn_launch_read_leaves_the_baseline_to_the_next_tick() {
    // Nothing was read to tell the clip from before launch apart, so it is
    // not recorded: the next tick seeds the baseline instead.
    let (mut loop_, _frontmost, store) = loop_with_frontmost("com.example.editor");
    loop_.dedup.pristine = true;
    loop_
        .reader
        .tear_next_read("seq-launch", "copied at launch");
    let t0 = SystemTime::now();
    for tick in 0..=2 {
        loop_
            .capture_once_at(t0 + Duration::from_secs(tick))
            .await
            .unwrap();
    }
    assert!(store.list_recent(10).await.unwrap().is_empty());
    loop_.reader.set("seq-after", Some("copied after launch"));
    assert!(
        loop_
            .capture_once_at(t0 + Duration::from_secs(3))
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn update_settings_takes_effect_on_next_capture() {
    let clipboard = Arc::new(MemoryClipboard::new());
    let store = SqliteStore::open_memory().expect("memory store");
    let mut loop_ = loop_for(clipboard.clone(), store.clone(), AppSettings::default());
    loop_.dedup.pristine = false;

    clipboard
        .write_text("first value")
        .await
        .expect("clipboard write");
    loop_
        .capture_once()
        .await
        .expect("capture")
        .expect("entry inserted");

    // Disable capture mid-flight; the next clipboard change must be
    // ignored even though the reader returns fresh content.
    loop_.update_settings(AppSettings {
        capture_enabled: false,
        ..AppSettings::default()
    });
    clipboard
        .write_text("second value")
        .await
        .expect("clipboard write");
    assert!(loop_.capture_once().await.unwrap().is_none());

    let entries = store.list_recent(10).await.unwrap();
    assert_eq!(entries.len(), 1);
}
