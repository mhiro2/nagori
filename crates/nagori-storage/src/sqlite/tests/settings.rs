use nagori_core::{AppError, AppSettings, SettingsRepository};
use rusqlite::params;

use super::super::*;

/// Overwrite the `app` settings row with a raw value, simulating a hand-edited
/// or downgraded database. Bumps the revision so both read paths see it.
fn write_raw_settings_row(store: &SqliteStore, value: &str) {
    let conn = store.conn().expect("lock conn");
    conn.execute(
        "INSERT INTO settings (key, value, updated_at, revision)
         VALUES ('app', ?1, '2026-01-01T00:00:00Z', 1)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, revision = settings.revision + 1",
        params![value],
    )
    .expect("write raw settings row");
}

#[tokio::test]
async fn settings_revision_bumps_and_cas_rejects_stale_writes() {
    let store = SqliteStore::open_memory().unwrap();
    // Fresh store: no settings row yet, so the revision baseline is 0 and
    // the body is the default — read as one consistent pair.
    let (settings, revision) = store.get_settings_with_revision().await.unwrap();
    assert_eq!(revision, 0);
    assert_eq!(settings, AppSettings::default());

    // A compare-and-swap save against the current (0) revision lands and
    // advances the token to 1.
    let rev = store
        .save_settings_checked(AppSettings::default(), 0)
        .await
        .unwrap();
    assert_eq!(rev, 1);
    assert_eq!(store.get_settings_with_revision().await.unwrap().1, 1);

    // A second save still using the stale base (0) is a conflict — this is
    // the lost-update a full-blob client would otherwise cause — and the
    // stored revision is left untouched.
    let err = store
        .save_settings_checked(AppSettings::default(), 0)
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::Conflict(_)));
    assert_eq!(store.get_settings_with_revision().await.unwrap().1, 1);

    // Re-reading the current revision and retrying succeeds.
    let rev = store
        .save_settings_checked(AppSettings::default(), 1)
        .await
        .unwrap();
    assert_eq!(rev, 2);

    // A plain (force) save — the path the tray toggle / IPC client take —
    // also advances the revision, so a stale full-blob base is caught.
    store.save_settings(AppSettings::default()).await.unwrap();
    assert_eq!(store.get_settings_with_revision().await.unwrap().1, 3);
}

#[tokio::test]
async fn get_settings_surfaces_unparseable_row() {
    // A row that is not valid JSON (truncated write, foreign tool) must fail
    // loudly rather than silently falling back to defaults — defaulting would
    // drop the user's privacy denylist (fail-open).
    let store = SqliteStore::open_memory().unwrap();
    write_raw_settings_row(&store, "{ this is not valid json");

    let err = store.get_settings().await.unwrap_err();
    assert!(
        matches!(err, AppError::InvalidInput(_)),
        "unparseable settings must surface as a bad-input error, got {err:?}"
    );
    // The revision-paired read mirrors the same behaviour.
    assert!(store.get_settings_with_revision().await.is_err());
}

#[tokio::test]
async fn get_settings_refuses_a_row_missing_a_privacy_field() {
    // The field would deserialize to its default and the daemon would run a
    // policy the user never chose — with no denylist, no user patterns, or a
    // wider capture set than they configured. Both readers must refuse the
    // row so capture stays off until it is repaired.
    for key in nagori_core::REQUIRED_PRIVACY_KEYS {
        let store = SqliteStore::open_memory().unwrap();
        let mut value = serde_json::to_value(AppSettings::default()).unwrap();
        value.as_object_mut().unwrap().remove(*key);
        write_raw_settings_row(&store, &serde_json::to_string(&value).unwrap());

        let err = store.get_settings().await.unwrap_err();
        assert!(
            matches!(err, AppError::InvalidInput(_)),
            "a row missing `{key}` must surface as InvalidInput, got {err:?}"
        );
        assert!(store.get_settings_with_revision().await.is_err());
    }
}

#[tokio::test]
async fn get_settings_refuses_a_row_carrying_an_unreadable_denylist_rule() {
    // Dropping just the unreadable rule and loading the rest silently narrows
    // the denylist: the user goes on copying from an app they had blocked.
    let store = SqliteStore::open_memory().unwrap();
    let mut value = serde_json::to_value(AppSettings::default()).unwrap();
    value["app_denylist"] = serde_json::json!([
        { "type": "future_variant", "value": "x" },
        { "type": "pattern", "value": "keep-me" }
    ]);
    write_raw_settings_row(&store, &serde_json::to_string(&value).unwrap());

    assert!(store.get_settings().await.is_err());
    assert!(store.get_settings_with_revision().await.is_err());
}

#[tokio::test]
async fn get_settings_rejects_a_row_that_parses_but_fails_validation() {
    // A hand-edited or downgraded row can deserialize cleanly yet carry an
    // out-of-range value (`palette_row_count = 0`). `get_settings` runs the
    // same `validate()` gate as `save_settings`, so the corrupt row surfaces
    // as an error instead of wedging the palette with a zero row count.
    let store = SqliteStore::open_memory().unwrap();

    let bad = AppSettings {
        palette_row_count: 0,
        ..AppSettings::default()
    };
    assert!(bad.validate().is_err(), "fixture must be invalid");
    let blob = serde_json::to_string(&bad).unwrap();
    write_raw_settings_row(&store, &blob);

    let err = store.get_settings().await.unwrap_err();
    assert!(
        matches!(err, AppError::InvalidInput(_)),
        "out-of-range settings must surface as InvalidInput, got {err:?}"
    );
    assert!(store.get_settings_with_revision().await.is_err());
}

#[tokio::test]
async fn a_legacy_value_does_not_block_unrelated_saves() {
    // A row stored before the modifier rule existed carries a bare global
    // hotkey. It still loads, and pausing capture (a save that keeps the
    // hotkey) must still go through; entering a new bare hotkey must not.
    let store = SqliteStore::open_memory().unwrap();
    let legacy = AppSettings {
        global_hotkey: "A".to_owned(),
        ..AppSettings::default()
    };
    write_raw_settings_row(&store, &serde_json::to_string(&legacy).unwrap());
    let loaded = store.get_settings().await.expect("legacy row still loads");
    assert_eq!(loaded.global_hotkey, "A");

    let paused = AppSettings {
        capture_enabled: false,
        ..loaded.clone()
    };
    store
        .save_settings(paused)
        .await
        .expect("an unrelated change keeps the legacy hotkey");

    let changed = AppSettings {
        global_hotkey: "B".to_owned(),
        ..loaded
    };
    let err = store
        .save_settings(changed)
        .await
        .expect_err("a newly entered bare hotkey is refused");
    assert!(matches!(err, AppError::InvalidInput(_)), "{err:?}");
}

#[tokio::test]
async fn a_tiny_total_budget_is_refused_on_save() {
    let store = SqliteStore::open_memory().unwrap();
    let settings = AppSettings {
        max_total_bytes: Some(5),
        ..AppSettings::default()
    };
    let err = store
        .save_settings(settings)
        .await
        .expect_err("a 5-byte budget would evict the whole history");
    assert!(matches!(err, AppError::InvalidInput(_)), "{err:?}");
}
