use rusqlite::params;

use super::super::schema::{self, Migration, SCHEMA_VERSION};
use super::super::*;

#[test]
fn failed_migration_rolls_back_its_ddl_data_and_version_stamp() {
    // Run the real migration driver over the shipped list plus two
    // appended steps: one that succeeds and one that creates a table,
    // writes a row and then hits invalid SQL. The successful step must
    // stay committed at its own version, while the failing step must
    // leave neither its DDL, its row, nor its `user_version` stamp.
    let mut conn = Connection::open_in_memory().unwrap();
    let good_version = SCHEMA_VERSION + 1;
    let bad_version = SCHEMA_VERSION + 2;
    let mut migrations = schema::MIGRATIONS.to_vec();
    migrations.push((
        good_version,
        Migration::Sql("CREATE TABLE applied_step (id INTEGER);"),
    ));
    migrations.push((
        bad_version,
        Migration::Sql(
            "CREATE TABLE half_applied (id INTEGER);
             INSERT INTO half_applied (id) VALUES (1);
             INSERT INTO applied_step (id) VALUES (1);
             NOT VALID SQL;",
        ),
    ));

    let err = schema::apply_migrations(&mut conn, &migrations)
        .expect_err("the invalid migration must surface as an error");
    assert!(
        matches!(err, AppError::Storage { .. }),
        "migration failure must map to a storage error, got: {err}",
    );

    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(
        version, good_version,
        "user_version must stop at the last migration that committed",
    );
    let table_exists = |name: &str| -> bool {
        conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
            params![name],
            |row| row.get(0),
        )
        .unwrap()
    };
    assert!(
        table_exists("applied_step"),
        "the earlier migration must stay committed"
    );
    assert!(
        !table_exists("half_applied"),
        "DDL from the failed migration must be rolled back",
    );
    let leaked_rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM applied_step", [], |row| row.get(0))
        .unwrap();
    assert_eq!(
        leaked_rows, 0,
        "data written by the failed migration must be rolled back",
    );

    // Re-running with the bad step fixed resumes from the committed
    // version instead of re-applying the earlier step.
    migrations.pop();
    migrations.push((
        bad_version,
        Migration::Sql("CREATE TABLE half_applied (id INTEGER);"),
    ));
    schema::apply_migrations(&mut conn, &migrations).expect("fixed migration applies");
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, bad_version);
}

#[test]
fn run_migrations_rejects_legacy_prerelease_user_version() {
    // Any pre-release dev DB whose `user_version` predates the
    // consolidated schema (the legacy 1..=5 line, plus any
    // intermediate value below the first migration) must fail loud
    // at startup rather than silently running the new code path
    // against an old schema shape.
    for legacy in [1, 2, 3, 4, 5, 50, 99] {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(&format!("PRAGMA user_version = {legacy};"))
            .unwrap();
        let err = run_migrations(&mut conn).expect_err(&format!(
            "run_migrations should reject legacy user_version = {legacy}"
        ));
        assert!(
            err.to_string().contains("predates the consolidated"),
            "error should identify the pre-consolidation version, got: {err}"
        );
    }
}

#[test]
fn concurrent_migrations_do_not_double_apply() {
    // Two processes upgrading the same DB right after an install (daemon +
    // desktop + CLI launching at once) must not both re-run the same
    // migration. `run_migrations` takes the write lock with BEGIN
    // IMMEDIATE and re-reads `user_version` under it, so the loser skips
    // the already-applied migration instead of failing on a re-run
    // `ALTER TABLE` (duplicate column) / `CREATE` against the migrated
    // shape.
    let temp = tempfile::tempdir().unwrap();
    let db_path = temp.path().join("nagori.db");
    // Materialise the (empty, user_version = 0) DB file so both threads
    // connect to the *same* database instead of racing to create it.
    drop(Connection::open(&db_path).unwrap());

    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    let handles: Vec<_> = (0..2)
        .map(|_| {
            let path = db_path.clone();
            let barrier = std::sync::Arc::clone(&barrier);
            std::thread::spawn(move || {
                let mut conn = Connection::open(&path).unwrap();
                // The IMMEDIATE lock is the serialisation point; without a
                // busy_timeout the loser would get SQLITE_BUSY instead of
                // waiting, exactly as `configure_connection` sets in prod.
                // The budget is far above prod's 5s: the winner re-takes the
                // lock for every migration back to back, so the loser waits
                // out the whole chain, and a slow CI disk (Windows runners)
                // can push that past 5s. The test checks the skip-on-reread
                // logic, not lock latency.
                conn.execute_batch("PRAGMA busy_timeout = 30000;").unwrap();
                barrier.wait();
                run_migrations(&mut conn)
            })
        })
        .collect();

    for handle in handles {
        handle
            .join()
            .unwrap()
            .expect("concurrent migration must not error");
    }

    let conn = Connection::open(&db_path).unwrap();
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(
        version, SCHEMA_VERSION,
        "DB must land at the latest schema version after a concurrent upgrade",
    );
}

#[test]
fn every_pooled_connection_enables_secure_delete() {
    // Deleted clipboard rows must have their freed pages zeroed, not just
    // unlinked, so a hard-delete leaves nothing recoverable from the
    // freelist. `secure_delete` is a per-connection setting, so open a
    // file-backed store (whose pool holds several physical connections)
    // and hold every slot at once: acquiring them one at a time would just
    // hand back the same idle connection.
    let temp = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(temp.path().join("nagori.db")).unwrap();
    let held: Vec<_> = (0..POOL_CAPACITY).map(|_| store.conn().unwrap()).collect();
    for (slot, conn) in held.iter().enumerate() {
        let secure_delete: i64 = conn
            .query_row("PRAGMA secure_delete", [], |row| row.get(0))
            .unwrap();
        assert_eq!(
            secure_delete, 1,
            "secure_delete must be ON for pooled connection #{slot}",
        );
    }
}

/// The `(gram, entry_id)` index duplicated a strict prefix of the ngrams
/// PRIMARY KEY's automatic index, taxing every insert/delete on the
/// schema's largest table for nothing. A fresh install must not create
/// it, and a database that already has it (created by the pre-103
/// consolidated schema) must lose it when the drop migration applies.
#[test]
fn redundant_ngram_gram_index_is_absent_and_dropped_on_upgrade() {
    let index_exists = |conn: &Connection| -> bool {
        conn.query_row(
            "SELECT EXISTS(
                SELECT 1 FROM sqlite_master
                WHERE type = 'index' AND name = 'idx_ngrams_gram_entry'
            )",
            [],
            |row| row.get(0),
        )
        .unwrap()
    };

    // Fresh install: the consolidated schema no longer creates the index.
    let mut conn = Connection::open_in_memory().unwrap();
    run_migrations(&mut conn).unwrap();
    assert!(
        !index_exists(&conn),
        "a fresh database must not create idx_ngrams_gram_entry"
    );

    // Upgrade: simulate a database that the pre-103 schema left at
    // version 102 with the redundant index in place, then re-run
    // migrations and verify the drop applied.
    conn.execute_batch(
        "CREATE INDEX idx_ngrams_gram_entry ON ngrams(gram, entry_id);
         PRAGMA user_version = 102;",
    )
    .unwrap();
    assert!(index_exists(&conn));
    run_migrations(&mut conn).unwrap();
    assert!(
        !index_exists(&conn),
        "migration 103 must drop idx_ngrams_gram_entry from upgraded databases"
    );
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, SCHEMA_VERSION);
}

/// The FTS update trigger must be scoped to the content columns with `OF`
/// so a metadata-only stamp (`rebuild_stale_ngrams` writing
/// `ngram_index_version`) does not rebuild the FTS row. A fresh install must
/// create the scoped trigger, and a database left with the old bare
/// `AFTER UPDATE` trigger (pre-104) must be recreated on upgrade.
#[test]
fn fts_update_trigger_is_scoped_and_recreated_on_upgrade() {
    let trigger_sql = |conn: &Connection| -> String {
        conn.query_row(
            "SELECT sql FROM sqlite_master
             WHERE type = 'trigger' AND name = 'search_documents_au_fts'",
            [],
            |row| row.get(0),
        )
        .unwrap()
    };

    // Fresh install: the consolidated schema creates the scoped trigger.
    let mut conn = Connection::open_in_memory().unwrap();
    run_migrations(&mut conn).unwrap();
    assert!(
        trigger_sql(&conn).contains("UPDATE OF title, preview, normalized_text"),
        "a fresh database must scope search_documents_au_fts with OF"
    );

    // Upgrade: simulate a database the pre-104 schema left at version 103
    // with the unscoped trigger, then re-run migrations and verify the
    // scoped trigger replaced it.
    conn.execute_batch(
        "DROP TRIGGER search_documents_au_fts;
         CREATE TRIGGER search_documents_au_fts
         AFTER UPDATE ON search_documents
         BEGIN
             INSERT INTO search_fts(search_fts, rowid, title, preview, normalized_text)
             VALUES ('delete', OLD.doc_id, OLD.title, OLD.preview, OLD.normalized_text);
             INSERT INTO search_fts(rowid, title, preview, normalized_text)
             VALUES (NEW.doc_id, NEW.title, NEW.preview, NEW.normalized_text);
         END;
         PRAGMA user_version = 103;",
    )
    .unwrap();
    assert!(
        !trigger_sql(&conn).contains("UPDATE OF"),
        "test setup must install the unscoped trigger"
    );
    run_migrations(&mut conn).unwrap();
    assert!(
        trigger_sql(&conn).contains("UPDATE OF title, preview, normalized_text"),
        "migration 104 must recreate the scoped trigger on upgraded databases"
    );
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, SCHEMA_VERSION);
}

#[test]
fn fresh_db_has_consolidated_shape() {
    // Fresh installs apply the single consolidated migration. Probe
    // that the user-version stamp lands at SCHEMA_VERSION, the
    // dedupe key is the representation_set_hash column, and the
    // legacy payload columns are absent.
    let mut conn = Connection::open_in_memory().unwrap();
    run_migrations(&mut conn).unwrap();

    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, SCHEMA_VERSION);

    let rep_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM entry_representations", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(rep_count, 0);

    for column in [
        "representation_set_hash",
        "total_byte_count",
        "content_hash",
    ] {
        let present: bool = conn
            .query_row(
                "SELECT EXISTS(
                    SELECT 1 FROM pragma_table_info('entries')
                    WHERE name = ?1
                )",
                params![column],
                |row| row.get(0),
            )
            .unwrap();
        assert!(present, "entries.{column} should exist");
    }

    for column in [
        "payload_blob",
        "payload_mime",
        "payload_ref",
        "text_content",
    ] {
        let present: bool = conn
            .query_row(
                "SELECT EXISTS(
                    SELECT 1 FROM pragma_table_info('entries')
                    WHERE name = ?1
                )",
                params![column],
                |row| row.get(0),
            )
            .unwrap();
        assert!(!present, "entries.{column} should be absent");
    }

    for column in ["payload_ref", "payload_mime"] {
        let present: bool = conn
            .query_row(
                "SELECT EXISTS(
                    SELECT 1 FROM pragma_table_info('entry_representations')
                    WHERE name = ?1
                )",
                params![column],
                |row| row.get(0),
            )
            .unwrap();
        assert!(!present, "entry_representations.{column} should be absent");
    }
}

#[tokio::test]
async fn upgrade_indexes_existing_documents_for_trigram_search() {
    use nagori_core::{SearchCandidateBudget, SearchCandidateProvider, SearchFilters};

    let temp = tempfile::tempdir().unwrap();
    let db_path = temp.path().join("nagori.sqlite");
    let existing = {
        let store = SqliteStore::open(&db_path).unwrap();
        // Recreate the pre-upgrade shape: no trigram index or triggers.
        store
            .conn()
            .unwrap()
            .execute_batch(
                "DROP TRIGGER search_documents_ai_trigram;
                 DROP TRIGGER search_documents_ad_trigram;
                 DROP TRIGGER search_documents_au_trigram;
                 DROP TABLE search_trigram;
                 PRAGMA user_version = 108;",
            )
            .unwrap();
        super::insert_text(&store, "captured before the trigram index").await
    };

    let store = SqliteStore::open(&db_path).unwrap();
    let hits = store
        .substring_candidates(
            "before the trig",
            &SearchFilters::default(),
            SearchCandidateBudget::new(10, nagori_core::MAX_SEARCH_CANDIDATE_BYTES),
            true,
            &tokio_util::sync::CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(
        hits.iter().map(|hit| hit.entry_id).collect::<Vec<_>>(),
        vec![existing]
    );
    let indexed: i64 = store
        .conn()
        .unwrap()
        .query_row(
            "SELECT COUNT(*) FROM search_trigram
             WHERE search_trigram.normalized_text LIKE '%before the trig%'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        indexed, 1,
        "the upgrade must index documents that already exist"
    );
}

#[tokio::test]
async fn upgrade_rewrites_timestamps_to_fixed_width() {
    let temp = tempfile::tempdir().unwrap();
    let db_path = temp.path().join("nagori.sqlite");
    let (whole, half, finer) = {
        let store = SqliteStore::open(&db_path).unwrap();
        let whole = super::insert_text(&store, "whole second").await;
        let half = super::insert_text(&store, "half second").await;
        let finer = super::insert_text(&store, "a little later").await;
        // Recreate rows written by earlier builds, whose RFC 3339 rendering
        // trimmed trailing fractional zeros. In text order `…:01Z` sorts after
        // both of the later instants.
        let conn = store.conn().unwrap();
        for (id, created_at, last_used_at) in [
            (whole, "2026-01-01T00:00:01Z", None),
            (
                half,
                "2026-01-01T00:00:01.5Z",
                Some("2026-01-02T00:00:00.123Z"),
            ),
            (finer, "2026-01-01T00:00:01.500001Z", None),
        ] {
            conn.execute(
                "UPDATE entries SET created_at = ?1, last_used_at = ?2 WHERE id = ?3",
                rusqlite::params![created_at, last_used_at, id.to_string()],
            )
            .unwrap();
        }
        conn.execute_batch(
            "INSERT INTO audit_events (id, event_kind, entry_id, message, created_at)
             VALUES ('old-event', 'retention_count', NULL, NULL, '2026-01-01T00:00:00Z'),
                    ('odd-event', 'retention_count', NULL, NULL, 'not a timestamp');
             PRAGMA user_version = 109;",
        )
        .unwrap();
        (whole, half, finer)
    };

    let store = SqliteStore::open(&db_path).unwrap();
    let conn = store.conn().unwrap();
    let column = |sql: &str, id: &str| -> Option<String> {
        conn.query_row(sql, [id], |row| row.get(0)).unwrap()
    };
    let created = "SELECT created_at FROM entries WHERE id = ?1";
    let last_used = "SELECT last_used_at FROM entries WHERE id = ?1";
    let audit = "SELECT created_at FROM audit_events WHERE id = ?1";
    assert_eq!(
        column(created, &whole.to_string()).as_deref(),
        Some("2026-01-01T00:00:01.000000000Z")
    );
    assert_eq!(
        column(created, &half.to_string()).as_deref(),
        Some("2026-01-01T00:00:01.500000000Z")
    );
    assert_eq!(
        column(created, &finer.to_string()).as_deref(),
        Some("2026-01-01T00:00:01.500001000Z")
    );
    assert_eq!(
        column(last_used, &half.to_string()).as_deref(),
        Some("2026-01-02T00:00:00.123000000Z")
    );
    assert_eq!(
        column(last_used, &whole.to_string()),
        None,
        "NULL stays NULL"
    );
    assert_eq!(
        column(audit, "old-event").as_deref(),
        Some("2026-01-01T00:00:00.000000000Z")
    );
    assert_eq!(
        column(audit, "odd-event").as_deref(),
        Some("not a timestamp"),
        "values not shaped like a UTC timestamp are left alone"
    );

    let mut stmt = conn
        .prepare("SELECT id FROM entries ORDER BY created_at DESC")
        .unwrap();
    let newest_first: Vec<String> = stmt
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(
        newest_first,
        [finer, half, whole].map(|id| id.to_string()),
        "text order is instant order once widths match"
    );
    drop(stmt);
    drop(conn);
    assert!(
        nagori_core::EntryRepository::get(&store, whole)
            .await
            .unwrap()
            .is_some(),
        "rewritten rows still parse"
    );
}

#[tokio::test]
async fn upgrade_raises_only_the_old_default_palette_row_count() {
    use nagori_core::{AppSettings, SettingsRepository};

    for (stored, expected) in [(8, 12), (10, 10), (3, 3)] {
        let temp = tempfile::tempdir().unwrap();
        let db_path = temp.path().join("nagori.sqlite");
        {
            let store = SqliteStore::open(&db_path).unwrap();
            store
                .save_settings(AppSettings {
                    palette_row_count: stored,
                    ..AppSettings::default()
                })
                .await
                .unwrap();
            store
                .conn()
                .unwrap()
                .execute_batch("PRAGMA user_version = 110;")
                .unwrap();
        }

        let store = SqliteStore::open(&db_path).unwrap();
        let (settings, revision) = store.get_settings_with_revision().await.unwrap();
        assert_eq!(settings.palette_row_count, expected, "stored {stored}");
        assert_eq!(
            revision,
            // Every settings row moves twice more: for the secret handling and
            // for the AI provider.
            if stored == 8 { 4 } else { 3 },
            "only a rewritten row count moves the revision"
        );
    }
}

#[tokio::test]
async fn upgrade_keeps_a_history_that_stored_no_secrets_storing_none() {
    use nagori_core::{AppSettings, SecretHandling, SettingsRepository};

    // (the retired switch as stored, the choice under it, what must apply now)
    let cases = [
        (Some("true"), "store_full", SecretHandling::Block),
        (Some("true"), "store_redacted", SecretHandling::Block),
        (Some("true"), "block", SecretHandling::Block),
        (
            Some("false"),
            "store_redacted",
            SecretHandling::StoreRedacted,
        ),
        (Some("false"), "store_full", SecretHandling::StoreFull),
        (Some("false"), "block", SecretHandling::Block),
        // Damaged or missing: the strictest reading.
        (Some("\"no\""), "store_full", SecretHandling::Block),
        (Some("null"), "store_full", SecretHandling::Block),
        (None, "store_full", SecretHandling::Block),
    ];
    for (switch, handling, expected) in cases {
        let temp = tempfile::tempdir().unwrap();
        let db_path = temp.path().join("nagori.sqlite");
        {
            let store = SqliteStore::open(&db_path).unwrap();
            store
                .save_settings(AppSettings {
                    history_retention_count: 42,
                    ..AppSettings::default()
                })
                .await
                .unwrap();
            let conn = store.conn().unwrap();
            conn.execute(
                "UPDATE settings SET value = json_set(value, '$.secret_handling', ?1)",
                [handling],
            )
            .unwrap();
            if let Some(switch) = switch {
                conn.execute(
                    "UPDATE settings
                     SET value = json_set(value, '$.block_sensitive_captures', json(?1))",
                    [switch],
                )
                .unwrap();
            }
            conn.execute_batch("PRAGMA user_version = 112;").unwrap();
        }

        let store = SqliteStore::open(&db_path).unwrap();
        let (settings, revision) = store.get_settings_with_revision().await.unwrap();
        assert_eq!(settings.secret_handling, expected, "{switch:?} {handling}");
        assert_eq!(settings.history_retention_count, 42);
        assert!(revision > 1, "a client holding the old settings re-reads");
    }
}

#[tokio::test]
async fn upgrade_leaves_ai_running_only_where_it_already_ran() {
    use nagori_core::{AppSettings, SettingsRepository};

    for (provider, enabled, expected) in [
        (Some("apple_native"), true, true),
        (Some("apple_native"), false, false),
        (Some("disabled"), true, false),
        (Some("open_ai_compatible"), true, false),
        (None, true, false),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("nagori.sqlite");
        {
            let store = SqliteStore::open(&db_path).unwrap();
            let mut settings = AppSettings::default();
            settings.ai.enabled = enabled;
            settings.ai.semantic_index_enabled = true;
            settings.ai.image_text_index_enabled = true;
            store.save_settings(settings).await.unwrap();
            let conn = store.conn().unwrap();
            if let Some(provider) = provider {
                conn.execute(
                    "UPDATE settings SET value = json_set(value, '$.ai.provider', ?1)",
                    [provider],
                )
                .unwrap();
            }
            conn.execute_batch("PRAGMA user_version = 113;").unwrap();
        }

        let store = SqliteStore::open(&db_path).unwrap();
        let settings = store.get_settings().await.unwrap();
        assert_eq!(settings.ai.enabled, expected, "{provider:?} {enabled}");
        assert!(
            settings.ai.semantic_index_enabled && settings.ai.image_text_index_enabled,
            "the indexes never depended on the provider"
        );
    }
}

#[tokio::test]
async fn settings_without_a_secret_choice_stay_unreadable() {
    use nagori_core::{AppSettings, SettingsRepository};

    // Recording was stopped by them before the update and must stay so.
    let temp = tempfile::tempdir().unwrap();
    let db_path = temp.path().join("nagori.sqlite");
    {
        let store = SqliteStore::open(&db_path).unwrap();
        store.save_settings(AppSettings::default()).await.unwrap();
        store
            .conn()
            .unwrap()
            .execute_batch(
                "UPDATE settings
                 SET value = json_set(
                     json_remove(value, '$.secret_handling'),
                     '$.block_sensitive_captures', json('true'));
                 PRAGMA user_version = 112;",
            )
            .unwrap();
    }
    let store = SqliteStore::open(&db_path).unwrap();
    assert!(store.get_settings_with_revision().await.is_err());
}

#[tokio::test]
async fn only_the_retired_palette_layout_is_reset() {
    use nagori_core::{AppSettings, PaletteLayout, SettingsRepository};

    for (stored, expected) in [
        ("list_only", PaletteLayout::Split),
        ("compact", PaletteLayout::Compact),
        ("split", PaletteLayout::Split),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nagori.sqlite");
        let settings = AppSettings {
            palette_layout: expected,
            palette_row_count: 9,
            ..AppSettings::default()
        };
        {
            let store = SqliteStore::open(&path).unwrap();
            store.save_settings(settings.clone()).await.unwrap();
            let conn = store.conn().unwrap();
            conn.execute(
                "UPDATE settings SET value = json_set(value, '$.palette_layout', ?1)",
                [stored],
            )
            .unwrap();
            conn.execute_batch("PRAGMA user_version = 114;").unwrap();
        }
        let store = SqliteStore::open(&path).unwrap();
        assert_eq!(store.get_settings().await.unwrap(), settings, "{stored}");
    }
}
