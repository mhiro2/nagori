use std::sync::OnceLock;

use regex::{Regex, RegexBuilder};

use crate::{
    AppError, AppSettings, ClipboardContent, ClipboardEntry, ContentHash, PREVIEW_MAX_CHARS,
    RepresentationDataRef, Result, Sensitivity, SensitivityReason, SourceApp,
    factory::primary_only_set_hash,
    limits::MAX_ENTRY_SIZE_BYTES,
    make_preview, normalize_text,
    settings::{AppDenyRule, MAX_USER_REGEX_COUNT, SecretHandling, SourceAppIdKind},
};

mod card;

#[cfg(test)]
use card::luhn_valid;
use card::{contains_credit_card, redact_credit_cards};

/// Hard upper bound on the source byte length of a single user-provided
/// `regex_denylist` entry.
///
/// Anything longer is almost certainly an adversarial pattern crafted to
/// defeat the compile-time `size_limit` guard or to encode catastrophic
/// backtracking via `(.+)+`-shaped nesting. 256 bytes is roomy enough
/// for the realistic redaction rules a human types ("INTERNAL-\d+", a
/// tagged-token regex, …) while keeping the per-classifier compile
/// budget bounded. The cap is on byte length (`str::len`) rather than
/// `chars().count()`: the user-facing rejection message names "byte
/// limit", and the underlying `RegexBuilder::size_limit` budget is
/// itself byte-denominated.
pub const MAX_USER_REGEX_LEN: usize = 256;

/// Maximum nesting depth for parenthesised groups in a user regex.
///
/// Catastrophic backtracking patterns rely on stacking quantified groups
/// like `(a+)+` or `((a*)*)*`; clamping the parser-visible nesting to
/// three levels rules out the obvious shapes without preventing a user
/// from writing `(?:foo|bar|baz)\d+`.
pub const MAX_USER_REGEX_NESTING: usize = 3;

/// Per-pattern compiled-NFA size limit, in bytes (`RegexBuilder::size_limit`).
///
/// The `regex` crate's default is 10 MiB; we trim to 256 KiB so a
/// maliciously crafted alternation cannot inflate the daemon's working
/// set just by being parsed into the NFA.
const USER_REGEX_SIZE_LIMIT: usize = 256 * 1024;
/// Per-pattern lazy-DFA cache limit, in bytes (`RegexBuilder::dfa_size_limit`).
///
/// The lazy DFA is built incrementally during matching from the NFA
/// above; this cap bounds the working-set blow-up from a long subject
/// string against a wide alternation. 1 MiB sits one order above the
/// NFA cap because the DFA materialises subset-construction states on
/// the fly and a tighter cap would force frequent cache flushes on
/// realistic redaction rules. The `regex` crate's default is 2 MiB.
const USER_REGEX_DFA_SIZE_LIMIT: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SensitivityClassification {
    pub sensitivity: Sensitivity,
    pub reasons: Vec<SensitivityReason>,
    pub redacted_preview: Option<String>,
}

/// Outcome of applying `SecretHandling` to a classified `Secret` entry.
///
/// `Persist` means the entry is now safe to insert (either redacted in place
/// or kept full according to the user setting). `Drop` carries the reason the
/// entry was refused persistence; the caller should audit and skip insertion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretAction {
    Persist,
    Drop(SecretDropReason),
}

/// Why a Secret entry was refused persistence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretDropReason {
    /// `SecretHandling::Block` — the user opted to refuse storage of secrets.
    BlockedBySetting,
    /// `StoreRedacted` reduced the body to nothing but `[REDACTED]` markers;
    /// persisting it would store a zero-information row (and all such rows
    /// dedup into one, since the content hash is re-keyed off the redacted
    /// bytes).
    FullyRedacted,
}

#[derive(Debug, Clone)]
pub struct SensitivityClassifier {
    settings: AppSettings,
    user_regexes: Vec<Regex>,
    // The text-entry ceiling a body is measured against; the fixed
    // [`MAX_ENTRY_SIZE_BYTES`] outside tests.
    max_entry_bytes: usize,
}

impl SensitivityClassifier {
    /// Build a classifier from validated settings.
    ///
    /// Fails closed if any `regex_denylist` entry can't be compiled — the
    /// previous behaviour silently dropped invalid patterns, which meant a
    /// DB-corruption or ad-hoc deserialize could leave a user thinking
    /// their secret rules were active when they weren't. `save_settings`
    /// already validates patterns before persisting; this guard catches
    /// any other path where bad data reaches the classifier (e.g. a
    /// migrated DB row that bypassed validation, a future test fixture).
    pub fn try_new(settings: AppSettings) -> Result<Self> {
        // Force-init the built-in detector set now (classifier construction
        // happens at daemon startup) so a broken built-in pattern fails fast
        // here rather than panicking on the first `classify`. `OnceLock` never
        // poisons, so without this the `expect` in `sensitive_regexes` would
        // re-panic on every classify call instead of once at boot. The
        // patterns are test-covered, so this only ever fires after an edit
        // breaks one.
        sensitive_regexes();
        // Re-check the rule count here, not just in `AppSettings::validate`.
        // Each pattern runs against every capture, so an unbounded denylist
        // defeats the per-pattern DoS limits in aggregate. `validate` already
        // caps the count before persistence, but this is the last line of
        // defence for any path that bypasses validation (a migrated DB row, a
        // hand-built fixture) before the classifier compiles the whole list.
        if settings.regex_denylist.len() > MAX_USER_REGEX_COUNT {
            return Err(AppError::Policy(format!(
                "regex_denylist must have at most {MAX_USER_REGEX_COUNT} patterns",
            )));
        }
        let mut user_regexes = Vec::with_capacity(settings.regex_denylist.len());
        for pattern in &settings.regex_denylist {
            let compiled = compile_user_regex(pattern)?;
            user_regexes.push(compiled);
        }
        Ok(Self {
            settings,
            user_regexes,
            max_entry_bytes: MAX_ENTRY_SIZE_BYTES,
        })
    }

    /// Measure bodies against a smaller ceiling, so size checks can be
    /// exercised without megabyte fixtures.
    #[cfg(test)]
    pub(crate) const fn with_max_entry_bytes(mut self, max_entry_bytes: usize) -> Self {
        self.max_entry_bytes = max_entry_bytes;
        self
    }

    pub fn classify(&self, entry: &ClipboardEntry) -> SensitivityClassification {
        let mut reasons = Vec::new();
        let text = entry.plain_text().unwrap_or_default();

        // Size gate spans every distinct text-shaped payload that will be
        // persisted, not just the primary plain projection. A clip with a
        // tiny plain primary but a multi-MB HTML/RTF markup (kept in
        // `content_json`) or a large inline-text alternative would otherwise
        // slip past the ceiling unbounded. Dedup by value so the markup —
        // which the capture path also stores as a representation — is counted
        // once.
        let mut text_payloads: Vec<&str> = vec![text];
        if let ClipboardContent::RichText(rich) = &entry.content
            && let Some(markup) = rich.markup.as_deref()
        {
            text_payloads.push(markup);
        }
        for rep in &entry.pending_representations {
            if let RepresentationDataRef::InlineText(rep_text) = &rep.data {
                text_payloads.push(rep_text);
            }
        }
        text_payloads.sort_unstable();
        text_payloads.dedup();
        let classified_len: usize = text_payloads.iter().map(|s| s.len()).sum();
        if classified_len > self.max_entry_bytes {
            reasons.push(SensitivityReason::Oversized);
        }

        // The legacy hardcoded substring heuristic ("1password" /
        // "bitwarden" / "keepass" / "password" in the source text)
        // used to push `PasswordManagerSource` unconditionally.
        // It now lives on the user-controllable `app_denylist`
        // preset (`password_manager_preset_rules`) instead, so
        // toggling "Block password managers" off in Settings
        // actually disables the block. Without this change the
        // toggle would be cosmetic — apps named "PasswordSafe"
        // etc. would still be blocked by the broad substring
        // even after the user cleared every rule.
        if let Some(source) = &entry.metadata.source
            && self.source_denylisted(source)
        {
            reasons.push(SensitivityReason::SourceAppDenylist);
        }

        // Scan every text-shaped representation, not just the primary's
        // plain projection. The capture pipeline persists HTML/RTF/plain
        // fallbacks verbatim, so a secret hiding inside a markup
        // alternative would otherwise be classified Public (primary plain
        // is innocuous) and land in `entry_representations` unredacted.
        // The detector union still lets the daemon's Secret-clear pass
        // scrub the alternatives before insert.
        self.scan_text_for_patterns(text, &mut reasons);
        for rep in &entry.pending_representations {
            match &rep.data {
                RepresentationDataRef::InlineText(rep_text) => {
                    if rep_text.as_str() != text {
                        self.scan_text_for_patterns(rep_text, &mut reasons);
                    }
                }
                // A file-URL alternative can itself carry a secret (a path
                // embedding an API-key-shaped token). Scan the joined paths
                // too — the primary FileList is already covered via `text`,
                // but an alternative `FilePaths` rep would otherwise go
                // unscanned and land in `entry_representations` unredacted.
                RepresentationDataRef::FilePaths(paths) => {
                    let joined = paths.join("\n");
                    if joined != text {
                        self.scan_text_for_patterns(&joined, &mut reasons);
                    }
                }
                RepresentationDataRef::DatabaseBlob(_) => {}
            }
        }

        let sensitivity = sensitivity_from_reasons(&reasons);

        SensitivityClassification {
            sensitivity,
            redacted_preview: matches!(sensitivity, Sensitivity::Private | Sensitivity::Secret)
                .then(|| make_preview(&self.redact(text), PREVIEW_MAX_CHARS)),
            reasons,
        }
    }

    /// Re-assess a single stored text body against the *current* policy.
    /// Convenience wrapper over [`Self::assess_semantic_texts`].
    #[must_use]
    pub fn assess_semantic_text(&self, text: &str, source: Option<&SourceApp>) -> Sensitivity {
        self.assess_semantic_texts(&[], &[text], source)
    }

    /// Re-assess an entry's stored text payloads against the *current*
    /// policy, for the semantic indexer.
    ///
    /// Capture-time classification is frozen into the row's `sensitivity`
    /// column, so an entry captured as `Public` stays `Public` even after the
    /// user adds a `regex_denylist` rule (or an app-denylist rule, or turns
    /// OTP detection on) that would match it today. The indexer must not
    /// trust that stale verdict when deciding what may reach the embedding
    /// model — it calls this with every persisted text projection of the
    /// entry and combines the result with the stored sensitivity, taking
    /// whichever is more restrictive.
    ///
    /// Every payload in both sets is scanned with the built-in detectors and
    /// the user rules; the sets differ only in how the entry-size ceiling
    /// treats them, mirroring the split `classify` makes at capture:
    ///
    /// - `sized` is charged to the ceiling, deduped by value, exactly as
    ///   `classify` sums the plain body, the rich-text markup, and the
    ///   `InlineText` representations.
    /// - `scan_only` is not. It covers what `classify` scans without
    ///   summing (the joined paths of a `FilePaths` representation) plus the
    ///   projections *computed from* `sized` — the normalized search text,
    ///   which is what would actually be embedded. Normalization folds case
    ///   and width and can hide a match the raw form shows, so the
    ///   projection must be scanned; but it adds no bytes to the entry, so
    ///   charging it would double-count the body and re-classify an entry
    ///   captured well under the limit as `Oversized`.
    ///
    /// Getting that split wrong is not a conservative error here: an
    /// `Oversized` verdict refuses the entry *and* tombstones it, so a
    /// spurious one drops it out of the index until its content changes.
    #[must_use]
    pub fn assess_semantic_texts(
        &self,
        scan_only: &[&str],
        sized: &[&str],
        source: Option<&SourceApp>,
    ) -> Sensitivity {
        let mut counted: Vec<&str> = sized.to_vec();
        counted.sort_unstable();
        counted.dedup();

        let mut reasons = Vec::new();
        let sized_len: usize = counted.iter().map(|s| s.len()).sum();
        if sized_len > self.max_entry_bytes {
            reasons.push(SensitivityReason::Oversized);
        }
        if let Some(source) = source
            && self.source_denylisted(source)
        {
            reasons.push(SensitivityReason::SourceAppDenylist);
        }
        let mut scanned: Vec<&str> = scan_only.iter().chain(sized.iter()).copied().collect();
        scanned.sort_unstable();
        scanned.dedup();
        for payload in scanned {
            self.scan_text_for_patterns(payload, &mut reasons);
        }
        sensitivity_from_reasons(&reasons)
    }

    /// Whether `source` matches any configured `app_denylist` rule.
    fn source_denylisted(&self, source: &SourceApp) -> bool {
        let source_text = [
            source.name.as_deref(),
            source.bundle_id.as_deref(),
            source.executable_path.as_deref(),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
        self.settings
            .app_denylist
            .iter()
            .any(|rule| rule_matches_source(rule, source, &source_text))
    }

    /// Run every built-in detector and the compiled user regex set against
    /// `text`, appending any matches to `reasons` without duplicates. Used
    /// by `classify` to fold each representation's content into a single
    /// sensitivity verdict.
    fn scan_text_for_patterns(&self, text: &str, reasons: &mut Vec<SensitivityReason>) {
        let push_once = |reason: SensitivityReason, reasons: &mut Vec<SensitivityReason>| {
            if !reasons.contains(&reason) {
                reasons.push(reason);
            }
        };
        if contains_private_key(text) {
            push_once(SensitivityReason::PrivateKeyPattern, reasons);
        }
        if contains_api_key(text) {
            push_once(SensitivityReason::ApiKeyPattern, reasons);
        }
        if contains_credit_card(text) {
            push_once(SensitivityReason::CreditCardPattern, reasons);
        }
        if self.settings.otp_detection && is_probable_otp(text) {
            push_once(SensitivityReason::OneTimePasswordPattern, reasons);
        }
        if self.user_regexes.iter().any(|regex| regex.is_match(text)) {
            push_once(SensitivityReason::UserRegex, reasons);
        }
    }

    /// Apply both the built-in secret patterns and the user-configured
    /// `regex_denylist` patterns to `text`. This is the canonical redaction
    /// surface — `redacted_preview` calls into it, and AI/clipboard flows
    /// should prefer it over the bare `redact_text` so user-supplied rules
    /// (e.g. internal ticket prefixes) are honoured everywhere a redacted
    /// copy might leave the trust boundary.
    pub fn redact(&self, text: &str) -> String {
        let mut redacted = redact_text(text);
        for regex in &self.user_regexes {
            redacted = regex.replace_all(&redacted, "[REDACTED]").into_owned();
        }
        redacted
    }

    /// Mutate `entry` so its persisted form matches the user-selected
    /// `SecretHandling` for `Sensitivity::Secret` entries. No-op for
    /// non-Secret classifications. Returns whether the caller should
    /// persist (`Persist`) or drop the entry (`Drop`).
    ///
    /// `StoreRedacted` (the default) rewrites `entry.content`, the
    /// SHA-256 content hash, the search preview, and the search document's
    /// normalized text / tokens to the redacted body so the durable copy on
    /// disk can never leak the raw secret. `StoreFull` keeps the original
    /// body (the explicit opt-in) but still rewrites the search preview to the
    /// redacted form, matching the default-DTO contract where a Secret row's
    /// body is hidden behind `include_text` while its preview is shown.
    /// `Block` returns `Drop` so the caller can audit and skip insertion.
    ///
    /// Rewriting `entry.search.preview` here makes the redaction self-contained
    /// at the core-API boundary: the daemon's capture/runtime paths already
    /// overwrite the preview with `classification.redacted_preview` before
    /// calling this, but a caller that invokes `apply_secret_handling` directly
    /// must not be able to persist a raw-secret preview under either policy.
    ///
    /// For the same reason, both persisting policies drop
    /// `pending_representations` and realign `representation_set_hash` to the
    /// (possibly redacted) primary body alone. The capture pipeline collects
    /// the source's HTML / RTF / plain alternatives there verbatim, so a
    /// `classify` that flagged the entry Secret because of a markup
    /// alternative would otherwise leave the raw secret in a side
    /// representation that `insert_pending_representations` persists — defeating
    /// the redaction the primary body just went through.
    pub fn apply_secret_handling(
        &self,
        entry: &mut ClipboardEntry,
        handling: SecretHandling,
    ) -> SecretAction {
        if !matches!(entry.sensitivity, Sensitivity::Secret) {
            return SecretAction::Persist;
        }
        let secret_in_markup_only = self.secret_in_markup_only(entry);
        match handling {
            SecretHandling::Block => {
                // Leave the entry untouched; the caller discards it.
                return SecretAction::Drop(SecretDropReason::BlockedBySetting);
            }
            SecretHandling::StoreFull => {
                // Keep the raw body (the user opted in) but scrub the preview
                // so the default DTO path — which shows the preview while
                // gating the body behind `include_text` — never surfaces the
                // raw secret.
                let raw = entry.plain_text().unwrap_or_default().to_owned();
                entry.search.preview = make_preview(&self.redact(&raw), PREVIEW_MAX_CHARS);
            }
            SecretHandling::StoreRedacted => {
                let raw = entry.plain_text().unwrap_or_default().to_owned();
                let redacted = self.redact(&raw);
                // Bail out *before* any mutation for the text-shaped primary
                // case whose entire body redacts away to `[REDACTED]` markers.
                // Persisting it would store a zero-information row, and because
                // the hash is re-keyed off the redacted bytes all such rows
                // dedup into one. Only the text fall-through is affected: an
                // Image's empty plain projection would trip `is_fully_redacted`
                // (guarded by its `contains` requirement) and a FileList keeps
                // list structure, so both are checked out here explicitly.
                // Mirror the Block arm — the entry is left completely unchanged
                // (no preview / search / content / hash edits) so the caller
                // can drop it as-is.
                if !matches!(
                    entry.content,
                    ClipboardContent::Image(_) | ClipboardContent::FileList(_)
                ) && is_fully_redacted(&redacted)
                {
                    return SecretAction::Drop(SecretDropReason::FullyRedacted);
                }
                let redacted_normalized = normalize_text(&redacted);
                // Scrub every text-shaped search surface so the index can never
                // carry the raw secret. For an image these derive from an empty
                // plain projection; recomputing them from the redacted body
                // keeps the standalone API self-contained either way. Match the
                // preview cap used by `classify`'s `redacted_preview` so this
                // yields the same scrubbed preview the daemon path produces.
                entry.search.preview = make_preview(&redacted, PREVIEW_MAX_CHARS);
                entry.search.tokens = redacted_normalized
                    .split_whitespace()
                    .map(ToOwned::to_owned)
                    .collect();
                entry.search.normalized_text = redacted_normalized;
                // Rewrite the stored body per content kind so a redaction can
                // never destroy a non-text payload (the old code overwrote
                // every Secret with `from_plain_text(redact(plain_text))`,
                // turning an image — whose `plain_text()` is `None` → `""` —
                // into an empty Text entry).
                match &mut entry.content {
                    // Binary primary: the image bytes can't carry a text
                    // secret, so the only secret lives in a markup alternative
                    // (dropped by the fall-through). Keep the bytes; their hash
                    // already keys off the binary payload (see `EntryFactory`).
                    ClipboardContent::Image(_) => {}
                    // A file path can itself be the secret (e.g. one embedding
                    // an API-key-shaped token), so redact every text field in
                    // place — but keep it a FileList rather than collapsing to
                    // an empty Text entry, and re-key the hash off the redacted
                    // display text (matching how `EntryFactory` hashes a file
                    // list). Alternatives are still dropped by the fall-through.
                    //
                    // FileList is deliberately exempt from the fully-redacted
                    // drop above: a redacted path list retains its list
                    // structure and item count, so it is not zero-information
                    // even when every path redacts away, and a single fully
                    // redacted path is rare enough that dropping file lists
                    // would risk false drops of legitimately captured paths.
                    ClipboardContent::FileList(list) => {
                        for path in &mut list.paths {
                            *path = self.redact(path);
                        }
                        list.display_text = self.redact(&list.display_text);
                        entry.metadata.content_hash =
                            ContentHash::sha256(list.display_text.as_bytes());
                    }
                    // Text-shaped primary: the secret is in the body itself, so
                    // rewrite it to the redacted text and re-key the hash so
                    // dedup matches what's actually persisted.
                    _ => {
                        entry.metadata.content_hash = ContentHash::sha256(redacted.as_bytes());
                        entry.content = ClipboardContent::from_plain_text(redacted);
                    }
                }
            }
        }
        // Both StoreFull and StoreRedacted fall through here (Block returned
        // above). The source's HTML / RTF / plain alternatives still hold the
        // raw secret verbatim — drop them and realign the set hash to the
        // (now possibly redacted) primary so storage falls back to its
        // primary-only insert path and no alternative can leak the secret.
        entry.pending_representations.clear();
        entry.metadata.representation_set_hash = Some(if secret_in_markup_only {
            // The body reads as harmless text. Were it one entry with a copy
            // of just that text, the copy would turn secret with it.
            entry.metadata.content_hash.clone()
        } else {
            primary_only_set_hash(&entry.content, &entry.metadata.content_hash)
        });
        SecretAction::Persist
    }

    /// Whether redaction finds nothing in the body of an entry that also
    /// carries markup, so what made it secret is in the markup.
    fn secret_in_markup_only(&self, entry: &ClipboardEntry) -> bool {
        let body = entry.plain_text().unwrap_or_default();
        entry
            .pending_representations
            .iter()
            .any(|rep| rep.mime_type != "text/plain")
            && self.redact(body) == body
    }
}

/// Fold matched reasons into the final sensitivity verdict. Shared by
/// capture-time `classify` and the indexer's `assess_semantic_text` so the
/// two can never drift on how a reason maps to a severity.
fn sensitivity_from_reasons(reasons: &[SensitivityReason]) -> Sensitivity {
    if reasons.iter().any(|reason| {
        matches!(
            reason,
            SensitivityReason::SourceAppDenylist
                | SensitivityReason::Oversized
                | SensitivityReason::UserRegex
                | SensitivityReason::OneTimePasswordPattern
        )
    }) {
        // UserRegex matches drop the entry entirely — the privacy UI
        // promises "Captures matching any pattern are dropped", so a
        // user who configures `regex_denylist` must never see that
        // text persisted to SQLite (even as a redacted body). A detected
        // one-time code is dropped the same way, whatever the secret
        // handling: the setting promises codes are not kept, and "store as
        // is" must not turn into keeping the raw code.
        Sensitivity::Blocked
    } else if reasons.iter().any(|reason| {
        matches!(
            reason,
            SensitivityReason::PrivateKeyPattern
                | SensitivityReason::ApiKeyPattern
                | SensitivityReason::CreditCardPattern
        )
    }) {
        Sensitivity::Secret
    } else if !reasons.is_empty() {
        Sensitivity::Private
    } else {
        Sensitivity::Public
    }
}

/// Match a single [`AppDenyRule`] against the observed `SourceApp`.
///
/// `SourceApp` rules compare the typed identifier against the
/// corresponding `SourceApp` field with case-insensitive exact match:
/// drift-free in the common "block this bundle ID" case.
/// `Pattern` rules retain the legacy substring behaviour on the
/// joined `name + bundle_id + executable_path` blob so existing
/// free-text entries keep working without a settings migration.
fn rule_matches_source(rule: &AppDenyRule, source: &SourceApp, source_text_lower: &str) -> bool {
    match rule {
        AppDenyRule::Pattern { value } => {
            let needle = value.trim().to_lowercase();
            !needle.is_empty() && source_text_lower.contains(&needle)
        }
        AppDenyRule::SourceApp { kind, value, .. } => {
            let target = value.trim();
            if target.is_empty() {
                return false;
            }
            match kind {
                SourceAppIdKind::MacosBundleId => source
                    .bundle_id
                    .as_deref()
                    .is_some_and(|bid| bid.eq_ignore_ascii_case(target)),
                // Normalise the rule value the way `windows_exe_basename`
                // normalises the observed path, so `KeePass.exe` and
                // `keepass` both match `C:\...\KeePass.exe`.
                SourceAppIdKind::WindowsExeName => source
                    .executable_path
                    .as_deref()
                    .and_then(windows_exe_basename)
                    .zip(windows_exe_basename(target))
                    .is_some_and(|(observed, rule)| observed == rule),
                SourceAppIdKind::WindowsExecutablePath => source
                    .executable_path
                    .as_deref()
                    .is_some_and(|path| normalize_exe_path(path) == normalize_exe_path(target)),
                // Linux desktop / Flatpak / X11 WM_CLASS are reserved
                // for a future X11 path; the Wayland adapter currently
                // returns `Ok(None)` for the frontmost app, so these
                // never fire on real hardware. Match against bundle_id
                // (`org.example.App`) or name as a best-effort hook so
                // a forward-looking config does not start out broken.
                SourceAppIdKind::LinuxDesktopId
                | SourceAppIdKind::LinuxFlatpakId
                | SourceAppIdKind::X11WmClass => {
                    let id_match = source
                        .bundle_id
                        .as_deref()
                        .is_some_and(|bid| bid.eq_ignore_ascii_case(target));
                    let name_match = source
                        .name
                        .as_deref()
                        .is_some_and(|name| name.eq_ignore_ascii_case(target));
                    id_match || name_match
                }
            }
        }
    }
}

/// Lowercased basename of a Windows-style executable path, with the
/// `.exe` suffix stripped. Accepts both `\` and `/` separators so a
/// user-pasted path normalises the same regardless of how it was
/// captured.
fn windows_exe_basename(path: &str) -> Option<String> {
    let trimmed = path.trim().trim_end_matches(['\\', '/']);
    if trimmed.is_empty() {
        return None;
    }
    let basename = trimmed.rsplit(['\\', '/']).next().unwrap_or(trimmed);
    let lower = basename.to_lowercase();
    Some(lower.strip_suffix(".exe").unwrap_or(&lower).to_owned())
}

/// Normalise a Windows-style executable path for case-insensitive
/// equality. Collapses separators to `\` and lowercases the result —
/// intentionally minimal because deeper normalisation (`Program Files
/// (x86)` / `%LOCALAPPDATA%` / MSIX) adds complexity without
/// increasing confidence that two paths name the same binary.
fn normalize_exe_path(path: &str) -> String {
    path.trim().replace('/', "\\").to_lowercase()
}

/// Compile a user-provided `regex_denylist` pattern with the DoS-resistant
/// limits applied.
///
/// The default `regex` crate compile is generous (10 MiB DFA, no
/// source-length cap), so a hostile pattern can still gobble RAM or
/// trigger near-pathological match times via `(.+)+`-shaped nesting. We
/// cap the pattern source length, the parenthesis nesting (the lever
/// that catastrophic-backtracking constructions rely on), and the
/// compiled-state size so a misconfigured rule cannot wedge the daemon.
pub fn compile_user_regex(pattern: &str) -> Result<Regex> {
    if pattern.len() > MAX_USER_REGEX_LEN {
        return Err(AppError::Policy(format!(
            "regex_denylist entry exceeds {MAX_USER_REGEX_LEN}-byte limit",
        )));
    }
    let nesting = max_paren_nesting(pattern);
    if nesting > MAX_USER_REGEX_NESTING {
        return Err(AppError::Policy(format!(
            "regex_denylist entry has nesting depth {nesting} (limit {MAX_USER_REGEX_NESTING}); reduce parenthesised groups",
        )));
    }
    RegexBuilder::new(pattern)
        .size_limit(USER_REGEX_SIZE_LIMIT)
        .dfa_size_limit(USER_REGEX_DFA_SIZE_LIMIT)
        .build()
        .map_err(|err| AppError::Policy(redacted_regex_build_error(pattern, &err)))
}

/// Build a rejection message for a `regex_denylist` pattern that fails to
/// compile, without echoing the pattern body.
///
/// A denylist pattern describes the *shape of the secrets the user wants to
/// keep out of storage*, so it must not be logged or audited verbatim — and
/// the `regex` crate's own error `Display` quotes the offending pattern with a
/// caret, which would leak it just as surely as our own format string did. We
/// surface only a short prefix and the byte length (enough to identify which
/// rule the user must fix in the settings UI, where they can already see their
/// own patterns) plus a coarse reason derived from the error kind.
fn redacted_regex_build_error(pattern: &str, err: &regex::Error) -> String {
    let prefix: String = pattern.chars().take(8).collect();
    let detail = match err {
        regex::Error::CompiledTooBig(limit) => {
            format!("compiles to more than {limit} bytes")
        }
        _ => "is not a valid regular expression".to_owned(),
    };
    format!(
        "regex_denylist entry (prefix {prefix:?}, {} bytes) {detail}",
        pattern.len(),
    )
}

/// Deepest group nesting in `pattern`, measured on the parsed syntax tree.
///
/// Scanning for parentheses miscounts: a `)` inside a character class such as
/// `[)]` or in an `(?x)` comment is a literal, yet it closed a group for the
/// scanner, so stacked quantified groups could slip under the limit. A pattern
/// that does not parse counts as 0 and is rejected by the compile step, which
/// reports it without echoing the pattern.
fn max_paren_nesting(pattern: &str) -> usize {
    regex_syntax::ast::parse::Parser::new()
        .parse(pattern)
        .map_or(0, |ast| group_depth(&ast))
}

fn group_depth(ast: &regex_syntax::ast::Ast) -> usize {
    use regex_syntax::ast::Ast;
    match ast {
        Ast::Group(group) => 1 + group_depth(&group.ast),
        Ast::Repetition(repetition) => group_depth(&repetition.ast),
        Ast::Alternation(alternation) => {
            alternation.asts.iter().map(group_depth).max().unwrap_or(0)
        }
        Ast::Concat(concat) => concat.asts.iter().map(group_depth).max().unwrap_or(0),
        _ => 0,
    }
}

/// Whether a redacted body carries no information beyond `[REDACTED]` markers.
///
/// True iff `redacted` contains at least one `[REDACTED]` marker AND removing
/// every `[REDACTED]` occurrence leaves only whitespace. The `contains`
/// requirement guards the empty-string case: an image's empty plain projection
/// redacts to `""`, which must NOT count as fully redacted (there was no
/// secret text to begin with).
///
/// Fully redacted (drop): `"[REDACTED]"`, `" [REDACTED]\n"`,
/// `"[REDACTED]\n[REDACTED]"`.
/// Not fully redacted (keep): `"token = [REDACTED]"` and
/// `"[REDACTED], [REDACTED]"` — residual non-whitespace structure
/// (surrounding text or punctuation) persists conservatively so we never drop
/// an entry that still carries context around the redacted span.
fn is_fully_redacted(redacted: &str) -> bool {
    const MARKER: &str = "[REDACTED]";
    redacted.contains(MARKER) && redacted.replace(MARKER, "").trim().is_empty()
}

pub fn redact_text(text: &str) -> String {
    // Strip the multi-line PEM block first so the inner base64 body can't
    // collide with the API-key heuristics below (which would otherwise leave
    // half the key visible).
    let mut redacted = redact_private_keys(text);
    redacted = redact_credit_cards(&redacted);
    for regex in sensitive_regexes() {
        redacted = regex.replace_all(&redacted, "[REDACTED]").into_owned();
    }
    // OTP is recognised when the *whole* trimmed body is a 6–8 digit run, so
    // redaction mirrors the classifier: only kicks in when the entry itself
    // is the OTP, never against arbitrary 6–8 digit runs in prose (which
    // would maul timestamps, page counts, etc.). Note: *classification* of a
    // digit-only body as OTP is gated by `AppSettings::otp_detection`, but this
    // standalone redactor deliberately keeps scrubbing OTP-shaped bodies
    // regardless — it is settings-independent and stays conservative so any
    // caller redacting a body before it leaves the trust boundary never leaks
    // an OTP just because the classifier's heuristic was disabled. For the
    // same reason it checks the bare shape and ignores the classifier's
    // calendar-date exemption: a real code that happens to read as a date
    // is still scrubbed here.
    if is_otp_shaped(&redacted) {
        redacted = redact_full_body(&redacted);
    }
    redacted
}

fn sensitive_regexes() -> &'static [Regex] {
    static SENSITIVE: OnceLock<Vec<Regex>> = OnceLock::new();
    SENSITIVE.get_or_init(|| {
        [
            r"AKIA[0-9A-Z]{16}",
            r"github_pat_[A-Za-z0-9_]{20,}",
            r"gh[pousr]_[A-Za-z0-9_]{20,}",
            r"eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}",
            // The optional quote after the key name admits the closing quote
            // of a JSON / quoted-YAML key (`"password": "…"`), which would
            // otherwise sit between the name and the separator and keep the
            // most common serialised form from ever matching. A quoted value
            // is consumed up to its closing quote, never past the line, so a
            // space, the other quote character, or an escaped quote inside it
            // cannot cut the match short and leave the rest of the secret
            // behind; the closing quote itself is left in place. Escapes
            // follow the config formats a secret is usually copied from: a
            // double-quoted value (JSON, YAML, TOML basic strings) honours
            // backslash escapes, while a single-quoted one (YAML, TOML literal
            // strings, shell) treats a backslash as a plain character and
            // `''` as an escaped quote. An unquoted value still runs to the
            // next quote or whitespace.
            r#"(?i)(api[_-]?key|token|secret|password)['"]?\s*[:=]\s*(?:"(?:[^"\\\n]|\\.){8,}|'(?:[^'\n]|''){8,}|[^'"\s]{8,})"#,
        ]
        .iter()
        // These are static, test-covered patterns: a compile failure is a
        // programming error, and silently dropping the broken one (the old
        // `filter_map(.ok())`) would fail open by skipping that detector on
        // a security path. Panic instead, like the other built-in regexes.
        .map(|pattern| Regex::new(pattern).expect("built-in sensitive regex compiles"))
        .collect()
    })
}

/// Private-key spans shared by the detector and the redactor, so anything
/// classified as `PrivateKeyPattern` is also scrubbed by `redact_text`.
///
/// - PEM and `OpenPGP` armour: `-----BEGIN … PRIVATE KEY-----` (or
///   `PRIVATE KEY BLOCK-----` for `gpg --export-secret-keys --armor`)
///   through the matching END marker.
/// - `PuTTY` `.ppk`: the `PuTTY-User-Key-File-<n>:` header through the
///   `Private-MAC:` (v2/v3) or `Private-Hash:` (v1) trailer line.
///
/// The closing marker only counts at the start of a line (after optional
/// indentation, for keys pasted into YAML or code; `\n`, `\r\n` and a bare
/// `\r`, which `PuTTY` also accepts, all end a line): both formats carry a
/// free-form `Comment:` header that may itself contain the marker text, and
/// ending the span there would leave the key body in place. Both fall back
/// to end-of-input (`\z`) when no closing line is found — a truncated key,
/// or one whose newlines were stripped — so a key is flagged as soon as its
/// opening marker appears and the redactor never leaves its tail behind.
fn private_key_regex() -> &'static Regex {
    static PRIVATE_KEY: OnceLock<Regex> = OnceLock::new();
    PRIVATE_KEY.get_or_init(|| {
        Regex::new(concat!(
            r"(?smR)-----BEGIN[^\r\n-]*PRIVATE KEY(?: BLOCK)?-----.*?(?:^[ \t]*-----END[^\r\n-]*PRIVATE KEY(?: BLOCK)?-----|\z)",
            r"|PuTTY-User-Key-File-\d+:.*?(?:^[ \t]*Private-(?:MAC|Hash):[^\r\n]*|\z)",
        ))
        .expect("private-key regex compiles")
    })
}

fn redact_private_keys(text: &str) -> String {
    private_key_regex()
        .replace_all(text, "[REDACTED]")
        .into_owned()
}

fn redact_full_body(text: &str) -> String {
    // Preserve the surrounding whitespace so consumers that rely on
    // newline-delimited entries don't see a layout shift after redaction.
    let leading = text.len() - text.trim_start().len();
    let trailing = text.len() - text.trim_end().len();
    let mut out = String::with_capacity(leading + "[REDACTED]".len() + trailing);
    out.push_str(&text[..leading]);
    out.push_str("[REDACTED]");
    out.push_str(&text[text.len() - trailing..]);
    out
}

fn contains_private_key(text: &str) -> bool {
    private_key_regex().is_match(text)
}

fn contains_api_key(text: &str) -> bool {
    sensitive_regexes().iter().any(|regex| regex.is_match(text))
}

/// Whether the whole trimmed `text` is a 6–8 digit ASCII run — the shape of
/// a one-time code, before any exemption for numbers that are more likely
/// something else.
fn is_otp_shaped(text: &str) -> bool {
    let trimmed = text.trim();
    trimmed.len() >= 6 && trimmed.len() <= 8 && trimmed.chars().all(|ch| ch.is_ascii_digit())
}

/// The classifier's OTP verdict: an OTP-shaped body that is not a compact
/// calendar date. The date exemption only decides whether a clip is stored
/// as-is; `redact_text` keeps scrubbing every OTP-shaped body.
fn is_probable_otp(text: &str) -> bool {
    is_otp_shaped(text) && !is_compact_calendar_date(text.trim())
}

/// Whether an all-digit `text` reads as a real `YYYYMMDD` date between 1900
/// and 2099 (e.g. `20260923`).
///
/// Compact dates are a common thing to copy — file names, log folders,
/// release tags — and an 8-digit one is otherwise indistinguishable from an
/// 8-digit one-time code, so it used to be classified as an OTP and dropped.
/// The trade-off is that a real code which happens to read as a date is
/// stored as-is, like any code copied with `otp_detection` off.
/// Only about 0.07% of random 8-digit codes form such a date, so excluding
/// them costs almost no OTP coverage. Six-digit `YYMMDD` is not excluded: it
/// would match several percent of 6-digit codes, the most common OTP length.
fn is_compact_calendar_date(text: &str) -> bool {
    if text.len() != 8 {
        return false;
    }
    let (Ok(year), Ok(month), Ok(day)) = (
        text[..4].parse::<u32>(),
        text[4..6].parse::<u32>(),
        text[6..].parse::<u32>(),
    ) else {
        return false;
    };
    let is_leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days_in_month = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap => 29,
        2 => 28,
        _ => return false,
    };
    (1900..=2099).contains(&year) && (1..=days_in_month).contains(&day)
}

#[cfg(test)]
mod tests;
