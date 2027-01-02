use nagori_core::{
    EARLIEST_CUTOFF, EntryFactory, EntryRepository, SearchFilters, SearchQuery, Sensitivity,
};
use nagori_search::{MAX_NGRAM_INPUT_CHARS, normalize_text};
use rusqlite::params;
use time::OffsetDateTime;

use super::super::*;

use super::{backdate_entry, insert_text};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_inserts_of_identical_content_dedupe_to_one_row() {
    // A file-backed store has the real connection pool (capacity 4), so the
    // inserts contend on separate connections — the in-memory store is
    // capacity 1 and would serialise them, hiding any dedupe race. The dedupe
    // SELECT-then-INSERT runs inside a `BEGIN IMMEDIATE` transaction, so the
    // first writer takes the write lock and the rest observe its row and
    // collapse onto it rather than racing to insert duplicates. This pins the
    // IMMEDIATE behaviour: dropping it (to DEFERRED) would let two readers both
    // miss the row and both insert.
    const WRITERS: usize = 12;

    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(dir.path().join("history.db")).unwrap();

    // A barrier releases every task into `insert` at once so the writers
    // genuinely collide on the pool + write lock — without it the runtime
    // could serialise them and a DEFERRED transaction (the regression this
    // guards) would slip through unnoticed.
    let barrier = std::sync::Arc::new(tokio::sync::Barrier::new(WRITERS));
    let mut tasks = tokio::task::JoinSet::new();
    for _ in 0..WRITERS {
        let store = store.clone();
        let barrier = std::sync::Arc::clone(&barrier);
        tasks.spawn(async move {
            let mut entry = EntryFactory::from_text("racing clipboard value");
            entry.search.normalized_text = normalize_text(entry.plain_text().unwrap());
            barrier.wait().await;
            store.insert(entry).await.unwrap()
        });
    }

    let mut ids = Vec::new();
    while let Some(res) = tasks.join_next().await {
        ids.push(res.unwrap());
    }

    assert_eq!(ids.len(), WRITERS);
    let first = ids[0];
    assert!(
        ids.iter().all(|id| *id == first),
        "every concurrent insert must dedupe to the same id: {ids:?}"
    );
    let recent = store.list_recent(50).await.unwrap();
    assert_eq!(
        recent.len(),
        1,
        "concurrent identical inserts must not create duplicate rows"
    );
}

#[tokio::test]
async fn duplicate_insert_returns_existing_id() {
    let store = SqliteStore::open_memory().unwrap();
    let first_id = insert_text(&store, "same clipboard value").await;
    let second_id = insert_text(&store, "same clipboard value").await;

    assert_eq!(second_id, first_id);
    let entries = store.list_recent(10).await.unwrap();
    assert_eq!(entries.len(), 1);

    let query = SearchQuery::new("clipboard", normalize_text("clipboard"), 10);
    let results = store.search(query).await.unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].entry_id, first_id);
}

#[tokio::test]
async fn duplicate_insert_with_identical_reps_refreshes_source() {
    // Dedupe is keyed on `representation_set_hash`, so two snapshots
    // with the same primary AND the same alternatives collide. The
    // dedupe path must then refresh the entries row's source columns
    // and bump `created_at`/`updated_at` so the source_app filter sees
    // the latest copy — not the first one.
    use nagori_core::{
        ClipboardData, ClipboardRepresentation, ClipboardSequence, ClipboardSnapshot, SourceApp,
    };

    let store = SqliteStore::open_memory().unwrap();

    let make_snapshot = |bundle: &str| ClipboardSnapshot {
        sequence: ClipboardSequence::content_hash("dedupe-rewrite"),
        captured_at: OffsetDateTime::now_utc(),
        source: Some(SourceApp {
            bundle_id: Some(bundle.to_owned()),
            name: Some(bundle.to_owned()),
            executable_path: None,
        }),
        representations: vec![
            ClipboardRepresentation {
                mime_type: "text/html".to_owned(),
                data: ClipboardData::Text("<p>shared</p>".to_owned()),
            },
            ClipboardRepresentation {
                mime_type: "text/plain".to_owned(),
                data: ClipboardData::Text("shared body".to_owned()),
            },
        ],
    };

    let first =
        EntryFactory::from_snapshot(make_snapshot("com.example.editor")).expect("first snapshot");
    let first_id = store.insert(first).await.unwrap();

    let second = EntryFactory::from_snapshot(make_snapshot("com.example.terminal"))
        .expect("second snapshot");
    let second_id = store.insert(second).await.unwrap();
    assert_eq!(second_id, first_id, "dedupe should reuse the row");

    let fetched = store.get(first_id).await.unwrap().expect("row exists");
    let source = fetched.metadata.source.as_ref().expect("source preserved");
    assert_eq!(source.bundle_id.as_deref(), Some("com.example.terminal"));

    let mut query = SearchQuery::new("shared", normalize_text("shared"), 10);
    query.filters = SearchFilters {
        source_app: Some("com.example.terminal".to_owned()),
        ..Default::default()
    };
    let hits = store.search(query).await.unwrap();
    assert_eq!(hits.len(), 1, "source filter must hit the new source");
    assert_eq!(hits[0].entry_id, first_id);
}

fn copied(reps: &[(&str, &str)]) -> nagori_core::ClipboardEntry {
    use nagori_core::{
        ClipboardData, ClipboardRepresentation, ClipboardSequence, ClipboardSnapshot,
    };
    EntryFactory::from_snapshot(ClipboardSnapshot {
        sequence: ClipboardSequence::content_hash("copied"),
        captured_at: OffsetDateTime::now_utc(),
        source: None,
        representations: reps
            .iter()
            .map(|(mime, text)| ClipboardRepresentation {
                mime_type: (*mime).to_owned(),
                data: ClipboardData::Text((*text).to_owned()),
            })
            .collect(),
    })
    .expect("snapshot builds an entry")
}

#[tokio::test]
async fn added_text_is_the_entry_a_copy_of_it_already_made() {
    let store = SqliteStore::open_memory().unwrap();
    for text in ["plain words", "https://example.com/a", "fn main() {}\n"] {
        let copied_id = store.insert(copied(&[("text/plain", text)])).await.unwrap();
        assert_eq!(insert_text(&store, text).await, copied_id, "{text:?}");
    }

    // The same words with markup are another entry, as they are when copied.
    let rich = copied(&[("text/html", "<b>styled</b>"), ("text/plain", "styled")]);
    let rich_id = store.insert(rich).await.unwrap();
    assert_ne!(insert_text(&store, "styled").await, rich_id);
}

#[tokio::test]
async fn adding_a_copied_text_keeps_where_it_was_copied_from() {
    let store = SqliteStore::open_memory().unwrap();
    let mut entry = copied(&[("text/plain", "from the browser")]);
    entry.metadata.source = Some(nagori_core::SourceApp {
        bundle_id: Some("com.example.browser".to_owned()),
        name: None,
        executable_path: None,
    });
    let id = store.insert(entry).await.unwrap();
    assert_eq!(insert_text(&store, "from the browser").await, id);
    let source = store.get(id).await.unwrap().unwrap().metadata.source;
    assert_eq!(
        source.and_then(|source| source.bundle_id).as_deref(),
        Some("com.example.browser")
    );
}

#[tokio::test]
async fn an_edit_cannot_repeat_a_copied_text() {
    let store = SqliteStore::open_memory().unwrap();
    store
        .insert(copied(&[("text/plain", "already copied")]))
        .await
        .unwrap();
    let edited = insert_text(&store, "to be edited").await;
    let err = store
        .replace_content(
            edited,
            body_hash("to be edited"),
            EntryFactory::from_text("already copied"),
        )
        .await
        .expect_err("another entry holds the text");
    assert!(matches!(err, AppError::InvalidInput(_)), "got: {err}");
}

#[tokio::test]
async fn duplicate_insert_never_demotes_sensitivity() {
    // Re-adding the same text through a path that never classifies (CLI
    // `add` stores `Unknown`) collides with the secret row.
    // The dedupe UPDATE must keep the more protective classification —
    // otherwise the row would re-enter default listings, search previews,
    // and the semantic-embedding/thumbnail gates.
    let store = SqliteStore::open_memory().unwrap();

    let mut secret = EntryFactory::from_text("sk-live-very-secret-token");
    secret.search.normalized_text = normalize_text(secret.plain_text().unwrap());
    secret.sensitivity = Sensitivity::Secret;
    let secret_id = store.insert(secret).await.unwrap();

    let unknown_id = insert_text(&store, "sk-live-very-secret-token").await;
    assert_eq!(unknown_id, secret_id, "dedupe should reuse the row");

    let fetched = store.get(secret_id).await.unwrap().expect("row exists");
    assert_eq!(
        fetched.sensitivity,
        Sensitivity::Secret,
        "an unclassified re-capture must not demote a secret row"
    );
}

#[tokio::test]
async fn duplicate_insert_never_restores_raw_search_document_on_secret_row() {
    // Sensitivity surviving the dedupe is not enough on its own: the search
    // document of a `Secret` row was redacted by the classifier at capture
    // time, while an unclassified re-capture carries the raw preview /
    // normalized text. The dedupe upsert must keep the redacted document —
    // `Secret` previews ship verbatim in default DTOs on the assumption
    // they are redacted, and the raw text must not become searchable.
    let store = SqliteStore::open_memory().unwrap();

    let mut secret = EntryFactory::from_text("sk-live-very-secret-token");
    secret.sensitivity = Sensitivity::Secret;
    secret.search.preview = "sk-live-[redacted]".to_owned();
    secret.search.normalized_text = normalize_text("sk-live-[redacted]");
    let secret_id = store.insert(secret).await.unwrap();

    let unknown_id = insert_text(&store, "sk-live-very-secret-token").await;
    assert_eq!(unknown_id, secret_id, "dedupe should reuse the row");

    let fetched = store.get(secret_id).await.unwrap().expect("row exists");
    assert_eq!(
        fetched.search.preview, "sk-live-[redacted]",
        "the redacted preview must survive an unclassified re-capture"
    );
    assert!(
        !fetched.search.normalized_text.contains("very-secret-token"),
        "raw text must not re-enter the search document"
    );

    let query = SearchQuery::new("very-secret-token", normalize_text("very-secret-token"), 10);
    let hits = store.search(query).await.unwrap();
    assert!(
        hits.is_empty(),
        "the raw secret must not be searchable after the dedupe"
    );
}

#[tokio::test]
async fn duplicate_insert_still_promotes_sensitivity() {
    // The monotone merge is one-way: a re-capture that classifies *more*
    // protectively (e.g. a denylist rule added after the first copy) must
    // still land on the stored row.
    let store = SqliteStore::open_memory().unwrap();

    let unknown_id = insert_text(&store, "soon to be denylisted").await;

    let mut secret = EntryFactory::from_text("soon to be denylisted");
    secret.search.normalized_text = normalize_text(secret.plain_text().unwrap());
    secret.sensitivity = Sensitivity::Secret;
    let secret_id = store.insert(secret).await.unwrap();
    assert_eq!(secret_id, unknown_id, "dedupe should reuse the row");

    let fetched = store.get(unknown_id).await.unwrap().expect("row exists");
    assert_eq!(fetched.sensitivity, Sensitivity::Secret);
}

#[tokio::test]
async fn duplicate_insert_promotes_across_every_lower_starting_rank() {
    // The monotone merge must promote toward `Secret` from each rank below it,
    // not just from `Unknown`. Walk the ladder so a future change to the rank
    // table or the merge CASE that breaks an intermediate rung is caught.
    for (text, lower) in [
        ("promote from public", Sensitivity::Public),
        ("promote from private", Sensitivity::Private),
    ] {
        let store = SqliteStore::open_memory().unwrap();

        let mut seed = EntryFactory::from_text(text);
        seed.search.normalized_text = normalize_text(seed.plain_text().unwrap());
        seed.sensitivity = lower;
        let seed_id = store.insert(seed).await.unwrap();

        let mut secret = EntryFactory::from_text(text);
        secret.search.normalized_text = normalize_text(secret.plain_text().unwrap());
        secret.sensitivity = Sensitivity::Secret;
        let secret_id = store.insert(secret).await.unwrap();
        assert_eq!(secret_id, seed_id, "dedupe should reuse the {lower:?} row");

        let fetched = store.get(seed_id).await.unwrap().expect("row exists");
        assert_eq!(
            fetched.sensitivity,
            Sensitivity::Secret,
            "a {lower:?} row must promote to Secret on re-capture"
        );
    }
}

#[tokio::test]
async fn duplicate_insert_never_demotes_secret_to_an_intermediate_rank() {
    // A re-capture that classifies as `Private` (more than Unknown, less than
    // Secret) must still leave a `Secret` row untouched — the merge keeps the
    // max, not the latest.
    let store = SqliteStore::open_memory().unwrap();

    let mut secret = EntryFactory::from_text("intermediate downgrade attempt");
    secret.search.normalized_text = normalize_text(secret.plain_text().unwrap());
    secret.sensitivity = Sensitivity::Secret;
    let secret_id = store.insert(secret).await.unwrap();

    let mut private = EntryFactory::from_text("intermediate downgrade attempt");
    private.search.normalized_text = normalize_text(private.plain_text().unwrap());
    private.sensitivity = Sensitivity::Private;
    let private_id = store.insert(private).await.unwrap();
    assert_eq!(private_id, secret_id, "dedupe should reuse the row");

    let fetched = store.get(secret_id).await.unwrap().expect("row exists");
    assert_eq!(
        fetched.sensitivity,
        Sensitivity::Secret,
        "a Private re-capture must not demote a Secret row"
    );
}

#[tokio::test]
async fn distinct_alternatives_produce_distinct_rows() {
    // Two snapshots with the same primary text but different HTML
    // alternatives must land in distinct rows, otherwise the later
    // capture would silently overwrite the earlier row's
    // alternatives.
    use nagori_core::{
        ClipboardData, ClipboardRepresentation, ClipboardSequence, ClipboardSnapshot, SourceApp,
    };

    let store = SqliteStore::open_memory().unwrap();

    let make_snapshot = |html: &str| ClipboardSnapshot {
        sequence: ClipboardSequence::content_hash("distinct-alts"),
        captured_at: OffsetDateTime::now_utc(),
        source: Some(SourceApp {
            bundle_id: Some("com.example.editor".to_owned()),
            name: Some("editor".to_owned()),
            executable_path: None,
        }),
        representations: vec![
            ClipboardRepresentation {
                mime_type: "text/html".to_owned(),
                data: ClipboardData::Text(html.to_owned()),
            },
            ClipboardRepresentation {
                mime_type: "text/plain".to_owned(),
                data: ClipboardData::Text("shared body".to_owned()),
            },
        ],
    };

    let first = EntryFactory::from_snapshot(make_snapshot("<p>v1</p>")).expect("first snapshot");
    let first_id = store.insert(first).await.unwrap();
    let second = EntryFactory::from_snapshot(make_snapshot("<p>v2</p>")).expect("second snapshot");
    let second_id = store.insert(second).await.unwrap();

    assert_ne!(
        first_id, second_id,
        "different alternative sets must not collapse onto one row"
    );
    let first_reps = store.list_representations(first_id).await.unwrap();
    let first_html = first_reps
        .iter()
        .find(|r| r.mime_type == "text/html")
        .expect("first html rep present");
    match &first_html.data {
        nagori_core::RepresentationDataRef::InlineText(text) => {
            assert_eq!(text, "<p>v1</p>", "first row keeps its original html");
        }
        other => panic!("expected inline text rep, got {other:?}"),
    }
}

#[tokio::test]
async fn pin_round_trip() {
    let store = SqliteStore::open_memory().unwrap();
    let id = store
        .insert(EntryFactory::from_text("hello"))
        .await
        .unwrap();
    store.set_pinned(id, true).await.unwrap();
    let pinned = store.list_pinned().await.unwrap();
    assert_eq!(pinned.len(), 1);
    assert!(pinned[0].lifecycle.pinned);
}

#[tokio::test]
async fn list_pinned_excludes_blocked_rows() {
    // The capture path refuses to persist `Blocked`, but stale rows
    // from older daemons or hand-edited DBs can survive. Match
    // `list_recent` / `search` and keep them out of default lists so
    // the DTO layer never has to ship a raw-text preview from one.
    let store = SqliteStore::open_memory().unwrap();
    let pinned_public = insert_text(&store, "public pinned").await;
    store.set_pinned(pinned_public, true).await.unwrap();
    let mut blocked = EntryFactory::from_text("blocked pinned");
    blocked.search.normalized_text = normalize_text(blocked.plain_text().unwrap());
    blocked.sensitivity = Sensitivity::Blocked;
    let blocked_id = store.insert(blocked).await.unwrap();
    store.set_pinned(blocked_id, true).await.unwrap();

    let pinned = store.list_pinned().await.unwrap();
    assert_eq!(pinned.len(), 1);
    assert_eq!(pinned[0].id, pinned_public);
}

async fn audit_kind_count(store: &SqliteStore, kind: &str) -> i64 {
    store.audit_event_count(kind).await.expect("audit count")
}

#[tokio::test]
async fn insert_records_ngram_truncated_when_input_exceeds_cap() {
    // The ngram index silently caps at `MAX_NGRAM_INPUT_CHARS` so a paste
    // larger than the cap loses fuzzy-search recall on its tail. The
    // user-visible symptom — "search misses the bottom of my pasted
    // doc" — was previously invisible at the DB layer; this audit event
    // is the only artefact that survives log rotation and lets a future
    // support investigation correlate "missing matches" with the
    // specific entry that was truncated.
    let store = SqliteStore::open_memory().unwrap();
    let oversized: String = "a".repeat(MAX_NGRAM_INPUT_CHARS + 1);
    let _ = insert_text(&store, &oversized).await;

    assert_eq!(audit_kind_count(&store, "ngram_truncated").await, 1);
}

#[tokio::test]
async fn insert_skips_audit_when_input_fits_cap() {
    // Negative case: an entry that fits inside the cap must not emit an
    // audit row, otherwise the events table fills up with noise on
    // every paste and obscures the genuine truncation signal.
    let store = SqliteStore::open_memory().unwrap();
    let _ = insert_text(&store, "a short paste").await;

    assert_eq!(audit_kind_count(&store, "ngram_truncated").await, 0);
}

#[tokio::test]
async fn retention_delete_prunes_search_tables() {
    let store = SqliteStore::open_memory().unwrap();
    let _ = insert_text(&store, "temporary searchable value").await;

    let deleted = store
        .clear_older_than(OffsetDateTime::now_utc() + time::Duration::seconds(1))
        .await
        .unwrap();
    assert_eq!(deleted, 1);

    let conn = store.conn().unwrap();
    for table in ["search_documents", "search_fts", "ngrams"] {
        let sql = format!("SELECT COUNT(*) FROM {table}");
        let count: i64 = conn.query_row(&sql, [], |row| row.get(0)).unwrap();
        assert_eq!(count, 0, "{table} should be pruned");
    }
}

#[tokio::test]
async fn missing_search_document_is_not_rebuilt_from_raw_secret_body() {
    // A `Secret` row kept under `StoreFull` stores the raw body next to a
    // redacted preview. When its search document is missing, rebuilding the
    // preview / normalized text from the body would hand the raw secret to
    // every caller that trusts the preview to be redacted.
    let store = SqliteStore::open_memory().unwrap();
    let mut secret = EntryFactory::from_text("sk-live-very-secret-token");
    secret.sensitivity = Sensitivity::Secret;
    secret.search.preview = "sk-live-[redacted]".to_owned();
    secret.search.normalized_text = normalize_text("sk-live-[redacted]");
    let secret_id = store.insert(secret).await.unwrap();
    let public_id = insert_text(&store, "ordinary public note").await;
    {
        let conn = store.conn().unwrap();
        conn.execute("DELETE FROM search_documents", []).unwrap();
    }

    let secret = store.get(secret_id).await.unwrap().expect("secret row");
    assert!(
        !secret.search.preview.contains("very-secret-token"),
        "raw secret rebuilt into the preview: {:?}",
        secret.search.preview
    );
    assert!(
        !secret.search.normalized_text.contains("very-secret-token"),
        "raw secret rebuilt into the normalized text"
    );

    let public = store.get(public_id).await.unwrap().expect("public row");
    assert_eq!(public.search.preview, "ordinary public note");
    assert_eq!(
        public.search.normalized_text,
        normalize_text("ordinary public note")
    );
}

#[tokio::test]
async fn unreadable_search_column_fails_instead_of_rebuilding_from_body() {
    // A value of the wrong type in a search column means the row is damaged.
    // Reading it must fail rather than quietly substitute text derived from
    // the body, which for a `Secret` row is the unredacted secret.
    let store = SqliteStore::open_memory().unwrap();
    let mut secret = EntryFactory::from_text("sk-live-very-secret-token");
    secret.sensitivity = Sensitivity::Secret;
    secret.search.preview = "sk-live-[redacted]".to_owned();
    let secret_id = store.insert(secret).await.unwrap();
    {
        let conn = store.conn().unwrap();
        conn.execute(
            "UPDATE search_documents SET preview = X'00ff' WHERE entry_id = ?1",
            params![secret_id.to_string()],
        )
        .unwrap();
    }

    assert!(
        store.get(secret_id).await.is_err(),
        "a damaged preview column must surface as an error"
    );
}

fn count_active(store: &SqliteStore) -> i64 {
    let conn = store.conn().expect("lock conn");
    conn.query_row(
        "SELECT COUNT(*) FROM entries WHERE deleted_at IS NULL",
        [],
        |row| row.get(0),
    )
    .expect("count active")
}

fn count_total(store: &SqliteStore) -> i64 {
    let conn = store.conn().expect("lock conn");
    conn.query_row("SELECT COUNT(*) FROM entries", [], |row| row.get(0))
        .expect("count total")
}

#[tokio::test]
async fn enforce_retention_count_drops_oldest_unpinned() {
    let store = SqliteStore::open_memory().unwrap();
    let now = OffsetDateTime::now_utc();
    let oldest = insert_text(&store, "oldest entry").await;
    let middle = insert_text(&store, "middle entry").await;
    let newest = insert_text(&store, "newest entry").await;
    backdate_entry(&store, oldest, now - time::Duration::days(3));
    backdate_entry(&store, middle, now - time::Duration::days(2));
    backdate_entry(&store, newest, now - time::Duration::days(1));

    let removed = store.enforce_retention_count(2).await.unwrap();
    assert_eq!(removed, 1);
    assert_eq!(count_active(&store), 2);

    let surviving = store
        .list_recent(10)
        .await
        .unwrap()
        .into_iter()
        .map(|entry| entry.id)
        .collect::<Vec<_>>();
    assert!(surviving.contains(&middle));
    assert!(surviving.contains(&newest));
    assert!(!surviving.contains(&oldest));

    // Idempotent: a second call with the same cap removes nothing.
    assert_eq!(store.enforce_retention_count(2).await.unwrap(), 0);
}

#[tokio::test]
async fn enforce_retention_count_drains_a_backlog_larger_than_one_batch() {
    // Retention commits in batches so a large trim cannot hold the writer for
    // its whole run; the loop must still bring history down to the cap.
    let store = SqliteStore::open_memory().unwrap();
    let batch = usize::try_from(super::super::maintenance::HARD_DELETE_BATCH).unwrap();
    let total = batch * 2 + 5;
    let now = OffsetDateTime::now_utc();
    let mut newest = Vec::new();
    for idx in 0..total {
        let id = insert_text(&store, &format!("retention backlog {idx}")).await;
        let age = i64::try_from(total - idx).unwrap();
        backdate_entry(&store, id, now - time::Duration::seconds(age));
        if idx >= total - 3 {
            newest.push(id);
        }
    }

    assert_eq!(store.enforce_retention_count(3).await.unwrap(), total - 3);
    assert_eq!(count_active(&store), 3);
    let surviving = store
        .list_recent(10)
        .await
        .unwrap()
        .into_iter()
        .map(|entry| entry.id)
        .collect::<Vec<_>>();
    for id in newest {
        assert!(surviving.contains(&id), "the newest rows must be kept");
    }
}

#[tokio::test]
async fn clear_older_than_drains_a_backlog_larger_than_one_batch() {
    let store = SqliteStore::open_memory().unwrap();
    let batch = usize::try_from(super::super::maintenance::HARD_DELETE_BATCH).unwrap();
    let total = batch + 5;
    let now = OffsetDateTime::now_utc();
    for idx in 0..total {
        let id = insert_text(&store, &format!("aged backlog {idx}")).await;
        backdate_entry(&store, id, now - time::Duration::days(10));
    }
    let recent = insert_text(&store, "recent survivor").await;

    let removed = store
        .clear_older_than(now - time::Duration::days(1))
        .await
        .unwrap();
    assert_eq!(removed, total);
    assert_eq!(count_total(&store), 1);
    assert!(store.get(recent).await.unwrap().is_some());
}

#[tokio::test]
async fn enforce_retention_count_hard_deletes_evicted_rows() {
    // Retention eviction must *physically* remove the row — and its
    // representations / search index via `ON DELETE CASCADE` — rather than
    // tombstone it. A soft delete left the body, blobs, and embeddings on
    // disk, so a retention cap never reclaimed space and the content stayed
    // recoverable from the file.
    let store = SqliteStore::open_memory().unwrap();
    let now = OffsetDateTime::now_utc();
    let oldest = insert_text(&store, "oldest entry").await;
    let _middle = insert_text(&store, "middle entry").await;
    let _newest = insert_text(&store, "newest entry").await;
    backdate_entry(&store, oldest, now - time::Duration::days(3));

    assert_eq!(count_total(&store), 3);
    let removed = store.enforce_retention_count(2).await.unwrap();
    assert_eq!(removed, 1);

    // The evicted row is gone from the table entirely, not just filtered
    // out by `deleted_at`.
    assert_eq!(count_total(&store), 2);
    assert_eq!(count_active(&store), 2);
    let conn = store.conn().expect("lock conn");
    let surviving: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM entries WHERE id = ?1",
            params![oldest.to_string()],
            |row| row.get(0),
        )
        .expect("count evicted row");
    assert_eq!(surviving, 0, "evicted row must be physically deleted");
    // Its representation rows cascade away with it.
    let reps: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM entry_representations WHERE entry_id = ?1",
            params![oldest.to_string()],
            |row| row.get(0),
        )
        .expect("count evicted representations");
    assert_eq!(
        reps, 0,
        "evicted row's representations must cascade-delete with it",
    );
}

#[tokio::test]
async fn enforce_retention_count_keeps_pinned_above_cap() {
    // Pinned entries never count toward the eviction window: the
    // OFFSET-based delete only sees unpinned rows, so a single pinned
    // ancient row plus N unpinned rows yields exactly N retained.
    let store = SqliteStore::open_memory().unwrap();
    let now = OffsetDateTime::now_utc();
    let pinned_old = insert_text(&store, "pinned ancient").await;
    let oldest = insert_text(&store, "regular oldest").await;
    let middle = insert_text(&store, "regular middle").await;
    let newest = insert_text(&store, "regular newest").await;
    backdate_entry(&store, pinned_old, now - time::Duration::days(10));
    backdate_entry(&store, oldest, now - time::Duration::days(3));
    backdate_entry(&store, middle, now - time::Duration::days(2));
    backdate_entry(&store, newest, now - time::Duration::days(1));
    store.set_pinned(pinned_old, true).await.unwrap();

    let removed = store.enforce_retention_count(1).await.unwrap();
    assert_eq!(removed, 2);

    let active_ids = store
        .list_recent(10)
        .await
        .unwrap()
        .into_iter()
        .map(|entry| entry.id)
        .collect::<Vec<_>>();
    assert!(active_ids.contains(&pinned_old), "pinned must survive");
    assert!(active_ids.contains(&newest), "newest unpinned must survive");
    assert!(!active_ids.contains(&middle));
    assert!(!active_ids.contains(&oldest));
}

#[tokio::test]
async fn clear_older_than_deletes_nothing_at_the_saturated_cutoff() {
    // `RetentionDays::cutoff` saturates to `EARLIEST_CUTOFF` when the clock
    // reports an instant within the window of the start of time. The sweep
    // has to reach the query and match no rows: saturating below RFC 3339's
    // year zero instead would fail to format the bound and turn the no-op
    // into a storage error.
    let store = SqliteStore::open_memory().unwrap();
    let entry = insert_text(&store, "keep me").await;
    backdate_entry(
        &store,
        entry,
        OffsetDateTime::now_utc() - time::Duration::days(4000),
    );

    let removed = store.clear_older_than(EARLIEST_CUTOFF).await.unwrap();
    assert_eq!(removed, 0, "nothing is created before the start of time");
    assert!(
        store
            .list_recent(10)
            .await
            .unwrap()
            .iter()
            .any(|row| row.id == entry)
    );
}

#[tokio::test]
async fn clear_older_than_skips_pinned() {
    let store = SqliteStore::open_memory().unwrap();
    let now = OffsetDateTime::now_utc();
    let pinned = insert_text(&store, "pinned ancient").await;
    let stale = insert_text(&store, "stale ancient").await;
    let fresh = insert_text(&store, "fresh value").await;
    backdate_entry(&store, pinned, now - time::Duration::days(40));
    backdate_entry(&store, stale, now - time::Duration::days(40));
    backdate_entry(&store, fresh, now - time::Duration::days(1));
    store.set_pinned(pinned, true).await.unwrap();

    let removed = store
        .clear_older_than(now - time::Duration::days(7))
        .await
        .unwrap();
    assert_eq!(removed, 1);

    let surviving = store
        .list_recent(10)
        .await
        .unwrap()
        .into_iter()
        .map(|entry| entry.id)
        .collect::<Vec<_>>();
    assert!(surviving.contains(&pinned), "pinned should survive cutoff");
    assert!(surviving.contains(&fresh), "fresh row must remain");
    assert!(!surviving.contains(&stale), "stale row should be cleared");
}

#[tokio::test]
async fn clear_non_pinned_purges_only_unpinned_rows() {
    let store = SqliteStore::open_memory().unwrap();
    let pinned = insert_text(&store, "pinned anchor").await;
    let unpinned_a = insert_text(&store, "ephemeral one").await;
    let unpinned_b = insert_text(&store, "ephemeral two").await;
    store.set_pinned(pinned, true).await.unwrap();

    let removed = store.clear_non_pinned().await.unwrap();
    assert_eq!(removed, 2);

    let surviving = store
        .list_recent(10)
        .await
        .unwrap()
        .into_iter()
        .map(|entry| entry.id)
        .collect::<Vec<_>>();
    assert_eq!(surviving, vec![pinned], "only pinned row must survive");
    assert!(!surviving.contains(&unpinned_a));
    assert!(!surviving.contains(&unpinned_b));
}

#[tokio::test]
async fn tombstone_non_pinned_hides_rows_without_deleting_them() {
    // The interactive clear must make the history disappear from every live
    // query the instant it returns, while leaving the expensive cascade to the
    // deferred purge.
    let store = SqliteStore::open_memory().unwrap();
    let pinned = insert_text(&store, "pinned anchor").await;
    let unpinned_a = insert_text(&store, "ephemeral one").await;
    let unpinned_b = insert_text(&store, "ephemeral two").await;
    store.set_pinned(pinned, true).await.unwrap();

    let hidden = store.tombstone_non_pinned().await.unwrap();
    assert_eq!(hidden, 2);

    let surviving = store
        .list_recent(10)
        .await
        .unwrap()
        .into_iter()
        .map(|entry| entry.id)
        .collect::<Vec<_>>();
    assert_eq!(surviving, vec![pinned], "only the pinned row stays visible");
    assert!(
        store.get(unpinned_a).await.unwrap().is_none(),
        "a hidden entry must not be readable by id",
    );

    // Still on disk — the reclaim is the purge's job, not the clear's.
    assert_eq!(count_total(&store), 3);
    assert_eq!(store.purge_deleted().await.unwrap(), 2);
    assert_eq!(count_total(&store), 1);
    let conn = store.conn().unwrap();
    for (table, column) in [
        ("entries", "id"),
        ("entry_representations", "entry_id"),
        ("search_documents", "entry_id"),
        ("ngrams", "entry_id"),
    ] {
        let sql = format!("SELECT COUNT(*) FROM {table} WHERE {column} = ?1");
        let count: i64 = conn
            .query_row(&sql, params![unpinned_b.to_string()], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 0, "{table} rows must be gone after the purge");
    }
}

#[tokio::test]
async fn tombstone_non_pinned_purges_secret_rows_immediately() {
    // A `Secret` body must not survive the clear even for the few seconds the
    // deferred purge takes, matching `mark_deleted`'s immediate hard delete.
    let store = SqliteStore::open_memory().unwrap();
    let mut secret = EntryFactory::from_text("sk-live-clear-me-now");
    secret.search.normalized_text = normalize_text(secret.plain_text().unwrap());
    secret.sensitivity = Sensitivity::Secret;
    let secret_id = store.insert(secret).await.unwrap();
    let ordinary = insert_text(&store, "ordinary clipboard text").await;

    let hidden = store.tombstone_non_pinned().await.unwrap();
    assert_eq!(hidden, 2, "both rows leave the palette");

    let conn = store.conn().unwrap();
    for (table, column) in [
        ("entries", "id"),
        ("entry_representations", "entry_id"),
        ("search_documents", "entry_id"),
    ] {
        let sql = format!("SELECT COUNT(*) FROM {table} WHERE {column} = ?1");
        let count: i64 = conn
            .query_row(&sql, params![secret_id.to_string()], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 0, "the secret's {table} rows must be gone at once");
    }
    let ordinary_rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM entries WHERE id = ?1",
            params![ordinary.to_string()],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        ordinary_rows, 1,
        "a non-secret row keeps the deferred tombstone",
    );
}

#[tokio::test]
async fn tombstone_non_pinned_leaves_already_hidden_rows_uncounted() {
    // The count is reported to the user ("cleared N entries"), so a row that
    // was already tombstoned by a per-entry delete must not inflate it.
    let store = SqliteStore::open_memory().unwrap();
    let deleted = insert_text(&store, "already deleted").await;
    let live = insert_text(&store, "still visible").await;
    store.mark_deleted(deleted).await.unwrap();

    let hidden = store.tombstone_non_pinned().await.unwrap();
    assert_eq!(hidden, 1, "only the visible row counts");
    assert_eq!(
        store.purge_deleted().await.unwrap(),
        2,
        "both are reclaimed"
    );
    let _ = live;
}

#[tokio::test]
async fn purge_deleted_drains_a_backlog_larger_than_one_batch() {
    // The purge commits in batches so it cannot hold the writer lock for a
    // whole 100k reclaim; the loop must still drain the backlog completely.
    let store = SqliteStore::open_memory().unwrap();
    let total = usize::try_from(super::super::maintenance::HARD_DELETE_BATCH).unwrap() + 5;
    for idx in 0..total {
        insert_text(&store, &format!("entry {idx}")).await;
    }

    assert_eq!(store.tombstone_non_pinned().await.unwrap(), total);
    assert_eq!(store.purge_deleted().await.unwrap(), total);
    assert_eq!(count_total(&store), 0);
}

#[tokio::test]
async fn clear_non_pinned_hard_deletes_unpinned_content() {
    // "Clear history" / clear-on-quit must physically purge non-pinned
    // rows (body, representations, search index) so nothing is
    // recoverable from the live table — while the pinned row keeps its
    // content intact.
    let store = SqliteStore::open_memory().unwrap();
    let pinned = insert_text(&store, "pinned anchor").await;
    let unpinned = insert_text(&store, "ephemeral secret").await;
    store.set_pinned(pinned, true).await.unwrap();

    let removed = store.clear_non_pinned().await.unwrap();
    assert_eq!(removed, 1);

    // Only the pinned row remains anywhere in the table.
    assert_eq!(count_total(&store), 1);
    let conn = store.conn().unwrap();
    for (table, column) in [
        ("entries", "id"),
        ("entry_representations", "entry_id"),
        ("search_documents", "entry_id"),
        ("ngrams", "entry_id"),
    ] {
        let sql = format!("SELECT COUNT(*) FROM {table} WHERE {column} = ?1");
        let count: i64 = conn
            .query_row(&sql, params![unpinned.to_string()], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 0, "{table} rows for the cleared entry must be gone");
    }
    // The pinned row's content survives.
    let pinned_reps: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM entry_representations WHERE entry_id = ?1",
            params![pinned.to_string()],
            |row| row.get(0),
        )
        .unwrap();
    assert!(pinned_reps > 0, "pinned row must keep its representations");
}

#[tokio::test]
async fn purge_history_removes_everything_but_live_pins_whatever_the_clock_says() {
    let store = SqliteStore::open_memory().unwrap();
    let now = OffsetDateTime::now_utc();
    // A full batch and then some, so the loop has to come back for more.
    let ordinary = usize::try_from(super::super::maintenance::HARD_DELETE_BATCH).unwrap() + 5;
    for idx in 0..ordinary {
        insert_text(&store, &format!("ordinary {idx}")).await;
    }
    // Copied while the clock ran ahead: a cutoff of "now" would keep it.
    let future = insert_text(&store, "from the future").await;
    backdate_entry(&store, future, now + time::Duration::days(30));
    let deleted = insert_text(&store, "deleted before").await;
    store.mark_deleted(deleted).await.unwrap();
    let deleted_pin = insert_text(&store, "deleted pin").await;
    store.set_pinned(deleted_pin, true).await.unwrap();
    store.mark_deleted(deleted_pin).await.unwrap();
    let pin = insert_text(&store, "kept pin").await;
    store.set_pinned(pin, true).await.unwrap();
    let future_pin = insert_text(&store, "kept future pin").await;
    backdate_entry(&store, future_pin, now + time::Duration::days(30));
    store.set_pinned(future_pin, true).await.unwrap();

    let removed = store.purge_history().await.unwrap();

    assert_eq!(removed, ordinary + 3);
    assert_eq!(count_total(&store), 2, "no row is left behind a tombstone");
    for kept in [pin, future_pin] {
        assert!(store.get(kept).await.unwrap().is_some());
    }
    let conn = store.conn().unwrap();
    for table in ["entry_representations", "search_documents", "ngrams"] {
        let owners: i64 = conn
            .query_row(
                &format!("SELECT COUNT(DISTINCT entry_id) FROM {table}"),
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(owners, 2, "{table} keeps the pins' rows only");
    }
}

#[tokio::test]
async fn purge_deleted_hard_deletes_tombstones_including_pinned() {
    // `mark_deleted` only tombstones; `purge_deleted` is the deferred
    // reclaim. It must physically drop *every* tombstoned row — including a
    // pinned one, which no `pinned = 0` retention path would ever reach —
    // while leaving a live (non-deleted) row untouched. Without it a
    // "delete this pinned secret" would keep its body/blobs on disk forever.
    let store = SqliteStore::open_memory().unwrap();
    let pinned_deleted = insert_text(&store, "pinned secret to delete").await;
    let plain_deleted = insert_text(&store, "ordinary deleted").await;
    let live = insert_text(&store, "still here").await;
    store.set_pinned(pinned_deleted, true).await.unwrap();
    store.mark_deleted(pinned_deleted).await.unwrap();
    store.mark_deleted(plain_deleted).await.unwrap();

    // Soft delete leaves the rows on disk, just hidden from live queries.
    assert_eq!(count_total(&store), 3);
    assert_eq!(count_active(&store), 1);

    let purged = store.purge_deleted().await.unwrap();
    assert_eq!(
        purged, 2,
        "both tombstones (incl. the pinned one) must be reclaimed",
    );

    // Only the live row remains anywhere in the table, with its content.
    assert_eq!(count_total(&store), 1);
    assert_eq!(count_active(&store), 1);
    let conn = store.conn().unwrap();
    for id in [pinned_deleted, plain_deleted] {
        for (table, column) in [
            ("entries", "id"),
            ("entry_representations", "entry_id"),
            ("search_documents", "entry_id"),
            ("ngrams", "entry_id"),
        ] {
            let sql = format!("SELECT COUNT(*) FROM {table} WHERE {column} = ?1");
            let count: i64 = conn
                .query_row(&sql, params![id.to_string()], |row| row.get(0))
                .unwrap();
            assert_eq!(count, 0, "{table} rows for the purged entry must be gone");
        }
    }
    let live_reps: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM entry_representations WHERE entry_id = ?1",
            params![live.to_string()],
            |row| row.get(0),
        )
        .unwrap();
    assert!(live_reps > 0, "the live row must keep its representations");
    drop(conn);

    // Idempotent: a second purge with no tombstones removes nothing.
    assert_eq!(store.purge_deleted().await.unwrap(), 0);
}

#[tokio::test]
async fn hard_delete_entry_physically_removes_live_and_tombstoned_rows() {
    let store = SqliteStore::open_memory().unwrap();
    let live = insert_text(&store, "delete immediately").await;
    let tombstoned = insert_text(&store, "delete after tombstone").await;
    store.mark_deleted(tombstoned).await.unwrap();

    store.hard_delete_entry(live).await.unwrap();
    store.hard_delete_entry(tombstoned).await.unwrap();

    assert_eq!(count_total(&store), 0);
    let conn = store.conn().unwrap();
    for id in [live, tombstoned] {
        for (table, column) in [
            ("entries", "id"),
            ("entry_representations", "entry_id"),
            ("search_documents", "entry_id"),
            ("ngrams", "entry_id"),
        ] {
            let sql = format!("SELECT COUNT(*) FROM {table} WHERE {column} = ?1");
            let count: i64 = conn
                .query_row(&sql, params![id.to_string()], |row| row.get(0))
                .unwrap();
            assert_eq!(
                count, 0,
                "{table} rows for the hard-deleted entry must be gone"
            );
        }
    }
}

#[tokio::test]
async fn reinserting_after_mark_deleted_creates_new_row() {
    // The content-hash UNIQUE index is `WHERE deleted_at IS NULL`, so
    // tombstoned rows must not block re-inserts of the same text.
    let store = SqliteStore::open_memory().unwrap();
    let original = insert_text(&store, "duplicated value").await;
    store.mark_deleted(original).await.unwrap();
    assert_eq!(count_active(&store), 0);

    let revived = insert_text(&store, "duplicated value").await;
    assert_ne!(
        revived, original,
        "soft-deleted hash must not be reused as the live id",
    );

    // Tombstone is preserved alongside the new active row.
    assert_eq!(count_active(&store), 1);
    assert_eq!(count_total(&store), 2);

    // The fresh row owns the search artefacts and is queryable.
    let query = SearchQuery::new("duplicated", normalize_text("duplicated"), 10);
    let results = store.search(query).await.unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].entry_id, revived);
}

#[tokio::test]
async fn trim_alternatives_drops_oversized_alts_before_insert() {
    // Mirror the capture pipeline's budget enforcement at the storage
    // boundary: feed an entry whose primary fits but whose alternatives
    // would blow past `max_total_bytes`, trim it, and confirm the only
    // rows that land in SQLite are the ones that survived the trim. The
    // recomputed `representation_set_hash` keeps dedupe honest about
    // what storage actually wrote.
    use nagori_core::{
        ClipboardData, ClipboardRepresentation, ClipboardSequence, ClipboardSnapshot, ReadBudget,
        factory::compute_representation_set_hash,
    };

    let big_rtf = "{\\rtf1 ".to_owned() + &"a".repeat(2048) + "}";
    let snapshot = ClipboardSnapshot {
        sequence: ClipboardSequence::content_hash("trim-test"),
        captured_at: OffsetDateTime::now_utc(),
        source: None,
        representations: vec![
            ClipboardRepresentation {
                mime_type: "text/html".to_owned(),
                data: ClipboardData::Text("<p>hi</p>".to_owned()),
            },
            ClipboardRepresentation {
                mime_type: "text/plain".to_owned(),
                data: ClipboardData::Text("hi".to_owned()),
            },
            ClipboardRepresentation {
                mime_type: "application/rtf".to_owned(),
                data: ClipboardData::Text(big_rtf),
            },
        ],
    };
    let mut entry = EntryFactory::from_snapshot(snapshot).expect("snapshot should yield entry");
    let trimmed = entry.trim_alternatives_to_budget(ReadBudget::new(64, 64));
    assert!(trimmed, "RTF alternative should be trimmed");
    entry.metadata.representation_set_hash = Some(compute_representation_set_hash(
        &entry.pending_representations,
    ));

    let store = SqliteStore::open_memory().unwrap();
    let id = store.insert(entry).await.unwrap();

    let conn = store.conn().unwrap();
    let mime_types: Vec<String> = conn
        .prepare(
            "SELECT mime_type FROM entry_representations
             WHERE entry_id = ?1 ORDER BY ordinal ASC",
        )
        .unwrap()
        .query_map([id.to_string()], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(mime_types, vec!["text/html", "text/plain"]);
}

#[tokio::test]
async fn duplicate_live_insert_does_not_duplicate_search_rows() {
    let store = SqliteStore::open_memory().unwrap();
    let first = insert_text(&store, "deduped once").await;
    let again = insert_text(&store, "deduped once").await;
    assert_eq!(first, again);

    let conn = store.conn().unwrap();
    for table in ["search_documents", "search_fts"] {
        let sql = format!("SELECT COUNT(*) FROM {table}");
        let count: i64 = conn.query_row(&sql, [], |row| row.get(0)).unwrap();
        assert_eq!(count, 1, "{table} should only hold one row per live entry");
    }
}

#[tokio::test]
async fn duplicate_insert_at_equal_sensitivity_skips_the_ngram_rebuild() {
    // A re-copy of byte-identical content derives the exact same search
    // document, so the dedupe path must not pay the ngram DELETE + re-INSERT
    // (the most expensive write on the largest table) plus the FTS
    // delete+insert just to land identical rows. Prove the upsert is skipped
    // by clearing the ngram rows after the first insert: a re-running upsert
    // would regenerate them, while the skip leaves them cleared.
    let store = SqliteStore::open_memory().unwrap();
    let id = insert_text(&store, "ngram rebuild skip phrase").await;

    {
        let conn = store.conn().unwrap();
        let before: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM ngrams WHERE entry_id = ?1",
                params![id.to_string()],
                |row| row.get(0),
            )
            .unwrap();
        assert!(before > 0, "the first insert must populate the ngram index");
        conn.execute(
            "DELETE FROM ngrams WHERE entry_id = ?1",
            params![id.to_string()],
        )
        .unwrap();
    }

    let again = insert_text(&store, "ngram rebuild skip phrase").await;
    assert_eq!(again, id, "dedupe should reuse the row");

    let conn = store.conn().unwrap();
    let after: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM ngrams WHERE entry_id = ?1",
            params![id.to_string()],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        after, 0,
        "an equal-sensitivity dedupe must not rebuild the ngram index",
    );
}

#[tokio::test]
async fn duplicate_insert_at_equal_secret_sensitivity_refreshes_redacted_document() {
    // The ngram-skip optimization must NOT extend to a redacted level: equal
    // `Secret` rank does not imply an identical document, because redaction is
    // denylist-rule dependent. A re-capture of the same body that now redacts
    // more strongly must overwrite the stale (weaker) document — skipping it
    // would leave the previously-redacted token searchable.
    let store = SqliteStore::open_memory().unwrap();
    let body = "rotate xyzzytoken here";

    let mut first = EntryFactory::from_text(body);
    first.sensitivity = Sensitivity::Secret;
    // First capture left the token in the document (a weaker rule).
    first.search.preview = body.to_owned();
    first.search.normalized_text = normalize_text(body);
    let first_id = store.insert(first).await.unwrap();
    assert_eq!(
        store
            .search(SearchQuery::new(
                "xyzzytoken",
                normalize_text("xyzzytoken"),
                10
            ))
            .await
            .unwrap()
            .len(),
        1,
        "the token is searchable under the first, weaker redaction",
    );

    let mut second = EntryFactory::from_text(body);
    second.sensitivity = Sensitivity::Secret;
    // A stronger rule now scrubs the token entirely.
    second.search.preview = "rotate [redacted] here".to_owned();
    second.search.normalized_text = normalize_text("rotate [redacted] here");
    let second_id = store.insert(second).await.unwrap();
    assert_eq!(second_id, first_id, "dedupe should reuse the row");

    assert!(
        store
            .search(SearchQuery::new(
                "xyzzytoken",
                normalize_text("xyzzytoken"),
                10
            ))
            .await
            .unwrap()
            .is_empty(),
        "the equal-Secret re-capture must refresh to the stronger redaction",
    );
    let fetched = store.get(first_id).await.unwrap().expect("row exists");
    assert!(
        !fetched.search.normalized_text.contains("xyzzytoken"),
        "the stale token must not survive in the refreshed document",
    );
}

#[tokio::test]
async fn mark_deleted_purges_a_secret_row_immediately() {
    // A `Secret` row must not linger as a tombstone after an explicit delete:
    // deferring its physical purge to the maintenance sweep would leave the
    // cleartext body, blobs, and index on disk for up to the 30-minute
    // interval. `mark_deleted` hard-deletes a secret in place (cascade drops
    // its children), while a non-secret row keeps the cheap deferred tombstone.
    let store = SqliteStore::open_memory().unwrap();

    let mut secret = EntryFactory::from_text("sk-live-delete-me-now");
    secret.search.normalized_text = normalize_text(secret.plain_text().unwrap());
    secret.sensitivity = Sensitivity::Secret;
    let secret_id = store.insert(secret).await.unwrap();
    let unknown_id = insert_text(&store, "ordinary clipboard text").await;

    store.mark_deleted(secret_id).await.unwrap();
    store.mark_deleted(unknown_id).await.unwrap();

    {
        let conn = store.conn().unwrap();
        let secret_rows: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM entries WHERE id = ?1",
                params![secret_id.to_string()],
                |row| row.get(0),
            )
            .unwrap();
        let secret_reps: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM entry_representations WHERE entry_id = ?1",
                params![secret_id.to_string()],
                |row| row.get(0),
            )
            .unwrap();
        let unknown_rows: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM entries WHERE id = ?1",
                params![unknown_id.to_string()],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            secret_rows, 0,
            "a deleted secret must be physically purged, not tombstoned",
        );
        assert_eq!(
            secret_reps, 0,
            "the cascade must drop the secret's blobs too"
        );
        assert_eq!(
            unknown_rows, 1,
            "a non-secret delete keeps the deferred tombstone",
        );
    }

    // Only the non-secret tombstone is left for the deferred purge to reclaim.
    let purged = store.purge_deleted().await.unwrap();
    assert_eq!(
        purged, 1,
        "the secret was already gone before the sweep ran"
    );
}

#[tokio::test]
async fn delete_entries_rolls_back_every_row_when_a_later_one_fails() {
    // A failure on the second id must not leave the first one deleted: the
    // caller reports the whole call as failed, so a partial commit would lose
    // a row the user still sees as selected.
    let store = SqliteStore::open_memory().unwrap();
    let first = insert_text(&store, "bulk delete first").await;
    let second = insert_text(&store, "bulk delete second").await;
    {
        let conn = store.conn().unwrap();
        conn.execute_batch(&format!(
            "CREATE TRIGGER fail_second_delete BEFORE UPDATE ON entries
             WHEN OLD.id = '{second}'
             BEGIN SELECT RAISE(ABORT, 'injected failure'); END;"
        ))
        .unwrap();
    }

    let result = store.delete_entries(vec![first, second], false).await;
    assert!(result.is_err(), "the injected failure must surface");
    assert!(
        store.get(first).await.unwrap().is_some(),
        "the first row must survive a failure on a later one"
    );
    assert!(store.get(second).await.unwrap().is_some());
}

#[tokio::test]
async fn delete_entries_skips_missing_ids_and_purges_secrets() {
    let store = SqliteStore::open_memory().unwrap();
    let public = insert_text(&store, "bulk public row").await;
    let mut secret = EntryFactory::from_text("sk-live-bulk-secret");
    secret.sensitivity = Sensitivity::Secret;
    let secret = store.insert(secret).await.unwrap();
    let missing = nagori_core::EntryId::new();

    let deleted = store
        .delete_entries(vec![public, missing, secret, public], false)
        .await
        .unwrap();
    assert_eq!(deleted, vec![public, secret]);
    assert!(store.get(public).await.unwrap().is_none());
    assert_eq!(count_total(&store), 1, "only the public tombstone remains");
}

#[tokio::test]
async fn delete_entries_permanent_removes_rows_outright() {
    let store = SqliteStore::open_memory().unwrap();
    let first = insert_text(&store, "bulk permanent first").await;
    let second = insert_text(&store, "bulk permanent second").await;
    store.mark_deleted(second).await.unwrap();

    let deleted = store
        .delete_entries(vec![first, second], true)
        .await
        .unwrap();
    assert_eq!(deleted, vec![first, second]);
    assert_eq!(count_total(&store), 0);
}

#[tokio::test]
async fn delete_entries_rejects_requests_over_the_limit() {
    let store = SqliteStore::open_memory().unwrap();
    let kept = insert_text(&store, "bulk over limit").await;
    let mut ids = vec![kept];
    ids.extend((0..crate::MAX_BULK_DELETE).map(|_| nagori_core::EntryId::new()));

    let err = store.delete_entries(ids, false).await.unwrap_err();
    assert!(matches!(err, nagori_core::AppError::InvalidInput(_)));
    assert!(store.get(kept).await.unwrap().is_some());
}

/// Retention hard-deletes must leave nothing recoverable in the WAL
/// sidecar. `secure_delete` zeroes the freed pages in the main file, but
/// the pre-deletion content also lives in the historical WAL frames
/// written before the delete, and a passive autocheckpoint neither
/// truncates the WAL nor guarantees those frames are gone. The purge
/// contract (`checkpoint_truncate_after_purge`) therefore requires every
/// hard-delete path — retention included — to follow up with
/// `wal_checkpoint(TRUNCATE)`, which shrinks the sidecar to zero.
#[tokio::test]
async fn enforce_retention_count_truncates_wal_sidecar() {
    let temp = tempfile::tempdir().unwrap();
    let db_path = temp.path().join("nagori.sqlite");
    let store = SqliteStore::open(&db_path).unwrap();
    for index in 0..4 {
        insert_text(&store, &format!("retention wal row {index}")).await;
    }
    let wal_path = temp.path().join("nagori.sqlite-wal");
    assert!(
        wal_path.metadata().unwrap().len() > 0,
        "inserts must have written WAL frames for the truncate assertion to mean anything"
    );

    let removed = store.enforce_retention_count(1).await.unwrap();
    assert_eq!(removed, 3);
    assert_eq!(
        wal_path.metadata().unwrap().len(),
        0,
        "retention purge must checkpoint-truncate the WAL sidecar"
    );
}

/// The byte-budget purge selects eviction candidates in bounded rounds
/// (`TOTAL_BYTES_EVICTION_BATCH` oldest rows at a time) instead of loading
/// every live, unpinned row id into memory inside the write lock. Verify a
/// backlog larger than one round is still drained completely and that
/// pinned rows survive.
#[tokio::test]
async fn enforce_total_bytes_drains_backlog_across_eviction_rounds() {
    use super::super::maintenance::TOTAL_BYTES_EVICTION_BATCH;

    let store = SqliteStore::open_memory().unwrap();
    let backlog = usize::try_from(TOTAL_BYTES_EVICTION_BATCH).unwrap() + 5;
    for index in 0..backlog {
        insert_text(&store, &format!("eviction round row {index}")).await;
    }
    let pinned_id = insert_text(&store, "pinned survivor").await;
    store.set_pinned(pinned_id, true).await.unwrap();

    // A zero budget forces eviction of every unpinned row, which takes
    // more than one candidate round.
    let deleted = store.enforce_total_bytes(0).await.unwrap();
    assert_eq!(deleted, backlog, "every unpinned row should be evicted");
    assert!(
        store.get(pinned_id).await.unwrap().is_some(),
        "pinned rows must survive the byte budget"
    );
}

/// Pinned rows sit outside the byte budget: eviction cannot remove them, so
/// counting them would let a large pinned set push the total over the cap on
/// every sweep and evict all unpinned history each time.
#[tokio::test]
async fn enforce_total_bytes_ignores_pinned_bytes() {
    let store = SqliteStore::open_memory().unwrap();
    let pinned_id = insert_text(&store, &"p".repeat(1000)).await;
    store.set_pinned(pinned_id, true).await.unwrap();
    let recent_id = insert_text(&store, &"r".repeat(10)).await;

    // The pinned row alone is far over budget, but the unpinned history
    // fits, so nothing is evicted.
    let deleted = store.enforce_total_bytes(100).await.unwrap();
    assert_eq!(deleted, 0, "pinned bytes must not force eviction");
    assert!(store.get(pinned_id).await.unwrap().is_some());
    assert!(store.get(recent_id).await.unwrap().is_some());
}

/// With pins excluded, the budget trims unpinned history only down to the
/// cap: the oldest unpinned row goes, the newer one that fits stays.
#[tokio::test]
async fn enforce_total_bytes_trims_unpinned_to_budget_beside_large_pins() {
    let store = SqliteStore::open_memory().unwrap();
    let pinned_id = insert_text(&store, &"p".repeat(1000)).await;
    store.set_pinned(pinned_id, true).await.unwrap();
    let old_id = insert_text(&store, &"o".repeat(60)).await;
    backdate_entry(
        &store,
        old_id,
        OffsetDateTime::now_utc() - time::Duration::days(1),
    );
    let recent_id = insert_text(&store, &"r".repeat(60)).await;

    let deleted = store.enforce_total_bytes(100).await.unwrap();
    assert_eq!(deleted, 1);
    assert!(store.get(old_id).await.unwrap().is_none());
    assert!(store.get(recent_id).await.unwrap().is_some());
    assert!(store.get(pinned_id).await.unwrap().is_some());
}

/// Same-instant rows must leave largest-first (the `total_byte_count DESC`
/// tie-break): when freeing the budget needs only the big row of a
/// same-`created_at` pair, evicting the small one first would then take
/// the big one too — deleting two rows where one suffices.
#[tokio::test]
async fn enforce_total_bytes_evicts_largest_first_within_one_instant() {
    let store = SqliteStore::open_memory().unwrap();
    // Insert the large row first: without the tie-break, incidental scan
    // order returns the *later* insert first within one instant, so this
    // ordering is the one where dropping `total_byte_count DESC` would
    // evict the small row before the large one and the test would catch it.
    let large_id = insert_text(&store, &"l".repeat(1000)).await;
    let small_id = insert_text(&store, &"s".repeat(10)).await;
    let same_instant = OffsetDateTime::now_utc() - time::Duration::days(1);
    backdate_entry(&store, small_id, same_instant);
    backdate_entry(&store, large_id, same_instant);

    // 1010 bytes live; a 20-byte budget is satisfied by evicting the
    // 1000-byte row alone.
    let deleted = store.enforce_total_bytes(20).await.unwrap();
    assert_eq!(deleted, 1, "evicting the large row alone frees the budget");
    assert!(
        store.get(large_id).await.unwrap().is_none(),
        "the large same-instant row should be the one evicted"
    );
    assert!(
        store.get(small_id).await.unwrap().is_some(),
        "the small same-instant row should survive"
    );
}

/// Same WAL contract as above, for the byte-budget purge path.
#[tokio::test]
async fn enforce_total_bytes_truncates_wal_sidecar() {
    let temp = tempfile::tempdir().unwrap();
    let db_path = temp.path().join("nagori.sqlite");
    let store = SqliteStore::open(&db_path).unwrap();
    for index in 0..4 {
        insert_text(&store, &format!("byte budget wal row {index}")).await;
    }
    let wal_path = temp.path().join("nagori.sqlite-wal");
    assert!(
        wal_path.metadata().unwrap().len() > 0,
        "inserts must have written WAL frames for the truncate assertion to mean anything"
    );

    // A zero budget evicts every live, unpinned row.
    let removed = store.enforce_total_bytes(0).await.unwrap();
    assert_eq!(removed, 4);
    assert_eq!(
        wal_path.metadata().unwrap().len(),
        0,
        "byte-budget purge must checkpoint-truncate the WAL sidecar"
    );
}

#[tokio::test]
async fn enforce_total_bytes_includes_representation_payload() {
    // The retention budget must count every preserved representation
    // byte, not just the JSON envelope — otherwise a stream of large
    // images appears free and the policy never triggers eviction.
    use nagori_core::{
        ClipboardData, ClipboardRepresentation, ClipboardSequence, ClipboardSnapshot,
    };

    let store = SqliteStore::open_memory().unwrap();

    let big_image_bytes = {
        let mut bytes = vec![137u8, 80, 78, 71, 13, 10, 26, 10];
        bytes.resize(8 * 1024, 0xAB);
        bytes
    };
    let snapshot = ClipboardSnapshot {
        sequence: ClipboardSequence::content_hash("big-image"),
        captured_at: OffsetDateTime::now_utc(),
        source: None,
        representations: vec![ClipboardRepresentation {
            mime_type: "image/png".to_owned(),
            data: ClipboardData::Bytes(big_image_bytes.clone()),
        }],
    };
    let image_entry =
        EntryFactory::from_snapshot(snapshot).expect("png snapshot should build entry");
    let image_id = store.insert(image_entry).await.unwrap();
    let _ = insert_text(&store, "small").await;

    // 1 KiB budget is well below the image's 8 KiB body, so the image
    // row should be evicted while the text-shaped row survives.
    let deleted = store.enforce_total_bytes(1024).await.unwrap();
    assert!(deleted >= 1, "image row should be soft-deleted");
    let fetched = store.get(image_id).await.unwrap();
    assert!(
        fetched.is_none(),
        "image row should be soft-deleted by byte budget"
    );

    let entry_payload = store.get_payload(image_id).await.unwrap();
    assert!(entry_payload.is_none());
    // After eviction the live representation count drops to the
    // surviving text entry's single row.
    let live_rep_count: i64 = {
        let conn = store.conn().unwrap();
        conn.query_row(
            "SELECT COUNT(*) FROM entry_representations r
             JOIN entries e ON e.id = r.entry_id
             WHERE e.deleted_at IS NULL",
            [],
            |row| row.get(0),
        )
        .unwrap()
    };
    assert_eq!(
        live_rep_count, 1,
        "only the surviving text row's representation should remain live"
    );
    let _ = big_image_bytes;
}

async fn insert_from_app(store: &SqliteStore, text: &str, app: &str) -> nagori_core::EntryId {
    let mut entry = EntryFactory::from_text(text);
    entry.search.normalized_text = normalize_text(entry.plain_text().unwrap());
    entry.metadata.source = Some(nagori_core::SourceApp {
        bundle_id: None,
        name: Some(app.to_owned()),
        executable_path: None,
    });
    store.insert(entry).await.unwrap()
}

#[tokio::test]
async fn list_source_apps_covers_the_whole_history_most_recent_first() {
    let store = SqliteStore::open_memory().unwrap();
    let now = OffsetDateTime::now_utc();
    let old_editor = insert_from_app(&store, "old editor clip", "Editor").await;
    let terminal = insert_from_app(&store, "terminal clip", "Terminal").await;
    let new_editor = insert_from_app(&store, "new editor clip", "Editor").await;
    let browser = insert_from_app(&store, "browser clip", "Browser").await;
    let _unknown_source = insert_text(&store, "no source app").await;
    backdate_entry(&store, old_editor, now - time::Duration::days(400));
    backdate_entry(&store, terminal, now - time::Duration::days(90));
    backdate_entry(&store, new_editor, now - time::Duration::hours(1));
    backdate_entry(&store, browser, now - time::Duration::days(2));

    // Grouped by name and ordered by the newest entry from each app, however
    // old the app's other entries are.
    assert_eq!(
        store.list_source_apps(10).await.unwrap(),
        vec!["Editor", "Browser", "Terminal"]
    );
    assert_eq!(
        store.list_source_apps(2).await.unwrap(),
        vec!["Editor", "Browser"]
    );
}

#[tokio::test]
async fn list_source_apps_skips_deleted_and_blocked_rows() {
    let store = SqliteStore::open_memory().unwrap();
    let deleted = insert_from_app(&store, "deleted clip", "Gone").await;
    let blocked = insert_from_app(&store, "blocked clip", "Vault").await;
    let _kept = insert_from_app(&store, "kept clip", "Kept").await;
    store.mark_deleted(deleted).await.unwrap();
    {
        let conn = store.conn().unwrap();
        conn.execute(
            "UPDATE entries SET sensitivity = 'blocked' WHERE id = ?1",
            params![blocked.to_string()],
        )
        .unwrap();
    }
    assert_eq!(store.list_source_apps(10).await.unwrap(), vec!["Kept"]);
}

/// A large retention trim must leave room for a capture: a writer arriving
/// once the trim is under way — with a busy timeout far shorter than the
/// whole trim — has to get the lock between batches, while the trim is still
/// running, instead of waiting out the reclaim.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn retention_trim_lets_a_concurrent_writer_in_between_batches() {
    let temp = tempfile::tempdir().unwrap();
    let db_path = temp.path().join("nagori.sqlite");
    let batch = usize::try_from(super::super::maintenance::HARD_DELETE_BATCH).unwrap();
    let total = batch * 6;
    // Build the backlog in memory and write it out once. Committing each row to
    // a file took over a minute on the Windows CI runners; only the trim itself
    // needs the file.
    let seed = SqliteStore::open_memory().unwrap();
    for idx in 0..total {
        insert_text(&seed, &format!("retention contention row {idx}")).await;
    }
    seed.conn()
        .unwrap()
        .execute("VACUUM INTO ?1", params![db_path.to_str().unwrap()])
        .unwrap();
    drop(seed);
    let store = SqliteStore::open(&db_path).unwrap();
    let writer = rusqlite::Connection::open(&db_path).unwrap();
    writer
        .execute_batch("PRAGMA busy_timeout = 250; CREATE TABLE probe (n INTEGER);")
        .unwrap();
    let initial = i64::try_from(total).unwrap();

    let trimming = store.clone();
    let trim = tokio::spawn(async move { trimming.enforce_retention_count(1).await });
    let midway = tokio::task::spawn_blocking(move || {
        // Wait for the first batch to commit, so the write below lands while
        // the trim is demonstrably in progress.
        let started = std::time::Instant::now();
        loop {
            let live: i64 = writer
                .query_row("SELECT COUNT(*) FROM entries", [], |row| row.get(0))
                .unwrap();
            if live < initial {
                break;
            }
            assert!(
                started.elapsed() < std::time::Duration::from_secs(30),
                "the trim never committed a batch"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        writer
            .execute("INSERT INTO probe (n) VALUES (1)", [])
            .map_err(|err| format!("a write during the trim failed: {err}"))?;
        // The write succeeded before the trim finished: it got in between
        // batches rather than after the whole reclaim.
        let live: i64 = writer
            .query_row("SELECT COUNT(*) FROM entries", [], |row| row.get(0))
            .unwrap();
        Ok::<_, String>(live)
    });

    let live_after_write = midway.await.unwrap().unwrap();
    assert!(
        live_after_write > 1,
        "the write must land before the trim completes, saw {live_after_write} rows left"
    );
    assert_eq!(trim.await.unwrap().unwrap(), total - 1);
}

/// Five entries, oldest first: two that fit one hard-delete round together,
/// one larger than a whole round, and two that do not fit one together.
async fn insert_sized_backlog(store: &SqliteStore) -> Vec<nagori_core::EntryId> {
    let limit = usize::try_from(super::super::maintenance::HARD_DELETE_BATCH_BYTES).unwrap();
    let now = OffsetDateTime::now_utc();
    let mut ids = Vec::new();
    for (idx, size) in [limit / 2, limit / 2, limit + 1, limit / 2 + 1, limit / 2]
        .into_iter()
        .enumerate()
    {
        let mut text = format!("{idx} ");
        text.push_str(&"a".repeat(size - text.len()));
        let id = insert_text(store, &text).await;
        let age = i64::try_from(10 - idx).unwrap();
        backdate_entry(store, id, now - time::Duration::seconds(age));
        ids.push(id);
    }
    ids
}

/// What a deleted row costs follows its size, so a round is held to a payload
/// size as well as a row count, and a row over that size goes on its own.
#[tokio::test]
async fn hard_delete_rounds_are_limited_by_payload_size() {
    use super::super::maintenance::{DeleteRound, delete_round};

    let store = SqliteStore::open_memory().unwrap();
    insert_sized_backlog(&store).await;
    let mut conn = store.conn().unwrap();
    for (removed, done) in [(2, false), (1, false), (1, false), (1, true)] {
        assert_eq!(
            delete_round(
                &mut conn,
                "SELECT id, total_byte_count FROM entries ORDER BY created_at",
                [],
            )
            .unwrap(),
            DeleteRound { removed, done }
        );
    }
}

#[tokio::test]
async fn byte_budget_rounds_are_limited_by_payload_size() {
    use super::super::maintenance::{DeleteRound, evict_total_bytes_round};

    let store = SqliteStore::open_memory().unwrap();
    let ids = insert_sized_backlog(&store).await;
    let budget = super::super::maintenance::HARD_DELETE_BATCH_BYTES / 2;
    {
        let mut conn = store.conn().unwrap();
        for (removed, done) in [(2, false), (1, false), (1, true)] {
            assert_eq!(
                evict_total_bytes_round(&mut conn, budget).unwrap(),
                DeleteRound { removed, done }
            );
        }
    }
    assert_eq!(count_total(&store), 1);
    assert!(store.get(ids[4]).await.unwrap().is_some());
}

#[tokio::test]
async fn bulk_deletes_drain_a_backlog_of_large_entries() {
    let store = SqliteStore::open_memory().unwrap();
    let ids = insert_sized_backlog(&store).await;
    assert_eq!(store.enforce_retention_count(1).await.unwrap(), 4);
    assert!(store.get(ids[4]).await.unwrap().is_some());

    let store = SqliteStore::open_memory().unwrap();
    insert_sized_backlog(&store).await;
    assert_eq!(store.enforce_total_bytes(0).await.unwrap(), 5);
    assert_eq!(count_total(&store), 0);
}

#[tokio::test]
async fn replace_content_rewrites_body_and_index_but_keeps_identity() {
    use nagori_core::{EntryLabel, SearchQuery};

    let store = SqliteStore::open_memory().unwrap();
    let id = insert_text(&store, "Dear team, the release is on Monday.").await;
    store.set_pinned(id, true).await.unwrap();
    store
        .set_label(id, Some(EntryLabel::new("release note", &[]).unwrap()))
        .await
        .unwrap();
    let before = store.get(id).await.unwrap().unwrap();

    let mut replacement = EntryFactory::from_text("Dear team, the release moved to Friday.");
    replacement.search.normalized_text = normalize_text(replacement.plain_text().unwrap());
    store
        .replace_content(id, before.metadata.content_hash.value.clone(), replacement)
        .await
        .unwrap();

    let after = store.get(id).await.unwrap().unwrap();
    assert_eq!(
        after.plain_text(),
        Some("Dear team, the release moved to Friday.")
    );
    assert_eq!(after.metadata.created_at, before.metadata.created_at);
    assert!(after.lifecycle.pinned);
    assert_eq!(
        store.get_label(id).await.unwrap().unwrap().name,
        "release note"
    );
    let reps = store.list_representations(id).await.unwrap();
    assert_eq!(reps.len(), 1);
    assert_eq!(reps[0].mime_type, "text/plain");
    assert!(matches!(
        &reps[0].data,
        nagori_core::RepresentationDataRef::InlineText(text)
            if text == "Dear team, the release moved to Friday."
    ));

    let old = store
        .search(SearchQuery::new("monday", "monday", 10))
        .await
        .unwrap();
    assert!(
        old.iter().all(|r| r.entry_id != id),
        "old body still indexed"
    );
    let new = store
        .search(SearchQuery::new("friday", "friday", 10))
        .await
        .unwrap();
    assert_eq!(new[0].entry_id, id);
}

#[tokio::test]
async fn replace_content_refuses_a_body_another_entry_holds() {
    let store = SqliteStore::open_memory().unwrap();
    let id = insert_text(&store, "first").await;
    insert_text(&store, "second").await;
    let mut replacement = EntryFactory::from_text("second");
    replacement.search.normalized_text = normalize_text("second");
    assert!(matches!(
        store
            .replace_content(id, body_hash("first"), replacement)
            .await,
        Err(AppError::InvalidInput(_))
    ));
    assert_eq!(
        store.get(id).await.unwrap().unwrap().plain_text(),
        Some("first")
    );
}

#[tokio::test]
async fn get_entry_source_reads_the_source_app_and_sensitivity_of_a_live_entry() {
    use nagori_core::{Sensitivity, SourceApp};

    let store = SqliteStore::open_memory().unwrap();
    let mut entry = EntryFactory::from_text("from an app");
    entry.search.normalized_text = normalize_text(entry.plain_text().unwrap());
    let source = SourceApp {
        bundle_id: Some("com.example.editor".to_owned()),
        name: Some("Editor".to_owned()),
        executable_path: None,
    };
    entry.metadata.source = Some(source.clone());
    let id = store.insert(entry).await.unwrap();
    assert_eq!(
        store.get_entry_source(id).await.unwrap(),
        Some((Some(source), Sensitivity::Unknown))
    );

    let bare = insert_text(&store, "no app recorded").await;
    assert_eq!(
        store.get_entry_source(bare).await.unwrap(),
        Some((None, Sensitivity::Unknown))
    );

    store.mark_deleted(id).await.unwrap();
    assert_eq!(store.get_entry_source(id).await.unwrap(), None);
}

#[tokio::test]
async fn naming_an_entry_pins_it_and_clearing_the_name_keeps_the_pin() {
    use nagori_core::EntryLabel;

    let store = SqliteStore::open_memory().unwrap();
    let id = insert_text(&store, "123-4567 Tokyo").await;
    store
        .set_label(id, Some(EntryLabel::new("shipping", &[]).unwrap()))
        .await
        .unwrap();
    assert!(store.get(id).await.unwrap().unwrap().lifecycle.pinned);

    store.set_label(id, None).await.unwrap();
    assert!(store.get(id).await.unwrap().unwrap().lifecycle.pinned);
    assert_eq!(store.get_label(id).await.unwrap(), None);
}

#[tokio::test]
async fn a_name_is_not_kept_when_pinning_the_entry_fails() {
    use nagori_core::EntryLabel;

    let store = SqliteStore::open_memory().unwrap();
    let id = insert_text(&store, "123-4567 Tokyo").await;
    store
        .conn()
        .unwrap()
        .execute_batch(
            "CREATE TEMP TRIGGER refuse_pin BEFORE UPDATE OF pinned ON entries
             BEGIN SELECT RAISE(ABORT, 'pin refused'); END;",
        )
        .unwrap();

    let err = store
        .set_label(id, Some(EntryLabel::new("shipping", &[]).unwrap()))
        .await
        .expect_err("the pin fails, so naming fails");
    assert!(err.to_string().contains("pin refused"), "{err}");
    assert_eq!(store.get_label(id).await.unwrap(), None);
    assert!(!store.get(id).await.unwrap().unwrap().lifecycle.pinned);
}

fn body_hash(text: &str) -> String {
    EntryFactory::from_text(text).metadata.content_hash.value
}

#[tokio::test]
async fn replace_content_refuses_an_edit_of_an_older_body() {
    let store = SqliteStore::open_memory().unwrap();
    let id = insert_text(&store, "first").await;
    store
        .replace_content(id, body_hash("first"), EntryFactory::from_text("second"))
        .await
        .unwrap();
    assert!(matches!(
        store
            .replace_content(id, body_hash("first"), EntryFactory::from_text("third"))
            .await,
        Err(AppError::EntriesChanged)
    ));
    let (entry, representations) = store
        .get_with_representations(id)
        .await
        .unwrap()
        .expect("live entry");
    assert_eq!(entry.plain_text(), Some("second"));
    assert!(matches!(
        &representations[..],
        [only] if matches!(
            &only.data,
            nagori_core::RepresentationDataRef::InlineText(text) if text == "second"
        )
    ));

    store.mark_deleted(id).await.unwrap();
    assert!(store.get_with_representations(id).await.unwrap().is_none());
    assert!(matches!(
        store
            .replace_content(id, body_hash("second"), EntryFactory::from_text("third"))
            .await,
        Err(AppError::NotFound)
    ));
}
