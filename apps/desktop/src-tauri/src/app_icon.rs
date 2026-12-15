//! Source-app icons served to the palette under `nagori-image://…/app-icon/<id>`.
//!
//! The palette's leading column shows the icon of the app an entry was copied
//! from. Icons are rendered locally from the app bundle on macOS and kept in a
//! small in-memory cache keyed by app, so every row from the same app after
//! the first is served without touching `AppKit` again. Other platforms answer
//! 404 and the palette keeps its kind glyph.

use nagori_daemon::NagoriRuntime;

/// Serve the icon of the app `/app-icon/<id>` was copied from.
///
/// The icon names only the app, never the entry's content, so it is served
/// whatever the entry's sensitivity — except for a Blocked entry, which the
/// palette shows nothing of.
// Only macOS awaits anything; elsewhere the answer is an immediate 404.
#[cfg_attr(not(target_os = "macos"), allow(clippy::unused_async))]
pub(crate) async fn build_app_icon_response(
    runtime: &NagoriRuntime,
    path: &str,
) -> tauri::http::Response<Vec<u8>> {
    #[cfg(target_os = "macos")]
    {
        macos::respond(runtime, path).await
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (runtime, path);
        status_response(tauri::http::StatusCode::NOT_FOUND)
    }
}

/// Every answer is per entry and only valid while the entry is, so none is
/// left in the webview's cache; the PNG bytes themselves are reused per app
/// on the Rust side.
fn status_response(status: tauri::http::StatusCode) -> tauri::http::Response<Vec<u8>> {
    tauri::http::Response::builder()
        .status(status)
        .header(tauri::http::header::CACHE_CONTROL, "no-store")
        .body(Vec::new())
        .expect("status-only response always builds")
}

#[cfg(target_os = "macos")]
mod macos {
    use std::collections::HashMap;
    use std::sync::{Arc, LazyLock, Mutex};
    use std::time::Duration;

    use tokio::sync::OnceCell;

    use nagori_core::{EntryId, Sensitivity, SourceApp};
    use nagori_daemon::NagoriRuntime;
    use tauri::http::StatusCode;

    use super::status_response;

    /// Apps whose icon (or the absence of one) is remembered. Far more than a
    /// palette page shows; when it fills, the cache starts over rather than
    /// tracking recency.
    const CACHE_CAPACITY: usize = 256;

    /// Upper bound on rendering one icon, so a wedged `AppKit` call cannot hold
    /// the request open. A timed-out render is not cached and is retried by
    /// the next request.
    const RENDER_TIMEOUT: Duration = Duration::from_secs(2);

    /// What is known about one app's icon. `Missing` is remembered too, so an
    /// app with no bundle on disk is not looked up again for every row.
    #[derive(Debug, Clone)]
    enum CachedIcon {
        Png(Arc<Vec<u8>>),
        Missing,
    }

    /// One slot per app. The first request for an app renders its icon while
    /// later ones for the same app wait on the same slot, so a page full of
    /// rows from one app renders the icon once rather than once per row. A
    /// render that does not finish leaves the slot empty for the next try.
    type IconSlot = Arc<OnceCell<CachedIcon>>;

    static CACHE: LazyLock<Mutex<HashMap<String, IconSlot>>> =
        LazyLock::new(|| Mutex::new(HashMap::new()));

    /// The key an app is cached under: its bundle id, or its executable path
    /// for a source captured without one. `None` when the source names
    /// neither, which leaves nothing to look an icon up by.
    pub(super) fn cache_key(source: &SourceApp) -> Option<String> {
        source
            .bundle_id
            .as_deref()
            .filter(|id| !id.is_empty())
            .map(|id| format!("bundle:{id}"))
            .or_else(|| {
                source
                    .executable_path
                    .as_deref()
                    .filter(|path| !path.is_empty())
                    .map(|path| format!("exe:{path}"))
            })
    }

    /// The slot for `key`, created on first use. When the cache is full it
    /// starts over rather than tracking recency; slots already handed out keep
    /// working for the requests holding them.
    fn slot(key: &str) -> Option<IconSlot> {
        let mut cache = CACHE.lock().ok()?;
        if let Some(slot) = cache.get(key) {
            return Some(Arc::clone(slot));
        }
        if cache.len() >= CACHE_CAPACITY {
            cache.clear();
        }
        let slot = IconSlot::default();
        cache.insert(key.to_owned(), Arc::clone(&slot));
        Some(slot)
    }

    /// Render the icon, or `None` when rendering did not finish (timed out or
    /// failed), which is not remembered so a later request tries again.
    async fn render(source: &SourceApp) -> Option<CachedIcon> {
        let bundle_id = source.bundle_id.clone();
        let executable_path = source.executable_path.clone();
        let task = tokio::task::spawn_blocking(move || {
            nagori_platform_macos::app_icon_png(bundle_id.as_deref(), executable_path.as_deref())
        });
        match tokio::time::timeout(RENDER_TIMEOUT, task).await {
            Ok(Ok(png)) => {
                Some(png.map_or(CachedIcon::Missing, |png| CachedIcon::Png(Arc::new(png))))
            }
            Ok(Err(err)) => {
                tracing::warn!(error = %err, "app_icon_render_panicked");
                None
            }
            Err(_) => {
                tracing::warn!("app_icon_render_timed_out");
                None
            }
        }
    }

    /// The source app of an entry the palette may show an icon for: one that
    /// still exists and is not Blocked. Reads only the entry row, not its body.
    /// `Err` carries the answer otherwise.
    async fn eligible_source(
        runtime: &NagoriRuntime,
        entry_id: EntryId,
    ) -> Result<SourceApp, StatusCode> {
        let (source, sensitivity) = match runtime.get_entry_source(entry_id).await {
            Ok(Some(found)) => found,
            Ok(None) => return Err(StatusCode::NOT_FOUND),
            Err(err) => {
                tracing::warn!(error = %err, "app_icon_get_entry_failed");
                return Err(StatusCode::INTERNAL_SERVER_ERROR);
            }
        };
        if sensitivity == Sensitivity::Blocked {
            return Err(StatusCode::FORBIDDEN);
        }
        source.ok_or(StatusCode::NOT_FOUND)
    }

    pub(super) async fn respond(
        runtime: &NagoriRuntime,
        path: &str,
    ) -> tauri::http::Response<Vec<u8>> {
        let Ok(entry_id) = path.trim_matches('/').parse::<EntryId>() else {
            return status_response(StatusCode::BAD_REQUEST);
        };
        let source = match eligible_source(runtime, entry_id).await {
            Ok(source) => source,
            Err(status) => return status_response(status),
        };
        let Some(key) = cache_key(&source) else {
            return status_response(StatusCode::NOT_FOUND);
        };
        let Some(slot) = slot(&key) else {
            return status_response(StatusCode::INTERNAL_SERVER_ERROR);
        };
        let rendered_now = !slot.initialized();
        let Ok(icon) = slot
            .get_or_try_init(|| async { render(&source).await.ok_or(()) })
            .await
            .cloned()
        else {
            return status_response(StatusCode::NOT_FOUND);
        };
        // The entry may have been deleted or blocked while the icon was
        // rendered; answer for the entry as it is now.
        if rendered_now && let Err(status) = eligible_source(runtime, entry_id).await {
            return status_response(status);
        }
        let CachedIcon::Png(png) = icon else {
            return status_response(StatusCode::NOT_FOUND);
        };
        tauri::http::Response::builder()
            .status(StatusCode::OK)
            .header(tauri::http::header::CONTENT_TYPE, "image/png")
            .header(tauri::http::header::X_CONTENT_TYPE_OPTIONS, "nosniff")
            .header(tauri::http::header::CONTENT_DISPOSITION, "inline")
            .header(tauri::http::header::CACHE_CONTROL, "no-store")
            .body(png.as_ref().clone())
            .unwrap_or_else(|_| status_response(StatusCode::INTERNAL_SERVER_ERROR))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn source(bundle_id: Option<&str>, executable_path: Option<&str>) -> SourceApp {
            SourceApp {
                bundle_id: bundle_id.map(str::to_owned),
                name: Some("App".to_owned()),
                executable_path: executable_path.map(str::to_owned),
            }
        }

        #[test]
        fn keys_by_bundle_id_first_then_executable_path() {
            assert_eq!(
                cache_key(&source(Some("com.example.app"), Some("/x"))).as_deref(),
                Some("bundle:com.example.app")
            );
            assert_eq!(
                cache_key(&source(
                    Some(""),
                    Some("/Applications/X.app/Contents/MacOS/X")
                ))
                .as_deref(),
                Some("exe:/Applications/X.app/Contents/MacOS/X")
            );
            assert_eq!(cache_key(&source(None, None)), None);
        }

        #[test]
        fn shares_one_slot_per_app_and_starts_over_once_full() {
            let first = slot("test-share:app").unwrap();
            assert!(Arc::ptr_eq(&first, &slot("test-share:app").unwrap()));
            for i in 0..CACHE_CAPACITY {
                slot(&format!("test-fill:{i}"));
            }
            slot("test-fill:overflow");
            assert!(CACHE.lock().unwrap().len() < CACHE_CAPACITY);
            // A slot handed out before the reset keeps its own state.
            assert!(first.set(CachedIcon::Missing).is_ok());
        }

        #[tokio::test]
        async fn renders_once_for_concurrent_requests_of_one_app() {
            use std::sync::atomic::{AtomicUsize, Ordering};

            let slot = IconSlot::default();
            let renders = AtomicUsize::new(0);
            let fill = || async {
                renders.fetch_add(1, Ordering::SeqCst);
                tokio::task::yield_now().await;
                Ok::<_, ()>(CachedIcon::Missing)
            };
            let (a, b) = tokio::join!(slot.get_or_try_init(fill), slot.get_or_try_init(fill));
            assert!(a.is_ok() && b.is_ok());
            assert_eq!(renders.load(Ordering::SeqCst), 1);
        }
    }
}
