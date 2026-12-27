//! Which backend capability family runs each AI action.
//!
//! Neither the UI nor the daemon encodes the dispatch: the daemon asks here
//! which concurrency permit an action needs, and the engine which backend to
//! hand it to. Whether that backend is wired on this platform is the engine's
//! answer, not this table's.

use nagori_core::AiActionId;

/// Which backend capability family handles an action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackendKind {
    TextGeneration,
    Translation,
}

/// Resolves the backend family for `action`.
#[must_use]
pub const fn resolve_backend(action: AiActionId) -> BackendKind {
    match action {
        AiActionId::Translate => BackendKind::Translation,
        AiActionId::Summarize
        | AiActionId::Rewrite
        | AiActionId::FormatMarkdown
        | AiActionId::ExtractTasks
        | AiActionId::ExplainCode => BackendKind::TextGeneration,
    }
}
