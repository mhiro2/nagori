use nagori_core::{
    AppError, AppSettings, ClipboardEntry, EntryId, EntryRepository, IPC_RANK_REASON_BYTES,
    IPC_ROW_SCALAR_BYTES, IPC_SUMMARY_SCALAR_BYTES, MAX_DTO_LABEL_BYTES, MAX_DTO_LANGUAGE_BYTES,
    MAX_DTO_MIME_BYTES, MAX_DTO_REPRESENTATION_SUMMARIES, MAX_DTO_SOURCE_APP_NAME_BYTES,
    MAX_RESPONSE_TEXT_WIRE_BYTES, PREVIEW_MAX_CHARS, RepresentationSummary, Result, SearchQuery,
    is_text_safe_for_default_output, json_escaped_len, truncate_on_char_boundary,
};
use nagori_ipc::{
    AddEntryRequest, AiOutputDto, ClearRequest, ClearResponse, CopyEntryRequest,
    DeleteEntryRequest, DoctorPermission, DoctorReport, EntryDto, GetEntryRequest, HealthResponse,
    IpcError, IpcRequest, IpcResponse, ListPinnedRequest, ListRecentRequest, PasteEntryRequest,
    PinEntryRequest, RunAiActionRequest, RunQuickActionRequest, SearchRequest, SearchResponse,
    SearchResultDto, SettingsResponse, UpdateSettingsRequest,
};
use nagori_platform::PermissionCheckContext;
use nagori_search::normalize_text;
use std::collections::HashMap;
use std::time::Instant;
use time::OffsetDateTime;

use crate::runtime::{NagoriRuntime, elapsed_ms};

impl NagoriRuntime {
    pub async fn handle_ipc(&self, request: IpcRequest) -> IpcResponse {
        // Single observability point for every IPC request. We log only the
        // request *kind* (an enum discriminant, never the payload), the
        // outcome code, and the wall-clock cost — no entry text, query
        // string, or settings blob — so operators can spot slow or failing
        // request classes without the log capturing clipboard contents.
        let kind = request_kind(&request);
        let started = Instant::now();
        let result = self.handle_ipc_result(request).await;
        let result_code = match &result {
            Ok(_) => "ok",
            Err(err) => error_code(err),
        };
        tracing::debug!(
            request_kind = kind,
            result_code,
            elapsed_ms = elapsed_ms(started),
            "ipc_request"
        );
        match result {
            Ok(response) => response,
            Err(err) => IpcResponse::Error(IpcError {
                code: error_code(&err).to_owned(),
                message: err.to_string(),
                recoverable: !matches!(
                    err,
                    AppError::NotFound | AppError::Policy(_) | AppError::Configuration(_)
                ),
            }),
        }
    }

    #[allow(clippy::too_many_lines)]
    async fn handle_ipc_result(&self, request: IpcRequest) -> Result<IpcResponse> {
        if !self.with_settings(|settings| settings.cli_ipc_enabled)
            && !is_ipc_control_request(&request)
        {
            return Err(AppError::Permission(
                "CLI IPC is disabled in settings".to_owned(),
            ));
        }
        match request {
            IpcRequest::Search(SearchRequest { query, limit }) => {
                let results = self
                    .search(SearchQuery::new(&query, normalize_text(&query), limit))
                    .await?;
                let ids: Vec<_> = results.iter().map(|r| r.entry_id).collect();
                let summaries = self.store.list_representation_summaries(&ids).await?;
                let dtos = search_dtos_within_budget(results, &summaries);
                Ok(IpcResponse::Search(SearchResponse { results: dtos }))
            }
            IpcRequest::GetEntry(GetEntryRequest {
                id,
                include_sensitive,
            }) => {
                let entry = self.get_entry(id).await?.ok_or(AppError::NotFound)?;
                let include_text =
                    include_sensitive || is_text_safe_for_default_output(entry.sensitivity);
                Ok(IpcResponse::Entry(
                    self.hydrate_entry_dto(entry, include_text).await?,
                ))
            }
            IpcRequest::ListRecent(ListRecentRequest {
                limit,
                include_sensitive,
            }) => {
                let entries = self.list_recent(limit).await?;
                let dtos = self.hydrate_entry_dtos(entries, include_sensitive).await?;
                Ok(IpcResponse::Entries(dtos))
            }
            IpcRequest::ListPinned(ListPinnedRequest { include_sensitive }) => {
                let entries = self.list_pinned().await?;
                let dtos = self.hydrate_entry_dtos(entries, include_sensitive).await?;
                Ok(IpcResponse::Entries(dtos))
            }
            IpcRequest::AddEntry(AddEntryRequest { text }) => {
                let new = self.prepare_text_entry(text).await?;
                let id = self
                    .external_change(|runtime| async move { runtime.insert_prepared(new).await })
                    .await?;
                let entry = self.get_entry(id).await?.ok_or(AppError::NotFound)?;
                let include_text = is_text_safe_for_default_output(entry.sensitivity);
                Ok(IpcResponse::Entry(
                    self.hydrate_entry_dto(entry, include_text).await?,
                ))
            }
            // Copy / paste also count as corpus mutations: they bump the
            // entry's use_count / last_used_at, which reorders ranking. The
            // clipboard write usually re-triggers the host's capture loop
            // (whose notifier refreshes the palette), but not when capture
            // is disabled or policy drops the event — so notify explicitly.
            IpcRequest::CopyEntry(CopyEntryRequest { id }) => {
                self.copy_entry(id).await?;
                self.notify_external_mutation();
                Ok(IpcResponse::Ack)
            }
            IpcRequest::PasteEntry(PasteEntryRequest { id, format }) => {
                let result = self.paste_entry(id, format).await;
                // Every classified paste failure happens after copy-back has
                // already bumped use_count / last_used_at. In particular,
                // ClipboardChanged deliberately refuses only the keystroke;
                // the open desktop palette must still refresh its ranking.
                if result.is_ok() || matches!(&result, Err(AppError::Paste { .. })) {
                    self.notify_external_mutation();
                }
                result.map(|()| IpcResponse::Ack)
            }
            IpcRequest::DeleteEntry(DeleteEntryRequest { id }) => {
                self.external_change(|runtime| async move { runtime.delete_entry(id).await })
                    .await?;
                Ok(IpcResponse::Ack)
            }
            IpcRequest::PinEntry(PinEntryRequest { id, pinned }) => {
                self.external_change(|runtime| async move { runtime.pin_entry(id, pinned).await })
                    .await?;
                Ok(IpcResponse::Ack)
            }
            IpcRequest::RunQuickAction(RunQuickActionRequest { id, action }) => {
                let output = self.run_quick_action(id, action).await?;
                Ok(IpcResponse::AiOutput(AiOutputDto::from(output)))
            }
            IpcRequest::RunAiAction(RunAiActionRequest {
                id,
                action,
                options,
            }) => {
                let output = self.run_ai_action(id, action, options).await?;
                Ok(IpcResponse::AiOutput(AiOutputDto::from(output)))
            }
            IpcRequest::GetSettings => {
                // Return the revision alongside the blob so an IPC client can
                // echo it back as `expected_revision` for a compare-and-swap
                // update — the read half of the lost-update protection.
                let (value, revision) = self.get_settings_with_revision().await?;
                Ok(IpcResponse::Settings(SettingsResponse { value, revision }))
            }
            IpcRequest::UpdateSettings(UpdateSettingsRequest {
                value,
                expected_revision,
            }) => {
                // The same completeness contract the storage read applies: a
                // client blob that omits a privacy key would otherwise
                // deserialise with that field's default and persist a wider
                // policy than the user has — a full-blob update is not a patch.
                let settings = AppSettings::from_complete_value(value)?;
                // Route through the compare-and-swap save when the client
                // supplied a revision so a stale full-blob write can't clobber a
                // concurrent single-field change; fall back to the unconditional
                // save for clients that don't track revisions.
                match expected_revision {
                    Some(revision) => {
                        self.save_settings_checked(settings, revision).await?;
                    }
                    None => self.save_settings(settings).await?,
                }
                Ok(IpcResponse::Ack)
            }
            IpcRequest::Clear(request) => {
                // `All` routes through the shared interactive clear so `nagori
                // clear` returns as soon as the history is gone from every
                // view, like the desktop's tray item — the physical reclaim
                // runs in the background. A bounded `--older-than` sweep stays
                // a direct hard delete: it is the same operation retention
                // performs, and its row count is bounded by the window.
                let deleted = match request {
                    ClearRequest::All => {
                        self.external_change(|runtime| async move { runtime.clear_history().await })
                            .await?
                    }
                    ClearRequest::OlderThanDays { days } => {
                        self.clear_older_than(days.cutoff(OffsetDateTime::now_utc()))
                            .await?
                    }
                };
                Ok(IpcResponse::Cleared(ClearResponse { deleted }))
            }
            IpcRequest::Doctor => Ok(IpcResponse::Doctor(self.build_doctor_report().await?)),
            IpcRequest::Capabilities => {
                Ok(IpcResponse::Capabilities(Box::new(self.capabilities())))
            }
            IpcRequest::Health => {
                let maintenance = self.maintenance_health.report();
                let capture = self.capture_health.report();
                let ipc = self.ipc_health.report();
                // `ok` flips to false once *either* retention or steady-
                // state capture is wedged so simple health probes (load
                // balancers, oncall checks) light up without needing to
                // inspect the nested struct. IPC handler panics are
                // tracked but do *not* gate `ok`: a one-shot panic on a
                // pathological request is not the same level of
                // degradation as a wedged retention loop, and we'd
                // rather have probes flip on sustained outages than on
                // a single fluke.
                Ok(IpcResponse::Health(HealthResponse {
                    ok: !maintenance.degraded && !capture.degraded,
                    version: env!("CARGO_PKG_VERSION").to_owned(),
                    // A path that is not valid Unicode can't travel losslessly
                    // in the JSON report; leave it unreported so the CLI refuses
                    // to route a write rather than matching a mangled spelling.
                    db_path: self.db_path.to_str().unwrap_or_default().to_owned(),
                    maintenance,
                    capture,
                    ipc,
                }))
            }
            IpcRequest::Shutdown => {
                self.shutdown_handle().cancel();
                Ok(IpcResponse::Ack)
            }
        }
    }

    /// Apply a client's change to the entries and announce it, even when the
    /// client disconnects meanwhile.
    async fn external_change<T, Fut>(&self, change: impl FnOnce(Self) -> Fut) -> Result<T>
    where
        T: Send + 'static,
        Fut: Future<Output = Result<T>> + Send + 'static,
    {
        let runtime = self.clone();
        let change = change(self.clone());
        self.run_to_completion(async move {
            let changed = change.await?;
            runtime.notify_external_mutation();
            Ok(changed)
        })
        .await
    }

    /// Attach the entry's representation summaries and convert it into the
    /// wire DTO. Shared by every single-entry response (`GetEntry`,
    /// `AddEntry`) so the summary lookup and DTO conversion cannot drift
    /// between request kinds.
    async fn hydrate_entry_dto(
        &self,
        entry: ClipboardEntry,
        include_text: bool,
    ) -> Result<EntryDto> {
        let entry_id = entry.id;
        let summaries = self
            .store
            .list_representation_summaries(&[entry_id])
            .await?;
        let reps = summaries.get(&entry_id).map_or(&[][..], Vec::as_slice);
        Ok(EntryDto::from_entry(entry, include_text).with_representation_summaries(reps))
    }

    /// Batch-load representation summaries for a list response and hydrate
    /// the rows within the response byte budget (see
    /// [`entry_dtos_within_budget`]). Shared by `ListRecent` / `ListPinned`.
    async fn hydrate_entry_dtos(
        &self,
        entries: Vec<ClipboardEntry>,
        include_sensitive: bool,
    ) -> Result<Vec<EntryDto>> {
        let ids: Vec<_> = entries.iter().map(|e| e.id).collect();
        let summaries = self.store.list_representation_summaries(&ids).await?;
        Ok(entry_dtos_within_budget(
            entries,
            &summaries,
            include_sensitive,
        ))
    }

    pub(crate) async fn build_doctor_report(&self) -> Result<DoctorReport> {
        let settings = self.current_settings();
        let mut permissions = Vec::new();
        // Build the context from the *just-loaded* settings rather than
        // `permission_check()` so the doctor report's permission rows
        // and the rest of the report observe the same settings snapshot.
        // Skipping the side-effecting `permission_check` also avoids
        // racing the first-grant marker write against an in-flight
        // settings update from the desktop shell.
        let ctx = PermissionCheckContext {
            accessibility_prompted_at: settings.onboarding.accessibility_prompted_at,
        };
        if let Some(checker) = &self.permissions
            && let Ok(statuses) = checker.check(&ctx).await
        {
            for status in statuses {
                permissions.push(DoctorPermission {
                    kind: format!("{:?}", status.kind),
                    state: format!("{:?}", status.state),
                    message: status.message,
                });
            }
        }
        // Best-effort AI availability snapshot. A probe failure (e.g. a Swift
        // bridge error) must not abort the whole report.
        let ai_availability = self.ai_availability().await.ok();
        // Probe the GitHub Releases API for the latest tag so `nagori
        // doctor` can show whether an update is available. Best-effort:
        // the probe runs on every release target (macOS / Windows /
        // Linux all ship a `latest.json` entry today) and is skipped
        // only when the user has disabled background update checks
        // (`auto_update_check`). The probe is rate-limited (24h floor)
        // and hard-disables after consecutive failures so a flapping
        // network can't hammer the GitHub API across repeated doctor
        // calls — see `UpdateProbeState` for the cache + backoff state.
        let latest_version = if settings.auto_update_check {
            self.update_probe.fetch_if_due().await
        } else {
            None
        };
        // Surface thumbnail usage so operators can see whether the LRU
        // budget is doing its job. A read failure here (e.g. corrupt
        // schema in a future migration) must not abort the whole
        // report, so we fall back to `None` and log.
        let thumbnail_total_bytes = match self.store.total_thumbnail_bytes().await {
            Ok(total) => Some(total),
            Err(err) => {
                tracing::warn!(error = %err, "doctor_thumbnail_total_failed");
                None
            }
        };
        // Echo the database path the daemon opened so an operator probing over
        // IPC can tell which store an instance launched with `--db` /
        // `NAGORI_DB_PATH` is holding, and derive the cloud-sync warning from
        // that same path (the IPC `Doctor` arm has no other place to compute
        // it). Both stay empty/`None` for hosts that don't thread a path — the
        // desktop leaves it unset and surfaces its own sync warning in the
        // Privacy panel — and the text doctor then omits the `db` row exactly
        // as before.
        let configured_db_path = self.db_path.as_path();
        let (db_path, data_dir_sync_warning) = if configured_db_path.as_os_str().is_empty() {
            (String::new(), None)
        } else {
            let data_dir = configured_db_path.parent().unwrap_or(configured_db_path);
            (
                configured_db_path.display().to_string(),
                nagori_core::detect_cloud_sync(data_dir).map(|m| m.describe()),
            )
        };
        Ok(DoctorReport {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            db_path,
            socket_path: self.socket_path.display().to_string(),
            capture_enabled: settings.capture_enabled,
            auto_paste_enabled: settings.auto_paste_enabled,
            ai_enabled: settings.ai.enabled,
            auto_update_check: settings.auto_update_check,
            ai_availability,
            permissions,
            maintenance: self.maintenance_health.report(),
            capture: self.capture_health.report(),
            ipc: self.ipc_health.report(),
            startup: self.startup_health.report(),
            update_channel: settings.update_channel.as_str().to_owned(),
            latest_version,
            thumbnail_total_bytes,
            thumbnail_budget_bytes: settings.max_thumbnail_total_bytes,
            data_dir_sync_warning,
        })
    }
}

/// Materialise a list of entries into `EntryDto`s while bounding the peak
/// heap the daemon pays to do so.
///
/// `EntryDto::from_entry` clones each row's full plain text (up to
/// `MAX_ENTRY_SIZE_BYTES` ≈ 768 KiB). A `list_recent` / `list_pinned`
/// response capped at `MAX_READ_LIMIT` (200) rows of large entries could
/// otherwise pull >100 MiB of text into RSS *before* the post-serialize wire
/// guard (`MAX_IPC_RESPONSE_BYTES`) rejects the whole payload — that guard
/// protects the wire and the client's bounded reader, not daemon memory.
///
/// The budget is charged in *wire* bytes, not raw ones: each row costs the
/// JSON-escaped length (`json_escaped_len`) of every string it will carry —
/// text, preview, source-app name, representation MIMEs — plus
/// `IPC_ROW_SCALAR_BYTES` for the fixed-width remainder, and the total is held
/// under `MAX_RESPONSE_TEXT_WIRE_BYTES` (`MAX_IPC_BYTES` less the envelope
/// reserve). Summing raw text lengths instead would under-count every escape
/// *and* ignore the metadata, so a page of escape-dense rows, or of rows from
/// an app with a long name, could pass the budget and still breach the frame —
/// the same admission/framing mismatch `MAX_ENTRY_TEXT_WIRE_BYTES` closes for
/// a single entry.
///
/// The client therefore receives a bounded prefix instead of a
/// `response_too_large` rejection, and the peak text allocation is held near
/// one entry's worth rather than scaling with the row count. A row that
/// exceeds the whole budget on its own — an entry stored before the admission
/// gate existed — is still returned, with its text withheld, so a single such
/// row shortens the response instead of breaking it. Each candidate's text
/// length is read without cloning, so an over-budget row is never
/// materialised.
fn entry_dtos_within_budget(
    entries: Vec<ClipboardEntry>,
    summaries: &HashMap<EntryId, Vec<RepresentationSummary>>,
    include_sensitive: bool,
) -> Vec<EntryDto> {
    let total = entries.len();
    let mut dtos = Vec::with_capacity(total);
    let mut used: usize = 0;
    for entry in entries {
        let include_text = include_sensitive || is_text_safe_for_default_output(entry.sensitivity);
        let text_wire_len = if include_text {
            entry.plain_text().map_or(0, json_escaped_len)
        } else {
            0
        };
        let entry_id = entry.id;
        let reps = summaries.get(&entry_id).map_or(&[][..], Vec::as_slice);
        let metadata_len = row_metadata_wire_len(&entry, reps);
        let row_cost = text_wire_len.saturating_add(metadata_len);
        if used.saturating_add(row_cost) > MAX_RESPONSE_TEXT_WIRE_BYTES {
            if !dtos.is_empty() {
                tracing::warn!(
                    returned = dtos.len(),
                    dropped = total - dtos.len(),
                    budget_bytes = MAX_RESPONSE_TEXT_WIRE_BYTES,
                    "ipc_list_truncated_to_byte_budget"
                );
                break;
            }
            // The first row is over budget on its own — an entry stored before
            // the wire-size admission gate existed, or written straight into
            // the database. Returning it whole would blow the frame and the
            // transport would replace the *entire* response with
            // `response_too_large`, so the list breaks rather than shortens.
            // Keep the row and withhold its text instead: the user still sees
            // the entry (and can delete it), and the rest of the page loads.
            tracing::warn!(
                entry_id = %entry_id,
                text_wire_bytes = text_wire_len,
                budget_bytes = MAX_RESPONSE_TEXT_WIRE_BYTES,
                "ipc_list_row_text_withheld_over_budget"
            );
            used = used.saturating_add(metadata_len);
            dtos.push(EntryDto::from_entry(entry, false).with_representation_summaries(reps));
            continue;
        }
        used = used.saturating_add(row_cost);
        dtos.push(EntryDto::from_entry(entry, include_text).with_representation_summaries(reps));
    }
    dtos
}

/// Wire cost of everything in one entry row's JSON except its text.
///
/// Measured rather than assumed: the preview, the source-app name and the
/// representation MIMEs are all strings whose escaped length varies per row.
/// `EntryDto` truncates each to its cap, so this can never exceed
/// `IPC_ROW_OVERHEAD_BYTES` — the allowance the admission ceiling reserves —
/// but a typical row costs a small fraction of it, which is what keeps a full
/// page of short entries from being truncated by a pessimistic flat charge.
fn row_metadata_wire_len(entry: &ClipboardEntry, reps: &[RepresentationSummary]) -> usize {
    wire_len_of_strings(
        &entry.search.preview,
        entry
            .metadata
            .source
            .as_ref()
            .and_then(|source| source.name.as_deref()),
        RowExtras::default(),
        reps,
    )
}

/// The strings and lists only a search row carries.
#[derive(Default, Clone, Copy)]
struct RowExtras<'a> {
    language: Option<&'a str>,
    label: Option<&'a str>,
    rank_reasons: usize,
}

/// Shared cost model for the variable-length strings a row carries, each
/// measured at the length its DTO will truncate it to.
fn wire_len_of_strings(
    preview: &str,
    source_app_name: Option<&str>,
    extras: RowExtras<'_>,
    reps: &[RepresentationSummary],
) -> usize {
    let preview_len = json_escaped_len(truncate_on_char_boundary(preview, PREVIEW_MAX_CHARS * 4));
    let source_len = source_app_name.map_or(0, |name| {
        json_escaped_len(truncate_on_char_boundary(
            name,
            MAX_DTO_SOURCE_APP_NAME_BYTES,
        ))
    });
    let language_len = extras.language.map_or(0, |tag| {
        json_escaped_len(truncate_on_char_boundary(tag, MAX_DTO_LANGUAGE_BYTES))
    });
    let label_len = extras.label.map_or(0, |label| {
        json_escaped_len(truncate_on_char_boundary(label, MAX_DTO_LABEL_BYTES))
    });
    let rank_reasons_len = extras.rank_reasons.saturating_mul(IPC_RANK_REASON_BYTES);
    let summaries_len: usize = reps
        .iter()
        .take(MAX_DTO_REPRESENTATION_SUMMARIES)
        .map(|rep| {
            json_escaped_len(truncate_on_char_boundary(
                &rep.mime_type,
                MAX_DTO_MIME_BYTES,
            ))
            .saturating_add(IPC_SUMMARY_SCALAR_BYTES)
        })
        .sum();
    IPC_ROW_SCALAR_BYTES
        .saturating_add(preview_len)
        .saturating_add(source_len)
        .saturating_add(language_len)
        .saturating_add(label_len)
        .saturating_add(rank_reasons_len)
        .saturating_add(summaries_len)
}

/// Materialise search results while holding the response inside the IPC frame.
///
/// Search rows carry no entry text, but they are not free: the preview, the
/// source-app name, the language tag, the user-given name, the rank reasons
/// and the representation summaries all take space, and `MAX_RESULT_LIMIT` (200) rows of them at their caps would
/// exceed `MAX_IPC_BYTES`. Charging each row what it will actually occupy —
/// and stopping at `MAX_RESPONSE_TEXT_WIRE_BYTES` — gives the client a bounded
/// prefix, the same contract `entry_dtos_within_budget` provides for
/// `list_recent` / `list_pinned`, instead of a `response_too_large` rejection
/// that returns nothing at all.
fn search_dtos_within_budget(
    results: Vec<nagori_core::SearchResult>,
    summaries: &HashMap<EntryId, Vec<RepresentationSummary>>,
) -> Vec<SearchResultDto> {
    let total = results.len();
    let mut dtos = Vec::with_capacity(total);
    let mut used: usize = 0;
    for result in results {
        let entry_id = result.entry_id;
        let reps = summaries.get(&entry_id).map_or(&[][..], Vec::as_slice);
        let row_cost = wire_len_of_strings(
            &result.preview,
            result.source_app_name.as_deref(),
            RowExtras {
                language: result.language.as_deref(),
                label: result.label.as_deref(),
                rank_reasons: result.rank_reason.len(),
            },
            reps,
        );
        if !dtos.is_empty() && used.saturating_add(row_cost) > MAX_RESPONSE_TEXT_WIRE_BYTES {
            tracing::warn!(
                returned = dtos.len(),
                dropped = total - dtos.len(),
                budget_bytes = MAX_RESPONSE_TEXT_WIRE_BYTES,
                "ipc_search_truncated_to_byte_budget"
            );
            break;
        }
        used = used.saturating_add(row_cost);
        dtos.push(SearchResultDto::from(result).with_representation_summaries(reps));
    }
    dtos
}

const fn is_ipc_control_request(request: &IpcRequest) -> bool {
    matches!(
        request,
        IpcRequest::Doctor | IpcRequest::Health | IpcRequest::Capabilities | IpcRequest::Shutdown
    )
}

/// Static, payload-free label for an IPC request, used as the `request_kind`
/// log field. Only the variant is exposed — never the request body — so the
/// dispatch log can never leak clipboard text, queries, or settings.
const fn request_kind(request: &IpcRequest) -> &'static str {
    match request {
        IpcRequest::Search(_) => "search",
        IpcRequest::GetEntry(_) => "get_entry",
        IpcRequest::ListRecent(_) => "list_recent",
        IpcRequest::ListPinned(_) => "list_pinned",
        IpcRequest::AddEntry(_) => "add_entry",
        IpcRequest::CopyEntry(_) => "copy_entry",
        IpcRequest::PasteEntry(_) => "paste_entry",
        IpcRequest::DeleteEntry(_) => "delete_entry",
        IpcRequest::PinEntry(_) => "pin_entry",
        IpcRequest::RunQuickAction(_) => "run_quick_action",
        IpcRequest::RunAiAction(_) => "run_ai_action",
        IpcRequest::GetSettings => "get_settings",
        IpcRequest::UpdateSettings(_) => "update_settings",
        IpcRequest::Clear(_) => "clear",
        IpcRequest::Doctor => "doctor",
        IpcRequest::Capabilities => "capabilities",
        IpcRequest::Health => "health",
        IpcRequest::Shutdown => "shutdown",
    }
}

/// Map a `Result` to the same static outcome label used by the IPC dispatch
/// log so runtime methods can record `result_code` without re-deriving it.
pub(crate) fn result_code<T>(result: &Result<T>) -> &'static str {
    result.as_ref().map_or_else(|err| error_code(err), |_| "ok")
}

pub(crate) const fn error_code(err: &AppError) -> &'static str {
    match err {
        AppError::Storage { .. } => "storage_error",
        AppError::Search { .. } => "search_error",
        AppError::Platform(_) => "platform_error",
        AppError::Permission(_) => "permission_error",
        AppError::Ai(_) => "ai_error",
        AppError::Policy(_) => "policy_error",
        AppError::NotFound => "not_found",
        AppError::InvalidInput(_) => "invalid_input",
        AppError::Unsupported(_) => "unsupported",
        AppError::Configuration(_) => "configuration_error",
        AppError::Conflict(_) => "settings_conflict",
        AppError::EntriesChanged => "entries_changed",
        AppError::Paste { .. } => "paste_error",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nagori_core::EntryFactory;

    fn entry_with_text(len: usize) -> ClipboardEntry {
        // `from_text` tags the row `Sensitivity::Unknown`, which
        // `is_text_safe_for_default_output` admits, so the DTO carries the
        // full text and exercises the cloning path the budget bounds.
        EntryFactory::from_text("a".repeat(len))
    }

    /// A row whose text is all control characters: `len` raw bytes that cost
    /// six each on the wire. Used to separate the raw length from the wire
    /// length the budget actually charges.
    fn entry_with_escaped_text(len: usize) -> ClipboardEntry {
        EntryFactory::from_text("\u{1}".repeat(len))
    }

    #[test]
    fn keeps_every_row_when_under_budget() {
        let entries = vec![
            entry_with_text(16),
            entry_with_text(16),
            entry_with_text(16),
        ];
        let dtos = entry_dtos_within_budget(entries, &HashMap::new(), false);
        assert_eq!(dtos.len(), 3);
        assert!(dtos.iter().all(|d| d.text.is_some()));
    }

    #[test]
    fn truncates_once_cumulative_text_exceeds_budget() {
        // Three rows at 400 KiB each: two of them (plus their per-row
        // overhead) fit under the ~1016 KiB response budget, the third does
        // not.
        let chunk = 400 * 1024;
        let entries = vec![
            entry_with_text(chunk),
            entry_with_text(chunk),
            entry_with_text(chunk),
        ];
        let dtos = entry_dtos_within_budget(entries, &HashMap::new(), false);
        assert_eq!(dtos.len(), 2, "the third row must be dropped at the budget");
    }

    #[test]
    fn keeps_an_over_budget_first_row_but_withholds_its_text() {
        // A row too large for the whole budget — an entry stored before the
        // admission gate existed — must not be returned whole: the frame guard
        // would reject the entire response and the list would break rather
        // than shorten. It stays in the list without its text, and the rows
        // after it still load.
        let entries = vec![
            entry_with_text(MAX_RESPONSE_TEXT_WIRE_BYTES + 1024),
            entry_with_text(16),
        ];
        let dtos = entry_dtos_within_budget(entries, &HashMap::new(), false);
        assert_eq!(dtos.len(), 2);
        assert!(
            dtos[0].text.is_none(),
            "the over-budget row must not carry its text"
        );
        assert!(dtos[1].text.is_some());
        let encoded = serde_json::to_vec(&nagori_ipc::IpcResponse::Entries(dtos))
            .expect("response serialises");
        assert!(encoded.len() <= nagori_core::MAX_IPC_BYTES);
    }

    #[test]
    fn search_results_are_truncated_to_the_response_budget() {
        // Search rows carry no entry text, but 200 rows of maximum-length
        // previews and app names would still breach the frame. The client gets
        // a shorter list instead of `response_too_large`.
        let results: Vec<_> = (0..nagori_core::MAX_RESULT_LIMIT)
            .map(|index| nagori_core::SearchResult {
                entry_id: EntryId::new(),
                content_kind: nagori_core::ContentKind::Text,
                preview: format!("{index}{}", "\u{1}".repeat(4096)),
                score: 1.0,
                created_at: time::OffsetDateTime::UNIX_EPOCH,
                pinned: false,
                sensitivity: nagori_core::Sensitivity::Public,
                rank_reason: Vec::new(),
                source_app_name: Some("\u{1}".repeat(4096)),
                language: None,
                image_width: None,
                image_height: None,
                label: None,
                content_hash: None,
            })
            .collect();
        let dtos = search_dtos_within_budget(results, &HashMap::new());
        assert!(
            dtos.len() < nagori_core::MAX_RESULT_LIMIT,
            "the budget must drop rows that would not fit"
        );
        let encoded = serde_json::to_vec(&nagori_ipc::IpcResponse::Search(
            nagori_ipc::SearchResponse { results: dtos },
        ))
        .expect("response serialises");
        assert!(
            encoded.len() <= nagori_core::MAX_IPC_BYTES,
            "the budgeted search response must fit the frame (got {} bytes)",
            encoded.len()
        );
    }

    #[test]
    fn a_search_row_never_serialises_larger_than_its_charge() {
        // The budget only holds if each row's JSON fits what it is charged.
        // Fill every variable-length field past its cap with the most
        // expensive escape, including the name and every rank reason.
        use nagori_core::{RankReason, RepresentationRole};

        let result = nagori_core::SearchResult {
            entry_id: EntryId::new(),
            content_kind: nagori_core::ContentKind::Code,
            preview: "\u{1}".repeat(PREVIEW_MAX_CHARS * 4 + 64),
            score: f32::MIN_POSITIVE,
            created_at: time::OffsetDateTime::UNIX_EPOCH,
            pinned: true,
            sensitivity: nagori_core::Sensitivity::Public,
            rank_reason: vec![
                RankReason::NameMatch,
                RankReason::ExactMatch,
                RankReason::PrefixMatch,
                RankReason::SubstringMatch,
                RankReason::FullTextMatch,
                RankReason::NgramMatch,
                RankReason::SemanticMatch,
                RankReason::Recent,
                RankReason::FrequentlyUsed,
                RankReason::Pinned,
            ],
            source_app_name: Some("\u{1}".repeat(MAX_DTO_SOURCE_APP_NAME_BYTES + 64)),
            language: Some("\u{1}".repeat(MAX_DTO_LANGUAGE_BYTES + 64)),
            image_width: Some(u32::MAX),
            image_height: Some(u32::MAX),
            label: Some("\u{1}".repeat(MAX_DTO_LABEL_BYTES + 64)),
            content_hash: None,
        };
        let summaries: Vec<_> = (0..MAX_DTO_REPRESENTATION_SUMMARIES + 4)
            .map(|_| RepresentationSummary {
                role: RepresentationRole::PlainFallback,
                mime_type: "\u{1}".repeat(MAX_DTO_MIME_BYTES + 32),
                byte_count: u64::MAX,
            })
            .collect();
        let charged = wire_len_of_strings(
            &result.preview,
            result.source_app_name.as_deref(),
            RowExtras {
                language: result.language.as_deref(),
                label: result.label.as_deref(),
                rank_reasons: result.rank_reason.len(),
            },
            &summaries,
        );
        let dto =
            nagori_ipc::SearchResultDto::from(result).with_representation_summaries(&summaries);
        let encoded = serde_json::to_vec(&dto).expect("row serialises");
        assert!(
            encoded.len() <= charged,
            "a search row must fit its charge (got {} bytes, charged {charged})",
            encoded.len()
        );
    }

    #[test]
    fn sensitive_rows_cost_only_their_row_overhead_when_text_is_withheld() {
        // When text is withheld (sensitive row, `include_sensitive = false`)
        // the row contributes no text bytes — only the fixed per-row
        // allowance — so a long list of them is not truncated by the budget.
        let mut entries = Vec::new();
        for _ in 0..8 {
            let mut entry = entry_with_text(300 * 1024);
            entry.sensitivity = nagori_core::Sensitivity::Secret;
            entries.push(entry);
        }
        let dtos = entry_dtos_within_budget(entries, &HashMap::new(), false);
        assert_eq!(
            dtos.len(),
            8,
            "withheld-text rows must not consume the budget"
        );
        assert!(dtos.iter().all(|d| d.text.is_none()));
    }

    #[test]
    fn escape_dense_rows_are_charged_their_wire_length_not_their_raw_length() {
        // 100 KiB of control characters is 100 KiB raw but 600 KiB on the
        // wire. Charging raw lengths would fit ten such rows in the budget and
        // then blow the frame; charging escaped lengths stops at one.
        let chunk = 100 * 1024;
        let entries = vec![
            entry_with_escaped_text(chunk),
            entry_with_escaped_text(chunk),
            entry_with_escaped_text(chunk),
        ];
        let dtos = entry_dtos_within_budget(entries, &HashMap::new(), false);
        assert_eq!(
            dtos.len(),
            1,
            "a second escape-dense row would not fit the frame"
        );
    }

    #[test]
    fn a_long_source_app_name_is_charged_and_bounded() {
        // The app name comes from the OS and nothing upstream bounds it. It is
        // truncated on the DTO and charged here, so a page of rows from an app
        // with a pathological name can neither slip past the budget nor blow
        // the frame.
        let entries: Vec<_> = (0..nagori_core::MAX_RESULT_LIMIT)
            .map(|index| {
                let mut entry = entry_with_text(64);
                entry.metadata.source = Some(nagori_core::SourceApp {
                    name: Some(format!("{index}{}", "\u{1}".repeat(8192))),
                    bundle_id: None,
                    executable_path: None,
                });
                entry
            })
            .collect();
        let dtos = entry_dtos_within_budget(entries, &HashMap::new(), false);
        let encoded = serde_json::to_vec(&nagori_ipc::IpcResponse::Entries(dtos))
            .expect("response serialises");
        assert!(
            encoded.len() <= nagori_core::MAX_IPC_BYTES,
            "the budgeted list must fit the frame (got {} bytes)",
            encoded.len()
        );
    }

    #[test]
    fn a_budgeted_list_of_escape_dense_rows_serialises_inside_the_frame() {
        // The end-to-end guarantee: whatever the budget lets through must fit
        // the transport, so the client sees a shorter list rather than a
        // `response_too_large` rejection.
        let entries: Vec<_> = (0..nagori_core::MAX_RESULT_LIMIT)
            .map(|_| entry_with_escaped_text(64 * 1024))
            .collect();
        let dtos = entry_dtos_within_budget(entries, &HashMap::new(), false);
        let encoded = serde_json::to_vec(&nagori_ipc::IpcResponse::Entries(dtos))
            .expect("response serialises");
        assert!(
            encoded.len() <= nagori_core::MAX_IPC_BYTES,
            "the budgeted list must fit the frame (got {} bytes)",
            encoded.len()
        );
    }
}
