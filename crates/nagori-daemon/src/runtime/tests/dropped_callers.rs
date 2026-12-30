//! A caller can be dropped while its write waits for the database: the IPC
//! server drops the request of a client that disconnected. The write commits
//! anyway, so what follows the commit has to happen as well.

use std::path::Path;
use std::time::Duration;

use nagori_core::SearchQuery;
use nagori_ipc::{
    AddEntryRequest, ClearRequest, DeleteEntryRequest, IpcRequest, UpdateSettingsRequest,
};

use super::*;

fn runtime_on_disk(db_path: &Path) -> NagoriRuntime {
    let store = SqliteStore::open(db_path).expect("store should open");
    NagoriRuntime::builder(store).build_for_test()
}

/// Holds the database's write lock, so a write started meanwhile has to wait.
struct WriteLock(rusqlite::Connection);

impl WriteLock {
    fn take(db_path: &Path) -> Self {
        let conn = rusqlite::Connection::open(db_path).expect("open db");
        conn.execute_batch("BEGIN IMMEDIATE").expect("lock db");
        Self(conn)
    }

    fn release(self) {
        self.0.execute_batch("COMMIT").expect("unlock db");
    }
}

/// Start `request`, then drop it while its write waits for `WriteLock`.
async fn drop_while_writing(runtime: &NagoriRuntime, request: IpcRequest) {
    tokio::time::timeout(Duration::from_millis(200), runtime.handle_ipc(request))
        .await
        .expect_err("the write should still wait for the lock");
}

async fn eventually(what: &str, mut holds: impl AsyncFnMut() -> bool) {
    let wait = async {
        while !holds().await {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(10), wait)
        .await
        .unwrap_or_else(|_| panic!("timed out waiting: {what}"));
}

async fn listed(runtime: &NagoriRuntime) -> usize {
    runtime
        .search(SearchQuery::new("", String::new(), 10))
        .await
        .expect("search")
        .len()
}

#[tokio::test]
async fn a_dropped_delete_leaves_no_cached_row() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let db_path = tmp.path().join("nagori.sqlite");
    let runtime = runtime_on_disk(&db_path);
    let id = runtime.add_text("to delete".to_owned()).await.expect("add");
    let mut mutations = runtime.external_mutations_subscribe();

    let lock = WriteLock::take(&db_path);
    drop_while_writing(&runtime, IpcRequest::DeleteEntry(DeleteEntryRequest { id })).await;
    // Caches the row, which is still there.
    assert_eq!(listed(&runtime).await, 1);
    lock.release();

    eventually("the cached row goes away", async || {
        listed(&runtime).await == 0
    })
    .await;
    tokio::time::timeout(Duration::from_secs(10), mutations.changed())
        .await
        .expect("an open palette is told")
        .expect("the runtime is alive");
}

#[tokio::test]
async fn a_dropped_add_shows_up_in_the_list() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let db_path = tmp.path().join("nagori.sqlite");
    let runtime = runtime_on_disk(&db_path);

    let lock = WriteLock::take(&db_path);
    let text = "added".to_owned();
    drop_while_writing(&runtime, IpcRequest::AddEntry(AddEntryRequest { text })).await;
    assert_eq!(listed(&runtime).await, 0);
    lock.release();

    eventually("the new row is listed", async || {
        listed(&runtime).await == 1
    })
    .await;
}

#[tokio::test]
async fn a_dropped_clear_still_starts_the_purge() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let db_path = tmp.path().join("nagori.sqlite");
    let runtime = runtime_on_disk(&db_path);
    runtime.add_text("to clear".to_owned()).await.expect("add");
    let mut kicks = runtime.maintenance_kick_subscribe();
    let mut mutations = runtime.external_mutations_subscribe();

    let lock = WriteLock::take(&db_path);
    drop_while_writing(&runtime, IpcRequest::Clear(ClearRequest::All)).await;
    lock.release();

    let follow_up = async {
        kicks.changed().await.expect("the runtime is alive");
        mutations.changed().await.expect("the runtime is alive");
    };
    tokio::time::timeout(Duration::from_secs(10), follow_up)
        .await
        .expect("the purge starts and an open palette is told");
    assert_eq!(listed(&runtime).await, 0);
}

#[tokio::test]
async fn a_dropped_settings_save_takes_effect_and_keeps_its_place() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let db_path = tmp.path().join("nagori.sqlite");
    let runtime = runtime_on_disk(&db_path);
    let paused = AppSettings {
        capture_enabled: false,
        ..AppSettings::default()
    };
    let request = IpcRequest::UpdateSettings(UpdateSettingsRequest {
        value: serde_json::to_value(&paused).expect("serialize"),
        expected_revision: None,
    });

    let lock = WriteLock::take(&db_path);
    drop_while_writing(&runtime, request).await;
    assert!(
        runtime.settings_write_lock.try_lock().is_err(),
        "a later save has to wait, or this one could undo it",
    );
    lock.release();

    eventually("the saved pause is in force", async || {
        !runtime.current_settings().capture_enabled
    })
    .await;
}

#[tokio::test]
async fn shutdown_waits_for_a_dropped_write() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let db_path = tmp.path().join("nagori.sqlite");
    let runtime = runtime_on_disk(&db_path);

    let lock = WriteLock::take(&db_path);
    let text = "added while stopping".to_owned();
    drop_while_writing(&runtime, IpcRequest::AddEntry(AddEntryRequest { text })).await;
    tokio::time::timeout(Duration::from_millis(50), runtime.finish_writes())
        .await
        .expect_err("the write is still running");
    lock.release();
    runtime.finish_writes().await;

    // What clear on quit runs next now sees the entry.
    assert_eq!(runtime.clear_non_pinned().await.expect("purge"), 1);
}
