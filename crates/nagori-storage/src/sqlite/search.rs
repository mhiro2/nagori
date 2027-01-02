use std::fmt::Write as _;
use std::str::FromStr as _;

use async_trait::async_trait;
use nagori_core::{
    AppError, CANDIDATE_METADATA_MAX_CHARS, ClipboardEntry, EntryId, FtsCandidate, FtsQueryMode,
    MATCH_EXCERPT_HEAD_CHARS, MATCH_WINDOW_AFTER_CHARS, MATCH_WINDOW_BEFORE_CHARS,
    MAX_EXCERPT_TERMS, MatchCandidate, MatchWindow, NgramCandidate, NgramQueryMode,
    PREVIEW_MAX_CHARS, RankedEntry, Ranking, RecentOrder, Result, SearchCandidate,
    SearchCandidateBudget, SearchCandidateProvider, SearchDocument, SearchFilters, SearchQuery,
    SearchRepository, SearchResult, SearchService,
};
use nagori_search::{
    DefaultRanker, MAX_NGRAM_INPUT_CHARS, fold_kana, generate_document_ngrams,
    generate_query_ngrams, has_cjk, ngram_input_was_truncated,
};
use rusqlite::{Connection, OptionalExtension, ToSql, TransactionBehavior, params};
use tokio_util::sync::CancellationToken;

use super::SqliteStore;
use super::convert::{
    format_time, fts_query, kind_to_str, row_to_candidate, row_to_entry, row_to_match, storage_err,
};
use super::ocr::{NOT_WITHDRAWN_SQL, has_withdrawn_text};

/// SQL expression for the strongest direct text relationship. The ranker
/// consumes this typed scalar instead of carrying `normalized_text` in every
/// candidate allocation.
const TEXT_MATCH_SQL: &str = "CASE
            WHEN d.normalized_text = ? THEN 3
            WHEN instr(d.normalized_text, ?) = 1 THEN 2
            WHEN instr(d.normalized_text, ?) > 0 THEN 1
            ELSE 0
        END";

/// Bounded plain-text recovery for legacy or interrupted rows whose search
/// document is missing. `ClipboardContent` uses externally tagged serde names,
/// so each content kind maps to the field returned by `plain_text()` without
/// projecting or deserializing the full JSON body in Rust.
const FALLBACK_PLAIN_TEXT_SQL: &str = "CASE e.content_kind
            WHEN 'text' THEN json_extract(e.content_json, '$.Text.text')
            WHEN 'url' THEN json_extract(e.content_json, '$.Url.raw')
            WHEN 'code' THEN json_extract(e.content_json, '$.Code.text')
            WHEN 'file_list' THEN json_extract(e.content_json, '$.FileList.display_text')
            WHEN 'rich_text' THEN json_extract(e.content_json, '$.RichText.plain_text')
            WHEN 'unknown' THEN json_extract(e.content_json, '$.Unknown.plain_text')
        END";

/// Strongest relationship between the query and a label's
/// newline-delimited `search_text` (see `EntryLabel::search_text`): a whole
/// name or alias, a name or alias prefix, or any substring.
const LABEL_MATCH_SQL: &str = "CASE
            WHEN instr(l.search_text, char(10) || ? || char(10)) > 0 THEN 3
            WHEN instr(l.search_text, char(10) || ?) > 0 THEN 2
            ELSE 1
        END";

/// Locate the first of [`MAX_EXCERPT_TERMS`] query terms in one entry's plain
/// text and project a bounded window around it.
///
/// An image's text is the text recognized in it (when image text search has
/// read it), and an image has no head preview to show the match in, so every
/// match in it yields a window.
///
/// The service only asks for rows whose candidate was Public / Unknown, but
/// the candidate was read earlier: a re-capture can have raised the row to a
/// masked class since, so the current sensitivity is checked here again. Each
/// stage is `MATERIALIZED` so the body is read and lowercased once and every
/// `instr` runs once; only the window crosses into Rust. `lower()` folds
/// ASCII only and `fold_kana()` maps one character to one, so character
/// offsets stay aligned with the original text and the match offset is exact.
/// The kana fold copies the body, so it runs only for terms that hold kana. A
/// term that only matches after NFKC folding (full-width Latin, for example)
/// finds nothing and the row keeps its head preview. Unused term slots are
/// bound to NULL, which `instr` maps to NULL.
const MATCH_WINDOW_SQL: &str = "WITH src AS MATERIALIZED (
         SELECT CASE WHEN e.content_kind = 'image'
                     THEN (SELECT r.text FROM entry_text_recognition r
                           WHERE r.entry_id = e.id AND r.status = 'recognized'
                             AND r.content_hash = e.content_hash)
                     ELSE {plain} END AS plain,
                e.content_kind = 'image' AS image
         FROM entries e
         WHERE e.id = ?1 AND e.deleted_at IS NULL
           AND e.sensitivity IN ('public', 'unknown')
     ), low AS MATERIALIZED (
         SELECT plain, image, CASE WHEN ?9 THEN fold_kana(lower(plain)) ELSE lower(plain) END AS l
         FROM src WHERE plain IS NOT NULL
     ), pos AS MATERIALIZED (
         SELECT plain, image, instr(l, ?2) AS p1, instr(l, ?3) AS p2,
                instr(l, ?4) AS p3, instr(l, ?5) AS p4
         FROM low
     ), hit AS MATERIALIZED (
         SELECT plain, image,
                CASE WHEN p1 > 0 THEN 0 WHEN p2 > 0 THEN 1
                     WHEN p3 > 0 THEN 2 ELSE 3 END AS term_index,
                COALESCE(NULLIF(p1, 0), NULLIF(p2, 0), NULLIF(p3, 0), NULLIF(p4, 0)) AS p
         FROM pos
     ), win AS MATERIALIZED (
         SELECT plain, term_index, p, max(1, p - ?6) AS start FROM hit
         WHERE p > CASE WHEN image THEN 0 ELSE ?7 END
     )
     SELECT term_index,
            p - start AS match_start,
            start = 1 AS starts_body,
            start + ?8 > length(plain) AS ends_body,
            substr(plain, start, ?8) AS window
     FROM win";

/// Multiplier applied to `PREVIEW_MAX_CHARS` when scanning a fallback body for
/// its preview, leaving room for whitespace runs that `make_preview` collapses.
const FALLBACK_PREVIEW_OVERSCAN: usize = 4;

/// Characters of a stored content hash (SHA-256 in hex).
const CONTENT_HASH_CHARS: usize = 64;

/// What the ranker reads of one match, in the order `row_to_match` expects.
///
/// Every matching row pays for these, so they leave out whatever a row only
/// shows; [`listed_columns`] reads that for the rows that make the page.
/// `normalized_text` never crosses into Rust. The aliases are `e` for the
/// entry and `d` for its search document.
fn match_columns() -> String {
    match_columns_with_label("0")
}

/// [`match_columns`] with an explicit label-match expression, for the label
/// branch: the only one that binds the query against `entry_labels`.
fn match_columns_with_label(label_match_sql: &str) -> String {
    format!(
        "e.id, e.content_kind, e.created_at, e.use_count, e.pinned,
         CASE WHEN e.content_kind = 'code'
              THEN substr(e.source_app_name, 1, {CANDIDATE_METADATA_MAX_CHARS}) END,
         char_count(d.normalized_text),
         {TEXT_MATCH_SQL},
         {label_match_sql} AS label_match"
    )
}

/// Position of the branch's own signal, the first column after
/// [`match_columns`].
const BRANCH_SIGNAL_COLUMN: usize = 9;

/// Build the bounded projection of a listed row.
///
/// Preview and display metadata are capped in SQL so a malformed row cannot
/// allocate a huge `String` before the provider gets a chance to enforce its
/// byte budget.
/// Missing search documents recover a preview from `content_json` inside
/// `SQLite` and cap it before it crosses into Rust — except for `Secret` and
/// `Blocked` rows, whose stored preview is the redacted form while the body
/// may be raw (`StoreFull`), so they recover an empty preview instead. Entry and document writes
/// are atomic in normal operation, but preserving this bounded fallback keeps
/// legacy or interrupted databases usable without reopening the candidate-
/// memory failure mode.
fn listed_columns() -> String {
    // A stored `d.preview` is already `make_preview`-shaped and at most
    // `PREVIEW_MAX_CHARS` long, so the trim and cap are no-ops for it. The
    // fallback body is raw text: leading whitespace is trimmed in SQL, interior
    // whitespace still has to be collapsed in Rust, so it gets a small overscan
    // window (its own bounded allocation) and `row_to_candidate` finishes it
    // with `make_preview` when `preview_is_fallback` is set. A body whose first
    // window is dominated by whitespace runs yields a shorter preview than
    // `make_preview` over the full text would; that is the accepted price for
    // never pulling a full body into the candidate path.
    let fallback_scan_chars = PREVIEW_MAX_CHARS * FALLBACK_PREVIEW_OVERSCAN;
    format!(
        "e.id, e.content_kind, e.created_at, e.use_count, e.pinned,
         e.sensitivity,
         substr(e.content_hash, 1, {CONTENT_HASH_CHARS}) AS content_hash,
         substr(e.source_app_name, 1, {CANDIDATE_METADATA_MAX_CHARS}) AS source_app_name,
         substr(ltrim(COALESCE(d.preview, CASE WHEN e.sensitivity NOT IN ('secret', 'blocked') THEN {FALLBACK_PLAIN_TEXT_SQL} END, ''), char(32, 9, 10, 13)), 1, {fallback_scan_chars}) AS preview,
         d.entry_id IS NULL AS preview_is_fallback,
         substr(d.language, 1, {CANDIDATE_METADATA_MAX_CHARS}) AS language,
         CASE WHEN e.content_kind = 'image'
              THEN e.content_json END AS candidate_content_json,
         (SELECT substr(l.name, 1, {CANDIDATE_METADATA_MAX_CHARS})
          FROM entry_labels l WHERE l.entry_id = e.id) AS label"
    )
}

/// Vector whose fixed slots and candidate-owned strings fit in one branch's
/// allocation budget. Collection stops at the first row that would exceed the
/// ceiling, preserving the SQL order deterministically.
struct ByteBoundedVec<T> {
    values: Vec<T>,
    max_count: usize,
    max_bytes: usize,
    used_bytes: usize,
}

impl<T> ByteBoundedVec<T> {
    const fn new(max_count: usize, max_bytes: usize) -> Self {
        Self {
            values: Vec::new(),
            max_count,
            max_bytes,
            used_bytes: 0,
        }
    }

    fn push(&mut self, value: T, owned_bytes: usize) -> bool {
        if self.values.len() == self.max_count {
            return false;
        }
        let old_capacity = self.values.capacity();
        if self.values.len() == old_capacity {
            let desired_capacity = if old_capacity == 0 {
                self.max_count.min(4)
            } else {
                self.max_count.min(old_capacity.saturating_mul(2))
            };
            let slot_bytes = std::mem::size_of::<T>();
            let slot_growth = desired_capacity
                .saturating_sub(old_capacity)
                .saturating_mul(slot_bytes);
            if self
                .used_bytes
                .saturating_add(slot_growth)
                .saturating_add(owned_bytes)
                > self.max_bytes
            {
                return false;
            }
            self.values
                .reserve_exact(desired_capacity.saturating_sub(old_capacity));
            let actual_growth = self
                .values
                .capacity()
                .saturating_sub(old_capacity)
                .saturating_mul(slot_bytes);
            if self
                .used_bytes
                .saturating_add(actual_growth)
                .saturating_add(owned_bytes)
                > self.max_bytes
            {
                // `reserve_exact` may hand back more capacity than requested;
                // give the overshoot back so the returned vector never holds
                // an allocation the budget refused. `shrink_to` is documented
                // as best-effort, so fall back to rebuilding at the old
                // capacity; std's `RawVec` records the requested capacity for
                // sized element types, which makes that rebuild exact in
                // practice even though the API only promises a lower bound.
                self.values.shrink_to(old_capacity);
                if self.values.capacity() > old_capacity {
                    let mut exact = Vec::with_capacity(old_capacity);
                    exact.append(&mut self.values);
                    self.values = exact;
                }
                return false;
            }
            self.used_bytes = self.used_bytes.saturating_add(actual_growth);
        } else if self.used_bytes.saturating_add(owned_bytes) > self.max_bytes {
            return false;
        }
        self.used_bytes = self.used_bytes.saturating_add(owned_bytes);
        self.values.push(value);
        true
    }

    const fn len(&self) -> usize {
        self.values.len()
    }

    fn into_vec(self) -> Vec<T> {
        self.values
    }
}

/// Current ngram-generator revision. Bump whenever
/// [`generate_document_ngrams`]'s output for a given `normalized_text` changes
/// (kana folding, Han 1-grams, …). [`upsert_document_blocking`] stamps it on
/// every freshly-written document; rows left at a lower value are rebuilt in
/// the background by [`SqliteStore::rebuild_stale_ngrams`].
pub(crate) const NGRAM_INDEX_VERSION: i64 = 1;

/// Documents regenerated per [`SqliteStore::rebuild_stale_ngrams`] call. Kept
/// small so each rebuild transaction holds the single `SQLite` writer lock only
/// briefly against concurrent captures (the daemon worker sleeps between
/// batches); the gram CPU work happens outside the transaction. Index
/// maintenance on the `ngrams` table dominates the per-row cost and grows with
/// the table, so this stays modest to bound the writer-lock hold on very large
/// histories rather than maximizing rebuild throughput.
pub(crate) const NGRAM_REBUILD_BATCH: usize = 50;

impl SqliteStore {
    /// Convenience wrapper that runs a [`SearchQuery`] through the canonical
    /// [`SearchService`] using the `nagori-search` ranker. Kept on the store
    /// so existing callers (CLI, daemon, Tauri, benches) don't have to wire
    /// the service up themselves.
    pub async fn search(&self, query: SearchQuery) -> Result<Vec<SearchResult>> {
        SearchService::new(self, &DefaultRanker).search(query).await
    }

    /// Order everything `query` matches; see [`SearchService::rank`].
    pub async fn rank(&self, query: &SearchQuery) -> Result<Ranking> {
        SearchService::new(self, &DefaultRanker).rank(query).await
    }

    /// The current rows of ranked entries; see [`SearchService::rows`].
    pub async fn ranked_rows(
        &self,
        query: &SearchQuery,
        filters: &SearchFilters,
        entries: &[RankedEntry],
    ) -> Result<Vec<SearchResult>> {
        SearchService::new(self, &DefaultRanker)
            .rows(query, filters, entries)
            .await
    }

    /// Number of documents whose grams predate [`NGRAM_INDEX_VERSION`] and
    /// therefore still need regenerating. `0` means the ngram index is fully
    /// current. Cheap: an index range scan over
    /// `idx_search_documents_ngram_version_doc_id`.
    pub async fn pending_ngram_rebuild(&self) -> Result<u64> {
        self.run_blocking(move |store| {
            let conn = store.conn()?;
            let count: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM search_documents WHERE ngram_index_version < ?1",
                    params![NGRAM_INDEX_VERSION],
                    |row| row.get(0),
                )
                .map_err(storage_err)?;
            Ok(u64::try_from(count).unwrap_or(0))
        })
        .await
    }

    /// Regenerate grams for up to [`NGRAM_REBUILD_BATCH`] documents whose
    /// `ngram_index_version` is stale, returning how many rows were fetched
    /// (`0` once the index is fully current). Call in a loop until it returns
    /// `0`.
    ///
    /// Only the `ngrams` table and the per-row version marker change — the
    /// stored `normalized_text`, FTS index, previews (including the redacted
    /// previews `StoreFull` keeps over a raw body), and semantic vectors are
    /// left untouched, since the grams are regenerated from the already-stored
    /// `normalized_text`. The gram CPU work runs outside the write transaction;
    /// inside it, each row's version is re-checked under the writer lock and
    /// skipped if a concurrent capture already refreshed it (whose grams are
    /// then authoritative), so the worker never clobbers a newer write.
    ///
    /// The transaction takes the writer lock as it begins (`IMMEDIATE`), so a
    /// capture holding the lock is waited out through `busy_timeout`. A
    /// deferred one would read the versions first and then have to upgrade
    /// to a writer, which `SQLite` refuses at once with `SQLITE_BUSY` while
    /// another connection writes — the busy handler is not consulted there,
    /// since waiting could deadlock.
    pub async fn rebuild_stale_ngrams(&self) -> Result<usize> {
        self.run_blocking(move |store| {
            let mut conn = store.conn()?;
            // Read the next stale batch (autocommit) so the CPU-heavy gram
            // generation below doesn't hold the writer lock.
            let batch: Vec<(String, String)> = {
                let mut stmt = conn
                    .prepare_cached(
                        "SELECT entry_id, normalized_text
                         FROM search_documents
                         WHERE ngram_index_version < ?1
                         ORDER BY doc_id
                         LIMIT ?2",
                    )
                    .map_err(storage_err)?;
                let limit = i64::try_from(NGRAM_REBUILD_BATCH).unwrap_or(i64::MAX);
                let rows = stmt
                    .query_map(params![NGRAM_INDEX_VERSION, limit], |row| {
                        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                    })
                    .map_err(storage_err)?;
                let mut out = Vec::new();
                for row in rows {
                    out.push(row.map_err(storage_err)?);
                }
                out
            };
            if batch.is_empty() {
                return Ok(0);
            }
            let fetched = batch.len();
            // Generate grams before opening the write transaction.
            let prepared: Vec<(String, Vec<String>)> = batch
                .into_iter()
                .map(|(entry_id, normalized)| (entry_id, generate_document_ngrams(&normalized)))
                .collect();

            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(storage_err)?;
            {
                let mut current = tx
                    .prepare_cached(
                        "SELECT ngram_index_version FROM search_documents WHERE entry_id = ?1",
                    )
                    .map_err(storage_err)?;
                let mut delete = tx
                    .prepare_cached("DELETE FROM ngrams WHERE entry_id = ?1")
                    .map_err(storage_err)?;
                let mut insert = tx
                    .prepare_cached(
                        "INSERT OR IGNORE INTO ngrams (gram, entry_id, position) VALUES (?1, ?2, ?3)",
                    )
                    .map_err(storage_err)?;
                let mut stamp = tx
                    .prepare_cached(
                        "UPDATE search_documents SET ngram_index_version = ?2 WHERE entry_id = ?1",
                    )
                    .map_err(storage_err)?;
                for (entry_id, grams) in &prepared {
                    // Under the writer lock this read is authoritative: if a
                    // capture refreshed the row since we fetched it (stamping
                    // the current version), its grams are already correct, so
                    // skip rather than overwrite with grams from stale text.
                    let version: i64 = current
                        .query_row(params![entry_id], |row| row.get(0))
                        .optional()
                        .map_err(storage_err)?
                        .unwrap_or(NGRAM_INDEX_VERSION);
                    if version >= NGRAM_INDEX_VERSION {
                        continue;
                    }
                    delete
                        .execute(params![entry_id])
                        .map_err(storage_err)?;
                    for (position, gram) in grams.iter().enumerate() {
                        insert
                            .execute(params![gram, entry_id, position as i64])
                            .map_err(storage_err)?;
                    }
                    stamp
                        .execute(params![entry_id, NGRAM_INDEX_VERSION])
                        .map_err(storage_err)?;
                }
            }
            tx.commit().map_err(storage_err)?;
            Ok(fetched)
        })
        .await
    }
}

#[async_trait]
impl SearchRepository for SqliteStore {
    async fn upsert_document(&self, doc: SearchDocument) -> Result<()> {
        // Detect ngram truncation *before* moving `doc` into the blocking
        // closure. The blocking section runs `generate_document_ngrams` and silently
        // discards everything past `MAX_NGRAM_INPUT_CHARS`; if we did not
        // record a breadcrumb here, a user whose paste is longer than the
        // cap would notice "fuzzy search misses the tail of my entry" with
        // no signal in the DB explaining why. Audit-event writes can't run
        // inside the same transaction (we need a fresh connection), so we
        // do them after the upsert commits and tolerate failures so a
        // transient audit-write error never wedges indexing.
        let truncated = ngram_input_was_truncated(&doc.normalized_text);
        let entry_id = doc.entry_id;
        self.run_blocking(move |store| {
            let mut conn = store.conn()?;
            let tx = conn.transaction().map_err(storage_err)?;
            upsert_document_blocking(&tx, &doc)?;
            tx.commit().map_err(storage_err)?;
            Ok(())
        })
        .await?;
        if truncated {
            let detail = format!("cap_chars={MAX_NGRAM_INPUT_CHARS}");
            if let Err(err) = nagori_core::AuditLog::record(
                self,
                "ngram_truncated",
                Some(entry_id),
                Some(&detail),
            )
            .await
            {
                tracing::warn!(error = %err, "audit_record_failed");
            }
        }
        Ok(())
    }

    async fn delete_document(&self, entry_id: EntryId) -> Result<()> {
        self.run_blocking(move |store| {
            let mut conn = store.conn()?;
            let tx = conn.transaction().map_err(storage_err)?;
            delete_search_rows(&tx, &entry_id.to_string())?;
            tx.commit().map_err(storage_err)?;
            Ok(())
        })
        .await
    }
}

#[async_trait]
impl SearchCandidateProvider for SqliteStore {
    async fn recent_entries(
        &self,
        filters: &SearchFilters,
        order: RecentOrder,
        budget: SearchCandidateBudget,
        cancel: &CancellationToken,
    ) -> Result<Vec<SearchCandidate>> {
        let filter = build_filter_fragment(filters)?;
        self.run_search_blocking(cancel, move |conn| {
            read_recent_candidates(conn, &filter, order, budget)
        })
        .await
    }

    async fn recent_entries_sectioned(
        &self,
        pinned_filters: &SearchFilters,
        history_filters: &SearchFilters,
        order: RecentOrder,
        pinned_budget: SearchCandidateBudget,
        history_budget: SearchCandidateBudget,
        cancel: &CancellationToken,
    ) -> Result<(Vec<SearchCandidate>, Vec<SearchCandidate>)> {
        let pinned_filter = build_filter_fragment(pinned_filters)?;
        let history_filter = build_filter_fragment(history_filters)?;
        self.run_search_blocking(cancel, move |conn| {
            // One read transaction for both halves: under WAL the snapshot is
            // taken at the first read and held until the transaction ends, so
            // an entry pinned or unpinned between the two queries lands in
            // exactly one of them instead of in both or neither.
            let tx = conn.unchecked_transaction().map_err(storage_err)?;
            let pinned = read_recent_candidates(&tx, &pinned_filter, order, pinned_budget)?;
            let history = read_recent_candidates(&tx, &history_filter, order, history_budget)?;
            tx.commit().map_err(storage_err)?;
            Ok((pinned, history))
        })
        .await
    }

    async fn recent_ids(
        &self,
        filters: &SearchFilters,
        order: RecentOrder,
        max: usize,
        cancel: &CancellationToken,
    ) -> Result<Vec<EntryId>> {
        let filter = build_filter_fragment(filters)?;
        let max = i64::try_from(max).unwrap_or(i64::MAX);
        self.run_search_blocking(cancel, move |conn| {
            let sql = format!(
                "SELECT e.id FROM entries e
                 WHERE e.deleted_at IS NULL
                   AND e.sensitivity != 'blocked'
                   {extra}
                 {order_sql}
                 LIMIT ?",
                extra = filter.sql,
                order_sql = recent_order_sql(order),
            );
            let mut stmt = conn.prepare_cached(&sql).map_err(storage_err)?;
            let mut bound: Vec<&dyn ToSql> =
                filter.params.iter().map(|p| &**p as &dyn ToSql).collect();
            bound.push(&max);
            let rows = stmt
                .query_map(rusqlite::params_from_iter(bound), |row| {
                    row.get::<_, String>(0)
                })
                .map_err(storage_err)?;
            rows.map(|id| {
                EntryId::from_str(&id.map_err(storage_err)?)
                    .map_err(|err| AppError::storage(err.to_string()))
            })
            .collect()
        })
        .await
    }

    async fn candidates_by_id(
        &self,
        entry_ids: &[EntryId],
        filters: &SearchFilters,
        cancel: &CancellationToken,
    ) -> Result<Vec<SearchCandidate>> {
        let filter = build_filter_fragment(filters)?;
        let entry_ids = entry_ids.to_vec();
        self.run_search_blocking(cancel, move |conn| {
            // Point lookups through one prepared statement: the page sizes
            // callers ask for vary, and an `IN` list would compile a new
            // statement for each.
            let sql = format!(
                "SELECT {columns}
                 FROM entries e
                 LEFT JOIN search_documents d ON d.entry_id = e.id
                 WHERE e.id = ?
                   AND e.deleted_at IS NULL
                   AND e.sensitivity != 'blocked'
                   {extra}",
                columns = listed_columns(),
                extra = filter.sql,
            );
            let mut stmt = conn.prepare_cached(&sql).map_err(storage_err)?;
            let mut candidates = Vec::with_capacity(entry_ids.len());
            for entry_id in entry_ids {
                let id = entry_id.to_string();
                let mut bound: Vec<&dyn ToSql> = vec![&id];
                bound.extend(filter.params.iter().map(|p| &**p as &dyn ToSql));
                let candidate = stmt
                    .query_row(rusqlite::params_from_iter(bound), row_to_candidate)
                    .optional()
                    .map_err(storage_err)?;
                candidates.extend(candidate);
            }
            Ok(candidates)
        })
        .await
    }

    async fn substring_candidates(
        &self,
        normalized: &str,
        filters: &SearchFilters,
        budget: SearchCandidateBudget,
        bounded: bool,
        cancel: &CancellationToken,
    ) -> Result<Vec<MatchCandidate>> {
        let filter = build_filter_fragment(filters)?;
        let normalized = normalized.to_owned();
        let like = format!("%{}%", escape_like(&normalized));
        let limit_i64 = clamp_limit(budget.max_count());
        let max_count = usize::try_from(limit_i64).unwrap_or(0);
        let max_bytes = budget.max_bytes();
        let scan_window = SUBSTRING_SCAN_WINDOW;
        let trigram_query = trigram_match_query(&normalized);
        let sparse_cap = TRIGRAM_SPARSE_HITS;
        let hit_limit = TRIGRAM_SPARSE_HITS + 1;
        self.run_search_blocking(cancel, move |conn| {
            // The count probe and the candidate query must read one snapshot:
            // a capture landing between them could otherwise push the hits
            // past the `LIMIT` the probe sized, and the newest match is the
            // one that would be cut. Read-only, so dropping it rolls back
            // nothing.
            let tx = conn.unchecked_transaction().map_err(storage_err)?;
            let filter = filter.for_text_match(&tx)?;
            // A query the trigram index can serve, and that only a bounded
            // number of documents could contain, is read straight from the
            // index over the whole history. Anything else (one or two
            // characters, or more than `TRIGRAM_SPARSE_HITS` documents holding
            // every query trigram) takes the recency-ordered scan, which stops
            // early exactly when matches are dense.
            let via_trigram = match &trigram_query {
                Some(query) => trigram_hits_within(&tx, query, sparse_cap)?,
                None => false,
            };
            let sql = if via_trigram {
                trigram_substring_candidates_sql(&filter.sql)
            } else {
                substring_candidates_sql(bounded, &filter.sql)
            };
            let mut stmt = tx.prepare_cached(&sql).map_err(storage_err)?;
            let mut bound: Vec<&dyn ToSql> = Vec::new();
            if via_trigram {
                if let Some(query) = &trigram_query {
                    bound.push(query);
                }
                bound.push(&hit_limit);
            } else if bounded {
                bound.push(&scan_window);
            }
            bound.extend([
                &normalized as &dyn ToSql,
                &normalized as &dyn ToSql,
                &normalized as &dyn ToSql,
            ]);
            bound.push(&like);
            bound.extend(filter.params.iter().map(|p| &**p as &dyn ToSql));
            bound.push(&limit_i64);
            let mut candidates = ByteBoundedVec::new(max_count, max_bytes);
            for row in stmt
                .query_map(rusqlite::params_from_iter(bound), row_to_match)
                .map_err(storage_err)?
            {
                let candidate = row.map_err(storage_err)?;
                let owned_bytes = candidate.owned_byte_count();
                if !candidates.push(candidate, owned_bytes) {
                    break;
                }
            }
            Ok(candidates.into_vec())
        })
        .await
    }

    async fn fulltext_candidates(
        &self,
        normalized: &str,
        filters: &SearchFilters,
        budget: SearchCandidateBudget,
        mode: FtsQueryMode,
        cancel: &CancellationToken,
    ) -> Result<Vec<FtsCandidate>> {
        let fts = fts_query(normalized, mode);
        if fts.is_empty() {
            return Ok(Vec::new());
        }
        // Prefix expansion widens the hit set, and `bm25` alone cannot
        // guarantee that a document holding the exact token outranks a short,
        // repetitive prefix-only document. Run the whole-token expression
        // first and let the prefix expression only fill whatever count / byte
        // budget remains, so exact hits are admitted ahead of dense prefix
        // expansions while every phase stays `LIMIT`-bounded — no
        // materialized rowid set grows with the corpus.
        let whole_token = fts_query(normalized, FtsQueryMode::WholeToken);
        let phases: Vec<String> = if whole_token == fts {
            vec![fts]
        } else {
            vec![whole_token, fts]
        };
        let filter = build_filter_fragment(filters)?;
        let normalized = normalized.to_owned();
        let limit_i64 = clamp_limit(budget.max_count());
        let max_count = usize::try_from(limit_i64).unwrap_or(0);
        let max_bytes = budget.max_bytes();
        self.run_search_blocking(cancel, move |conn| {
            let filter = filter.for_text_match(conn)?;
            // `search_fts` is an external-content FTS5 over
            // `search_documents`, so it has no `entry_id` column — join via
            // `search_fts.rowid = search_documents.doc_id` (the explicit
            // INTEGER PRIMARY KEY that aliases the source rowid).
            let columns = match_columns();
            let sql = format!(
                "SELECT {columns},
                        bm25(search_fts) AS fts_score
                 FROM search_fts
                 JOIN search_documents d ON d.doc_id = search_fts.rowid
                 JOIN entries e ON e.id = d.entry_id
                 WHERE search_fts MATCH ?
                   AND e.deleted_at IS NULL
                   AND e.sensitivity != 'blocked'
                   {extra}
                 ORDER BY fts_score
                 LIMIT ?",
                extra = filter.sql,
            );
            let mut stmt = conn.prepare_cached(&sql).map_err(storage_err)?;
            let mut hits = ByteBoundedVec::new(max_count, max_bytes);
            let mut seen: std::collections::HashSet<EntryId> = std::collections::HashSet::new();
            'phases: for expression in &phases {
                if hits.len() == max_count {
                    break;
                }
                let mut bound: Vec<&dyn ToSql> =
                    vec![&normalized, &normalized, &normalized, expression];
                bound.extend(filter.params.iter().map(|p| &**p as &dyn ToSql));
                bound.push(&limit_i64);
                let rows = stmt
                    .query_map(rusqlite::params_from_iter(bound), |row| {
                        let score: f64 = row.get(BRANCH_SIGNAL_COLUMN).unwrap_or(0.0);
                        let candidate = row_to_match(row)?;
                        #[allow(clippy::cast_possible_truncation)]
                        Ok(FtsCandidate {
                            candidate,
                            fts_score: score as f32,
                        })
                    })
                    .map_err(storage_err)?;
                for row in rows {
                    let hit = row.map_err(storage_err)?;
                    if !seen.insert(hit.candidate.entry_id) {
                        continue;
                    }
                    let owned_bytes = hit.candidate.owned_byte_count();
                    if !hits.push(hit, owned_bytes) {
                        break 'phases;
                    }
                }
            }
            Ok(hits.into_vec())
        })
        .await
    }

    async fn label_candidates(
        &self,
        normalized: &str,
        filters: &SearchFilters,
        budget: SearchCandidateBudget,
        cancel: &CancellationToken,
    ) -> Result<Vec<MatchCandidate>> {
        let filter = build_filter_fragment(filters)?;
        let normalized = normalized.to_owned();
        let limit_i64 = clamp_limit(budget.max_count());
        let max_count = usize::try_from(limit_i64).unwrap_or(0);
        let max_bytes = budget.max_bytes();
        self.run_search_blocking(cancel, move |conn| {
            let sql = label_candidates_sql(&filter.sql);
            let mut stmt = conn.prepare_cached(&sql).map_err(storage_err)?;
            let mut bound: Vec<&dyn ToSql> = vec![
                &normalized as &dyn ToSql,
                &normalized as &dyn ToSql,
                &normalized as &dyn ToSql,
                &normalized as &dyn ToSql,
                &normalized as &dyn ToSql,
                &normalized as &dyn ToSql,
            ];
            bound.extend(filter.params.iter().map(|p| &**p as &dyn ToSql));
            bound.push(&limit_i64);
            let mut candidates = ByteBoundedVec::new(max_count, max_bytes);
            for row in stmt
                .query_map(rusqlite::params_from_iter(bound), row_to_match)
                .map_err(storage_err)?
            {
                let candidate = row.map_err(storage_err)?;
                let owned_bytes = candidate.owned_byte_count();
                if !candidates.push(candidate, owned_bytes) {
                    break;
                }
            }
            Ok(candidates.into_vec())
        })
        .await
    }

    async fn match_windows(
        &self,
        entry_ids: &[EntryId],
        terms: &[String],
        cancel: &CancellationToken,
    ) -> Result<Vec<MatchWindow>> {
        let entry_ids = entry_ids.to_vec();
        let mut slots: [Option<String>; MAX_EXCERPT_TERMS] = Default::default();
        for (slot, term) in slots.iter_mut().zip(terms) {
            *slot = Some(term.chars().map(fold_kana).collect());
        }
        let longest = slots
            .iter()
            .flatten()
            .map(|term| term.chars().count())
            .max()
            .unwrap_or(0);
        let has_kana = slots
            .iter()
            .flatten()
            .any(|term| term.contains(|ch| matches!(ch, '\u{3041}'..='\u{30FE}')));
        let before = i64::try_from(MATCH_WINDOW_BEFORE_CHARS).unwrap_or(i64::MAX);
        let head = i64::try_from(MATCH_EXCERPT_HEAD_CHARS).unwrap_or(i64::MAX);
        let span = i64::try_from(MATCH_WINDOW_BEFORE_CHARS + longest + MATCH_WINDOW_AFTER_CHARS)
            .unwrap_or(i64::MAX);
        self.run_search_blocking(cancel, move |conn| {
            let sql = MATCH_WINDOW_SQL.replace("{plain}", FALLBACK_PLAIN_TEXT_SQL);
            let mut stmt = conn.prepare_cached(&sql).map_err(storage_err)?;
            let mut windows = Vec::new();
            for entry_id in entry_ids {
                let row = stmt
                    .query_row(
                        params![
                            entry_id.to_string(),
                            slots[0],
                            slots[1],
                            slots[2],
                            slots[3],
                            before,
                            head,
                            span,
                            has_kana,
                        ],
                        |row| {
                            Ok((
                                row.get::<_, i64>(0)?,
                                row.get::<_, i64>(1)?,
                                row.get::<_, bool>(2)?,
                                row.get::<_, bool>(3)?,
                                row.get::<_, String>(4)?,
                            ))
                        },
                    )
                    .optional()
                    .map_err(storage_err)?;
                let Some((term_index, match_start, starts_body, ends_body, text)) = row else {
                    continue;
                };
                let (Ok(term_index), Ok(match_start)) =
                    (usize::try_from(term_index), usize::try_from(match_start))
                else {
                    continue;
                };
                let Some(term) = slots.get(term_index).and_then(Option::as_ref) else {
                    continue;
                };
                windows.push(MatchWindow {
                    entry_id,
                    text,
                    match_start,
                    match_chars: term.chars().count(),
                    starts_body,
                    ends_body,
                });
            }
            Ok(windows)
        })
        .await
    }

    async fn ngram_candidates(
        &self,
        normalized: &str,
        filters: &SearchFilters,
        budget: SearchCandidateBudget,
        mode: NgramQueryMode,
        cancel: &CancellationToken,
    ) -> Result<Vec<NgramCandidate>> {
        let mut query_grams = generate_query_ngrams(normalized);
        if query_grams.is_empty() {
            return Ok(Vec::new());
        }
        match mode {
            // Hybrid (Auto): keep only grams that carry a CJK character. ASCII
            // token-prefix recall is already served by FTS + the bounded
            // substring scan, and common ASCII bigrams own huge posting lists
            // whose `gram IN (...)` union explodes on large histories (the
            // 100k fan-out blowup). A pure-ASCII query leaves no grams here
            // and short-circuits to empty; mixed CJK+ASCII queries keep just
            // their CJK / boundary grams, so the costly ASCII postings never
            // load.
            NgramQueryMode::CjkOnly => {
                query_grams.retain(|gram| has_cjk(gram));
                if query_grams.is_empty() {
                    return Ok(Vec::new());
                }
            }
            // Explicit Fuzzy: use the full gram set so ASCII typos still match
            // via overlap, but skip long ASCII queries (LIKE/FTS already cover
            // them) to keep the fan-out bounded.
            NgramQueryMode::Full => {
                if !(has_cjk(normalized) || normalized.chars().count() <= 8) {
                    return Ok(Vec::new());
                }
            }
        }
        let filter = build_filter_fragment(filters)?;
        let normalized = normalized.to_owned();
        let limit_i64 = clamp_limit(budget.max_count());
        let max_count = usize::try_from(limit_i64).unwrap_or(0);
        let max_bytes = budget.max_bytes();
        self.run_search_blocking(cancel, move |conn| {
            let filter = filter.for_text_match(conn)?;
            let query = NgramSql {
                grams: &query_grams,
                filter: &filter,
                normalized: &normalized,
                limit: limit_i64,
                max_count,
                max_bytes,
                dense_min_postings: DENSE_GRAM_POSTINGS,
                dense_window: DENSE_SCAN_WINDOW,
            };
            if let Some(found) = newest_full_overlap_candidates(conn, &query)? {
                return Ok(found);
            }
            ranked_ngram_candidates(conn, &query)
        })
        .await
    }
}

/// Most documents that may hold every trigram of a substring query for the
/// trigram path to serve it. Up to this many hits, re-checking, joining and
/// sorting them by recency is cheaper than any scan and covers the whole
/// history. Past it the query is dense, so the recency-ordered scan finds its
/// page within the first rows it reads.
const TRIGRAM_SPARSE_HITS: i64 = 2048;

/// Most distinct trigrams a query contributes to its `search_trigram` probe.
/// Any subset of a substring's trigrams still selects a superset of the
/// documents containing it, and the candidate query re-checks each hit, so a
/// long pasted query only probes this many instead of one term per character.
const MAX_TRIGRAM_QUERY_TERMS: usize = 32;

/// FTS5 `MATCH` expression selecting the documents that contain every trigram
/// of `normalized`, or `None` when it is shorter than one trigram.
///
/// Each trigram is a quoted term (`"` doubled inside), so the query text is
/// matched literally and the tokenizer folds the term the same way it folded
/// the indexed text. The index stores no positions (`detail = 'none'`), so the
/// terms are `AND`ed rather than matched as a phrase: a document can hold all
/// of them without the substring itself. The candidate query re-checks every
/// hit against the substring, and the count probe caps this superset, so the
/// cost of that re-check is bounded too.
pub(super) fn trigram_match_query(normalized: &str) -> Option<String> {
    let chars: Vec<char> = normalized.chars().collect();
    let mut terms: Vec<String> = Vec::new();
    for window in chars.windows(3) {
        let term: String = window.iter().collect();
        if !terms.contains(&term) {
            terms.push(term);
        }
        if terms.len() == MAX_TRIGRAM_QUERY_TERMS {
            break;
        }
    }
    if terms.is_empty() {
        return None;
    }
    let quoted: Vec<String> = terms
        .iter()
        .map(|term| format!("\"{}\"", term.replace('"', "\"\"")))
        .collect();
    Some(quoted.join(" AND "))
}

/// Whether at most `cap` documents hold every trigram of the query.
///
/// Counts the index hits before any re-check against the substring and stops
/// at `cap + 1`, so documents that hold the trigrams without the substring
/// still count toward the cap and never reach the re-check unbounded.
///
/// The `LIMIT` stops the probe once enough documents hold *every* trigram. It
/// can't stop FTS5 from merging the terms' postings while looking for them:
/// when each trigram is common but they rarely share a document, the probe
/// walks those postings to the end. That merge runs inside FTS5 (the
/// connection's progress handler doesn't fire during it) and costs time
/// linear in the postings, about 0.25 ms per 10k documents holding them (2.3
/// ms at 100k), which is no more than the 5,000-row window scan it replaces
/// costs on every such query.
pub(super) fn trigram_hits_within(conn: &Connection, query: &str, cap: i64) -> Result<bool> {
    let probe = cap.saturating_add(1);
    let hits: i64 = conn
        .prepare_cached(
            "SELECT COUNT(*) FROM (
                 SELECT 1 FROM search_trigram
                 WHERE search_trigram MATCH ?
                 LIMIT ?
             )",
        )
        .map_err(storage_err)?
        .query_row(params![query, probe], |row| row.get(0))
        .map_err(storage_err)?;
    Ok(hits <= cap)
}

/// SQL for a substring query served from `search_trigram` over the whole
/// history, with the caller's filter fragment appended.
///
/// The documents holding every query trigram (at most
/// `TRIGRAM_SPARSE_HITS`, as the count probe in the same snapshot showed)
/// drive the join, then each hit is re-checked against the escaped `LIKE`
/// pattern the scan path uses, which keeps the result to exact substring
/// matches in the same recency order the scan returns.
pub(super) fn trigram_substring_candidates_sql(filter_sql: &str) -> String {
    let columns = match_columns();
    format!(
        "WITH hits AS (
             SELECT rowid AS doc_id FROM search_trigram
             WHERE search_trigram MATCH ?
             LIMIT ?
         )
         SELECT {columns}
         FROM hits h
         CROSS JOIN search_documents d ON d.doc_id = h.doc_id
         JOIN entries e ON e.id = d.entry_id
         WHERE e.deleted_at IS NULL
           AND e.sensitivity != 'blocked'
           AND d.normalized_text LIKE ? ESCAPE '\\'
           {filter_sql}
         ORDER BY e.pinned DESC, e.created_at DESC
         LIMIT ?"
    )
}

/// SQL for the substring branch, with the caller's filter fragment appended.
///
/// LIKE can't use a secondary index for `%term%`, so the hybrid path
/// (`bounded`) caps the scan to the most recent `SUBSTRING_SCAN_WINDOW` live
/// entries. The window CTE walks `idx_entries_recent_live(pinned DESC,
/// created_at DESC)` as a co-routine, so per-keystroke tail latency stays
/// bounded as history grows. FTS / ngram cover older rows in the hybrid plan,
/// so the window doesn't drop reachable matches.
///
/// The window is pinned as the outer loop (`CROSS JOIN`) and the result is
/// ordered by the window's own columns. The co-routine already yields rows in
/// that order, so the planner drops the sort and stops after `LIMIT` matches.
/// A dense query (one or two characters matching most rows) then reads only
/// as many window rows as it needs. Joining the window as an inner table and
/// ordering by `entries` columns instead made `SQLite` project and sort every
/// matching window row before applying the `LIMIT`. The window rowids are
/// unique and both joins are on unique keys, so no row repeats and no
/// `DISTINCT` is needed. The rowid leads back to the entry without the detour
/// through the index on its text id.
///
/// For an explicit `Exact` query (`bounded == false`) substring is the only
/// branch, so it walks the full live corpus to avoid silently hiding old
/// matches outside the window.
pub(super) fn substring_candidates_sql(bounded: bool, filter_sql: &str) -> String {
    let columns = match_columns();
    if bounded {
        format!(
            "WITH recent_live AS (
                 SELECT rowid AS entry_rowid, pinned, created_at FROM entries
                 WHERE deleted_at IS NULL AND sensitivity != 'blocked'
                 ORDER BY pinned DESC, created_at DESC
                 LIMIT ?
             )
             SELECT {columns}
             FROM recent_live r
             CROSS JOIN entries e ON e.rowid = r.entry_rowid
             JOIN search_documents d ON d.entry_id = e.id
             WHERE d.normalized_text LIKE ? ESCAPE '\\'
               {filter_sql}
             ORDER BY r.pinned DESC, r.created_at DESC
             LIMIT ?"
        )
    } else {
        format!(
            "SELECT {columns}
             FROM entries e
             JOIN search_documents d ON d.entry_id = e.id
             WHERE e.deleted_at IS NULL
               AND e.sensitivity != 'blocked'
               AND d.normalized_text LIKE ? ESCAPE '\\'
               {filter_sql}
             ORDER BY e.pinned DESC, e.created_at DESC
             LIMIT ?"
        )
    }
}

/// SQL for the label branch, with the caller's filter fragment appended.
///
/// Strongest name relationship first, so a whole-name hit is never cut by the
/// `LIMIT` behind newer partial ones.
///
/// `CROSS JOIN` pins `entry_labels` as the outer loop. Only the entries a user
/// named have a label row, so the scan stays as small as the set of names.
/// With a plain `JOIN` the planner can't see that (the `instr` predicate is
/// opaque to it) and walks every live entry through the
/// `idx_entries_representation_set_hash` partial index, probing
/// `entry_labels` once per entry. That costs a full-history scan on every
/// keystroke, even when the user has named nothing.
pub(super) fn label_candidates_sql(filter_sql: &str) -> String {
    let columns = match_columns_with_label(LABEL_MATCH_SQL);
    format!(
        "SELECT {columns}
         FROM entry_labels l
         CROSS JOIN entries e ON e.id = l.entry_id
         LEFT JOIN search_documents d ON d.entry_id = e.id
         WHERE e.deleted_at IS NULL
           AND e.sensitivity != 'blocked'
           AND instr(l.search_text, ?) > 0
           {filter_sql}
         ORDER BY label_match DESC, e.pinned DESC, e.created_at DESC
         LIMIT ?"
    )
}

/// Postings a gram needs before the newest-first walk is worth trying. Below
/// this every gram's posting list is short enough for the ranked aggregate to
/// stay cheap, and a walk over the history would mostly probe rows without a
/// match.
const DENSE_GRAM_POSTINGS: i64 = 2048;

/// Newest live entries the newest-first walk may visit before giving up and
/// falling back to the ranked aggregate. Bounds the walk when frequent grams
/// cluster in old history (a batch of Japanese text captured long ago in an
/// otherwise English history), where it would otherwise probe every newer row.
const DENSE_SCAN_WINDOW: i64 = 20_000;

/// Inputs shared by the two ngram candidate queries.
pub(super) struct NgramSql<'a> {
    pub(super) grams: &'a [String],
    pub(super) filter: &'a FilterFragment,
    pub(super) normalized: &'a str,
    pub(super) limit: i64,
    pub(super) max_count: usize,
    pub(super) max_bytes: usize,
    /// [`DENSE_GRAM_POSTINGS`] outside tests.
    pub(super) dense_min_postings: i64,
    /// [`DENSE_SCAN_WINDOW`] outside tests.
    pub(super) dense_window: i64,
}

/// Fast path for queries whose grams are all frequent — a common Han
/// character, a kana run present in most rows. Rows holding every gram rank
/// first (full overlap), newest first, so when the newest `dense_window` live
/// entries already contain `limit` such rows they are exactly the page the
/// ranked aggregate would return. The walk steps the recency index, probes
/// each gram's posting by `(gram, entry_id)`, and stops after `limit` hits,
/// where the aggregate has to group and sort the whole posting list. Returns
/// `None` when a gram is rare or the window holds too few matches, leaving the
/// caller to run the aggregate.
pub(super) fn newest_full_overlap_candidates(
    conn: &Connection,
    query: &NgramSql<'_>,
) -> Result<Option<Vec<NgramCandidate>>> {
    let mut count_stmt = conn
        .prepare_cached("SELECT COUNT(*) FROM (SELECT 1 FROM ngrams WHERE gram = ?1 LIMIT ?2)")
        .map_err(storage_err)?;
    for gram in query.grams {
        let postings: i64 = count_stmt
            .query_row(params![gram, query.dense_min_postings], |row| row.get(0))
            .map_err(storage_err)?;
        if postings < query.dense_min_postings {
            return Ok(None);
        }
    }
    // The walk and the projection are two statements; one read transaction
    // pins them to the same snapshot, so a row picked under the filters (still
    // pinned, still holding every gram) is projected in that same state rather
    // than after a concurrent writer changed it. Dropping it rolls back, which
    // for a read-only transaction just ends the snapshot.
    let snapshot = conn.unchecked_transaction().map_err(storage_err)?;
    let Some(picked) = walk_newest_full_overlap(&snapshot, query)? else {
        return Ok(None);
    };
    let collected = project_picked_rows(&snapshot, query, &picked)?;
    Ok(Some(collected))
}

/// Ids of the newest `limit` rows holding every query gram, in recency order,
/// or `None` when the newest `dense_window` live rows hold fewer. `LIMIT`
/// bounds the walk to exactly that many rows however many share a timestamp,
/// and the walk stops as soon as the page fills. Each probe sits in a `CASE`
/// so a row is dropped at its first missing gram.
fn walk_newest_full_overlap(
    conn: &Connection,
    query: &NgramSql<'_>,
) -> Result<Option<Vec<String>>> {
    let mut probes = String::new();
    for _ in query.grams {
        probes.push_str(
            "WHEN NOT EXISTS (SELECT 1 FROM ngrams n WHERE n.gram = ? AND n.entry_id = e.id) THEN 0\n",
        );
    }
    let sql = format!(
        "SELECT e.id,
                CASE {probes}
                     WHEN NOT EXISTS (SELECT 1 FROM search_documents sd WHERE sd.entry_id = e.id) THEN 0
                     ELSE 1
                END AS full_overlap
         FROM entries e
         WHERE e.deleted_at IS NULL
           AND e.sensitivity != 'blocked'
           {extra}
         ORDER BY e.created_at DESC
         LIMIT ?",
        extra = query.filter.sql,
    );
    let mut stmt = conn.prepare_cached(&sql).map_err(storage_err)?;
    let mut bound: Vec<&dyn ToSql> = query.grams.iter().map(|g| g as &dyn ToSql).collect();
    bound.extend(query.filter.params.iter().map(|p| &**p as &dyn ToSql));
    bound.push(&query.dense_window);
    let mut rows = stmt
        .query(rusqlite::params_from_iter(bound))
        .map_err(storage_err)?;
    let want = usize::try_from(query.limit).unwrap_or(0);
    let mut picked = Vec::with_capacity(want);
    while picked.len() < want {
        let Some(row) = rows.next().map_err(storage_err)? else {
            return Ok(None);
        };
        let full_overlap: bool = row.get(1).map_err(storage_err)?;
        if full_overlap {
            picked.push(row.get::<_, String>(0).map_err(storage_err)?);
        }
    }
    Ok(Some(picked))
}

/// Candidate columns for the walked ids, in walk order, collected under the
/// candidate budget like every other branch.
fn project_picked_rows(
    conn: &Connection,
    query: &NgramSql<'_>,
    picked: &[String],
) -> Result<Vec<NgramCandidate>> {
    // An empty page (a zero candidate budget) would render `VALUES` with no
    // rows, which is a syntax error.
    if picked.is_empty() {
        return Ok(Vec::new());
    }
    let values = std::iter::repeat_n("(?, ?)", picked.len())
        .collect::<Vec<_>>()
        .join(",");
    let columns = match_columns();
    let sql = format!(
        "WITH picked(id, ord) AS (VALUES {values})
         SELECT {columns}, {hits} AS hits
         FROM picked p
         JOIN entries e ON e.id = p.id
         JOIN search_documents d ON d.entry_id = e.id
         WHERE e.deleted_at IS NULL
           AND e.sensitivity != 'blocked'
         ORDER BY p.ord",
        hits = query.grams.len(),
    );
    let ordinals: Vec<i64> = (0..).take(picked.len()).collect();
    let mut bound: Vec<&dyn ToSql> = Vec::with_capacity(picked.len() * 2 + 3);
    for (id, ord) in picked.iter().zip(&ordinals) {
        bound.push(id);
        bound.push(ord);
    }
    bound.extend([
        &query.normalized as &dyn ToSql,
        &query.normalized,
        &query.normalized,
    ]);
    collect_ngram_rows(conn, &sql, &bound, query)
}

/// Rank every row holding at least one query gram by overlap, then recency.
pub(super) fn ranked_ngram_candidates(
    conn: &Connection,
    query: &NgramSql<'_>,
) -> Result<Vec<NgramCandidate>> {
    let placeholders = std::iter::repeat_n("?", query.grams.len())
        .collect::<Vec<_>>()
        .join(",");
    let columns = match_columns();
    // Rank first, read the text afterwards. A frequent gram matches a large
    // share of the history, and running the text match over the full normalized
    // body of every matching row before `LIMIT` made the cost grow with the
    // posting list instead of the page. `ranked` keeps only small columns, so
    // the body is read for at most `limit` rows. It is named `e` because it
    // stands in for the entry in `match_columns`, which saves looking every
    // entry up again. A subquery with `LIMIT` is never flattened into the outer
    // join, so the order of work is fixed.
    //
    // A document lists each gram once (`generate_document_ngrams` removes
    // duplicates), so counting its postings counts distinct grams.
    let sql = format!(
        "WITH matched AS (
             SELECT entry_id, COUNT(*) AS hits
             FROM ngrams
             WHERE gram IN ({placeholders})
             GROUP BY entry_id
         ),
         ranked AS (
             SELECT e.id, e.content_kind, e.created_at, e.use_count, e.pinned,
                    e.source_app_name, m.hits AS hits, sd.doc_id AS doc_id
             FROM matched m
             CROSS JOIN entries e ON e.id = m.entry_id
             CROSS JOIN search_documents sd ON sd.entry_id = m.entry_id
             WHERE e.deleted_at IS NULL
               AND e.sensitivity != 'blocked'
               {extra}
             ORDER BY m.hits DESC, e.created_at DESC
             LIMIT ?
         )
         SELECT {columns}, e.hits
         FROM ranked e
         CROSS JOIN search_documents d ON d.doc_id = e.doc_id
         ORDER BY e.hits DESC, e.created_at DESC",
        extra = query.filter.sql,
    );
    // Positional parameters bind in textual order: the CTEs' grams, filters
    // and limit come before the projection's text-match operands.
    let mut bound: Vec<&dyn ToSql> = query.grams.iter().map(|g| g as &dyn ToSql).collect();
    bound.extend(query.filter.params.iter().map(|p| &**p as &dyn ToSql));
    bound.push(&query.limit);
    bound.extend([
        &query.normalized as &dyn ToSql,
        &query.normalized,
        &query.normalized,
    ]);
    collect_ngram_rows(conn, &sql, &bound, query)
}

/// Run an ngram candidate query and collect its rows under the candidate
/// budget.
fn collect_ngram_rows(
    conn: &Connection,
    sql: &str,
    bound: &[&dyn ToSql],
    query: &NgramSql<'_>,
) -> Result<Vec<NgramCandidate>> {
    let mut stmt = conn.prepare_cached(sql).map_err(storage_err)?;
    #[allow(clippy::cast_precision_loss)]
    let total = query.grams.len() as f32;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(bound), |row| {
            let hits: i64 = row.get(BRANCH_SIGNAL_COLUMN).unwrap_or(0);
            let candidate = row_to_match(row)?;
            Ok((candidate, hits))
        })
        .map_err(storage_err)?;
    let mut out = ByteBoundedVec::new(query.max_count, query.max_bytes);
    for row in rows {
        let (candidate, hits) = row.map_err(storage_err)?;
        #[allow(clippy::cast_precision_loss)]
        let overlap = (hits as f32 / total).clamp(0.0, 1.0);
        let hit = NgramCandidate {
            candidate,
            ngram_overlap: overlap,
        };
        let owned_bytes = hit.candidate.owned_byte_count();
        if !out.push(hit, owned_bytes) {
            break;
        }
    }
    Ok(out.into_vec())
}

pub(super) fn upsert_document_blocking(
    tx: &rusqlite::Transaction<'_>,
    doc: &SearchDocument,
) -> Result<()> {
    let entry_id = doc.entry_id.to_string();
    // `search_fts` is an external-content FTS5 over `search_documents`;
    // the ai/ad/au triggers keep it in sync, so we only upsert the
    // content row here.
    // Stamp the current generator revision in the same statement that writes
    // the grams below, so a freshly-captured document is never seen as stale by
    // the background rebuild worker (which fetches rows with
    // `ngram_index_version < NGRAM_INDEX_VERSION`).
    tx.execute(
        "INSERT INTO search_documents
            (entry_id, title, preview, normalized_text, language, ngram_index_version)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(entry_id) DO UPDATE SET
            title = excluded.title,
            preview = excluded.preview,
            normalized_text = excluded.normalized_text,
            language = excluded.language,
            ngram_index_version = excluded.ngram_index_version",
        params![
            entry_id,
            doc.title,
            doc.preview,
            doc.normalized_text,
            doc.language,
            NGRAM_INDEX_VERSION,
        ],
    )
    .map_err(storage_err)?;
    tx.execute("DELETE FROM ngrams WHERE entry_id = ?1", params![entry_id])
        .map_err(storage_err)?;
    let mut stmt = tx
        .prepare("INSERT OR IGNORE INTO ngrams (gram, entry_id, position) VALUES (?1, ?2, ?3)")
        .map_err(storage_err)?;
    for (position, gram) in generate_document_ngrams(&doc.normalized_text)
        .iter()
        .enumerate()
    {
        stmt.execute(params![gram, entry_id, position as i64])
            .map_err(storage_err)?;
    }
    Ok(())
}

pub(super) fn delete_search_rows(tx: &rusqlite::Transaction<'_>, entry_id: &str) -> Result<()> {
    // `search_fts` is an external-content FTS5 over `search_documents`;
    // its ad trigger fires on the search_documents delete below.
    tx.execute(
        "DELETE FROM search_documents WHERE entry_id = ?1",
        params![entry_id],
    )
    .map_err(storage_err)?;
    tx.execute("DELETE FROM ngrams WHERE entry_id = ?1", params![entry_id])
        .map_err(storage_err)?;
    Ok(())
}

const fn recent_order_sql(order: RecentOrder) -> &'static str {
    match order {
        RecentOrder::ByRecency => "ORDER BY e.created_at DESC",
        RecentOrder::ByUseCount => {
            "ORDER BY e.use_count DESC, COALESCE(e.last_used_at, e.created_at) DESC, e.created_at DESC"
        }
    }
}

/// The newest live entries the filter admits, in `order`, projected through
/// `listed_columns` so the per-keystroke empty-query path never carries
/// bodies (same shape as `fetch_recent_entries`, which `list_recent` keeps for
/// full-entry reads), and collected within `budget`.
fn read_recent_candidates(
    conn: &Connection,
    filter: &FilterFragment,
    order: RecentOrder,
    budget: SearchCandidateBudget,
) -> Result<Vec<SearchCandidate>> {
    let limit_i64 = clamp_limit(budget.max_count());
    let max_count = usize::try_from(limit_i64).unwrap_or(0);
    let order_sql = recent_order_sql(order);
    let columns = listed_columns();
    let sql = format!(
        "SELECT {columns}
         FROM entries e
         LEFT JOIN search_documents d ON d.entry_id = e.id
         WHERE e.deleted_at IS NULL
           AND e.sensitivity != 'blocked'
           {extra}
         {order_sql}
         LIMIT ?",
        extra = filter.sql,
    );
    let mut stmt = conn.prepare_cached(&sql).map_err(storage_err)?;
    let mut bound: Vec<&dyn ToSql> = filter.params.iter().map(|p| &**p as &dyn ToSql).collect();
    bound.push(&limit_i64);
    let rows = stmt
        .query_map(rusqlite::params_from_iter(bound), row_to_candidate)
        .map_err(storage_err)?;
    let mut candidates = ByteBoundedVec::new(max_count, budget.max_bytes());
    for row in rows {
        let candidate = row.map_err(storage_err)?;
        let owned_bytes = candidate.owned_byte_count();
        if !candidates.push(candidate, owned_bytes) {
            break;
        }
    }
    Ok(candidates.into_vec())
}

pub(super) fn fetch_recent_entries(
    conn: &Connection,
    filter: &FilterFragment,
    order: RecentOrder,
    limit: i64,
) -> Result<Vec<ClipboardEntry>> {
    let order_sql = recent_order_sql(order);
    let sql = format!(
        "SELECT e.*, d.title, d.preview, d.normalized_text, d.language
         FROM entries e
         LEFT JOIN search_documents d ON d.entry_id = e.id
         WHERE e.deleted_at IS NULL
           AND e.sensitivity != 'blocked'
           {extra}
         {order_sql}
         LIMIT ?",
        extra = filter.sql,
    );
    let mut stmt = conn.prepare_cached(&sql).map_err(storage_err)?;
    let mut bound: Vec<&dyn ToSql> = filter.params.iter().map(|p| &**p as &dyn ToSql).collect();
    bound.push(&limit);
    let rows = stmt
        .query_map(rusqlite::params_from_iter(bound), row_to_entry)
        .map_err(storage_err)?;
    let mut entries = Vec::new();
    for row in rows {
        entries.push(row.map_err(storage_err)?);
    }
    Ok(entries)
}

fn escape_like(input: &str) -> String {
    input
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

/// Hard ceiling for any candidate-provider `LIMIT` regardless of caller.
///
/// The `SearchService` already clamps its result limit to 200 and
/// over-samples by 8x, so a legitimate candidate request tops out at
/// 1600. Going an order of magnitude above that absorbs any future
/// growth while still bounding direct callers (FTS, tests, future
/// extensions) that bypass the service. Without this cap a pathological
/// `usize` would either wrap to a negative `LIMIT` (which `SQLite`
/// treats as unbounded) or, if non-negative, force a multi-million-row
/// scan and Vec allocation per keystroke.
const MAX_CANDIDATE_LIMIT: i64 = 10_000;

/// Recent-entry window the substring (LIKE) candidate scanner is restricted
/// to when the trigram index can't serve the query (one or two characters, or
/// more than [`TRIGRAM_SPARSE_HITS`] matches). The scan can't hit a secondary
/// index for `%term%`, so it trades unbounded recall on very old rows for
/// predictable per-keystroke latency: FTS and ngram still see the entire
/// corpus, this branch only backstops them on the recent window where exact
/// substring matches are most useful.
const SUBSTRING_SCAN_WINDOW: i64 = 5_000;

/// Clamp a `usize` candidate limit down to a safe `i64` for `SQLite`'s
/// `LIMIT` clause. See [`MAX_CANDIDATE_LIMIT`] for the upper bound
/// rationale.
fn clamp_limit(limit: usize) -> i64 {
    i64::try_from(limit)
        .unwrap_or(MAX_CANDIDATE_LIMIT)
        .clamp(0, MAX_CANDIDATE_LIMIT)
}

#[derive(Default)]
pub(super) struct FilterFragment {
    pub(super) sql: String,
    // `Send + Sync` is required because `FilterFragment` is built outside
    // `run_blocking` and then moved into the blocking closure where the
    // actual SQL is executed. Without these bounds the closure can't cross
    // tokio's thread boundary.
    pub(super) params: Vec<Box<dyn ToSql + Send + Sync>>,
}

impl FilterFragment {
    /// The filter for a branch that matches document text: it also leaves out
    /// images whose recognized text is withdrawn but not yet out of the index.
    fn for_text_match(mut self, conn: &Connection) -> Result<Self> {
        if has_withdrawn_text(conn)? {
            self.sql.push_str(NOT_WITHDRAWN_SQL);
        }
        Ok(self)
    }
}

pub(super) fn build_filter_fragment(filters: &SearchFilters) -> Result<FilterFragment> {
    let mut fragment = FilterFragment::default();
    if !filters.kinds.is_empty() {
        let placeholders = std::iter::repeat_n("?", filters.kinds.len())
            .collect::<Vec<_>>()
            .join(",");
        let _ = write!(fragment.sql, " AND e.content_kind IN ({placeholders})");
        for kind in &filters.kinds {
            fragment
                .params
                .push(Box::new(kind_to_str(*kind).to_owned()));
        }
    }
    if filters.pinned_only {
        fragment.sql.push_str(" AND e.pinned = 1");
    }
    if filters.exclude_pinned {
        fragment.sql.push_str(" AND e.pinned = 0");
    }
    if let Some(source) = &filters.source_app {
        fragment
            .sql
            .push_str(" AND (e.source_bundle_id = ? OR e.source_app_name = ?)");
        fragment.params.push(Box::new(source.clone()));
        fragment.params.push(Box::new(source.clone()));
    }
    if let Some(after) = filters.created_after {
        // Bind the RFC 3339 rendering, not an `unwrap_or_default()` empty
        // string: `e.created_at >= ''` is always true, so a format failure
        // would silently disable the lower bound instead of surfacing. The
        // format is effectively infallible, but `format_time` returns the
        // failure as a storage error so the filter never degrades to a no-op.
        fragment.sql.push_str(" AND e.created_at >= ?");
        fragment.params.push(Box::new(format_time(after)?));
    }
    if let Some(before) = filters.created_before {
        fragment.sql.push_str(" AND e.created_at <= ?");
        fragment.params.push(Box::new(format_time(before)?));
    }
    Ok(fragment)
}
