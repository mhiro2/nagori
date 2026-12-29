//! Fixtures shared by the unit tests of several modules.

use std::path::Path;

use nagori_core::{AppSettings, SettingsRepository};
use nagori_storage::SqliteStore;

/// Leave `store` with a settings row that fails to load.
pub(crate) async fn damage_settings(store: &SqliteStore, db_path: &Path) {
    store
        .save_settings(AppSettings::default())
        .await
        .expect("save settings");
    let changed = rusqlite::Connection::open(db_path)
        .expect("open db")
        .execute("UPDATE settings SET value = '{}'", [])
        .expect("damage settings");
    assert_eq!(changed, 1);
    store
        .get_settings()
        .await
        .expect_err("the damaged row must not load");
}
