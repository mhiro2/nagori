//! Clipboard-entry CRUD: capture, copy/paste, listing, deletion, pinning.

use std::time::Instant;

use nagori_core::{
    AppError, AuditLog, ClipboardContent, ClipboardEntry, CombinePart, CombineSeparator,
    EntryFactory, EntryId, EntryLabel, EntryRepository, MAX_ENTRY_SIZE_BYTES,
    MAX_ENTRY_TEXT_WIRE_BYTES, PasteFormat, PasteOption, Result, SecretAction, SecretDropReason,
    Sensitivity, SensitivityClassifier, SensitivityReason, SettingsRepository, SourceApp,
    build_paste_options, entry_text_fits_wire, json_escaped_len,
};
use time::OffsetDateTime;

use crate::ipc_handler::result_code;
use crate::search_cache::CacheSuspension;

use super::{NagoriRuntime, elapsed_ms};

/// The body of an entry handed out for editing, with the content hash the
/// edit must name to be saved (see [`NagoriRuntime::update_entry_text`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditableText {
    pub text: String,
    pub content_hash: String,
}

impl NagoriRuntime {
    /// Write to the entries, dropping cached searches before *and* after.
    ///
    /// The first invalidation closes the window where a concurrent `search`
    /// could still serve a cached hit between the commit and the second. The
    /// second drops what a search cached from the pre-commit rows meanwhile;
    /// it also runs after an error, and when the caller is dropped (see
    /// [`Self::run_to_completion`]).
    pub(super) async fn change_entries<T: Send + 'static>(
        &self,
        write: impl Future<Output = Result<T>> + Send + 'static,
    ) -> Result<T> {
        let runtime = self.clone();
        self.run_to_completion(async move {
            runtime.invalidate_search_cache();
            let written = write.await;
            runtime.invalidate_search_cache();
            written
        })
        .await
    }

    pub async fn add_text(&self, text: String) -> Result<EntryId> {
        let entry = self.prepare_text_entry(text).await?;
        self.insert_prepared(entry).await
    }

    /// Store an entry [`Self::prepare_text_entry`] already admitted.
    pub(crate) async fn insert_prepared(&self, entry: ClipboardEntry) -> Result<EntryId> {
        let store = self.store.clone();
        self.change_entries(async move { store.insert(entry).await })
            .await
    }

    /// Replace the body of a text-shaped entry with `text`, keeping its id,
    /// pin, name, use count and source.
    ///
    /// This is the "update the saved snippet" path, as opposed to pasting an
    /// edited copy once: the new body runs through the same classification
    /// and policy checks as [`Self::add_text`], and the entry ends up as a
    /// plain text entry (rich formatting and alternative representations of
    /// the old body are dropped with it). Only entries whose body the default
    /// output may show (Public / Unknown) can be edited, so this never
    /// round-trips a masked body the caller could not read.
    ///
    /// # Errors
    ///
    /// [`AppError::NotFound`] for a missing or deleted entry,
    /// [`AppError::InvalidInput`] for an entry that is not text-shaped or is
    /// masked, or whose new body another entry already holds,
    /// [`AppError::EntriesChanged`] when the entry no longer has the body
    /// `expected_hash` names, and the [`Self::add_text`] policy errors for the
    /// new body.
    ///
    /// Returns the content hash of the new body, for the next edit.
    pub async fn update_entry_text(
        &self,
        id: EntryId,
        expected_hash: String,
        text: String,
    ) -> Result<String> {
        self.editable_entry(id).await?;
        let replacement = self.prepare_text_entry(text).await?;
        let content_hash = replacement.metadata.content_hash.value.clone();
        let store = self.store.clone();
        self.change_entries(
            async move { store.replace_content(id, expected_hash, replacement).await },
        )
        .await?;
        Ok(content_hash)
    }

    /// The full plain-text body of an entry the user may edit, for an
    /// editor to start from. Same gate as [`Self::update_entry_text`].
    ///
    /// # Errors
    ///
    /// See [`Self::update_entry_text`].
    pub async fn editable_entry_text(&self, id: EntryId) -> Result<EditableText> {
        let entry = self.editable_entry(id).await?;
        Ok(EditableText {
            text: entry.plain_text().unwrap_or_default().to_owned(),
            content_hash: entry.metadata.content_hash.value,
        })
    }

    async fn editable_entry(&self, id: EntryId) -> Result<ClipboardEntry> {
        let entry = self.store.get(id).await?.ok_or(AppError::NotFound)?;
        if !matches!(
            entry.content,
            ClipboardContent::Text(_)
                | ClipboardContent::Url(_)
                | ClipboardContent::Code(_)
                | ClipboardContent::RichText(_)
                | ClipboardContent::Unknown(_)
        ) {
            return Err(AppError::InvalidInput(
                "only text entries can be edited".to_owned(),
            ));
        }
        if !matches!(
            entry.sensitivity,
            Sensitivity::Public | Sensitivity::Unknown
        ) {
            return Err(AppError::InvalidInput(
                "masked entries cannot be edited".to_owned(),
            ));
        }
        Ok(entry)
    }

    /// Set or clear an entry's user-given name. Naming an entry also pins
    /// it, in the same write: a name exists to recall the entry later, which
    /// only works if the entry survives retention and history clears.
    pub async fn set_entry_label(&self, id: EntryId, label: Option<EntryLabel>) -> Result<()> {
        let store = self.store.clone();
        self.change_entries(async move { store.set_label(id, label).await })
            .await
    }

    pub async fn get_entry_label(&self, id: EntryId) -> Result<Option<EntryLabel>> {
        self.store.get_label(id).await
    }

    /// Build a classified, policy-checked text entry for `text`, or the
    /// policy error that refuses it. Shared by [`Self::add_text`] and
    /// [`Self::update_entry_text`] so an edited body can never bypass a check
    /// a new one would face.
    pub(crate) async fn prepare_text_entry(&self, text: String) -> Result<ClipboardEntry> {
        Ok(self
            .classify_text_entry(text, PolicyAudit::Record)
            .await?
            .entry)
    }

    /// Record a policy refusal from [`Self::classify_text_entry`], unless the
    /// caller only previews.
    async fn audit_policy_drop(
        &self,
        audit: PolicyAudit,
        kind: &str,
        id: nagori_core::EntryId,
        reasons: &str,
    ) {
        if audit == PolicyAudit::Record {
            let _ = self.store.record(kind, Some(id), Some(reasons)).await;
        }
    }

    /// [`Self::prepare_text_entry`] with the choice of whether a policy refusal
    /// is written to the audit log — a preview only asks what *would* be
    /// stored, so it records nothing about an entry that never was — and with
    /// the body as a UI may show it kept apart from the body that is stored.
    pub(super) async fn classify_text_entry(
        &self,
        text: String,
        audit: PolicyAudit,
    ) -> Result<ClassifiedText> {
        // Fail closed: if we can't load settings, refuse the write rather than
        // silently substituting defaults (that would re-enable a wider
        // denylist / weaker secret_handling than the user configured).
        let settings = self.store.get_settings().await?;
        if text.is_empty() {
            return Err(AppError::InvalidInput(
                "entry text must not be empty".to_owned(),
            ));
        }
        if text.len() > MAX_ENTRY_SIZE_BYTES {
            return Err(AppError::Policy(format!(
                "entry exceeds the {MAX_ENTRY_SIZE_BYTES}-byte text limit"
            )));
        }
        let mut entry = EntryFactory::from_text(text);
        let secret_handling = settings.secret_handling;
        let classifier = SensitivityClassifier::try_new(settings)?;
        let classification = classifier.classify(&entry);
        entry.sensitivity = classification.sensitivity;
        // Redacted whenever the classifier calls the body sensitive, whatever
        // `secret_handling` then stores: `StoreFull` keeps the raw secret for
        // copying back, but the UI still shows it redacted.
        let redacted_display = matches!(
            entry.sensitivity,
            Sensitivity::Private | Sensitivity::Secret
        )
        .then(|| classifier.redact(entry.plain_text().unwrap_or_default()));
        if let Some(preview) = classification.redacted_preview {
            entry.search.preview = preview;
        }
        // Stable `SensitivityReason::token()` CSV for every policy-drop audit
        // row below, matching the capture loop's format so the two ingest
        // paths stay greppable by the same tokens.
        let joined = classification
            .reasons
            .iter()
            .map(SensitivityReason::token)
            .collect::<Vec<_>>()
            .join(",");
        if matches!(entry.sensitivity, Sensitivity::Blocked) {
            self.audit_policy_drop(audit, "entry_blocked", entry.id, &joined)
                .await;
            return Err(AppError::Policy(
                "entry blocked by capture policy".to_owned(),
            ));
        }
        if let SecretAction::Drop(reason) =
            classifier.apply_secret_handling(&mut entry, secret_handling)
        {
            match reason {
                SecretDropReason::BlockedBySetting => {
                    self.audit_policy_drop(audit, "secret_blocked", entry.id, &joined)
                        .await;
                    return Err(AppError::Policy(
                        "entry classified as secret and refused by secret_handling=block"
                            .to_owned(),
                    ));
                }
                SecretDropReason::FullyRedacted => {
                    self.audit_policy_drop(audit, "secret_redacted_dropped", entry.id, &joined)
                        .await;
                    return Err(AppError::Policy(
                        "entry was classified as secret and its entire body was redacted; \
                         nothing was stored"
                            .to_owned(),
                    ));
                }
            }
        }
        // Second ceiling, on the JSON-escaped form: the entry is handed back
        // to clients inside an `EntryDto`, and escaping a control-character
        // body can multiply its length sixfold, so storing it would leave a
        // row no client could read back. Checked here rather than on the raw
        // input because what has to fit the frame is the body that ends up
        // stored — `StoreRedacted` may have shortened it.
        let stored_text = entry.plain_text().unwrap_or_default();
        if !entry_text_fits_wire(stored_text) {
            return Err(AppError::Policy(format!(
                "entry exceeds the {MAX_ENTRY_TEXT_WIRE_BYTES}-byte transport limit once \
                 JSON-escaped ({} bytes)",
                json_escaped_len(stored_text)
            )));
        }
        Ok(ClassifiedText {
            entry,
            redacted_display,
        })
    }

    /// The sensitivity to publish text under that is not a history entry.
    ///
    /// It only decides the "do not record" marker, which `Blocked` does not
    /// get because a blocked entry is never published; here it maps to
    /// `Secret`. So does a policy that cannot be evaluated: a marker too many
    /// costs less than a missing one.
    pub(super) async fn one_off_sensitivity(&self, entry: &ClipboardEntry) -> Sensitivity {
        let classified = async {
            let classifier = SensitivityClassifier::try_new(self.store.get_settings().await?)?;
            Ok::<_, AppError>(classifier.classify(entry).sensitivity)
        }
        .await;
        match classified {
            Ok(Sensitivity::Blocked) => Sensitivity::Secret,
            Ok(sensitivity) => sensitivity,
            Err(err) => {
                tracing::warn!(error = %err, "one_off_copy_classification_failed");
                Sensitivity::Secret
            }
        }
    }

    pub async fn copy_entry(&self, id: EntryId) -> Result<()> {
        self.copy_entry_with_format(id, PasteFormat::Preserve).await
    }

    /// Copy an entry back to the clipboard.
    ///
    /// `Preserve` re-offers every stored representation so a receiver that
    /// understands HTML / RTF / image bytes can pick the richest one the
    /// source originally advertised, while a plain-text target still finds the
    /// matching `text/plain` fallback; `PlainText` publishes only the plain
    /// body.
    ///
    /// Takes the clipboard lease for the length of the write, so this can
    /// never interleave with another publish or with a paste in flight. A
    /// caller that goes on to synthesise a paste must hold *one*
    /// [`Self::clipboard_lease`] across both steps instead of calling this —
    /// see [`crate::runtime::ClipboardLease`].
    pub async fn copy_entry_with_format(&self, id: EntryId, format: PasteFormat) -> Result<()> {
        self.clipboard_lease()
            .await
            .copy_entry_with_format(id, format)
            .await
            // Copy-only: no paste follows, so there is nothing for the
            // publish token to authorise.
            .map(drop)
    }

    /// Copy text that is not a history entry (a quick-action result) to the
    /// clipboard without storing it. See
    /// [`crate::runtime::ClipboardLease::publish_text`].
    pub async fn copy_text(&self, text: String) -> Result<()> {
        self.clipboard_lease()
            .await
            .publish_text(text)
            .await
            .map(drop)
    }

    /// Copy a single chosen representation of an entry back to the clipboard
    /// ("paste as PNG / plain text / files").
    ///
    /// Unlike [`Self::copy_entry_with_format`]'s `Preserve` path, which
    /// re-offers every stored representation, this publishes exactly the one
    /// the user picked and never falls back to the primary: a `mime` the
    /// entry doesn't hold (or the platform can't publish) is an error, so the
    /// user never silently gets a different format. The representation set is
    /// re-read here so a concurrent capture/eviction cannot make the picker's
    /// snapshot stale; `select_representation` resolves the request to the
    /// canonical (lowest role/ordinal) copy of that MIME.
    pub async fn copy_entry_representation(&self, id: EntryId, mime: &str) -> Result<()> {
        self.clipboard_lease()
            .await
            .copy_entry_representation(id, mime)
            .await
            // Copy-only: no paste follows, so there is nothing for the
            // publish token to authorise.
            .map(drop)
    }

    /// Join the text of several entries in the given order with `separator`
    /// between them, store the result as one entry, and publish it to the
    /// clipboard. Backs the palette's bulk copy action.
    ///
    /// Duplicate ids are collapsed, the selection is capped at
    /// [`nagori_core::MAX_COMBINED_COPY_ENTRIES`], and the join is refused
    /// (`InvalidInput`) once it would exceed [`MAX_ENTRY_SIZE_BYTES`] — all
    /// before anything is stored or published, so an over-limit selection
    /// leaves neither the database nor the clipboard touched. The same goes for
    /// a part that is gone, turned sensitive or was edited since the caller
    /// read it: the join is refused with [`AppError::EntriesChanged`] rather
    /// than made from what is left.
    ///
    /// Storing a history row for the combined text is deliberate, not a leak
    /// we tolerate: the joined text lands on the OS clipboard, and on adapters
    /// that do not recognise the app's own writes the capture loop would store
    /// it on its next tick regardless. Inserting it right after the write just
    /// makes that row appear immediately, with the shared sensitivity
    /// classification, and lets a later capture dedupe against it. The row is
    /// stored only once the write landed, so a copy or paste dropped before
    /// it (the palette dismissed meanwhile) leaves no history behind.
    pub async fn copy_entries_combined(
        &self,
        parts: &[CombinePart],
        separator: CombineSeparator,
    ) -> Result<()> {
        self.clipboard_lease()
            .await
            .copy_entries_combined(parts, separator)
            .await
            // Copy-only: no paste follows, so there is nothing for the
            // publish token to authorise.
            .map(drop)
    }

    /// Enumerate the distinct representations the user can paste individually,
    /// in canonical order. Drives the desktop "paste as <format>" picker.
    ///
    /// A `Blocked` entry can never be copied, so it offers nothing. The set is
    /// re-read from storage (not the search snapshot) so the options reflect
    /// what is actually publishable right now.
    pub async fn list_paste_options(&self, id: EntryId) -> Result<Vec<PasteOption>> {
        let (entry, representations) = self
            .store
            .get_with_representations(id)
            .await?
            .ok_or(AppError::NotFound)?;
        if matches!(entry.sensitivity, Sensitivity::Blocked) {
            return Ok(Vec::new());
        }
        Ok(build_paste_options(&representations))
    }

    pub async fn paste_entry(&self, id: EntryId, format: Option<PasteFormat>) -> Result<()> {
        // Wrap the body so every exit emits a completion event: the paste
        // path otherwise only surfaces scattered failure warns, leaving
        // ARCHITECTURE.md's grep recipes with no success signal.
        // `result_code` collapses to a static label, so the event never
        // carries clipboard content.
        let started = Instant::now();
        let result = self.paste_entry_inner(id, format).await;
        tracing::debug!(
            result_code = result_code(&result),
            elapsed_ms = elapsed_ms(started),
            "paste_entry"
        );
        result
    }

    async fn paste_entry_inner(&self, id: EntryId, format: Option<PasteFormat>) -> Result<()> {
        // The clipboard write always runs so the user can hit ⌘V manually,
        // but we only synthesise the keystroke while `auto_paste_enabled`
        // is on. The palette command has a separate fallback path that
        // keeps the copy even when OS paste synthesis fails.
        let settings = self.store.get_settings().await?;
        // One lease spans the publish and the synthesis, so no other request
        // can put its own clip on the clipboard in between — see
        // [`crate::runtime::ClipboardLease`].
        let mut lease = self.clipboard_lease().await;
        let publish = lease
            .copy_entry_with_format(id, format.unwrap_or(settings.paste_format_default))
            .await?;
        if settings.auto_paste_enabled {
            lease.paste_frontmost(publish).await?;
        }
        Ok(())
    }

    pub async fn list_recent(&self, limit: usize) -> Result<Vec<ClipboardEntry>> {
        self.store.list_recent(limit).await
    }

    pub async fn list_pinned(&self) -> Result<Vec<ClipboardEntry>> {
        self.store.list_pinned().await
    }

    pub async fn get_entry(&self, id: EntryId) -> Result<Option<ClipboardEntry>> {
        self.store.get(id).await
    }

    /// The source app and sensitivity of a live entry, without loading its
    /// body. See `SqliteStore::get_entry_source`.
    pub async fn get_entry_source(
        &self,
        id: EntryId,
    ) -> Result<Option<(Option<SourceApp>, Sensitivity)>> {
        self.store.get_entry_source(id).await
    }

    pub async fn delete_entry(&self, id: EntryId) -> Result<()> {
        let settings = self.store.get_settings().await?;
        if settings.permanent_delete_on_delete {
            return self.hard_delete_entry(id).await;
        }
        let store = self.store.clone();
        self.change_entries(async move { store.mark_deleted(id).await })
            .await
    }

    /// Delete several entries in one transaction and return the ids that left
    /// the history. Ids with no live row are skipped; any other failure rolls
    /// back the whole batch. See [`SqliteStore::delete_entries`].
    pub async fn delete_entries(&self, ids: Vec<EntryId>) -> Result<Vec<EntryId>> {
        let settings = self.store.get_settings().await?;
        let store = self.store.clone();
        self.change_entries(async move {
            store
                .delete_entries(ids, settings.permanent_delete_on_delete)
                .await
        })
        .await
    }

    pub async fn hard_delete_entry(&self, id: EntryId) -> Result<()> {
        let store = self.store.clone();
        self.change_entries(async move { store.hard_delete_entry(id).await })
            .await
    }

    pub async fn purge_deleted_entries(&self) -> Result<usize> {
        let store = self.store.clone();
        self.change_entries(async move { store.purge_deleted().await })
            .await
    }

    /// Physically delete the unpinned entries created before `cutoff` for an
    /// IPC client.
    ///
    /// Finishes even when the caller is dropped: the CLI disconnects after its
    /// request timeout, and a large clear can outlast that.
    pub(crate) async fn clear_older_than(&self, cutoff: OffsetDateTime) -> Result<usize> {
        let runtime = self.clone();
        self.run_to_completion(async move {
            // Deletes over several commits, like retention.
            let suspension = CacheSuspension::new(runtime.search_cache_handle());
            let deleted = runtime.store.clear_older_than(cutoff).await;
            drop(suspension);
            // Also after an error: earlier rounds may have deleted entries.
            runtime.notify_external_mutation();
            deleted
        })
        .await
    }

    /// Clear the history: hide every non-pinned entry now and reclaim the rows
    /// in the background. Returns the number of entries that left the palette
    /// so callers can surface "cleared N entries" toasts.
    ///
    /// This is the interactive clear every UI surface (tray, palette, `nagori
    /// clear`) goes through. The physical delete is deferred because it takes
    /// tens of seconds on a large history and readers stay on the pre-commit
    /// snapshot until it lands — the user would clear their clipboard and keep
    /// seeing it. [`Self::clear_non_pinned`] is the synchronous variant
    /// clear-on-quit needs.
    pub async fn clear_history(&self) -> Result<usize> {
        let runtime = self.clone();
        self.run_to_completion(async move {
            let store = runtime.store.clone();
            let hidden = runtime
                .change_entries(async move { store.tombstone_non_pinned().await })
                .await?;
            // Kick the maintenance sweep so the rows this hid are physically
            // gone within seconds instead of sitting until the next periodic
            // tick.
            runtime.request_maintenance();
            Ok(hidden)
        })
        .await
    }

    /// Physically delete every non-pinned entry, blocking until the rows are
    /// gone. Used by clear-on-quit, which has no later moment to run a
    /// deferred purge in. Interactive callers want [`Self::clear_history`].
    pub async fn clear_non_pinned(&self) -> Result<usize> {
        let store = self.store.clone();
        self.change_entries(async move { store.clear_non_pinned().await })
            .await
    }

    pub async fn pin_entry(&self, id: EntryId, pinned: bool) -> Result<()> {
        // `recent_entries` hoists pinned rows to the top, so flipping the
        // pin bit reorders the empty-query result.
        let store = self.store.clone();
        self.change_entries(async move { store.set_pinned(id, pinned).await })
            .await
    }

    pub async fn get_payload(&self, id: EntryId) -> Result<Option<(Vec<u8>, String)>> {
        self.store.get_payload(id).await
    }
}

/// Whether classifying an entry writes its policy refusals to the audit log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PolicyAudit {
    /// The entry is about to be stored: refusals are recorded.
    Record,
    /// Only a preview of what would be stored: nothing is recorded.
    Skip,
}

/// A text entry admitted by policy, with what a UI may show of its body.
pub(super) struct ClassifiedText {
    /// The entry as it would be stored and copied.
    pub(super) entry: ClipboardEntry,
    /// The body redacted for display when the entry is sensitive; `None`
    /// when the stored body is safe to show as is.
    redacted_display: Option<String>,
}

impl ClassifiedText {
    /// The full body as a UI may show it: never the raw secret, even when
    /// `StoreFull` stores it.
    pub(super) fn display_text(&self) -> &str {
        self.redacted_display
            .as_deref()
            .unwrap_or_else(|| self.entry.plain_text().unwrap_or_default())
    }
}
