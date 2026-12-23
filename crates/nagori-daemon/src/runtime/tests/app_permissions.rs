//! What the per-app macOS permission lets through, seen from the outside:
//! what a client finds in the history, and which app a paste reaches.
//!
//! The platform answers are scripted. `capture_loop::tests::secure_focus`
//! covers the decision table and `nagori-platform-macos` the key events.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use nagori_core::{AppError, ClipboardSequence, PasteFailureReason, Result, SettingsRepository};
use nagori_ipc::{IpcRequest, IpcResponse, ListRecentRequest, SearchRequest};
use nagori_platform::{
    ClipboardWriter, FrontmostApp, MemoryClipboard, PasteResult, RestoreTarget, SecureFocus,
    WindowBehavior,
};

use super::super::*;
use crate::CaptureLoop;

/// A frontmost app whose password-field answer the test sets.
struct ScriptedFocus(Arc<Mutex<SecureFocus>>);

#[async_trait]
impl WindowBehavior for ScriptedFocus {
    async fn frontmost_app(&self) -> Result<Option<FrontmostApp>> {
        Ok(None)
    }
    async fn show_palette(&self) -> Result<()> {
        Ok(())
    }
    async fn hide_palette(&self) -> Result<()> {
        Ok(())
    }
    async fn frontmost_focused_is_secure(&self) -> Result<SecureFocus> {
        Ok(*self.0.lock().unwrap())
    }
}

async fn listed_texts(runtime: &NagoriRuntime) -> Vec<String> {
    let response = runtime
        .handle_ipc(IpcRequest::ListRecent(ListRecentRequest {
            limit: 50,
            include_sensitive: true,
        }))
        .await;
    let IpcResponse::Entries(entries) = response else {
        panic!("unexpected list response: {response:?}");
    };
    entries.into_iter().filter_map(|entry| entry.text).collect()
}

async fn search_hits(runtime: &NagoriRuntime, query: &str) -> usize {
    let response = runtime
        .handle_ipc(IpcRequest::Search(SearchRequest {
            query: query.to_owned(),
            limit: 50,
        }))
        .await;
    let IpcResponse::Search(found) = response else {
        panic!("unexpected search response: {response:?}");
    };
    found.results.len()
}

/// Whether any file of the store holds `needle`, whatever the table.
fn stored_anywhere(dir: &std::path::Path, needle: &str) -> bool {
    std::fs::read_dir(dir)
        .expect("store directory")
        .map(|file| std::fs::read(file.expect("store file").path()).expect("readable store file"))
        .any(|bytes| {
            bytes
                .windows(needle.len())
                .any(|window| window == needle.as_bytes())
        })
}

#[tokio::test]
async fn without_a_grant_ordinary_copies_are_listed_and_protected_ones_are_nowhere() {
    const ORDINARY: SecureFocus = SecureFocus::NotAllowed {
        secure_input: false,
    };
    const PASSWORD_FIELD: SecureFocus = SecureFocus::NotAllowed { secure_input: true };

    let dir = tempfile::tempdir().expect("tempdir");
    let store = SqliteStore::open(dir.path().join("nagori.sqlite")).expect("store");
    let clipboard = Arc::new(MemoryClipboard::new());
    let runtime = NagoriRuntime::builder(store.clone())
        .clipboard(clipboard.clone())
        .build_for_test();
    let focus = Arc::new(Mutex::new(ORDINARY));
    let mut capture = CaptureLoop::new(
        clipboard.clone(),
        store.clone(),
        store,
        AppSettings::default(),
    )
    .with_window(Arc::new(ScriptedFocus(focus.clone())))
    .with_search_cache(runtime.search_cache_handle());
    // The first tick only anchors whatever was there before.
    capture.capture_once().await.expect("baseline tick");

    let mut expected = Vec::new();
    for round in 0..3 {
        for copy in 0..5 {
            let text = format!("harbour ledger {round}-{copy}");
            clipboard.write_text(&text).await.expect("copy");
            assert!(
                capture.capture_once().await.expect("tick").is_some(),
                "{text} must be recorded",
            );
            expected.push(text);
        }
        *focus.lock().unwrap() = PASSWORD_FIELD;
        clipboard
            .write_text(&format!("quartz-lantern-{round}"))
            .await
            .expect("copy");
        assert!(capture.capture_once().await.expect("tick").is_none());
        // Leaving the field must not bring the copy back.
        *focus.lock().unwrap() = ORDINARY;
        assert!(capture.capture_once().await.expect("tick").is_none());
    }

    let mut listed = listed_texts(&runtime).await;
    listed.sort();
    assert_eq!(listed, expected);
    assert_eq!(search_hits(&runtime, "harbour").await, expected.len());
    assert_eq!(search_hits(&runtime, "quartz-lantern").await, 0);
    assert_eq!(
        runtime
            .store()
            .audit_event_count("capture_skipped")
            .await
            .expect("audit count"),
        3,
        "each protected copy leaves a reason",
    );
    // The byte scan is only worth something if it can find a body at all.
    assert!(stored_anywhere(dir.path(), "harbour ledger 0-0"));
    assert!(!stored_anywhere(dir.path(), "quartz-lantern"));
}

/// A host allowed to paste into one app only, like a macOS grant limited to
/// chosen apps. Records every request and every keystroke it let through.
#[derive(Debug)]
struct OneAppGrant {
    allowed: &'static str,
    requests: Mutex<Vec<String>>,
    posted: Mutex<Vec<String>>,
}

#[async_trait]
impl PasteController for OneAppGrant {
    async fn paste_frontmost(&self) -> Result<PasteResult> {
        panic!("a paste must name its target");
    }

    async fn paste_frontmost_checked(
        &self,
        target: Option<&RestoreTarget>,
        _clipboard: Option<&ClipboardSequence>,
    ) -> Result<PasteResult> {
        let app = target
            .and_then(|target| target.source.bundle_id.clone())
            .expect("a target with a bundle id");
        self.requests.lock().unwrap().push(app.clone());
        if app != self.allowed {
            return Err(AppError::Paste {
                reason: PasteFailureReason::TargetNotAllowed,
                message: "not one of the chosen apps".to_owned(),
            });
        }
        self.posted.lock().unwrap().push(app);
        Ok(PasteResult {
            pasted: true,
            message: None,
        })
    }
}

fn target(bundle_id: &str) -> RestoreTarget {
    RestoreTarget {
        source: nagori_core::SourceApp {
            bundle_id: Some(bundle_id.to_owned()),
            name: None,
            executable_path: None,
        },
        native_handle: None,
        snapshot_pid: None,
    }
}

#[tokio::test]
async fn only_the_allowed_app_gets_the_keystroke_and_only_once() {
    let grant = Arc::new(OneAppGrant {
        allowed: "com.example.allowed",
        requests: Mutex::default(),
        posted: Mutex::default(),
    });
    let (runtime, clipboard) = super::runtime_with_paste(grant.clone());
    runtime
        .store()
        .save_settings(AppSettings {
            auto_paste_enabled: true,
            ..AppSettings::default()
        })
        .await
        .expect("save settings");

    for (app, text) in [
        ("com.example.other", "for the other app"),
        ("com.example.allowed", "for the allowed app"),
    ] {
        let mut lease = runtime.clipboard_lease().await;
        let publish = lease.publish_text(text.to_owned()).await.expect("publish");
        let outcome = lease.paste_frontmost_into(publish, Some(target(app))).await;
        if app == grant.allowed {
            outcome.expect("an allowed app is pasted into");
        } else {
            assert!(
                matches!(
                    outcome,
                    Err(AppError::Paste {
                        reason: PasteFailureReason::TargetNotAllowed,
                        ..
                    })
                ),
                "got {outcome:?}",
            );
        }
        // Refused or not, the copy is there for a manual paste.
        assert_eq!(clipboard.current_text().as_deref(), Some(text));
    }

    assert_eq!(*grant.posted.lock().unwrap(), ["com.example.allowed"]);
    // A refusal is final: nothing asks the adapter again.
    assert_eq!(
        *grant.requests.lock().unwrap(),
        ["com.example.other", "com.example.allowed"],
    );
}
