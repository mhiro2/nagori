//! Domain services that orchestrate repository primitives.
//!
//! Services own no storage of their own; they sit between the pure domain
//! model in `nagori-core` and the I/O-heavy crates (`nagori-storage`,
//! `nagori-search`).

pub mod search;

pub use search::{
    FtsCandidate, FtsQueryMode, MAX_RANKED_CANDIDATES, MAX_RESULT_LIMIT,
    MAX_SEARCH_CANDIDATE_BYTES, NgramCandidate, NgramQueryMode, RankSignals, RankedEntry, Ranker,
    Ranking, SearchCandidateBudget, SearchCandidateProvider, SearchPlan, SearchService,
};
