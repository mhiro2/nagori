use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use super::content::{ClipboardContent, ContentKind};
use super::{ClipboardEntry, EntryId, Sensitivity, joins_as_text};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchDocument {
    pub entry_id: EntryId,
    pub title: Option<String>,
    pub preview: String,
    pub normalized_text: String,
    pub tokens: Vec<String>,
    pub language: Option<String>,
}

impl SearchDocument {
    pub fn new(entry_id: EntryId, content: &ClipboardContent, normalized_text: String) -> Self {
        let plain = content.plain_text().unwrap_or_default();
        let preview = make_preview(plain, PREVIEW_MAX_CHARS);
        let title = match content {
            ClipboardContent::Url(value) => value.domain.clone(),
            ClipboardContent::Code(value) => value.language_hint.clone(),
            _ => None,
        };
        let tokens = normalized_text
            .split_whitespace()
            .map(ToOwned::to_owned)
            .collect();
        Self {
            entry_id,
            title,
            preview,
            normalized_text,
            tokens,
            language: match content {
                ClipboardContent::Code(value) => value.language_hint.clone(),
                _ => None,
            },
        }
    }
}

/// True iff `keyword` occurs in `text` with a non-word ASCII boundary on the
/// left and ASCII whitespace immediately on the right. Used by the code
/// heuristic so URL path segments like `/function/docs` and identifiers like
/// `somefn` do not match `fn` / `function`.
pub(crate) fn keyword_followed_by_whitespace(text: &str, keyword: &str) -> bool {
    if keyword.is_empty() {
        return false;
    }
    let bytes = text.as_bytes();
    let kw_len = keyword.len();
    let mut search_from = 0;
    while let Some(rel) = text[search_from..].find(keyword) {
        let start = search_from + rel;
        let end = start + kw_len;
        // Left boundary checks the preceding *char*, not the preceding byte:
        // inspecting `bytes[start - 1]` would read a UTF-8 continuation byte
        // as a non-word boundary, so `あfn x` would wrongly look like code.
        let left_ok = text[..start]
            .chars()
            .next_back()
            .is_none_or(|prev| !is_word_char(prev));
        let right_ok = end < bytes.len() && bytes[end].is_ascii_whitespace();
        if left_ok && right_ok {
            return true;
        }
        // Advance by the first char's byte length so `search_from` always
        // lands on a char boundary even when `keyword` starts with a
        // multi-byte char (current callers only pass ASCII keywords).
        search_from = start + keyword.chars().next().map_or(1, char::len_utf8);
    }
    false
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Maximum length, in Unicode scalar values, of a stored entry preview.
///
/// Shared by the search-document builder and the policy layer's redacted
/// previews so the two can never produce different-length previews for the
/// same entry. Keeping a redacted preview the same length as a normal one also
/// avoids leaking "this row is a secret" through a preview that is visibly
/// shorter or longer than its neighbours.
pub const PREVIEW_MAX_CHARS: usize = 180;

/// Build a whitespace-compacted preview of `text`, capped at `max_chars`.
///
/// When truncation occurs the trailing `…` is counted toward `max_chars`, so the
/// returned string is always `<= max_chars` Unicode scalar values.
pub fn make_preview(text: &str, max_chars: usize) -> String {
    let compact = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if compact.chars().count() <= max_chars {
        return compact;
    }
    if max_chars == 0 {
        return String::new();
    }
    let take_n = max_chars - 1;
    let mut preview: String = compact.chars().take(take_n).collect();
    preview.push('…');
    preview
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchQuery {
    pub raw: String,
    pub normalized: String,
    pub mode: SearchMode,
    pub limit: usize,
    pub filters: SearchFilters,
    pub recent_order: crate::settings::RecentOrder,
    /// Split the recent listing into a pinned section and the history below
    /// it: every pinned entry the filters admit (up to [`MAX_RESULT_LIMIT`])
    /// comes first, followed by `limit` unpinned entries. `limit` counts only
    /// the history, so a long pin list never crowds the newest copies out of
    /// the page. Ignored outside the recent listing and under a pinned-only
    /// filter, where every row is pinned anyway.
    ///
    /// [`MAX_RESULT_LIMIT`]: crate::MAX_RESULT_LIMIT
    #[serde(default)]
    pub pinned_section: bool,
}

impl SearchQuery {
    pub fn new(raw: impl Into<String>, normalized: impl Into<String>, limit: usize) -> Self {
        Self {
            raw: raw.into(),
            normalized: normalized.into(),
            mode: SearchMode::Auto,
            limit,
            filters: SearchFilters::default(),
            recent_order: crate::settings::RecentOrder::default(),
            pinned_section: false,
        }
    }

    /// The filters the paged part of this search is listed under: the history
    /// half of a [`Self::pinned_section`] listing leaves the pins out.
    #[must_use]
    pub fn listed_filters(&self) -> SearchFilters {
        let sectioned = self.pinned_section && !self.filters.pinned_only;
        SearchFilters {
            exclude_pinned: self.filters.exclude_pinned || sectioned,
            ..self.filters.clone()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SearchMode {
    Auto,
    Recent,
    Exact,
    Fuzzy,
    FullText,
    Semantic,
}

/// Strongest direct text relationship between a query and a search document.
///
/// Providers compute this signal at the storage boundary so the ranker never
/// needs the document's full `normalized_text`. The declaration order is the
/// signal strength order and lets duplicate branch hits retain the strongest
/// relationship without carrying the source text through memory.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum TextMatch {
    #[default]
    None,
    Substring,
    Prefix,
    Exact,
}

impl TextMatch {
    /// Classify a normalized query against normalized document text.
    ///
    /// `SQLite` providers calculate the equivalent signal in SQL. This helper
    /// keeps in-memory providers and ranker tests on the same contract.
    #[must_use]
    pub fn classify(normalized_text: &str, normalized_query: &str) -> Self {
        if normalized_query.is_empty() {
            Self::None
        } else if normalized_text == normalized_query {
            Self::Exact
        } else if normalized_text.starts_with(normalized_query) {
            Self::Prefix
        } else if normalized_text.contains(normalized_query) {
            Self::Substring
        } else {
            Self::None
        }
    }
}

/// What the ranker needs to know about one match, and nothing a row shows.
///
/// A search collects up to several thousand of these to put a page of fifty in
/// order, so everything that is only displayed is read afterwards, by id, as a
/// [`SearchCandidate`]. In particular this type must never own
/// `SearchDocument::normalized_text`, which can be hundreds of KiB: providers
/// calculate [`TextMatch`] and the character count next to the index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchCandidate {
    pub entry_id: EntryId,
    pub text_match: TextMatch,
    /// Strongest relationship between the query and the entry's name or one
    /// of its aliases. Only the label branch computes it; other branches
    /// leave it `None` and the merge keeps the strongest signal.
    pub label_match: TextMatch,
    /// Character count of `SearchDocument::normalized_text`, used only for the
    /// ranker's long-document penalty.
    pub normalized_char_count: usize,
    pub content_kind: ContentKind,
    pub created_at: OffsetDateTime,
    pub use_count: u32,
    pub pinned: bool,
    /// Only read for `Code` rows, the one kind whose source app counts.
    pub source_app_name: Option<String>,
}

impl MatchCandidate {
    /// Project a full entry down to its ranking signals. Storage backends
    /// project at the SQL layer instead; this is for in-memory providers and
    /// tests that start from a [`ClipboardEntry`].
    #[must_use]
    pub fn from_entry(entry: &ClipboardEntry, normalized_query: &str) -> Self {
        let normalized_text = &entry.search.normalized_text;
        let content_kind = entry.content_kind();
        Self {
            entry_id: entry.id,
            text_match: TextMatch::classify(normalized_text, normalized_query),
            label_match: TextMatch::None,
            normalized_char_count: normalized_text.chars().count(),
            content_kind,
            created_at: entry.metadata.created_at,
            use_count: entry.metadata.use_count,
            pinned: entry.lifecycle.pinned,
            source_app_name: matches!(content_kind, ContentKind::Code)
                .then(|| source_app_name(entry))
                .flatten(),
        }
    }

    /// Heap bytes owned by this candidate. Providers add the vector slot size
    /// separately because FTS and ngram hits wrap the candidate in different
    /// fixed-size structs.
    #[must_use]
    pub fn owned_byte_count(&self) -> usize {
        self.source_app_name.as_ref().map_or(0, String::capacity)
    }
}

/// The bounded fields of a stored entry that a [`SearchResult`] carries.
///
/// Read only for rows that are about to be listed. Like [`MatchCandidate`] it
/// never owns the document text, and providers cap every string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchCandidate {
    pub entry_id: EntryId,
    pub preview: String,
    /// Canonical language id for `Code` rows; see [`SearchResult::language`].
    pub language: Option<String>,
    pub content_kind: ContentKind,
    pub created_at: OffsetDateTime,
    pub use_count: u32,
    pub pinned: bool,
    pub sensitivity: Sensitivity,
    pub source_app_name: Option<String>,
    /// Pixel dimensions for `Image` rows; see [`SearchResult::image_width`].
    pub image_width: Option<u32>,
    pub image_height: Option<u32>,
    /// User-given name; see [`SearchResult::label`].
    pub label: Option<String>,
    /// See [`SearchResult::content_hash`].
    pub content_hash: Option<String>,
}

impl SearchCandidate {
    /// Project a full entry down to its listed fields. Storage backends
    /// project at the SQL layer instead; this is for in-memory providers and
    /// tests that start from a [`ClipboardEntry`].
    #[must_use]
    pub fn from_entry(entry: &ClipboardEntry) -> Self {
        let (image_width, image_height) = match &entry.content {
            ClipboardContent::Image(image) => (image.width, image.height),
            _ => (None, None),
        };
        Self {
            entry_id: entry.id,
            preview: cap_candidate_string(&entry.search.preview, PREVIEW_MAX_CHARS),
            language: entry
                .search
                .language
                .as_deref()
                .map(|value| cap_candidate_string(value, CANDIDATE_METADATA_MAX_CHARS)),
            content_kind: entry.content_kind(),
            created_at: entry.metadata.created_at,
            use_count: entry.metadata.use_count,
            pinned: entry.lifecycle.pinned,
            sensitivity: entry.sensitivity,
            source_app_name: source_app_name(entry),
            image_width,
            image_height,
            label: None,
            content_hash: joins_as_text(entry.content_kind(), entry.sensitivity)
                .then(|| entry.metadata.content_hash.value.clone()),
        }
    }

    /// The signals of a row in a recent listing, where no query is involved.
    #[must_use]
    pub const fn unmatched_signals(&self) -> MatchCandidate {
        MatchCandidate {
            entry_id: self.entry_id,
            text_match: TextMatch::None,
            label_match: TextMatch::None,
            normalized_char_count: 0,
            content_kind: self.content_kind,
            created_at: self.created_at,
            use_count: self.use_count,
            pinned: self.pinned,
            source_app_name: None,
        }
    }

    /// Heap bytes owned by this candidate's strings, without its vector slot.
    #[must_use]
    pub fn owned_byte_count(&self) -> usize {
        self.preview
            .capacity()
            .saturating_add(self.language.as_ref().map_or(0, String::capacity))
            .saturating_add(self.source_app_name.as_ref().map_or(0, String::capacity))
            .saturating_add(self.label.as_ref().map_or(0, String::capacity))
            .saturating_add(self.content_hash.as_ref().map_or(0, String::capacity))
    }
}

/// Maximum scalar count for search-candidate metadata strings.
///
/// Source app names and language identifiers are display hints rather
/// than searchable bodies, so truncating corrupted or hostile oversized rows
/// is preferable to letting one row consume a whole search budget.
pub const CANDIDATE_METADATA_MAX_CHARS: usize = 256;

fn source_app_name(entry: &ClipboardEntry) -> Option<String> {
    let source = entry.metadata.source.as_ref()?;
    source
        .name
        .as_deref()
        .map(|value| cap_candidate_string(value, CANDIDATE_METADATA_MAX_CHARS))
}

fn cap_candidate_string(value: &str, max_chars: usize) -> String {
    value.chars().take(max_chars).collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct SearchFilters {
    pub kinds: Vec<ContentKind>,
    pub pinned_only: bool,
    /// Leave pinned entries out. Set by the search service for the history
    /// half of a [`SearchQuery::pinned_section`] listing; combined with
    /// `pinned_only` it matches nothing.
    #[serde(default)]
    pub exclude_pinned: bool,
    pub source_app: Option<String>,
    pub created_after: Option<OffsetDateTime>,
    pub created_before: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchResult {
    pub entry_id: EntryId,
    pub score: f32,
    pub rank_reason: Vec<RankReason>,
    pub preview: String,
    pub content_kind: ContentKind,
    pub created_at: OffsetDateTime,
    pub pinned: bool,
    pub sensitivity: Sensitivity,
    /// Display name of the app the clip was captured from, when known.
    /// Carried through so search result rows show the same source label as
    /// `EntryDto` does — without this, opening the palette and typing a
    /// query removes the "from 1Password" hint that recent listing shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_app_name: Option<String>,
    /// Canonical language id (`json`, `rust`, …) for `Code` rows, mirrored
    /// from [`SearchDocument::language`]. `None` for non-code rows and for
    /// legacy code rows captured before language detection landed; the
    /// result row falls back to a client-side sniff in that case.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Pixel dimensions for `Image` rows, when a header probe captured them.
    /// `None` for non-image rows and for images captured before the probe
    /// landed. The two are populated together or not at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_height: Option<u32>,
    /// User-given name (see [`crate::EntryLabel`]), shown ahead of the
    /// preview so a named entry reads by its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Hash of the body this row was read with, for rows a combined copy takes
    /// (see [`joins_as_text`]); `None` for the rest, so nothing derived from a
    /// sensitive body leaves the store. A combined copy hands it back (see
    /// [`crate::CombinePart`]) to be refused once the body is another one. Not
    /// part of the IPC contract.
    #[serde(skip)]
    pub content_hash: Option<String>,
}

impl SearchResult {
    /// The result row of a scored candidate. The projection already carries
    /// the code language and image dimensions, so the row shows the same
    /// metadata the preview pane does without a second round-trip.
    #[must_use]
    pub fn from_candidate(
        candidate: SearchCandidate,
        score: f32,
        rank_reason: Vec<RankReason>,
    ) -> Self {
        Self {
            entry_id: candidate.entry_id,
            score,
            rank_reason,
            preview: candidate.preview,
            content_kind: candidate.content_kind,
            created_at: candidate.created_at,
            pinned: candidate.pinned,
            sensitivity: candidate.sensitivity,
            source_app_name: candidate.source_app_name,
            language: candidate.language,
            image_width: candidate.image_width,
            image_height: candidate.image_height,
            label: candidate.label,
            content_hash: candidate.content_hash,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RankReason {
    /// The query matched the entry's user-given name or one of its aliases.
    NameMatch,
    ExactMatch,
    PrefixMatch,
    SubstringMatch,
    FullTextMatch,
    NgramMatch,
    SemanticMatch,
    Recent,
    FrequentlyUsed,
    Pinned,
}

#[cfg(test)]
mod tests {
    use crate::{EntryFactory, MAX_ENTRY_SIZE_BYTES, MAX_SEARCH_CANDIDATE_BYTES};

    use super::{
        MatchCandidate, PREVIEW_MAX_CHARS, SearchCandidate, TextMatch,
        keyword_followed_by_whitespace, make_preview,
    };

    #[test]
    fn text_match_classifies_strongest_relationship() {
        assert_eq!(
            TextMatch::classify("clipboard", "clipboard"),
            TextMatch::Exact
        );
        assert_eq!(
            TextMatch::classify("clipboard manager", "clip"),
            TextMatch::Prefix
        );
        assert_eq!(
            TextMatch::classify("saved clipboard entry", "clipboard"),
            TextMatch::Substring
        );
        assert_eq!(TextMatch::classify("clipboard", "missing"), TextMatch::None);
        assert_eq!(TextMatch::classify("clipboard", ""), TextMatch::None);
    }

    #[test]
    fn maximum_length_entry_projects_to_a_bounded_candidate() {
        let text = format!("needle {}", "x".repeat(MAX_ENTRY_SIZE_BYTES - 7));
        let entry = EntryFactory::from_text(&text);
        let signals = MatchCandidate::from_entry(&entry, "needle");
        assert_eq!(signals.text_match, TextMatch::Prefix);
        assert_eq!(signals.normalized_char_count, text.len());
        assert_eq!(signals.owned_byte_count(), 0);

        let candidate = SearchCandidate::from_entry(&entry);
        assert!(candidate.preview.chars().count() <= PREVIEW_MAX_CHARS);
        assert!(
            candidate.owned_byte_count() <= PREVIEW_MAX_CHARS * char::MAX_LEN_UTF8,
            "candidate allocation must not scale with the full normalized document",
        );

        // A hybrid search can materialize roughly this many branch hits before
        // deduplication, whatever the size of the documents behind them.
        assert!(5_000 * std::mem::size_of::<MatchCandidate>() <= MAX_SEARCH_CANDIDATE_BYTES);
    }

    #[test]
    fn keyword_match_needs_whitespace_on_the_right() {
        // The bare keyword at the start of the text with a following space is
        // the canonical "this looks like code" signal.
        assert!(keyword_followed_by_whitespace("fn main()", "fn"));
        assert!(keyword_followed_by_whitespace("function call", "function"));
    }

    #[test]
    fn keyword_at_end_without_trailing_whitespace_does_not_match() {
        // `right_ok` requires a byte after the keyword, so a keyword that ends
        // the string never qualifies — it has no whitespace boundary.
        assert!(!keyword_followed_by_whitespace("use fn", "fn"));
    }

    #[test]
    fn keyword_inside_an_identifier_does_not_match() {
        // Left boundary must be a non-word byte: `somefn` and `myfn` carry a
        // word byte immediately before the keyword.
        assert!(!keyword_followed_by_whitespace("somefn x", "fn"));
        // URL path segments like `/function/docs` end the keyword on `/`,
        // which is not whitespace, so the right boundary rejects them.
        assert!(!keyword_followed_by_whitespace(
            "/function/docs",
            "function"
        ));
    }

    #[test]
    fn scans_past_a_failed_match_to_a_later_valid_one() {
        // First "fn" sits inside "myfn" (word byte on the left); the loop must
        // keep scanning and accept the standalone "fn" later in the string.
        assert!(keyword_followed_by_whitespace("myfn fn x", "fn"));
    }

    #[test]
    fn punctuation_is_a_valid_left_boundary() {
        // A non-word byte such as `(` opens the left boundary even mid-string.
        assert!(keyword_followed_by_whitespace("x=(fn arg)", "fn"));
    }

    #[test]
    fn empty_keyword_never_matches() {
        assert!(!keyword_followed_by_whitespace("anything", ""));
        assert!(!keyword_followed_by_whitespace("", ""));
    }

    #[test]
    fn multibyte_char_before_keyword_is_a_word_boundary() {
        // A CJK letter immediately before the keyword is a word char, so the
        // keyword is part of a larger token and must not match. The left
        // boundary inspects the preceding char (not its trailing UTF-8 byte),
        // which would otherwise read as a non-word boundary.
        assert!(!keyword_followed_by_whitespace("あfn x", "fn"));
        // A multi-byte char as a clean left boundary (followed by the keyword
        // then whitespace) still works, and the scan must not panic when it
        // advances past a match that starts mid-string.
        assert!(keyword_followed_by_whitespace("　fn x", "fn"));
    }

    #[test]
    fn multibyte_keyword_does_not_panic_when_scanning() {
        // The first "検索" fails the right boundary ('x' follows), so the loop
        // advances and rescans. The advance must land on a char boundary even
        // though the keyword starts with a multi-byte char — otherwise the
        // next `text[search_from..]` slice panics mid-char. The standalone
        // second "検索" (followed by a space) is then accepted.
        assert!(keyword_followed_by_whitespace("検索x 検索 y", "検索"));
    }

    #[test]
    fn make_preview_compacts_whitespace_then_caps_chars_including_the_ellipsis() {
        for (text, max_chars, expected) in [
            // Runs of any whitespace collapse to one space and the ends trim.
            ("  one\n\n two\tthree  ", 100, "one two three"),
            // Compaction happens before the length check, so this fits.
            ("a \t\n b", 3, "a b"),
            // No truncation when the text fits exactly.
            ("abc", 3, "abc"),
            // The ellipsis counts toward `max_chars`, in chars not bytes.
            ("abcdef", 4, "abc…"),
            ("日本語テキスト", 3, "日本…"),
            ("abc", 1, "…"),
            // Zero cannot fit even the ellipsis.
            ("abc", 0, ""),
        ] {
            let preview = make_preview(text, max_chars);
            assert_eq!(preview, expected, "make_preview({text:?}, {max_chars})");
            assert!(preview.chars().count() <= max_chars);
        }
    }
}
