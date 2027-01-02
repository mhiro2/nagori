# Search

Query planning, indexes, ranking, paging and the search cache.

`SearchService` (`nagori-core::services::search`) combines a
`SearchCandidateProvider`, implemented by `SqliteStore`, with a `Ranker`,
implemented by `nagori-search::DefaultRanker`.

## Plans

`SearchPlan::resolve(mode, normalized)` picks the branches. A hybrid plan runs
its branches concurrently, each on its own pooled connection; under WAL they
block neither each other nor a capture.

| Mode | Branches | Covers |
|------|----------|--------|
| Empty query | Recent listing | Everything, in the order set by `recent_order` (newest first by default) |
| `Auto` | Substring, FTS, CJK n-grams, names | The whole history for words, word prefixes from three characters, CJK, and fragments that are not too common. One- or two-character ASCII fragments only in recent entries |
| `Exact` | Substring, names | The whole history, for any fragment |
| `Fuzzy` | Substring, all n-grams, names | The whole history. Typos in CJK queries and in ASCII queries of at most eight characters; longer ASCII queries match as substrings |
| `FullText` | FTS on whole words, names | The whole history, for complete words |
| `Semantic` | Vectors | Entries close in meaning; see [Semantic index](./ai.md#semantic-index) |

`Auto` runs on every keystroke, so each branch is bounded and completeness
gives way to latency. `exact_search_recalls_old_entries_that_auto_misses` pins
what that costs, and the palette offers the same query as `Exact` for it.

## Substring scan window

A query of three or more characters is first tried on the trigram index. FTS5
finds the documents that hold all of its trigrams, up to `TRIGRAM_SPARSE_HITS`
(2048). Without positions this is a superset, so the hits are checked again
with `LIKE`. Both steps share one read transaction, so a capture in between
cannot push a match past the limit.

A query the index cannot narrow (one or two characters, or too many hits) scans
entries from the newest. `Auto` stops after `SUBSTRING_SCAN_WINDOW` (5000)
entries; `Exact` and `Fuzzy` scan them all. The scan reads in recency order and
stops at `LIMIT`, so a common fragment costs only as many rows as it returns.

The probe walks the postings of every trigram inside FTS5, where the progress
handler does not fire. That was measured at about 2.3 ms for 100,000 documents,
no more than the window scan costs.

## CJK and n-grams

Text is normalized with NFKC and lowercased. CJK text is indexed as 2- and
3-grams, plus a 1-gram per Han character, so a single kanji can be found:
`unicode61` turns a CJK run into one token. There are no kana 1-grams, because
`の` or `は` would match nearly every entry. Katakana is folded to Hiragana in
the gram generator only, so the stored text stays as it is.

- **Auto uses only grams that contain a CJK character.** Common ASCII pairs
  have posting lists as large as the history. ASCII is covered by the other
  branches.
- **Common grams stay bounded.** The branch ranks on small columns first and
  reads text only for the matches it returns. If every gram of the query is common
  (`DENSE_GRAM_POSTINGS`), it first looks for full matches among the newest
  `DENSE_SCAN_WINDOW` entries.
- **Grams have a version.** `ngram_index_version` records which generator made
  a row's grams. After a change, a background worker rebuilds the old rows in
  small batches. Direct CLI searches finish the rebuild first.

## Names and image text

A name or alias is matched over the whole history, since few entries have one.
A name hit ranks above a body hit of the same strength.

With *Search text in images* on, a background worker reads each Public /
Unknown image and writes the recognized text into the image's search document,
so every branch finds it.

- The text goes through the capture classifier first. If it reads as private or
  secret it is redacted, and the *image's* sensitivity is raised too, because
  the picture still shows the content.
- Each row stores the fingerprint of the privacy rules it was checked under. A
  rule change removes the old text, and the image is read again unless it was
  masked meanwhile. Turning the setting off removes all of it.
- Removing has two steps. The transaction that saves the settings blanks the
  rows and deletes the embeddings (`withdraw_recognized_text`), and every
  branch that matches text leaves out an image with a blank row, so the text is
  out of the search when the save returns. The background worker then takes it
  out of the indexes in small batches. Doing that in the save would block every
  write: about 15 ms per image of 1,500 characters, 22 s for 1,500 images.
- A store checks the committed settings in its own transaction, so a read that
  was in flight during a change is not written back.
- *Extract text* works with the setting off, but then stores nothing.

## Ranking

```text
score = name_match + exact_match + prefix + substring + fts + ngram
      + recency + frequency + pin + source_bonus
```

Recency saturates and use count is logarithmic. A pin does not always beat an
exact match. Deleted and `Blocked` entries never appear.

**The latest of similar copies tends to come first.** bm25 favours short entries
by a point or two, which used to put an older command above the similar one just
copied. Recency therefore falls from 20 points to 10 over the first day, with
the logarithm of the age. It stays below what a pin (25) or a better kind of text
match is worth. In histories of 1,200 to 3,000 sample entries, a match just
copied led the others of its kind in about half of all cases, up from 1–2%.

**Rows are read after ranking.** A search can match thousands of entries to list
fifty. The branches therefore return only what the ranker reads
(`MatchCandidate`): the kind of match (`TextMatch`), a character count and a few
small columns, never the text. `candidates_by_id` then reads the previews and
other shown fields of the final page. An entry deleted, blocked or filtered
out between the two reads is left out and the next match takes its place; one
that was masked shows its redacted preview. All branches of a search share a 4
MiB budget.

**Characters are counted by `char_count`.** Long entries are marked down, so
every match has its characters counted. SQLite's `length()` took about 40% of a
search over 2,800-character Japanese entries, so each connection registers a
function that counts them from the raw bytes.

**Excerpts.** A stored preview is the start of the body. For the final page
only, `match_windows` fetches a short passage around the first match when that
lies further down. It and the palette's match marks fold kana as the n-gram
index does; otherwise a match in the other script would not show where it is.
Masked entries keep their redacted preview, since the excerpt would come from
the stored body. A failure here leaves the previews as they were.

## Pinned section

The unfiltered recent listing returns the pinned entries and then `limit`
unpinned ones, read in one transaction, so a long pin list never pushes the
newest copies off the page. The cursor starts on the first history entry. Typed
queries and filtered listings rank pins with everything else.

## Further pages

Scores depend on the clock and on how many candidates were fetched, so running
a search again for the next page could repeat or skip entries. When a second
page is asked for, `SearchService::rank` orders all matches once and keeps only
their ids. `SearchService::rows` then reads any stretch by id, so a row shows
the entry as it is now.

`NagoriRuntime` keeps one such session (`search_session.rs`), and no database
transaction stays open between pages. The same cursor returns the same stretch,
so a failed page can be retried. A new search or hiding the palette ends the
session, and its cursors fail with `NotFound`. If there were too many matches
to order, the ranking is `truncated`, and the end of the list must not claim to
be the end of the matches.

## Admission and cancellation

A search takes one of `POOL_CAPACITY - 1` permits and holds it until its
connection is returned, so abandoned searches cannot starve capture and
maintenance.

Dropping the search future cancels its queries: a progress handler on the
connection polls the `CancellationToken`. The handler is removed before the
connection goes back to the pool, so it never aborts a later borrower. The
palette runs one search at a time and cancels it by request id
(`cancel_search`) when a newer one is queued.

## Cache

`RecentSearchCache` holds the last 32 results for queries of at most 8
characters, which covers the empty list and the first keystrokes.

### Cache invalidation

Every change to the entries invalidates the cache **before and after** the
write. Each invalidation bumps an epoch, and a search publishes its result only
if the epoch it started in is still current. The write and the second
invalidation run in a task of their own, because a dropped caller does not stop
the commit and would leave a deleted row cached. A delete that commits in rounds
holds a `CacheSuspension` instead, because a search between two rounds would
cache rows that the next one deletes.

The cache belongs to one process. A write with `nagori --db` that bypasses a
running instance could not invalidate it, which is one reason direct writes
need the instance lock.
