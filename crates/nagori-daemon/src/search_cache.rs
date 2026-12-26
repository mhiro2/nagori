use std::sync::{Arc, Mutex, MutexGuard};

use nagori_core::{RecentOrder, SearchFilters, SearchMode, SearchQuery, SearchResult};
use tracing::warn;

/// Maximum normalized-query length that participates in the cache.
///
/// Empty queries (the `Recent` plan) plus the first few keystrokes are the
/// hottest path — beyond that, results turn over too quickly for caching to
/// help.
pub const CACHEABLE_QUERY_LEN: usize = 8;

/// Default capacity for [`RecentSearchCache`]. Small on purpose: the cache
/// stores cloned `SearchResult` payloads and the working set for "empty +
/// short prefix" tends to be tiny.
pub const DEFAULT_CACHE_CAPACITY: usize = 32;

/// Composite key identifying a cacheable [`SearchQuery`].
///
/// All `SearchFilters` fields participate in the key via the derived
/// `PartialEq` — including `pinned_only`, `source_app`, `created_after`,
/// and `created_before` — so two palette searches that differ only in
/// their date-range filter never collide on a single LRU slot. The
/// cache stays equality-based rather than hashing because
/// `OffsetDateTime` doesn't implement `Hash`; fine for a sub-32-entry
/// working set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheKey {
    pub normalized: String,
    pub mode: SearchMode,
    pub recent_order: RecentOrder,
    pub limit: usize,
    pub filters: SearchFilters,
    pub pinned_section: bool,
}

impl CacheKey {
    pub fn from_query(query: &SearchQuery) -> Self {
        // The storage layer renders `filters.kinds` as `WHERE kind IN (…)`,
        // so two queries that differ only in the ordering or duplicates of
        // the kinds list return the same rows. Normalising here ensures
        // they share a single cache slot — without this, cycling palette
        // filters in a different order would defeat the cache and double
        // the LRU's working set.
        //
        // Other filter fields (`pinned_only`, `source_app`,
        // `created_after`, `created_before`) are *not* normalised because
        // they're already canonical — the storage layer maps each
        // distinct value to a distinct row set, so two cache entries
        // that differ in any of those fields must remain distinct slots
        // even if their `kinds` collapse to the same vector.
        let mut filters = query.filters.clone();
        filters.kinds.sort_unstable();
        filters.kinds.dedup();
        Self {
            normalized: query.normalized.clone(),
            mode: query.mode,
            recent_order: query.recent_order,
            limit: query.limit,
            filters,
            pinned_section: query.pinned_section,
        }
    }

    pub const fn is_eligible(&self) -> bool {
        self.normalized.len() <= CACHEABLE_QUERY_LEN
    }
}

/// Outcome of a single cache lookup performed under the cache lock.
///
/// On `Miss` the caller receives the cache's current `epoch`; threading it
/// back to [`RecentSearchCache::put_if_epoch`] lets the cache reject stale
/// inserts when a concurrent mutator invalidated between the `SQLite` read and
/// the put. Without that check, a slow query could overwrite a fresh empty
/// state with results that pre-date the mutation (TOCTOU).
#[derive(Debug)]
pub enum CacheLookup {
    Hit(Vec<SearchResult>),
    Miss { epoch: u64 },
}

/// Bounded LRU of recent search results, keyed by [`CacheKey`].
///
/// The cache lives in front of `SearchService` so the empty-query case
/// (`Recent` plan) and short prefix queries don't have to round-trip through
/// `SQLite` on every keystroke. Any mutation of the entry corpus
/// (insert / delete / pin / use-count bump / retention sweep) must call
/// [`RecentSearchCache::invalidate`] — stale hits would otherwise paper over
/// freshly captured rows or recently pinned entries.
///
/// `invalidate` bumps the epoch counter so the [`Self::lookup`] →
/// `store.search` → [`Self::put_if_epoch`] dance can detect concurrent
/// mutations and refuse to publish stale results.
///
/// A mutation that commits more than once holds a [`CacheSuspension`] instead:
/// invalidating before and after it would let a search cache rows in between
/// that the next commit deletes.
#[derive(Debug)]
pub struct RecentSearchCache {
    capacity: usize,
    entries: Vec<(CacheKey, Vec<SearchResult>)>,
    epoch: u64,
    /// Live [`CacheSuspension`]s. While any exists nothing is stored, so
    /// every lookup misses.
    suspensions: usize,
}

impl RecentSearchCache {
    pub fn new(capacity: usize) -> Self {
        let capacity = capacity.max(1);
        Self {
            capacity,
            entries: Vec::with_capacity(capacity),
            epoch: 0,
            suspensions: 0,
        }
    }

    pub fn get(&mut self, key: &CacheKey) -> Option<Vec<SearchResult>> {
        let pos = self.entries.iter().position(|(k, _)| k == key)?;
        let entry = self.entries.remove(pos);
        let value = entry.1.clone();
        self.entries.push(entry);
        Some(value)
    }

    /// Atomic "get-or-snapshot-epoch": returns either a hit, or the current
    /// epoch the caller should hand back to [`Self::put_if_epoch`] after it
    /// finishes its underlying query. Both branches happen under the same
    /// lock acquisition, so the epoch the caller sees is the same epoch the
    /// cache is in at the moment we observed a miss.
    pub fn lookup(&mut self, key: &CacheKey) -> CacheLookup {
        if let Some(hit) = self.get(key) {
            CacheLookup::Hit(hit)
        } else {
            CacheLookup::Miss { epoch: self.epoch }
        }
    }

    pub fn put(&mut self, key: CacheKey, value: Vec<SearchResult>) {
        if let Some(pos) = self.entries.iter().position(|(k, _)| k == &key) {
            self.entries.remove(pos);
        } else if self.entries.len() == self.capacity {
            self.entries.remove(0);
        }
        self.entries.push((key, value));
    }

    /// Insert only if the cache is not suspended and has not been invalidated
    /// since the lookup that observed `epoch`. Returns `true` when the put was
    /// accepted.
    ///
    /// Without this guard, a query running concurrently with a mutation
    /// (capture insert, retention sweep, …) could land its pre-mutation
    /// results into the cache *after* the mutation called
    /// [`Self::invalidate`], so future hits would lie about the corpus until
    /// the next invalidation.
    pub fn put_if_epoch(&mut self, key: CacheKey, value: Vec<SearchResult>, epoch: u64) -> bool {
        if self.suspensions > 0 || self.epoch != epoch {
            return false;
        }
        self.put(key, value);
        true
    }

    pub fn invalidate(&mut self) {
        self.entries.clear();
        // Wrapping is fine: even at one invalidation per nanosecond we'd need
        // ~584 years to wrap, and a wrap merely makes a stale `put_if_epoch`
        // accept a value the lookup pinned to the old epoch — i.e. equivalent
        // to it never having raced.
        self.epoch = self.epoch.wrapping_add(1);
    }

    pub const fn epoch(&self) -> u64 {
        self.epoch
    }

    pub const fn len(&self) -> usize {
        self.entries.len()
    }

    pub const fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl Default for RecentSearchCache {
    fn default() -> Self {
        Self::new(DEFAULT_CACHE_CAPACITY)
    }
}

/// Shared handle to a [`RecentSearchCache`].
///
/// Cloneable so the runtime, capture loop, and any future mutators all hold
/// the same logical cache. The std `Mutex` is fine here because the critical
/// section is a tiny `Vec` walk with no `.await` inside.
pub type SharedSearchCache = Arc<Mutex<RecentSearchCache>>;

/// Keeps a [`SharedSearchCache`] empty until dropped, for a mutation that
/// commits in several transactions.
///
/// Searches go to `SQLite` meanwhile. Dropping the guard — also on an error or
/// a cancelled task — invalidates once more, so a search that read the store
/// before the last commit cannot publish its rows afterwards.
#[must_use = "the cache is only suspended while the guard is alive"]
pub struct CacheSuspension {
    cache: SharedSearchCache,
}

impl CacheSuspension {
    pub fn new(cache: SharedSearchCache) -> Self {
        {
            let mut guard = lock_or_recover(&cache);
            guard.suspensions += 1;
            guard.invalidate();
        }
        Self { cache }
    }
}

impl Drop for CacheSuspension {
    fn drop(&mut self) {
        let mut guard = lock_or_recover(&self.cache);
        guard.suspensions -= 1;
        guard.invalidate();
    }
}

pub fn new_shared_cache() -> SharedSearchCache {
    Arc::new(Mutex::new(RecentSearchCache::default()))
}

/// Acquire a [`SharedSearchCache`] guard, recovering from a poisoned mutex.
///
/// If a previous holder panicked while the cache was locked, the OS-level
/// `Mutex` returns `Err(PoisonError)` on every subsequent `lock()`. The
/// review found that callers were silently dropping the guard in that case,
/// so a poisoned cache would keep serving stale invalidations: an
/// `invalidate()` call would no-op while a follow-up `put_if_epoch` could
/// still succeed. Recovering the inner data and forcing a fresh
/// invalidation closes that gap — a poisoned guard implies an in-flight
/// mutation panicked, so the cache cannot be trusted regardless. The state
/// inside is just a `Vec` that has no held invariants beyond LRU ordering,
/// so taking the inner value is safe.
pub fn lock_or_recover(cache: &SharedSearchCache) -> MutexGuard<'_, RecentSearchCache> {
    cache.lock().unwrap_or_else(|poison| {
        warn!("search_cache_mutex_poisoned reason=recovering");
        let mut guard = poison.into_inner();
        // Force-invalidate so any half-applied state from the panicking
        // holder cannot leak into subsequent hits.
        guard.invalidate();
        guard
    })
}

#[cfg(test)]
mod tests {
    use nagori_core::{ContentKind, EntryId, RankReason, Sensitivity};
    use time::OffsetDateTime;

    use super::*;

    fn sample_result(score: f32) -> SearchResult {
        SearchResult {
            entry_id: EntryId::new(),
            score,
            rank_reason: vec![RankReason::Recent],
            preview: String::new(),
            content_kind: ContentKind::Text,
            created_at: OffsetDateTime::now_utc(),
            pinned: false,
            sensitivity: Sensitivity::Public,
            source_app_name: None,
            language: None,
            image_width: None,
            image_height: None,
            label: None,
            content_hash: None,
        }
    }

    fn key(normalized: &str) -> CacheKey {
        CacheKey {
            normalized: normalized.to_owned(),
            mode: SearchMode::Auto,
            recent_order: RecentOrder::ByRecency,
            limit: 50,
            filters: SearchFilters::default(),
            pinned_section: false,
        }
    }

    #[test]
    fn eligibility_covers_empty_and_short_queries() {
        assert!(key("").is_eligible());
        assert!(key("ab").is_eligible());
        assert!(key("abcdefgh").is_eligible());
        assert!(!key("abcdefghi").is_eligible());
    }

    #[test]
    fn put_then_get_roundtrips_results() {
        let mut cache = RecentSearchCache::new(4);
        let value = vec![sample_result(1.0)];
        cache.put(key("abc"), value.clone());
        let hit = cache.get(&key("abc")).expect("cache hit");
        assert_eq!(hit.len(), value.len());
        assert!((hit[0].score - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn lru_evicts_least_recently_used_when_full() {
        let mut cache = RecentSearchCache::new(2);
        cache.put(key("a"), vec![sample_result(1.0)]);
        cache.put(key("b"), vec![sample_result(2.0)]);
        // touch "a" so "b" becomes the LRU candidate
        let _ = cache.get(&key("a"));
        cache.put(key("c"), vec![sample_result(3.0)]);
        assert!(cache.get(&key("b")).is_none());
        assert!(cache.get(&key("a")).is_some());
        assert!(cache.get(&key("c")).is_some());
    }

    #[test]
    fn invalidate_clears_all_entries() {
        let mut cache = RecentSearchCache::new(4);
        cache.put(key("a"), vec![sample_result(1.0)]);
        cache.put(key("b"), vec![sample_result(2.0)]);
        cache.invalidate();
        assert!(cache.is_empty());
    }

    #[test]
    fn put_replaces_existing_value_for_same_key() {
        let mut cache = RecentSearchCache::new(2);
        cache.put(key("a"), vec![sample_result(1.0)]);
        cache.put(key("a"), vec![sample_result(2.0), sample_result(2.5)]);
        let hit = cache.get(&key("a")).expect("cache hit");
        assert_eq!(hit.len(), 2);
    }

    #[test]
    fn invalidate_advances_epoch() {
        let mut cache = RecentSearchCache::new(2);
        let before = cache.epoch();
        cache.invalidate();
        assert_eq!(cache.epoch(), before + 1);
        cache.invalidate();
        assert_eq!(cache.epoch(), before + 2);
    }

    #[test]
    fn lookup_returns_miss_with_current_epoch() {
        let mut cache = RecentSearchCache::new(2);
        cache.invalidate(); // epoch = 1
        match cache.lookup(&key("missing")) {
            CacheLookup::Miss { epoch } => assert_eq!(epoch, 1),
            CacheLookup::Hit(_) => panic!("empty cache must miss"),
        }
    }

    #[test]
    fn put_if_epoch_rejects_stale_inserts() {
        // Simulates the runtime race: `lookup` snapshots epoch = N, then a
        // concurrent mutator invalidates (epoch -> N+1). The lagging put
        // must be refused so the cache doesn't resurrect pre-mutation
        // results.
        let mut cache = RecentSearchCache::new(2);
        let lookup_epoch = match cache.lookup(&key("a")) {
            CacheLookup::Miss { epoch } => epoch,
            CacheLookup::Hit(_) => panic!("empty cache must miss"),
        };
        cache.invalidate();

        let accepted = cache.put_if_epoch(key("a"), vec![sample_result(1.0)], lookup_epoch);
        assert!(!accepted, "put after invalidation must be rejected");
        assert!(cache.is_empty(), "cache must remain empty");
    }

    #[test]
    fn suspension_keeps_the_cache_empty_until_the_last_one_ends() {
        let cache = new_shared_cache();
        cache
            .lock()
            .unwrap()
            .put(key("a"), vec![sample_result(1.0)]);
        let try_put = || {
            let mut cache = cache.lock().unwrap();
            let CacheLookup::Miss { epoch } = cache.lookup(&key("a")) else {
                panic!("a suspended cache must miss");
            };
            cache.put_if_epoch(key("a"), vec![sample_result(1.0)], epoch)
        };

        let first = CacheSuspension::new(cache.clone());
        let second = CacheSuspension::new(cache.clone());
        assert!(!try_put(), "a search during the mutation must not publish");
        drop(first);
        assert!(!try_put(), "another mutation is still running");
        let during = cache.lock().unwrap().epoch();
        drop(second);
        assert!(
            !cache
                .lock()
                .unwrap()
                .put_if_epoch(key("a"), vec![sample_result(1.0)], during),
            "a search that read before the last commit must not publish after it"
        );
        assert!(try_put(), "caching resumes afterwards");
    }

    #[test]
    fn from_query_normalises_filter_kinds_order_and_dupes() {
        // SQL `IN (Text, Url)` and `IN (Url, Text, Text)` return the same
        // rows, so the cache key must collapse them to one slot — otherwise
        // the LRU thrashes on what the storage layer treats as identical
        // queries.
        let query_a = SearchQuery {
            filters: SearchFilters {
                kinds: vec![ContentKind::Url, ContentKind::Text],
                ..SearchFilters::default()
            },
            ..SearchQuery::new("", String::new(), 10)
        };
        let query_b = SearchQuery {
            filters: SearchFilters {
                kinds: vec![ContentKind::Text, ContentKind::Url, ContentKind::Text],
                ..SearchFilters::default()
            },
            ..SearchQuery::new("", String::new(), 10)
        };

        let key_a = CacheKey::from_query(&query_a);
        let key_b = CacheKey::from_query(&query_b);

        assert_eq!(key_a, key_b);
        assert_eq!(
            key_a.filters.kinds,
            vec![ContentKind::Text, ContentKind::Url]
        );
    }

    #[test]
    fn from_query_keeps_the_pinned_section_listing_distinct() {
        // The sectioned listing returns pins on top of a full history page,
        // so it must never be served from (or into) the flat listing's slot.
        let sectioned = SearchQuery {
            pinned_section: true,
            ..SearchQuery::new("", String::new(), 10)
        };
        assert_ne!(
            CacheKey::from_query(&sectioned),
            CacheKey::from_query(&SearchQuery::new("", String::new(), 10))
        );
    }

    #[test]
    fn from_query_keeps_date_range_filters_distinct() {
        // Two palette searches that differ only in their `created_after`
        // window must land in separate cache slots — otherwise yesterday's
        // results would shadow today's once a user adjusted the date
        // filter, and the cache would silently serve the wrong rows.
        // Same logic for `created_before`, `pinned_only`, `source_app`.
        use time::OffsetDateTime;

        let earlier = OffsetDateTime::from_unix_timestamp(1_700_000_000).expect("ts");
        let later = OffsetDateTime::from_unix_timestamp(1_700_086_400).expect("ts");
        let query_a = SearchQuery {
            filters: SearchFilters {
                created_after: Some(earlier),
                ..SearchFilters::default()
            },
            ..SearchQuery::new("", String::new(), 10)
        };
        let query_b = SearchQuery {
            filters: SearchFilters {
                created_after: Some(later),
                ..SearchFilters::default()
            },
            ..SearchQuery::new("", String::new(), 10)
        };
        let query_c = SearchQuery {
            filters: SearchFilters {
                pinned_only: true,
                ..SearchFilters::default()
            },
            ..SearchQuery::new("", String::new(), 10)
        };
        let query_d = SearchQuery {
            filters: SearchFilters {
                source_app: Some("com.apple.Safari".into()),
                ..SearchFilters::default()
            },
            ..SearchQuery::new("", String::new(), 10)
        };

        let baseline = CacheKey::from_query(&SearchQuery::new("", String::new(), 10));
        assert_ne!(CacheKey::from_query(&query_a), baseline);
        assert_ne!(
            CacheKey::from_query(&query_a),
            CacheKey::from_query(&query_b)
        );
        assert_ne!(CacheKey::from_query(&query_c), baseline);
        assert_ne!(CacheKey::from_query(&query_d), baseline);
    }

    #[test]
    fn put_if_epoch_accepts_fresh_inserts() {
        let mut cache = RecentSearchCache::new(2);
        let lookup_epoch = match cache.lookup(&key("a")) {
            CacheLookup::Miss { epoch } => epoch,
            CacheLookup::Hit(_) => panic!("empty cache must miss"),
        };

        let accepted = cache.put_if_epoch(key("a"), vec![sample_result(1.0)], lookup_epoch);
        assert!(
            accepted,
            "put without intervening invalidation must succeed"
        );
        assert!(cache.get(&key("a")).is_some());
    }
}
