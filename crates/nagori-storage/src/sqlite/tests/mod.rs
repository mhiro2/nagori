//! Unit tests for [`SqliteStore`], grouped by category. They live as
//! `#[cfg(test)]` submodules (not `tests/` integration tests) because they
//! exercise crate-private APIs such as the connection pool and migrations.

mod audit;
mod entries;
mod maintenance;
mod permissions;
mod plain_text_merge;
mod pool_wait;
mod representations;
mod schema;
mod search;
mod search_properties;
mod settings;
mod text_recognition;
mod thumbnails;

use nagori_core::{EntryFactory, EntryId, EntryRepository};
use nagori_search::normalize_text;
use rusqlite::params;
use time::OffsetDateTime;

use super::*;

async fn insert_text(store: &SqliteStore, text: &str) -> EntryId {
    let mut entry = EntryFactory::from_text(text);
    entry.search.normalized_text = normalize_text(entry.plain_text().unwrap());
    store.insert(entry).await.unwrap()
}

/// Backdate the `created_at` timestamp on a row so that retention
/// windows (`clear_older_than`) and `enforce_retention_count` ordering
/// can be tested deterministically without sleeping.
fn backdate_entry(store: &SqliteStore, id: EntryId, when: OffsetDateTime) {
    let formatted = super::convert::format_time(when).expect("format timestamp");
    let conn = store.conn().expect("lock conn");
    conn.execute(
        "UPDATE entries SET created_at = ?1 WHERE id = ?2",
        params![formatted, id.to_string()],
    )
    .expect("backdate row");
}
