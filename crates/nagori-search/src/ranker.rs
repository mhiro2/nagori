use nagori_core::{
    ContentKind, EntryId, MatchCandidate, RankReason, RankSignals, Ranker, RecentOrder, TextMatch,
};
use time::{Duration, OffsetDateTime};
use tracing::debug;

/// Concrete [`Ranker`] used by `nagori-storage` to score candidate entries.
///
/// Constructed as a unit struct so callers can pass `&DefaultRanker` to
/// [`SearchService::new`](nagori_core::SearchService::new) without any
/// allocations.
#[derive(Debug, Default, Clone, Copy)]
pub struct DefaultRanker;

impl Ranker for DefaultRanker {
    // Score arithmetic intentionally uses f32 with usize/u32 inputs;
    // precision loss is irrelevant for ranking.
    #[allow(clippy::cast_precision_loss)]
    fn rank(
        &self,
        query: &str,
        candidate: &MatchCandidate,
        fts_score: f32,
        ngram_overlap: f32,
        now: OffsetDateTime,
        recent_order: RecentOrder,
    ) -> Option<RankSignals> {
        let query = query.trim();
        if query.is_empty() {
            return Some(rank_recent(candidate, recent_order));
        }

        // Defend against NaN/Inf coming from the storage layer (e.g. an
        // unexpectedly malformed bm25 row) so the final `score > 0.0` cull
        // below does not silently drop otherwise valid candidates.
        let fts_score = sanitize_signal(fts_score, "fts_score", candidate.entry_id);
        let ngram_overlap = sanitize_signal(ngram_overlap, "ngram_overlap", candidate.entry_id);

        let mut score = 0.0;
        let mut reasons = Vec::new();
        // A name is the user's own word for the entry, so a name hit outranks
        // any body match of the same strength: an exact name beats an exact
        // body (195), and even a name substring clears a body prefix.
        let name_bonus = match candidate.label_match {
            TextMatch::Exact => 260.0,
            TextMatch::Prefix => 180.0,
            TextMatch::Substring => 120.0,
            TextMatch::None => 0.0,
        };
        if name_bonus > 0.0 {
            score += name_bonus;
            reasons.push(RankReason::NameMatch);
        }
        match candidate.text_match {
            TextMatch::Exact => {
                score += 100.0 + 60.0 + 35.0;
                reasons.extend([
                    RankReason::ExactMatch,
                    RankReason::PrefixMatch,
                    RankReason::SubstringMatch,
                ]);
            }
            TextMatch::Prefix => {
                score += 60.0 + 35.0;
                reasons.extend([RankReason::PrefixMatch, RankReason::SubstringMatch]);
            }
            TextMatch::Substring => {
                score += 35.0;
                reasons.push(RankReason::SubstringMatch);
            }
            TextMatch::None => {}
        }
        // FTS5 bm25 is non-positive (0 == no match, negative == better
        // match). Raw values are typically small (e.g. -0.5 .. -5.0); scale
        // so a clear FTS hit reliably contributes meaningful score before
        // length penalties.
        if fts_score < 0.0 {
            let magnitude = (-fts_score).clamp(0.0, 10.0);
            let contribution = (magnitude * 10.0).min(50.0);
            score += contribution;
            reasons.push(RankReason::FullTextMatch);
        }
        if ngram_overlap > 0.0 {
            score += (ngram_overlap * 40.0).min(40.0);
            reasons.push(RankReason::NgramMatch);
        }

        let recency = recency_bonus(now - candidate.created_at);
        if recency > 0.0 {
            score += recency;
            reasons.push(RankReason::Recent);
        }

        if candidate.use_count > 0 {
            score += (candidate.use_count as f32).ln_1p().min(15.0);
            reasons.push(RankReason::FrequentlyUsed);
        }
        if candidate.pinned {
            score += 25.0;
            reasons.push(RankReason::Pinned);
        }
        if matches!(candidate.content_kind, ContentKind::Code) && query.chars().count() > 1 {
            score += 3.0;
            // Nagori leans developer-oriented: a code snippet copied from an
            // editor / terminal / IDE is a stronger recall target than the
            // same text pasted from a chat window. Keep the bump small and
            // strictly code-scoped so it nudges ties without letting ordinary
            // prose copied in a dev app outrank a real text match.
            if is_developer_source_app(candidate) {
                score += 2.0;
            }
        }

        // Length penalty: very long entries receive a small score reduction
        // so tightly matching short snippets outrank incidental substring
        // hits in multi-megabyte blobs. Capped at half of the current score
        // so a real match never gets pushed to zero (and dropped) by length
        // alone.
        let text_len = candidate.normalized_char_count;
        if text_len > 200 && score > 0.0 {
            let extra = (text_len - 200) as f32;
            let penalty = ((extra / 2_000.0).min(1.0) * 15.0).min(score / 2.0);
            score -= penalty;
        }

        (score > 0.0).then_some(RankSignals { score, reasons })
    }
}

/// Replace NaN/Inf in upstream ranking signals with `0.0`.
///
/// `score > 0.0` returns `false` for NaN, so an unsanitized NaN propagating
/// from a corrupt FTS row would silently drop a candidate that might still
/// match on substring or pin signals. Logging at `debug!` keeps the cost
/// negligible while leaving a trail for later diagnosis.
fn sanitize_signal(value: f32, signal: &'static str, entry_id: EntryId) -> f32 {
    if value.is_finite() {
        value
    } else {
        debug!(
            target: "nagori::search::ranker",
            entry_id = %entry_id,
            signal,
            value = ?value,
            "non-finite ranking signal coerced to 0.0"
        );
        0.0
    }
}

/// What an entry gains for being new: 20 when it was just copied, 10 from a day
/// later, nothing after a week.
///
/// Within the day it falls with the logarithm of the age, so ten minutes count
/// between two recent copies and hardly at all between two from this morning.
/// Without that slope bm25, which favours short entries by a point or two, puts
/// an older command above the similar one just copied. The most it gives stays
/// below what a pin or a better kind of text match is worth.
fn recency_bonus(age: Duration) -> f32 {
    if age >= Duration::WEEK {
        return 0.0;
    }
    let day = Duration::DAY.as_seconds_f32() / 60.0;
    let minutes = (age.as_seconds_f32() / 60.0).clamp(0.0, day);
    20.0 - 10.0 * minutes.ln_1p() / day.ln_1p()
}

#[allow(clippy::cast_precision_loss)]
fn rank_recent(candidate: &MatchCandidate, recent_order: RecentOrder) -> RankSignals {
    let mut score = 1.0;
    let mut reasons = vec![RankReason::Recent];
    match recent_order {
        RecentOrder::ByRecency => {}
        RecentOrder::ByUseCount => {
            if candidate.use_count > 0 {
                score += (candidate.use_count as f32).ln_1p().min(15.0);
                reasons.push(RankReason::FrequentlyUsed);
            }
        }
    }
    RankSignals { score, reasons }
}

/// Whether the clip's source app is a developer tool (editor, terminal, IDE).
///
/// Matched case-insensitively against a small substring set covering the
/// common macOS / Windows / Linux apps. Substring (not exact) so variants
/// like "Visual Studio Code - Insiders" or "iTerm2" still match; the set is
/// deliberately narrow to avoid sweeping in general-purpose apps.
fn is_developer_source_app(candidate: &MatchCandidate) -> bool {
    const DEV_APP_MARKERS: &[&str] = &[
        "code",     // VS Code / VSCodium / "Visual Studio Code"
        "terminal", // macOS Terminal, GNOME Terminal
        "iterm",    // iTerm2
        "alacritty",
        "kitty",
        "wezterm",
        "warp",
        "ghostty",
        "jetbrains",
        "intellij",
        "pycharm",
        "goland",
        "rustrover",
        "webstorm",
        "android studio",
        "xcode",
        "sublime text",
        "zed",
        "neovim",
        "nvim",
        "vim",
        "emacs",
        "windows terminal",
        "powershell",
        "konsole",
    ];
    let Some(name) = candidate.source_app_name.as_deref() else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    DEV_APP_MARKERS.iter().any(|marker| lower.contains(marker))
}

#[cfg(test)]
mod tests {
    use nagori_core::EntryFactory;

    use super::*;
    use crate::normalize_text;

    /// Signals of an entry holding `text`, which [`rank`] matches the query
    /// against the way storage does.
    struct Doc {
        text: String,
        signals: MatchCandidate,
    }

    impl std::ops::Deref for Doc {
        type Target = MatchCandidate;

        fn deref(&self) -> &MatchCandidate {
            &self.signals
        }
    }

    impl std::ops::DerefMut for Doc {
        fn deref_mut(&mut self) -> &mut MatchCandidate {
            &mut self.signals
        }
    }

    fn entry(text: &str) -> Doc {
        let mut entry = EntryFactory::from_text(text);
        entry.search.normalized_text = normalize_text(text);
        Doc {
            text: entry.search.normalized_text.clone(),
            signals: MatchCandidate::from_entry(&entry, ""),
        }
    }

    fn rank(
        query: &str,
        mut candidate: Doc,
        fts_score: f32,
        ngram_overlap: f32,
        now: OffsetDateTime,
        recent_order: RecentOrder,
    ) -> Option<RankSignals> {
        candidate.text_match = TextMatch::classify(&candidate.text, &normalize_text(query));
        DefaultRanker.rank(
            query,
            &candidate,
            fts_score,
            ngram_overlap,
            now,
            recent_order,
        )
    }

    fn now() -> OffsetDateTime {
        OffsetDateTime::now_utc()
    }

    #[test]
    fn empty_query_returns_recent_result() {
        let result = rank(
            "   ",
            entry("anything"),
            0.0,
            0.0,
            now(),
            RecentOrder::ByRecency,
        )
        .expect("recent result");

        assert!((result.score - 1.0).abs() < f32::EPSILON);
        assert_eq!(result.reasons, vec![RankReason::Recent]);
    }

    #[test]
    fn exact_prefix_and_substring_reasons_stack() {
        let result = rank(
            "clipboard",
            entry("clipboard"),
            0.0,
            0.0,
            now(),
            RecentOrder::ByRecency,
        )
        .expect("exact match");

        assert!(result.reasons.contains(&RankReason::ExactMatch));
        assert!(result.reasons.contains(&RankReason::PrefixMatch));
        assert!(result.reasons.contains(&RankReason::SubstringMatch));
        assert!(result.score > 190.0);
    }

    #[test]
    fn typed_text_match_controls_stacked_reasons_without_document_text() {
        let cases = [
            (TextMatch::Substring, 1),
            (TextMatch::Prefix, 2),
            (TextMatch::Exact, 3),
        ];
        for (text_match, expected_reason_count) in cases {
            let mut candidate = entry("body does not contain the query");
            candidate.text_match = text_match;
            let result = DefaultRanker
                .rank(
                    "needle",
                    &candidate,
                    0.0,
                    0.0,
                    now(),
                    RecentOrder::ByRecency,
                )
                .expect("typed signal should surface the candidate");
            let reason_count = result
                .reasons
                .iter()
                .filter(|reason| {
                    matches!(
                        reason,
                        RankReason::ExactMatch
                            | RankReason::PrefixMatch
                            | RankReason::SubstringMatch
                    )
                })
                .count();
            assert_eq!(reason_count, expected_reason_count);
        }
    }

    #[test]
    fn pinned_and_frequent_entries_gain_reasons() {
        let mut entry = entry("clipboard manager");
        entry.pinned = true;
        entry.use_count = 9;

        let result = rank("manager", entry, 0.0, 0.0, now(), RecentOrder::ByRecency)
            .expect("substring match");

        assert!(result.reasons.contains(&RankReason::Pinned));
        assert!(result.reasons.contains(&RankReason::FrequentlyUsed));
    }

    #[test]
    fn fts_and_ngram_signals_are_reported() {
        let result = rank(
            "gamma",
            entry("alpha beta"),
            -2.0,
            0.5,
            now(),
            RecentOrder::ByRecency,
        )
        .expect("fts/ngram match");

        assert!(result.reasons.contains(&RankReason::FullTextMatch));
        assert!(result.reasons.contains(&RankReason::NgramMatch));
        assert!(result.score >= 40.0);
    }

    /// `text` copied `age` ago, matched by its prefix with a raw bm25 value.
    fn prefix_score(text: &str, age: Duration, bm25: f32) -> f32 {
        let now = now();
        let mut candidate = entry(text);
        candidate.created_at = now - age;
        rank("kube", candidate, bm25, 1.0, now, RecentOrder::ByRecency)
            .expect("prefix match")
            .score
    }

    #[test]
    fn a_fresh_copy_outranks_a_similar_older_one_that_bm25_prefers() {
        // The shorter command scores slightly better in bm25.
        let older = prefix_score(
            "kubectl describe deployment/api",
            Duration::minutes(16),
            -0.35,
        );
        let fresh = prefix_score("kubectl logs -f deploy/api", Duration::seconds(5), -0.29);
        assert!(fresh > older, "{fresh} <= {older}");
    }

    #[test]
    fn recency_never_grows_with_age() {
        let ages = [
            Duration::ZERO,
            Duration::minutes(1),
            Duration::minutes(16),
            Duration::hours(1),
            Duration::hours(6),
            Duration::DAY,
            Duration::WEEK,
        ];
        let bonuses = ages.map(recency_bonus);
        assert!(bonuses.is_sorted_by(|newer, older| newer > older));
        assert!((bonuses[0] - 20.0).abs() < 1e-4);
        assert!((bonuses[5] - 10.0).abs() < 1e-4);
        assert!((recency_bonus(Duration::days(6)) - 10.0).abs() < 1e-4);
        assert!(bonuses[6].abs() < f32::EPSILON);
        // A clock set back leaves copies dated ahead of now.
        assert!((recency_bonus(Duration::hours(-1)) - 20.0).abs() < 1e-4);
    }

    #[test]
    fn a_fresh_copy_outranks_neither_an_old_pin_nor_an_old_prefix_match() {
        let now = now();
        let score = |text: &str, age: Duration, pinned: bool| {
            let mut candidate = entry(text);
            candidate.created_at = now - age;
            candidate.pinned = pinned;
            rank("deploy", candidate, 0.0, 0.0, now, RecentOrder::ByRecency)
                .expect("text match")
                .score
        };
        let fresh = score("run the deploy", Duration::ZERO, false);
        assert!(score("run the deploy", Duration::days(30), true) > fresh);
        assert!(score("deploy the api", Duration::days(30), false) > fresh);
    }

    #[test]
    fn old_non_matching_candidate_is_dropped() {
        let now = OffsetDateTime::now_utc();
        let mut entry = entry("alpha beta");
        entry.created_at = now - Duration::days(8);

        assert!(rank("missing", entry, 0.0, 0.0, now, RecentOrder::ByRecency).is_none());
    }

    #[test]
    fn long_entry_penalty_does_not_remove_real_match() {
        let text = format!("needle {}", "x".repeat(4_000));
        let result = rank(
            "needle",
            entry(&text),
            0.0,
            0.0,
            now(),
            RecentOrder::ByRecency,
        )
        .expect("long substring match");

        assert!(result.score > 0.0);
        assert!(result.reasons.contains(&RankReason::PrefixMatch));
    }

    #[test]
    fn code_from_developer_source_app_outranks_same_code_from_chat() {
        // A code snippet copied from an editor is a stronger recall target
        // than the identical snippet pasted from a chat app, but the bump is
        // small and strictly code-scoped so it only nudges ties.
        let body = "fn main() {\n    handler();\n}";
        let mut from_editor = entry(body);
        from_editor.source_app_name = Some("Visual Studio Code".to_owned());
        let mut from_chat = entry(body);
        from_chat.source_app_name = Some("Slack".to_owned());
        assert_eq!(from_editor.content_kind, ContentKind::Code);

        let editor = rank(
            "handler",
            from_editor,
            0.0,
            0.0,
            now(),
            RecentOrder::ByRecency,
        )
        .expect("code match");
        let chat = rank(
            "handler",
            from_chat,
            0.0,
            0.0,
            now(),
            RecentOrder::ByRecency,
        )
        .expect("code match");
        assert!(
            editor.score > chat.score,
            "developer-source code should score higher: editor={} chat={}",
            editor.score,
            chat.score
        );
    }

    #[test]
    fn developer_source_boost_does_not_apply_to_plain_text() {
        // The dev-source bump is gated on `ContentKind::Code`; a plain text
        // clip from a terminal must not get it, so ordinary prose copied in a
        // dev app never outranks a real text match elsewhere.
        let body = "just a plain sentence about handler stuff";
        let mut from_term = entry(body);
        from_term.source_app_name = Some("iTerm2".to_owned());
        let mut plain = entry(body);
        let now = now();
        from_term.created_at = now;
        plain.created_at = now;
        assert_eq!(from_term.content_kind, ContentKind::Text);

        let term =
            rank("handler", from_term, 0.0, 0.0, now, RecentOrder::ByRecency).expect("text match");
        let none =
            rank("handler", plain, 0.0, 0.0, now, RecentOrder::ByRecency).expect("text match");
        assert!(
            (term.score - none.score).abs() < f32::EPSILON,
            "source app must not affect non-code ranking",
        );
    }

    #[test]
    fn single_char_cjk_query_does_not_trigger_code_boost() {
        // The code boost gates on the query *character* count, not its byte
        // length. `検` is a single character but three UTF-8 bytes, so a
        // byte-length check would wrongly fire the boost on a single-character
        // CJK query — exactly the kind of query the gate is meant to exclude.
        let body = "検索エンジン";
        let mut code = entry(body);
        code.content_kind = ContentKind::Code;
        let mut text = entry(body);
        text.content_kind = ContentKind::Text;
        let now = now();
        code.created_at = now;
        text.created_at = now;

        let code_score = rank("検", code, 0.0, 0.0, now, RecentOrder::ByRecency)
            .expect("substring match")
            .score;
        let text_score = rank("検", text, 0.0, 0.0, now, RecentOrder::ByRecency)
            .expect("substring match")
            .score;
        assert!(
            (code_score - text_score).abs() < f32::EPSILON,
            "single-char CJK query must not boost Code: code={code_score} text={text_score}",
        );
    }

    #[test]
    fn multi_char_cjk_query_still_boosts_code() {
        // A genuine multi-character CJK query keeps the code bump so the gate
        // only suppresses single-character noise, not real CJK matches.
        let body = "検索エンジン";
        let mut code = entry(body);
        code.content_kind = ContentKind::Code;
        let mut text = entry(body);
        text.content_kind = ContentKind::Text;

        let code_score = rank("検索", code, 0.0, 0.0, now(), RecentOrder::ByRecency)
            .expect("substring match")
            .score;
        let text_score = rank("検索", text, 0.0, 0.0, now(), RecentOrder::ByRecency)
            .expect("substring match")
            .score;
        assert!(
            code_score > text_score,
            "multi-char CJK query should still boost Code: code={code_score} text={text_score}",
        );
    }

    #[test]
    fn non_finite_signals_do_not_drop_real_match() {
        // NaN fts_score and ngram_overlap must be coerced to 0 so the
        // substring match still survives the `score > 0.0` cull.
        let result = rank(
            "needle",
            entry("needle text"),
            f32::NAN,
            f32::INFINITY,
            now(),
            RecentOrder::ByRecency,
        )
        .expect("substring match should survive non-finite ranking signals");
        assert!(result.score.is_finite());
        assert!(result.score > 0.0);
        assert!(!result.reasons.contains(&RankReason::FullTextMatch));
        assert!(!result.reasons.contains(&RankReason::NgramMatch));
    }

    #[test]
    fn a_name_hit_outranks_a_body_hit_of_the_same_strength() {
        let now = OffsetDateTime::now_utc();
        let body = rank(
            "report",
            entry("report"),
            0.0,
            0.0,
            now,
            RecentOrder::ByRecency,
        )
        .expect("exact body hit");
        for (label_match, beats_exact_body) in [
            (TextMatch::Exact, true),
            (TextMatch::Prefix, false),
            (TextMatch::Substring, false),
        ] {
            let mut named = entry("unrelated body");
            named.label_match = label_match;
            let result = rank("report", named, 0.0, 0.0, now, RecentOrder::ByRecency)
                .expect("name hit survives");
            assert!(result.reasons.contains(&RankReason::NameMatch));
            assert_eq!(
                result.score > body.score,
                beats_exact_body,
                "{label_match:?}"
            );
        }
        // Even a name substring clears a body prefix hit.
        let prefix = rank(
            "rep",
            entry("report"),
            0.0,
            0.0,
            now,
            RecentOrder::ByRecency,
        )
        .unwrap();
        let mut named = entry("unrelated body");
        named.label_match = TextMatch::Substring;
        let name_substring = rank("rep", named, 0.0, 0.0, now, RecentOrder::ByRecency).unwrap();
        assert!(name_substring.score > prefix.score);
    }
}
