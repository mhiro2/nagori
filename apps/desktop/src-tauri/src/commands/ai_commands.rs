//! AI action commands (quick actions, streaming actions, availability),
//! the semantic-index status/rebuild, and saving an AI result as an entry.

use futures::StreamExt;
use nagori_core::{AiActionId, AiEvent, AiRequestOptions, AppError, QuickActionId, RequestId};
use tauri::State;
use tauri::ipc::Channel;

use crate::dto::{AiActionResultDto, AiAvailabilityDto, EntryDto, SemanticIndexStatusDto};
use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

use super::parse_entry_id;

#[tauri::command]
pub async fn run_quick_action(
    state: State<'_, AppState>,
    action: QuickActionId,
    entry_id: String,
) -> CommandResult<AiActionResultDto> {
    let id = parse_entry_id(&entry_id)?;
    let output = state.runtime.run_quick_action(id, action).await?;
    Ok(output.into())
}

/// Point-in-time AI availability so the palette can gate the AI actions.
#[tauri::command]
pub async fn get_ai_availability(state: State<'_, AppState>) -> CommandResult<AiAvailabilityDto> {
    let report = state.runtime.ai_availability().await?;
    Ok(report.into())
}

/// Current state of the on-device semantic index (state + indexed/pending/total
/// counts) for the AI settings tab.
#[tauri::command]
pub async fn get_semantic_index_status(
    state: State<'_, AppState>,
) -> CommandResult<SemanticIndexStatusDto> {
    let status = state.runtime.semantic_index_status().await?;
    Ok(status.into())
}

/// Requests a full rebuild of the semantic index: the background worker clears
/// the stored vectors and re-embeds the whole corpus on its next pass.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)]
pub fn rebuild_semantic_index(state: State<'_, AppState>) {
    state.runtime.rebuild_semantic_index();
}

/// Kinds of the messages a streaming AI run sends on its channel, each
/// `{ kind, payload }` with a request-scoped `payload.requestId`. Keep the
/// literals in lockstep with `AiStreamEvent` in `lib/commands.ts`.
pub(crate) const AI_DELTA: &str = "delta";
pub(crate) const AI_REPLACE: &str = "replace";
pub(crate) const AI_DONE: &str = "done";
pub(crate) const AI_CANCELLED: &str = "cancelled";
pub(crate) const AI_ERROR: &str = "error";

/// Starts a streaming AI action. `target_language` is the BCP-47 tag to
/// translate into. Returns the request id immediately; the run's
/// messages arrive on `on_event`, and the run can be cancelled with
/// [`cancel_ai_action`].
///
/// The messages carry the generated text, so they travel on the caller's own
/// IPC channel rather than as app events: an event, even one sent to a single
/// label, reaches any webview listening without a target (the settings and
/// permissions windows included), while a channel answers only the invoke
/// that created it.
#[tauri::command]
pub async fn start_ai_action(
    state: State<'_, AppState>,
    action: AiActionId,
    entry_id: String,
    target_language: Option<String>,
    on_event: Channel<serde_json::Value>,
) -> CommandResult<String> {
    let id = parse_entry_id(&entry_id)?;
    let run = state
        .runtime
        .start_ai_action(
            id,
            action,
            AiRequestOptions {
                target_language,
                ..AiRequestOptions::default()
            },
        )
        .await?;
    let request_id_str = run.request_id.to_string();
    let emit = move |kind: &str, payload: serde_json::Value| {
        let _ = on_event.send(serde_json::json!({ "kind": kind, "payload": payload }));
    };
    let id_for_task = request_id_str.clone();
    tauri::async_runtime::spawn(async move {
        drive_ai_stream(emit, id_for_task, run.events).await;
    });
    Ok(request_id_str)
}

/// Cancels an in-flight streaming AI action by request id.
#[tauri::command]
pub async fn cancel_ai_action(state: State<'_, AppState>, request_id: String) -> CommandResult<()> {
    let parsed = request_id
        .parse::<RequestId>()
        .map_err(|err| AppError::InvalidInput(format!("invalid request id: {err}")))?;
    let _ = state.runtime.cancel_ai_action(parsed);
    Ok(())
}

/// Flush threshold for coalesced deltas: emit once the pending buffer reaches
/// this many characters (or hits a boundary / the 50 ms timer below).
const AI_DELTA_FLUSH_CHARS: usize = 64;
/// Maximum time a delta is held before flushing, so slow streams still feel live.
const AI_DELTA_FLUSH_MS: u64 = 50;

/// Drives one AI event stream, coalescing deltas and handing every event to
/// `emit` as a `(kind, payload)` message for the caller's channel. Dropping the stream (on a terminal
/// event) releases the runtime's request guard, which cancels the run.
async fn drive_ai_stream(
    emit: impl Fn(&str, serde_json::Value) + Send + Sync,
    request_id: String,
    mut events: nagori_ai::AiEventStream,
) {
    let mut pending = String::new();
    let mut pending_seq: Option<u64> = None;

    let flush = |seq: Option<u64>, text: &str| {
        if let Some(seq) = seq {
            emit(
                AI_DELTA,
                serde_json::json!({ "requestId": request_id, "seq": seq, "text": text }),
            );
        }
    };

    loop {
        // Hold a pending delta no longer than the flush timer so slow streams
        // still render incrementally; flush immediately once it's non-empty.
        let next = if pending.is_empty() {
            events.next().await
        } else {
            let timer = std::time::Duration::from_millis(AI_DELTA_FLUSH_MS);
            let Ok(item) = tokio::time::timeout(timer, events.next()).await else {
                // Timer elapsed: flush the buffered delta and keep reading.
                flush(pending_seq.take(), &pending);
                pending.clear();
                continue;
            };
            item
        };

        match next {
            None => break,
            Some(Ok(AiEvent::Delta { seq, text })) => {
                if pending_seq.is_none() {
                    pending_seq = Some(seq);
                }
                pending.push_str(&text);
                let boundary = pending
                    .chars()
                    .next_back()
                    .is_some_and(|ch| matches!(ch, '\n' | '。' | '.' | '!' | '?' | '！' | '？'));
                if pending.chars().count() >= AI_DELTA_FLUSH_CHARS || boundary {
                    flush(pending_seq.take(), &pending);
                    pending.clear();
                }
            }
            Some(Ok(AiEvent::Replace { seq, text })) => {
                // A snapshot reset supersedes any buffered append.
                pending.clear();
                pending_seq = None;
                emit(
                    AI_REPLACE,
                    serde_json::json!({ "requestId": request_id, "seq": seq, "text": text }),
                );
            }
            Some(Ok(AiEvent::Done {
                final_text,
                created_entry,
                warnings,
            })) => {
                if !pending.is_empty() {
                    flush(pending_seq.take(), &pending);
                    pending.clear();
                }
                emit(
                    AI_DONE,
                    serde_json::json!({
                        "requestId": request_id,
                        "finalText": final_text,
                        "createdEntryId": created_entry.map(|id| id.to_string()),
                        "warnings": warnings,
                    }),
                );
                break;
            }
            Some(Ok(AiEvent::Cancelled)) => {
                emit(AI_CANCELLED, serde_json::json!({ "requestId": request_id }));
                break;
            }
            Some(Err(err)) => {
                emit(
                    AI_ERROR,
                    serde_json::json!({
                        "requestId": request_id,
                        "code": err.code,
                        "message": err.message,
                        "remediation": err.remediation.map(|rem| rem.i18n_key),
                    }),
                );
                break;
            }
        }
    }
}

/// Save AI action output as a brand-new clipboard entry. The action menu
/// uses this so users can promote a generated draft into the history.
#[tauri::command]
pub async fn save_ai_result(state: State<'_, AppState>, text: String) -> CommandResult<EntryDto> {
    if text.is_empty() {
        return Err(CommandError::invalid_input("empty AI result"));
    }
    let id = state.runtime.add_text(text).await?;
    let entry = state
        .runtime
        .get_entry(id)
        .await?
        .ok_or(AppError::NotFound)?;
    Ok(super::entry_commands::entry_dto_for_default_output(&state.runtime, entry).await?)
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use futures::StreamExt;
    use nagori_core::AiEvent;

    use super::{AI_DELTA, AI_DONE, drive_ai_stream};

    #[tokio::test]
    async fn every_stream_event_goes_through_the_requester_sink() {
        // `start_ai_action` binds the sink to the caller's channel; nothing on
        // the stream may bypass it with a broadcast.
        let events = futures::stream::iter(vec![
            Ok(AiEvent::Delta {
                seq: 0,
                text: "draft.".to_owned(),
            }),
            Ok(AiEvent::Done {
                final_text: "draft.".to_owned(),
                created_entry: None,
                warnings: Vec::new(),
            }),
        ])
        .boxed();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = {
            let seen = Arc::clone(&seen);
            move |event: &str, payload: serde_json::Value| {
                seen.lock().unwrap().push((event.to_owned(), payload));
            }
        };

        drive_ai_stream(sink, "req".to_owned(), events).await;

        let seen = seen.lock().unwrap();
        let names: Vec<&str> = seen.iter().map(|(event, _)| event.as_str()).collect();
        assert_eq!(names, vec![AI_DELTA, AI_DONE]);
        assert!(
            seen.iter()
                .all(|(_, payload)| payload["requestId"] == "req")
        );
    }
}
