pub mod ai_registry;
pub mod capture_loop;
pub mod clear_on_quit;
pub mod health;
pub mod ipc_handler;
pub mod maintenance;
pub mod runtime;
pub mod search_cache;
mod search_session;
pub mod semantic_index;
pub mod serve;
#[cfg(test)]
mod test_support;
pub mod text_recognition;
pub mod thumbnails;

pub use capture_loop::{CaptureLoop, CapturePauseEpoch, CaptureSkipKind, CaptureSkipNotice};
pub use clear_on_quit::{ClearOnQuitMarker, clear_history_on_quit, finish_pending_clear_on_quit};
pub use health::{
    CAPTURE_DEGRADED_THRESHOLD, CaptureHealth, MAINTENANCE_DEGRADED_THRESHOLD, MaintenanceHealth,
    StartupHealth,
};
pub use maintenance::{MaintenanceReport, MaintenanceService};
pub use runtime::{
    COMBINED_PREVIEW_MAX_CHARS, ClipboardLease, ClipboardPublish, CombinedPreview, EditableText,
    NagoriRuntime, NagoriRuntimeBuilder, ShutdownHandle,
};
pub use search_cache::{
    CACHEABLE_QUERY_LEN, CacheKey, CacheLookup, DEFAULT_CACHE_CAPACITY, RecentSearchCache,
    SharedSearchCache, new_shared_cache,
};
pub use search_session::{SearchCursor, SearchPage};
pub use serve::{
    CliIpcConfig, DaemonConfig, WorkerRestart, acquire_data_dir_lock, default_socket_path,
    run_daemon, spawn_cli_ipc_supervisor, supervise_worker,
};
