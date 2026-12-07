//! Property tests for the substring candidate branch.
//!
//! The law: for any history and query, `substring_candidates` returns exactly
//! the live, non-blocked rows whose normalized text contains the normalized
//! query and that pass the filters, pinned rows first and then newest first,
//! cut at the requested limit. A naive in-memory filter over the same specs is
//! the model. It shares no code with the SQL path (escaped `LIKE`, the
//! trigram index probe, the recent-window scan), so a disagreement points at
//! the store.
//!
//! Histories stay well under the trigram sparse-hit cap and the recent-window
//! size, so queries of three or more characters take the trigram path and
//! shorter ones take the scan, and both must agree with the model.

use std::collections::BTreeSet;

use nagori_core::{
    EntryFactory, EntryId, EntryRepository, MAX_SEARCH_CANDIDATE_BYTES, SearchCandidateBudget,
    SearchCandidateProvider, SearchFilters, Sensitivity,
};
use nagori_search::normalize_text;
use proptest::prelude::*;
use proptest::sample::Index;
use time::{Duration, OffsetDateTime};
use tokio_util::sync::CancellationToken;

use super::super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowState {
    Live,
    Deleted,
    Blocked,
}

#[derive(Clone, Debug)]
struct RowSpec {
    text: String,
    pinned: bool,
    state: RowState,
    /// Gap after the previous row's `created_at`, in nanoseconds. Spans
    /// sub-microsecond to minute gaps so neighbouring rows can share a
    /// second, a millisecond, or nothing.
    gap_ns: i64,
}

#[derive(Clone, Debug)]
enum QuerySpec {
    /// A character slice of one row's raw text, so most queries hit.
    SliceOf {
        row: Index,
        start: Index,
        len: usize,
    },
    /// Free text from the same alphabet, mostly misses.
    Free(String),
}

#[derive(Clone, Debug)]
struct BoundSpec {
    row: Index,
    offset_ns: i64,
}

/// Characters chosen to stress the escaping and normalization seams: `LIKE`
/// wildcards and its escape character, FTS5 metacharacters, whitespace runs,
/// ASCII case, kana, Han, and NFKC-folded forms (full-width, ligature,
/// circled digit, combining accent, dotted capital I, sharp s, emoji).
fn text_char() -> impl Strategy<Value = char> {
    prop_oneof![
        6 => prop::sample::select(vec!['a', 'b', 'c', 'A', 'B']),
        2 => prop::sample::select(vec![' ', '\n', '\t']),
        2 => prop::sample::select(vec!['%', '_', '\\', '"', '\'', '*', '(', ':']),
        2 => prop::sample::select(vec!['あ', 'い', 'ア', 'イ', 'ー', '検', '索']),
        1 => prop::sample::select(vec![
            'Ａ', 'ｂ', '①', 'ﬁ', 'é', '\u{301}', '🎉', 'İ', 'ß',
        ]),
    ]
}

fn text(max_len: usize) -> impl Strategy<Value = String> {
    prop::collection::vec(text_char(), 1..max_len).prop_map(|chars| chars.into_iter().collect())
}

/// Every generated instant keeps a non-zero last nanosecond digit: the base
/// sits at `…1` ns and every gap and bound offset is a multiple of 10 ns. The
/// RFC 3339 rendering then always carries all nine fractional digits, and the
/// text order of the `created_at` column matches instant order.
const TIME_STEP_NS: i64 = 10;

fn gap_ns() -> impl Strategy<Value = i64> {
    prop_oneof![
        1i64..100,
        100i64..100_000,
        100_000i64..100_000_000,
        Just(100_000_000i64),
        Just(6_000_000_000i64),
    ]
    .prop_map(|steps| steps * TIME_STEP_NS)
}

fn row_state() -> impl Strategy<Value = RowState> {
    prop_oneof![
        6 => Just(RowState::Live),
        1 => Just(RowState::Deleted),
        1 => Just(RowState::Blocked),
    ]
}

/// Row specs in `created_at` order, plus an independent insertion order, so
/// recency ordering can't pass by following rowid or insertion sequence.
fn rows() -> impl Strategy<Value = (Vec<RowSpec>, Vec<usize>)> {
    // Distinct raw texts: identical content dedupes onto one row, which is a
    // different law from the one checked here.
    prop::collection::btree_set(text(16), 1..24).prop_flat_map(|texts: BTreeSet<String>| {
        let n = texts.len();
        (
            Just(texts.into_iter().collect::<Vec<_>>()),
            prop::collection::vec((any::<bool>(), row_state(), gap_ns()), n),
        )
            .prop_map(|(texts, attrs)| {
                texts
                    .into_iter()
                    .zip(attrs)
                    .map(|(text, (pinned, state, gap_ns))| RowSpec {
                        text,
                        pinned,
                        state,
                        gap_ns,
                    })
                    .collect::<Vec<_>>()
            })
            .prop_flat_map(|rows| {
                let order: Vec<usize> = (0..rows.len()).collect();
                (Just(rows), Just(order).prop_shuffle())
            })
    })
}

fn query() -> impl Strategy<Value = QuerySpec> {
    prop_oneof![
        4 => (any::<Index>(), any::<Index>(), 1usize..8)
            .prop_map(|(row, start, len)| QuerySpec::SliceOf { row, start, len }),
        1 => text(6).prop_map(QuerySpec::Free),
    ]
}

fn bound() -> impl Strategy<Value = Option<BoundSpec>> {
    prop::option::weighted(
        0.3,
        (
            any::<Index>(),
            prop_oneof![Just(0i64), -100i64..100, -200_000_000i64..200_000_000],
        )
            .prop_map(|(row, steps)| BoundSpec {
                row,
                offset_ns: steps * TIME_STEP_NS,
            }),
    )
}

fn raw_query(spec: &QuerySpec, rows: &[RowSpec]) -> String {
    match spec {
        QuerySpec::SliceOf { row, start, len } => {
            let chars: Vec<char> = row.get(rows).text.chars().collect();
            let start = start.index(chars.len());
            chars[start..(start + len).min(chars.len())]
                .iter()
                .collect()
        }
        QuerySpec::Free(text) => text.clone(),
    }
}

/// Base instant with a random sub-second offset, see [`TIME_STEP_NS`].
fn base_time(subsec_ns: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(1_767_225_600).expect("2026-01-01T00:00:00Z")
        + Duration::nanoseconds(subsec_ns)
}

fn created_times(base: OffsetDateTime, rows: &[RowSpec]) -> Vec<OffsetDateTime> {
    let mut at = base;
    rows.iter()
        .map(|row| {
            at += Duration::nanoseconds(row.gap_ns);
            at
        })
        .collect()
}

#[derive(Debug)]
struct Case {
    rows: Vec<RowSpec>,
    insert_order: Vec<usize>,
    query: QuerySpec,
    base_subsec_ns: i64,
    pinned_only: bool,
    after: Option<BoundSpec>,
    before: Option<BoundSpec>,
    limit: usize,
    bounded: bool,
}

fn case() -> impl Strategy<Value = Case> {
    (
        rows(),
        query(),
        (0i64..100_000_000).prop_map(|steps| steps * TIME_STEP_NS + 1),
        prop::bool::weighted(0.2),
        bound(),
        bound(),
        1usize..32,
        any::<bool>(),
    )
        .prop_map(
            |(
                (rows, insert_order),
                query,
                base_subsec_ns,
                pinned_only,
                after,
                before,
                limit,
                bounded,
            )| Case {
                rows,
                insert_order,
                query,
                base_subsec_ns,
                pinned_only,
                after,
                before,
                limit,
                bounded,
            },
        )
}

/// The model: filter the specs in memory and order them the way the palette
/// promises (pinned first, then newest first).
fn expected_ids(
    case: &Case,
    ids: &[EntryId],
    times: &[OffsetDateTime],
    normalized_query: &str,
    after: Option<OffsetDateTime>,
    before: Option<OffsetDateTime>,
) -> Vec<EntryId> {
    let mut hits: Vec<(bool, OffsetDateTime, EntryId)> = case
        .rows
        .iter()
        .zip(ids)
        .zip(times)
        .filter(|((row, _), at)| {
            row.state == RowState::Live
                && normalize_text(&row.text).contains(normalized_query)
                && (!case.pinned_only || row.pinned)
                && after.is_none_or(|after| **at >= after)
                && before.is_none_or(|before| **at <= before)
        })
        .map(|((row, id), at)| (row.pinned, *at, *id))
        .collect();
    hits.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    hits.into_iter()
        .take(case.limit)
        .map(|(_, _, id)| id)
        .collect()
}

async fn populate(
    store: &SqliteStore,
    rows: &[RowSpec],
    insert_order: &[usize],
    times: &[OffsetDateTime],
) -> Vec<EntryId> {
    let mut ids = vec![None; rows.len()];
    for &index in insert_order {
        let (row, at) = (&rows[index], &times[index]);
        let mut entry = EntryFactory::from_text(row.text.clone());
        entry.search.normalized_text = normalize_text(&row.text);
        entry.metadata.created_at = *at;
        entry.metadata.updated_at = *at;
        entry.lifecycle.pinned = row.pinned;
        if row.state == RowState::Blocked {
            entry.sensitivity = Sensitivity::Blocked;
        }
        let id = store.insert(entry).await.expect("insert row");
        if row.state == RowState::Deleted {
            store.mark_deleted(id).await.expect("delete row");
        }
        ids[index] = Some(id);
    }
    ids.into_iter()
        .map(|id| id.expect("every row inserted"))
        .collect()
}

fn run_case(case: &Case) -> (Vec<EntryId>, Vec<EntryId>, String) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    runtime.block_on(async {
        let store = SqliteStore::open_memory().expect("open store");
        let times = created_times(base_time(case.base_subsec_ns), &case.rows);
        let ids = populate(&store, &case.rows, &case.insert_order, &times).await;

        let normalized_query = normalize_text(&raw_query(&case.query, &case.rows));
        let resolve = |spec: &Option<BoundSpec>| {
            spec.as_ref()
                .map(|b| *b.row.get(&times) + Duration::nanoseconds(b.offset_ns))
        };
        let after = resolve(&case.after);
        let before = resolve(&case.before);
        let filters = SearchFilters {
            pinned_only: case.pinned_only,
            created_after: after,
            created_before: before,
            ..SearchFilters::default()
        };

        let actual: Vec<EntryId> = store
            .substring_candidates(
                &normalized_query,
                &filters,
                SearchCandidateBudget::new(case.limit, MAX_SEARCH_CANDIDATE_BYTES),
                case.bounded,
                &CancellationToken::new(),
            )
            .await
            .expect("substring candidates")
            .into_iter()
            .map(|candidate| candidate.entry_id)
            .collect();
        let expected = expected_ids(case, &ids, &times, &normalized_query, after, before);
        (actual, expected, normalized_query)
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn substring_candidates_match_in_memory_model(case in case()) {
        // An empty normalized query (whitespace-only input) never reaches the
        // substring branch: the service short-circuits it to the recent list.
        let (actual, expected, normalized_query) = run_case(&case);
        prop_assume!(!normalized_query.is_empty());
        prop_assert_eq!(actual, expected, "query {:?}", normalized_query);
    }
}
