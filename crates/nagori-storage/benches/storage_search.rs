//! Search latency harness for `SqliteStore` reporting p50 / p95 / max per
//! (dataset, corpus size, query) — the "hotkey → query → results" tail the
//! palette actually feels.
//!
//! Why a custom harness instead of criterion: criterion is built for robust
//! mean / median regression detection and does not surface per-operation p95 /
//! max, which is exactly the metric search latency is judged on. This binary
//! populates each dataset once against a **file-backed** store (so the real
//! pool-of-4 + WAL hybrid fan-out is exercised, not the capacity-1 in-memory
//! store), then times each query pattern over a warmup + sampled run and prints
//! percentiles.
//!
//! Run with `cargo bench -p nagori-storage`.
//!
//! Configuration (all optional, via env):
//! * `NAGORI_BENCH_FULL=1`  — every dataset at every size (heavy: 100k populate
//!   per dataset). Default is a representative subset.
//! * `NAGORI_BENCH_ITERS=N` — timed samples per query (default 200).
//! * `NAGORI_BENCH_SIZES=10000,100000` — override corpus sizes.
//! * `NAGORI_BENCH_DATASETS=text,url` — restrict to named datasets.
//! * `NAGORI_BENCH_SKIP_REINDEX=1` — leave out the ngram rebuild timing, which
//!   dominates a large run that only compares search latency.
//! * `NAGORI_BENCH_LIMITS=50,200` — result limits to time each query at
//!   (default 50, the palette's first page; 200 is the cap it can page up to).

use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

use nagori_core::{
    ClipboardContent, ClipboardEntry, EntryFactory, EntryRepository, ImageContent, SearchMode,
    SearchQuery, Sensitivity,
};
use nagori_search::normalize_text;
use nagori_storage::SqliteStore;
use rusqlite::Connection;
use time::OffsetDateTime;
use tokio::runtime::{Builder, Runtime};

/// How the runner classifies a query so it can attach the acceptance target
/// from the plan (empty/recent vs. a normal typed query) and tag OK / OVER.
#[derive(Clone, Copy, PartialEq, Eq)]
enum QueryKind {
    /// Empty query → `Recent` plan. Target: p95 < 50ms @ 10k.
    Empty,
    /// A "normal" typed query that returns a real result set. Target:
    /// p95 < 80ms at every size up to 100k.
    Normal,
    /// Short / single-char / typo / domain probes — no hard acceptance target,
    /// measured for tuning (debounce, oversample, ngram fan-out).
    Probe,
}

struct QueryCase {
    name: &'static str,
    raw: &'static str,
    mode: SearchMode,
    kind: QueryKind,
}

impl QueryCase {
    fn query(&self, limit: usize) -> SearchQuery {
        let mut query = SearchQuery::new(self.raw, normalize_text(self.raw), limit);
        query.mode = self.mode;
        query
    }
}

struct Dataset {
    name: &'static str,
    /// Generates entry `idx`. The text generators leave the content kind to
    /// `EntryFactory::from_text` (URL / code detection), so they shape the
    /// corpus mix.
    make: fn(usize) -> ClipboardEntry,
    queries: &'static [QueryCase],
}

// ---- dataset generators -------------------------------------------------

fn gen_text(idx: usize) -> String {
    // Sparse `needle` token (~0.1%) so a normal query returns a small, realistic
    // result set instead of flooding the candidate pool.
    let salt = match idx % 1000 {
        0 => "needle",
        1 => "alpha",
        _ => "filler",
    };
    format!("entry-{idx:08} {salt} the quick brown fox jumps over the lazy dog {idx:04x}")
}

fn gen_url(idx: usize) -> String {
    let host = match idx % 7 {
        0 => "github.com",
        1 => "docs.rs",
        2 => "stackoverflow.com",
        3 => "developer.mozilla.org",
        4 => "news.ycombinator.com",
        5 => "crates.io",
        _ => "example.com",
    };
    format!("https://{host}/path/{idx}/page?ref={idx:x}")
}

fn gen_cjk(idx: usize) -> String {
    let marker = match idx % 1000 {
        0 => "検索エンジン",
        1 => "正規表現",
        _ => "サンプル",
    };
    // `日` appears in every row (`日本語`) → a dense single-Han posting list;
    // `検` only in the ~0.1% `検索エンジン` rows → a rare one. The `巒` sentinel
    // sits only in the oldest entry (idx 0), far outside the 5000-row substring
    // window, so a recall check for it proves the Han 1-gram reaches history no
    // other branch can (unicode61 FTS collapses the run to a single token).
    let sentinel = if idx == 0 { "巒" } else { "" };
    format!("クリップボード履歴の項目{idx} {marker}{sentinel} 日本語テキストのテスト{idx:04x}")
}

fn gen_code(idx: usize) -> String {
    // `fn ` + newline + braces trips `CodeContent::looks_like_code`, so these
    // land as `ContentKind::Code`.
    let token = match idx % 1000 {
        0 => "kubectl",
        1 => "SELECT",
        _ => "println",
    };
    format!(
        "fn handler_{idx}() {{\n    let cmd = \"{token} get pods --ns {idx}\";\n    println!(\"{{cmd}}\");\n}}\n"
    )
}

fn gen_long(idx: usize) -> String {
    // ~1KB body, still under MAX_NGRAM_INPUT_CHARS (4096).
    let salt = if idx.is_multiple_of(1000) {
        "needle"
    } else {
        "filler"
    };
    let body = "lorem ipsum dolor sit amet consectetur ".repeat(28);
    format!("doc-{idx:08} {salt} {body}")
}

/// Rows per cycle of the [`gen_mixed`] corpus.
const MIXED_CYCLE: usize = 100;

/// A history like the one a Japanese-speaking developer builds up: short
/// messages, code, URLs, long logs, screenshots, a few pins and a few masked
/// rows, copied over the past year. The mix is a pure function of `idx`, so
/// every run measures the same corpus.
fn gen_mixed(idx: usize) -> ClipboardEntry {
    let mut entry = match idx % MIXED_CYCLE {
        0..=44 => EntryFactory::from_text(gen_cjk(idx)),
        45..=59 => EntryFactory::from_text(gen_code(idx)),
        60..=74 => EntryFactory::from_text(gen_url(idx)),
        75..=84 => EntryFactory::from_text(format!(
            "障害報告 {idx}\n{}",
            "サーバーの応答が遅延し、再試行の後に復旧した。".repeat(120)
        )),
        85..=94 => gen_image(idx),
        _ => EntryFactory::from_text(gen_text(idx)),
    };
    // Five minutes apart, newest last, so a 100k corpus still spans less than
    // a year and only the newest rows earn the ranker's recency bonus.
    let age = time::Duration::days(365) - time::Duration::minutes(5) * i32::try_from(idx).unwrap();
    let created_at = OffsetDateTime::now_utc() - age;
    entry.metadata.created_at = created_at;
    entry.metadata.updated_at = created_at;
    entry.lifecycle.pinned = idx.is_multiple_of(997);
    if idx % MIXED_CYCLE == 7 {
        entry.sensitivity = Sensitivity::Secret;
        "[REDACTED]".clone_into(&mut entry.search.preview);
        "[redacted]".clone_into(&mut entry.search.normalized_text);
    }
    entry
}

/// A screenshot-shaped row: distinct bytes so no two dedupe, and small enough
/// that a 100k corpus stays practical. Search never reads the payload.
fn gen_image(idx: usize) -> ClipboardEntry {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.extend_from_slice(&idx.to_le_bytes());
    bytes.resize(2048, 0);
    EntryFactory::from_content(
        ClipboardContent::Image(ImageContent {
            width: Some(1920),
            height: Some(1080),
            byte_count: bytes.len(),
            mime_type: Some("image/png".to_owned()),
            pending_bytes: Some(bytes.into()),
        }),
        None,
        None,
    )
}

fn gen_ascii_prefix_dense(idx: usize) -> String {
    // Every row shares one- and two-character prefixes, while most also share
    // a three-character prefix. This exposes FTS prefix expansion over dense
    // posting lists instead of letting the short-query probes pass on a corpus
    // where each prefix happens to identify only one token.
    const TERMS: &[&str] = &[
        "app",
        "apple",
        "appliance",
        "applicant",
        "application",
        "applied",
        "apply",
        "appoint",
        "appointment",
        "appraisal",
        "appreciate",
        "apprentice",
        "approach",
        "approval",
        "approximate",
        "apartment",
        "apology",
        "apricot",
        "april",
        "aptitude",
    ];
    let term = TERMS[idx % TERMS.len()];
    format!("entry-{idx:08} {term} shared-prefix corpus row {idx:04x}")
}

// ---- query patterns -----------------------------------------------------

const Q_TEXT: &[QueryCase] = &[
    QueryCase {
        name: "empty/recent",
        raw: "",
        mode: SearchMode::Recent,
        kind: QueryKind::Empty,
    },
    QueryCase {
        name: "one-char",
        raw: "n",
        mode: SearchMode::Auto,
        kind: QueryKind::Probe,
    },
    QueryCase {
        name: "short",
        raw: "ne",
        mode: SearchMode::Auto,
        kind: QueryKind::Probe,
    },
    QueryCase {
        name: "normal(auto)",
        raw: "needle",
        mode: SearchMode::Auto,
        kind: QueryKind::Normal,
    },
    QueryCase {
        name: "fulltext",
        raw: "needle",
        mode: SearchMode::FullText,
        kind: QueryKind::Probe,
    },
    QueryCase {
        name: "typo(fuzzy)",
        raw: "needel",
        mode: SearchMode::Fuzzy,
        kind: QueryKind::Probe,
    },
];

const Q_URL: &[QueryCase] = &[
    QueryCase {
        name: "empty/recent",
        raw: "",
        mode: SearchMode::Recent,
        kind: QueryKind::Empty,
    },
    QueryCase {
        name: "domain",
        raw: "github",
        mode: SearchMode::Auto,
        kind: QueryKind::Normal,
    },
    QueryCase {
        name: "short",
        raw: "do",
        mode: SearchMode::Auto,
        kind: QueryKind::Probe,
    },
    QueryCase {
        name: "full-url",
        raw: "github.com/path",
        mode: SearchMode::Auto,
        kind: QueryKind::Probe,
    },
];

const Q_CJK: &[QueryCase] = &[
    QueryCase {
        name: "empty/recent",
        raw: "",
        mode: SearchMode::Recent,
        kind: QueryKind::Empty,
    },
    QueryCase {
        // Rare single-Han 1-gram: small posting list.
        name: "jp-1char-rare",
        raw: "検",
        mode: SearchMode::Auto,
        kind: QueryKind::Probe,
    },
    QueryCase {
        // Dense single-Han 1-gram: `日` is in every row, the worst-case posting
        // list for the Han 1-gram fan-out.
        name: "jp-1char-dense",
        raw: "日",
        mode: SearchMode::Auto,
        kind: QueryKind::Probe,
    },
    QueryCase {
        name: "jp-partial",
        raw: "検索",
        mode: SearchMode::Auto,
        kind: QueryKind::Normal,
    },
    QueryCase {
        name: "jp-phrase",
        raw: "検索エンジン",
        mode: SearchMode::Auto,
        kind: QueryKind::Probe,
    },
    QueryCase {
        // Kana fold: a Hiragana query against the Katakana `クリップ` in every
        // row — exercises the folded-gram fan-out over a dense posting list.
        name: "jp-kana-fold",
        raw: "くりっぷ",
        mode: SearchMode::Auto,
        kind: QueryKind::Probe,
    },
];

const Q_CODE: &[QueryCase] = &[
    QueryCase {
        name: "empty/recent",
        raw: "",
        mode: SearchMode::Recent,
        kind: QueryKind::Empty,
    },
    QueryCase {
        name: "code-token",
        raw: "kubectl",
        mode: SearchMode::Auto,
        kind: QueryKind::Normal,
    },
    QueryCase {
        name: "short",
        raw: "ku",
        mode: SearchMode::Auto,
        kind: QueryKind::Probe,
    },
];

const Q_LONG: &[QueryCase] = &[
    QueryCase {
        name: "empty/recent",
        raw: "",
        mode: SearchMode::Recent,
        kind: QueryKind::Empty,
    },
    QueryCase {
        name: "normal(auto)",
        raw: "needle",
        mode: SearchMode::Auto,
        kind: QueryKind::Normal,
    },
    QueryCase {
        name: "short",
        raw: "lo",
        mode: SearchMode::Auto,
        kind: QueryKind::Probe,
    },
];

const Q_ASCII_PREFIX_DENSE: &[QueryCase] = &[
    QueryCase {
        name: "one-char-dense",
        raw: "a",
        mode: SearchMode::Auto,
        kind: QueryKind::Probe,
    },
    QueryCase {
        name: "short-dense",
        raw: "ap",
        mode: SearchMode::Auto,
        kind: QueryKind::Probe,
    },
    QueryCase {
        name: "prefix-dense",
        raw: "app",
        mode: SearchMode::Auto,
        kind: QueryKind::Probe,
    },
    QueryCase {
        name: "token",
        raw: "application",
        mode: SearchMode::Auto,
        kind: QueryKind::Normal,
    },
];

const Q_MIXED: &[QueryCase] = &[
    QueryCase {
        name: "empty/recent",
        raw: "",
        mode: SearchMode::Auto,
        kind: QueryKind::Empty,
    },
    QueryCase {
        // Every Japanese message row: the widest candidate set.
        name: "jp-many",
        raw: "日本語テキスト",
        mode: SearchMode::Auto,
        kind: QueryKind::Normal,
    },
    QueryCase {
        name: "jp-sparse",
        raw: "検索エンジン",
        mode: SearchMode::Auto,
        kind: QueryKind::Normal,
    },
    QueryCase {
        name: "jp-long-body",
        raw: "復旧した",
        mode: SearchMode::Auto,
        kind: QueryKind::Normal,
    },
    QueryCase {
        name: "jp-one-char",
        raw: "日",
        mode: SearchMode::Auto,
        kind: QueryKind::Probe,
    },
    QueryCase {
        // Only the oldest row holds it.
        name: "jp-oldest",
        raw: "巒",
        mode: SearchMode::Auto,
        kind: QueryKind::Probe,
    },
    QueryCase {
        name: "no-match",
        raw: "該当しない語句",
        mode: SearchMode::Auto,
        kind: QueryKind::Normal,
    },
    QueryCase {
        name: "full-history",
        raw: "日本語テキスト",
        mode: SearchMode::Exact,
        kind: QueryKind::Probe,
    },
];

const DATASETS: &[Dataset] = &[
    Dataset {
        name: "text",
        make: |idx| EntryFactory::from_text(gen_text(idx)),
        queries: Q_TEXT,
    },
    Dataset {
        name: "url",
        make: |idx| EntryFactory::from_text(gen_url(idx)),
        queries: Q_URL,
    },
    Dataset {
        name: "cjk",
        make: |idx| EntryFactory::from_text(gen_cjk(idx)),
        queries: Q_CJK,
    },
    Dataset {
        name: "code",
        make: |idx| EntryFactory::from_text(gen_code(idx)),
        queries: Q_CODE,
    },
    Dataset {
        name: "long",
        make: |idx| EntryFactory::from_text(gen_long(idx)),
        queries: Q_LONG,
    },
    Dataset {
        name: "ascii-prefix-dense",
        make: |idx| EntryFactory::from_text(gen_ascii_prefix_dense(idx)),
        queries: Q_ASCII_PREFIX_DENSE,
    },
    Dataset {
        name: "mixed",
        make: gen_mixed,
        queries: Q_MIXED,
    },
];

// ---- runner -------------------------------------------------------------

fn populate(store: &SqliteStore, dataset: &Dataset, n: usize, rt: &Runtime) {
    rt.block_on(async {
        for idx in 0..n {
            let entry = (dataset.make)(idx);
            store.insert(entry).await.expect("insert");
            if (idx + 1).is_multiple_of(20_000) {
                eprintln!("    populated {}/{n}", idx + 1);
            }
        }
    });
}

fn run_once(store: &SqliteStore, case: &QueryCase, limit: usize, rt: &Runtime) {
    rt.block_on(async {
        let _ = store.search(case.query(limit)).await.expect("search");
    });
}

fn percentile(sorted: &[Duration], p: f64) -> Duration {
    if sorted.is_empty() {
        return Duration::ZERO;
    }
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    let rank = (p / 100.0 * (sorted.len() - 1) as f64).round() as usize;
    sorted[rank.min(sorted.len() - 1)]
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

#[allow(clippy::cast_precision_loss)]
fn mib(bytes: u64) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

/// Acceptance target for `(kind, size)`, or `None` when there is no hard goal.
const fn target_p95_ms(kind: QueryKind, size: usize) -> Option<f64> {
    match (kind, size) {
        (QueryKind::Empty, s) if s <= 10_000 => Some(50.0),
        (QueryKind::Normal, _) => Some(80.0),
        _ => None,
    }
}

fn measure(
    store: &SqliteStore,
    case: &QueryCase,
    size: usize,
    iters: usize,
    limit: usize,
    rt: &Runtime,
) {
    // Warm caches / prepared statements before timing.
    for _ in 0..10 {
        run_once(store, case, limit, rt);
    }
    let mut samples = Vec::with_capacity(iters);
    for _ in 0..iters {
        let start = Instant::now();
        run_once(store, case, limit, rt);
        samples.push(start.elapsed());
    }
    samples.sort_unstable();

    let p50 = percentile(&samples, 50.0);
    let p95 = percentile(&samples, 95.0);
    let max = *samples.last().unwrap();
    // Acceptance targets are stated for the palette's first page only.
    let target = if limit == DEFAULT_LIMIT {
        target_p95_ms(case.kind, size)
    } else {
        None
    };
    let marker = match target {
        Some(target) if ms(p95) <= target => format!("[OK <{target:.0}ms]"),
        Some(target) => format!("[OVER >{target:.0}ms]"),
        None => String::new(),
    };
    println!(
        "  {:<14} {:>4} limit={limit:>3}  p50={:>8.3}ms  p95={:>8.3}ms  max={:>8.3}ms  {}",
        case.name,
        iters,
        ms(p50),
        ms(p95),
        ms(max),
        marker,
    );
    // Flush per query so progress streams live to a redirected log (stdout is
    // block-buffered to a file/pipe, so without this nothing appears until the
    // buffer fills or the process exits).
    let _ = std::io::stdout().flush();
}

/// Time what asking for a second page costs: ordering everything the query
/// matches, then reading one page of it by id.
fn measure_rest(store: &SqliteStore, case: &QueryCase, iters: usize, rt: &Runtime) {
    let query = case.query(DEFAULT_LIMIT);
    let mut rank = Vec::with_capacity(iters);
    let mut page = Vec::with_capacity(iters);
    let mut ranked = 0;
    let mut truncated = false;
    for _ in 0..iters {
        let start = Instant::now();
        let ranking = rt.block_on(store.rank(&query)).expect("rank");
        rank.push(start.elapsed());
        ranked = ranking.entries.len();
        truncated = ranking.truncated;
        let stretch = ranking.entries.get(DEFAULT_LIMIT..).unwrap_or_default();
        let stretch = &stretch[..stretch.len().min(DEFAULT_LIMIT)];
        let start = Instant::now();
        let rows = rt.block_on(store.ranked_rows(&query, &query.filters, stretch));
        std::hint::black_box(rows.expect("rows"));
        page.push(start.elapsed());
    }
    rank.sort_unstable();
    page.sort_unstable();
    println!(
        "  {:<14} {iters:>4} rest       rank p50={:>8.3}ms  p95={:>8.3}ms  page p95={:>8.3}ms  \
         ranked={ranked}{}",
        case.name,
        ms(percentile(&rank, 50.0)),
        ms(percentile(&rank, 95.0)),
        ms(percentile(&page, 95.0)),
        if truncated { " (cut)" } else { "" },
    );
    let _ = std::io::stdout().flush();
}

/// Optional `NAGORI_BENCH_DATASETS=text,url` allowlist restricting which
/// datasets run. `None` means every dataset in the plan.
fn dataset_filter() -> Option<Vec<String>> {
    let raw = std::env::var("NAGORI_BENCH_DATASETS").ok()?;
    let names: Vec<String> = raw
        .split(',')
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect();
    (!names.is_empty()).then_some(names)
}

/// The palette's first-page size, and the only limit the acceptance targets
/// are stated for.
const DEFAULT_LIMIT: usize = 50;

/// Optional `NAGORI_BENCH_LIMITS=50,200` list of result limits; defaults to the
/// palette's first page.
fn parse_limits() -> Vec<usize> {
    let limits: Vec<usize> = std::env::var("NAGORI_BENCH_LIMITS")
        .ok()
        .map(|raw| {
            raw.split(',')
                .filter_map(|s| s.trim().parse().ok())
                .filter(|&n| n > 0)
                .collect()
        })
        .unwrap_or_default();
    if limits.is_empty() {
        vec![DEFAULT_LIMIT]
    } else {
        limits
    }
}

fn parse_sizes() -> Vec<usize> {
    if let Ok(raw) = std::env::var("NAGORI_BENCH_SIZES") {
        let sizes: Vec<usize> = raw
            .split(',')
            .filter_map(|s| s.trim().parse().ok())
            .collect();
        if !sizes.is_empty() {
            return sizes;
        }
    }
    vec![10_000]
}

/// `(dataset, size)` combinations to measure. The representative default
/// validates every acceptance target with the smallest populate cost; the full
/// matrix runs every dataset at every requested size.
fn plan(sizes: &[usize], full: bool) -> Vec<(&'static Dataset, usize)> {
    let mut combos = Vec::new();
    if full {
        for ds in DATASETS {
            for &size in sizes {
                combos.push((ds, size));
            }
        }
        return combos;
    }
    // Representative subset: every dataset at the smallest requested size for
    // breadth, plus `text` at the largest size for the 100k acceptance target.
    let small = *sizes.iter().min().unwrap();
    let large = *sizes.iter().max().unwrap();
    for ds in DATASETS {
        combos.push((ds, small));
    }
    if large != small {
        let text = DATASETS.iter().find(|d| d.name == "text").unwrap();
        combos.push((text, large));
    }
    combos
}

/// Total on-disk footprint of the DB and its WAL/SHM sidecars.
fn db_size_bytes(path: &Path) -> u64 {
    let mut total = std::fs::metadata(path).map_or(0, |m| m.len());
    for suffix in ["-wal", "-shm"] {
        let side = format!("{}{suffix}", path.display());
        total += std::fs::metadata(&side).map_or(0, |m| m.len());
    }
    total
}

/// `ngrams` row count from a read-only connection so the harness can surface
/// index bloat (Han 1-grams + kana fold) alongside latency.
fn ngram_row_count(path: &Path) -> i64 {
    let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("open ro");
    conn.query_row("SELECT COUNT(*) FROM ngrams", [], |row| row.get(0))
        .unwrap_or(-1)
}

/// Time the background ngram rebuild that runs once after an upgrade: mark
/// every document stale (as the migration's `DEFAULT 0` does for pre-upgrade
/// rows), then drain it through the same batched API the daemon worker uses.
/// This is now off the startup path, but the absolute cost is still worth
/// surfacing.
fn measure_rebuild(path: &Path, rt: &Runtime) -> (Duration, i64) {
    {
        let conn = Connection::open(path).expect("open rw");
        conn.execute("DELETE FROM ngrams", [])
            .expect("clear ngrams");
        conn.execute("UPDATE search_documents SET ngram_index_version = 0", [])
            .expect("mark stale");
    }
    let store = SqliteStore::open(path).expect("reopen");
    let start = Instant::now();
    rt.block_on(async { while store.rebuild_stale_ngrams().await.expect("rebuild batch") > 0 {} });
    let elapsed = start.elapsed();
    (elapsed, ngram_row_count(path))
}

/// Assert the CJK recall features actually return rows (not just that they're
/// fast). Validates kana folding end-to-end and that the Han 1-gram reaches the
/// oldest entry, beyond the substring window.
fn verify_cjk_recall(store: &SqliteStore, size: usize, rt: &Runtime) {
    rt.block_on(async {
        let kana = SearchQuery::new("くりっぷ", normalize_text("くりっぷ"), 50);
        assert!(
            !store.search(kana).await.expect("search").is_empty(),
            "kana-fold query returned no results at size={size}",
        );

        let sentinel = SearchQuery::new("巒", normalize_text("巒"), 50);
        assert!(
            !store.search(sentinel).await.expect("search").is_empty(),
            "single-Han sentinel (oldest entry, outside the {} substring window) \
             not recalled at size={size} — Han 1-gram regression?",
            5_000,
        );
    });
}

fn main() {
    let rt = Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    let full = std::env::var("NAGORI_BENCH_FULL").is_ok_and(|v| v == "1" || v == "true");
    let skip_reindex =
        std::env::var("NAGORI_BENCH_SKIP_REINDEX").is_ok_and(|v| v == "1" || v == "true");
    let iters: usize = std::env::var("NAGORI_BENCH_ITERS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(200);
    let sizes = parse_sizes();
    let limits = parse_limits();
    let only = dataset_filter();
    let combos: Vec<_> = plan(&sizes, full)
        .into_iter()
        .filter(|(ds, _)| {
            only.as_ref()
                .is_none_or(|names| names.iter().any(|n| n == ds.name))
        })
        .collect();

    println!(
        "search latency harness — iters={iters} full={full} sizes={sizes:?} limits={limits:?} datasets={} (set NAGORI_BENCH_FULL=1 for the full matrix)",
        only.as_ref()
            .map_or_else(|| "all".to_owned(), |n| n.join(",")),
    );

    for (dataset, size) in combos {
        eprintln!("populating dataset={} size={size} ...", dataset.name);
        let dir = tempfile::tempdir().expect("tempdir");
        let db_path = dir.path().join("bench.db");
        let store = SqliteStore::open(&db_path).expect("open store");
        populate(&store, dataset, size, &rt);

        if dataset.name == "cjk" {
            verify_cjk_recall(&store, size, &rt);
        }

        println!("\ndataset={} size={size}", dataset.name);
        for case in dataset.queries {
            for &limit in &limits {
                measure(&store, case, size, iters, limit, &rt);
            }
            measure_rest(&store, case, iters.min(20), &rt);
        }

        let ngram_rows = ngram_row_count(&db_path);
        let bytes = db_size_bytes(&db_path);
        println!(
            "  {:<14}        ngram_rows={ngram_rows:>10}  db={:>8.1}MiB",
            "index",
            mib(bytes),
        );

        if skip_reindex {
            continue;
        }
        // Free the populate pool before reopening so the rebuild reopen owns the
        // file. Measured last because it mutates the index.
        drop(store);
        let (rebuild, rebuilt_rows) = measure_rebuild(&db_path, &rt);
        println!(
            "  {:<14}        rebuild={:>8.1}ms  ngram_rows={rebuilt_rows:>10}",
            "reindex",
            ms(rebuild),
        );
    }
}
