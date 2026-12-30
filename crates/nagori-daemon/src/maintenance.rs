use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use nagori_core::{AppSettings, AuditLog, Result, RetentionDays};
use nagori_storage::SqliteStore;
use time::{Duration, OffsetDateTime};
use tracing::{info, warn};

use crate::NagoriRuntime;
use crate::search_cache::{CacheSuspension, SharedSearchCache};

#[derive(Clone)]
pub struct MaintenanceService {
    store: SqliteStore,
    search_cache: Option<SharedSearchCache>,
    /// Set when a sweep deleted enough rows to be worth a `VACUUM`, consumed
    /// by the *next* sweep. See [`Self::run`] for why the rewrite is
    /// deferred a round instead of running in the sweep that earned it.
    vacuum_pending: Arc<AtomicBool>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MaintenanceReport {
    pub deleted_by_age: usize,
    pub deleted_by_count: usize,
    pub deleted_by_size: usize,
    /// Tombstoned rows physically reclaimed this sweep. Distinct from the
    /// retention counters: those evict *live* rows over a cap, whereas this is
    /// the deferred hard delete of rows a per-entry delete already tombstoned —
    /// the only path that reclaims a deleted *pinned* secret.
    pub purged_deleted: usize,
    /// Whether this sweep ran the deferred `VACUUM` armed by an earlier one.
    /// It does **not** describe the deletions reported above: those arm the
    /// next sweep's rewrite rather than paying for it themselves.
    pub vacuumed: bool,
}

/// Minimum number of rows that must have been deleted in a maintenance run
/// before we arm a vacuum. Even the chunked incremental reclaim takes the
/// writer once per chunk, and a database that predates incremental mode pays
/// a one-time full rebuild; running either for every TTL'd row burns CPU and
/// disk for negligible space gains. Wait until the deletion is large enough
/// that reclaiming pages actually matters — and then run it on the
/// *following* sweep, see `vacuum_pending`.
const VACUUM_DELETION_THRESHOLD: usize = 256;

/// Age past which audit events are trimmed by the maintenance sweep.
/// `audit_events` has no other reclaim path, so without a window an app whose
/// whole job is erasing clipboard history would grow an unbounded, never-pruned
/// log table over long uptimes. Ninety days keeps a useful "where did my
/// history go?" trail while bounding the table.
const AUDIT_RETENTION_DAYS: i64 = 90;

impl MaintenanceService {
    pub fn new(store: SqliteStore) -> Self {
        Self {
            store,
            search_cache: None,
            vacuum_pending: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Wire a [`SharedSearchCache`] so it is suspended while a retention sweep
    /// deletes rows. Without it, a row evicted by
    /// `enforce_retention_age` / `enforce_retention_count` would keep
    /// surfacing in the empty-query palette until something else flushed
    /// the cache.
    #[must_use]
    pub fn with_search_cache(mut self, cache: SharedSearchCache) -> Self {
        self.search_cache = Some(cache);
        self
    }

    pub async fn run(&self, settings: &AppSettings) -> Result<MaintenanceReport> {
        // Each retention step deletes live rows over several commits, so a
        // search landing between two of them would cache rows the next one
        // removes. Suspended until all three are done, or one failed.
        let suspension = self.search_cache.clone().map(CacheSuspension::new);
        let deleted_by_count = self
            .store
            .enforce_retention_count(settings.history_retention_count)
            .await?;
        if deleted_by_count > 0 {
            self.record_retention_drop("retention_count", deleted_by_count, settings)
                .await;
        }
        let deleted_by_age = self.enforce_retention_age(settings).await?;
        if deleted_by_age > 0 {
            self.record_retention_drop("retention_age", deleted_by_age, settings)
                .await;
        }
        let deleted_by_size = if let Some(max_total_bytes) = settings.max_total_bytes {
            let deleted = self.store.enforce_total_bytes(max_total_bytes).await?;
            if deleted > 0 {
                self.record_retention_drop("retention_size", deleted, settings)
                    .await;
            }
            deleted
        } else {
            0
        };
        drop(suspension);
        // Reclaim tombstoned rows. `mark_deleted` only soft-deletes, so a
        // per-entry delete leaves the body, blobs, embeddings, thumbnail, and
        // search index on disk until this runs — and for a *pinned* deleted
        // row this is the only purge path (every retention sweep above is
        // `pinned = 0` or `deleted_at IS NULL` limited). The cache stays on:
        // tombstoned rows are already filtered out of every live query, so
        // dropping them can't change a cached search result.
        let purged_deleted = self.purge_tombstones().await?;
        // Thumbnail budget is enforced opportunistically every time a
        // new thumbnail is generated, but a stale history (settings
        // tightened, schema replayed) can leave the table above the
        // current cap. The maintenance sweep is the catch-up step.
        if let Some(budget) = settings.max_thumbnail_total_bytes {
            match self.store.enforce_thumbnail_budget(budget).await {
                Ok(evicted) if evicted > 0 => {
                    self.record_retention_drop("thumbnail_budget", evicted, settings)
                        .await;
                }
                Ok(_) => {}
                Err(err) => {
                    warn!(error = %err, "thumbnail_budget_enforce_failed");
                }
            }
        }
        // Trim the audit log to its retention window. Best-effort and not
        // counted toward `total_deleted`: these rows carry no clipboard content
        // and are small, so they neither warrant a VACUUM nor justify aborting
        // a sweep whose retention deletes already landed.
        let audit_cutoff = OffsetDateTime::now_utc() - Duration::days(AUDIT_RETENTION_DAYS);
        match self.store.purge_audit_events_older_than(audit_cutoff).await {
            Ok(removed) if removed > 0 => info!(removed, "audit_log_trimmed"),
            Ok(_) => {}
            Err(err) => warn!(error = %err, "audit_log_trim_failed"),
        }
        let total_deleted = deleted_by_age + deleted_by_count + deleted_by_size + purged_deleted;
        // The vacuum is deferred one sweep rather than run by the sweep that
        // earned it. It normally releases free pages in short chunks, but on a
        // database that predates incremental mode it is a one-time full
        // rewrite that holds the single writer for the duration. The
        // motivating case is *Clear history*: it kicks a sweep the moment the
        // user clears, and rewriting a multi-GB file right then would block
        // captures past their `busy_timeout` — losing copies — immediately
        // after an explicit user action. Carrying the flag to the next sweep still shrinks the file
        // (within the periodic interval, typically while the app is idle)
        // without stalling the writer at the worst possible moment. The flag
        // lives in memory: a worker restart in between simply drops it and the
        // file waits for the next qualifying sweep.
        let vacuumed = if self.vacuum_pending.swap(false, Ordering::Relaxed) {
            self.store.vacuum().await?;
            true
        } else {
            false
        };
        if total_deleted >= VACUUM_DELETION_THRESHOLD {
            self.vacuum_pending.store(true, Ordering::Relaxed);
        }
        let report = MaintenanceReport {
            deleted_by_age,
            deleted_by_count,
            deleted_by_size,
            purged_deleted,
            vacuumed,
        };
        info!(?report, "maintenance_completed");
        Ok(report)
    }

    /// Hard-delete the rows the user already deleted. Needs no settings.
    async fn purge_tombstones(&self) -> Result<usize> {
        let purged = self.store.purge_deleted().await?;
        if purged > 0 {
            self.record_drop("tombstone_purge", purged, &format!("purged={purged}"))
                .await;
        }
        Ok(purged)
    }

    /// Best-effort audit event for a retention sweep that actually dropped
    /// rows. We deliberately log-and-swallow the error so a transient
    /// failure to write the audit row never aborts the maintenance run that
    /// already succeeded — the retention delete itself is the load-bearing
    /// side effect; the audit row is observability for support / privacy
    /// reviews. Without these events the only trace of an unexpectedly
    /// large retention sweep was a single `info!(?report)` line that
    /// disappears with log rotation.
    async fn record_retention_drop(&self, kind: &str, deleted: usize, settings: &AppSettings) {
        let detail = match kind {
            "retention_count" => format!(
                "deleted={deleted} cap={count}",
                count = settings.history_retention_count
            ),
            "retention_age" => format!(
                "deleted={deleted} days={days}",
                days = settings
                    .history_retention_days
                    .map_or_else(|| "none".to_owned(), |d| d.to_string())
            ),
            "retention_size" => format!(
                "deleted={deleted} cap_bytes={cap}",
                cap = settings
                    .max_total_bytes
                    .map_or_else(|| "none".to_owned(), |b| b.to_string())
            ),
            "thumbnail_budget" => format!(
                "evicted={deleted} cap_bytes={cap}",
                cap = settings
                    .max_thumbnail_total_bytes
                    .map_or_else(|| "none".to_owned(), |b| b.to_string())
            ),
            _ => format!("deleted={deleted}"),
        };
        self.record_drop(kind, deleted, &detail).await;
    }

    async fn record_drop(&self, kind: &str, deleted: usize, detail: &str) {
        if let Err(err) = self.store.record(kind, None, Some(detail)).await {
            warn!(error = %err, kind, deleted, "audit_record_failed");
        }
    }

    pub async fn enforce_retention_age(&self, settings: &AppSettings) -> Result<usize> {
        let Some(days) = settings.history_retention_days else {
            return Ok(0);
        };
        // `validate` already holds `history_retention_days` to this range, so
        // for a persisted or IPC-supplied row this only restates the bound.
        // It is not redundant for a hand-built `AppSettings`: `0` used to
        // compute a cutoff of *now* and sweep the whole history, and a wild
        // day count panicked on the subtraction. The window is the same unit
        // `nagori clear --older-than-days` works in, so it goes through the
        // same type.
        let window = RetentionDays::new(days)?;
        self.store
            .clear_older_than(window.cutoff(OffsetDateTime::now_utc()))
            .await
    }
}

impl NagoriRuntime {
    /// Run one sweep under the settings the user saved.
    ///
    /// For a host whose workers start before the settings load. Retention
    /// deletes for good, so with unreadable settings it is skipped and the
    /// error returned; the caller retries. Tombstones are purged either way,
    /// because deleting those was the user's decision and not a setting's.
    pub async fn run_maintenance(
        &self,
        maintenance: &MaintenanceService,
    ) -> Result<MaintenanceReport> {
        match self.persisted_settings().await {
            Ok(settings) => maintenance.run(&settings).await,
            Err(err) => {
                let purged = maintenance.purge_tombstones().await?;
                if purged >= VACUUM_DELETION_THRESHOLD {
                    maintenance.vacuum_pending.store(true, Ordering::Relaxed);
                }
                Err(err)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use nagori_core::{
        ContentKind, EntryFactory, EntryId, EntryRepository, RankReason, SearchFilters, SearchMode,
        SearchResult, Sensitivity, SettingsRepository,
    };
    use time::OffsetDateTime;

    use super::*;
    use crate::search_cache::{CacheKey, RecentSearchCache};

    async fn store_with_entries(count: usize) -> SqliteStore {
        let store = SqliteStore::open_memory().expect("memory store");
        for i in 0..count {
            let entry = EntryFactory::from_text(format!("entry {i}"));
            store.insert(entry).await.expect("insert");
        }
        store
    }

    #[tokio::test]
    async fn run_skips_vacuum_below_threshold() {
        // Even when retention deletes a couple of rows, VACUUM is too
        // expensive to run constantly. The threshold guards against the
        // capture loop turning every age-out into a full DB rewrite.
        let store = store_with_entries(2).await;
        let service = MaintenanceService::new(store);
        let settings = AppSettings {
            history_retention_count: 1,
            ..AppSettings::default()
        };

        let report = service.run(&settings).await.expect("maintenance run");

        assert_eq!(report.deleted_by_count, 1);
        assert!(
            !report.vacuumed,
            "vacuum must be skipped for small deletions"
        );
    }

    #[tokio::test]
    async fn run_defers_vacuum_to_the_sweep_after_a_large_deletion() {
        // A large sweep still earns a VACUUM, but pays for it on the next run:
        // rewriting the whole file holds the single writer, and the sweep that
        // earned it may well be the one an interactive *Clear history* just
        // kicked — stalling captures right after the user acted.
        let store = store_with_entries(VACUUM_DELETION_THRESHOLD + 5).await;
        let service = MaintenanceService::new(store);
        let settings = AppSettings {
            history_retention_count: 1,
            ..AppSettings::default()
        };

        let report = service.run(&settings).await.expect("maintenance run");
        assert!(report.deleted_by_count >= VACUUM_DELETION_THRESHOLD);
        assert!(
            !report.vacuumed,
            "the sweep that deleted the rows must not also rewrite the file",
        );

        let next = service
            .run(&settings)
            .await
            .expect("second maintenance run");
        assert_eq!(next.deleted_by_count, 0, "nothing left to evict");
        assert!(next.vacuumed, "the armed vacuum must run on the next sweep");

        let third = service.run(&settings).await.expect("third maintenance run");
        assert!(!third.vacuumed, "the flag is consumed, not sticky");
    }

    #[tokio::test]
    async fn run_purges_tombstoned_rows() {
        // A per-entry delete only tombstones; the maintenance sweep is what
        // physically reclaims it. A *pinned* deleted row is reclaimed here too
        // — the only path that does so, since every retention sweep is
        // `pinned = 0` / `deleted_at IS NULL` limited.
        let store = SqliteStore::open_memory().expect("memory store");
        let pinned = EntryFactory::from_text("pinned secret to delete");
        let pinned_id = pinned.id;
        store.insert(pinned).await.expect("insert");
        store.set_pinned(pinned_id, true).await.expect("pin");
        store.mark_deleted(pinned_id).await.expect("soft delete");
        store
            .insert(EntryFactory::from_text("still here"))
            .await
            .expect("insert");

        let service = MaintenanceService::new(store.clone());
        let report = service
            .run(&AppSettings::default())
            .await
            .expect("maintenance run");

        assert_eq!(
            report.purged_deleted, 1,
            "the tombstoned pinned row must be reclaimed",
        );
        assert_eq!(report.deleted_by_count, 0);
        assert_eq!(report.deleted_by_age, 0);
        let surviving = store.list_recent(10).await.expect("list");
        assert_eq!(surviving.len(), 1, "only the live row remains");
        assert!(
            !surviving.iter().any(|entry| entry.id == pinned_id),
            "the deleted pinned row must not resurface",
        );
    }

    fn populated_cache() -> Arc<Mutex<RecentSearchCache>> {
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
        cache
    }

    #[tokio::test]
    async fn run_invalidates_search_cache_when_rows_deleted() {
        // Retention sweeps that actually drop rows must flush the
        // empty-query / short-prefix cache; otherwise the palette would keep
        // listing entries that no longer exist on disk.
        let store = store_with_entries(2).await;
        let cache = populated_cache();
        let service = MaintenanceService::new(store).with_search_cache(cache.clone());
        let settings = AppSettings {
            history_retention_count: 1,
            ..AppSettings::default()
        };

        let report = service.run(&settings).await.expect("maintenance run");

        assert!(report.deleted_by_count > 0);
        assert!(
            cache.lock().unwrap().is_empty(),
            "deleting rows must invalidate the attached search cache",
        );
    }

    #[tokio::test]
    async fn run_invalidates_cache_unconditionally() {
        // The cache is suspended before the sweep knows whether it will
        // delete anything, so it comes out empty even when nothing matched.
        let store = store_with_entries(2).await;
        let cache = populated_cache();
        let service = MaintenanceService::new(store).with_search_cache(cache.clone());
        let settings = AppSettings {
            history_retention_count: 10,
            history_retention_days: None,
            ..AppSettings::default()
        };

        let report = service.run(&settings).await.expect("maintenance run");

        assert_eq!(report.deleted_by_age, 0);
        assert_eq!(report.deleted_by_count, 0);
        assert!(
            cache.lock().unwrap().is_empty(),
            "maintenance must invalidate the cache to close the search/delete race",
        );
    }

    async fn count_audit_events(store: &SqliteStore, kind: &str) -> i64 {
        store.audit_event_count(kind).await.expect("audit count")
    }

    #[tokio::test]
    async fn run_records_retention_count_drop_in_audit_log() {
        // Maintenance is the only writer of `retention_*` audit events, and
        // they're the load-bearing breadcrumbs for "where did my history
        // go?" support questions. Without the test, a refactor that
        // inadvertently moved the audit call out of the if-block would
        // ship green even though the audit table never gets a row.
        let store = store_with_entries(3).await;
        let service = MaintenanceService::new(store.clone());
        let settings = AppSettings {
            history_retention_count: 1,
            ..AppSettings::default()
        };

        let report = service.run(&settings).await.expect("maintenance run");
        assert!(report.deleted_by_count > 0);

        assert_eq!(count_audit_events(&store, "retention_count").await, 1);
        assert_eq!(count_audit_events(&store, "retention_age").await, 0);
        assert_eq!(count_audit_events(&store, "retention_size").await, 0);
    }

    #[tokio::test]
    async fn run_skips_audit_when_no_rows_were_dropped() {
        // The audit row is supposed to be a notable signal — if it fired
        // every tick of the maintenance loop, the table would flood and
        // drown the genuine truncation events. Pin the contract that
        // "no deletions ⇒ no audit row" so a future contributor adding an
        // unconditional record() inside run_inner() gets a test failure.
        let store = store_with_entries(1).await;
        let service = MaintenanceService::new(store.clone());
        let settings = AppSettings {
            history_retention_count: 100,
            history_retention_days: None,
            ..AppSettings::default()
        };

        let report = service.run(&settings).await.expect("maintenance run");
        assert_eq!(report.deleted_by_count, 0);
        assert_eq!(report.deleted_by_age, 0);

        assert_eq!(count_audit_events(&store, "retention_count").await, 0);
        assert_eq!(count_audit_events(&store, "retention_age").await, 0);
        assert_eq!(count_audit_events(&store, "retention_size").await, 0);
    }

    #[tokio::test]
    async fn run_enforces_total_bytes_after_count_and_preserves_pins() {
        let store = SqliteStore::open_memory().expect("memory store");
        let pinned = EntryFactory::from_text("pinned payload ".repeat(64));
        let pinned_id = store.insert(pinned).await.expect("insert pinned");
        store.set_pinned(pinned_id, true).await.expect("pin");
        let unpinned_id = store
            .insert(EntryFactory::from_text("unpinned payload ".repeat(64)))
            .await
            .expect("insert unpinned");
        let service = MaintenanceService::new(store.clone());
        let settings = AppSettings {
            history_retention_count: 10,
            history_retention_days: None,
            max_total_bytes: Some(1),
            ..AppSettings::default()
        };

        let report = service.run(&settings).await.expect("maintenance run");

        assert_eq!(report.deleted_by_count, 0);
        assert_eq!(report.deleted_by_age, 0);
        assert_eq!(report.deleted_by_size, 1);
        assert!(store.get(pinned_id).await.unwrap().is_some());
        assert!(store.get(unpinned_id).await.unwrap().is_none());
    }

    /// A store on disk holding one entry older than the default 90 days.
    async fn store_with_old_entry(db_path: &std::path::Path) -> (SqliteStore, EntryId) {
        let store = SqliteStore::open(db_path).expect("store");
        let mut entry = EntryFactory::from_text("two hundred days old");
        entry.metadata.created_at = OffsetDateTime::now_utc() - Duration::days(200);
        let id = store.insert(entry).await.expect("insert");
        (store, id)
    }

    #[tokio::test]
    async fn sweep_before_the_settings_load_keeps_what_the_saved_settings_keep() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let (store, id) = store_with_old_entry(&tmp.path().join("nagori.sqlite")).await;
        store
            .save_settings(AppSettings {
                history_retention_days: None,
                ..AppSettings::default()
            })
            .await
            .expect("save settings");
        // A fresh runtime: nothing has loaded the settings yet.
        let runtime = NagoriRuntime::builder(store.clone()).build_for_test();

        runtime
            .run_maintenance(&MaintenanceService::new(store.clone()))
            .await
            .expect("sweep");

        assert!(store.get(id).await.expect("get").is_some());
    }

    #[tokio::test]
    async fn sweep_with_unreadable_settings_only_purges_deleted_entries() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let db_path = tmp.path().join("nagori.sqlite");
        let (store, kept) = store_with_old_entry(&db_path).await;
        let deleted = store
            .insert(EntryFactory::from_text("deleted by the user"))
            .await
            .expect("insert");
        store.mark_deleted(deleted).await.expect("soft delete");
        crate::test_support::damage_settings(&store, &db_path).await;
        let runtime = NagoriRuntime::builder(store.clone()).build_for_test();

        runtime
            .run_maintenance(&MaintenanceService::new(store.clone()))
            .await
            .expect_err("the caller must learn that retention did not run");

        assert!(store.get(kept).await.expect("get").is_some());
        assert_eq!(
            store.purge_deleted().await.expect("purge"),
            0,
            "the tombstone was already reclaimed",
        );
    }
}
