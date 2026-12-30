use std::str::FromStr;

use nagori_core::{
    AppError, ClipboardContent, ClipboardEntry, ContentHash, ContentKind, EntryId, EntryLifecycle,
    EntryMetadata, HashAlgorithm, MatchCandidate, Result, SearchCandidate, SearchDocument,
    Sensitivity, SourceApp, TextMatch, joins_as_text,
};
use nagori_search::normalize_text;
use rusqlite::Row;
use time::{OffsetDateTime, UtcOffset, format_description::well_known::Rfc3339};

pub(crate) fn row_to_entry(row: &Row<'_>) -> rusqlite::Result<ClipboardEntry> {
    let id = EntryId::from_str(&row.get::<_, String>("id")?)
        .map_err(|err| rusqlite::Error::ToSqlConversionFailure(Box::new(err)))?;
    let content_json: String = row.get("content_json")?;
    let content: ClipboardContent = serde_json::from_str(&content_json)
        .map_err(|err| rusqlite::Error::ToSqlConversionFailure(Box::new(err)))?;
    let hash = ContentHash {
        algorithm: HashAlgorithm::Sha256,
        value: row.get("content_hash")?,
    };
    let representation_set_hash = row
        .get::<_, Option<String>>("representation_set_hash")?
        .filter(|value| !value.is_empty())
        .map(|value| ContentHash {
            algorithm: HashAlgorithm::Sha256,
            value,
        });
    let source = {
        let name: Option<String> = row.get("source_app_name")?;
        let bundle_id: Option<String> = row.get("source_bundle_id")?;
        let executable_path: Option<String> = row.get("source_executable_path")?;
        (name.is_some() || bundle_id.is_some() || executable_path.is_some()).then_some(SourceApp {
            name,
            bundle_id,
            executable_path,
        })
    };
    let metadata = EntryMetadata {
        created_at: parse_time(&row.get::<_, String>("created_at")?)?,
        updated_at: parse_time(&row.get::<_, String>("updated_at")?)?,
        last_used_at: parse_opt_time(row.get("last_used_at")?)?,
        use_count: row.get::<_, u32>("use_count")?,
        source,
        content_hash: hash,
        representation_set_hash,
    };
    let sensitivity = parse_sensitivity_strict(&row.get::<_, String>("sensitivity")?)?;
    let preview = optional_text_column(row, "preview")?.unwrap_or_else(|| {
        rebuild_from_body(&content, sensitivity, |text| {
            nagori_core::make_preview(text, nagori_core::PREVIEW_MAX_CHARS)
        })
    });
    let normalized_text = optional_text_column(row, "normalized_text")?
        .unwrap_or_else(|| rebuild_from_body(&content, sensitivity, normalize_text));
    let search = SearchDocument {
        entry_id: id,
        title: optional_text_column(row, "title")?,
        preview,
        normalized_text,
        tokens: Vec::new(),
        language: optional_text_column(row, "language")?,
    };
    Ok(ClipboardEntry {
        id,
        content,
        metadata,
        search,
        sensitivity,
        lifecycle: EntryLifecycle {
            pinned: row.get::<_, i64>("pinned")? != 0,
            archived: row.get::<_, i64>("archived")? != 0,
            deleted_at: parse_opt_time(row.get("deleted_at")?)?,
            expires_at: parse_opt_time(row.get("expires_at")?)?,
        },
        // `pending_representations` lives in `entry_representations` after
        // insert and is `#[serde(skip)]` on the model — round-tripping
        // through the DB never repopulates it.
        pending_representations: Vec::new(),
    })
}

/// Read a nullable text column that a projection may omit.
///
/// A column the query never selected, or a NULL from the `search_documents`
/// LEFT JOIN when the row has no document yet, reads as `None` so the caller
/// can rebuild it. Any other failure (a value of the wrong type, a decode
/// error) is a damaged row and surfaces as an error instead of being papered
/// over with a value rebuilt from the body.
fn optional_text_column(row: &Row<'_>, column: &str) -> rusqlite::Result<Option<String>> {
    match row.get::<_, Option<String>>(column) {
        Ok(value) => Ok(value),
        Err(rusqlite::Error::InvalidColumnName(_)) => Ok(None),
        Err(err) => Err(err),
    }
}

/// Rebuild a missing search column from the body, unless the row is
/// `Secret` or `Blocked`.
///
/// A `Secret` row kept under `StoreFull` holds the raw body while its stored
/// preview is the redacted form, so deriving the column from the body would
/// undo that redaction. Those rows get an empty value instead.
fn rebuild_from_body(
    content: &ClipboardContent,
    sensitivity: Sensitivity,
    rebuild: impl FnOnce(&str) -> String,
) -> String {
    if matches!(sensitivity, Sensitivity::Secret | Sensitivity::Blocked) {
        return String::new();
    }
    rebuild(content.plain_text().unwrap_or_default())
}

/// Search-path projection of a candidate row into the fields ranking reads.
///
/// `candidate_content_json` is a CASE-gated copy of `content_json` emitted only
/// for image rows whose result needs pixel dimensions. Text-shaped candidates
/// never deserialize a body, and `normalized_text` never appears in this row.
pub(crate) fn row_to_candidate(row: &Row<'_>) -> rusqlite::Result<SearchCandidate> {
    let entry_id = EntryId::from_str(&row.get::<_, String>("id")?)
        .map_err(|err| rusqlite::Error::ToSqlConversionFailure(Box::new(err)))?;
    let content_kind = parse_kind_strict(&row.get::<_, String>("content_kind")?)?;
    let content: Option<ClipboardContent> = row
        .get::<_, Option<String>>("candidate_content_json")?
        .map(|json| {
            serde_json::from_str(&json)
                .map_err(|err| rusqlite::Error::ToSqlConversionFailure(Box::new(err)))
        })
        .transpose()?;
    let (image_width, image_height) = match &content {
        Some(ClipboardContent::Image(image)) => (image.width, image.height),
        _ => (None, None),
    };
    let preview: String = row.get("preview")?;
    let preview = if row.get::<_, i64>("preview_is_fallback")? != 0 {
        // The SQL fallback is a bounded raw slice of the body; shape it like
        // the stored previews (collapsed whitespace, ellipsis on truncation).
        nagori_core::make_preview(&preview, nagori_core::PREVIEW_MAX_CHARS)
    } else {
        preview
    };
    let sensitivity = parse_sensitivity_strict(&row.get::<_, String>("sensitivity")?)?;
    let content_hash = if joins_as_text(content_kind, sensitivity) {
        Some(row.get("content_hash")?)
    } else {
        None
    };
    Ok(SearchCandidate {
        entry_id,
        preview,
        language: row.get("language")?,
        content_kind,
        created_at: parse_time(&row.get::<_, String>("created_at")?)?,
        use_count: row.get("use_count")?,
        pinned: row.get::<_, i64>("pinned")? != 0,
        sensitivity,
        source_app_name: row.get("source_app_name")?,
        image_width,
        image_height,
        label: row.get("label")?,
        content_hash,
    })
}

/// Read the columns of `super::search::match_columns`, by position: a search
/// decodes thousands of these rows, and looking a column up by name compares
/// it with every name before it.
pub(crate) fn row_to_match(row: &Row<'_>) -> rusqlite::Result<MatchCandidate> {
    let entry_id = EntryId::from_str(row.get_ref(0)?.as_str()?)
        .map_err(|err| rusqlite::Error::ToSqlConversionFailure(Box::new(err)))?;
    let char_count: i64 = row.get(6)?;
    Ok(MatchCandidate {
        entry_id,
        content_kind: parse_kind_strict(row.get_ref(1)?.as_str()?)?,
        created_at: parse_time(row.get_ref(2)?.as_str()?)?,
        use_count: row.get(3)?,
        pinned: row.get::<_, i64>(4)? != 0,
        source_app_name: row.get(5)?,
        normalized_char_count: usize::try_from(char_count).map_err(|err| {
            rusqlite::Error::FromSqlConversionFailure(
                6,
                rusqlite::types::Type::Integer,
                Box::new(err),
            )
        })?,
        text_match: text_match_column(row, 7)?,
        label_match: text_match_column(row, 8)?,
    })
}

fn text_match_column(row: &Row<'_>, index: usize) -> rusqlite::Result<TextMatch> {
    match row.get::<_, i64>(index)? {
        0 => Ok(TextMatch::None),
        1 => Ok(TextMatch::Substring),
        2 => Ok(TextMatch::Prefix),
        3 => Ok(TextMatch::Exact),
        value => Err(rusqlite::Error::FromSqlConversionFailure(
            index,
            rusqlite::types::Type::Integer,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("invalid match value {value}"),
            )),
        )),
    }
}

pub(crate) const fn kind_to_str(kind: ContentKind) -> &'static str {
    match kind {
        ContentKind::Text => "text",
        ContentKind::Url => "url",
        ContentKind::Code => "code",
        ContentKind::Image => "image",
        ContentKind::FileList => "file_list",
        ContentKind::RichText => "rich_text",
        ContentKind::Unknown => "unknown",
    }
}

/// Strict reverse of [`kind_to_str`], mirroring [`parse_sensitivity_strict`]:
/// a label this build doesn't know means the schema drifted ahead of it or the
/// column was tampered with, so surface the error instead of coercing the row
/// into [`ContentKind::Unknown`].
pub(crate) fn parse_kind_strict(value: &str) -> rusqlite::Result<ContentKind> {
    match value {
        "text" => Ok(ContentKind::Text),
        "url" => Ok(ContentKind::Url),
        "code" => Ok(ContentKind::Code),
        "image" => Ok(ContentKind::Image),
        "file_list" => Ok(ContentKind::FileList),
        "rich_text" => Ok(ContentKind::RichText),
        "unknown" => Ok(ContentKind::Unknown),
        other => Err(rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(AppError::storage(format!(
                "unknown content_kind label in DB row: {other:?}"
            ))),
        )),
    }
}

pub(crate) const fn sensitivity_to_str(sensitivity: Sensitivity) -> &'static str {
    match sensitivity {
        Sensitivity::Unknown => "unknown",
        Sensitivity::Public => "public",
        Sensitivity::Private => "private",
        Sensitivity::Secret => "secret",
        Sensitivity::Blocked => "blocked",
    }
}

/// Strict variant for `row_to_entry`. Refuses to coerce a foreign sensitivity
/// label into `Unknown` — a stray value in the DB column means either the
/// schema has drifted ahead of this build (in which case we should refuse
/// to open instead of misclassifying secret rows as `Unknown`) or the column
/// has been tampered with. Either way, returning an error surfaces the issue
/// instead of silently downgrading the sensitivity guard.
pub(crate) fn parse_sensitivity_strict(value: &str) -> rusqlite::Result<Sensitivity> {
    match value {
        "public" => Ok(Sensitivity::Public),
        "private" => Ok(Sensitivity::Private),
        "secret" => Ok(Sensitivity::Secret),
        "blocked" => Ok(Sensitivity::Blocked),
        "unknown" => Ok(Sensitivity::Unknown),
        other => Err(rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(AppError::storage(format!(
                "unknown sensitivity label in DB row: {other:?}"
            ))),
        )),
    }
}

/// Protection-priority rank for [`Sensitivity`], used by the dedupe path to
/// merge the stored row's sensitivity with a re-captured snapshot's. Higher
/// means more protected. Ordering matters for privacy: an unclassified
/// re-capture of the same bytes (e.g. CLI `add`, which never runs the
/// classifier) must not demote a `Secret` row back to `Unknown` and re-expose
/// it through default listings, previews, and embedding.
pub(crate) const fn sensitivity_rank(sensitivity: Sensitivity) -> u8 {
    match sensitivity {
        Sensitivity::Unknown => 0,
        Sensitivity::Public => 1,
        Sensitivity::Private => 2,
        Sensitivity::Secret => 3,
        Sensitivity::Blocked => 4,
    }
}

pub(crate) fn bool_int(value: bool) -> i64 {
    i64::from(value)
}

/// Render the user's normalized query into an FTS5 MATCH expression.
///
/// Each surviving token is wrapped in `"..."` so FTS5 treats it as a
/// phrase string rather than a bareword that could parse as an operator.
/// We *also* split on the FTS5 metacharacters `(`, `)`, `:`, `*`, and `"`
/// in addition to whitespace: a bareword like `foo:bar` would tokenize
/// fine inside quotes, but a query consisting solely of those chars
/// (e.g. `(` or `:`) previously produced `"("` — a phrase that the
/// tokenizer collapses to zero tokens, raising an FTS5 syntax error at
/// runtime. Stripping them at split time keeps the resulting expression
/// well-formed and removes any path for an unmatched `"` or
/// column-filter `:` to leak through unescaped. Empty fragments are
/// discarded so a query of pure punctuation returns the empty string,
/// which the caller treats as "no FTS candidates".
///
/// [`nagori_core::FtsQueryMode::AsciiPrefix`] appends the FTS5 prefix marker
/// outside the closing quote for pure ASCII-alphanumeric fragments of at
/// least three bytes (`"clip"*`). The provider admits whole-token hits ahead
/// of prefix-only ones itself (see `fulltext_candidates`), so the expression
/// stays a plain implicit-AND phrase list. Keeping the marker out of user input
/// preserves the escaping guarantee, while short, punctuation-bearing, and
/// non-ASCII phrases retain the whole-token form. The minimum length prevents
/// one- and two-character prefixes from expanding across most of a dense
/// vocabulary before `bm25` can apply the candidate limit.
pub(crate) fn fts_query(query: &str, mode: nagori_core::FtsQueryMode) -> String {
    const MIN_PREFIX_BYTES: usize = 3;

    query
        .split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | ':' | '*' | '"'))
        .filter(|part| !part.is_empty())
        .map(|part| {
            let prefix = matches!(mode, nagori_core::FtsQueryMode::AsciiPrefix)
                && part.len() >= MIN_PREFIX_BYTES
                && part.chars().all(|ch| ch.is_ascii_alphanumeric());
            if prefix {
                format!("\"{part}\"*")
            } else {
                format!("\"{part}\"")
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Renders a timestamp as a fixed-width UTC RFC 3339 string for storage:
/// `YYYY-MM-DDTHH:MM:SS.nnnnnnnnnZ`, always nine fractional digits.
///
/// Every timestamp comparison in storage — retention sweeps (`created_at <
/// cutoff`), period filters (`created_at >= after`), recency ordering (`ORDER
/// BY created_at DESC`) — is a lexicographic string comparison, which is only
/// sound when every value has the same layout:
///
/// - The value is pinned to UTC before formatting. A mix of `Z` and `+09:00`
///   renderings would sort by wall-clock text rather than instant.
/// - The fractional part is never trimmed. The well-known `Rfc3339` format
///   drops trailing zeros, so `…:01Z` (a whole second) sorted after
///   `…:01.5Z` because `Z` follows `.` in ASCII, and `…:01.5Z` after
///   `…:01.500001Z` because `Z` follows `0`.
///
/// The columns storage compares were rewritten to this layout by the
/// `NORMALIZE_TIMESTAMP_WIDTH` migration. Reading still goes through the
/// `Rfc3339` parser, which accepts both layouts.
///
/// Fails, like the `Rfc3339` formatter, for a year outside `0000..=9999`.
pub(crate) fn format_time(value: OffsetDateTime) -> Result<String> {
    let utc = value.to_offset(UtcOffset::UTC);
    let year = utc.year();
    if !(0..=9999).contains(&year) {
        return Err(AppError::storage(format!(
            "timestamp year {year} is outside the storable range 0000..=9999"
        )));
    }
    Ok(format!(
        "{year:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:09}Z",
        u8::from(utc.month()),
        utc.day(),
        utc.hour(),
        utc.minute(),
        utc.second(),
        utc.nanosecond(),
    ))
}

pub(crate) fn format_opt_time(value: Option<OffsetDateTime>) -> Result<Option<String>> {
    value.map(format_time).transpose()
}

fn parse_time(value: &str) -> rusqlite::Result<OffsetDateTime> {
    OffsetDateTime::parse(value, &Rfc3339)
        .map_err(|err| rusqlite::Error::ToSqlConversionFailure(Box::new(err)))
}

// Callers receive `Option<String>` directly from `row.get`; taking ownership avoids extra rebinding.
#[allow(clippy::needless_pass_by_value)]
fn parse_opt_time(value: Option<String>) -> rusqlite::Result<Option<OffsetDateTime>> {
    value.as_deref().map(parse_time).transpose()
}

pub(crate) fn storage_err(err: rusqlite::Error) -> AppError {
    // Keep the rendered message for display parity, and the typed error in
    // the `#[source]` chain so callers can classify the root cause (e.g.
    // `SQLITE_BUSY` vs schema corruption) without string matching.
    AppError::storage_with(err.to_string(), err)
}

/// Whether `err` is `SQLite` reporting the database busy or locked.
///
/// Another connection held a lock past `busy_timeout`, or a lock upgrade was
/// refused. Such a failure is transient, so a background pass may try the
/// same work again instead of giving up.
#[must_use]
pub fn is_busy(err: &AppError) -> bool {
    let mut cause: Option<&(dyn std::error::Error + 'static)> = Some(err);
    while let Some(current) = cause {
        if let Some(rusqlite::Error::SqliteFailure(failure, _)) =
            current.downcast_ref::<rusqlite::Error>()
            && matches!(
                failure.code,
                rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
            )
        {
            return true;
        }
        cause = current.source();
    }
    false
}

pub(crate) fn json_err(err: serde_json::Error) -> AppError {
    AppError::storage_with(err.to_string(), err)
}

// `PoisonError` owns the guard (not `Send`/`'static`), so only the message
// survives here.
pub(crate) fn lock_err<T>(err: &std::sync::PoisonError<T>) -> AppError {
    AppError::storage(err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(unix: i64) -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(unix).unwrap()
    }

    fn tokyo(unix: i64) -> OffsetDateTime {
        utc(unix).to_offset(UtcOffset::from_hms(9, 0, 0).unwrap())
    }

    #[test]
    fn format_time_normalises_offset_to_utc() {
        // The same instant carried as a `+09:00` value must serialise to the
        // identical UTC string as the UTC value, with no offset suffix left in.
        let instant = 1_780_000_000;
        assert_eq!(
            format_time(tokyo(instant)).unwrap(),
            format_time(utc(instant)).unwrap()
        );
        assert!(!format_time(tokyo(instant)).unwrap().contains('+'));
    }

    #[test]
    fn format_time_keeps_instants_lexicographically_ordered() {
        // An earlier instant expressed with a positive offset must still sort
        // before a later UTC instant once both are normalised. Compared as the
        // raw offset strings (`...+09:00` vs `...Z`) the order would invert.
        let earlier = tokyo(1_780_000_000);
        let later = utc(1_780_003_600); // one hour later
        assert!(format_time(earlier).unwrap() < format_time(later).unwrap());
    }

    #[test]
    fn format_time_keeps_every_fractional_digit() {
        assert_eq!(
            format_time(utc(1_780_000_000)).unwrap(),
            "2026-05-28T20:26:40.000000000Z"
        );
        let half = OffsetDateTime::from_unix_timestamp_nanos(1_780_000_000_500_000_000).unwrap();
        assert_eq!(format_time(half).unwrap(), "2026-05-28T20:26:40.500000000Z");
    }

    #[test]
    fn format_time_rejects_years_before_zero() {
        let year_zero = OffsetDateTime::from_unix_timestamp(-62_167_219_200).unwrap();
        assert_eq!(
            format_time(year_zero).unwrap(),
            "0000-01-01T00:00:00.000000000Z"
        );
        let before_year_zero = OffsetDateTime::from_unix_timestamp(-62_167_219_201).unwrap();
        assert!(format_time(before_year_zero).is_err());
    }

    proptest::proptest! {
        /// Text order of stored timestamps is instant order, whatever their
        /// sub-second parts or offsets, and every value parses back exactly.
        #[test]
        fn format_time_text_order_is_instant_order(
            // 1900-01-01 .. 2200-01-01, clear of the year limits even after
            // the offset and near-pair shifts below.
            a in -2_208_988_800_000_000_000i128..7_258_118_400_000_000_000,
            b in -2_208_988_800_000_000_000i128..7_258_118_400_000_000_000,
            near in proptest::prelude::any::<bool>(),
            offset_hours in -12i8..=14,
        ) {
            // Half the pairs land within a second of each other, where
            // sub-second layout decides the order.
            let b = if near { a + b.rem_euclid(1_000_000_000) } else { b };
            let a = OffsetDateTime::from_unix_timestamp_nanos(a).unwrap();
            let b = OffsetDateTime::from_unix_timestamp_nanos(b)
                .unwrap()
                .to_offset(UtcOffset::from_hms(offset_hours, 0, 0).unwrap());
            let (text_a, text_b) = (format_time(a).unwrap(), format_time(b).unwrap());
            proptest::prop_assert_eq!(text_a.cmp(&text_b), a.cmp(&b), "{} vs {}", text_a, text_b);
            proptest::prop_assert_eq!(parse_time(&text_a).unwrap(), a);
        }
    }

    #[test]
    fn format_time_round_trips_through_parse_time() {
        let value = OffsetDateTime::from_unix_timestamp_nanos(1_780_000_000_123_456_789).unwrap();
        let stored = format_time(value).unwrap();
        assert_eq!(parse_time(&stored).unwrap(), value);
    }

    #[test]
    fn busy_and_locked_failures_are_told_apart_from_other_errors() {
        let failure = |code: std::ffi::c_int| {
            storage_err(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(code),
                None,
            ))
        };
        assert!(is_busy(&failure(rusqlite::ffi::SQLITE_BUSY)));
        assert!(is_busy(&failure(rusqlite::ffi::SQLITE_LOCKED)));
        assert!(!is_busy(&failure(rusqlite::ffi::SQLITE_CORRUPT)));
        assert!(!is_busy(&AppError::storage("database is locked")));
    }

    #[test]
    fn storage_err_keeps_typed_cause_in_source_chain() {
        // Root-cause classification (e.g. SQLITE_BUSY vs corruption) walks the
        // `#[source]` chain rather than string-matching the message, so the
        // helper must carry the original `rusqlite::Error` as a typed cause.
        let err = storage_err(rusqlite::Error::QueryReturnedNoRows);
        let source = std::error::Error::source(&err).expect("source must be preserved");
        assert!(source.downcast_ref::<rusqlite::Error>().is_some());
    }

    #[test]
    fn json_err_keeps_typed_cause_in_source_chain() {
        let parse_failure = serde_json::from_str::<serde_json::Value>("not json").unwrap_err();
        let err = json_err(parse_failure);
        let source = std::error::Error::source(&err).expect("source must be preserved");
        assert!(source.downcast_ref::<serde_json::Error>().is_some());
    }

    #[test]
    fn sensitivity_rank_is_strictly_increasing_in_protection() {
        // The dedupe merge keeps `max(stored, recaptured)` by this rank, so the
        // ordering is the privacy invariant: Unknown is the least protected and
        // Blocked the most. A reordering here would let a re-capture demote a
        // protected row.
        assert!(sensitivity_rank(Sensitivity::Unknown) < sensitivity_rank(Sensitivity::Public));
        assert!(sensitivity_rank(Sensitivity::Public) < sensitivity_rank(Sensitivity::Private));
        assert!(sensitivity_rank(Sensitivity::Private) < sensitivity_rank(Sensitivity::Secret));
        assert!(sensitivity_rank(Sensitivity::Secret) < sensitivity_rank(Sensitivity::Blocked));
    }
}
