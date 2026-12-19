use super::super::*;
use super::loop_for;

use nagori_core::settings::SecretHandling;
use nagori_platform::{ClipboardWriter, MemoryClipboard};
use nagori_storage::SqliteStore;

#[tokio::test]
async fn capture_once_skips_when_capture_disabled() {
    let clipboard = Arc::new(MemoryClipboard::new());
    let store = SqliteStore::open_memory().expect("memory store");
    let settings = AppSettings {
        capture_enabled: false,
        ..AppSettings::default()
    };
    let mut loop_ = loop_for(clipboard.clone(), store.clone(), settings);
    clipboard
        .write_text("ignored value")
        .await
        .expect("clipboard write");

    assert!(loop_.capture_once().await.unwrap().is_none());
    assert!(store.list_recent(10).await.unwrap().is_empty());
}

#[tokio::test]
async fn capture_once_skips_disabled_content_kind_before_classification() {
    let clipboard = Arc::new(MemoryClipboard::new());
    let store = SqliteStore::open_memory().expect("memory store");
    let settings = AppSettings {
        capture_kinds: std::iter::once(nagori_core::ContentKind::Image).collect(),
        ..AppSettings::default()
    };
    let health = CaptureHealth::new();
    let mut loop_ =
        loop_for(clipboard.clone(), store.clone(), settings).with_capture_health(health.clone());
    loop_.dedup.pristine = false;
    clipboard
        .write_text("plain text should be ignored")
        .await
        .expect("clipboard write");

    assert!(loop_.capture_once().await.unwrap().is_none());
    assert!(store.list_recent(10).await.unwrap().is_empty());
    // The kind filter is part of capture *policy*, not an error
    // condition. The drop must land as `Policy` so the doctor /
    // tray hint matches `entry_blocked` / `secret_blocked` rather
    // than silently disappearing.
    let report = health.report();
    assert_eq!(report.consecutive_failures, 0);
    assert_eq!(
        report.last_event_category,
        Some(nagori_ipc::CaptureEventCategory::Policy)
    );
}

#[tokio::test]
async fn capture_once_skips_oversized_blocked_text() {
    let clipboard = Arc::new(MemoryClipboard::new());
    let store = SqliteStore::open_memory().expect("memory store");
    // Shrink the text budget so any short clip is oversized and the capture
    // loop must skip insertion.
    let mut loop_ = loop_for(clipboard.clone(), store.clone(), AppSettings::default());
    loop_.read_budget = ReadBudget::new(4, 4);
    clipboard
        .write_text("this is too long for the policy")
        .await
        .expect("clipboard write");

    assert!(loop_.capture_once().await.unwrap().is_none());
    assert!(store.list_recent(10).await.unwrap().is_empty());
}

#[tokio::test]
async fn capture_once_skips_text_that_would_not_fit_the_transport_once_escaped() {
    // 200 KB of control characters: well inside `MAX_ENTRY_SIZE_BYTES`, but
    // six times that on the wire, so no client could ever read the row back.
    // Storing it would leave an entry the daemon holds and the desktop / CLI
    // cannot fetch — the drop is what keeps "stored" and "readable" the same
    // set.
    let clipboard = Arc::new(MemoryClipboard::new());
    let store = SqliteStore::open_memory().expect("memory store");
    let settings = AppSettings::default();
    let text = "\u{1}".repeat(200_000);
    assert!(text.len() < nagori_core::MAX_ENTRY_SIZE_BYTES);
    assert!(nagori_core::json_escaped_len(&text) > nagori_core::MAX_IPC_BYTES);

    let mut loop_ = loop_for(clipboard.clone(), store.clone(), settings);
    clipboard.write_text(&text).await.expect("clipboard write");

    assert!(loop_.capture_once().await.unwrap().is_none());
    assert!(store.list_recent(10).await.unwrap().is_empty());
}

#[tokio::test]
async fn capture_once_stores_a_secret_whose_redacted_body_fits_the_transport() {
    // The raw body is escape-dense enough to fail the transport gate, but
    // `StoreRedacted` replaces the whole PEM block with a placeholder, so what
    // actually gets stored — and returned to a client — is tiny. Gating on the
    // raw body would refuse an entry whose durable form fits comfortably.
    let clipboard = Arc::new(MemoryClipboard::new());
    let store = SqliteStore::open_memory().expect("memory store");
    // Surrounding context so redaction leaves a body behind: a clip that is
    // *entirely* secret is dropped by `SecretDropReason::FullyRedacted`, which
    // is a different path.
    let text = format!(
        "deploy key:\n-----BEGIN RSA PRIVATE KEY-----{}-----END RSA PRIVATE KEY-----\nend",
        "\u{1}".repeat(200_000)
    );
    assert!(nagori_core::json_escaped_len(&text) > nagori_core::MAX_IPC_BYTES);

    let mut loop_ = loop_for(clipboard.clone(), store.clone(), AppSettings::default());
    loop_.dedup.pristine = false;
    clipboard.write_text(&text).await.expect("clipboard write");

    assert!(loop_.capture_once().await.unwrap().is_some());
    let stored = store.list_recent(10).await.unwrap();
    assert_eq!(stored.len(), 1);
    let body = stored[0].plain_text().unwrap_or_default();
    assert!(
        nagori_core::entry_text_fits_wire(body),
        "the stored body must be transportable"
    );
    assert!(
        !body.contains('\u{1}'),
        "the raw secret must not survive redaction"
    );
}

#[tokio::test]
async fn capture_once_drops_user_regex_match() {
    // Regex_denylist UI promises "Captures matching any pattern are
    // dropped" — so a UserRegex-matched clip must never reach SQLite,
    // not even with a redacted body. Regression for the original
    // behaviour where UserRegex classified as Private and the raw
    // text was persisted as `entry.content`.
    let clipboard = Arc::new(MemoryClipboard::new());
    let store = SqliteStore::open_memory().expect("memory store");
    let settings = AppSettings {
        regex_denylist: vec![r"INTERNAL-\d+".to_owned()],
        ..AppSettings::default()
    };
    let mut loop_ = loop_for(clipboard.clone(), store.clone(), settings);
    clipboard
        .write_text("ticket INTERNAL-123 must stay local")
        .await
        .expect("clipboard write");

    assert!(loop_.capture_once().await.unwrap().is_none());
    assert!(store.list_recent(10).await.unwrap().is_empty());
}

#[tokio::test]
async fn capture_once_blocks_secret_when_handling_is_block() {
    // SecretHandling::Block must drop Secret-tagged content entirely
    // (not just redact it). Regression for the original behaviour where
    // the secret_handling setting was ignored and every Secret payload
    // was persisted verbatim.
    let clipboard = Arc::new(MemoryClipboard::new());
    let store = SqliteStore::open_memory().expect("memory store");
    let settings = AppSettings {
        secret_handling: SecretHandling::Block,
        ..AppSettings::default()
    };
    let notices = Arc::new(std::sync::Mutex::new(Vec::<CaptureSkipNotice>::new()));
    let sink = Arc::clone(&notices);
    let mut loop_ = loop_for(clipboard.clone(), store.clone(), settings)
        .with_capture_skip_notifier(Arc::new(move |notice| {
            sink.lock().unwrap().push(notice);
        }));
    loop_.dedup.pristine = false;
    clipboard
        .write_text("token = ghp_abcdefghijklmnopqrstuvwxyz123456")
        .await
        .expect("clipboard write");

    assert!(loop_.capture_once().await.unwrap().is_none());
    assert!(store.list_recent(10).await.unwrap().is_empty());
    let notices = notices.lock().unwrap();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].kind, CaptureSkipKind::SecretBlocked);
    assert!(notices[0].reasons.contains(&"api_key_pattern"));
}

#[tokio::test]
async fn capture_once_blocks_secret_when_sensitive_capture_block_is_enabled() {
    let clipboard = Arc::new(MemoryClipboard::new());
    let store = SqliteStore::open_memory().expect("memory store");
    let settings = AppSettings {
        block_sensitive_captures: true,
        secret_handling: SecretHandling::StoreFull,
        ..AppSettings::default()
    };
    let mut loop_ = loop_for(clipboard.clone(), store.clone(), settings);
    clipboard
        .write_text("token = ghp_abcdefghijklmnopqrstuvwxyz123456")
        .await
        .expect("clipboard write");

    assert!(loop_.capture_once().await.unwrap().is_none());
    assert!(store.list_recent(10).await.unwrap().is_empty());
}

#[tokio::test]
async fn capture_once_redacts_secret_by_default() {
    // The default SecretHandling::StoreRedacted has to land a row whose
    // durable body is the redacted form. An exported DB must never
    // expose the raw token.
    let clipboard = Arc::new(MemoryClipboard::new());
    let store = SqliteStore::open_memory().expect("memory store");
    let mut loop_ = loop_for(clipboard.clone(), store.clone(), AppSettings::default());
    loop_.dedup.pristine = false;
    // Wrap the token in residual prose so redaction leaves surrounding text:
    // the entry stays information-bearing and exercises the redact-AND-persist
    // path (a token-only body now fully redacts and is dropped instead).
    clipboard
        .write_text("deploy with token = ghp_abcdefghijklmnopqrstuvwxyz123456 then restart")
        .await
        .expect("clipboard write");

    let id = loop_
        .capture_once()
        .await
        .unwrap()
        .expect("redacted secret should be persisted");
    let stored = store.get(id).await.unwrap().expect("stored row");
    assert_eq!(stored.sensitivity, Sensitivity::Secret);
    let body = stored.plain_text().expect("body").to_owned();
    assert!(
        !body.contains("ghp_abcdefghijklmnopqrstuvwxyz123456"),
        "default secret_handling must not store the raw token: {body:?}",
    );
    assert!(body.contains("[REDACTED]"));
    // The residual prose around the secret must survive the scrub.
    assert!(body.contains("deploy with"), "residue lost: {body:?}");
    assert!(body.contains("then restart"), "residue lost: {body:?}");
}

#[tokio::test]
async fn capture_once_keeps_secret_full_when_opted_in() {
    let clipboard = Arc::new(MemoryClipboard::new());
    let store = SqliteStore::open_memory().expect("memory store");
    let settings = AppSettings {
        secret_handling: SecretHandling::StoreFull,
        ..AppSettings::default()
    };
    let mut loop_ = loop_for(clipboard.clone(), store.clone(), settings);
    loop_.dedup.pristine = false;
    clipboard
        .write_text("token = ghp_abcdefghijklmnopqrstuvwxyz123456")
        .await
        .expect("clipboard write");

    let id = loop_.capture_once().await.unwrap().expect("entry id");
    let stored = store.get(id).await.unwrap().expect("stored row");
    assert_eq!(
        stored.plain_text(),
        Some("token = ghp_abcdefghijklmnopqrstuvwxyz123456"),
    );
    // Even with the raw body retained, the search preview must still be
    // the redacted form so UI surfaces never leak the secret.
    assert!(stored.search.preview.contains("[REDACTED]"));
}

#[tokio::test]
async fn capture_once_drops_fully_redacted_secret_and_notifies() {
    // A bare token body redacts to nothing but `[REDACTED]`, so under the
    // default `StoreRedacted` it is refused persistence entirely. The drop
    // must audit `secret_redacted_dropped` and fire the capture-skip notifier
    // so a UI shell can tell the user their copy was not stored.
    let clipboard = Arc::new(MemoryClipboard::new());
    let store = SqliteStore::open_memory().expect("memory store");
    let notices = Arc::new(std::sync::Mutex::new(Vec::<CaptureSkipNotice>::new()));
    let sink = Arc::clone(&notices);
    let mut loop_ = loop_for(clipboard.clone(), store.clone(), AppSettings::default())
        .with_capture_skip_notifier(Arc::new(move |notice| {
            sink.lock().unwrap().push(notice);
        }));
    loop_.dedup.pristine = false;
    clipboard
        .write_text("ghp_abcdefghijklmnopqrstuvwxyz123456")
        .await
        .expect("clipboard write");

    assert!(loop_.capture_once().await.unwrap().is_none());
    assert!(store.list_recent(10).await.unwrap().is_empty());
    assert_eq!(
        store
            .audit_event_count("secret_redacted_dropped")
            .await
            .unwrap(),
        1,
    );
    let notices = notices.lock().unwrap();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].kind, CaptureSkipKind::SecretRedactedDropped);
    assert_eq!(notices[0].reasons, vec!["api_key_pattern"]);
}

#[tokio::test]
async fn capture_once_persists_otp_body_as_public_when_otp_detection_off() {
    // With `otp_detection` disabled the digit-only heuristic is skipped, so a
    // 6-digit body classifies Public and persists with its raw body — the gate
    // must hold end-to-end through the real capture pipeline.
    let clipboard = Arc::new(MemoryClipboard::new());
    let store = SqliteStore::open_memory().expect("memory store");
    let settings = AppSettings {
        otp_detection: false,
        ..AppSettings::default()
    };
    let mut loop_ = loop_for(clipboard.clone(), store.clone(), settings);
    loop_.dedup.pristine = false;
    clipboard
        .write_text("482915")
        .await
        .expect("clipboard write");

    let id = loop_
        .capture_once()
        .await
        .unwrap()
        .expect("otp body persists when detection is off");
    let stored = store.get(id).await.unwrap().expect("stored row");
    assert_eq!(stored.sensitivity, Sensitivity::Public);
    assert_eq!(stored.plain_text(), Some("482915"));
}
