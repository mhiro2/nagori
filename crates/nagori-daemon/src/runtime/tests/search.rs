use nagori_core::{EntryFactory, EntryId, EntryRepository, SearchQuery, SettingsRepository};
use time::OffsetDateTime;

use super::super::*;
use super::runtime_with_memory_clipboard;

/// Insert straight into the store, bypassing the runtime so its search
/// cache is not invalidated, with an explicit creation time.
async fn insert_into_store(
    runtime: &NagoriRuntime,
    text: &str,
    created_at: OffsetDateTime,
) -> EntryId {
    let mut entry = EntryFactory::from_text(text);
    entry.metadata.created_at = created_at;
    entry.metadata.updated_at = created_at;
    runtime
        .store()
        .insert(entry)
        .await
        .expect("store insert should succeed")
}

#[tokio::test]
async fn search_before_watch_seed_reads_persisted_recent_order() {
    // The settings watch starts at `AppSettings::default()` until the startup
    // refresh lands. A search racing that window must not serve the default
    // order: it refreshes the watch from the store itself and orders the very
    // first results by the persisted preference.
    let (runtime, _) = runtime_with_memory_clipboard();
    let now = OffsetDateTime::now_utc();
    // Under the default recency order the newer, never-used row would lead;
    // only the persisted `ByUseCount` puts the older, heavily used row first.
    let frequent =
        insert_into_store(&runtime, "older frequent", now - time::Duration::hours(2)).await;
    let fresh = insert_into_store(&runtime, "newer unused", now - time::Duration::hours(1)).await;
    for _ in 0..3 {
        runtime
            .store()
            .increment_use_count(frequent)
            .await
            .expect("use count should bump");
    }
    let persisted = AppSettings {
        recent_order: nagori_core::RecentOrder::ByUseCount,
        ..Default::default()
    };
    // Write straight to the store so the runtime's publish path never runs —
    // exactly the pre-seed state a freshly built runtime is in.
    runtime
        .store()
        .save_settings(persisted)
        .await
        .expect("settings should persist");
    assert!(!runtime.settings_watch_seeded());

    let results = runtime
        .search(SearchQuery::new("", String::new(), 5))
        .await
        .expect("search should succeed");
    let ids = results.iter().map(|r| r.entry_id).collect::<Vec<_>>();
    assert_eq!(
        ids,
        vec![frequent, fresh],
        "the first search must already honour the persisted use-count order",
    );

    // The fallback read seeded the watch with the persisted value, so later
    // searches use the snapshot.
    assert!(runtime.settings_watch_seeded());
    assert_eq!(
        runtime.current_settings().recent_order,
        nagori_core::RecentOrder::ByUseCount
    );
}

#[tokio::test]
async fn search_cache_serves_repeat_empty_query_without_round_tripping_storage() {
    // Empty query is the hottest path (palette open). The runtime must
    // serve the repeat call from the in-memory cache so SQLite isn't
    // touched once per keystroke.
    let (runtime, _) = runtime_with_memory_clipboard();
    runtime
        .add_text("alpha".to_owned())
        .await
        .expect("seed entry");

    let first = runtime
        .search(SearchQuery::new("", String::new(), 10))
        .await
        .expect("first search");
    assert_eq!(first.len(), 1);
    assert_eq!(
        runtime.search_cache_handle().lock().unwrap().len(),
        1,
        "first search should populate the cache"
    );

    // Diverge the store from the cache behind the runtime's back: a row
    // written straight to storage does not invalidate the cache, so a repeat
    // search that re-queried SQLite would now see two rows.
    let _hidden = insert_into_store(&runtime, "bravo", OffsetDateTime::now_utc()).await;

    let second = runtime
        .search(SearchQuery::new("", String::new(), 10))
        .await
        .expect("repeat search");
    assert_eq!(
        second.iter().map(|r| r.entry_id).collect::<Vec<_>>(),
        vec![first[0].entry_id],
        "the repeat search must be served from the cache, not storage",
    );
}

#[tokio::test]
async fn search_cache_invalidates_after_add_text() {
    // Invariant: any insert through the runtime must drop cached hits so
    // the next search reflects the new row. Without invalidation a freshly
    // captured clip wouldn't surface in the palette until the cache
    // happened to be flushed by some other mutation.
    let (runtime, _) = runtime_with_memory_clipboard();
    runtime.add_text("alpha".to_owned()).await.expect("seed");
    let _ = runtime
        .search(SearchQuery::new("", String::new(), 10))
        .await
        .expect("warm cache");
    assert_eq!(runtime.search_cache_handle().lock().unwrap().len(), 1);

    runtime
        .add_text("beta".to_owned())
        .await
        .expect("second entry");
    assert!(
        runtime.search_cache_handle().lock().unwrap().is_empty(),
        "add_text must invalidate the search cache",
    );

    let results = runtime
        .search(SearchQuery::new("", String::new(), 10))
        .await
        .expect("post-insert search");
    assert_eq!(results.len(), 2);
}

#[tokio::test]
async fn search_cache_invalidates_after_pin_toggle() {
    // `recent_entries` hoists pinned rows above plain ones, so toggling
    // the pin bit reorders the empty-query result. Stale cache hits would
    // hide the pin until something else cleared the cache.
    let (runtime, _) = runtime_with_memory_clipboard();
    let id = runtime
        .add_text("alpha".to_owned())
        .await
        .expect("seed entry");
    let _ = runtime
        .search(SearchQuery::new("", String::new(), 10))
        .await
        .expect("warm cache");

    runtime
        .pin_entry(id, true)
        .await
        .expect("pin should succeed");
    assert!(
        runtime.search_cache_handle().lock().unwrap().is_empty(),
        "pin_entry must invalidate the search cache",
    );
}

#[tokio::test]
async fn search_cache_skips_long_queries() {
    // Long queries turn over too quickly to be worth caching, and would
    // crowd the small LRU. Verify we don't cache anything for a query
    // longer than `CACHEABLE_QUERY_LEN`.
    let (runtime, _) = runtime_with_memory_clipboard();
    runtime
        .add_text("alphabetagamma".to_owned())
        .await
        .expect("seed");
    let long = "alphabetagamma".to_owned();
    let _ = runtime
        .search(SearchQuery::new(long.clone(), long, 10))
        .await
        .expect("search");
    assert!(
        runtime.search_cache_handle().lock().unwrap().is_empty(),
        "queries longer than the cache threshold must not populate the cache",
    );
}

#[tokio::test]
async fn clear_history_hides_entries_and_kicks_maintenance() {
    // The interactive clear has to satisfy three things at once: the rows are
    // gone from the palette the moment it returns (so a large history can't
    // keep serving cleared clips while a purge runs), the cached hits do not
    // outlive them, and the deferred reclaim is asked for rather than left to
    // the next 30-minute tick.
    let (runtime, _) = runtime_with_memory_clipboard();
    let pinned = runtime.add_text("keep me".to_owned()).await.expect("seed");
    runtime.add_text("drop me".to_owned()).await.expect("seed");
    runtime.pin_entry(pinned, true).await.expect("pin");
    let _ = runtime
        .search(SearchQuery::new("", String::new(), 10))
        .await
        .expect("warm cache");
    let kicks = runtime.maintenance_kick_subscribe();

    let hidden = runtime.clear_history().await.expect("clear");
    assert_eq!(hidden, 1, "only the unpinned row leaves the palette");
    assert!(
        runtime.search_cache_handle().lock().unwrap().is_empty(),
        "clear_history must invalidate the search cache",
    );
    assert!(
        kicks.has_changed().expect("kick channel alive"),
        "the deferred purge must be requested, not left to the periodic tick",
    );

    let results = runtime
        .search(SearchQuery::new("", String::new(), 10))
        .await
        .expect("post-clear search");
    assert_eq!(results.len(), 1, "the pinned row survives");
    assert_eq!(results[0].entry_id, pinned);
}

#[test]
fn a_busy_ngram_batch_is_retried_a_few_times_with_growing_waits() {
    let waits: Vec<_> = (0..)
        .map_while(super::super::search::ngram_rebuild_busy_backoff)
        .collect();
    assert_eq!(waits.len(), 5, "gives up after a few tries");
    assert!(
        waits.windows(2).all(|pair| pair[1] == pair[0] * 2),
        "{waits:?}"
    );
}

/// Page through `query` the way the palette does: the plain search first, then
/// the rest of it `page` rows at a time.
async fn page_through(runtime: &NagoriRuntime, query: &SearchQuery, page: usize) -> Vec<EntryId> {
    let first = runtime.search(query.clone()).await.expect("first page");
    let mut listed: Vec<_> = first.iter().map(|row| row.entry_id).collect();
    let mut next = runtime
        .search_rest(query.clone(), &listed, page)
        .await
        .expect("second page");
    loop {
        listed.extend(next.results.iter().map(|row| row.entry_id));
        let Some(cursor) = next.next else {
            return listed;
        };
        next = runtime
            .search_next(cursor, page)
            .await
            .expect("further page");
    }
}

#[tokio::test]
async fn paging_lists_every_match_once() {
    let (runtime, _) = runtime_with_memory_clipboard();
    let now = OffsetDateTime::now_utc();
    let mut inserted = std::collections::HashSet::new();
    for n in 0..437 {
        let text = format!("needle {n}");
        inserted.insert(insert_into_store(&runtime, &text, now - time::Duration::minutes(n)).await);
    }

    for text in ["", "needle"] {
        let query = SearchQuery::new(text, text.to_owned(), 50);
        let listed = page_through(&runtime, &query, 60).await;
        assert_eq!(listed.len(), inserted.len(), "query {text:?}");
        let unique: std::collections::HashSet<_> = listed.into_iter().collect();
        assert_eq!(unique, inserted, "query {text:?}");
    }
}

#[tokio::test]
async fn paging_a_pinned_listing_does_not_repeat_the_pins() {
    let (runtime, _) = runtime_with_memory_clipboard();
    let now = OffsetDateTime::now_utc();
    let mut ids = Vec::new();
    for n in 0..30 {
        let at = now - time::Duration::minutes(n);
        ids.push(insert_into_store(&runtime, &format!("row {n}"), at).await);
    }
    runtime.pin_entry(ids[20], true).await.expect("pin");

    let mut query = SearchQuery::new("", String::new(), 5);
    query.pinned_section = true;
    let listed = page_through(&runtime, &query, 7).await;
    let mut expected = vec![ids[20]];
    expected.extend(ids.iter().copied().filter(|id| *id != ids[20]));
    assert_eq!(listed, expected);
}

#[tokio::test]
async fn a_page_keeps_its_place_while_the_history_changes() {
    let (runtime, _) = runtime_with_memory_clipboard();
    let now = OffsetDateTime::now_utc();
    let mut ids = Vec::new();
    for n in 0..20 {
        let at = now - time::Duration::minutes(n + 1);
        ids.push(insert_into_store(&runtime, &format!("row {n}"), at).await);
    }
    let query = SearchQuery::new("", String::new(), 5);
    let page = runtime
        .search_rest(query.clone(), &ids[..5], 5)
        .await
        .expect("page");
    let cursor = page.next.expect("more rows");

    // A new copy at the top and a deletion inside the next page: the page
    // still starts where the last one ended and is topped up to its size.
    insert_into_store(&runtime, "new copy", now).await;
    runtime.delete_entry(ids[11]).await.expect("delete");
    let page = runtime.search_next(cursor, 5).await.expect("page");
    let got: Vec<_> = page.results.iter().map(|row| row.entry_id).collect();
    assert_eq!(got, vec![ids[10], ids[12], ids[13], ids[14], ids[15]]);

    // The same cursor answers the same stretch again, so a failed page can be
    // retried.
    let again = runtime.search_next(cursor, 5).await.expect("retry");
    assert_eq!(again, page);

    runtime.close_search_session();
    assert!(matches!(
        runtime.search_next(cursor, 5).await,
        Err(AppError::NotFound)
    ));
}

#[tokio::test]
async fn an_entry_unpinned_while_paging_turns_up_in_its_place() {
    let (runtime, _) = runtime_with_memory_clipboard();
    let now = OffsetDateTime::now_utc();
    let mut ids = Vec::new();
    for n in 0..12 {
        let at = now - time::Duration::minutes(n);
        ids.push(insert_into_store(&runtime, &format!("row {n}"), at).await);
    }
    runtime.pin_entry(ids[8], true).await.expect("pin");
    let mut query = SearchQuery::new("", String::new(), 5);
    query.pinned_section = true;
    let page = runtime
        .search_rest(query, &ids[..5], 2)
        .await
        .expect("page");
    let cursor = page.next.expect("more rows");
    runtime.pin_entry(ids[8], false).await.expect("unpin");
    let page = runtime.search_next(cursor, 10).await.expect("page");
    let got: Vec<_> = page.results.iter().map(|row| row.entry_id).collect();
    assert_eq!(got, ids[7..]);
}

/// A retention sweep commits in rounds. What a search between two rounds saw
/// must not be served again once a later round deleted it.
#[tokio::test]
async fn search_during_a_retention_sweep_does_not_repeat_deleted_rows() {
    let (runtime, _) = runtime_with_memory_clipboard();
    let now = OffsetDateTime::now_utc();
    // Several rounds' worth; the newest rows past the cap go first.
    for age in 0..1_200 {
        insert_into_store(
            &runtime,
            &format!("sweep row {age}"),
            now - time::Duration::seconds(age),
        )
        .await;
    }
    let list = || async {
        runtime
            .search(SearchQuery::new("", String::new(), 50))
            .await
            .expect("search should succeed")
            .into_iter()
            .map(|row| row.entry_id)
            .collect::<Vec<_>>()
    };
    let before = list().await;
    let service = crate::maintenance::MaintenanceService::new(runtime.store().clone())
        .with_search_cache(runtime.search_cache_handle());
    let sweep = tokio::spawn(async move {
        let settings = AppSettings {
            history_retention_count: 1,
            ..Default::default()
        };
        service.run(&settings).await
    });

    // Wait for the first round, then for the round that takes what this
    // search listed.
    let between = loop {
        let listed = list().await;
        if listed.get(1) != before.get(1) || sweep.is_finished() {
            break listed;
        }
        tokio::time::sleep(std::time::Duration::from_millis(2)).await;
    };
    let victim = between.get(1).copied();
    while let Some(id) = victim
        && !sweep.is_finished()
        && runtime
            .store()
            .get(id)
            .await
            .expect("get should succeed")
            .is_some()
    {
        tokio::time::sleep(std::time::Duration::from_millis(2)).await;
    }
    let after = list().await;

    sweep
        .await
        .expect("sweep should not panic")
        .expect("sweep should succeed");
    let victim = victim.expect("the sweep should take more than one round");
    assert!(!after.contains(&victim));
    assert_eq!(list().await, before[..1]);
}

/// The IPC server drops a request whose client disconnected. The clear it
/// started still has to delete everything it covers.
#[tokio::test]
async fn an_age_bounded_clear_finishes_after_its_caller_is_dropped() {
    let (runtime, _) = runtime_with_memory_clipboard();
    let now = OffsetDateTime::now_utc();
    for age in 0..600 {
        insert_into_store(
            &runtime,
            &format!("aged row {age}"),
            now - time::Duration::days(10) - time::Duration::seconds(age),
        )
        .await;
    }
    let kept = insert_into_store(&runtime, "recent row", now).await;
    let mut mutations = runtime.external_mutations_subscribe();

    let clear = runtime.clear_older_than(now - time::Duration::days(1));
    let abandoned = tokio::time::timeout(std::time::Duration::from_millis(1), clear).await;
    assert!(abandoned.is_err(), "the clear should outlast its caller");

    tokio::time::timeout(std::time::Duration::from_mins(1), mutations.changed())
        .await
        .expect("the clear should still finish")
        .expect("the runtime is alive");
    let left = runtime
        .store()
        .list_recent(10)
        .await
        .expect("list should succeed");
    assert_eq!(
        left.iter().map(|entry| entry.id).collect::<Vec<_>>(),
        [kept]
    );
}
