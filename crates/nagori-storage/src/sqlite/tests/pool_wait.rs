//! What callers of the store see while every connection is in use.

use std::time::{Duration, Instant};

use nagori_core::SearchQuery;
use tokio_util::sync::CancellationToken;

use super::*;

const LIMIT: Duration = Duration::from_millis(100);

fn open_with_short_limit(dir: &tempfile::TempDir) -> SqliteStore {
    let mut store = SqliteStore::open(dir.path().join("nagori.sqlite")).unwrap();
    Arc::get_mut(&mut store.pool)
        .expect("the store was not cloned yet")
        .wait_limit = LIMIT;
    store
}

#[tokio::test]
async fn calls_fail_without_touching_the_history_and_work_again_after_a_release() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_with_short_limit(&dir);
    let kept = insert_text(&store, "kept through the outage").await;

    let held: Vec<_> = (0..POOL_CAPACITY).map(|_| store.conn().unwrap()).collect();
    let copy = EntryFactory::from_text("copied during the outage");
    let failures = [
        store.insert(copy.clone()).await.map(|_| ()).unwrap_err(),
        store.mark_deleted(kept).await.unwrap_err(),
        store.list_recent(10).await.map(|_| ()).unwrap_err(),
    ];
    for err in &failures {
        assert!(is_wait_timeout(err), "got {err:?}");
        assert!(!is_busy(err), "got {err:?}");
        let shown = err.to_string();
        assert!(shown.contains("connections_in_use"), "got {shown}");
        assert!(!shown.contains("outage"), "no history text in {shown}");
    }
    drop(held);

    let texts = |entries: Vec<nagori_core::ClipboardEntry>| {
        entries
            .iter()
            .filter_map(|entry| entry.plain_text().map(ToOwned::to_owned))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        texts(store.list_recent(10).await.unwrap()),
        ["kept through the outage"],
        "neither the insert nor the delete may have landed",
    );
    store.insert(copy).await.unwrap();
    assert_eq!(store.list_recent(10).await.unwrap().len(), 2);
}

#[tokio::test]
async fn a_search_behind_other_searches_gives_up_at_the_same_limit() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_with_short_limit(&dir);
    insert_text(&store, "findable text").await;
    let slots = store
        .search_admission
        .clone()
        .acquire_many_owned(u32::try_from(SEARCH_ADMISSION_PERMITS).unwrap())
        .await
        .unwrap();

    let err = store
        .run_search_blocking(&CancellationToken::new(), |_| Ok(()))
        .await
        .unwrap_err();
    assert!(is_wait_timeout(&err), "got {err:?}");
    assert!(err.to_string().contains("search_slots_in_use"), "got {err}");
    // Searches in the way leave the connection reserved for everything else.
    store.list_recent(10).await.unwrap();

    drop(slots);
    let found = store
        .search(SearchQuery::new("findable", "findable".to_owned(), 10))
        .await
        .unwrap();
    assert_eq!(found.len(), 1);
}

#[tokio::test]
async fn a_search_spends_one_limit_across_both_of_its_waits() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = open_with_short_limit(&dir);
    let limit = Duration::from_millis(600);
    Arc::get_mut(&mut store.pool).unwrap().wait_limit = limit;
    let slots = store
        .search_admission
        .clone()
        .acquire_many_owned(u32::try_from(SEARCH_ADMISSION_PERMITS).unwrap())
        .await
        .unwrap();
    let held: Vec<_> = (0..POOL_CAPACITY).map(|_| store.conn().unwrap()).collect();

    // The slot frees up two thirds in; the connections never do.
    let release = tokio::spawn(async move {
        tokio::time::sleep(limit * 2 / 3).await;
        drop(slots);
    });
    let started = Instant::now();
    let err = store
        .run_search_blocking(&CancellationToken::new(), |_| Ok(()))
        .await
        .unwrap_err();
    let waited = started.elapsed();
    release.await.unwrap();

    assert!(err.to_string().contains("connections_in_use"), "got {err}");
    assert!(waited >= limit, "gave up early: {waited:?}");
    // A fresh limit for the second wait would end at five thirds.
    assert!(waited < limit * 3 / 2, "waited too long: {waited:?}");
    drop(held);
}
