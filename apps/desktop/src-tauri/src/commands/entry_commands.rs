//! Entry browsing and mutation commands: search, recent/pinned listing,
//! get/add/copy, delete/purge, clear-history, and pin.

use std::time::{Duration, Instant};

use nagori_core::{
    AppError, ClipboardEntry, ContentKind, EntryLabel, EntryRepository, SearchQuery, SearchResult,
    build_file_summary, is_text_safe_for_default_output,
};
use nagori_daemon::{NagoriRuntime, SearchPage};
use nagori_search::normalize_text;
use tauri::State;

use crate::dto::{
    EditableEntryTextDto, EntryDto, EntryLabelDto, FileSummaryDto, SearchCursorDto, SearchPageDto,
    SearchRequestDto, SearchResponseDto, SearchResultDto,
};
use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

use super::{parse_entry_id, purge_preview_temp_dir, remove_preview_temp_files_for};

const DEFAULT_SEARCH_LIMIT: usize = 50;
const DEFAULT_RECENT_LIMIT: usize = 50;
const MAX_COMMAND_LIMIT: usize = 200;

/// Run a palette search. A request carrying a `request_id` registers as the
/// in-flight search, so `cancel_search` can abort it once a newer keystroke
/// queues behind it; dropping the search future interrupts the `SQLite` work
/// it is waiting on. Such a search replaces the list on screen, so the order
/// kept for reading further pages of that list goes with it. One without an id
/// only reads the first page of the listed search again and leaves it.
#[tauri::command]
pub async fn search_clipboard(
    state: State<'_, AppState>,
    request: SearchRequestDto,
) -> CommandResult<SearchResponseDto> {
    let Some(request_id) = request.request_id else {
        return run_search(&state, request).await;
    };
    state.runtime.close_search_session();
    let registration = state.inflight_search.register(request_id);
    tokio::select! {
        biased;
        () = registration.token().cancelled() => Err(CommandError::cancelled()),
        response = run_search(&state, request) => response,
    }
}

/// Continue a search past the rows the palette already lists (`listed`), up to
/// `count` of them. The page's `next` cursor leads to the one after it through
/// [`search_next`].
#[tauri::command]
pub async fn search_rest(
    state: State<'_, AppState>,
    request: SearchRequestDto,
    listed: Vec<String>,
    count: usize,
) -> CommandResult<SearchPageDto> {
    let listed = parse_entry_ids(&listed)?;
    let page = state
        .runtime
        .search_rest(search_query(request), &listed, page_size(count))
        .await?;
    page_dto(&state, page).await
}

/// The page of the current search session that starts at `cursor`. Fails with
/// `not_found` once that session was replaced or the palette closed.
#[tauri::command]
pub async fn search_next(
    state: State<'_, AppState>,
    cursor: SearchCursorDto,
    count: usize,
) -> CommandResult<SearchPageDto> {
    let page = state
        .runtime
        .search_next(cursor.into(), page_size(count))
        .await?;
    page_dto(&state, page).await
}

/// The rows of `ids` as they are now, for a list already showing `request`.
/// Entries that are gone or no longer pass its filters are left out.
#[tauri::command]
pub async fn refresh_search_rows(
    state: State<'_, AppState>,
    request: SearchRequestDto,
    ids: Vec<String>,
) -> CommandResult<Vec<SearchResultDto>> {
    if ids.len() > MAX_COMMAND_LIMIT {
        return Err(CommandError::invalid_input(format!(
            "cannot refresh {} rows at once (limit {MAX_COMMAND_LIMIT})",
            ids.len(),
        )));
    }
    let ids = parse_entry_ids(&ids)?;
    let rows = state
        .runtime
        .search_rows(&search_query(request), &ids)
        .await?;
    result_rows(&state, rows).await
}

fn page_size(count: usize) -> usize {
    count.clamp(1, MAX_COMMAND_LIMIT)
}

async fn page_dto(state: &AppState, page: SearchPage) -> CommandResult<SearchPageDto> {
    Ok(SearchPageDto {
        results: result_rows(state, page.results).await?,
        next: page.next.map(Into::into),
        truncated: page.truncated,
    })
}

/// Abort the palette search tagged `request_id`, including one whose
/// `search_clipboard` call has not registered yet. A cancel for a search that
/// already finished never reaches the request that replaced it.
#[allow(clippy::needless_pass_by_value)]
#[tauri::command]
pub fn cancel_search(state: State<'_, AppState>, request_id: u64) {
    state.inflight_search.cancel(request_id);
}

fn search_query(request: SearchRequestDto) -> SearchQuery {
    let limit = request
        .limit
        .unwrap_or(DEFAULT_SEARCH_LIMIT)
        .clamp(1, MAX_COMMAND_LIMIT);
    let mut query = SearchQuery::new(&request.query, normalize_text(&request.query), limit);
    if let Some(mode) = request.mode {
        query.mode = mode;
    }
    if let Some(filters) = request.filters {
        query.filters = filters.into();
    }
    query.pinned_section = request.pinned_section;
    query
}

async fn run_search(
    state: &AppState,
    request: SearchRequestDto,
) -> CommandResult<SearchResponseDto> {
    let query = search_query(request);
    let started = Instant::now();
    let results = state.runtime.search(query).await?;
    let search_elapsed = started.elapsed();
    let total_candidates = results.len();
    let summary_started = Instant::now();
    let results = result_rows(state, results).await?;
    let summary_elapsed = summary_started.elapsed();

    let search_elapsed_ms = millis_u64(search_elapsed);
    let summary_elapsed_ms = millis_u64(summary_elapsed);
    let total_elapsed_ms = millis_u64(started.elapsed());
    // Breakdown for diagnosing whether the search pipeline or summary
    // hydration dominates a slow query (vs. the single total the UI shows).
    tracing::debug!(
        search_ms = search_elapsed_ms,
        summary_ms = summary_elapsed_ms,
        total_ms = total_elapsed_ms,
        candidates = total_candidates,
        "search_clipboard_elapsed"
    );

    Ok(SearchResponseDto {
        results,
        total_candidates,
        search_elapsed_ms,
        summary_elapsed_ms,
        total_elapsed_ms,
    })
}

/// Shape search results into the rows the palette shows.
async fn result_rows(
    state: &AppState,
    results: Vec<SearchResult>,
) -> CommandResult<Vec<SearchResultDto>> {
    let ids: Vec<_> = results.iter().map(|r| r.entry_id).collect();

    // Hydrate both projections the result rows need (representation summaries
    // and basename-first file summaries). They read different tables, so they
    // run side by side on separate pooled connections, and the file lookup only
    // covers `FileList` rows — a page without any skips it.
    // `list_file_path_sets` gates on the canonical row sensitivity and only
    // returns `FileList` paths, so the home-folding builder below never sees a
    // sensitive path.
    let store = state.runtime.store();
    let file_ids: Vec<_> = results
        .iter()
        .filter(|r| r.content_kind == ContentKind::FileList)
        .map(|r| r.entry_id)
        .collect();
    let (summaries, file_path_sets) = tokio::try_join!(
        store.list_representation_summaries(&ids),
        store.list_file_path_sets(&file_ids),
    )?;

    // The current user's home directory folds to `~` in location labels. Pure
    // display shortening (resolved once for the whole batch), never a privacy
    // boundary — the gate above already kept sensitive paths out entirely.
    let home = dirs::home_dir().map(|path| path.to_string_lossy().into_owned());

    Ok(results
        .into_iter()
        .map(|result| {
            let entry_id = result.entry_id;
            let reps = summaries.get(&entry_id).map_or(&[][..], Vec::as_slice);
            let file_summary = file_path_sets
                .get(&entry_id)
                .and_then(|paths| build_file_summary(paths, home.as_deref()))
                .map(FileSummaryDto::from);
            SearchResultDto::from(result)
                .with_representation_summaries(reps)
                .with_file_summary(file_summary)
        })
        .collect())
}

/// Saturating conversion of a `Duration` to whole milliseconds, so a wildly
/// long search can't panic the command on the `u128 -> u64` narrowing.
fn millis_u64(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// Upper bound on the source-app list. Far above the number of apps anyone
/// copies from, so the cap only guards against a pathological history.
const SOURCE_APP_LIMIT: usize = 200;

/// Every app the live history was copied from, most recently seen first. The
/// palette's source-app filter offers these, so switching apps does not depend
/// on which rows the current result page holds.
#[tauri::command]
pub async fn list_source_apps(state: State<'_, AppState>) -> CommandResult<Vec<String>> {
    Ok(state
        .runtime
        .store()
        .list_source_apps(SOURCE_APP_LIMIT)
        .await?)
}

#[tauri::command]
pub async fn list_recent_entries(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> CommandResult<Vec<EntryDto>> {
    let limit = limit
        .unwrap_or(DEFAULT_RECENT_LIMIT)
        .clamp(1, MAX_COMMAND_LIMIT);
    let entries = state.runtime.list_recent(limit).await?;
    let ids: Vec<_> = entries.iter().map(|e| e.id).collect();
    let summaries = state
        .runtime
        .store()
        .list_representation_summaries(&ids)
        .await?;
    let dtos = entries
        .into_iter()
        .map(|entry| {
            let entry_id = entry.id;
            let reps = summaries.get(&entry_id).map_or(&[][..], Vec::as_slice);
            EntryDto::from_entry(entry, false).with_representation_summaries(reps)
        })
        .collect();
    Ok(dtos)
}

#[tauri::command]
pub async fn list_pinned_entries(state: State<'_, AppState>) -> CommandResult<Vec<EntryDto>> {
    let entries = state.runtime.list_pinned().await?;
    let ids: Vec<_> = entries.iter().map(|e| e.id).collect();
    let summaries = state
        .runtime
        .store()
        .list_representation_summaries(&ids)
        .await?;
    let dtos = entries
        .into_iter()
        .map(|entry| {
            let entry_id = entry.id;
            let reps = summaries.get(&entry_id).map_or(&[][..], Vec::as_slice);
            EntryDto::from_entry(entry, false).with_representation_summaries(reps)
        })
        .collect();
    Ok(dtos)
}

#[tauri::command]
pub async fn get_entry(state: State<'_, AppState>, id: String) -> CommandResult<Option<EntryDto>> {
    let entry_id = parse_entry_id(&id)?;
    let entry = state.runtime.get_entry(entry_id).await?;
    let Some(entry) = entry else {
        return Ok(None);
    };
    Ok(Some(
        entry_dto_for_default_output(&state.runtime, entry).await?,
    ))
}

#[tauri::command]
pub async fn copy_entry(state: State<'_, AppState>, id: String) -> CommandResult<()> {
    let entry_id = parse_entry_id(&id)?;
    state.runtime.copy_entry(entry_id).await?;
    Ok(())
}

#[tauri::command]
pub async fn add_entry(state: State<'_, AppState>, text: String) -> CommandResult<EntryDto> {
    let id = state.runtime.add_text(text).await?;
    let entry = state
        .runtime
        .get_entry(id)
        .await?
        .ok_or(AppError::NotFound)?;
    Ok(entry_dto_for_default_output(&state.runtime, entry).await?)
}

/// Project one entry for the renderer's default (non-copy) response shape:
/// the body is included only when the entry's sensitivity allows default
/// output, so a Private / Secret / Blocked body never rides along with a
/// `get_entry` or an add-style command's echo.
pub(crate) async fn entry_dto_for_default_output(
    runtime: &NagoriRuntime,
    entry: ClipboardEntry,
) -> nagori_core::Result<EntryDto> {
    let include_text = is_text_safe_for_default_output(entry.sensitivity);
    let entry_id = entry.id;
    let summaries = runtime
        .store()
        .list_representation_summaries(&[entry_id])
        .await?;
    let reps = summaries.get(&entry_id).map_or(&[][..], Vec::as_slice);
    Ok(EntryDto::from_entry(entry, include_text).with_representation_summaries(reps))
}

#[tauri::command]
pub async fn delete_entry(state: State<'_, AppState>, id: String) -> CommandResult<()> {
    let entry_id = parse_entry_id(&id)?;
    match state.runtime.delete_entry(entry_id).await {
        Ok(()) => {
            state.clear_last_pasted_if(entry_id);
            // Drop the plaintext Quick Look temp file (if the entry was
            // previewed) so it does not outlive the now-deleted history row.
            remove_preview_temp_files_for(entry_id);
            Ok(())
        }
        // The row was already gone (retention / another delete raced us), but
        // its plaintext preview temp file may still be on disk — drop it for
        // the same reason as the Ok path, matching `delete_entries`' NotFound
        // handling. Still surface NotFound so the frontend reconciles its list.
        Err(AppError::NotFound) => {
            state.clear_last_pasted_if(entry_id);
            remove_preview_temp_files_for(entry_id);
            Err(AppError::NotFound.into())
        }
        Err(err) => Err(err.into()),
    }
}

/// Bulk-delete a list of entries. Used by the palette's multi-select mode
/// so users can select rows with Shift/Cmd-click and discard them in one
/// sweep instead of issuing N round-trips.
///
/// Every id is parsed and the count checked before anything is deleted, and
/// the delete itself is one transaction: a malformed id or a storage failure
/// leaves every selected row in place instead of committing the ones before
/// it. Ids already gone (swept by retention or another delete) are skipped —
/// the user's intent of "make this gone" is already satisfied. Plaintext
/// Quick Look temp files are removed only after the delete commits. Returns
/// the number of rows that left the history; the frontend reconciles against
/// `list_recent` after the call.
#[tauri::command]
pub async fn delete_entries(state: State<'_, AppState>, ids: Vec<String>) -> CommandResult<usize> {
    let entry_ids = parse_bulk_entry_ids(&ids)?;
    let deleted = state.runtime.delete_entries(entry_ids.clone()).await?;
    for entry_id in entry_ids {
        state.clear_last_pasted_if(entry_id);
        remove_preview_temp_files_for(entry_id);
    }
    Ok(deleted.len())
}

/// Parse a bulk-delete request in full before any row is touched.
fn parse_bulk_entry_ids(ids: &[String]) -> Result<Vec<nagori_core::EntryId>, CommandError> {
    if ids.len() > nagori_storage::MAX_BULK_DELETE {
        return Err(CommandError::invalid_input(format!(
            "cannot delete {} entries at once (limit {})",
            ids.len(),
            nagori_storage::MAX_BULK_DELETE
        )));
    }
    parse_entry_ids(ids)
}

fn parse_entry_ids(ids: &[String]) -> Result<Vec<nagori_core::EntryId>, CommandError> {
    ids.iter().map(|id| parse_entry_id(id)).collect()
}

/// Physically purge rows that were previously hidden by per-entry delete.
/// Normal delete may leave a tombstone until maintenance; this command gives
/// the Settings window an explicit "reclaim now" control.
#[tauri::command]
pub async fn purge_deleted_entries(state: State<'_, AppState>) -> CommandResult<usize> {
    let purged = state.runtime.purge_deleted_entries().await?;
    purge_preview_temp_dir();
    Ok(purged)
}

/// Soft-delete every non-pinned entry. Surfaced through both the secondary
/// "Clear history" hotkey and the palette's multi-select bulk-clear. Pinned
/// entries are intentionally preserved.
#[tauri::command]
pub async fn clear_history(state: State<'_, AppState>) -> CommandResult<usize> {
    Ok(clear_non_pinned_and_previews(&state).await?)
}

/// Clear the history, drop the tracked last-pasted pointer, and wipe the
/// plaintext Quick Look preview cache. Returns the count that left the palette.
///
/// Every clear goes through the `clear_history` command (the tray item opens
/// the palette's confirmation, which calls it), so no path can skip the
/// preview-cache purge and leave a cleared `Public` body in `/tmp`.
/// Dropping the last-pasted pointer keeps a later repaste from resolving an
/// evicted id; the cache purge may also drop a pinned entry's temp file, but
/// that file regenerates on the next preview, so the purge is lossless.
///
/// The entries are hidden synchronously and reclaimed in the background (see
/// [`NagoriRuntime::clear_history`]), so this returns in milliseconds even on a
/// 100k history and the caller's palette refresh shows an empty list right
/// away.
async fn clear_non_pinned_and_previews(state: &AppState) -> Result<usize, AppError> {
    let purged = state.runtime.clear_history().await?;
    state.clear_last_pasted();
    purge_preview_temp_dir();
    Ok(purged)
}

#[tauri::command]
pub async fn pin_entry(state: State<'_, AppState>, id: String, pinned: bool) -> CommandResult<()> {
    let entry_id = parse_entry_id(&id)?;
    state.runtime.pin_entry(entry_id, pinned).await?;
    Ok(())
}

/// The user-given name and aliases of an entry, for the palette's name
/// editor. `None` when the entry has no name.
#[tauri::command]
pub async fn get_entry_label(
    state: State<'_, AppState>,
    id: String,
) -> CommandResult<Option<EntryLabelDto>> {
    let entry_id = parse_entry_id(&id)?;
    Ok(state
        .runtime
        .get_entry_label(entry_id)
        .await?
        .map(EntryLabelDto::from))
}

/// Name an entry (which also pins it), or clear its name with `name: None`.
#[tauri::command]
pub async fn set_entry_label(
    state: State<'_, AppState>,
    id: String,
    name: Option<String>,
    aliases: Vec<String>,
) -> CommandResult<()> {
    let entry_id = parse_entry_id(&id)?;
    let label = name
        .map(|name| EntryLabel::new(&name, &aliases))
        .transpose()?;
    state.runtime.set_entry_label(entry_id, label).await?;
    Ok(())
}

/// The full body of a text entry for the inspector's editor, with the content
/// hash `update_entry_text` wants back. Refused for masked and non-text
/// entries, like `update_entry_text`.
#[tauri::command]
pub async fn get_editable_entry_text(
    state: State<'_, AppState>,
    id: String,
) -> CommandResult<EditableEntryTextDto> {
    let entry_id = parse_entry_id(&id)?;
    Ok(state.runtime.editable_entry_text(entry_id).await?.into())
}

/// Replace a text entry's stored body with an edited one (the "update the
/// saved item" path; pasting an edited copy once goes through
/// `paste_text_from_palette` and stores nothing). `content_hash` names the body
/// the edit started from; the entry is left alone if it holds another by now.
/// Returns the hash of the new body.
#[tauri::command]
pub async fn update_entry_text(
    state: State<'_, AppState>,
    id: String,
    content_hash: String,
    text: String,
) -> CommandResult<String> {
    let entry_id = parse_entry_id(&id)?;
    let updated = state
        .runtime
        .update_entry_text(entry_id, content_hash, text)
        .await?;
    // The Quick Look file still holds the old body.
    remove_preview_temp_files_for(entry_id);
    Ok(updated)
}

#[cfg(test)]
mod tests {
    use nagori_core::{EntryFactory, EntryRepository, Sensitivity};
    use nagori_daemon::NagoriRuntime;
    use nagori_storage::SqliteStore;

    use super::{entry_dto_for_default_output, parse_bulk_entry_ids};

    #[test]
    fn bulk_delete_ids_are_validated_before_any_delete() {
        let valid = nagori_core::EntryId::new().to_string();
        let err = parse_bulk_entry_ids(&[valid.clone(), "not-a-uuid".to_owned()])
            .expect_err("a malformed id rejects the whole request");
        assert_eq!(err.code, "invalid_input");

        let too_many = vec![valid; nagori_storage::MAX_BULK_DELETE + 1];
        let err = parse_bulk_entry_ids(&too_many).expect_err("over the limit");
        assert_eq!(err.code, "invalid_input");
    }

    #[tokio::test]
    async fn default_output_dto_carries_the_body_only_for_safe_sensitivities() {
        // `get_entry`, `add_entry` and `save_ai_result` all answer through
        // this projection, so it owns the "which bodies may reach the
        // renderer by default" table.
        let runtime = NagoriRuntime::builder(SqliteStore::open_memory().expect("memory store"))
            .build_for_test();
        for (sensitivity, exposed) in [
            (Sensitivity::Public, true),
            (Sensitivity::Unknown, true),
            (Sensitivity::Private, false),
            (Sensitivity::Secret, false),
            (Sensitivity::Blocked, false),
        ] {
            let body = format!("{sensitivity:?} body");
            let mut entry = EntryFactory::from_text(&body);
            entry.sensitivity = sensitivity;
            let id = runtime.store().insert(entry).await.expect("insert entry");
            let stored = runtime
                .get_entry(id)
                .await
                .expect("read entry")
                .expect("entry exists");

            let dto = entry_dto_for_default_output(&runtime, stored)
                .await
                .expect("project entry");

            assert_eq!(
                dto.text.as_deref(),
                exposed.then_some(body.as_str()),
                "{sensitivity:?}",
            );
        }
    }
}
