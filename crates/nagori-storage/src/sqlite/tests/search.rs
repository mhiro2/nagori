use nagori_core::{
    AppError, ContentKind, EntryFactory, EntryId, EntryRepository, FtsQueryMode,
    MAX_ENTRY_SIZE_BYTES, MAX_SEARCH_CANDIDATE_BYTES, PREVIEW_MAX_CHARS, RankReason, RecentOrder,
    SearchCandidate, SearchCandidateBudget, SearchFilters, SearchMode, SearchQuery, TextMatch,
};
use nagori_search::normalize_text;
use time::OffsetDateTime;

use super::super::*;

use super::super::convert::fts_query;
use super::{backdate_entry, insert_text};

#[test]
fn fts_query_wraps_alnum_tokens_in_quotes() {
    assert_eq!(
        fts_query("hello world", FtsQueryMode::WholeToken),
        r#""hello" "world""#
    );
    assert_eq!(
        fts_query("hello world", FtsQueryMode::AsciiPrefix),
        r#""hello"* "world"*"#
    );
    assert_eq!(
        fts_query("a ap app", FtsQueryMode::AsciiPrefix),
        r#""a" "ap" "app"*"#
    );
    assert_eq!(
        fts_query("hello-world 検索", FtsQueryMode::AsciiPrefix),
        r#""hello-world" "検索""#
    );
}

#[test]
fn fts_query_strips_fts5_metacharacters() {
    // `(`, `)`, `:`, `*`, `"` are all FTS5-meaningful outside a
    // phrase string. They must not survive into the rendered MATCH
    // expression — even quoted, an unmatched `"` would corrupt the
    // expression, and `:` could be parsed as a column filter when
    // we later switch to column-scoped queries.
    assert_eq!(
        fts_query("foo:bar", FtsQueryMode::WholeToken),
        r#""foo" "bar""#
    );
    assert_eq!(fts_query("foo*", FtsQueryMode::WholeToken), r#""foo""#);
    assert_eq!(fts_query("(foo)", FtsQueryMode::WholeToken), r#""foo""#);
    assert_eq!(
        fts_query(r#"say "hi""#, FtsQueryMode::WholeToken),
        r#""say" "hi""#
    );
    assert_eq!(
        fts_query("foo:bar*", FtsQueryMode::AsciiPrefix),
        r#""foo"* "bar"*"#
    );
    assert_eq!(
        fts_query(r#"say "hi""#, FtsQueryMode::AsciiPrefix),
        r#""say"* "hi""#
    );
}

#[test]
fn fts_query_returns_empty_for_pure_punctuation() {
    // A query that collapses to zero tokens must produce the empty
    // string so the caller can short-circuit before issuing an
    // invalid FTS5 MATCH (the tokenizer would otherwise reject a
    // phrase that yields no terms).
    assert!(fts_query("(", FtsQueryMode::AsciiPrefix).is_empty());
    assert!(fts_query(":*", FtsQueryMode::AsciiPrefix).is_empty());
    assert!(fts_query("\"\"", FtsQueryMode::AsciiPrefix).is_empty());
    assert!(fts_query("   ", FtsQueryMode::AsciiPrefix).is_empty());
}

#[tokio::test]
async fn sqlite_computes_typed_text_matches_without_projecting_document_text() {
    use nagori_core::SearchCandidateProvider;
    use tokio_util::sync::CancellationToken;

    let store = SqliteStore::open_memory().unwrap();
    let exact = insert_text(&store, "needle").await;
    let prefix = insert_text(&store, "needle prefix").await;
    let substring = insert_text(&store, "before needle after").await;
    let candidates = store
        .substring_candidates(
            "needle",
            &SearchFilters::default(),
            SearchCandidateBudget::new(10, 64 * 1024),
            false,
            &CancellationToken::new(),
        )
        .await
        .unwrap();

    let signal = |id| {
        candidates
            .iter()
            .find(|candidate| candidate.entry_id == id)
            .map(|candidate| candidate.text_match)
    };
    assert_eq!(signal(exact), Some(TextMatch::Exact));
    assert_eq!(signal(prefix), Some(TextMatch::Prefix));
    assert_eq!(signal(substring), Some(TextMatch::Substring));
}

#[tokio::test]
async fn maximum_length_document_has_constant_size_candidate_projection() {
    use nagori_core::SearchCandidateProvider;
    use tokio_util::sync::CancellationToken;

    let store = SqliteStore::open_memory().unwrap();
    let text = format!("needle {}", "x".repeat(MAX_ENTRY_SIZE_BYTES - 7));
    let id = insert_text(&store, &text).await;
    let candidates = store
        .substring_candidates(
            "needle",
            &SearchFilters::default(),
            SearchCandidateBudget::new(10, 64 * 1024),
            false,
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    let candidate = candidates
        .iter()
        .find(|candidate| candidate.entry_id == id)
        .expect("maximum-length document should match");

    assert_eq!(candidate.text_match, TextMatch::Prefix);
    assert_eq!(candidate.normalized_char_count, text.len());
    assert_eq!(candidate.owned_byte_count(), 0);

    let rows = store
        .candidates_by_id(&[id], &SearchFilters::default(), &CancellationToken::new())
        .await
        .unwrap();
    assert!(rows[0].preview.chars().count() <= PREVIEW_MAX_CHARS);
    assert!(rows[0].owned_byte_count() < 4 * 1024);
}

#[test]
fn char_count_agrees_with_rust() {
    let store = SqliteStore::open_memory().unwrap();
    let conn = store.conn().unwrap();
    let long = "障害🦀é\u{301}a".repeat(500);
    for text in [
        "",
        "ascii",
        "nul\0after",
        "日本語テキスト",
        "e\u{301}",
        "🦀👩‍💻",
        long.as_str(),
    ] {
        let counted: i64 = conn
            .query_row("SELECT char_count(?1)", [text], |row| row.get(0))
            .unwrap();
        assert_eq!(usize::try_from(counted).unwrap(), text.chars().count());
    }
    let missing: i64 = conn
        .query_row("SELECT char_count(NULL)", [], |row| row.get(0))
        .unwrap();
    assert_eq!(missing, 0);
}

#[tokio::test]
async fn recent_candidate_recovers_bounded_preview_when_search_document_is_missing() {
    use nagori_core::SearchCandidateProvider;
    use tokio_util::sync::CancellationToken;

    let store = SqliteStore::open_memory().unwrap();
    // Raw newlines and whitespace runs must collapse exactly like a stored
    // preview, and the truncation must end in the same ellipsis.
    let text = format!("legacy\n\n  preview\t{}", "x".repeat(PREVIEW_MAX_CHARS));
    let id = insert_text(&store, &text).await;
    store
        .conn()
        .unwrap()
        .execute(
            "DELETE FROM search_documents WHERE entry_id = ?1",
            rusqlite::params![id.to_string()],
        )
        .unwrap();

    let candidates = store
        .recent_entries(
            &SearchFilters::default(),
            RecentOrder::ByRecency,
            SearchCandidateBudget::new(10, 64 * 1024),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    let candidate = candidates
        .iter()
        .find(|candidate| candidate.entry_id == id)
        .expect("entry without a search document should remain visible");

    assert_eq!(
        candidate.preview,
        nagori_core::make_preview(&text, PREVIEW_MAX_CHARS)
    );
    assert!(candidate.preview.starts_with("legacy preview x"));
    assert!(candidate.preview.ends_with('…'));
    assert_eq!(candidate.preview.chars().count(), PREVIEW_MAX_CHARS);
}

#[tokio::test]
async fn recent_candidate_never_recovers_a_secret_preview_from_the_raw_body() {
    // A `StoreFull` secret keeps its raw body next to a redacted preview; the
    // bounded fallback for a missing search document must not read the body.
    use nagori_core::{SearchCandidateProvider, Sensitivity};
    use tokio_util::sync::CancellationToken;

    let store = SqliteStore::open_memory().unwrap();
    let mut secret = EntryFactory::from_text("sk-live-very-secret-token");
    secret.sensitivity = Sensitivity::Secret;
    secret.search.preview = "sk-live-[redacted]".to_owned();
    let id = store.insert(secret).await.unwrap();
    store
        .conn()
        .unwrap()
        .execute(
            "DELETE FROM search_documents WHERE entry_id = ?1",
            rusqlite::params![id.to_string()],
        )
        .unwrap();

    let candidates = store
        .recent_entries(
            &SearchFilters::default(),
            RecentOrder::ByRecency,
            SearchCandidateBudget::new(10, 64 * 1024),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    let candidate = candidates
        .iter()
        .find(|candidate| candidate.entry_id == id)
        .expect("the secret row stays listed");
    assert!(
        !candidate.preview.contains("very-secret-token"),
        "raw secret recovered into the preview: {:?}",
        candidate.preview
    );
}

#[tokio::test]
async fn only_rows_a_combined_copy_takes_carry_their_body_hash() {
    // The hash of a protected body would let whoever sees the row confirm a
    // guess at it.
    use nagori_core::{SearchCandidateProvider, Sensitivity};
    use tokio_util::sync::CancellationToken;

    let store = SqliteStore::open_memory().unwrap();
    let mut expected = std::collections::HashMap::new();
    for (text, sensitivity) in [
        ("plain", Sensitivity::Public),
        ("unclassified", Sensitivity::Unknown),
        ("personal", Sensitivity::Private),
        ("secret", Sensitivity::Secret),
    ] {
        let mut entry = EntryFactory::from_text(text);
        entry.sensitivity = sensitivity;
        let joins = matches!(sensitivity, Sensitivity::Public | Sensitivity::Unknown);
        let hash = joins.then(|| entry.metadata.content_hash.value.clone());
        expected.insert(store.insert(entry).await.unwrap(), hash);
    }

    let candidates = store
        .recent_entries(
            &SearchFilters::default(),
            RecentOrder::ByRecency,
            SearchCandidateBudget::new(10, 64 * 1024),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    let carried: std::collections::HashMap<_, _> = candidates
        .into_iter()
        .map(|candidate| (candidate.entry_id, candidate.content_hash))
        .collect();
    assert_eq!(carried, expected);
}

#[tokio::test]
async fn candidate_collection_honours_byte_budget_across_thousands_of_rows() {
    use nagori_core::SearchCandidateProvider;
    use tokio_util::sync::CancellationToken;

    const ROW_COUNT: usize = 5_000;
    const BYTE_BUDGET: usize = 64 * 1024;
    let store = SqliteStore::open_memory().unwrap();
    let preview = "🦀".repeat(PREVIEW_MAX_CHARS);
    let metadata = "界".repeat(nagori_core::CANDIDATE_METADATA_MAX_CHARS);
    {
        let mut conn = store.conn().unwrap();
        let tx = conn.transaction().unwrap();
        for index in 0..ROW_COUNT {
            let id = EntryId::new().to_string();
            let normalized = format!("candidate {index}");
            tx.execute(
                "INSERT INTO entries (
                    id, content_kind, content_json, source_app_name, content_hash,
                    representation_set_hash, sensitivity, created_at, updated_at
                 ) VALUES (?1, 'text', '{}', ?2, ?1, ?1, 'public', ?3, ?3)",
                rusqlite::params![id, metadata, "2026-01-01T00:00:00Z"],
            )
            .unwrap();
            tx.execute(
                "INSERT INTO search_documents
                    (entry_id, preview, normalized_text, language)
                 VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![id, preview, normalized, metadata],
            )
            .unwrap();
        }
        tx.commit().unwrap();
    }

    let candidates = store
        .recent_entries(
            &SearchFilters::default(),
            RecentOrder::ByRecency,
            SearchCandidateBudget::new(ROW_COUNT, BYTE_BUDGET),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    let allocation_bytes = candidates
        .capacity()
        .saturating_mul(std::mem::size_of::<SearchCandidate>())
        .saturating_add(
            candidates
                .iter()
                .map(SearchCandidate::owned_byte_count)
                .sum::<usize>(),
        );

    assert!(!candidates.is_empty());
    assert!(candidates.len() < ROW_COUNT);
    assert!(allocation_bytes <= BYTE_BUDGET);
    assert!(
        candidates
            .iter()
            .all(|candidate| candidate.preview.chars().count() <= PREVIEW_MAX_CHARS)
    );
}

#[tokio::test]
async fn stores_and_searches_japanese_text() {
    let store = SqliteStore::open_memory().unwrap();
    let mut entry = EntryFactory::from_text("クリップボード履歴");
    entry.search.normalized_text = normalize_text(entry.plain_text().unwrap());
    let id = store.insert(entry).await.unwrap();

    let query = SearchQuery::new("クリップ", normalize_text("クリップ"), 10);
    let results = store.search(query).await.unwrap();
    assert_eq!(results[0].entry_id, id);
}

#[tokio::test]
async fn katakana_entry_is_found_by_hiragana_query() {
    // Kana folding lives in the ngram generator: a Katakana clip and a
    // Hiragana query share folded grams even though `normalize_text` (NFKC)
    // leaves the two scripts distinct.
    let store = SqliteStore::open_memory().unwrap();
    let id = insert_text(&store, "クリップボード履歴").await;

    let query = SearchQuery::new("くりっぷ", normalize_text("くりっぷ"), 10);
    let results = store.search(query).await.unwrap();
    assert!(
        results.iter().any(|r| r.entry_id == id),
        "hiragana query should recall the katakana entry via folded ngrams",
    );
}

#[tokio::test]
async fn single_kanji_query_recalls_entry() {
    // A lone ideograph matches the document-side Han 1-gram, so it recalls
    // even though `unicode61` FTS collapses the run to one token and the
    // 2/3-gram path needs ≥ 2 chars.
    let store = SqliteStore::open_memory().unwrap();
    let id = insert_text(&store, "設計資料のメモ").await;

    let query = SearchQuery::new("設", normalize_text("設"), 10);
    let results = store.search(query).await.unwrap();
    assert!(
        results.iter().any(|r| r.entry_id == id),
        "single-kanji query should recall the entry via the Han 1-gram",
    );
}

#[tokio::test]
async fn rebuild_stale_ngrams_drains_and_restamps() {
    // Simulate a pre-upgrade document: grams produced by an older generator
    // and a stale per-row version marker. The background rebuild must
    // regenerate the grams from the stored normalized_text and restamp the
    // row, without touching normalized_text / preview.
    let store = SqliteStore::open_memory().unwrap();
    let id = insert_text(&store, "設計資料のメモ").await;
    let (preview_before, normalized_before) = {
        let conn = store.conn().unwrap();
        conn.execute("DELETE FROM ngrams", []).unwrap();
        conn.execute("UPDATE search_documents SET ngram_index_version = 0", [])
            .unwrap();
        conn.query_row(
            "SELECT preview, normalized_text FROM search_documents WHERE entry_id = ?1",
            rusqlite::params![id.to_string()],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .unwrap()
    };

    assert_eq!(store.pending_ngram_rebuild().await.unwrap(), 1);

    let mut drained = 0;
    loop {
        let n = store.rebuild_stale_ngrams().await.unwrap();
        if n == 0 {
            break;
        }
        drained += n;
    }
    assert_eq!(drained, 1);
    assert_eq!(store.pending_ngram_rebuild().await.unwrap(), 0);

    // Grams regenerated, and preview/normalized_text untouched.
    let conn = store.conn().unwrap();
    let gram_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM ngrams", [], |row| row.get(0))
        .unwrap();
    assert!(gram_count > 0, "rebuild should regenerate grams");
    let (preview_after, normalized_after): (String, String) = conn
        .query_row(
            "SELECT preview, normalized_text FROM search_documents WHERE entry_id = ?1",
            rusqlite::params![id.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(preview_before, preview_after);
    assert_eq!(normalized_before, normalized_after);
}

#[tokio::test]
async fn rebuild_stale_ngrams_drains_while_another_connection_commits() {
    // Another connection (a capture) holds the write lock when a batch starts
    // and commits while the batch waits for it. The batch must still apply
    // and the backlog drain to zero, instead of failing to upgrade a read
    // snapshot the commit made stale.
    let temp = tempfile::tempdir().unwrap();
    let db_path = temp.path().join("nagori.sqlite");
    let store = SqliteStore::open(&db_path).unwrap();
    let refreshed = insert_text(&store, "設計資料のメモ").await;
    let stale = insert_text(&store, "週次レポートの下書き").await;
    {
        let conn = store.conn().unwrap();
        conn.execute("DELETE FROM ngrams", []).unwrap();
        conn.execute("UPDATE search_documents SET ngram_index_version = 0", [])
            .unwrap();
    }
    assert_eq!(store.pending_ngram_rebuild().await.unwrap(), 2);

    let (locked_tx, locked_rx) = std::sync::mpsc::channel();
    let writer_path = db_path.clone();
    let refreshed_id = refreshed.to_string();
    let writer = std::thread::spawn(move || {
        let conn = rusqlite::Connection::open(writer_path).unwrap();
        conn.execute_batch("BEGIN IMMEDIATE").unwrap();
        locked_tx.send(()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        // A capture refreshing one of the rows meanwhile.
        conn.execute(
            "UPDATE search_documents SET ngram_index_version = ?1 WHERE entry_id = ?2",
            rusqlite::params![super::super::search::NGRAM_INDEX_VERSION, refreshed_id],
        )
        .unwrap();
        conn.execute_batch("COMMIT").unwrap();
    });
    locked_rx.recv().unwrap();

    let mut rounds = 0;
    while store.rebuild_stale_ngrams().await.unwrap() > 0 {
        rounds += 1;
        assert!(rounds < 10, "the backlog does not drain");
    }
    writer.join().unwrap();
    assert_eq!(store.pending_ngram_rebuild().await.unwrap(), 0);
    let conn = store.conn().unwrap();
    let grams: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM ngrams WHERE entry_id = ?1",
            rusqlite::params![stale.to_string()],
            |row| row.get(0),
        )
        .unwrap();
    assert!(grams > 0, "the stale row is rebuilt");
}

#[tokio::test]
async fn pinned_only_filter_excludes_others() {
    let store = SqliteStore::open_memory().unwrap();
    let pinned_id = insert_text(&store, "pinned snippet").await;
    store.set_pinned(pinned_id, true).await.unwrap();
    let _other = insert_text(&store, "regular snippet").await;

    let mut query = SearchQuery::new("snippet", normalize_text("snippet"), 10);
    query.filters = SearchFilters {
        pinned_only: true,
        ..Default::default()
    };
    let results = store.search(query).await.unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].entry_id, pinned_id);
}

#[tokio::test]
async fn exact_mode_skips_fts_only_matches() {
    let store = SqliteStore::open_memory().unwrap();
    let _ = insert_text(&store, "the quick brown fox").await;

    let mut query = SearchQuery::new("qui ck", normalize_text("qui ck"), 10);
    query.mode = SearchMode::Exact;
    let exact = store.search(query.clone()).await.unwrap();
    assert!(exact.is_empty());

    // Fuzzy keeps ASCII ngram recall, so the whitespace-insensitive match
    // on `quick` still surfaces there. Auto deliberately does not — see
    // `auto_skips_ascii_ngram_only_match`.
    query.mode = SearchMode::Fuzzy;
    let fuzzy = store.search(query).await.unwrap();
    assert!(!fuzzy.is_empty());
}

#[tokio::test]
async fn auto_skips_ascii_ngram_only_match() {
    // Regression for the ngram fan-out fix: the Auto/Hybrid plan must
    // not run ASCII ngram. `qui ck` reaches `the quick brown fox` only via
    // whitespace-stripped ngram overlap (`quick`) — FTS prefix-matches `qui`
    // but cannot match a token beginning with `ck`, and the substring scan
    // looks for the literal `qui ck`. So Auto still returns nothing; arbitrary
    // ASCII infix/typo recall lives in explicit Fuzzy.
    let store = SqliteStore::open_memory().unwrap();
    let _ = insert_text(&store, "the quick brown fox").await;

    let mut query = SearchQuery::new("qui ck", normalize_text("qui ck"), 10);
    query.mode = SearchMode::Auto;
    let auto = store.search(query).await.unwrap();
    assert!(
        auto.is_empty(),
        "Auto no longer chases ASCII ngram-only matches",
    );
}

#[tokio::test]
async fn fts_prefix_expansion_admits_whole_token_hits_before_the_limit() {
    use nagori_core::SearchCandidateProvider;
    use tokio_util::sync::CancellationToken;

    const PREFIX_ONLY_ROWS: usize = 40;
    const LIMIT: usize = 5;
    let store = SqliteStore::open_memory().unwrap();
    // A long document holding the exact token scores worse under bm25 than
    // short, repetitive prefix-only documents; the whole-token partition must
    // still admit it ahead of them.
    let exact = insert_text(
        &store,
        &format!("clip {}", "unrelated filler words ".repeat(40)),
    )
    .await;
    for index in 0..PREFIX_ONLY_ROWS {
        insert_text(&store, &format!("clipboard clipboard clipboard {index}")).await;
    }

    let hits = store
        .fulltext_candidates(
            "clip",
            &SearchFilters::default(),
            SearchCandidateBudget::new(LIMIT, MAX_SEARCH_CANDIDATE_BYTES),
            FtsQueryMode::AsciiPrefix,
            &CancellationToken::new(),
        )
        .await
        .unwrap();

    assert_eq!(hits.len(), LIMIT);
    assert_eq!(
        hits[0].candidate.entry_id, exact,
        "the exact-token document must be admitted first",
    );
}

#[tokio::test]
async fn auto_ascii_prefix_recalls_entry_older_than_substring_window() {
    use nagori_core::SearchCandidateProvider;
    use tokio_util::sync::CancellationToken;

    let store = SqliteStore::open_memory().unwrap();
    let oldest = insert_text(&store, "clipboard archive sentinel").await;
    backdate_entry(
        &store,
        oldest,
        OffsetDateTime::from_unix_timestamp(0).unwrap(),
    );

    fill_substring_window(&store);

    let substring = |query: &'static str, bounded: bool| {
        let store = store.clone();
        async move {
            store
                .substring_candidates(
                    query,
                    &SearchFilters::default(),
                    SearchCandidateBudget::new(10, MAX_SEARCH_CANDIDATE_BYTES),
                    bounded,
                    &CancellationToken::new(),
                )
                .await
                .unwrap()
                .iter()
                .any(|candidate| candidate.entry_id == oldest)
        }
    };
    assert!(
        !substring("cl", true).await,
        "a two-character scan must stay inside the 5,000-entry LIKE window",
    );
    assert!(
        substring("cl", false).await,
        "the same direct substring must match when the window is disabled",
    );
    assert!(
        substring("clip", true).await,
        "the trigram index must recall a three-character substring beyond the window",
    );

    let auto = store
        .search(SearchQuery::new("clip", normalize_text("clip"), 10))
        .await
        .unwrap();
    let recalled = auto
        .iter()
        .find(|result| result.entry_id == oldest)
        .expect("Auto should recall the old row through an ASCII FTS prefix");
    assert!(recalled.rank_reason.contains(&RankReason::PrefixMatch));

    let mut fulltext_query = SearchQuery::new("clip", normalize_text("clip"), 10);
    fulltext_query.mode = SearchMode::FullText;
    assert!(
        store.search(fulltext_query).await.unwrap().is_empty(),
        "explicit FullText must retain whole-token semantics",
    );
}

#[tokio::test]
async fn ngram_cjk_only_mode_drops_ascii_grams() {
    // Directly pins the gram filter. `CjkOnly` (the Auto/Hybrid policy)
    // keeps only CJK-bearing grams, so a pure-ASCII query yields nothing
    // while a mixed query still matches on its CJK / boundary grams. The
    // `Full` mode (explicit Fuzzy) keeps ASCII grams so the same ASCII
    // query matches there.
    use nagori_core::{NgramQueryMode, SearchCandidateProvider};
    use tokio_util::sync::CancellationToken;
    let store = SqliteStore::open_memory().unwrap();
    let cancel = CancellationToken::new();
    let mixed = {
        let mut entry = EntryFactory::from_text("メモ alpha 設計");
        entry.search.normalized_text = normalize_text(entry.plain_text().unwrap());
        store.insert(entry).await.unwrap()
    };
    let ascii = insert_text(&store, "needle in a haystack").await;

    // Pure-ASCII query under CjkOnly: every gram is filtered out → empty.
    let ascii_cjk_only = store
        .ngram_candidates(
            "needle",
            &SearchFilters::default(),
            SearchCandidateBudget::new(10, MAX_SEARCH_CANDIDATE_BYTES),
            NgramQueryMode::CjkOnly,
            &cancel,
        )
        .await
        .unwrap();
    assert!(
        ascii_cjk_only.is_empty(),
        "CjkOnly must drop every ASCII gram",
    );

    // Same ASCII query under Full still matches via the full gram set.
    let ascii_full = store
        .ngram_candidates(
            "needle",
            &SearchFilters::default(),
            SearchCandidateBudget::new(10, MAX_SEARCH_CANDIDATE_BYTES),
            NgramQueryMode::Full,
            &cancel,
        )
        .await
        .unwrap();
    assert!(
        ascii_full.iter().any(|c| c.candidate.entry_id == ascii),
        "Full keeps ASCII grams so the ASCII entry still matches",
    );

    // Mixed query under CjkOnly keeps the `設計` / boundary grams, so the
    // mixed entry is still reachable through ngram alone.
    let mixed_cjk_only = store
        .ngram_candidates(
            &normalize_text("alpha 設計"),
            &SearchFilters::default(),
            SearchCandidateBudget::new(10, MAX_SEARCH_CANDIDATE_BYTES),
            NgramQueryMode::CjkOnly,
            &cancel,
        )
        .await
        .unwrap();
    assert!(
        mixed_cjk_only.iter().any(|c| c.candidate.entry_id == mixed),
        "CjkOnly must keep CJK-bearing grams for mixed queries",
    );
}

#[tokio::test]
async fn run_search_blocking_interrupts_a_cancelled_query() {
    use std::time::Duration;

    use tokio_util::sync::CancellationToken;

    let store = SqliteStore::open_memory().unwrap();
    let cancel = CancellationToken::new();
    let canceller = cancel.clone();
    // Cancel shortly after the heavy query starts so the abort lands
    // mid-flight rather than before the connection is even acquired.
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(50)).await;
        canceller.cancel();
    });

    // A recursive CTE that would run effectively forever; the cancellation
    // progress-handler installed by `run_search_blocking` must abort it so
    // the call returns promptly with an error instead of running to
    // completion and pinning the pooled connection.
    let result = tokio::time::timeout(
        Duration::from_secs(10),
        store.run_search_blocking(&cancel, |conn| {
            let count: i64 = conn
                .query_row(
                    "WITH RECURSIVE c(x) AS (
                         SELECT 1 UNION ALL SELECT x + 1 FROM c WHERE x < 100000000000
                     )
                     SELECT count(*) FROM c",
                    [],
                    |row| row.get(0),
                )
                .map_err(|err| AppError::storage(err.to_string()))?;
            Ok(count)
        }),
    )
    .await
    .expect("a cancelled query must be interrupted rather than run to completion");
    assert!(
        result.is_err(),
        "interrupting the query must surface as an error, got {result:?}",
    );

    // The connection is back in the pool, so a fresh query still works.
    let ok = store
        .run_search_blocking(&CancellationToken::new(), |conn| {
            conn.query_row("SELECT 1", [], |row| row.get::<_, i64>(0))
                .map_err(|err| AppError::storage(err.to_string()))
        })
        .await
        .expect("the connection should be reusable after an interrupt");
    assert_eq!(ok, 1);
}

#[tokio::test]
async fn kind_filter_limits_to_url_entries() {
    let store = SqliteStore::open_memory().unwrap();
    let _ = insert_text(&store, "https://example.com/foo").await;
    let _ = insert_text(&store, "plain text foo").await;

    let mut query = SearchQuery::new("foo", normalize_text("foo"), 10);
    query.filters = SearchFilters {
        kinds: vec![ContentKind::Url],
        ..Default::default()
    };
    let results = store.search(query).await.unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].content_kind, ContentKind::Url);
}

async fn insert_with_source(store: &SqliteStore, text: &str, bundle: &str) -> EntryId {
    let mut entry = EntryFactory::from_text(text);
    entry.search.normalized_text = normalize_text(entry.plain_text().unwrap());
    entry.metadata.source = Some(nagori_core::SourceApp {
        bundle_id: Some(bundle.to_owned()),
        name: None,
        executable_path: None,
    });
    store.insert(entry).await.unwrap()
}

#[tokio::test]
async fn pinned_section_lists_pins_ahead_of_a_full_history_page() {
    let store = SqliteStore::open_memory().unwrap();
    let now = OffsetDateTime::now_utc();
    let mut ids = Vec::new();
    for (hours, text) in [
        (5, "pin old"),
        (4, "pin new"),
        (3, "one"),
        (2, "two"),
        (1, "three"),
    ] {
        let id = insert_text(&store, text).await;
        backdate_entry(&store, id, now - time::Duration::hours(hours));
        ids.push(id);
    }
    let [pin_old, pin_new, one, two, three] = ids[..] else {
        unreachable!()
    };
    store.set_pinned(pin_old, true).await.unwrap();
    store.set_pinned(pin_new, true).await.unwrap();

    let mut query = SearchQuery::new("", String::new(), 2);
    query.mode = SearchMode::Recent;
    query.pinned_section = true;
    let results = store.search(query).await.unwrap();
    let listed = results.iter().map(|r| r.entry_id).collect::<Vec<_>>();
    assert_eq!(
        listed,
        vec![pin_new, pin_old, three, two],
        "every pin leads, newest first, and the limit counts only the unpinned rows",
    );
    assert!(
        !listed.contains(&one),
        "the history page stops at the limit"
    );
}

#[tokio::test]
async fn sectioned_recent_read_splits_one_snapshot_into_pins_and_history() {
    use nagori_core::SearchCandidateProvider;
    use tokio_util::sync::CancellationToken;

    let store = SqliteStore::open_memory().unwrap();
    let pin = insert_text(&store, "pinned row").await;
    let row = insert_text(&store, "history row").await;
    store.set_pinned(pin, true).await.unwrap();
    let pinned_filters = SearchFilters {
        pinned_only: true,
        ..Default::default()
    };
    let history_filters = SearchFilters {
        exclude_pinned: true,
        ..Default::default()
    };
    let (pinned, history) = store
        .recent_entries_sectioned(
            &pinned_filters,
            &history_filters,
            RecentOrder::ByRecency,
            SearchCandidateBudget::new(10, MAX_SEARCH_CANDIDATE_BYTES),
            SearchCandidateBudget::new(10, MAX_SEARCH_CANDIDATE_BYTES),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(
        pinned.iter().map(|c| c.entry_id).collect::<Vec<_>>(),
        vec![pin]
    );
    assert_eq!(
        history.iter().map(|c| c.entry_id).collect::<Vec<_>>(),
        vec![row]
    );
}

#[tokio::test]
async fn pinned_section_applies_the_filters_to_both_halves() {
    let store = SqliteStore::open_memory().unwrap();
    let pinned_url = insert_text(&store, "https://example.com/pinned").await;
    let pinned_text = insert_text(&store, "pinned plain text").await;
    let url = insert_text(&store, "https://example.com/recent").await;
    let _text = insert_text(&store, "recent plain text").await;
    store.set_pinned(pinned_url, true).await.unwrap();
    store.set_pinned(pinned_text, true).await.unwrap();

    let mut query = SearchQuery::new("", String::new(), 10);
    query.mode = SearchMode::Recent;
    query.pinned_section = true;
    query.filters = SearchFilters {
        kinds: vec![ContentKind::Url],
        ..Default::default()
    };
    let results = store.search(query).await.unwrap();
    let listed = results.iter().map(|r| r.entry_id).collect::<Vec<_>>();
    assert_eq!(listed, vec![pinned_url, url]);
}

#[tokio::test]
async fn ranked_ids_follow_the_recent_listing_order() {
    let store = SqliteStore::open_memory().unwrap();
    let now = OffsetDateTime::now_utc();
    let mut ids = Vec::new();
    for hours in 1..=6 {
        let id = insert_text(&store, &format!("row {hours}")).await;
        backdate_entry(&store, id, now - time::Duration::hours(hours));
        ids.push(id);
    }
    store.increment_use_count(ids[4]).await.unwrap();

    for order in [RecentOrder::ByRecency, RecentOrder::ByUseCount] {
        let mut query = SearchQuery::new("", String::new(), 50);
        query.mode = SearchMode::Recent;
        query.recent_order = order;
        let listed: Vec<_> = store
            .search(query.clone())
            .await
            .unwrap()
            .into_iter()
            .map(|row| row.entry_id)
            .collect();
        let ranking = store.rank(&query).await.unwrap();
        let ranked: Vec<_> = ranking.entries.iter().map(|entry| entry.entry_id).collect();
        assert_eq!(ranked, listed, "{order:?}");
        assert!(!ranking.truncated);
    }
}

#[tokio::test]
async fn ranked_rows_show_the_entries_as_they_are_now() {
    let store = SqliteStore::open_memory().unwrap();
    let kept = insert_text(&store, "alpha kept").await;
    let pinned = insert_text(&store, "alpha pinned later").await;
    let deleted = insert_text(&store, "alpha deleted").await;
    let mut query = SearchQuery::new("alpha", normalize_text("alpha"), 1);
    query.mode = SearchMode::Auto;
    let ranking = store.rank(&query).await.unwrap();
    assert_eq!(ranking.entries.len(), 3, "the limit does not cut the order");

    store.set_pinned(pinned, true).await.unwrap();
    store.mark_deleted(deleted).await.unwrap();

    let rows = store
        .ranked_rows(&query, &query.filters, &ranking.entries)
        .await
        .unwrap();
    assert_eq!(rows.len(), 2);
    for row in &rows {
        assert_eq!(row.pinned, row.entry_id == pinned);
        let ranked = ranking
            .entries
            .iter()
            .find(|entry| entry.entry_id == row.entry_id)
            .and_then(|entry| entry.signals.as_deref())
            .unwrap();
        assert_eq!(row.rank_reason, ranked.reasons);
    }

    let unpinned = SearchFilters {
        exclude_pinned: true,
        ..Default::default()
    };
    let rows = store
        .ranked_rows(&query, &unpinned, &ranking.entries)
        .await
        .unwrap();
    assert_eq!(
        rows.iter().map(|row| row.entry_id).collect::<Vec<_>>(),
        vec![kept]
    );
}

#[tokio::test]
async fn recent_mode_can_order_by_use_count() {
    let store = SqliteStore::open_memory().unwrap();
    let low = insert_text(&store, "low use").await;
    let high = insert_text(&store, "high use").await;
    store.increment_use_count(high).await.unwrap();
    store.increment_use_count(high).await.unwrap();
    store.increment_use_count(low).await.unwrap();

    let mut query = SearchQuery::new("", String::new(), 10);
    query.mode = SearchMode::Recent;
    query.recent_order = RecentOrder::ByUseCount;
    let results = store.search(query).await.unwrap();

    assert_eq!(results.first().map(|r| r.entry_id), Some(high));
    assert!(
        results
            .first()
            .is_some_and(|r| r.rank_reason.contains(&RankReason::FrequentlyUsed)),
    );
}

#[tokio::test]
async fn full_text_mode_matches_separated_tokens_in_any_order() {
    let store = SqliteStore::open_memory().unwrap();
    let target = insert_text(&store, "search relevance ranking notes").await;
    let _ = insert_text(&store, "completely unrelated note about lunch").await;

    let mut query = SearchQuery::new("ranking search", normalize_text("ranking search"), 10);
    query.mode = SearchMode::FullText;
    let results = store.search(query).await.unwrap();
    let hits = results.iter().map(|r| r.entry_id).collect::<Vec<_>>();
    assert!(
        hits.contains(&target),
        "FTS should find both terms regardless of order"
    );
    assert_eq!(hits.len(), 1);
}

#[tokio::test]
async fn fuzzy_mode_finds_partial_cjk_substring() {
    let store = SqliteStore::open_memory().unwrap();
    let target = {
        let mut entry = EntryFactory::from_text("クリップボード履歴の保存先");
        entry.search.normalized_text = normalize_text(entry.plain_text().unwrap());
        store.insert(entry).await.unwrap()
    };
    let _ = insert_text(&store, "完全に別の日本語の文章").await;

    let mut query = SearchQuery::new("ボード", normalize_text("ボード"), 10);
    query.mode = SearchMode::Fuzzy;
    let results = store.search(query).await.unwrap();
    assert!(results.iter().map(|r| r.entry_id).any(|x| x == target));
}

#[tokio::test]
async fn mixed_cjk_ascii_query_finds_entries_in_auto_mode() {
    let store = SqliteStore::open_memory().unwrap();
    let target = {
        let mut entry = EntryFactory::from_text("メモ alpha 設計");
        entry.search.normalized_text = normalize_text(entry.plain_text().unwrap());
        store.insert(entry).await.unwrap()
    };
    let _ = insert_text(&store, "純粋な日本語のメモ").await;
    let _ = insert_text(&store, "english only note").await;

    let query = SearchQuery::new("alpha 設計", normalize_text("alpha 設計"), 10);
    // Auto plan exercises LIKE + FTS + fuzzy together.
    let results = store.search(query).await.unwrap();
    assert!(results.iter().map(|r| r.entry_id).any(|x| x == target));
}

#[tokio::test]
async fn source_app_filter_isolates_by_bundle_id() {
    let store = SqliteStore::open_memory().unwrap();
    let editor =
        insert_with_source(&store, "shared keyword editor side", "com.example.editor").await;
    let _terminal = insert_with_source(
        &store,
        "shared keyword terminal side",
        "com.example.terminal",
    )
    .await;

    let mut query = SearchQuery::new("shared", normalize_text("shared"), 10);
    query.filters = SearchFilters {
        source_app: Some("com.example.editor".to_owned()),
        ..Default::default()
    };
    let results = store.search(query).await.unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].entry_id, editor);
}

#[tokio::test]
async fn created_after_and_before_filters_clip_window() {
    let store = SqliteStore::open_memory().unwrap();
    let now = OffsetDateTime::now_utc();
    let ancient = insert_text(&store, "window keyword ancient").await;
    let middle = insert_text(&store, "window keyword middle").await;
    let recent = insert_text(&store, "window keyword recent").await;
    backdate_entry(&store, ancient, now - time::Duration::days(10));
    backdate_entry(&store, middle, now - time::Duration::days(5));
    backdate_entry(&store, recent, now - time::Duration::days(1));

    let mut after_query = SearchQuery::new("window", normalize_text("window"), 10);
    after_query.filters = SearchFilters {
        created_after: Some(now - time::Duration::days(7)),
        ..Default::default()
    };
    let after_hits = store
        .search(after_query)
        .await
        .unwrap()
        .into_iter()
        .map(|r| r.entry_id)
        .collect::<Vec<_>>();
    assert!(after_hits.contains(&middle));
    assert!(after_hits.contains(&recent));
    assert!(!after_hits.contains(&ancient));

    let mut before_query = SearchQuery::new("window", normalize_text("window"), 10);
    before_query.filters = SearchFilters {
        created_before: Some(now - time::Duration::days(3)),
        ..Default::default()
    };
    let before_hits = store
        .search(before_query)
        .await
        .unwrap()
        .into_iter()
        .map(|r| r.entry_id)
        .collect::<Vec<_>>();
    assert!(before_hits.contains(&ancient));
    assert!(before_hits.contains(&middle));
    assert!(!before_hits.contains(&recent));
}

/// Push every existing row past the bounded substring window that `Auto`
/// scans, by inserting a full window of newer unrelated rows. Raw inserts keep
/// these boundary fixtures focused on the search indexes rather than
/// representation serialization, while the search-document trigger still
/// populates FTS exactly as production writes do.
fn fill_substring_window(store: &SqliteStore) {
    const NEWER_ENTRY_COUNT: usize = 5_000;
    let mut conn = store.conn().unwrap();
    let tx = conn.transaction().unwrap();
    for index in 0..NEWER_ENTRY_COUNT {
        let id = EntryId::new().to_string();
        let normalized = format!("unrelated filler {index}");
        tx.execute(
            "INSERT INTO entries (
                id, content_kind, content_json, content_hash,
                representation_set_hash, sensitivity, created_at, updated_at
             ) VALUES (?1, 'text', '{}', ?1, ?1, 'public', ?2, ?2)",
            rusqlite::params![id, "2026-01-01T00:00:00Z"],
        )
        .unwrap();
        tx.execute(
            "INSERT INTO search_documents (entry_id, preview, normalized_text)
             VALUES (?1, ?2, ?2)",
            rusqlite::params![id, normalized],
        )
        .unwrap();
    }
    tx.commit().unwrap();
}

/// Recall of entries older than the bounded substring window, for the query
/// shapes people type to find old snippets. The trigram index lets `Auto`
/// recall any fragment of three or more characters across the whole history —
/// the tail of a `snake_case` identifier, the middle of a camelCase one, a
/// cut-off URL path. What it still misses is a one- or two-character fragment
/// that is neither a whole FTS token nor a CJK n-gram (a single kana, a short
/// ASCII infix), and the palette offers a full-history `Exact` search for
/// those. Pinning both columns keeps that fallback honest: every case must be
/// recalled by `Exact`.
#[tokio::test]
async fn exact_search_recalls_old_entries_that_auto_misses() {
    // (stored text, query, recalled by Auto)
    let cases: &[(&str, &str, bool)] = &[
        (
            "let total = compute_order_total(cart);",
            "compute_order_total",
            true,
        ),
        ("let total = compute_order_total(cart);", "order_tot", true),
        ("let total = compute_order_total(cart);", "rt", false),
        ("const name = fetchUserProfileName();", "fetchUser", true),
        ("const name = fetchUserProfileName();", "UserProfile", true),
        (
            "use nagori_core::search::ranker;",
            "nagori_core::search",
            true,
        ),
        ("use nagori_core::search::ranker;", "search::rank", true),
        (
            "https://github.com/acme/widgets/pull/180",
            "acme/widgets",
            true,
        ),
        (
            "https://github.com/acme/widgets/pull/180",
            "github.com/acme/wid",
            true,
        ),
        (
            "https://example.com/search?q=sqlite&lang=ja",
            "q=sqlite",
            true,
        ),
        ("クリップボード履歴の検索を改善する", "履歴の検索", true),
        ("クリップボード履歴の検索を改善する", "ボ", false),
        ("会議の議事録を共有します", "議事録", true),
        ("剪贴板历史记录搜索", "历史记录", true),
        ("클립보드 기록 검색", "기록", true),
    ];
    let store = SqliteStore::open_memory().unwrap();
    let mut ids = Vec::new();
    for (text, _, _) in cases {
        let id = insert_text(&store, text).await;
        backdate_entry(&store, id, OffsetDateTime::from_unix_timestamp(0).unwrap());
        ids.push(id);
    }
    fill_substring_window(&store);

    for ((text, query, auto_recalls), id) in cases.iter().zip(&ids) {
        let recalled = |mode: SearchMode| {
            let mut search = SearchQuery::new(*query, normalize_text(query), 10);
            search.mode = mode;
            let store = store.clone();
            async move {
                store
                    .search(search)
                    .await
                    .unwrap()
                    .iter()
                    .any(|result| result.entry_id == *id)
            }
        };
        assert_eq!(
            recalled(SearchMode::Auto).await,
            *auto_recalls,
            "Auto recall of {query:?} in {text:?}",
        );
        assert!(
            recalled(SearchMode::Exact).await,
            "Exact must recall {query:?} in {text:?}",
        );
    }
}

/// Ngram query inputs with dense-path thresholds small enough for a test
/// history.
fn dense_test_query<'a>(
    grams: &'a [String],
    filter: &'a super::super::search::FilterFragment,
    normalized: &'a str,
    limit: i64,
    dense_window: i64,
) -> super::super::search::NgramSql<'a> {
    super::super::search::NgramSql {
        grams,
        filter,
        normalized,
        limit,
        max_count: usize::try_from(limit).unwrap(),
        max_bytes: MAX_SEARCH_CANDIDATE_BYTES,
        dense_min_postings: 4,
        dense_window,
    }
}

/// Insert `text` once per minute offset, newest last, so `created_at` order
/// is deterministic.
async fn insert_minutes_ago(store: &SqliteStore, text: &str, minutes: i64) -> EntryId {
    let id = insert_text(store, text).await;
    backdate_entry(
        store,
        id,
        OffsetDateTime::now_utc() - time::Duration::minutes(minutes),
    );
    id
}

#[tokio::test]
async fn dense_ngram_path_returns_the_ranked_page_for_frequent_grams() {
    use super::super::search::{
        build_filter_fragment, newest_full_overlap_candidates, ranked_ngram_candidates,
    };

    let store = SqliteStore::open_memory().unwrap();
    // Full-overlap rows interleaved with rows holding only part of the query,
    // so the ranked aggregate has to put overlap ahead of recency.
    for minutes in (0..24).rev() {
        let text = if minutes % 3 == 0 {
            format!("日本 だけ {minutes}")
        } else {
            format!("日本語の文書 {minutes}")
        };
        insert_minutes_ago(&store, &text, minutes).await;
    }
    let normalized = normalize_text("日本語");
    let grams = nagori_search::generate_query_ngrams(&normalized);
    assert!(grams.len() > 1, "the query must span several grams");
    let filter = build_filter_fragment(&SearchFilters::default()).unwrap();
    let query = dense_test_query(&grams, &filter, &normalized, 5, 1_000);

    let conn = store.conn().unwrap();
    let dense = newest_full_overlap_candidates(&conn, &query)
        .unwrap()
        .expect("frequent grams with enough full-overlap rows take the dense path");
    let ranked = ranked_ngram_candidates(&conn, &query).unwrap();
    let ids = |rows: &[nagori_core::NgramCandidate]| {
        rows.iter()
            .map(|c| (c.candidate.entry_id, c.ngram_overlap))
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&dense), ids(&ranked));
    assert!(
        dense
            .iter()
            .all(|c| (c.ngram_overlap - 1.0).abs() < f32::EPSILON)
    );
}

#[tokio::test]
async fn dense_ngram_path_defers_to_the_aggregate_for_rare_or_old_matches() {
    use super::super::search::{build_filter_fragment, newest_full_overlap_candidates};

    let store = SqliteStore::open_memory().unwrap();
    // Old matches pushed out of a small window by newer rows without them.
    for minutes in 100..110 {
        insert_minutes_ago(&store, &format!("日本語 {minutes}"), minutes).await;
    }
    for minutes in 0..10 {
        insert_minutes_ago(&store, &format!("english only {minutes}"), minutes).await;
    }
    let filter = build_filter_fragment(&SearchFilters::default()).unwrap();
    let conn = store.conn().unwrap();

    let normalized = normalize_text("日本語");
    let grams = nagori_search::generate_query_ngrams(&normalized);
    let narrow = dense_test_query(&grams, &filter, &normalized, 5, 8);
    assert!(
        newest_full_overlap_candidates(&conn, &narrow)
            .unwrap()
            .is_none(),
        "a window without enough matches must fall back",
    );
    let wide = dense_test_query(&grams, &filter, &normalized, 5, 1_000);
    assert_eq!(
        newest_full_overlap_candidates(&conn, &wide)
            .unwrap()
            .map(|rows| rows.len()),
        Some(5),
    );

    // A gram below the posting threshold never takes the dense path.
    let rare = normalize_text("語x");
    let rare_grams = nagori_search::generate_query_ngrams(&rare);
    let rare_query = dense_test_query(&rare_grams, &filter, &rare, 5, 1_000);
    assert!(
        newest_full_overlap_candidates(&conn, &rare_query)
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn dense_ngram_walk_stops_at_the_window_even_across_tied_timestamps() {
    use super::super::search::{build_filter_fragment, newest_full_overlap_candidates};

    let store = SqliteStore::open_memory().unwrap();
    // Every row shares one timestamp, so no `created_at` bound can split them:
    // only the row count may cap the walk.
    let when = OffsetDateTime::now_utc() - time::Duration::minutes(5);
    for idx in 0..20 {
        let text = if idx % 2 == 0 {
            format!("日本語 {idx}")
        } else {
            format!("english {idx}")
        };
        let id = insert_text(&store, &text).await;
        backdate_entry(&store, id, when);
    }
    let filter = build_filter_fragment(&SearchFilters::default()).unwrap();
    let normalized = normalize_text("日本語");
    let grams = nagori_search::generate_query_ngrams(&normalized);
    let conn = store.conn().unwrap();
    // Eight walked rows can hold at most eight matches, short of nine.
    let query = dense_test_query(&grams, &filter, &normalized, 9, 8);
    assert!(
        newest_full_overlap_candidates(&conn, &query)
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn dense_ngram_path_handles_a_zero_candidate_budget() {
    use super::super::search::{build_filter_fragment, newest_full_overlap_candidates};

    let store = SqliteStore::open_memory().unwrap();
    for minutes in 0..6 {
        insert_minutes_ago(&store, &format!("日本語 {minutes}"), minutes).await;
    }
    let filter = build_filter_fragment(&SearchFilters::default()).unwrap();
    let normalized = normalize_text("日本語");
    let grams = nagori_search::generate_query_ngrams(&normalized);
    let conn = store.conn().unwrap();
    let query = dense_test_query(&grams, &filter, &normalized, 0, 1_000);
    assert_eq!(
        newest_full_overlap_candidates(&conn, &query)
            .unwrap()
            .map(|rows| rows.len()),
        Some(0),
    );
}

#[tokio::test]
async fn search_rows_show_an_excerpt_around_a_late_match() {
    let store = SqliteStore::open_memory().unwrap();
    let opening = "議事録 2026年11月 定例 参加者 全員 本日の議題と前回の宿題の確認";
    let id = insert_text(
        &store,
        &format!("{opening}\n\n接続プールの上限を20に変更する件で合意した"),
    )
    .await;
    let head = insert_text(&store, "接続プールの待機時間を調査").await;

    let results = store
        .search(SearchQuery::new(
            "接続プール",
            normalize_text("接続プール"),
            10,
        ))
        .await
        .unwrap();
    let late = results.iter().find(|r| r.entry_id == id).unwrap();
    assert!(late.preview.starts_with('…'), "{}", late.preview);
    assert!(
        late.preview
            .contains("接続プールの上限を20に変更する件で合意した"),
        "{}",
        late.preview,
    );
    assert!(!late.preview.contains("議事録"), "{}", late.preview);
    // A match already visible in the head keeps the head preview.
    let early = results.iter().find(|r| r.entry_id == head).unwrap();
    assert_eq!(early.preview, "接続プールの待機時間を調査");
}

#[tokio::test]
async fn excerpt_matches_ascii_case_insensitively_and_keeps_original_case() {
    let store = SqliteStore::open_memory().unwrap();
    let id = insert_text(
        &store,
        "Weekly status report for the platform team.\nNotes: the ConnectionPool limit was raised to 20.",
    )
    .await;

    let results = store
        .search(SearchQuery::new(
            "connectionpool",
            normalize_text("connectionpool"),
            10,
        ))
        .await
        .unwrap();
    let row = results.iter().find(|r| r.entry_id == id).unwrap();
    assert!(
        row.preview.contains("ConnectionPool limit"),
        "{}",
        row.preview
    );
    assert!(row.preview.starts_with('…'), "{}", row.preview);
}

#[tokio::test]
async fn excerpt_finds_a_match_in_the_other_kana_script() {
    let store = SqliteStore::open_memory().unwrap();
    let opening = "読書メモ。三章まで読んだ。季節の終わりの描き方がとてもよい。";
    let katakana = insert_text(&store, &format!("{opening}夏のナゴリを惜しむ")).await;
    let hiragana = insert_text(&store, &format!("{opening}冬のなごりと春")).await;

    for query in ["なごり", "ナゴリ"] {
        let results = store
            .search(SearchQuery::new(query, normalize_text(query), 10))
            .await
            .unwrap();
        for (id, shown) in [
            (katakana, "夏のナゴリを惜しむ"),
            (hiragana, "冬のなごりと春"),
        ] {
            let row = results.iter().find(|r| r.entry_id == id).unwrap();
            assert!(row.preview.starts_with('…'), "{query}: {}", row.preview);
            assert!(row.preview.ends_with(shown), "{query}: {}", row.preview);
        }
    }
}

#[tokio::test]
async fn excerpt_is_not_built_for_masked_rows_or_recent_listings() {
    let store = SqliteStore::open_memory().unwrap();
    let text = format!("{} needle-value", "filler text ".repeat(10));
    let mut secret = EntryFactory::from_text(&text);
    secret.search.normalized_text = normalize_text(&text);
    secret.search.preview = "[REDACTED]".to_owned();
    secret.sensitivity = nagori_core::Sensitivity::Private;
    let secret_id = store.insert(secret).await.unwrap();
    // Distinct body: an identical one would dedup into the masked row.
    let public_id = insert_text(&store, &format!("{text} (public copy)")).await;

    let results = store
        .search(SearchQuery::new(
            "needle-value",
            normalize_text("needle-value"),
            10,
        ))
        .await
        .unwrap();
    let masked = results.iter().find(|r| r.entry_id == secret_id).unwrap();
    assert_eq!(masked.preview, "[REDACTED]");
    let public = results.iter().find(|r| r.entry_id == public_id).unwrap();
    assert!(public.preview.starts_with('…'), "{}", public.preview);

    let recent = store.search(SearchQuery::new("", "", 10)).await.unwrap();
    let listed = recent.iter().find(|r| r.entry_id == public_id).unwrap();
    assert!(
        listed.preview.starts_with("filler text"),
        "{}",
        listed.preview
    );
}

#[tokio::test]
async fn match_windows_recheck_the_current_sensitivity() {
    use nagori_core::SearchCandidateProvider;

    let store = SqliteStore::open_memory().unwrap();
    let id = insert_text(
        &store,
        &format!("{} needle-value", "filler text ".repeat(10)),
    )
    .await;
    let terms = vec!["needle-value".to_owned()];
    let cancel = tokio_util::sync::CancellationToken::new();
    let windows = store.match_windows(&[id], &terms, &cancel).await.unwrap();
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0].match_chars, "needle-value".chars().count());

    // A re-capture raised the row to a masked class after its candidate was
    // read: the window lookup must not hand its stored body out.
    store
        .conn()
        .unwrap()
        .execute(
            "UPDATE entries SET sensitivity = 'private' WHERE id = ?1",
            [id.to_string()],
        )
        .unwrap();
    assert!(
        store
            .match_windows(&[id], &terms, &cancel)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn named_entries_are_found_by_name_or_alias_ahead_of_body_matches() {
    use nagori_core::EntryLabel;

    let store = SqliteStore::open_memory().unwrap();
    let named = insert_text(&store, "SELECT * FROM incidents WHERE resolved = 0").await;
    let body = insert_text(&store, "notes about the incident query we ran").await;
    store
        .set_label(
            named,
            Some(EntryLabel::new("障害調査SQL", &["incident query".to_owned()]).unwrap()),
        )
        .await
        .unwrap();

    let by_alias = store
        .search(SearchQuery::new(
            "incident query",
            normalize_text("incident query"),
            10,
        ))
        .await
        .unwrap();
    assert_eq!(by_alias[0].entry_id, named, "{by_alias:?}");
    assert_eq!(by_alias[0].label.as_deref(), Some("障害調査SQL"));
    assert!(by_alias[0].rank_reason.contains(&RankReason::NameMatch));
    assert!(by_alias.iter().any(|r| r.entry_id == body));

    // A name prefix finds the entry even though its body never mentions it.
    let by_name = store
        .search(SearchQuery::new("障害", normalize_text("障害"), 10))
        .await
        .unwrap();
    assert_eq!(by_name.len(), 1);
    assert_eq!(by_name[0].entry_id, named);

    // Recent listings carry the name too; clearing it drops the name hit.
    let recent = store.search(SearchQuery::new("", "", 10)).await.unwrap();
    let listed = recent.iter().find(|r| r.entry_id == named).unwrap();
    assert_eq!(listed.label.as_deref(), Some("障害調査SQL"));
    store.set_label(named, None).await.unwrap();
    assert!(store.get_label(named).await.unwrap().is_none());
    let cleared = store
        .search(SearchQuery::new("障害", normalize_text("障害"), 10))
        .await
        .unwrap();
    assert!(cleared.is_empty());
}

#[tokio::test]
async fn label_search_skips_deleted_entries() {
    use nagori_core::EntryLabel;

    let store = SqliteStore::open_memory().unwrap();
    let id = insert_text(&store, "body").await;
    store
        .set_label(id, Some(EntryLabel::new("weekly report", &[]).unwrap()))
        .await
        .unwrap();
    store.mark_deleted(id).await.unwrap();
    let results = store
        .search(SearchQuery::new("weekly", normalize_text("weekly"), 10))
        .await
        .unwrap();
    assert!(results.is_empty());
    assert!(matches!(
        store
            .set_label(id, Some(EntryLabel::new("x", &[]).unwrap()))
            .await,
        Err(AppError::NotFound)
    ));
}

#[tokio::test]
async fn label_branch_keeps_whole_name_hits_ahead_of_newer_partial_ones() {
    use nagori_core::{EntryLabel, SearchCandidateProvider, TextMatch};

    let store = SqliteStore::open_memory().unwrap();
    let exact = insert_text(&store, "old body").await;
    store
        .set_label(exact, Some(EntryLabel::new("deploy", &[]).unwrap()))
        .await
        .unwrap();
    backdate_entry(
        &store,
        exact,
        OffsetDateTime::now_utc() - time::Duration::days(30),
    );
    for i in 0..5 {
        let id = insert_text(&store, &format!("newer body {i}")).await;
        store
            .set_label(
                id,
                Some(EntryLabel::new(&format!("redeploy {i}"), &[]).unwrap()),
            )
            .await
            .unwrap();
    }
    let cancel = tokio_util::sync::CancellationToken::new();
    let hits = store
        .label_candidates(
            "deploy",
            &SearchFilters::default(),
            SearchCandidateBudget::new(1, MAX_SEARCH_CANDIDATE_BYTES),
            &cancel,
        )
        .await
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].entry_id, exact);
    assert_eq!(hits[0].label_match, TextMatch::Exact);
}

#[tokio::test]
async fn label_branch_drives_from_entry_labels_not_the_whole_history() {
    // The label scan must stay as small as the set of named entries. If the
    // planner walks `entries` first it probes `entry_labels` once per live
    // entry, a full-history scan per keystroke even with no names at all.
    use super::super::search::label_candidates_sql;

    let store = SqliteStore::open_memory().unwrap();
    for i in 0..50 {
        insert_text(&store, &format!("body {i}")).await;
    }
    let conn = store.conn().unwrap();
    let sql = format!("EXPLAIN QUERY PLAN {}", label_candidates_sql(""));
    let mut stmt = conn.prepare(&sql).unwrap();
    let unbound = std::iter::repeat_n(rusqlite::types::Null, stmt.parameter_count());
    let details: Vec<String> = stmt
        .query_map(rusqlite::params_from_iter(unbound), |row| {
            row.get::<_, String>(3)
        })
        .unwrap()
        .map(|row| row.unwrap())
        .collect();
    let outer = details
        .iter()
        .find(|detail| detail.starts_with("SCAN") || detail.starts_with("SEARCH"))
        .expect("plan has a loop");
    assert!(
        outer.starts_with("SCAN l"),
        "label branch must loop over entry_labels first, got plan {details:?}",
    );
}

#[tokio::test]
async fn bounded_substring_walks_the_window_in_order_without_sorting() {
    // A dense one- or two-character query matches most of the window. The
    // planner must read the window co-routine in order and stop at `LIMIT`;
    // a temp B-tree here means it projects and sorts every match first.
    use super::super::search::substring_candidates_sql;

    let store = SqliteStore::open_memory().unwrap();
    for i in 0..50 {
        insert_text(&store, &format!("body {i}")).await;
    }
    let conn = store.conn().unwrap();
    let sql = format!("EXPLAIN QUERY PLAN {}", substring_candidates_sql(true, ""));
    let mut stmt = conn.prepare(&sql).unwrap();
    let unbound = std::iter::repeat_n(rusqlite::types::Null, stmt.parameter_count());
    let details: Vec<String> = stmt
        .query_map(rusqlite::params_from_iter(unbound), |row| {
            row.get::<_, String>(3)
        })
        .unwrap()
        .map(|row| row.unwrap())
        .collect();
    assert!(
        details.iter().all(|detail| !detail.contains("TEMP B-TREE")),
        "bounded substring scan must not sort, got plan {details:?}",
    );
    let outer = details
        .iter()
        .find(|detail| detail.starts_with("SCAN") || detail.starts_with("SEARCH"))
        .expect("plan has a loop");
    assert!(
        outer.contains("idx_entries_recent_live"),
        "window must walk the recency index, got plan {details:?}",
    );
}

#[tokio::test]
async fn bounded_substring_returns_newest_matches_first_within_the_limit() {
    use nagori_core::SearchCandidateProvider;

    let store = SqliteStore::open_memory().unwrap();
    let mut ids = Vec::new();
    for i in 0..30 {
        let id = insert_text(&store, &format!("needle row {i}")).await;
        backdate_entry(
            &store,
            id,
            OffsetDateTime::now_utc() - time::Duration::minutes(60 - i),
        );
        ids.push(id);
    }
    let pinned = ids[3];
    store.set_pinned(pinned, true).await.unwrap();
    let cancel = tokio_util::sync::CancellationToken::new();
    let hits = store
        .substring_candidates(
            "needle",
            &SearchFilters::default(),
            SearchCandidateBudget::new(5, MAX_SEARCH_CANDIDATE_BYTES),
            true,
            &cancel,
        )
        .await
        .unwrap();
    let got: Vec<EntryId> = hits.iter().map(|hit| hit.entry_id).collect();
    let expected = vec![pinned, ids[29], ids[28], ids[27], ids[26]];
    assert_eq!(got, expected);
}

async fn trigram_substring_ids(
    store: &SqliteStore,
    query: &str,
    bounded: bool,
    limit: usize,
) -> Vec<EntryId> {
    use nagori_core::SearchCandidateProvider;

    store
        .substring_candidates(
            query,
            &SearchFilters::default(),
            SearchCandidateBudget::new(limit, MAX_SEARCH_CANDIDATE_BYTES),
            bounded,
            &tokio_util::sync::CancellationToken::new(),
        )
        .await
        .unwrap()
        .iter()
        .map(|candidate| candidate.entry_id)
        .collect()
}

#[tokio::test]
async fn trigram_substring_treats_like_wildcards_in_the_query_literally() {
    // The trigram probe runs the raw query as a LIKE pattern, so `_` and `%`
    // act as wildcards there. The re-check must cut the hits back to the
    // literal substring.
    let store = SqliteStore::open_memory().unwrap();
    let snake = insert_text(&store, "compute_order_total(cart)").await;
    insert_text(&store, "compute orderXtotal(cart)").await;
    let percent = insert_text(&store, "save 50%off today").await;
    insert_text(&store, "save 50 big off today").await;

    assert_eq!(
        trigram_substring_ids(&store, "order_tot", true, 10).await,
        vec![snake]
    );
    assert_eq!(
        trigram_substring_ids(&store, "50%off", true, 10).await,
        vec![percent]
    );
}

#[tokio::test]
async fn trigram_substring_orders_whole_history_hits_by_pin_then_recency() {
    let store = SqliteStore::open_memory().unwrap();
    let oldest = insert_text(&store, "archived needle oldest").await;
    backdate_entry(
        &store,
        oldest,
        OffsetDateTime::from_unix_timestamp(0).unwrap(),
    );
    let older = insert_text(&store, "archived needle older").await;
    backdate_entry(
        &store,
        older,
        OffsetDateTime::from_unix_timestamp(1_000).unwrap(),
    );
    let pinned = insert_text(&store, "archived needle pinned").await;
    backdate_entry(
        &store,
        pinned,
        OffsetDateTime::from_unix_timestamp(500).unwrap(),
    );
    store.set_pinned(pinned, true).await.unwrap();
    fill_substring_window(&store);

    assert_eq!(
        trigram_substring_ids(&store, "needle", true, 10).await,
        vec![pinned, older, oldest]
    );
    assert_eq!(
        trigram_substring_ids(&store, "needle", true, 2).await,
        vec![pinned, older]
    );
}

#[tokio::test]
async fn dense_substring_falls_back_to_the_recency_scan() {
    // More hits than `TRIGRAM_SPARSE_HITS`: the query is served by the
    // recency-ordered scan, so the window bounds it again and a match beyond
    // the window is left to FTS and `Exact`.
    let store = SqliteStore::open_memory().unwrap();
    let oldest = insert_text(&store, "unrelated filler sentinel").await;
    backdate_entry(
        &store,
        oldest,
        OffsetDateTime::from_unix_timestamp(0).unwrap(),
    );
    fill_substring_window(&store);

    let bounded = trigram_substring_ids(&store, "filler", true, 10).await;
    assert_eq!(bounded.len(), 10);
    assert!(!bounded.contains(&oldest));
    assert!(
        trigram_substring_ids(&store, "filler sentinel", true, 10)
            .await
            .contains(&oldest),
        "a sparse query still reaches beyond the window",
    );
}

#[tokio::test]
async fn trigram_index_follows_document_rewrites_and_deletes() {
    let store = SqliteStore::open_memory().unwrap();
    let id = insert_text(&store, "first wording of the note").await;
    assert_eq!(
        trigram_substring_ids(&store, "wording", true, 10).await,
        vec![id]
    );

    store
        .conn()
        .unwrap()
        .execute(
            "UPDATE search_documents SET normalized_text = 'second phrasing of the note'
             WHERE entry_id = ?1",
            rusqlite::params![id.to_string()],
        )
        .unwrap();
    assert!(
        trigram_substring_ids(&store, "wording", true, 10)
            .await
            .is_empty()
    );
    assert_eq!(
        trigram_substring_ids(&store, "phrasing", true, 10).await,
        vec![id]
    );

    store.hard_delete_entry(id).await.unwrap();
    assert!(
        trigram_substring_ids(&store, "phrasing", true, 10)
            .await
            .is_empty()
    );
    let indexed: i64 = store
        .conn()
        .unwrap()
        .query_row(
            "SELECT COUNT(*) FROM search_trigram WHERE search_trigram.normalized_text LIKE '%phrasing%'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(indexed, 0);
}

#[tokio::test]
async fn trigram_probe_caps_documents_holding_scattered_trigrams() {
    // Every row holds each trigram of `abcdef` but never the substring. The
    // probe must count those documents, not the (zero) substring matches, so
    // a common-trigram query can't make it read the whole history.
    use super::super::search::{trigram_hits_within, trigram_match_query};

    let store = SqliteStore::open_memory().unwrap();
    for i in 0..5 {
        insert_text(&store, &format!("abc bcd cde def {i}")).await;
    }
    let query = trigram_match_query("abcdef").unwrap();
    let conn = store.conn().unwrap();
    assert!(!trigram_hits_within(&conn, &query, 3).unwrap());
    assert!(trigram_hits_within(&conn, &query, 5).unwrap());
    drop(conn);
    assert!(
        trigram_substring_ids(&store, "abcdef", true, 10)
            .await
            .is_empty()
    );
}

#[tokio::test]
async fn trigram_substring_matches_quotes_and_fts_operators_literally() {
    use super::super::search::trigram_match_query;

    assert!(trigram_match_query("ab").is_none());
    let store = SqliteStore::open_memory().unwrap();
    let quoted = insert_text(&store, r#"say "hi" AND NEAR(x) now"#).await;
    insert_text(&store, "say hi and near x now").await;
    assert_eq!(
        trigram_substring_ids(&store, r#""hi" and near("#, true, 10).await,
        vec![quoted]
    );
}
