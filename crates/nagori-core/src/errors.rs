use thiserror::Error;

pub type Result<T> = std::result::Result<T, AppError>;

/// Boxed cause carried in `#[source]` chains. `Send + Sync` so an `AppError`
/// stays transferable across task boundaries.
pub type ErrorSource = Box<dyn std::error::Error + Send + Sync + 'static>;

#[derive(Debug, Error)]
pub enum AppError {
    /// Storage-layer failure. `source` preserves the originating typed error
    /// (`rusqlite::Error`, `serde_json::Error`, `std::io::Error`, …) so
    /// callers can walk the chain for root-cause classification instead of
    /// string-matching the formatted message. Construct via
    /// [`AppError::storage`] / [`AppError::storage_with`].
    #[error("storage error: {message}")]
    Storage {
        message: String,
        #[source]
        source: Option<ErrorSource>,
    },
    /// Search-layer failure; see [`AppError::Storage`] for the `source`
    /// contract. Construct via [`AppError::search`] / [`AppError::search_with`].
    #[error("search error: {message}")]
    Search {
        message: String,
        #[source]
        source: Option<ErrorSource>,
    },
    #[error("platform error: {0}")]
    Platform(String),
    #[error("permission error: {0}")]
    Permission(String),
    #[error("ai error: {0}")]
    Ai(String),
    #[error("policy error: {0}")]
    Policy(String),
    #[error("not found")]
    NotFound,
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("unsupported: {0}")]
    Unsupported(String),
    #[error("configuration error: {0}")]
    Configuration(String),
    /// An optimistic-concurrency check failed: the caller's snapshot was based
    /// on a stale revision and writing it would clobber a concurrent change.
    /// The caller is expected to refresh and retry rather than treat this as a
    /// hard failure. Used by the settings compare-and-swap save path.
    #[error("conflict: {0}")]
    Conflict(String),
    /// An entry picked for a combined copy is gone, turned sensitive or holds
    /// another body than when it was picked. Nothing was written; the caller
    /// refreshes its list and lets the user look again.
    #[error("a selected entry changed or is gone")]
    EntriesChanged,
    /// Auto-paste (synthetic Cmd/Ctrl+V) failed. Carries a classified
    /// [`PasteFailureReason`] alongside the diagnostic message so surfaces can
    /// render a targeted hint instead of a raw string. The clipboard write
    /// itself has already succeeded by the time this is raised, so callers keep
    /// the "copy succeeded — paste manually" framing — except for
    /// [`PasteFailureReason::ClipboardChanged`], where the clipboard no longer
    /// holds the copied entry and "paste manually" would tell the user to paste
    /// someone else's content; that one asks them to copy again.
    #[error("paste error: {message}")]
    Paste {
        reason: PasteFailureReason,
        message: String,
    },
}

impl AppError {
    /// Message-only [`AppError::Storage`], for failures whose context is
    /// already fully rendered in the message (overflow checks, invariant
    /// violations, …).
    pub fn storage(message: impl Into<String>) -> Self {
        Self::Storage {
            message: message.into(),
            source: None,
        }
    }

    /// [`AppError::Storage`] that keeps the originating typed error in the
    /// `#[source]` chain.
    pub fn storage_with(message: impl Into<String>, source: impl Into<ErrorSource>) -> Self {
        Self::Storage {
            message: message.into(),
            source: Some(source.into()),
        }
    }

    /// Message-only [`AppError::Search`]; see [`AppError::storage`].
    pub fn search(message: impl Into<String>) -> Self {
        Self::Search {
            message: message.into(),
            source: None,
        }
    }

    /// [`AppError::Search`] with a `#[source]` cause; see
    /// [`AppError::storage_with`].
    pub fn search_with(message: impl Into<String>, source: impl Into<ErrorSource>) -> Self {
        Self::Search {
            message: message.into(),
            source: Some(source.into()),
        }
    }
}

/// Why an auto-paste attempt failed.
///
/// Platform adapters tag the failures they raise (`AccessibilityMissing` on
/// macOS, `ToolMissing` / `Timeout` on Linux Wayland, …); the desktop command
/// layer adds `PreviousAppLost` for the focus-restore step that lives above
/// the platform adapter, and the daemon's clipboard coordinator adds
/// `ClipboardChanged` when the clip it published is no longer the one the OS
/// would paste. The variants map onto the same remediation surfaces
/// `nagori doctor` already reports (Accessibility permission, the `wtype`
/// external tool), so the UI hint and the doctor diagnostic stay consistent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PasteFailureReason {
    /// The OS grant that gates synthetic input is missing (macOS Accessibility).
    AccessibilityMissing,
    /// An external tool the platform shells out to for paste is not installed
    /// (Linux Wayland `wtype`).
    ToolMissing { tool: String },
    /// The paste tool / synthesis call ran but did not return in time.
    Timeout,
    /// Synthetic paste is not available on this platform or build at all.
    SynthUnsupported,
    /// The app the user copied from could not be re-focused before the
    /// synthesised keystroke, so the paste would have landed in Nagori itself.
    PreviousAppLost,
    /// The clipboard no longer holds the entry this paste published, so the
    /// keystroke would have pasted someone else's content into the target
    /// app. Raised when another publish or an external app's own copy lands
    /// between the copy-back and the synthesised keystroke; the copy itself
    /// already happened, so the user can re-copy and paste manually.
    ClipboardChanged,
    /// Auto-paste is allowed into the apps the user chose only (macOS 27.3
    /// *System & App Protection Override*), and the app in front is not one
    /// of them or could not be identified. Nothing was sent; the copy landed,
    /// so a manual paste works.
    TargetNotAllowed,
    /// Anything else — e.g. Windows `SendInput` rejected by UIPI, or an
    /// unexpected internal failure on the paste path.
    Unknown,
}

impl PasteFailureReason {
    /// Stable machine token surfaced to the frontend (camelCase to match the
    /// DTO convention) and reused as the i18n lookup key for the UI hint.
    #[must_use]
    pub const fn token(&self) -> &'static str {
        match self {
            Self::AccessibilityMissing => "accessibilityMissing",
            Self::ToolMissing { .. } => "toolMissing",
            Self::Timeout => "timeout",
            Self::SynthUnsupported => "synthUnsupported",
            Self::PreviousAppLost => "previousAppLost",
            Self::ClipboardChanged => "clipboardChanged",
            Self::TargetNotAllowed => "targetNotAllowed",
            Self::Unknown => "unknown",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paste_failure_reason_tokens_are_stable_camel_case() {
        // The frontend keys its i18n hint + StatusBar chip off these tokens,
        // so they are a wire contract: renaming one without updating the UI
        // silently drops the hint. `tool` rides alongside the token for
        // `ToolMissing`, so the token itself stays tool-agnostic.
        assert_eq!(
            PasteFailureReason::AccessibilityMissing.token(),
            "accessibilityMissing"
        );
        assert_eq!(
            PasteFailureReason::ToolMissing {
                tool: "wtype".to_owned()
            }
            .token(),
            "toolMissing"
        );
        assert_eq!(PasteFailureReason::Timeout.token(), "timeout");
        assert_eq!(
            PasteFailureReason::SynthUnsupported.token(),
            "synthUnsupported"
        );
        assert_eq!(
            PasteFailureReason::PreviousAppLost.token(),
            "previousAppLost"
        );
        assert_eq!(
            PasteFailureReason::ClipboardChanged.token(),
            "clipboardChanged"
        );
        assert_eq!(PasteFailureReason::Unknown.token(), "unknown");
    }
}
