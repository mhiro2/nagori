use super::super::read::{CaptureAttempt, resolve_capture_attempts, settle};
use super::super::*;

use nagori_platform::CapturedSnapshot;

/// A `CapturedSnapshot` tagged by sequence so tests can assert *which*
/// attempt's snapshot the retry loop returned.
fn tagged(tag: &str) -> CapturedSnapshot {
    CapturedSnapshot::Oversized {
        sequence: ClipboardSequence::content_hash(tag),
        observed_bytes: 1,
        limit: 1,
    }
}

fn torn(tag: &str) -> CaptureAttempt {
    CaptureAttempt::Torn {
        sequence: ClipboardSequence::content_hash(tag),
    }
}

fn snapshot_tag(snapshot: &CapturedSnapshot) -> Option<ClipboardSequence> {
    match snapshot {
        CapturedSnapshot::Oversized { sequence, .. } => Some(sequence.clone()),
        _ => None,
    }
}

#[test]
fn settle_classifies_by_changecount_stability() {
    let a = ClipboardSequence::content_hash("a");
    let b = ClipboardSequence::content_hash("b");
    assert!(matches!(
        settle(&a, &a, tagged("x")),
        CaptureAttempt::Settled(_)
    ));
    assert!(matches!(
        settle(&a, &b, tagged("x")),
        CaptureAttempt::Torn { sequence } if sequence == b
    ));
}

#[test]
fn resolve_capture_attempts_returns_the_first_settled() {
    let mut calls = 0;
    let result = resolve_capture_attempts(3, std::time::Duration::ZERO, || {
        calls += 1;
        Ok(CaptureAttempt::Settled(tagged("settled")))
    })
    .expect("settled attempt");
    assert_eq!(calls, 1, "a settled first attempt stops immediately");
    assert_eq!(
        snapshot_tag(&result),
        Some(ClipboardSequence::content_hash("settled"))
    );
}

#[test]
fn resolve_capture_attempts_retries_past_torn_until_settled() {
    let mut calls = 0;
    let result = resolve_capture_attempts(3, std::time::Duration::ZERO, || {
        calls += 1;
        if calls < 3 {
            Ok(torn("torn"))
        } else {
            Ok(CaptureAttempt::Settled(tagged("settled")))
        }
    })
    .expect("eventually settles");
    assert_eq!(calls, 3, "retries through the torn attempts");
    assert_eq!(
        snapshot_tag(&result),
        Some(ClipboardSequence::content_hash("settled"))
    );
}

#[test]
fn resolve_capture_attempts_discards_the_last_torn_when_retries_exhaust() {
    let mut calls = 0;
    let result = resolve_capture_attempts(3, std::time::Duration::ZERO, || {
        calls += 1;
        Ok(torn(&format!("torn{calls}")))
    })
    .expect("a torn read is an outcome, not an error");
    assert_eq!(calls, 3, "every retry is consumed");
    // Nothing read is handed over, only the newest changeCount, whose clip the
    // capture loop still has to read.
    assert!(matches!(
        result,
        CapturedSnapshot::Torn { sequence } if sequence == ClipboardSequence::content_hash("torn3")
    ));
}

#[test]
fn resolve_capture_attempts_propagates_an_attempt_error() {
    let mut calls = 0;
    let result = resolve_capture_attempts(3, std::time::Duration::ZERO, || {
        calls += 1;
        Err(nagori_core::AppError::Platform("probe failed".to_owned()))
    });
    assert!(result.is_err(), "an attempt error aborts the loop");
    assert_eq!(calls, 1, "the error stops further retries");
}
