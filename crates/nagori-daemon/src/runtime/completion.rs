//! Writes that have to finish once they have started.

use nagori_core::{AppError, Result, panic_report::describe_join_error};

use super::NagoriRuntime;

impl NagoriRuntime {
    /// Run `work` in a task of its own, so it finishes even when the caller is
    /// dropped.
    ///
    /// A store write cannot be called back: it runs on a blocking thread and
    /// commits whether or not anyone still waits for it. What has to follow
    /// the commit (the cache invalidation, a settings broadcast, a
    /// notification) would be skipped with a dropped caller, so a write and
    /// its follow-up go in here together. The IPC server drops a request whose
    /// client disconnected, which is what interrupting the CLI does.
    pub(crate) async fn run_to_completion<T: Send + 'static>(
        &self,
        work: impl Future<Output = Result<T>> + Send + 'static,
    ) -> Result<T> {
        self.writes.spawn(work).await.map_err(|err| {
            AppError::storage(format!("write task failed: {}", describe_join_error(&err)))
        })?
    }

    /// Wait for the writes whose callers are gone.
    ///
    /// Call it while shutting down, once nothing new is accepted and before
    /// clear on quit: an entry committed after that purge would outlive it.
    pub async fn finish_writes(&self) {
        self.writes.close();
        self.writes.wait().await;
    }
}
