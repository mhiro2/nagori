use std::time::{Duration, Instant};

use nagori_core::{AppError, Result};
use rusqlite::{Params, TransactionBehavior, params};
use time::OffsetDateTime;

use super::SqliteStore;
use super::convert::{format_time, storage_err};

/// Most rows one eviction round of [`SqliteStore::enforce_total_bytes`] looks
/// at. [`HARD_DELETE_BATCH_BYTES`] can end the round before it reaches them
/// all.
pub(crate) const TOTAL_BYTES_EVICTION_BATCH: i64 = 64;

/// Most rows hard-deleted per transaction by the bulk reclaim paths
/// ([`SqliteStore::purge_deleted`], [`SqliteStore::purge_history`],
/// [`SqliteStore::clear_older_than`],
/// [`SqliteStore::enforce_retention_count`]).
///
/// A hard delete cascades into representations, blobs, embeddings,
/// thumbnails, and the FTS/ngram index, and `secure_delete` zeroes every freed
/// page — trimming a 20k-row history measured ~25s. Doing that in one
/// transaction holds the single writer for the whole run, so a capture landing
/// meanwhile waits out `busy_timeout` and fails with `database is locked`, and
/// any clip copied before the capture loop's retry is lost. Every round
/// therefore commits on its own and returns the pooled connection.
pub(super) const HARD_DELETE_BATCH: i64 = 256;

/// Most payload bytes hard-deleted per transaction, unless a single row is
/// larger: a round always takes at least one row.
///
/// The row limits alone do not bound how long the writer is held, because the
/// cost of a row follows its text: taking one 512 KB entry of dense Japanese
/// out of the FTS indexes measured ~2.5s (~0.1s for ordinary words), so a full
/// row batch of them outlasted `busy_timeout` many times over. The limit is
/// the default entry size limit, i.e. one such entry per round, while short
/// clips still reach the row limit first. Timing the round instead would not
/// work: FTS5 defers the work of a delete to the next statement or the commit.
pub(super) const HARD_DELETE_BATCH_BYTES: u64 = 512 * 1024;

/// Pause between hard-delete rounds once they have held the writer for
/// [`HARD_DELETE_HOLD`] since the last pause.
///
/// Short rounds alone do not let a capture in: `SQLite`'s busy handler is a
/// sleep-and-retry with no hand-off, so a reclaim that re-took the lock the
/// moment it committed could win every time while the capture slept, and the
/// capture would still run out its `busy_timeout`. The default busy handler's
/// back-off tops out at 100ms between retries, so a gap longer than that
/// guarantees a waiting writer retries — and gets the lock — before the
/// reclaim's next round.
const HARD_DELETE_YIELD: Duration = Duration::from_millis(120);

/// How long hard-delete rounds may run back to back before they pause.
///
/// Images are large but quick to delete, so a round of one or two of them is
/// over in milliseconds; pausing after each would make clearing a history of
/// screenshots take minutes of nothing but pauses.
const HARD_DELETE_HOLD: Duration = Duration::from_millis(100);

/// `PRAGMA auto_vacuum` value for a database without auto-vacuum (`1` is full,
/// `2` incremental).
const AUTO_VACUUM_NONE: i64 = 0;

/// Free pages released per `incremental_vacuum` statement in
/// [`SqliteStore::vacuum`].
///
/// Each statement is its own autocommit write transaction, so the chunk bounds
/// how long a reclaim holds the single writer: 2048 pages is 8 MiB at the
/// default 4 KiB page size, so a capture that lands mid-reclaim waits for one
/// chunk instead of the whole freelist.
const INCREMENTAL_VACUUM_CHUNK_PAGES: i64 = 2048;

/// Fold the WAL back into the main file and truncate it to zero length after
/// a purge that deleted at least one row.
///
/// `secure_delete = ON` zeroes the *freed pages in the main database*, but
/// the pre-deletion content also lives in the historical WAL frames written
/// before the delete; a passive `wal_autocheckpoint` neither truncates the
/// WAL nor guarantees those frames are gone. `TRUNCATE` checkpoints every
/// frame into the (now-zeroed) main file and shrinks the `-wal` sidecar to
/// zero, so the cleartext a user copied just before *Clear history* /
/// retention does not survive in `nagori.sqlite-wal`.
///
/// Best-effort: the rows are already gone once the transaction committed, so a
/// busy checkpoint (a concurrent reader holding the WAL open) must not turn a
/// successful purge into an error — clear-on-quit relies on the purge result
/// to clear its fail-closed marker. The next checkpoint or maintenance VACUUM
/// reclaims the residue instead.
///
/// `pub(super)` so the immediate hard-delete of a `Secret` row in
/// [`super::entry`]'s `mark_deleted` follows the same WAL-scrub contract as the
/// deferred purge paths here.
pub(super) fn checkpoint_truncate_after_purge(conn: &rusqlite::Connection, deleted: usize) {
    if deleted == 0 {
        return;
    }
    checkpoint_truncate(conn);
}

/// Best-effort `wal_checkpoint(TRUNCATE)`: the caller's write already
/// committed, so a failed truncate is logged rather than surfaced.
///
/// A reader that outlasts `busy_timeout` does not make the pragma fail — it
/// reports `busy = 1` in its result row and leaves the WAL untruncated — so the
/// row is read and that case logged too, instead of passing silently.
fn checkpoint_truncate(conn: &rusqlite::Connection) {
    match conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
        row.get::<_, i64>(0)
    }) {
        Ok(0) => {}
        Ok(_) => tracing::warn!("wal_checkpoint_truncate_busy"),
        Err(err) => tracing::warn!(error = %err, "wal_checkpoint_truncate_failed"),
    }
}

impl SqliteStore {
    /// Physically delete aged-out, non-pinned rows. `ON DELETE CASCADE`
    /// (plus `recursive_triggers` firing `search_documents_ad_fts`) drops each
    /// row's representations, image/blob payloads, embeddings, thumbnails, and
    /// search/ngram index along with it, so the content is gone from the live
    /// table rather than tombstoned and left on disk indefinitely. No
    /// `deleted_at` predicate: a hard delete of an already-tombstoned row
    /// (from a per-entry delete) is just cleanup we want anyway.
    ///
    /// Runs in short rounds (see [`Self::hard_delete_in_rounds`]) so a large
    /// backlog (the first sweep after shortening the retention window) cannot
    /// hold the writer long enough to make a concurrent capture fail.
    pub async fn clear_older_than(&self, cutoff: OffsetDateTime) -> Result<usize> {
        let cutoff = format_time(cutoff)?;
        self.hard_delete_selected(
            "SELECT id, total_byte_count FROM entries
             WHERE pinned = 0 AND created_at < ?1
             LIMIT ?2",
            (cutoff, HARD_DELETE_BATCH),
        )
        .await
    }

    /// Hide every non-pinned entry immediately, deferring the physical delete
    /// to [`Self::purge_deleted`]. This is the interactive "Clear history"
    /// primitive; [`Self::clear_non_pinned`] is the synchronous counterpart
    /// clear-on-quit needs.
    ///
    /// Why the split: the hard delete cascades into representations, blobs,
    /// embeddings, thumbnails, and the FTS/ngram index with `secure_delete`
    /// zeroing every freed page, which measures ~13s for 20k entries and scales
    /// from there. Nothing leaves the palette until that transaction commits,
    /// so on a large history the user clears their clipboard and keeps seeing
    /// it — the readers are still on the pre-commit snapshot. Stamping
    /// `deleted_at` instead costs ~170ms for the same 20k rows and every live
    /// query already filters `deleted_at IS NULL`, so the history disappears
    /// from the palette, CLI, and search the moment this commits.
    ///
    /// `Secret` rows are hard-deleted inline rather than tombstoned, mirroring
    /// `mark_deleted`: their cleartext must never outlive the delete, and there
    /// are few enough of them that they cannot dominate the latency.
    ///
    /// The search/ngram rows are deliberately *not* dropped here (unlike
    /// `mark_deleted`, which does drop them for the row it tombstones). A
    /// single tombstone can sit until the next 30-minute maintenance sweep, so
    /// scrubbing the index early is worth it there; a bulk clear kicks the
    /// purge immediately and the index rows are on the same cascade as the
    /// bodies, so deleting them separately would just pay the expensive part of
    /// the purge on the interactive path for no privacy gain. Every search path
    /// joins `entries` and filters `deleted_at IS NULL`, so a stale index row
    /// cannot surface a hidden entry in the meantime.
    pub async fn tombstone_non_pinned(&self) -> Result<usize> {
        self.run_blocking(move |store| {
            let now = format_time(OffsetDateTime::now_utc())?;
            let mut conn = store.conn()?;
            // `BEGIN IMMEDIATE`: the secret purge and the tombstone must cover
            // the same row set, so take the write lock up front rather than
            // letting a capture commit between the two statements.
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(storage_err)?;
            let purged_secret = tx
                .execute(
                    "DELETE FROM entries
                     WHERE pinned = 0 AND deleted_at IS NULL AND sensitivity = 'secret'",
                    [],
                )
                .map_err(storage_err)?;
            let hidden = tx
                .execute(
                    "UPDATE entries SET deleted_at = ?1, updated_at = ?1
                     WHERE pinned = 0 AND deleted_at IS NULL",
                    params![now],
                )
                .map_err(storage_err)?;
            tx.commit().map_err(storage_err)?;
            // Only the secret delete freed pages; the tombstone leaves the
            // bodies in place for the purge, which runs its own checkpoint.
            checkpoint_truncate_after_purge(&conn, purged_secret);
            Ok(hidden + purged_secret)
        })
        .await
    }

    /// Physically delete every non-pinned entry. Used by the desktop's
    /// `clear_on_quit` setting, which cannot defer the reclaim: the app is
    /// exiting, so there is no later moment to run the purge in and the
    /// guarantee is that nothing survives the quit. Pinned rows survive so
    /// users can keep curated snippets across the purge.
    ///
    /// This is a *hard* delete: the cascade drops each row's representations,
    /// blobs, embeddings, thumbnails, and search/ngram index, so "Clear
    /// history" leaves nothing recoverable from the live table — including
    /// rows a per-entry delete previously tombstoned, which are unpinned and
    /// therefore swept here too.
    pub async fn clear_non_pinned(&self) -> Result<usize> {
        self.run_blocking(move |store| {
            let mut conn = store.conn()?;
            let tx = conn.transaction().map_err(storage_err)?;
            let changed = tx
                .execute("DELETE FROM entries WHERE pinned = 0", [])
                .map_err(storage_err)?;
            tx.commit().map_err(storage_err)?;
            checkpoint_truncate_after_purge(&conn, changed);
            Ok(changed)
        })
        .await
    }

    /// Physically delete everything a history clear covers: every unpinned
    /// row, whatever its timestamps say, and every tombstoned row, pinned or
    /// not. Live pinned rows stay. Returns the number of rows removed, already
    /// tombstoned ones included.
    ///
    /// For a caller with no later moment to purge in and no UI waiting on the
    /// result: `nagori clear --all` run against the store directly. Unlike
    /// [`Self::tombstone_non_pinned`] nothing is left for a maintenance loop
    /// that is not running, and unlike [`Self::clear_older_than`] no clock is
    /// consulted, so a row stamped in the future (the clock was set back) goes
    /// too.
    pub async fn purge_history(&self) -> Result<usize> {
        self.hard_delete_selected(
            "SELECT id, total_byte_count FROM entries
             WHERE pinned = 0 OR deleted_at IS NOT NULL
             LIMIT ?1",
            (HARD_DELETE_BATCH,),
        )
        .await
    }

    /// Physically delete every soft-deleted (tombstoned) row, regardless of
    /// pin state. `mark_deleted` only tombstones — it filters the row out of
    /// every live query immediately but leaves its body, representation blobs,
    /// embeddings, thumbnails, and search/ngram index on disk so the
    /// interactive delete stays cheap. This is the deferred reclaim the
    /// maintenance loop runs: the FK cascade (plus `recursive_triggers`) drops
    /// each tombstoned row's children, so a deleted secret actually leaves the
    /// file rather than lingering indefinitely.
    ///
    /// Crucially this is the only path short of a full
    /// [`Self::purge_history`] that reclaims a tombstoned **pinned** row.
    /// Every other hard-delete path is `pinned = 0` limited
    /// (`clear_older_than` / `clear_non_pinned`) or `deleted_at IS NULL`
    /// limited (`enforce_retention_count` / `enforce_total_bytes`), so a
    /// "delete this pinned secret" would otherwise keep its content, blobs,
    /// thumbnail, and embedding on disk forever — contradicting the
    /// `secure_delete` design. The `wal_checkpoint(TRUNCATE)` follow-up matches
    /// the documented purge contract so the pre-deletion cleartext cannot
    /// survive in historical WAL frames.
    ///
    /// Runs in short rounds (see [`Self::hard_delete_in_rounds`]), so a bulk
    /// clear's backlog cannot hold the single writer for the whole reclaim and
    /// starve captures behind it.
    pub async fn purge_deleted(&self) -> Result<usize> {
        self.hard_delete_selected(
            "SELECT id, total_byte_count FROM entries WHERE deleted_at IS NOT NULL LIMIT ?1",
            (HARD_DELETE_BATCH,),
        )
        .await
    }

    /// Hard-delete every row `select` finds, in rounds of [`delete_round`].
    ///
    /// `select` must return the id and payload size of at most
    /// [`HARD_DELETE_BATCH`] rows. It runs again
    /// each round, so a round sees the effect of the previous one and of any
    /// capture that committed in between.
    async fn hard_delete_selected<P>(&self, select: &'static str, params: P) -> Result<usize>
    where
        P: Params + Clone + Send + 'static,
    {
        self.hard_delete_in_rounds(move |conn| delete_round(conn, select, params.clone()))
            .await
    }

    /// Run `round` until it reports that nothing is left to delete, then fold
    /// the WAL back once if anything was deleted.
    ///
    /// Every round commits its own transaction on a freshly checked-out pooled
    /// connection, and the rounds pause for [`HARD_DELETE_YIELD`] every
    /// [`HARD_DELETE_HOLD`], which is what lets a capture take the writer in
    /// between. A failing round still checkpoints the rounds already committed
    /// before surfacing the error, so their deleted content does not linger in
    /// the WAL.
    async fn hard_delete_in_rounds<F>(&self, round: F) -> Result<usize>
    where
        F: Fn(&mut rusqlite::Connection) -> Result<DeleteRound> + Clone + Send + 'static,
    {
        let mut deleted = 0_usize;
        let mut held = Duration::ZERO;
        loop {
            let round = round.clone();
            let started = Instant::now();
            let outcome = self
                .run_blocking(move |store| {
                    let mut conn = store.conn()?;
                    round(&mut conn)
                })
                .await;
            let outcome = match outcome {
                Ok(outcome) => outcome,
                Err(err) => return Err(self.checkpoint_after_partial_delete(deleted, err).await),
            };
            deleted += outcome.removed;
            if outcome.done {
                break;
            }
            held += started.elapsed();
            if held >= HARD_DELETE_HOLD {
                tokio::time::sleep(HARD_DELETE_YIELD).await;
                held = Duration::ZERO;
            }
        }
        if deleted > 0 {
            self.checkpoint_truncate().await;
        }
        Ok(deleted)
    }

    /// Checkpoint the rounds a bulk delete committed before `err` stopped it
    /// — the rows are gone, so their content must not survive in the WAL —
    /// then hand `err` back for the caller to surface.
    async fn checkpoint_after_partial_delete(&self, deleted: usize, err: AppError) -> AppError {
        if deleted > 0 {
            self.checkpoint_truncate().await;
        }
        err
    }

    /// Fold the WAL back into the main file once a bulk delete has drained.
    /// Best-effort for the same reason as
    /// [`checkpoint_truncate_after_purge`]: the rows are already gone, so a
    /// busy checkpoint must not turn a completed purge into an error.
    async fn checkpoint_truncate(&self) {
        let checkpointed = self
            .run_blocking(move |store| {
                let conn = store.conn()?;
                checkpoint_truncate_after_purge(&conn, 1);
                Ok(())
            })
            .await;
        if let Err(err) = checkpointed {
            tracing::warn!(error = %err, "bulk_delete_checkpoint_failed");
        }
    }

    pub async fn enforce_retention_count(&self, max_entries: usize) -> Result<usize> {
        if max_entries == 0 {
            return Ok(0);
        }
        // Settings already clamps to `MAX_RETENTION_COUNT` (1_000_000), but
        // convert at the boundary so a future caller that bypasses settings
        // (FFI, manual maintenance hook) gets a clean error instead of a
        // silently truncated `OFFSET` from `as i64`.
        let max_entries_i64 = i64::try_from(max_entries).map_err(|err| {
            AppError::storage(format!(
                "history_retention_count {max_entries} exceeds i64 range: {err}"
            ))
        })?;
        // Physically delete the oldest live, unpinned rows beyond the cap.
        // The cap bounds *live* history, so the subquery selects from
        // `deleted_at IS NULL` rows; the cascade drops each evicted row's
        // representations, blobs, embeddings, thumbnails, and search index
        // with it, so a retention cap actually reclaims disk instead of
        // leaving tombstones that grow the file forever. Each round takes the
        // next rows past the cap, so a capture committed between rounds
        // simply shifts one more old row over it.
        self.hard_delete_selected(
            "SELECT id, total_byte_count FROM entries
             WHERE deleted_at IS NULL AND pinned = 0
             ORDER BY created_at DESC
             LIMIT ?2 OFFSET ?1",
            (max_entries_i64, HARD_DELETE_BATCH),
        )
        .await
    }

    /// Evict the oldest live, unpinned rows until their retained payload fits
    /// `max_total_bytes`.
    ///
    /// Runs in short rounds (see [`evict_total_bytes_round`]), so shrinking the
    /// budget far below a large history cannot hold the writer for the whole
    /// eviction and make a concurrent capture fail. The budget total is re-read
    /// every round, so a
    /// capture that lands between rounds is counted against the budget like
    /// any other row.
    pub async fn enforce_total_bytes(&self, max_total_bytes: u64) -> Result<usize> {
        self.hard_delete_in_rounds(move |conn| evict_total_bytes_round(conn, max_total_bytes))
            .await
    }

    /// Return the database's free pages to the filesystem.
    ///
    /// Databases run in `auto_vacuum = INCREMENTAL` (set before the first
    /// table in `configure_connection`), so this normally releases the
    /// freelist in [`INCREMENTAL_VACUUM_CHUNK_PAGES`] chunks: no copy of the
    /// database is built and the writer is free between chunks. A database
    /// created before that mode existed is still `auto_vacuum = NONE`, where
    /// the only way to shrink the file — and to switch the mode — is a full
    /// `VACUUM`; that one-time rebuild runs with `temp_store = FILE`, see
    /// [`rebuild_as_incremental`].
    pub async fn vacuum(&self) -> Result<()> {
        self.run_blocking(|store| {
            let conn = store.conn()?;
            let mode: i64 = conn
                .query_row("PRAGMA auto_vacuum", [], |row| row.get(0))
                .map_err(storage_err)?;
            // Only `NONE` needs the rebuild: `configure_connection` switches a
            // `FULL` database to `INCREMENTAL` in place (`SQLite` allows that
            // without a `VACUUM`), and a full-mode freelist is empty anyway.
            if mode == AUTO_VACUUM_NONE {
                rebuild_as_incremental(&conn)?;
            } else {
                release_free_pages(&conn)?;
            }
            // In WAL mode both paths write every page they move through the
            // WAL, so a full rebuild leaves a sidecar as large as the database
            // itself. The autocheckpoint copies those frames back but leaves
            // the file at that size, still holding pre-rewrite page images.
            // Truncate it here instead of waiting for `journal_size_limit` to
            // trim it on the next write.
            checkpoint_truncate(&conn);
            Ok(())
        })
        .await
    }
}

/// Outcome of one committed round of a bulk hard delete.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct DeleteRound {
    pub(super) removed: usize,
    /// No further round is needed: nothing is left to delete, or none of what
    /// is left can be.
    pub(super) done: bool,
}

/// Hard-delete the rows `select` finds, up to [`HARD_DELETE_BATCH_BYTES`].
pub(super) fn delete_round(
    conn: &mut rusqlite::Connection,
    select: &str,
    params: impl Params,
) -> Result<DeleteRound> {
    // `BEGIN IMMEDIATE` so a round that queues behind a capture waits on
    // `busy_timeout` for the writer, rather than starting as a reader and
    // failing the upgrade.
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(storage_err)?;
    let rows = select_sized_rows(&tx, select, params)?;
    let batch = leading_batch(&rows);
    let removed = delete_rows(&tx, batch)?;
    tx.commit().map_err(storage_err)?;
    // A full selection may have more rows behind it.
    let selected_all = i64::try_from(rows.len()).is_ok_and(|len| len < HARD_DELETE_BATCH);
    Ok(DeleteRound {
        removed,
        done: removed == 0 || (selected_all && batch.len() == rows.len()),
    })
}

/// Id and payload size of the rows `select` finds.
fn select_sized_rows(
    tx: &rusqlite::Transaction<'_>,
    select: &str,
    params: impl Params,
) -> Result<Vec<(String, u64)>> {
    let mut stmt = tx.prepare_cached(select).map_err(storage_err)?;
    let rows = stmt
        .query_map(params, |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })
        .map_err(storage_err)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(storage_err)?;
    rows.into_iter()
        .map(|(id, bytes)| {
            u64::try_from(bytes)
                .map(|bytes| (id, bytes))
                .map_err(|err| {
                    AppError::storage(format!("entry size overflowed u64 conversion: {err}"))
                })
        })
        .collect()
}

/// The rows from the front that fit [`HARD_DELETE_BATCH_BYTES`] together, and
/// at least the first one.
fn leading_batch(rows: &[(String, u64)]) -> &[(String, u64)] {
    let mut bytes = 0_u64;
    let len = rows
        .iter()
        .take_while(|(_, size)| {
            bytes = bytes.saturating_add(*size);
            bytes <= HARD_DELETE_BATCH_BYTES
        })
        .count();
    &rows[..len.max(1).min(rows.len())]
}

/// Hard-delete `rows` in one statement, so FTS5 updates its indexes for all of
/// them at once. The cascade drops representations, blobs, embeddings,
/// thumbnails, and the search index.
fn delete_rows(tx: &rusqlite::Transaction<'_>, rows: &[(String, u64)]) -> Result<usize> {
    let ids = rows.iter().map(|(id, _)| id).collect::<Vec<_>>();
    let ids = serde_json::to_string(&ids)
        .map_err(|err| AppError::storage(format!("entry ids did not serialize: {err}")))?;
    tx.execute(
        "DELETE FROM entries WHERE id IN (SELECT value FROM json_each(?1))",
        params![ids],
    )
    .map_err(storage_err)
}

/// One committed round of [`SqliteStore::enforce_total_bytes`], also held to
/// [`HARD_DELETE_BATCH_BYTES`].
pub(super) fn evict_total_bytes_round(
    conn: &mut rusqlite::Connection,
    max_total_bytes: u64,
) -> Result<DeleteRound> {
    // `BEGIN IMMEDIATE`: the round reads the budget total and then deletes. A
    // DEFERRED transaction would upgrade its read snapshot to a write lock at
    // the first DELETE and fail with `SQLITE_BUSY_SNAPSHOT` whenever a capture
    // committed in between, skipping the sweep; taking the write lock up front
    // waits on `busy_timeout` instead.
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(storage_err)?;
    // Budget the retained representation payload only — the `content_json`
    // envelope is bookkeeping, not user content, and for text-shaped entries
    // the same text already appears in `entry_representations.text_content`.
    // Counting both would double-charge text rows and trigger over-eager
    // eviction.
    //
    // `entries.total_byte_count` is materialised by the
    // `entry_representations_ai/ad/au_total` triggers, so the budget total is
    // a single-table aggregate.
    //
    // Pinned rows are outside the budget, mirroring `enforce_retention_count`:
    // eviction can never delete them, so counting their bytes would only let
    // pins crowd out history. Once the pinned total alone exceeded the cap,
    // every sweep would evict all unpinned rows (including a clip captured
    // seconds earlier) and still end over budget.
    let total_i64: i64 = tx
        .query_row(
            "SELECT COALESCE(SUM(total_byte_count), 0)
             FROM entries
             WHERE deleted_at IS NULL AND pinned = 0",
            [],
            |row| row.get::<_, i64>(0),
        )
        .map_err(storage_err)?;
    let mut total = u64::try_from(total_i64).map_err(|err| {
        AppError::storage(format!("entry size total overflowed u64 conversion: {err}"))
    })?;
    if total <= max_total_bytes {
        tx.commit().map_err(storage_err)?;
        return Ok(DeleteRound {
            removed: 0,
            done: true,
        });
    }

    // Evict oldest-first in bounded rounds rather than loading every live,
    // unpinned row into memory up front: a 100k-row history would otherwise
    // materialise the whole id list inside the write lock. The
    // `total_byte_count DESC` tie-break keeps same-instant rows leaving
    // largest-first, so freeing the budget costs as few rows as possible;
    // SQLite holds only the LIMIT-sized top-N while sorting. Each round
    // re-selects from the live set, so rows deleted by the previous round never
    // reappear.
    let candidates = select_sized_rows(
        &tx,
        "SELECT id, total_byte_count
         FROM entries
         WHERE deleted_at IS NULL AND pinned = 0
         ORDER BY created_at ASC, total_byte_count DESC
         LIMIT ?1",
        params![TOTAL_BYTES_EVICTION_BATCH],
    )?;
    // Only as many of them as it takes to get back under the budget.
    let needed = candidates
        .iter()
        .take_while(|(_, bytes)| {
            let over = total > max_total_bytes;
            if over {
                total = total.saturating_sub(*bytes);
            }
            over
        })
        .count();
    let batch = leading_batch(&candidates[..needed]);
    let removed = delete_rows(&tx, batch)?;
    tx.commit().map_err(storage_err)?;
    // An empty candidate set means every unpinned row is gone — only reachable
    // when the running total drifted from the live set — so stop rather than
    // spin. A non-empty round that removed nothing cannot shrink the live set
    // either: the candidate DELETE matches every selected (live, unpinned)
    // row, so this is normally unreachable, but the guard keeps the loop from
    // depending on that invariant. It keys on *rows removed*, not bytes freed:
    // oldest-first eviction legitimately passes through zero-byte rows (an
    // entry with no retained representation payload) before reaching the
    // heavier rows that actually free the budget.
    Ok(DeleteRound {
        removed,
        done: removed == 0 || (total <= max_total_bytes && batch.len() == needed),
    })
}

/// Drain the freelist of an `auto_vacuum = INCREMENTAL` database one chunk at
/// a time, so a capture waits at most one chunk for the writer.
fn release_free_pages(conn: &rusqlite::Connection) -> Result<()> {
    let freelist_count = |conn: &rusqlite::Connection| -> Result<i64> {
        conn.query_row("PRAGMA freelist_count", [], |row| row.get(0))
            .map_err(storage_err)
    };
    let mut remaining = freelist_count(conn)?;
    while remaining > 0 {
        conn.execute_batch(&format!(
            "PRAGMA incremental_vacuum({INCREMENTAL_VACUUM_CHUNK_PAGES});"
        ))
        .map_err(storage_err)?;
        let next = freelist_count(conn)?;
        // A concurrent delete can refill the freelist between chunks; keep
        // going while chunks make progress, but never spin on a count that
        // stopped falling.
        if next >= remaining {
            break;
        }
        remaining = next;
    }
    Ok(())
}

/// Rebuild an `auto_vacuum = NONE` database with `VACUUM`, switching it to
/// incremental mode so later reclaims take [`release_free_pages`].
///
/// `VACUUM` copies the whole database into a temporary database first. Under
/// the connection's usual `temp_store = MEMORY` that copy lives in RAM — the
/// peak resident set measured ~790 MB for a 600 MB database versus ~180 MB
/// with `temp_store = FILE` — so a multi-GB image history could exhaust memory.
/// The rebuild therefore switches this connection to `FILE` for the one
/// statement. `SQLite` creates that temporary file `0600` and unlinks it right
/// after opening, so the copy has no path on disk; the connection goes back to
/// `MEMORY` whether or not the rebuild succeeded.
fn rebuild_as_incremental(conn: &rusqlite::Connection) -> Result<()> {
    conn.execute_batch(
        "PRAGMA auto_vacuum = INCREMENTAL;
         PRAGMA temp_store = FILE;",
    )
    .map_err(storage_err)?;
    let rebuilt = conn.execute_batch("VACUUM").map_err(storage_err);
    let restored = conn
        .execute_batch("PRAGMA temp_store = MEMORY;")
        .map_err(storage_err);
    rebuilt.and(restored)
}
