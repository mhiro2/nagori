//! The runtime's cached search entry point and the recent-search cache handle.

use std::time::{Duration, Instant};

use nagori_core::{
    AppError, EntryId, RankedEntry, RecentOrder, Result, SearchMode, SearchQuery, SearchResult,
};

use crate::search_cache::{CacheKey, CacheLookup, SharedSearchCache, lock_or_recover};
use crate::search_session::{SearchCursor, SearchPage};

use super::{NagoriRuntime, ShutdownHandle, elapsed_ms};

impl NagoriRuntime {
    /// Shared handle to the recent-search cache so out-of-runtime mutators
    /// (notably the [`crate::CaptureLoop`] capture path) can invalidate stale
    /// hits when they push new entries into storage.
    pub fn search_cache_handle(&self) -> SharedSearchCache {
        self.search_cache.clone()
    }

    /// Drop every cached search result and bump the cache epoch.
    ///
    /// Mutation paths must call this both *before* and *after* the storage
    /// write: the pre-call closes the "existing hit served while the
    /// mutation is in flight" window (a concurrent `search` would otherwise
    /// return cached rows that pre-date the mutation between commit and
    /// post-invalidate), while the post-call rejects any stale
    /// [`crate::search_cache::RecentSearchCache::put_if_epoch`] from a
    /// search that started in parallel and snapshotted the older epoch.
    pub fn invalidate_search_cache(&self) {
        lock_or_recover(&self.search_cache).invalidate();
    }

    /// Run a search through the runtime so callers (Tauri, IPC, CLI) all
    /// share the same entry point. Storage-layer access stays on the inside
    /// of this facade so Tauri commands can stay thin.
    ///
    /// Empty queries and short prefix queries are served from
    /// [`crate::search_cache::RecentSearchCache`] when available; longer
    /// queries fall through to `SQLite` directly because the working set
    /// turns over too quickly for caching to help.
    pub async fn search(&self, mut query: SearchQuery) -> Result<Vec<SearchResult>> {
        let started = Instant::now();
        // Log only the mode (an enum), the cache outcome, the row count, and
        // the cost — never `query.raw`/`normalized`, which carry the typed
        // text. That keeps the search path's observability free of clipboard
        // contents while still surfacing slow or cache-missing queries.
        let mode = query.mode;
        query.recent_order = self.recent_order().await?;
        // Semantic mode needs a query embedding (only available here, where the
        // embedder lives), so it routes to its own embed-then-rank path rather
        // than the text-candidate cache. An empty query falls through to the
        // normal Recent path below.
        if query.mode == SearchMode::Semantic && !query.raw.trim().is_empty() {
            let results = self.semantic_search_results(query).await?;
            log_search(mode, false, results.len(), started);
            return Ok(results);
        }
        let key = CacheKey::from_query(&query);
        // Capture the epoch we observed at miss time so the post-query `put`
        // can refuse to publish stale results when a concurrent mutation
        // (capture insert, pin toggle, retention sweep, …) called
        // `invalidate` between the SQLite read and our acquisition of the
        // lock again.
        let cached_epoch = if key.is_eligible() {
            let mut cache = lock_or_recover(&self.search_cache);
            match cache.lookup(&key) {
                CacheLookup::Hit(hit) => {
                    // Release the cache mutex before logging.
                    drop(cache);
                    log_search(mode, true, hit.len(), started);
                    return Ok(hit);
                }
                CacheLookup::Miss { epoch } => Some(epoch),
            }
        } else {
            None
        };
        let results = self.store.search(query).await?;
        if let Some(epoch) = cached_epoch {
            lock_or_recover(&self.search_cache).put_if_epoch(key, results.clone(), epoch);
        }
        log_search(mode, false, results.len(), started);
        Ok(results)
    }

    /// The user's recent-order preference.
    ///
    /// Reads the in-memory watch snapshot, not the store: this runs on every
    /// keystroke, and `get_settings()` would pay a `SQLite` round-trip plus a
    /// full `validate()` (which recompiles every `regex_denylist` pattern) per
    /// call. Every settings writer re-publishes the watch, so it is current —
    /// except before the startup `refresh_settings_from_store` lands, when it
    /// still holds `AppSettings::default()`. A search racing that window
    /// (palette opened before the async startup refresh finishes) refreshes the
    /// watch itself so a persisted `ByUseCount` is honoured from the very first
    /// keystroke; this pays the store read at most a handful of times.
    async fn recent_order(&self) -> Result<RecentOrder> {
        if self.settings_watch_seeded() {
            Ok(self.with_settings(|settings| settings.recent_order))
        } else {
            Ok(self.refresh_settings_from_store().await?.recent_order)
        }
    }

    /// Continue `query` past the rows already `listed`: order everything it
    /// matches, keep that order as the current search session, and return the
    /// first `count` entries the caller does not have yet.
    ///
    /// The order is worked out only here, so a search nobody pages through
    /// costs what it always did. An entry that scored into the listed rows'
    /// range because more candidates were considered comes first on this page
    /// rather than being lost.
    pub async fn search_rest(
        &self,
        mut query: SearchQuery,
        listed: &[EntryId],
        count: usize,
    ) -> Result<SearchPage> {
        let started = Instant::now();
        query.recent_order = self.recent_order().await?;
        let mode = query.mode;
        let session = self.search_sessions.begin();
        let ranking = self.store.rank(&query).await?;
        let ranked = ranking.entries.len();
        self.search_sessions.store(session, query, ranking, listed);
        tracing::debug!(
            mode = ?mode,
            ranked,
            elapsed_ms = elapsed_ms(started),
            "runtime_search_ranked"
        );
        self.search_next(SearchCursor { session, offset: 0 }, count)
            .await
    }

    /// The next `count` entries of the current search session, from `cursor`.
    /// Asking again with the same cursor returns the same stretch, so a page
    /// lost on the way can be requested again.
    ///
    /// # Errors
    ///
    /// [`AppError::NotFound`] when the session was closed or replaced. The
    /// caller starts over with [`Self::search_rest`] and the rows it has.
    pub async fn search_next(&self, cursor: SearchCursor, count: usize) -> Result<SearchPage> {
        let mut results = Vec::new();
        let mut at = cursor;
        loop {
            let slice = self
                .search_sessions
                .slice(at, count - results.len())
                .ok_or(AppError::NotFound)?;
            at.offset += slice.entries.len();
            // Entries deleted or filtered out since the order was fixed leave
            // a short stretch, which the next one tops up.
            results.extend(
                self.store
                    .ranked_rows(&slice.query, &slice.query.listed_filters(), &slice.entries)
                    .await?,
            );
            let exhausted = at.offset >= slice.total;
            if exhausted || results.len() >= count {
                return Ok(SearchPage {
                    results,
                    next: (!exhausted).then_some(at),
                    truncated: slice.truncated,
                });
            }
        }
    }

    /// The current rows of `ids`, as a list showing `query` would display
    /// them. Entries that are gone or no longer pass the query's filters are
    /// left out, so the caller can drop them from its list.
    pub async fn search_rows(
        &self,
        query: &SearchQuery,
        ids: &[EntryId],
    ) -> Result<Vec<SearchResult>> {
        let entries: Vec<_> = ids.iter().copied().map(RankedEntry::unscored).collect();
        self.store
            .ranked_rows(query, &query.filters, &entries)
            .await
    }

    /// Forget the search session, if any: the palette closed or searches for
    /// something else.
    pub fn close_search_session(&self) {
        self.search_sessions.close();
    }

    /// One-shot background pass that regenerates ngrams left stale by a
    /// generator-revision upgrade (kana folding / Han 1-grams).
    ///
    /// Pre-upgrade documents carry `ngram_index_version = 0` (the migration's
    /// column default); fresh captures are stamped current, so once this drains
    /// the backlog there is nothing left to do — there is no steady-state tick.
    /// It runs *after* the daemon is already serving, so startup is never
    /// blocked; CJK recall for not-yet-rebuilt rows is briefly incomplete and
    /// self-heals as batches land. A batch refused because the database was
    /// busy, or because no connection came free in time, is tried again a few
    /// times, waiting longer each time (see [`ngram_rebuild_busy_backoff`]);
    /// any other failure, or an interrupted pass, leaves the rows stale for the
    /// next daemon start to retry.
    pub async fn run_ngram_rebuild(self, mut shutdown: ShutdownHandle) {
        // Yield the single SQLite writer lock between batches so concurrent
        // captures aren't starved by the backfill.
        const BATCH_PAUSE: Duration = Duration::from_millis(10);

        let pending = match self.store.pending_ngram_rebuild().await {
            Ok(0) => return,
            Ok(pending) => pending,
            Err(err) => {
                tracing::warn!(error = %err, "ngram_rebuild_pending_check_failed");
                return;
            }
        };
        tracing::info!(pending, "ngram_rebuild_started");

        let mut done: u64 = 0;
        let mut busy_in_row: u32 = 0;
        loop {
            if shutdown.is_cancelled() {
                tracing::info!(done, pending, "ngram_rebuild_interrupted");
                return;
            }
            let pause = match self.store.rebuild_stale_ngrams().await {
                Ok(0) => break,
                Ok(batch) => {
                    done += u64::try_from(batch).unwrap_or(0);
                    busy_in_row = 0;
                    BATCH_PAUSE
                }
                Err(err) => {
                    let transient =
                        nagori_storage::is_busy(&err) || nagori_storage::is_wait_timeout(&err);
                    let backoff = transient
                        .then(|| ngram_rebuild_busy_backoff(busy_in_row))
                        .flatten();
                    let Some(backoff) = backoff else {
                        tracing::warn!(error = %err, done, "ngram_rebuild_batch_failed");
                        return;
                    };
                    busy_in_row += 1;
                    tracing::debug!(
                        error = %err,
                        done,
                        attempt = busy_in_row,
                        "ngram_rebuild_batch_busy"
                    );
                    backoff
                }
            };
            tokio::select! {
                () = shutdown.cancelled() => {
                    tracing::info!(done, pending, "ngram_rebuild_interrupted");
                    return;
                }
                () = tokio::time::sleep(pause) => {}
            }
        }

        // Searches cached before the backfill may have missed folded / single
        // Han hits; drop them so the next query re-runs against fresh grams.
        self.invalidate_search_cache();
        tracing::info!(done, "ngram_rebuild_completed");
    }
}

/// How long the ngram backfill waits before trying a batch again after
/// `busy_in_row` batches in a row were refused because the database was busy,
/// or `None` once it has tried enough and should give up until the next start.
/// Each wait doubles the one before, so a long write (a large capture, a
/// maintenance pass) is outlasted without polling the writer lock.
pub(crate) fn ngram_rebuild_busy_backoff(busy_in_row: u32) -> Option<Duration> {
    const RETRIES: u32 = 5;
    const FIRST: Duration = Duration::from_millis(200);
    (busy_in_row < RETRIES).then(|| FIRST * 2_u32.pow(busy_in_row))
}

/// Emit the per-search observability event. `mode` is an enum discriminant and
/// the remaining fields are counts/timings, so this never records query text.
fn log_search(mode: SearchMode, cache_hit: bool, row_count: usize, started: Instant) {
    tracing::debug!(
        mode = ?mode,
        cache_hit,
        row_count,
        elapsed_ms = elapsed_ms(started),
        "runtime_search"
    );
}
