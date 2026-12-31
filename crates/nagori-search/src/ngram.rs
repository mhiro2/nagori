// `has_cjk` now lives in `nagori_core::text` (search plan dispatch in core
// needs it and core cannot depend on this crate). Re-exported via `lib.rs` so
// existing `nagori_search::has_cjk` call sites keep compiling.

/// Hard cap on how many leading non-whitespace characters a single document
/// contributes to the ngram index.
///
/// Each entry's stored text can be up to `MAX_ENTRY_SIZE_BYTES`
/// (768KB), and a 2/3-gram index over the full body would emit ~2N rows per
/// entry. For a 524KB UTF-8 paste that is ~1M ngram rows for a single row
/// in `entries`, which inflates the `SQLite` file and slows fan-out queries.
/// Capping at 4096 chars covers virtually every clipboard search scenario
/// — fuzzy matches against the head of the document — while keeping the
/// per-entry index size bounded.
pub const MAX_NGRAM_INPUT_CHARS: usize = 4096;

/// Fold a single Katakana scalar to its Hiragana counterpart.
///
/// The Katakana block `U+30A1..=U+30F6` is laid out parallel to Hiragana with a
/// fixed `+0x60` offset, so this also folds the small kana, `ヰ/ヱ`, and `ヵ/ヶ`
/// onto their Hiragana forms. Katakana iteration marks fold to the Hiragana
/// ones. Everything else — including the prolonged sound mark `ー` (U+30FC),
/// the middle dot `・` (U+30FB), `゠` (U+30A0), and the rare `ヷヸヹヺ`
/// (U+30F7..=U+30FA, which have no single-scalar Hiragana form) — passes
/// through unchanged.
///
/// Folding is applied identically to document and query grams (see
/// [`generate_document_ngrams`] / [`generate_query_ngrams`]), so a Katakana
/// clip recalls against a Hiragana query and vice versa without touching the
/// stored `normalized_text`, the FTS index, or the semantic embedding input.
#[must_use]
pub fn fold_kana(ch: char) -> char {
    match ch as u32 {
        cp @ 0x30A1..=0x30F6 => char::from_u32(cp - 0x60).unwrap_or(ch),
        0x30FD => 'ゝ',
        0x30FE => 'ゞ',
        _ => ch,
    }
}

/// Whether a single character is a Han ideograph worth indexing as a 1-gram.
///
/// Restricted to Han ideographs on purpose. A lone ideograph is a meaningful
/// query unit, but a kana 1-gram would own a near-universal posting list
/// (`の`/`は`/…) — made worse by the kana fold collapsing Katakana onto
/// Hiragana — and Hangul / kana single-char recall is rare enough to defer.
/// This is intentionally narrower than [`nagori_core::has_cjk`], whose range
/// also matches `ー`/`・`/`゠` and the kana blocks.
const fn is_han_unigram_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3400..=0x4dbf      // CJK Unified Ideographs Extension A
        | 0x4e00..=0x9fff    // CJK Unified Ideographs
        | 0xf900..=0xfaff    // CJK Compatibility Ideographs
        | 0x20000..=0x2ee5d  // CJK Unified Ideographs Extension B–F + I
        | 0x2f800..=0x2fa1f  // CJK Compatibility Ideographs Supplement
        | 0x30000..=0x33479  // CJK Unified Ideographs Extension G + H + J
    )
}

/// Collect the kana-folded, whitespace-stripped, cap-bounded character window a
/// gram generator works over. Shared by the document and query generators so
/// both see the same canonical form.
fn gram_chars(input: &str) -> Vec<char> {
    input
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .take(MAX_NGRAM_INPUT_CHARS)
        .map(fold_kana)
        .collect()
}

fn push_window_grams(chars: &[char], grams: &mut Vec<String>) {
    for size in [2, 3] {
        if chars.len() < size {
            continue;
        }
        for window in chars.windows(size) {
            grams.push(window.iter().collect());
        }
    }
}

/// Grams indexed for a stored document: the 2/3-gram set plus a 1-gram for
/// every Han ideograph.
///
/// The Han 1-grams let a lone-ideograph query (`検`) recall entries beyond the
/// bounded substring window — `unicode61` FTS collapses a CJK run to a single
/// token, so without them a single kanji only matches via the recent-window
/// LIKE scan. See [`is_han_unigram_char`] for why the 1-grams stop at Han.
pub fn generate_document_ngrams(input: &str) -> Vec<String> {
    let chars = gram_chars(input);
    let mut grams = Vec::new();
    for &ch in &chars {
        if is_han_unigram_char(ch) {
            grams.push(ch.to_string());
        }
    }
    push_window_grams(&chars, &mut grams);
    grams.sort();
    grams.dedup();
    grams
}

/// Grams used to probe the index for a query.
///
/// A single Han ideograph yields that 1-gram (matching the document side); any
/// other single character yields nothing (kana/ASCII 1-grams are not indexed).
/// For 2+ characters we keep only the 2/3-gram set: mixing in single-char Han
/// grams would change the overlap denominator (`検索` would go from 1 gram to
/// 3) and let entries that merely share one ideograph surface as noise.
pub fn generate_query_ngrams(input: &str) -> Vec<String> {
    let chars = gram_chars(input);
    if chars.len() == 1 {
        return if is_han_unigram_char(chars[0]) {
            vec![chars[0].to_string()]
        } else {
            Vec::new()
        };
    }
    let mut grams = Vec::new();
    push_window_grams(&chars, &mut grams);
    grams.sort();
    grams.dedup();
    grams
}

/// Returns `true` if [`generate_document_ngrams`] would discard tail characters
/// from `input` because the non-whitespace character count exceeds
/// [`MAX_NGRAM_INPUT_CHARS`].
///
/// Callers that index user-supplied text can pair this with an audit-event
/// write so a clipboard entry larger than the ngram budget leaves a
/// breadcrumb explaining why fuzzy search misses bytes past the cap. The
/// function short-circuits as soon as the cap is exceeded so it stays O(N)
/// in the worst case but typically `O(MAX_NGRAM_INPUT_CHARS)`. Kana folding
/// never changes the non-whitespace character count, so the detector stays in
/// sync with the generator without folding here.
#[must_use]
pub fn ngram_input_was_truncated(input: &str) -> bool {
    input
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .nth(MAX_NGRAM_INPUT_CHARS)
        .is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn document_grams_fold_katakana_to_hiragana() {
        // The document side folds Katakana onto Hiragana, so a Katakana clip is
        // indexed under the same grams a Hiragana query produces.
        let grams = generate_document_ngrams("クリップ");
        assert!(grams.contains(&"くり".to_owned()));
        assert!(grams.contains(&"りっ".to_owned()));
        assert!(grams.contains(&"くりっ".to_owned()));
        // No raw Katakana grams survive the fold.
        assert!(!grams.iter().any(|g| g.contains('ク')));
    }

    #[test]
    fn katakana_document_matches_hiragana_query_grams() {
        // The whole point of the fold: a Katakana document and a Hiragana query
        // share grams.
        let doc = generate_document_ngrams("クリップ");
        let query = generate_query_ngrams("くりっぷ");
        assert!(!query.is_empty());
        assert!(query.iter().all(|g| doc.contains(g)));
    }

    #[test]
    fn document_grams_include_only_han_unigrams() {
        // Han ideographs get a 1-gram so a lone-kanji query can match. Kana
        // (checked after the Katakana fold, so `エ` would surface as `え`),
        // ASCII, and Hangul never contribute a 1-gram.
        let grams = generate_document_ngrams("検索エンジンaＢ한");
        let unigrams: Vec<&str> = grams
            .iter()
            .map(String::as_str)
            .filter(|g| g.chars().count() == 1)
            .collect();
        assert_eq!(unigrams, vec!["検", "索"]);
    }

    #[test]
    fn single_han_query_yields_unigram() {
        assert_eq!(generate_query_ngrams("検"), vec!["検".to_owned()]);
    }

    #[test]
    fn single_kana_or_ascii_query_yields_nothing() {
        // Only Han ideographs are 1-gram query units; a lone kana or ASCII char
        // falls through to the substring path instead.
        assert!(generate_query_ngrams("あ").is_empty());
        assert!(generate_query_ngrams("n").is_empty());
    }

    #[test]
    fn multi_char_query_keeps_only_window_grams() {
        // A 2+ char query must not gain single-char Han grams, so the overlap
        // denominator stays the window-gram count.
        let grams = generate_query_ngrams("検索");
        assert_eq!(grams, vec!["検索".to_owned()]);
        assert!(!grams.contains(&"検".to_owned()));
    }

    #[test]
    fn caps_input_to_max_chars() {
        // The last two characters inside the cap are distinct sentinels, and a
        // third sentinel sits right past it. Grams ending at the cap must be
        // indexed; any gram reaching past it must not.
        let mut body = "a".repeat(MAX_NGRAM_INPUT_CHARS - 2);
        body.push_str("xy");
        body.push('z');
        body.push_str(&"a".repeat(MAX_NGRAM_INPUT_CHARS));
        let grams = generate_document_ngrams(&body);
        assert_eq!(grams, ["aa", "aaa", "aax", "ax", "axy", "xy"]);
    }

    #[test]
    fn cap_counts_non_whitespace_chars_not_bytes() {
        // Whitespace is dropped before the cap and multi-byte chars count as
        // one each, so a spaced-out Han run of exactly the cap keeps its last
        // ideograph and drops the next one.
        let mut body: String = "検 ".repeat(MAX_NGRAM_INPUT_CHARS - 1);
        body.push('索');
        body.push_str(" 終");
        let grams = generate_document_ngrams(&body);
        assert!(grams.contains(&"索".to_owned()));
        assert!(grams.contains(&"検索".to_owned()));
        assert!(!grams.iter().any(|g| g.contains('終')));
    }

    #[test]
    fn truncation_detector_matches_generate_ngrams() {
        // Whitespace doesn't count toward the cap (it's filtered before the
        // `take`), so an input padded with spaces past the cap-byte budget
        // must still be reported as "not truncated".
        let padded: String = "a".repeat(MAX_NGRAM_INPUT_CHARS) + &" ".repeat(1024);
        assert!(
            !ngram_input_was_truncated(&padded),
            "trailing whitespace must not flip the truncation flag",
        );

        let exactly_at_cap: String = "a".repeat(MAX_NGRAM_INPUT_CHARS);
        assert!(
            !ngram_input_was_truncated(&exactly_at_cap),
            "exactly-at-cap input must not be flagged as truncated",
        );

        let over_cap: String = "a".repeat(MAX_NGRAM_INPUT_CHARS + 1);
        assert!(
            ngram_input_was_truncated(&over_cap),
            "one char past the cap must flip the truncation flag",
        );
    }
}

#[cfg(test)]
mod properties {
    use proptest::prelude::*;

    use super::*;

    /// Hiragana / Katakana counterparts, spelled out here rather than derived
    /// from [`fold_kana`] so the script-invariance and recall checks do not
    /// trust the mapping they verify. Covers the plain offset, small kana, and
    /// the iteration marks.
    const KANA_PAIRS: &[(char, char)] = &[
        ('あ', 'ア'),
        ('い', 'イ'),
        ('ゕ', 'ヵ'),
        ('ゖ', 'ヶ'),
        ('ゝ', 'ヽ'),
        ('ゞ', 'ヾ'),
    ];

    /// Whitespace, ASCII, both kana scripts (plus `ー` and `ヷ`, which have no
    /// Hiragana form), Han (BMP, compatibility, astral), Hangul, and an astral
    /// emoji, so window grams straddle every class boundary.
    fn gram_char() -> impl Strategy<Value = char> {
        let kana: Vec<char> = KANA_PAIRS
            .iter()
            .flat_map(|&pair| <[char; 2]>::from(pair))
            .chain(['ー', 'ヷ'])
            .collect();
        prop_oneof![
            2 => prop::sample::select(vec![' ', '\n', '\t', '\u{3000}']),
            3 => prop::sample::select(vec!['a', 'b', 'Z', '%']),
            3 => prop::sample::select(kana),
            3 => prop::sample::select(vec!['検', '索', '\u{20000}', '\u{f900}']),
            1 => prop::sample::select(vec!['한', '🎉']),
        ]
    }

    fn text(max_len: usize) -> impl Strategy<Value = String> {
        prop::collection::vec(gram_char(), 0..max_len).prop_map(|chars| chars.into_iter().collect())
    }

    fn to_hiragana(ch: char) -> char {
        KANA_PAIRS
            .iter()
            .find(|&&(_, kata)| kata == ch)
            .map_or(ch, |&(hira, _)| hira)
    }

    /// Swap each kana in [`KANA_PAIRS`] to its other script where `flip` says.
    fn flip_kana(input: &str, flip: &[bool]) -> String {
        input
            .chars()
            .zip(flip.iter().copied().cycle())
            .map(|(ch, flip)| {
                if !flip {
                    return ch;
                }
                KANA_PAIRS
                    .iter()
                    .find_map(|&(hira, kata)| match ch {
                        _ if ch == hira => Some(kata),
                        _ if ch == kata => Some(hira),
                        _ => None,
                    })
                    .unwrap_or(ch)
            })
            .collect()
    }

    proptest! {
        /// A query of two or more non-whitespace characters probes every
        /// (kana-folded) two-character window it contains, and a document that
        /// contains the query (within the gram cap) indexed every gram the
        /// query probes, so the ngram branch can recall it.
        #[test]
        fn substring_query_grams_are_indexed_by_the_document(
            doc in text(48),
            start in any::<prop::sample::Index>(),
            len in 0usize..12,
        ) {
            let chars: Vec<char> = doc.chars().collect();
            let start = if chars.is_empty() { 0 } else { start.index(chars.len()) };
            let query: String = chars[start..(start + len).min(chars.len())].iter().collect();
            let query_grams = generate_query_ngrams(&query);

            let folded: Vec<char> = query
                .chars()
                .filter(|ch| !ch.is_whitespace())
                .map(to_hiragana)
                .collect();
            for pair in folded.windows(2) {
                let pair: String = pair.iter().collect();
                prop_assert!(query_grams.contains(&pair), "{pair:?} not probed for {query:?}");
            }

            let doc_grams = generate_document_ngrams(&doc);
            for gram in &query_grams {
                prop_assert!(doc_grams.contains(gram), "{gram:?} from {query:?} missing in {doc:?}");
            }
        }

        /// Katakana and Hiragana spellings of the same text index and probe
        /// identical grams.
        #[test]
        fn grams_are_invariant_under_kana_script(
            input in text(32),
            flip in prop::collection::vec(any::<bool>(), 1..8),
        ) {
            let flipped = flip_kana(&input, &flip);
            prop_assert_eq!(generate_document_ngrams(&input), generate_document_ngrams(&flipped));
            prop_assert_eq!(generate_query_ngrams(&input), generate_query_ngrams(&flipped));
        }

        /// Grams are sorted, unique, whitespace-free, two or three characters
        /// long, or a single Han ideograph.
        #[test]
        fn grams_are_well_formed(input in text(48)) {
            for grams in [generate_document_ngrams(&input), generate_query_ngrams(&input)] {
                prop_assert!(grams.windows(2).all(|pair| pair[0] < pair[1]), "{grams:?}");
                for gram in &grams {
                    let chars: Vec<char> = gram.chars().collect();
                    prop_assert!(!chars.iter().any(|ch| ch.is_whitespace()), "{gram:?}");
                    match chars.as_slice() {
                        [single] => prop_assert!(is_han_unigram_char(*single), "{gram:?}"),
                        [_, _] | [_, _, _] => {}
                        _ => prop_assert!(false, "unexpected gram length: {gram:?}"),
                    }
                }
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(32))]

        /// The last character inside the cap is indexed and the first one past
        /// it is not, wherever whitespace falls, and the truncation detector
        /// agrees with the count.
        #[test]
        fn cap_keeps_exactly_the_leading_window(
            extra in 0usize..4,
            spaced in prop::collection::vec(any::<bool>(), 1..64),
            fill in prop::sample::select(vec!['a', 'ア', '検']),
        ) {
            // `X` and `Y` appear nowhere else, so a gram holding one of them
            // was cut from exactly that position.
            let non_ws = MAX_NGRAM_INPUT_CHARS + extra;
            let mut input = String::new();
            for (index, space) in (0..non_ws).zip(spaced.iter().copied().cycle()) {
                if space {
                    input.push(' ');
                }
                input.push(match index {
                    i if i == MAX_NGRAM_INPUT_CHARS - 1 => 'X',
                    i if i == MAX_NGRAM_INPUT_CHARS => 'Y',
                    _ => fill,
                });
            }
            let grams = generate_document_ngrams(&input);
            prop_assert!(grams.iter().any(|gram| gram.contains('X')));
            prop_assert!(!grams.iter().any(|gram| gram.contains('Y')));
            prop_assert_eq!(ngram_input_was_truncated(&input), extra > 0);
        }
    }
}
