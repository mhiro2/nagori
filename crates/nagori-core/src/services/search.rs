use std::collections::{HashMap, HashSet};

use async_trait::async_trait;
use time::OffsetDateTime;
use tokio_util::sync::CancellationToken;

use crate::{
    ContentKind, EntryId, MatchWindow, RankReason, RecentOrder, Result, SearchCandidate,
    SearchFilters, SearchMode, SearchQuery, SearchResult, Sensitivity, excerpt_terms,
    text::{has_cjk, normalize_text},
};

/// Maximum number of `SearchResult`s returned regardless of caller-requested
/// `limit`. Mirrors the previous `SqliteStore::search` clamp.
///
/// The clamp below stays as defense-in-depth for callers that cannot validate
/// up front — chiefly the IPC boundary, where a wire `limit` of `usize::MAX`
/// must not drive an unbounded fetch. Callers that *can* reject out-of-range
/// input early (the CLI) should bound their argument to this value so the user
/// sees a clear error instead of a silent truncation.
pub const MAX_RESULT_LIMIT: usize = 200;

/// Maximum candidate allocation retained by one text search before ranking.
///
/// Hybrid branches run concurrently and coexist until deduplication. The
/// service divides this ceiling evenly across active branches, and providers
/// must enforce their share while collecting rows rather than truncating after
/// the allocations already happened.
pub const MAX_SEARCH_CANDIDATE_BYTES: usize = 4 * 1024 * 1024;

/// Multiplier applied to the requested `limit` when fetching candidates from
/// the provider so the ranker has enough headroom to pick winners after
/// dedup + score-sort.
const CANDIDATE_OVERSAMPLE: usize = 8;

/// Most candidates one branch contributes when [`SearchService::rank`] orders
/// a whole search instead of its first page.
///
/// A search that matches more than this is too broad to read through, and the
/// [`Ranking`] says it was cut rather than passing for complete.
pub const MAX_RANKED_CANDIDATES: usize = 10_000;

/// Allocation ceiling while [`SearchService::rank`] orders a whole search.
///
/// Wider than [`MAX_SEARCH_CANDIDATE_BYTES`] because it is paid once, when the
/// user asks for more rows, not on every keystroke. The candidates are dropped
/// as soon as their order is known.
const MAX_RANKING_BYTES: usize = 64 * 1024 * 1024;

/// Most entries a recent listing is ordered to. Only ids are read, so this
/// guards against a pathological history rather than a large one.
const MAX_RANKED_RECENT: usize = 200_000;

/// Count and allocation ceilings for one candidate-provider branch.
///
/// `max_bytes` covers the returned vector's fixed slots plus strings owned by
/// its candidates. It is deliberately a typed pair so provider implementations
/// cannot accidentally apply the row limit while ignoring the byte limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchCandidateBudget {
    max_count: usize,
    max_bytes: usize,
}

impl SearchCandidateBudget {
    #[must_use]
    pub const fn new(max_count: usize, max_bytes: usize) -> Self {
        Self {
            max_count,
            max_bytes,
        }
    }

    #[must_use]
    pub const fn max_count(self) -> usize {
        self.max_count
    }

    #[must_use]
    pub const fn max_bytes(self) -> usize {
        self.max_bytes
    }
}

/// FTS hit returned by a [`SearchCandidateProvider`].
///
/// `fts_score` carries the raw `bm25` value (lower is better in `SQLite`).
/// The [`Ranker`] inverts it; the provider must not.
#[derive(Debug, Clone)]
pub struct FtsCandidate {
    pub candidate: SearchCandidate,
    pub fts_score: f32,
}

/// The order of every entry a search matches, without the rows themselves.
///
/// Scores depend on the clock, on use counts and on how many candidates were
/// fetched, so asking again for a later page can repeat or skip entries. Fixing
/// the order once and reading rows by id avoids both.
#[derive(Debug, Clone, PartialEq)]
pub struct Ranking {
    pub entries: Vec<RankedEntry>,
    /// More entries match than were ordered, so the end of `entries` is not
    /// the end of the matches.
    pub truncated: bool,
}

/// One entry of a [`Ranking`].
#[derive(Debug, Clone, PartialEq)]
pub struct RankedEntry {
    pub entry_id: EntryId,
    /// Why the entry sits where it does. `None` in a recent listing, where
    /// every row has the same reason; boxed to keep a long listing small.
    pub signals: Option<Box<RankSignals>>,
}

impl RankedEntry {
    #[must_use]
    pub const fn unscored(entry_id: EntryId) -> Self {
        Self {
            entry_id,
            signals: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RankSignals {
    pub score: f32,
    pub reasons: Vec<RankReason>,
}

/// How the full-text candidate fetch should interpret query tokens.
///
/// The orchestrator owns this policy because it depends on the resolved
/// [`SearchPlan`], which the provider never sees:
///
/// * `WholeToken` — require complete FTS tokens. Explicit `FullText` searches
///   retain this precise behavior.
/// * `AsciiPrefix` — treat safe ASCII-alphanumeric query fragments of at least
///   three characters as FTS prefixes. The implicit `Hybrid` (Auto) plan uses
///   this to recall an old `clipboard` entry from `clip` even when it falls
///   outside the bounded substring window. One- and two-character, non-ASCII,
///   and punctuation-bearing fragments remain whole-token queries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FtsQueryMode {
    WholeToken,
    AsciiPrefix,
}

/// Ngram hit returned by a [`SearchCandidateProvider`].
///
/// `ngram_overlap` is the ratio in `[0.0, 1.0]` of query ngrams matched in the
/// document. The orchestrator passes a [`NgramQueryMode`] to encode the
/// plan-level policy (which grams to use); the provider applies it plus its own
/// "is this worth running at all" net and may return an empty vector.
#[derive(Debug, Clone)]
pub struct NgramCandidate {
    pub candidate: SearchCandidate,
    pub ngram_overlap: f32,
}

/// How the ngram candidate fetch should treat the query's grams.
///
/// The orchestrator owns this policy because it depends on the resolved
/// [`SearchPlan`], which the provider never sees:
///
/// * `Full` — use every query gram. The explicit `Fuzzy` plan needs this so
///   short ASCII typos (`needel` → `needle`) still match via gram overlap.
/// * `CjkOnly` — keep only grams that contain a CJK character. The implicit
///   `Hybrid` (Auto) plan uses this: ASCII token-prefix recall is already
///   covered by FTS plus the bounded substring scan, and common ASCII bigrams
///   own huge posting lists that make the `gram IN (...)` union explode on
///   large histories. Filtering to CJK grams preserves CJK and mixed-script
///   recall while shedding that cost. A pure-ASCII query yields no CJK grams,
///   so the fetch short-circuits to empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NgramQueryMode {
    Full,
    CjkOnly,
}

/// Storage-facing seam for search.
///
/// Each method returns raw candidates with whatever per-method signal the
/// ranker needs; the [`SearchService`] is responsible for plan dispatch,
/// dedup, ranking, sorting, and truncation. Hits travel as the
/// [`SearchCandidate`] projection, not full entries, so a provider never has
/// to deserialise entry bodies just to let the ranker drop the row. Every
/// implementation must enforce [`SearchCandidateBudget`] while collecting,
/// before it returns an allocated vector to the service.
#[async_trait]
pub trait SearchCandidateProvider: Send + Sync {
    /// Most recent active entries, optionally with pinned rows hoisted to the
    /// top. Used for the `Recent` plan and as the empty-query fallback.
    ///
    /// `cancel` is fired when the search future is dropped (a superseded
    /// keystroke, a sibling branch failing the `try_join`); an implementation
    /// that offloads blocking work should interrupt it so the abandoned query
    /// releases its resources promptly instead of running to completion.
    async fn recent_entries(
        &self,
        filters: &SearchFilters,
        order: RecentOrder,
        budget: SearchCandidateBudget,
        cancel: &CancellationToken,
    ) -> Result<Vec<SearchCandidate>>;

    /// The pinned and unpinned halves of a sectioned recent listing (see
    /// [`crate::SearchQuery::pinned_section`]), each like
    /// [`Self::recent_entries`]. A provider that can should read both from one
    /// consistent snapshot, so an entry pinned or unpinned between the two
    /// reads is listed exactly once; the default reads them one after the
    /// other.
    async fn recent_entries_sectioned(
        &self,
        pinned_filters: &SearchFilters,
        history_filters: &SearchFilters,
        order: RecentOrder,
        pinned_budget: SearchCandidateBudget,
        history_budget: SearchCandidateBudget,
        cancel: &CancellationToken,
    ) -> Result<(Vec<SearchCandidate>, Vec<SearchCandidate>)> {
        let pinned = self
            .recent_entries(pinned_filters, order, pinned_budget, cancel)
            .await?;
        let history = self
            .recent_entries(history_filters, order, history_budget, cancel)
            .await?;
        Ok((pinned, history))
    }

    /// Ids of the same listing as [`Self::recent_entries`], up to `max`. A
    /// provider that can should read them without projecting any row; the
    /// default lists the rows and keeps their ids.
    async fn recent_ids(
        &self,
        filters: &SearchFilters,
        order: RecentOrder,
        max: usize,
        cancel: &CancellationToken,
    ) -> Result<Vec<EntryId>> {
        let budget = SearchCandidateBudget::new(max, usize::MAX);
        let rows = self.recent_entries(filters, order, budget, cancel).await?;
        Ok(rows.into_iter().map(|row| row.entry_id).collect())
    }

    /// The current rows of `entry_ids` that are still listed under `filters`,
    /// in the order given. Deleted, blocked and filtered-out entries are left
    /// out. No query is involved, so the match signals stay `None`. The
    /// default knows no row by id and returns nothing. See
    /// [`Self::recent_entries`] for `cancel`.
    async fn candidates_by_id(
        &self,
        entry_ids: &[EntryId],
        filters: &SearchFilters,
        cancel: &CancellationToken,
    ) -> Result<Vec<SearchCandidate>> {
        let _ = (entry_ids, filters, cancel);
        Ok(Vec::new())
    }

    /// Substring (LIKE) matches against `normalized_text`.
    ///
    /// `bounded` lets the orchestrator opt into a "recent window" scan when
    /// substring is one branch of a hybrid plan — FTS / ngram backstop the
    /// older history in that case, so it's safe to bound the LIKE walk for
    /// predictable per-keystroke latency. For an explicit `Exact` query the
    /// orchestrator passes `false` so the implementation walks the full
    /// (non-blocked, non-deleted) corpus and never silently drops a real
    /// match outside the window. See [`Self::recent_entries`] for `cancel`.
    async fn substring_candidates(
        &self,
        normalized: &str,
        filters: &SearchFilters,
        budget: SearchCandidateBudget,
        bounded: bool,
        cancel: &CancellationToken,
    ) -> Result<Vec<SearchCandidate>>;

    /// Full-text matches with raw `bm25` scores attached. `mode` carries the
    /// plan-level token policy (see [`FtsQueryMode`]). See
    /// [`Self::recent_entries`] for `cancel`.
    async fn fulltext_candidates(
        &self,
        normalized: &str,
        filters: &SearchFilters,
        budget: SearchCandidateBudget,
        mode: FtsQueryMode,
        cancel: &CancellationToken,
    ) -> Result<Vec<FtsCandidate>>;

    /// Ngram-overlap matches. `mode` carries the plan-level gram policy (see
    /// [`NgramQueryMode`]). May return empty when no usable grams survive the
    /// mode filter or when the implementation deems the fan-out unprofitable
    /// (long ASCII queries under [`NgramQueryMode::Full`] are the canonical
    /// case). See [`Self::recent_entries`] for `cancel`.
    async fn ngram_candidates(
        &self,
        normalized: &str,
        filters: &SearchFilters,
        budget: SearchCandidateBudget,
        mode: NgramQueryMode,
        cancel: &CancellationToken,
    ) -> Result<Vec<NgramCandidate>>;

    /// Entries whose user-given name or alias contains `normalized`, each
    /// carrying its [`SearchCandidate::label_match`]. Names are few and short,
    /// so implementations scan every live label rather than a recent window:
    /// a named entry must stay reachable by its name however old it is. The
    /// default returns nothing (providers without label storage). See
    /// [`Self::recent_entries`] for `cancel`.
    async fn label_candidates(
        &self,
        normalized: &str,
        filters: &SearchFilters,
        budget: SearchCandidateBudget,
        cancel: &CancellationToken,
    ) -> Result<Vec<SearchCandidate>> {
        let _ = (normalized, filters, budget, cancel);
        Ok(Vec::new())
    }

    /// Literal-match windows for the final, already-truncated result page.
    ///
    /// For each entry, the provider looks for the first of `terms` that occurs
    /// in the entry's displayable plain text (case-insensitively for ASCII)
    /// and returns a bounded slice around it; entries whose match already sits
    /// within [`crate::MATCH_EXCERPT_HEAD_CHARS`] of the start, or that hold no
    /// literal match, are left out. The service only asks for rows whose
    /// candidate was unredacted, but an implementation must re-check the
    /// row's current sensitivity: a re-capture can raise it to a masked class
    /// after the candidate was read. The default returns nothing, which keeps
    /// every row on its head preview. See [`Self::recent_entries`] for
    /// `cancel`.
    async fn match_windows(
        &self,
        entry_ids: &[EntryId],
        terms: &[String],
        cancel: &CancellationToken,
    ) -> Result<Vec<MatchWindow>> {
        let _ = (entry_ids, terms, cancel);
        Ok(Vec::new())
    }
}

/// Final scoring step. Implementations may drop a candidate (`None`) when the
/// signals don't justify surfacing it.
pub trait Ranker: Send + Sync {
    fn rank(
        &self,
        query: &str,
        candidate: SearchCandidate,
        fts_score: f32,
        ngram_overlap: f32,
        now: OffsetDateTime,
        recent_order: RecentOrder,
    ) -> Option<SearchResult>;
}

/// Internal dispatch for [`SearchService`]. Public so callers (and tests) can
/// observe how a [`SearchMode`] resolves for a given normalized query.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchPlan {
    Recent,
    Exact,
    FullText,
    Fuzzy,
    Hybrid,
    /// Vector-similarity ranking. Resolved by [`SearchService`] to *no*
    /// text-candidate fan-out: semantic search needs a query embedding, which
    /// only the daemon (where the `Embedder` backend lives) can produce. The
    /// daemon routes `Semantic` queries to its own embed-then-rank path before
    /// this service is reached, so a `Semantic` plan arriving here (a direct
    /// store/test caller with no embedder) yields an empty result set rather
    /// than an error.
    Semantic,
}

impl SearchPlan {
    /// Resolve a [`SearchMode`] into a concrete plan.
    ///
    /// `Semantic` resolves to [`SearchPlan::Semantic`]; the daemon's search
    /// facade computes a query embedding and ranks against the on-device index
    /// for that mode. Direct store/test callers that lack an embedder get an
    /// empty result set (the service performs no text fan-out for the plan)
    /// rather than the old hard `Unsupported` error.
    ///
    /// Resolution is total — every mode maps to a plan — so this returns a
    /// plain `Self` rather than a `Result`.
    #[must_use]
    pub const fn resolve(mode: SearchMode, normalized: &str) -> Self {
        if normalized.is_empty() {
            return Self::Recent;
        }
        match mode {
            SearchMode::Recent => Self::Recent,
            SearchMode::Exact => Self::Exact,
            SearchMode::FullText => Self::FullText,
            SearchMode::Fuzzy => Self::Fuzzy,
            SearchMode::Auto => Self::Hybrid,
            SearchMode::Semantic => Self::Semantic,
        }
    }
}

/// Stateless orchestrator that turns a [`SearchQuery`] into ranked results.
///
/// Decoupled from any particular storage backend so the ranking + plan logic
/// can be exercised in tests with in-memory providers.
pub struct SearchService<'a, P: SearchCandidateProvider + ?Sized, R: Ranker + ?Sized> {
    provider: &'a P,
    ranker: &'a R,
}

impl<'a, P, R> SearchService<'a, P, R>
where
    P: SearchCandidateProvider + ?Sized,
    R: Ranker + ?Sized,
{
    pub const fn new(provider: &'a P, ranker: &'a R) -> Self {
        Self { provider, ranker }
    }

    pub async fn search(&self, query: SearchQuery) -> Result<Vec<SearchResult>> {
        let normalized = normalized_query(&query);
        let limit = query.limit.clamp(1, MAX_RESULT_LIMIT);
        let plan = SearchPlan::resolve(query.mode, &normalized);
        // The `Recent` plan is a deterministic recency listing: it fans out to
        // a single provider call whose SQL `ORDER BY` already returns rows in
        // final order, and `rank_recent` re-scores monotonically with that
        // order (and drops nothing), so the top `limit` after sort+truncate are
        // exactly the first `limit` rows. Oversampling there would fetch and
        // project 8× the rows for no change in output, so only the
        // dedup-across-branches plans pay the oversample.
        let candidate_limit = if matches!(plan, SearchPlan::Recent) {
            limit
        } else {
            limit.saturating_mul(CANDIDATE_OVERSAMPLE).max(limit)
        };

        // One cancellation token for every candidate fetch this search drives.
        // The drop guard fires it when *this future* is dropped — a superseded
        // keystroke, or a sibling branch failing the `try_join` below — so a
        // provider that offloads blocking work (the SQLite store) can interrupt
        // the abandoned query and free its pooled connection instead of letting
        // it run to completion and starve the next search. On a clean return the
        // guard drops after every branch already finished, so the cancel is a
        // harmless no-op.
        let cancel = CancellationToken::new();
        let _cancel_guard = cancel.clone().drop_guard();

        if matches!(plan, SearchPlan::Recent) && query.pinned_section && !query.filters.pinned_only
        {
            return self
                .recent_with_pinned_section(&query.filters, query.recent_order, limit, &cancel)
                .await;
        }

        let budget = SearchCandidateBudget::new(candidate_limit, MAX_SEARCH_CANDIDATE_BYTES);
        let (mut results, _) = self
            .ranked_matches(plan, &normalized, &query, budget, &cancel)
            .await?;
        results.truncate(limit);
        if shows_excerpts(plan) {
            self.apply_match_excerpts(&normalized, &mut results, &cancel)
                .await;
        }
        Ok(results)
    }

    /// Order everything `query` matches, ignoring its `limit`, so the caller
    /// can hand the rows out page by page with [`Self::rows`].
    ///
    /// The order of a [`SearchQuery::pinned_section`] listing covers the pins as
    /// well, where they would sit in the history: reading its rows under
    /// [`SearchQuery::listed_filters`] leaves out whatever is pinned by then, so
    /// an entry unpinned meanwhile turns up in its place.
    pub async fn rank(&self, query: &SearchQuery) -> Result<Ranking> {
        let normalized = normalized_query(query);
        let plan = SearchPlan::resolve(query.mode, &normalized);
        let cancel = CancellationToken::new();
        let _cancel_guard = cancel.clone().drop_guard();

        if matches!(plan, SearchPlan::Recent) {
            // One more than is kept, to tell a full listing from a cut one.
            let mut ids = self
                .provider
                .recent_ids(
                    &query.filters,
                    query.recent_order,
                    MAX_RANKED_RECENT + 1,
                    &cancel,
                )
                .await?;
            let truncated = ids.len() > MAX_RANKED_RECENT;
            ids.truncate(MAX_RANKED_RECENT);
            return Ok(Ranking {
                entries: ids.into_iter().map(RankedEntry::unscored).collect(),
                truncated,
            });
        }

        let budget = SearchCandidateBudget::new(MAX_RANKED_CANDIDATES, MAX_RANKING_BYTES);
        let (results, truncated) = self
            .ranked_matches(plan, &normalized, query, budget, &cancel)
            .await?;
        Ok(Ranking {
            entries: results
                .into_iter()
                .map(|result| RankedEntry {
                    entry_id: result.entry_id,
                    signals: Some(Box::new(RankSignals {
                        score: result.score,
                        reasons: result.rank_reason,
                    })),
                })
                .collect(),
            truncated,
        })
    }

    /// The current rows of `entries`, as `query` would show them, in the order
    /// given. An entry that was deleted, blocked, or no longer passes `filters`
    /// is left out; whether it still matches the query text is not checked.
    pub async fn rows(
        &self,
        query: &SearchQuery,
        filters: &SearchFilters,
        entries: &[RankedEntry],
    ) -> Result<Vec<SearchResult>> {
        if entries.is_empty() {
            return Ok(Vec::new());
        }
        let normalized = normalized_query(query);
        let plan = SearchPlan::resolve(query.mode, &normalized);
        let cancel = CancellationToken::new();
        let _cancel_guard = cancel.clone().drop_guard();
        let ids: Vec<EntryId> = entries.iter().map(|entry| entry.entry_id).collect();
        let mut signals: HashMap<EntryId, &RankSignals> = entries
            .iter()
            .filter_map(|entry| Some((entry.entry_id, entry.signals.as_deref()?)))
            .collect();
        let mut results: Vec<SearchResult> = self
            .provider
            .candidates_by_id(&ids, filters, &cancel)
            .await?
            .into_iter()
            .map(|candidate| {
                let (score, reasons) = signals.remove(&candidate.entry_id).map_or_else(
                    || (1.0, vec![RankReason::Recent]),
                    |signals| (signals.score, signals.reasons.clone()),
                );
                SearchResult::from_candidate(candidate, score, reasons)
            })
            .collect();
        if shows_excerpts(plan) {
            self.apply_match_excerpts(&normalized, &mut results, &cancel)
                .await;
        }
        Ok(results)
    }

    /// Fetch, merge and score the candidates of `plan`, best first. The flag
    /// says whether a branch filled `budget`, so more entries may match.
    async fn ranked_matches(
        &self,
        plan: SearchPlan,
        normalized: &str,
        query: &SearchQuery,
        budget: SearchCandidateBudget,
        cancel: &CancellationToken,
    ) -> Result<(Vec<SearchResult>, bool)> {
        let filters = &query.filters;
        let mut candidates: Vec<SearchCandidate> = Vec::new();
        let mut candidate_indexes: HashMap<EntryId, usize> = HashMap::new();
        let mut fts_scores: HashMap<EntryId, f32> = HashMap::new();
        let mut ngram_overlap: HashMap<EntryId, f32> = HashMap::new();

        if matches!(plan, SearchPlan::Recent) {
            for candidate in self
                .provider
                .recent_entries(filters, query.recent_order, budget, cancel)
                .await?
            {
                push_or_merge(&mut candidates, &mut candidate_indexes, candidate);
            }
        }

        let hits = self
            .fetch_candidates(plan, normalized, filters, budget, cancel)
            .await?;
        let truncated = hits.truncated;

        for candidate in hits.label.into_iter().chain(hits.substring) {
            push_or_merge(&mut candidates, &mut candidate_indexes, candidate);
        }
        for hit in hits.fts {
            fts_scores.insert(hit.candidate.entry_id, hit.fts_score);
            push_or_merge(&mut candidates, &mut candidate_indexes, hit.candidate);
        }
        for hit in hits.ngram {
            ngram_overlap.insert(hit.candidate.entry_id, hit.ngram_overlap);
            push_or_merge(&mut candidates, &mut candidate_indexes, hit.candidate);
        }

        // The `Recent` plan is a recency listing: an explicit
        // `SearchMode::Recent` ignores any typed query rather than scoring
        // candidates against it. Ranking recent entries with a non-empty
        // query would silently cull every >7-day, non-pinned entry that does
        // not match the text (their score never clears the `> 0.0` gate),
        // turning "newest first" into a partial text filter.
        let ranking_query = if matches!(plan, SearchPlan::Recent) {
            ""
        } else {
            normalized
        };
        let mut results = self.rank_all(
            ranking_query,
            candidates,
            &fts_scores,
            &ngram_overlap,
            query.recent_order,
        );
        // `slice::sort_by` is stable, so ties preserve provider ordering
        // (the recent order the SQL applied, for Recent).
        results.sort_by(|left, right| {
            right
                .score
                .partial_cmp(&left.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        Ok((results, truncated))
    }

    /// Replace the head preview of each eligible row with an excerpt around
    /// its literal match, so rows that share an opening (meeting notes, log
    /// dumps) still show why they matched.
    ///
    /// Only Public / Unknown rows qualify: Private and Secret previews are
    /// masked, and an excerpt built from the stored body would bypass that.
    /// URL rows keep their full URL (the row parses it for the domain), and
    /// file lists have their own projection. An image's excerpt comes from
    /// the text recognized in it, so a screenshot found by its text shows the
    /// passage that matched. Excerpts are
    /// cosmetic, so a failed lookup leaves the head previews in place rather
    /// than failing the search.
    async fn apply_match_excerpts(
        &self,
        normalized: &str,
        results: &mut [SearchResult],
        cancel: &CancellationToken,
    ) {
        let entry_ids: Vec<EntryId> = results
            .iter()
            .filter(|result| shows_match_excerpt(result))
            .map(|result| result.entry_id)
            .collect();
        let terms = excerpt_terms(normalized);
        if entry_ids.is_empty() || terms.is_empty() {
            return;
        }
        let Ok(windows) = self
            .provider
            .match_windows(&entry_ids, &terms, cancel)
            .await
        else {
            return;
        };
        let windows: HashMap<EntryId, MatchWindow> = windows
            .into_iter()
            .map(|window| (window.entry_id, window))
            .collect();
        for result in results {
            if let Some(excerpt) = windows
                .get(&result.entry_id)
                .filter(|_| shows_match_excerpt(result))
                .and_then(|window| window.excerpt(result.content_kind))
            {
                result.preview = excerpt;
            }
        }
    }

    /// Fan the substring/FTS/ngram fetches out concurrently for the active
    /// plan and return their raw hits.
    ///
    /// Previously each ran sequentially through a shared `SQLite` mutex, so a
    /// single slow branch (typically the LIKE scan on long histories) gated the
    /// rest. With the storage-side connection pool, joining lets reads overlap
    /// on physically separate connections — capture writes no longer queue
    /// behind a slow keystroke and per-keystroke search latency tracks the
    /// slowest single branch instead of the sum. `cancel` is shared with every
    /// branch so a superseded search interrupts all of them.
    async fn fetch_candidates(
        &self,
        plan: SearchPlan,
        normalized: &str,
        filters: &SearchFilters,
        budget: SearchCandidateBudget,
        cancel: &CancellationToken,
    ) -> Result<BranchHits> {
        // Every text plan looks at names: a name is the user's own word for
        // the entry, so it must win whichever matcher the plan uses.
        let want_label = !matches!(plan, SearchPlan::Recent | SearchPlan::Semantic);
        let want_substring = matches!(
            plan,
            SearchPlan::Exact | SearchPlan::Fuzzy | SearchPlan::Hybrid
        );
        let want_fts = matches!(plan, SearchPlan::FullText | SearchPlan::Hybrid);
        // Ngram fan-out runs for `Fuzzy` (full grams — its typo tolerance comes
        // from gram overlap) and for `Hybrid` *only when the query carries CJK*.
        // A pure-ASCII `Hybrid` query is served by bounded substring plus FTS
        // whole tokens / prefixes of at least three characters, so we skip
        // even dispatching the blocking ngram fetch and dodge the common-
        // bigram posting-list explosion on large histories.
        // Mixed CJK+ASCII queries still reach the provider, where
        // `NgramQueryMode::CjkOnly` strips the costly ASCII grams.
        let want_ngram = match plan {
            SearchPlan::Fuzzy => true,
            SearchPlan::Hybrid => has_cjk(normalized),
            _ => false,
        };
        let ngram_mode = if matches!(plan, SearchPlan::Hybrid) {
            NgramQueryMode::CjkOnly
        } else {
            NgramQueryMode::Full
        };
        let fts_mode = if matches!(plan, SearchPlan::Hybrid) {
            FtsQueryMode::AsciiPrefix
        } else {
            FtsQueryMode::WholeToken
        };
        let branch_count = usize::from(want_label)
            + usize::from(want_substring)
            + usize::from(want_fts)
            + usize::from(want_ngram);
        let branch_bytes = budget.max_bytes().checked_div(branch_count).unwrap_or(0);
        let branch_budget = SearchCandidateBudget::new(budget.max_count(), branch_bytes);

        // Only the implicit `Hybrid` plan opts into the recent-window
        // bound. There FTS gives word-level recall and ngram gives CJK
        // recall over the full corpus, so trading substring coverage for
        // predictable per-keystroke latency on large histories is a fair
        // deal. Explicit modes (`Exact`, `Fuzzy`) preserve full coverage:
        //
        // * `Exact` — substring is the only branch, so bounding it would
        //   silently hide older matches.
        // * `Fuzzy` — ngram returns empty for long ASCII queries (CJK or
        //   ≤ 8 chars only), so substring is the de-facto matcher there
        //   and bounding it would regress non-CJK fuzzy searches.
        let bounded_substring = matches!(plan, SearchPlan::Hybrid);
        let label_fut = async {
            if want_label {
                self.provider
                    .label_candidates(normalized, filters, branch_budget, cancel)
                    .await
            } else {
                Ok(Vec::new())
            }
        };
        let substring_fut = async {
            if want_substring {
                self.provider
                    .substring_candidates(
                        normalized,
                        filters,
                        branch_budget,
                        bounded_substring,
                        cancel,
                    )
                    .await
            } else {
                Ok(Vec::new())
            }
        };
        let fts_fut = async {
            if want_fts {
                self.provider
                    .fulltext_candidates(normalized, filters, branch_budget, fts_mode, cancel)
                    .await
            } else {
                Ok(Vec::new())
            }
        };
        let ngram_fut = async {
            if want_ngram {
                self.provider
                    .ngram_candidates(normalized, filters, branch_budget, ngram_mode, cancel)
                    .await
            } else {
                Ok(Vec::new())
            }
        };

        let (label, substring, fts, ngram) =
            tokio::try_join!(label_fut, substring_fut, fts_fut, ngram_fut)?;
        let truncated = branch_may_be_cut(&label, branch_budget, |hit| hit)
            || branch_may_be_cut(&substring, branch_budget, |hit| hit)
            || branch_may_be_cut(&fts, branch_budget, |hit| &hit.candidate)
            || branch_may_be_cut(&ngram, branch_budget, |hit| &hit.candidate);
        Ok(BranchHits {
            label,
            substring,
            fts,
            ngram,
            truncated,
        })
    }

    /// The recent listing for [`SearchQuery::pinned_section`]: the pinned
    /// entries the filters admit, then `limit` unpinned ones. The two halves
    /// are fetched and ranked apart, so neither can push rows out of the other,
    /// and each keeps the configured recent order within itself.
    async fn recent_with_pinned_section(
        &self,
        filters: &SearchFilters,
        recent_order: RecentOrder,
        limit: usize,
        cancel: &CancellationToken,
    ) -> Result<Vec<SearchResult>> {
        let pinned_filters = SearchFilters {
            pinned_only: true,
            exclude_pinned: false,
            ..filters.clone()
        };
        let history_filters = SearchFilters {
            exclude_pinned: true,
            ..filters.clone()
        };
        let (pinned, history) = self
            .provider
            .recent_entries_sectioned(
                &pinned_filters,
                &history_filters,
                recent_order,
                SearchCandidateBudget::new(MAX_RESULT_LIMIT, MAX_SEARCH_CANDIDATE_BYTES),
                SearchCandidateBudget::new(limit, MAX_SEARCH_CANDIDATE_BYTES),
                cancel,
            )
            .await?;
        let no_scores = HashMap::new();
        let rank_section = |candidates: Vec<SearchCandidate>, cap: usize| {
            let mut ranked = self.rank_all("", candidates, &no_scores, &no_scores, recent_order);
            ranked.sort_by(|left, right| {
                right
                    .score
                    .partial_cmp(&left.score)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            ranked.truncate(cap);
            ranked
        };
        // A provider without a shared snapshot reads the halves one after the
        // other, so a pin toggle landing between them can list one entry in
        // both. Keep it once, in the pinned half, so the ids stay unique for
        // the palette's keyed rows and selection.
        let mut results = rank_section(pinned, MAX_RESULT_LIMIT);
        let pinned_ids: HashSet<EntryId> = results.iter().map(|r| r.entry_id).collect();
        results.extend(
            rank_section(history, limit)
                .into_iter()
                .filter(|r| !pinned_ids.contains(&r.entry_id)),
        );
        Ok(results)
    }

    fn rank_all(
        &self,
        normalized: &str,
        candidates: Vec<SearchCandidate>,
        fts_scores: &HashMap<EntryId, f32>,
        ngram_overlap: &HashMap<EntryId, f32>,
        recent_order: RecentOrder,
    ) -> Vec<SearchResult> {
        let now = OffsetDateTime::now_utc();
        let mut results = Vec::with_capacity(candidates.len());
        for candidate in candidates {
            let id = candidate.entry_id;
            if let Some(result) = self.ranker.rank(
                normalized,
                candidate,
                fts_scores.get(&id).copied().unwrap_or(0.0),
                ngram_overlap.get(&id).copied().unwrap_or(0.0),
                now,
                recent_order,
            ) {
                results.push(result);
            }
        }
        results
    }
}

/// What the branches of one search returned.
struct BranchHits {
    label: Vec<SearchCandidate>,
    substring: Vec<SearchCandidate>,
    fts: Vec<FtsCandidate>,
    ngram: Vec<NgramCandidate>,
    /// A branch filled its budget, so it may have left matches behind.
    truncated: bool,
}

/// Whether a branch may have stopped at `budget` rather than at its last match.
///
/// Reaching the count is certain to. The byte ceiling is not visible from
/// here, and a provider growing its vector can refuse a row once half of the
/// ceiling is in use, so anything past that half counts as cut.
fn branch_may_be_cut<T>(
    hits: &[T],
    budget: SearchCandidateBudget,
    candidate: impl Fn(&T) -> &SearchCandidate,
) -> bool {
    let used = hits
        .iter()
        .map(|hit| std::mem::size_of::<T>() + candidate(hit).owned_byte_count())
        .sum::<usize>();
    !hits.is_empty() && (hits.len() >= budget.max_count() || used > budget.max_bytes() / 2)
}

fn normalized_query(query: &SearchQuery) -> String {
    if query.normalized.is_empty() {
        normalize_text(&query.raw)
    } else {
        query.normalized.clone()
    }
}

/// Whether rows of `plan` replace their head preview with a match excerpt.
const fn shows_excerpts(plan: SearchPlan) -> bool {
    matches!(
        plan,
        SearchPlan::Exact | SearchPlan::FullText | SearchPlan::Fuzzy | SearchPlan::Hybrid
    )
}

const fn shows_match_excerpt(result: &SearchResult) -> bool {
    matches!(
        result.sensitivity,
        Sensitivity::Public | Sensitivity::Unknown
    ) && matches!(
        result.content_kind,
        ContentKind::Text
            | ContentKind::Code
            | ContentKind::RichText
            | ContentKind::Unknown
            | ContentKind::Image
    )
}

fn push_or_merge(
    candidates: &mut Vec<SearchCandidate>,
    candidate_indexes: &mut HashMap<EntryId, usize>,
    candidate: SearchCandidate,
) {
    if let Some(&index) = candidate_indexes.get(&candidate.entry_id) {
        let kept = &mut candidates[index];
        kept.text_match = kept.text_match.max(candidate.text_match);
        kept.label_match = kept.label_match.max(candidate.label_match);
        return;
    }
    candidate_indexes.insert(candidate.entry_id, candidates.len());
    candidates.push(candidate);
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use crate::{EntryFactory, RankReason, TextMatch, model::SearchResult};

    use super::*;

    #[derive(Default)]
    struct StubProvider {
        recent: Vec<SearchCandidate>,
        label: Vec<SearchCandidate>,
        substring: Vec<SearchCandidate>,
        fts: Vec<FtsCandidate>,
        ngram: Vec<NgramCandidate>,
        seen: Mutex<Vec<&'static str>>,
        fts_mode: Mutex<Option<FtsQueryMode>>,
        ngram_mode: Mutex<Option<NgramQueryMode>>,
        recent_limit: Mutex<Option<usize>>,
        branch_budgets: Mutex<Vec<SearchCandidateBudget>>,
    }

    #[async_trait]
    impl SearchCandidateProvider for StubProvider {
        async fn recent_entries(
            &self,
            _filters: &SearchFilters,
            _order: RecentOrder,
            budget: SearchCandidateBudget,
            _cancel: &CancellationToken,
        ) -> Result<Vec<SearchCandidate>> {
            self.seen.lock().unwrap().push("recent");
            *self.recent_limit.lock().unwrap() = Some(budget.max_count());
            self.branch_budgets.lock().unwrap().push(budget);
            Ok(self.recent.clone())
        }

        // Not recorded in `seen` / `branch_budgets`: those pin the body
        // branches each plan dispatches, which the label branch rides beside.
        async fn label_candidates(
            &self,
            _normalized: &str,
            _filters: &SearchFilters,
            _budget: SearchCandidateBudget,
            _cancel: &CancellationToken,
        ) -> Result<Vec<SearchCandidate>> {
            Ok(self.label.clone())
        }

        async fn substring_candidates(
            &self,
            _normalized: &str,
            _filters: &SearchFilters,
            budget: SearchCandidateBudget,
            _bounded: bool,
            _cancel: &CancellationToken,
        ) -> Result<Vec<SearchCandidate>> {
            self.seen.lock().unwrap().push("substring");
            self.branch_budgets.lock().unwrap().push(budget);
            Ok(self.substring.clone())
        }

        async fn fulltext_candidates(
            &self,
            _normalized: &str,
            _filters: &SearchFilters,
            budget: SearchCandidateBudget,
            mode: FtsQueryMode,
            _cancel: &CancellationToken,
        ) -> Result<Vec<FtsCandidate>> {
            self.seen.lock().unwrap().push("fts");
            *self.fts_mode.lock().unwrap() = Some(mode);
            self.branch_budgets.lock().unwrap().push(budget);
            Ok(self.fts.clone())
        }

        async fn ngram_candidates(
            &self,
            _normalized: &str,
            _filters: &SearchFilters,
            budget: SearchCandidateBudget,
            mode: NgramQueryMode,
            _cancel: &CancellationToken,
        ) -> Result<Vec<NgramCandidate>> {
            self.seen.lock().unwrap().push("ngram");
            *self.ngram_mode.lock().unwrap() = Some(mode);
            self.branch_budgets.lock().unwrap().push(budget);
            Ok(self.ngram.clone())
        }
    }

    /// Identity ranker: surfaces every candidate with score = sum of raw
    /// signals so tests can inspect the orchestration behavior independently
    /// from `nagori-search`'s real ranker.
    struct SumRanker;

    impl Ranker for SumRanker {
        fn rank(
            &self,
            _query: &str,
            candidate: SearchCandidate,
            fts_score: f32,
            ngram_overlap: f32,
            _now: OffsetDateTime,
            _recent_order: RecentOrder,
        ) -> Option<SearchResult> {
            let score = fts_score.abs() + ngram_overlap + 1.0;
            Some(SearchResult {
                entry_id: candidate.entry_id,
                score,
                rank_reason: vec![RankReason::Recent],
                content_kind: candidate.content_kind,
                created_at: candidate.created_at,
                pinned: candidate.pinned,
                sensitivity: candidate.sensitivity,
                source_app_name: candidate.source_app_name,
                language: candidate.language,
                preview: candidate.preview,
                image_width: None,
                image_height: None,
                label: None,
                content_hash: None,
            })
        }
    }

    fn entry(text: &str) -> SearchCandidate {
        SearchCandidate::from_entry(&EntryFactory::from_text(text), "")
    }

    #[tokio::test]
    async fn recent_plan_only_calls_recent_primitive() {
        let provider = StubProvider {
            recent: vec![entry("alpha"), entry("beta")],
            ..Default::default()
        };
        let svc = SearchService::new(&provider, &SumRanker);

        let mut q = SearchQuery::new("", String::new(), 10);
        q.mode = SearchMode::Recent;
        let results = svc.search(q).await.unwrap();

        assert_eq!(results.len(), 2);
        assert_eq!(*provider.seen.lock().unwrap(), vec!["recent"]);
    }

    #[tokio::test]
    async fn ranking_reports_a_branch_that_filled_its_byte_budget() {
        // One branch hands back more than half of what it may hold, so there
        // may be matches it had no room for.
        let mut wide = entry("wide");
        wide.preview = "x".repeat(MAX_RANKING_BYTES / 4);
        let provider = StubProvider {
            substring: vec![wide],
            ..Default::default()
        };
        let svc = SearchService::new(&provider, &SumRanker);
        let mut q = SearchQuery::new("wide", String::new(), 10);
        q.mode = SearchMode::Auto;
        let ranking = svc.rank(&q).await.unwrap();
        assert_eq!(ranking.entries.len(), 1);
        assert!(ranking.truncated);

        let provider = StubProvider {
            substring: vec![entry("narrow")],
            ..Default::default()
        };
        let svc = SearchService::new(&provider, &SumRanker);
        assert!(!svc.rank(&q).await.unwrap().truncated);
    }

    #[tokio::test]
    async fn ranking_ignores_the_query_limit() {
        let provider = StubProvider {
            substring: (0..30).map(|n| entry(&format!("row {n}"))).collect(),
            ..Default::default()
        };
        let svc = SearchService::new(&provider, &SumRanker);
        let mut q = SearchQuery::new("row", String::new(), 10);
        q.mode = SearchMode::Auto;
        let ranking = svc.rank(&q).await.unwrap();
        assert_eq!(ranking.entries.len(), 30);
        assert!(ranking.entries.iter().all(|entry| entry.signals.is_some()));
    }

    #[tokio::test]
    async fn pinned_section_lists_an_entry_read_by_both_halves_once() {
        // The stub answers both recent reads with the same rows, as a pin
        // toggle between the two reads could.
        let provider = StubProvider {
            recent: vec![entry("alpha"), entry("beta")],
            ..Default::default()
        };
        let svc = SearchService::new(&provider, &SumRanker);

        let mut q = SearchQuery::new("", String::new(), 10);
        q.mode = SearchMode::Recent;
        q.pinned_section = true;
        let results = svc.search(q).await.unwrap();

        assert_eq!(results.len(), 2);
        assert_eq!(*provider.seen.lock().unwrap(), vec!["recent", "recent"]);
    }

    #[tokio::test]
    async fn pinned_section_reads_both_halves_through_the_sectioned_read() {
        // A provider with a shared snapshot answers both halves in one call;
        // the service must use it rather than two separate recent reads.
        struct Sectioned(Mutex<usize>);
        #[async_trait]
        impl SearchCandidateProvider for Sectioned {
            async fn recent_entries(
                &self,
                _filters: &SearchFilters,
                _order: RecentOrder,
                _budget: SearchCandidateBudget,
                _cancel: &CancellationToken,
            ) -> Result<Vec<SearchCandidate>> {
                panic!("the sectioned listing must not read the halves apart");
            }
            async fn recent_entries_sectioned(
                &self,
                pinned: &SearchFilters,
                history: &SearchFilters,
                _order: RecentOrder,
                _pinned_budget: SearchCandidateBudget,
                _history_budget: SearchCandidateBudget,
                _cancel: &CancellationToken,
            ) -> Result<(Vec<SearchCandidate>, Vec<SearchCandidate>)> {
                assert!(pinned.pinned_only && !pinned.exclude_pinned);
                assert!(history.exclude_pinned && !history.pinned_only);
                *self.0.lock().unwrap() += 1;
                Ok((vec![entry("pin")], vec![entry("row")]))
            }
            async fn substring_candidates(
                &self,
                _normalized: &str,
                _filters: &SearchFilters,
                _budget: SearchCandidateBudget,
                _bounded: bool,
                _cancel: &CancellationToken,
            ) -> Result<Vec<SearchCandidate>> {
                Ok(Vec::new())
            }
            async fn fulltext_candidates(
                &self,
                _normalized: &str,
                _filters: &SearchFilters,
                _budget: SearchCandidateBudget,
                _mode: FtsQueryMode,
                _cancel: &CancellationToken,
            ) -> Result<Vec<FtsCandidate>> {
                Ok(Vec::new())
            }
            async fn ngram_candidates(
                &self,
                _normalized: &str,
                _filters: &SearchFilters,
                _budget: SearchCandidateBudget,
                _mode: NgramQueryMode,
                _cancel: &CancellationToken,
            ) -> Result<Vec<NgramCandidate>> {
                Ok(Vec::new())
            }
        }
        let provider = Sectioned(Mutex::new(0));
        let svc = SearchService::new(&provider, &SumRanker);
        let mut q = SearchQuery::new("", String::new(), 10);
        q.mode = SearchMode::Recent;
        q.pinned_section = true;
        let results = svc.search(q).await.unwrap();
        assert_eq!(results.len(), 2);
        assert_eq!(*provider.0.lock().unwrap(), 1);
    }

    #[tokio::test]
    async fn recent_plan_fetches_exactly_limit_candidates() {
        // The Recent listing order is fully determined by the provider's SQL
        // ordering, so the service must not oversample it: it asks for exactly
        // `limit` rows, not `limit * CANDIDATE_OVERSAMPLE`.
        let provider = StubProvider {
            recent: vec![entry("alpha")],
            ..Default::default()
        };
        let svc = SearchService::new(&provider, &SumRanker);

        let mut q = SearchQuery::new("", String::new(), 10);
        q.mode = SearchMode::Recent;
        svc.search(q).await.unwrap();

        assert_eq!(*provider.recent_limit.lock().unwrap(), Some(10));
    }

    #[tokio::test]
    async fn explicit_recent_with_query_ranks_as_recency_listing() {
        // `SearchMode::Recent` is a recency listing: a typed query must be
        // ignored at ranking time, not used to cull non-matching entries.
        struct QueryRecorder(Mutex<Vec<String>>);
        impl Ranker for QueryRecorder {
            fn rank(
                &self,
                query: &str,
                candidate: SearchCandidate,
                fts_score: f32,
                ngram_overlap: f32,
                now: OffsetDateTime,
                recent_order: RecentOrder,
            ) -> Option<SearchResult> {
                self.0.lock().unwrap().push(query.to_owned());
                SumRanker.rank(
                    query,
                    candidate,
                    fts_score,
                    ngram_overlap,
                    now,
                    recent_order,
                )
            }
        }
        let provider = StubProvider {
            recent: vec![entry("alpha"), entry("beta")],
            ..Default::default()
        };
        let recorder = QueryRecorder(Mutex::new(Vec::new()));
        let svc = SearchService::new(&provider, &recorder);

        let mut q = SearchQuery::new("no-match", "no-match".to_owned(), 10);
        q.mode = SearchMode::Recent;
        let results = svc.search(q).await.unwrap();

        assert_eq!(results.len(), 2, "query must not cull recent entries");
        assert_eq!(*provider.seen.lock().unwrap(), vec!["recent"]);
        assert!(
            recorder.0.lock().unwrap().iter().all(String::is_empty),
            "Recent plan must rank with an empty query"
        );
    }

    #[tokio::test]
    async fn hybrid_cjk_query_fans_out_substring_fts_and_ngram() {
        let a = entry("alpha");
        let b = entry("beta");
        let c = entry("gamma");
        let provider = StubProvider {
            substring: vec![a.clone()],
            fts: vec![FtsCandidate {
                candidate: b.clone(),
                fts_score: -1.5,
            }],
            ngram: vec![NgramCandidate {
                candidate: c.clone(),
                ngram_overlap: 0.75,
            }],
            ..Default::default()
        };
        let svc = SearchService::new(&provider, &SumRanker);

        // A CJK query keeps ngram in the Auto/Hybrid fan-out, and the
        // orchestrator must ask for CJK-only grams there.
        let q = SearchQuery::new("検索", "検索".to_owned(), 10);
        let results = svc.search(q).await.unwrap();
        let calls = provider.seen.lock().unwrap().clone();

        assert_eq!(calls, vec!["substring", "fts", "ngram"]);
        assert_eq!(
            *provider.fts_mode.lock().unwrap(),
            Some(FtsQueryMode::AsciiPrefix)
        );
        assert_eq!(
            *provider.ngram_mode.lock().unwrap(),
            Some(NgramQueryMode::CjkOnly)
        );
        assert_eq!(results.len(), 3);
    }

    #[tokio::test]
    async fn hybrid_candidate_branches_split_one_search_byte_budget() {
        let provider = StubProvider::default();
        let svc = SearchService::new(&provider, &SumRanker);

        let q = SearchQuery::new("検索", "検索".to_owned(), MAX_RESULT_LIMIT);
        svc.search(q).await.unwrap();

        // Substring, FTS and ngram (recorded) plus the label branch share one
        // budget four ways.
        let budgets = provider.branch_budgets.lock().unwrap().clone();
        assert_eq!(budgets.len(), 3);
        assert!(budgets.iter().all(|budget| {
            budget.max_count() == MAX_RESULT_LIMIT * CANDIDATE_OVERSAMPLE
                && budget.max_bytes() == MAX_SEARCH_CANDIDATE_BYTES / 4
        }));
        assert!(
            budgets
                .iter()
                .map(|budget| budget.max_bytes())
                .sum::<usize>()
                + MAX_SEARCH_CANDIDATE_BYTES / 4
                <= MAX_SEARCH_CANDIDATE_BYTES
        );
    }

    #[tokio::test]
    async fn label_hits_merge_their_match_into_body_hits() {
        // Scores each candidate by its label match so the merge is observable.
        struct LabelRanker;
        impl Ranker for LabelRanker {
            fn rank(
                &self,
                query: &str,
                candidate: SearchCandidate,
                fts_score: f32,
                ngram_overlap: f32,
                now: OffsetDateTime,
                recent_order: RecentOrder,
            ) -> Option<SearchResult> {
                let label_score = match candidate.label_match {
                    TextMatch::Exact => 3.0,
                    TextMatch::Prefix => 2.0,
                    TextMatch::Substring => 1.0,
                    TextMatch::None => 0.0,
                };
                SumRanker
                    .rank(
                        query,
                        candidate,
                        fts_score,
                        ngram_overlap,
                        now,
                        recent_order,
                    )
                    .map(|result| SearchResult {
                        score: label_score,
                        ..result
                    })
            }
        }
        let named = entry("SELECT 1");
        let mut label_hit = named.clone();
        label_hit.label_match = TextMatch::Exact;
        let provider = StubProvider {
            label: vec![label_hit],
            substring: vec![named.clone(), entry("other")],
            ..Default::default()
        };
        let results = SearchService::new(&provider, &LabelRanker)
            .search(SearchQuery::new("sql", "sql".to_owned(), 10))
            .await
            .unwrap();
        assert_eq!(
            results.len(),
            2,
            "the label hit and its body hit are one row"
        );
        assert_eq!(results[0].entry_id, named.entry_id);
        assert!((results[0].score - 3.0).abs() < f32::EPSILON);
    }

    #[tokio::test]
    async fn hybrid_ascii_query_skips_ngram() {
        // Pure-ASCII Auto queries are served by bounded substring plus FTS
        // whole tokens / prefixes of at least three characters. Ngram is not
        // dispatched, so the common-bigram posting-list scan never runs.
        let provider = StubProvider {
            substring: vec![entry("alpha")],
            fts: vec![FtsCandidate {
                candidate: entry("beta"),
                fts_score: -1.5,
            }],
            ngram: vec![NgramCandidate {
                candidate: entry("gamma"),
                ngram_overlap: 0.75,
            }],
            ..Default::default()
        };
        let svc = SearchService::new(&provider, &SumRanker);

        let q = SearchQuery::new("needle", "needle".to_owned(), 10);
        let results = svc.search(q).await.unwrap();
        let calls = provider.seen.lock().unwrap().clone();

        assert_eq!(calls, vec!["substring", "fts"], "ngram must not run");
        assert_eq!(
            *provider.fts_mode.lock().unwrap(),
            Some(FtsQueryMode::AsciiPrefix)
        );
        assert!(provider.ngram_mode.lock().unwrap().is_none());
        assert_eq!(results.len(), 2);
    }

    #[tokio::test]
    async fn fuzzy_ascii_query_uses_full_ngram_mode() {
        // Explicit Fuzzy keeps ngram for ASCII (its typo tolerance lives there)
        // and must request the full gram set, not the CJK-only subset.
        let provider = StubProvider {
            substring: vec![entry("alpha")],
            ngram: vec![NgramCandidate {
                candidate: entry("gamma"),
                ngram_overlap: 0.75,
            }],
            ..Default::default()
        };
        let svc = SearchService::new(&provider, &SumRanker);

        let mut q = SearchQuery::new("needel", "needel".to_owned(), 10);
        q.mode = SearchMode::Fuzzy;
        let results = svc.search(q).await.unwrap();
        let calls = provider.seen.lock().unwrap().clone();

        // Fuzzy fans out substring + ngram (no FTS branch).
        assert_eq!(calls, vec!["substring", "ngram"]);
        assert_eq!(
            *provider.ngram_mode.lock().unwrap(),
            Some(NgramQueryMode::Full)
        );
        assert_eq!(results.len(), 2);
    }

    #[tokio::test]
    async fn duplicate_candidates_collapse_signals_per_entry() {
        let shared = entry("dup");
        let provider = StubProvider {
            substring: vec![shared.clone()],
            fts: vec![FtsCandidate {
                candidate: shared.clone(),
                fts_score: -2.0,
            }],
            ngram: vec![NgramCandidate {
                candidate: shared.clone(),
                ngram_overlap: 0.5,
            }],
            ..Default::default()
        };
        let svc = SearchService::new(&provider, &SumRanker);

        // A CJK query exercises all three branches (substring + FTS + ngram)
        // in the Auto/Hybrid plan, so the dedup collapses every signal onto the
        // one shared entry.
        let q = SearchQuery::new("検索", "検索".to_owned(), 10);
        let results = svc.search(q).await.unwrap();

        assert_eq!(results.len(), 1, "deduped to a single entry");
        let result = &results[0];
        // SumRanker score = |fts_score| + ngram_overlap + 1.0 = 2.0 + 0.5 + 1.0
        assert!((result.score - 3.5).abs() < f32::EPSILON);
    }

    #[test]
    fn duplicate_candidates_keep_the_strongest_text_match() {
        let mut weak = entry("shared");
        weak.text_match = crate::TextMatch::Substring;
        let mut strong = weak.clone();
        strong.text_match = crate::TextMatch::Exact;
        let mut candidates = Vec::new();
        let mut indexes = HashMap::new();

        push_or_merge(&mut candidates, &mut indexes, weak);
        push_or_merge(&mut candidates, &mut indexes, strong);

        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].text_match, crate::TextMatch::Exact);
    }

    #[tokio::test]
    async fn results_sorted_descending_and_truncated_to_limit() {
        let mut hits = Vec::new();
        for fts in [-5.0_f32, -1.0, -3.0, -2.0] {
            hits.push(FtsCandidate {
                candidate: entry(&format!("fts{fts}")),
                fts_score: fts,
            });
        }
        let provider = StubProvider {
            fts: hits,
            ..Default::default()
        };
        let svc = SearchService::new(&provider, &SumRanker);

        let mut q = SearchQuery::new("xyz", "xyz".to_owned(), 2);
        q.mode = SearchMode::FullText;
        let results = svc.search(q).await.unwrap();

        let scores: Vec<f32> = results.iter().map(|r| r.score).collect();
        assert_eq!(
            *provider.fts_mode.lock().unwrap(),
            Some(FtsQueryMode::WholeToken)
        );
        assert_eq!(scores.len(), 2);
        assert!(scores[0] >= scores[1]);
        // Top score must come from the strongest |fts| signal (5.0 → 6.0).
        assert!((scores[0] - 6.0).abs() < f32::EPSILON);
    }

    #[test]
    fn search_plan_resolves_modes() {
        assert_eq!(
            SearchPlan::resolve(SearchMode::Auto, ""),
            SearchPlan::Recent
        );
        assert_eq!(
            SearchPlan::resolve(SearchMode::Auto, "needle"),
            SearchPlan::Hybrid,
        );
        assert_eq!(
            SearchPlan::resolve(SearchMode::Recent, "needle"),
            SearchPlan::Recent,
        );
        assert_eq!(
            SearchPlan::resolve(SearchMode::Exact, "needle"),
            SearchPlan::Exact,
        );
        assert_eq!(
            SearchPlan::resolve(SearchMode::FullText, "needle"),
            SearchPlan::FullText,
        );
        assert_eq!(
            SearchPlan::resolve(SearchMode::Fuzzy, "needle"),
            SearchPlan::Fuzzy,
        );
        // Semantic resolves to its own plan; the daemon routes it to the
        // embed-then-rank path, and direct callers get an empty result set.
        assert_eq!(
            SearchPlan::resolve(SearchMode::Semantic, "needle"),
            SearchPlan::Semantic,
        );
    }

    #[tokio::test]
    async fn semantic_plan_yields_no_text_candidates() {
        let provider = StubProvider {
            recent: vec![entry("alpha")],
            substring: vec![entry("beta")],
            fts: vec![FtsCandidate {
                candidate: entry("gamma"),
                fts_score: -1.0,
            }],
            ngram: vec![NgramCandidate {
                candidate: entry("delta"),
                ngram_overlap: 0.5,
            }],
            ..Default::default()
        };
        let svc = SearchService::new(&provider, &SumRanker);

        let mut q = SearchQuery::new("xyz", "xyz".to_owned(), 10);
        q.mode = SearchMode::Semantic;
        let results = svc.search(q).await.unwrap();

        // No text fan-out runs for the semantic plan, so a caller without an
        // embedder simply gets nothing rather than text results.
        assert!(results.is_empty());
        assert!(provider.seen.lock().unwrap().is_empty());
    }

    /// Provider that fails exactly one branch and returns empty for the rest,
    /// so each test pins which fetch the error surfaced from.
    struct FailingProvider {
        fail_on: &'static str,
    }

    #[async_trait]
    impl SearchCandidateProvider for FailingProvider {
        async fn recent_entries(
            &self,
            _filters: &SearchFilters,
            _order: RecentOrder,
            _budget: SearchCandidateBudget,
            _cancel: &CancellationToken,
        ) -> Result<Vec<SearchCandidate>> {
            if self.fail_on == "recent" {
                return Err(crate::AppError::search("recent boom"));
            }
            Ok(Vec::new())
        }

        async fn substring_candidates(
            &self,
            _normalized: &str,
            _filters: &SearchFilters,
            _budget: SearchCandidateBudget,
            _bounded: bool,
            _cancel: &CancellationToken,
        ) -> Result<Vec<SearchCandidate>> {
            if self.fail_on == "substring" {
                return Err(crate::AppError::search("substring boom"));
            }
            Ok(Vec::new())
        }

        async fn fulltext_candidates(
            &self,
            _normalized: &str,
            _filters: &SearchFilters,
            _budget: SearchCandidateBudget,
            _mode: FtsQueryMode,
            _cancel: &CancellationToken,
        ) -> Result<Vec<FtsCandidate>> {
            if self.fail_on == "fts" {
                return Err(crate::AppError::search("fts boom"));
            }
            Ok(Vec::new())
        }

        async fn ngram_candidates(
            &self,
            _normalized: &str,
            _filters: &SearchFilters,
            _budget: SearchCandidateBudget,
            _mode: NgramQueryMode,
            _cancel: &CancellationToken,
        ) -> Result<Vec<NgramCandidate>> {
            if self.fail_on == "ngram" {
                return Err(crate::AppError::search("ngram boom"));
            }
            Ok(Vec::new())
        }
    }

    #[tokio::test]
    async fn recent_branch_error_propagates() {
        let provider = FailingProvider { fail_on: "recent" };
        let svc = SearchService::new(&provider, &SumRanker);

        let mut q = SearchQuery::new("", String::new(), 10);
        q.mode = SearchMode::Recent;
        let err = svc
            .search(q)
            .await
            .expect_err("recent failure must propagate");
        assert!(err.to_string().contains("recent boom"), "got {err}");
    }

    #[tokio::test]
    async fn substring_branch_error_propagates_through_try_join() {
        let provider = FailingProvider {
            fail_on: "substring",
        };
        let svc = SearchService::new(&provider, &SumRanker);

        // Auto/Hybrid ASCII query fans out substring + FTS; the failed branch
        // must abort the `try_join!` and surface as an `Err`.
        let q = SearchQuery::new("needle", "needle".to_owned(), 10);
        let err = svc
            .search(q)
            .await
            .expect_err("substring failure must propagate");
        assert!(err.to_string().contains("substring boom"), "got {err}");
    }

    #[tokio::test]
    async fn fulltext_branch_error_propagates_through_try_join() {
        let provider = FailingProvider { fail_on: "fts" };
        let svc = SearchService::new(&provider, &SumRanker);

        let q = SearchQuery::new("needle", "needle".to_owned(), 10);
        let err = svc.search(q).await.expect_err("fts failure must propagate");
        assert!(err.to_string().contains("fts boom"), "got {err}");
    }

    #[tokio::test]
    async fn ngram_branch_error_propagates_through_try_join() {
        let provider = FailingProvider { fail_on: "ngram" };
        let svc = SearchService::new(&provider, &SumRanker);

        // Explicit Fuzzy keeps the ngram branch for ASCII queries.
        let mut q = SearchQuery::new("needel", "needel".to_owned(), 10);
        q.mode = SearchMode::Fuzzy;
        let err = svc
            .search(q)
            .await
            .expect_err("ngram failure must propagate");
        assert!(err.to_string().contains("ngram boom"), "got {err}");
    }
}
