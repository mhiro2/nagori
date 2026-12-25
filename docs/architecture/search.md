# Search

Query planning, indexes, ranking, paging and the search cache.

**Pipeline.** `SearchService` (in `nagori-core::services::search`)
orchestrates a `SearchCandidateProvider` (storage primitive) and a
`Ranker`. `SqliteStore` provides both an inherent `search()` shortcut
and the `SearchCandidateProvider` impl; `nagori-search::DefaultRanker`
supplies the scoring used by the daemon and tests.

**Plans.** `SearchPlan::resolve(mode, normalized)` chooses between
`Recent` (empty query), exact substring, FTS, ngram, and hybrid plans.
Hybrid plans fan substring / FTS / ngram candidate fetches out
concurrently via `tokio::try_join!`, and the storage layer hands each
branch its own pooled SQLite connection so they run truly in parallel
under WAL — readers do not block each other and an in-flight capture
write does not stall search.

**Pinned section.** The palette's unfiltered recent listing sets
`SearchQuery::pinned_section`. `SearchService` then fetches the pinned rows
(up to `MAX_RESULT_LIMIT`) and `limit` unpinned rows (`exclude_pinned`) as two
recent listings — read in one transaction (`recent_entries_sectioned`), so an
entry pinned or unpinned meanwhile lands in exactly one half — and returns them
in that order, so `limit` pages only the
history and a long pin list never pushes the newest copies off the page. The
palette keeps the pins in a section above the history whose header opens and
folds it. That header choice lasts for the app session (reopening, pasting,
clearing the search keep it; before any choice the section is open), while
openings the palette makes on its own — arrow-up into the pins, a pin in the
multi-selection, a list with nothing but pins — never change it. An open
section lists its first three pins (fewer when the palette shows few rows, and
none — the section opens folded — when it shows four or fewer) and offers the
rest from a *Show all* button beside the header; arrow-up from the newest
history row lists them all and lands on the last pin, and the header opens at
the first pin. Scrolling back to the top on a reopen keeps the selected row in
view. Every listing and reopening
selects the newest history row, so Enter keeps pasting the latest copy with
the pins on screen. The section cannot fold while the multi-selection holds
one of its pins, and its header says why.
An open section that reached the cap says so and points to
search for the rest. Typed queries and filtered listings rank pins with every
other row instead.

**Further pages.** A score depends on the clock, on use counts and on how many
candidates were fetched, so re-running a search for a later page could repeat
or skip entries. `SearchService::rank` instead orders everything a query
matches once (`Ranking`: ids plus the score and reasons, no rows), and
`SearchService::rows` reads any stretch of that order by id, so a row always
shows the entry as it is now. The first page stays the plain search above and
costs the same; the order is worked out only when a second page is asked for.
Each branch then contributes up to `MAX_RANKED_CANDIDATES` within a 64 MiB
budget that is freed as soon as the order is known, and a recent listing reads
ids only. A branch that filled its share marks the ranking `truncated`, so the
end of the list is never presented as the end of the matches. A use-count
order needs no special case, because no cursor is derived from the sort key.

`NagoriRuntime` keeps one search session (`search_session.rs`): the order of
the newest search that was continued, minus the rows already listed. An entry
that the wider candidate fetch ranks among the listed rows therefore opens the
next page rather than being lost. `search_rest` starts the session,
`search_next` reads on from a cursor (the same cursor answers the same stretch,
so a failed page can be retried, and entries deleted meanwhile are made up
for), and `search_rows` re-reads rows already on screen. Nothing holds a
database transaction between pages. A newer continuation replaces the session,
a new palette search or hiding the palette drops it, and a cursor into a session
that is gone fails with `NotFound`.

**Actions follow the pressed row.** A paste, copy, pin or delete settles any
pending search before it reads the selection. When the list on screen already
answered the typed query, the row highlighted at the key press is the target:
if a refresh landing meanwhile (a pin toggle, a capture, a delete elsewhere)
removed it, the cursor falls to a neighbour, so the action is dropped with a
status note instead of acting on an entry the user never picked. A pointer
click pastes the row it landed on by id, without waiting for a newer query's
results (a key activating a focused row keeps Enter's rule), and pastes
nothing if that row is no longer listed when the click is handled.

**Bounded candidate projection.** Search candidates never carry the stored
`normalized_text`. SQLite computes a typed `TextMatch` (`Exact`, `Prefix`,
`Substring`, or `None`) plus the document character count used by the long-text
penalty, and projects only a capped preview and capped display metadata. This
keeps a maximum-size clipboard body out of the thousands of branch hits that
can coexist before deduplication. Every text search has one 4 MiB budget for
the provider branch vectors; `SearchService` divides it evenly across the
active substring / FTS / ngram branches, and each provider stops collecting in
SQL order before its vector slots plus owned strings would exceed that share.
The merge step moves (never clones) candidates into one deduplicated vector,
so its extra cost is bounded by the slot and index-map overhead of at most the
same rows. Duplicate branch hits merge their strongest `TextMatch` while FTS
and ngram signals remain attached by entry id.

**Names.** Every text plan also runs a label branch
(`SearchCandidateProvider::label_candidates`) next to the substring / FTS /
ngram branches: it scans `entry_labels.search_text` for the normalized query
over the whole live history (names are few, so no recent window applies) and
tags each hit with a `label_match` (`Exact` for a whole name or alias, `Prefix`,
or `Substring`). The merge keeps the strongest `label_match` per entry, and the
ranker adds a name bonus large enough that a name hit outranks a body hit of the
same strength, with `RankReason::NameMatch`. Every candidate projection carries
the entry's name (a primary-key lookup), so named rows show it in recent
listings too.

**Image text.** With *Search text in images* on (`AiSettings::
image_text_index_enabled`, off by default), the daemon's background indexer
(`NagoriRuntime::run_text_recognition_indexer`, supervised together with the
semantic indexer and woken by captures) reads every Public / Unknown image
entry that has no recognition for its current bytes, newest first, through
the wired `TextRecognizer`, and `SqliteStore::record_text_recognition`
stores the result and rewrites the image's search document with the
normalized text — so every text plan (substring, FTS, CJK ngram) finds the
image without a separate branch. The recognized text runs through the
capture classifier first (`shape_recognized_text`): text that reads as
private or secret is redacted as a whole (so a secret spanning lines, such
as a PEM block, is caught) and split back over the recognized lines, and
because the picture itself still shows that content the entry's
sensitivity is raised to match (`Blocked` maps to `Secret`) and its cached
thumbnail is dropped — whether or not the text is stored — and the desktop
is told to refresh, so the preview stops showing the image. Each row
carries the content-policy fingerprint it was shaped under
(`AppSettings::semantic_policy_hash`): a policy edit un-indexes the stale
rows and the images are read again. Masked images are never read (the
payload read itself re-checks readability), an outcome recorded after the
entry's bytes or sensitivity changed is discarded, a failed duplicate read
never replaces a stored recognition, and turning the setting off erases
every row, restores the image documents, and truncates the WAL like other
purges. Storing and erasing are ordered by a runtime `RwLock` gate under
which a store re-checks the setting, so a read that finishes after the
setting was turned off is never written back. The explicit *Extract text*
action (`NagoriRuntime::recognize_entry_text`) works with the setting off
too: it answers from the stored recognition when there is one for the
current policy, reads the image otherwise, and stores the text only while
the setting is on.

**Match excerpts.** A stored preview is the head of the body, so rows that
share an opening (meeting notes, log dumps) all read the same even when each
matched further down. After ranking and truncation, `SearchService` asks the
provider's `match_windows` for the final page only — Public / Unknown rows of
the text-shaped kinds (`Text`, `Code`, `RichText`, `Unknown`) plus images,
whose text is their recognized text (an image has no head preview, so every
match in it yields an excerpt), for text plans
(never `Recent` or `Semantic`). For each row `SQLite` reads the plain body
once, looks for the whole normalized query and then up to three of its words
(longest first) with `instr(lower(body), term)`, and returns only a bounded
window around the first hit; a match within the first
`MATCH_EXCERPT_HEAD_CHARS` characters is already visible and is skipped.
`MatchWindow::excerpt` (core) compacts the window into a one-line excerpt
that leads with a little context (`…接続プールの上限を20に変更…`), narrowing
code to the line holding the match, and the excerpt replaces the row's
`preview`. Masked rows keep their redacted preview because the excerpt would
come from the stored body (the window query re-checks the row's current
sensitivity, since a re-capture can raise it after the candidate was read);
URL rows keep the URL the row parses; images and
file lists keep their own projections. `lower()` folds ASCII only, so
character offsets stay exact, and a match that exists only after NFKC
folding (full-width Latin) or kana folding simply keeps the head preview.
The lookup is cosmetic: a failure leaves the head previews in place.

**Bounded admission + cancellation.** Each candidate fetch runs through
`SqliteStore::run_search_blocking`, which adds two guards over the plain
blocking path. *Bounded admission*: a search-admission semaphore
(`POOL_CAPACITY - 1` permits) is held inside the blocking closure until the
pooled connection is returned, so concurrent — possibly superseded —
fan-outs can't claim every pooled connection and starve capture /
maintenance writes (the reservation holds even for an abandoned query whose
future was dropped). *Real cancellation*: `SearchService::search` owns a
`CancellationToken` whose drop guard fires when the search future is dropped
(a superseded keystroke, or a sibling branch failing the `try_join`); a
`sqlite3_progress_handler` installed on the connection polls that token
throughout statement execution and aborts the LIKE / FTS / ngram query so it
stops and releases its connection promptly instead of running to completion.
The handler is checked for the statement's whole life (closing the race an
after-the-fact `sqlite3_interrupt` would lose) and an RAII guard removes it
before the connection returns to the pool — even on a panic — so a later
borrower of the recycled connection is never aborted by a stale token.
The palette runs one search at a time and queues only the newest request
behind it; each `search_clipboard` call carries a request id, and queuing a
newer request sends `cancel_search` for the running id, so the desktop
command drops its search future (firing the token above) instead of making
the newer keystroke wait. A cancel that reaches the backend before the
search it names has registered is held for that registration, and a late
cancel for a finished search never matches the next request id.

**Hybrid ngram is CJK-scoped.** In the implicit `Hybrid` (Auto) plan the
ngram branch only fires for queries that carry a CJK character, and the
orchestrator passes `NgramQueryMode::CjkOnly` so the provider keeps just
the grams that contain a CJK char. ASCII recall is served by the bounded
substring scan plus safe FTS token-prefix queries for fragments of at least
three characters (the FTS branch runs the whole-token expression first and
lets the prefix expression fill only the remaining candidate budget, so dense
prefix expansions cannot evict exact tokens and every phase stays
`LIMIT`-bounded); shorter fragments stay whole-token queries so a common
one- or two-character prefix cannot expand across most of the FTS vocabulary
before `bm25` applies its result limit. Common ASCII bigrams have the same
posting-list problem in the ngram index, where their `gram IN (...)` union
explodes on large histories. Filtering to CJK grams preserves CJK and mixed-
script recall while shedding that cost; a pure-ASCII Auto query skips ngram
entirely. Auto therefore retains full-history ASCII token-prefix recall from
three characters onward, and the trigram path of the substring branch (see
*Substring scan window* below) adds full-history recall for any substring of
three or more characters that is not dense. One- and two-character ASCII
fragments and typos are limited to the bounded substring window unless they
are complete FTS tokens; explicit
`SearchMode::Fuzzy` remains the full-corpus option and runs the full gram set
(`NgramQueryMode::Full`; the provider still skips ngram for non-CJK queries
longer than eight characters, which substring already covers). Explicit
`FullText` queries keep whole-token FTS semantics.

**Frequent grams stay page-bounded.** A common Han character or a kana run
present in most rows owns a posting list as large as the history, so the
ngram branch never projects candidate columns (the `instr` text match over
the whole normalized body, the preview window) before `LIMIT`: it ranks ids
by gram overlap and recency first and projects only the returned page. When
every query gram has at least `DENSE_GRAM_POSTINGS` postings, it first
walks the recency index over the newest `DENSE_SCAN_WINDOW` live entries,
probing each gram by `(gram, entry_id)`, and stops as soon as the page holds
enough rows carrying every gram — those are exactly the rows the overlap
ranking puts first. A window with too few such rows falls back to the
ranked aggregate, so the walk costs at most one bounded index scan.

**Semantic plan.** `SearchMode::Semantic` resolves to its own plan but
needs a query embedding, so `NagoriRuntime::search` routes it ahead of the
text pipeline: it embeds the query through the wired `Embedder` and ranks
the stored vectors via `SqliteStore::semantic_search` (`sqlite-vec` cosine
distance). The embedder is macOS-only and the index is opt-in, so when it
is disabled or unavailable the runtime returns `Unsupported`; a direct
store/test caller with no embedder gets an empty result set rather than an
error. See [Quick actions and AI actions](./ai.md) for the index
build pipeline.

**Substring scan window.** The substring branch first tries the trigram
index. `search_trigram` is an FTS5 `trigram` table over each search
document's normalized text, built with `detail = 'none'` and
`columnsize = 0`, so it stays at about half the size of the text it covers.
A query of three or more characters is probed with an FTS5 `MATCH` that
`AND`s its quoted trigrams (up to 32), counting at most
`TRIGRAM_SPARSE_HITS` (2048) + 1 documents that hold all of them. Without
positions that is a superset of the substring matches, so the count caps the
documents the next step re-checks, not just the final matches. The `LIMIT`
cannot stop FTS5 from merging the terms' postings, though: trigrams that are
each common but rarely share a document make the probe walk those postings
to the end, inside FTS5 where the progress handler does not fire. That costs
time linear in the postings (about 2.3 ms at 100k documents), no more than
the window scan below costs on every such query. When the
count stays within the cap, the hits are joined, re-checked against the
escaped `LIKE` pattern the scan uses, and ordered by pin and recency over the
whole history. The probe and the candidate query share one read transaction,
so a capture landing between them cannot push the hits past the probe's
`LIMIT` and cut the newest match. That covers
every plan that runs the substring branch, so Auto finds a rare fragment
anywhere in the history and `Exact` gets the same rows without scanning.

A query the index can't narrow (one or two characters), or one with more
hits than the cap, takes the recency-ordered scan. Hybrid plans bound that
scan to the most recent `SUBSTRING_SCAN_WINDOW` (5000) live entries via a
CTE, so tail latency for typical typing-driven searches stays roughly
constant as the history grows. The window is the outer loop and the
result is ordered by the window's own columns, so `SQLite` reads it in
recency order without a sort and stops at `LIMIT`: a dense query touches
only as many window rows as it returns instead of projecting and sorting
every match. `SearchMode::Exact` and `SearchMode::Fuzzy` scan the full
corpus instead — they exist for explicit lookups where completeness beats
latency. `exact_search_recalls_old_entries_that_auto_misses` pins what the
window still costs for entries older than it: Auto recalls whole
identifiers, `::` paths, URL fragments, `snake_case` tails (`order_tot`),
camelCase middles (`UserProfile`) and multi-character CJK, but misses a
two-character ASCII infix (`rt`) and a single kana, both of which `Exact`
recalls. Dense queries also stay window-bounded in Auto. The palette
therefore offers a full-history `Exact` search, both when Auto comes back
empty and below a non-empty Auto result list (see the full-history bullet
in [Tauri boundary and frontend](./desktop.md#tauri-boundary-and-frontend)).

**Recent-search cache.** A bounded LRU
(`nagori-daemon::search_cache::RecentSearchCache`, default capacity 32)
sits in front of `SearchService` inside `NagoriRuntime::search`. Only
queries up to `CACHEABLE_QUERY_LEN` (8) characters — the empty `Recent`
plan and the first few keystrokes — are cached, so the working set stays
tiny while the hottest paths skip the SQLite round-trip. The cache key
normalises `SearchFilters.kinds` (sorted + deduped) so semantically
equivalent filter sets share a slot.

**Cache invalidation.** Every corpus mutation invalidates the cache
**before and after** the storage write. `add_text`, `copy_entry`
(use-count bump), `delete_entry`, `pin_entry`, and the `Clear` IPC
handler call `invalidate_search_cache` directly; the capture loop and
maintenance service are wired with `with_search_cache` so successful
captures and retention sweeps reach the same handle. Deletes that commit in
several rounds (the retention sweeps, `clear --older-than-days` over IPC) hold
a `CacheSuspension` instead: the cache stays empty and accepts nothing until
the last round, since a search between two rounds would otherwise cache rows
the next one deletes. To
reject stale `put`s from a `search()` that started before the mutation,
`RecentSearchCache` carries an `epoch: u64` counter that `invalidate`
bumps; `lookup` returns the current epoch on a miss and the runtime
threads it back into `put_if_epoch`, which refuses to publish results
pinned to an older epoch.

**Cache scope.** The cache is a daemon-internal optimisation. Direct DB
writes that bypass the daemon (`nagori --db <path>` against a shared
file while the daemon runs) cannot invalidate it, so the palette could
keep showing rows the CLI just deleted / unpinned until the next
mutation through the daemon. Use `--ipc` / `--auto-ipc` whenever the
daemon is alive.

**Ranker.** `DefaultRanker` combines the provider's typed text-match signal
with the index scores and metadata signals:

```text
score = name_match + exact_match + prefix + substring + fts + ngram
      + recency + frequency + pin + source_bonus
```

Pinned entries do not always dominate exact matches; recency is
saturated; use count is logarithmic; deleted and `Blocked` rows never
appear.

**CJK / Japanese.** Text is normalized with Unicode NFKC and lowercased
where applicable. CJK substrings are indexed as 2- and 3-grams capped at
`MAX_NGRAM_INPUT_CHARS` (4096) non-whitespace characters per entry,
which keeps a 512KB paste from exploding `ngrams` to ~1M rows. Queries
generate the same grams and rank by overlap before re-ranking with
exact substring + recency. In the Auto plan only CJK-bearing query grams
are used (see *Hybrid ngram is CJK-scoped* above); explicit `Fuzzy`
matches on the full gram set, which backs arbitrary ASCII infix and typo
recall beyond Auto's FTS token-prefix coverage.

Two refinements live in the gram generator (not in `normalize_text`, so
the stored `normalized_text`, FTS index, previews, and semantic embedding
input are untouched). **Kana folding:** Katakana is folded to Hiragana
before gramming, so a Katakana clip recalls against a Hiragana query and
vice versa (`クリップ` ⇄ `くりっぷ`); the prolonged sound mark, middle dot,
and the rare `ヷヸヹヺ` pass through. **Han 1-grams:** documents also index
a 1-gram for each Han ideograph, so a lone-kanji query (`検`) recalls
entries beyond the bounded substring window — `unicode61` FTS collapses a
CJK run to one token, and the 2/3-gram path needs ≥ 2 chars. The 1-grams
stop at Han: kana 1-grams would be near-universal posting lists (`の`/`は`),
made worse by the fold. A 2+ char query keeps only its 2/3-grams so the
overlap denominator is unchanged.

**Ngram index versioning.** `search_documents.ngram_index_version` records
which generator revision built a row's grams; fresh captures stamp the
current revision in the same transaction as the grams. When the generator
changes (the kana fold / Han 1-grams above), pre-upgrade rows default to
`0` and a one-shot daemon worker (spawned after serving starts, so startup
never blocks) regenerates them in small batches from the stored
`normalized_text`, restamping each row and yielding the writer lock between
batches. Each batch's write transaction takes the writer lock as it begins
(`IMMEDIATE`) and re-checks the row versions under it, so a capture holding
the lock is waited out rather than failing the upgrade of a read snapshot; a
batch still refused as busy is retried up to five times with doubling waits
before the worker gives up until the next start. CJK recall for not-yet-rebuilt rows is briefly incomplete and
self-heals as batches land. The direct/local CLI search path drains any
pending rebuild before querying (a single zero-row check once a daemon has
already run), so it never serves stale grams.
