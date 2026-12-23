use std::path::Path;

use nagori_core::{
    EntryFactory, EntryId, EntryLabel, EntryRepository, SearchQuery, Sensitivity,
    factory::plain_text_set_hash, normalize_text,
};
use rusqlite::params;

use super::super::*;

const OLDER: &str = "2026-01-01T00:00:00.000000000Z";
const NEWER: &str = "2026-02-01T00:00:00.000000000Z";

/// Undo the unification for `id`: back on the body hash, at `created_at`.
fn put_back_on_body_hash(store: &SqliteStore, id: EntryId, created_at: &str) {
    store
        .conn()
        .unwrap()
        .execute(
            "UPDATE entries SET representation_set_hash = content_hash,
                 created_at = ?1, updated_at = ?1 WHERE id = ?2",
            params![created_at, id.to_string()],
        )
        .unwrap();
}

/// An added entry on the old rule and a copied one with the same text.
async fn insert_pair(store: &SqliteStore, text: &str) -> (EntryId, EntryId) {
    let added = super::insert_text(store, text).await;
    put_back_on_body_hash(store, added, OLDER);
    let copied = super::insert_text(store, text).await;
    assert_ne!(added, copied);
    let conn = store.conn().unwrap();
    conn.execute(
        "UPDATE entries SET created_at = ?1, updated_at = ?1 WHERE id = ?2",
        params![NEWER, copied.to_string()],
    )
    .unwrap();
    drop(conn);
    (added, copied)
}

fn rewind(store: &SqliteStore) {
    store
        .conn()
        .unwrap()
        .execute_batch("PRAGMA user_version = 111;")
        .unwrap();
}

fn set(store: &SqliteStore, id: EntryId, assignment: &str) {
    store
        .conn()
        .unwrap()
        .execute(
            &format!("UPDATE entries SET {assignment} WHERE id = ?1"),
            params![id.to_string()],
        )
        .unwrap();
}

fn text_column(store: &SqliteStore, id: EntryId, column: &str) -> Option<String> {
    store
        .conn()
        .unwrap()
        .query_row(
            &format!("SELECT {column} FROM entries WHERE id = ?1"),
            params![id.to_string()],
            |row| row.get(0),
        )
        .unwrap()
}

fn count(store: &SqliteStore, table: &str) -> i64 {
    store
        .conn()
        .unwrap()
        .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .unwrap()
}

fn assert_consistent(store: &SqliteStore) {
    let conn = store.conn().unwrap();
    let orphans: i64 = conn
        .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(orphans, 0);
    for index in ["search_fts", "search_trigram"] {
        conn.execute(
            &format!("INSERT INTO {index}({index}, rank) VALUES ('integrity-check', 1)"),
            [],
        )
        .unwrap_or_else(|err| panic!("{index} disagrees with the documents: {err}"));
    }
}

fn label(name: &str, aliases: &[&str]) -> EntryLabel {
    let aliases: Vec<String> = aliases.iter().map(|alias| (*alias).to_owned()).collect();
    EntryLabel::new(name, &aliases).unwrap()
}

fn open(path: &Path) -> SqliteStore {
    SqliteStore::open(path).unwrap()
}

#[tokio::test]
async fn upgrade_rekeys_plain_text_and_leaves_other_kinds_alone() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("nagori.sqlite");
    let (plain, files, odd) = {
        let store = open(&path);
        let plain = super::insert_text(&store, "only added").await;
        let files = super::insert_text(&store, "/tmp/listed").await;
        let odd = super::insert_text(&store, "body and hash differ").await;
        for id in [plain, files, odd] {
            put_back_on_body_hash(&store, id, OLDER);
        }
        set(&store, files, "content_kind = 'file_list'");
        set(
            &store,
            odd,
            "content_hash = 'odd', representation_set_hash = 'odd'",
        );
        rewind(&store);
        (plain, files, odd)
    };

    let store = open(&path);
    let set_hash = |id| text_column(&store, id, "representation_set_hash").unwrap();
    assert_eq!(set_hash(plain), plain_text_set_hash("only added").value);
    assert_eq!(
        Some(set_hash(files)),
        text_column(&store, files, "content_hash")
    );
    assert_eq!(set_hash(odd), "odd");
    assert_eq!(super::insert_text(&store, "only added").await, plain);
    assert_eq!(count(&store, "entries"), 3);
}

/// Texts that each spell out what the hash of the one before is computed from,
/// so on the old rule every entry sits on the hash its predecessor moves to.
fn chained_texts(count: usize) -> Vec<String> {
    let mut texts = vec!["A".to_owned()];
    while texts.len() < count {
        let body = nagori_core::ContentHash::sha256(texts[texts.len() - 1].as_bytes()).value;
        texts.push(format!("primary|0|10|text/plain|{body}"));
    }
    texts
}

#[tokio::test]
async fn upgrade_rekeys_entries_that_hold_each_others_hash() {
    let texts = chained_texts(4);
    let forward: Vec<usize> = (0..texts.len()).collect();
    let backward: Vec<usize> = forward.iter().rev().copied().collect();
    // Whichever is read first, every one ends up on its own hash.
    for order in [forward, backward] {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("nagori.sqlite");
        let mut added = Vec::new();
        {
            let store = open(&path);
            // Parked first, so none is taken for a copy of another.
            for &n in &order {
                let id = super::insert_text(&store, &texts[n]).await;
                set(
                    &store,
                    id,
                    &format!("representation_set_hash = 'parked {n}'"),
                );
                added.push((n, id));
            }
            for &(_, id) in &added {
                put_back_on_body_hash(&store, id, OLDER);
            }
            rewind(&store);
        }

        let store = open(&path);
        for &(n, id) in &added {
            assert_eq!(
                text_column(&store, id, "representation_set_hash"),
                Some(plain_text_set_hash(&texts[n]).value),
                "text {n}"
            );
            assert_eq!(super::insert_text(&store, &texts[n]).await, id);
        }
        assert_eq!(count(&store, "entries"), 4);
        assert_consistent(&store);
    }
}

#[tokio::test]
async fn upgrade_folds_a_pair_whose_hash_input_is_another_entry() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("nagori.sqlite");
    let texts = chained_texts(2);
    {
        let store = open(&path);
        let mut ids = Vec::new();
        for text in &texts {
            let id = super::insert_text(&store, text).await;
            set(
                &store,
                id,
                &format!("representation_set_hash = 'parked {id}'"),
            );
            ids.push(id);
        }
        // The middle text was also copied, so its added entry folds into that
        // one, and only then can the first text move.
        super::insert_text(&store, &texts[1]).await;
        for id in ids {
            put_back_on_body_hash(&store, id, OLDER);
        }
        rewind(&store);
    }

    let store = open(&path);
    assert_eq!(count(&store, "entries"), 2);
    for text in &texts {
        super::insert_text(&store, text).await;
    }
    assert_eq!(count(&store, "entries"), 2);
    assert_consistent(&store);
}

#[tokio::test]
async fn upgrade_folds_the_same_text_into_the_pinned_entry() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("nagori.sqlite");
    let added = {
        let store = open(&path);
        let (added, copied) = insert_pair(&store, "listed twice").await;
        set(
            &store,
            added,
            "pinned = 1, use_count = 3, source_app_name = 'Old'",
        );
        set(
            &store,
            copied,
            "use_count = 4, source_app_name = 'New', last_used_at = '2026-02-02T00:00:00.000000000Z'",
        );
        rewind(&store);
        added
    };

    let store = open(&path);
    assert_eq!(count(&store, "entries"), 1);
    let kept = store
        .get(added)
        .await
        .unwrap()
        .expect("the pinned one stays");
    assert!(kept.lifecycle.pinned);
    assert_eq!(kept.metadata.use_count, 7);
    assert_eq!(
        text_column(&store, added, "created_at").as_deref(),
        Some(NEWER)
    );
    assert_eq!(
        text_column(&store, added, "last_used_at").as_deref(),
        Some("2026-02-02T00:00:00.000000000Z")
    );
    assert_eq!(
        text_column(&store, added, "source_app_name").as_deref(),
        Some("New")
    );
    assert_eq!(super::insert_text(&store, "listed twice").await, added);
    let hits = store
        .search(SearchQuery::new("twice", normalize_text("twice"), 10))
        .await
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_consistent(&store);
}

#[tokio::test]
async fn upgrade_keeps_every_word_of_two_named_entries() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("nagori.sqlite");
    let words = |prefix: &str| -> Vec<String> { (0..8).map(|n| format!("{prefix}{n}")).collect() };
    let (added, copied) = {
        let store = open(&path);
        let pair = insert_pair(&store, "named twice").await;
        for (id, name) in [(pair.0, "old"), (pair.1, "new")] {
            let label = EntryLabel::new(name, &words(name)).unwrap();
            store.set_label(id, Some(label)).await.unwrap();
        }
        rewind(&store);
        pair
    };

    let store = open(&path);
    assert!(store.get(added).await.unwrap().is_none());
    let kept = store.get_label(copied).await.unwrap().expect("named");
    assert_eq!(kept.name, "new");
    let mut expected = words("new");
    expected.push("old".to_owned());
    expected.extend(words("old"));
    assert_eq!(kept.aliases, expected);
    assert_consistent(&store);
}

#[tokio::test]
async fn upgrade_takes_the_stricter_sensitivity_with_its_redacted_text() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("nagori.sqlite");
    let copied = {
        let store = open(&path);
        let mut secret = EntryFactory::from_text("token hunter2 kept");
        secret.sensitivity = Sensitivity::Secret;
        secret.search.preview = "token [REDACTED] kept".to_owned();
        secret.search.normalized_text = normalize_text("token [REDACTED] kept");
        let secret = store.insert(secret).await.unwrap();
        put_back_on_body_hash(&store, secret, OLDER);
        let copied = super::insert_text(&store, "token hunter2 kept").await;
        assert_ne!(secret, copied);
        set(&store, copied, "pinned = 1");
        store
            .conn()
            .unwrap()
            .execute(
                "INSERT INTO entry_embeddings (entry_id, vector, dimension, content_hash, created_at)
                 VALUES (?1, x'00000000', 1, 'h', ?2)",
                params![copied.to_string(), NEWER],
            )
            .unwrap();
        rewind(&store);
        copied
    };

    let store = open(&path);
    let kept = store.get(copied).await.unwrap().expect("pinned one stays");
    assert_eq!(kept.sensitivity, Sensitivity::Secret);
    assert_eq!(kept.search.preview, "token [REDACTED] kept");
    assert_eq!(count(&store, "entry_embeddings"), 0);
    let hits = store
        .search(SearchQuery::new("hunter2", normalize_text("hunter2"), 10))
        .await
        .unwrap();
    assert!(hits.is_empty(), "the raw text must leave the search index");
    assert_consistent(&store);
}

#[tokio::test]
async fn upgrade_is_undone_as_a_whole_when_labels_do_not_fit() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("nagori.sqlite");
    let single = {
        let store = open(&path);
        let single = super::insert_text(&store, "on its own").await;
        put_back_on_body_hash(&store, single, OLDER);
        let (added, copied) = insert_pair(&store, "named beyond the limit").await;
        store
            .set_label(copied, Some(label("new", &["a"])))
            .await
            .unwrap();
        let many: Vec<String> = (0..20).map(|n| format!("word {n}")).collect();
        let many = EntryLabel::new("old", &many).unwrap();
        store.set_label(added, Some(many)).await.unwrap();
        rewind(&store);
        single
    };

    assert!(SqliteStore::open(&path).is_err());

    let conn = Connection::open(&path).unwrap();
    let (version, entries, labels): (i64, i64, i64) = conn
        .query_row(
            "SELECT (SELECT user_version FROM pragma_user_version),
                    (SELECT COUNT(*) FROM entries), (SELECT COUNT(*) FROM entry_labels)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!((version, entries, labels), (111, 3, 2));
    let untouched: bool = conn
        .query_row(
            "SELECT representation_set_hash = content_hash FROM entries WHERE id = ?1",
            params![single.to_string()],
            |row| row.get(0),
        )
        .unwrap();
    assert!(
        untouched,
        "an entry handled before the failure is undone too"
    );
}
