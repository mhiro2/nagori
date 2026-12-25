# Storage

The SQLite schema, thumbnails and source icons, retention, and how deletes reach the disk.

**Engine:** SQLite via `rusqlite` with a single connection pool, WAL
journal mode, and `synchronous = NORMAL`. The `SqliteStore` exposes both
the repository trait impls and a `SearchCandidateProvider` for
`SearchService`.

A call that finds every connection in use waits at most 7 s, then fails with a
storage error that `is_wait_timeout` tells apart from SQLite's own busy error;
nothing has been read or written at that point, and a capture that hits it is
retried on the next tick. The limit is longer than the 5 s `busy_timeout`, so a
connection stuck behind the writer lock comes back first, and two such waits in
a row still end before the IPC client's 15 s deadline. It bounds the wait, not
the query. A search spends one limit across its admission slot and its
connection. The log records `db_wait_timed_out`, and `db_wait_slow` for a wait
of a second or more that was served, with the reason and duration only.

**Schema versioning:** `PRAGMA user_version` plus a static
`MIGRATIONS: &[(i64, &str)]` table inside `nagori-storage`. Migrations
are forward-only; downgrades are not supported.

**Timestamps:** every `*_at` column is written only through `format_time`,
as fixed-width UTC RFC 3339 text (`YYYY-MM-DDTHH:MM:SS.nnnnnnnnnZ`, always
nine fractional digits). Retention sweeps, period filters, and recency / LRU
ordering compare these columns as text, which matches instant order only
because every value shares one offset and one width. The compared columns
(`entries.created_at` / `updated_at` / `last_used_at`,
`entry_thumbnails.last_accessed_at`, `audit_events.created_at`) were
rewritten to that width on upgrade; the rest are only parsed back and may
still hold the older trimmed layout.

**Tables:**

| Table | Purpose |
|-------|---------|
| `entries` | Full entry rows. Owns metadata only; the payload bytes (text, image, etc.) live in `entry_representations`. The `representation_set_hash` column carries the joint hash of the entry's representations and is the unique dedupe key over live rows, so two snapshots with the same primary text but different HTML/RTF/file-list alternatives land in distinct rows. The denormalised `total_byte_count` column is maintained by triggers on `entry_representations` so the retention/byte-budget paths read a single column instead of joining and summing. |
| `entry_representations` | Per-representation payload rows owned by an entry (`entry_id` FK with `ON DELETE CASCADE`). Each row carries `role`, `mime_type`, `platform_format`, `ordinal`, exactly one of inline `text_content` or `payload_blob`, and a denormalised `byte_count` used by the retention budget. Snapshot captures persist one row per validated representation: `role = 'primary'` for the chosen body, `role = 'plain_fallback'` for the sibling `text/plain` of a paired `RichText`, and `role = 'alternative'` for the remainder (HTML, RTF, image bytes, file URLs). Synthesised entries (CLI `add_text`, redacted Secret rows) still write a single `primary` row. `(entry_id, role, ordinal)` is unique. |
| `entry_thumbnails` | Derived 512px raster previews for `Image`-kind entries (and file lists that carried an accompanying image render) (JPEG for opaque sources, PNG for sources carrying alpha so transparent pixels survive into the inline preview), keyed by `entry_id` with `ON DELETE CASCADE`. Strictly a cache: rows are generated lazily on the first preview request, are regenerable from the primary representation, and an LRU sweep keyed on `last_accessed_at` (touched on every `get_thumbnail` hit) enforces `AppSettings::max_thumbnail_total_bytes` (default 64 MiB). Kept in a dedicated table (rather than in `entry_representations`) so a paste / copy-back can never accidentally hand a downscaled raster to the host clipboard. |
| `entry_text_recognition` | Text recognized in image entries, keyed by `entry_id` with `ON DELETE CASCADE`. `content_hash` pins a row to the image bytes it was read from, `status` records an image that could not be read (`failed`) so the background indexer does not retry it, and `text` / `lines_json` hold the recognized text already shaped by the privacy policy. The same text is written into the image's `search_documents.normalized_text`, which is how an image is found by what it shows. |
| `entry_labels` | User-given name and aliases per entry (`EntryLabel`), keyed by `entry_id` with `ON DELETE CASCADE`. `search_text` holds the newline-delimited normalized name and aliases (with a leading and trailing newline), which the label search branch scans to classify a whole-term, prefix, or substring hit. Only the entries a user named have a row, so the scan needs no index. |
| `search_documents` | Title, preview, normalized text per entry — the source of truth for what FTS / trigram / ngrams index. Carries an explicit `doc_id INTEGER PRIMARY KEY` so the rowid is stable across `VACUUM` and the FTS5 external-content pointer remains valid. `ngram_index_version` records which gram-generator revision built the row's grams so an upgrade can rebuild stale rows in the background. |
| `search_fts` | FTS5 external-content virtual table (`content = 'search_documents'`, `content_rowid = 'doc_id'`) over `title` / `preview` / `normalized_text` (`unicode61`). Kept in sync by `AFTER INSERT/DELETE/UPDATE` triggers on `search_documents`; application code never writes to it directly. FTS5's `secure-delete` option is on (persisted in `search_fts_config`), so a delete rewrites the segment holding the removed tokens instead of only appending a delete marker that leaves them readable in `search_fts_data`. |
| `search_trigram` | FTS5 external-content `trigram` table (`content = 'search_documents'`, `content_rowid = 'doc_id'`) over `normalized_text`, with `detail = 'none'` and `columnsize = 0` because it only answers trigram-term `MATCH` probes. Kept in sync by its own `AFTER INSERT/DELETE/UPDATE OF normalized_text` triggers on `search_documents`, with `secure-delete` on like `search_fts`. Serves the substring branch for queries of three or more characters (see [Search](./search.md)). |
| `ngrams` | `(gram, entry_id, position)` triples for CJK partial-match lookup, capped at `MAX_NGRAM_INPUT_CHARS` (4096) characters per entry. `entry_id` FK to `entries(id)` with `ON DELETE CASCADE` so hard-deletes don't leak posting rows. |
| `entry_embeddings` | On-device semantic-search vectors (`semantic-index` feature). One row per entry: a little-endian float32 `vector` BLOB ranked by `sqlite-vec`'s `vec_distance_cosine`, the runtime `dimension`, and the source `content_hash`. `entry_id` FK with `ON DELETE CASCADE`. A per-entry delete is *soft* (the vector stays in the file, filtered out at query time), while retention sweeps and clear-on-quit *hard-delete* the entry, so the cascade drops its vector in the same transaction. *Clear history* tombstones first and the deferred purge it kicks drops the vector moments later. |
| `semantic_index_meta` | Singleton row recording the embedding model (`model_identifier` / `revision` / `dimension` / `max_sequence_length` / `index_version`) and the privacy-policy fingerprint (`policy_hash`, from `AppSettings::semantic_policy_hash`) the stored vectors were produced with, so a model *or policy* change clears the index and triggers a rebuild instead of mixing incompatible spaces or serving vectors the current policy forbids. |
| `semantic_exclusions` | Tombstones for entries the semantic indexer refused to embed because the *current* policy re-assesses their stored text as `Secret` / `Blocked` (the capture-time `sensitivity` is frozen, so a later rule can't flip it). Keyed by `entry_id` (FK, `ON DELETE CASCADE`) with the refusing `content_hash`, so a rewritten entry is re-assessed; cleared together with the vectors on every rebuild. Keeps refused rows out of the pending backlog so backfill drains. |
| `settings` | Key/value persistence for `AppSettings`. |
| `audit_events` | Capture / policy events (block, redact, etc.). Never stores raw clipboard content. |

**Image bytes** stay inline (in the primary `entry_representations` row)
because typical clipboard images are sub-MiB and SQLite handles that
size cheaply; flowing them through a content-addressed file store was
not worth the extra failure modes for the size class. The frontend
streams them lazily via the `nagori-image://` Tauri custom URI scheme so
the WebView fetches `nagori-image://localhost/<entry_id>` like any other
`<img src>`. The handler returns 403 for
`Sensitivity::Private | Secret | Blocked` so secret imagery never
reaches the WebView.

**Source-app icons.** The palette's leading column and the preview footer
fetch `nagori-image://localhost/app-icon/<entry_id>`, the icon of the app the
entry was copied from (`apps/desktop/src-tauri/src/app_icon.rs`). On macOS
the shell locates the app bundle by the recorded bundle id, or by the
outermost `.app` around the recorded executable, and renders Finder's icon
for it to a 44px PNG on a blocking thread (`nagori_platform_macos::app_icon_png`,
bounded by a 2 s timeout). Each request reads only the entry's source and
sensitivity (`SqliteStore::get_entry_source`), never its body or search
document. The result — including "no bundle on disk" — is cached in memory
per app (bundle id, else executable path) for up to 256 apps in a shared
slot, so concurrent requests for rows from one app wait on a single render and
later ones are served without touching `AppKit`; rows request their icon
lazily, as they scroll into view.
The icon names only the app, never the entry's content, so it is served
whatever the sensitivity except for Blocked entries (403); eligibility is
checked again after a cold render, and responses are `no-store`, so an answer
never outlives the entry it was given for. Rendering runs inside an
autorelease pool, since the blocking worker has none of its own. Other platforms
answer 404, and the frontend does not ask off macOS; until an icon loads, or
when it cannot, the row keeps its kind glyph in the same 24px slot, so
rendering a result never waits for an icon.

**Thumbnails.** Inline preview rows fetch
`nagori-image://localhost/thumb/<entry_id>` instead of the original
payload — the daemon's `nagori-daemon::thumbnails` module decodes,
downscales to 512px, and re-encodes capped at 256 KiB per row. The
encoder branches on the source's alpha channel: opaque images take a
JPEG path (quality 85, then 60 on overflow); images carrying alpha
take a PNG path so transparent pixels survive into the inline
preview and the expanded view of the original payload shows the same
picture. A header-only dimension probe rejects encoded payloads whose
advertised canvas would breach `MAX_DECODED_IMAGE_PIXELS` so a forged
PNG IHDR cannot force the decoder to materialise a multi-GB buffer.
Generation is gated two ways before any task is spawned: an in-memory
`HashSet<EntryId>` collapses a burst of opens on the *same* entry to one
decoder, and a global decode-pool semaphore admits the request only if a slot
is free — both are acquired *before* `tokio::spawn`, so a burst of misses
against *distinct* entries (an image-heavy scroll, a prefetch sweep) is bounded
to the pool size instead of piling up detached tasks each parked on the
semaphore and each ready to allocate a large decode buffer. That pool is sized
at half the host's cores, capped at four: decoding is CPU-bound and shares the
blocking pool with the per-keystroke search fan-out and the capture tick, so
leaving half the cores to that latency-critical work keeps an image-heavy
scroll from lengthening the next keystroke, while the cap holds peak RSS down
however many cores the host has. A rejected request
is retried on the next fetch (the `503` path below) once a slot frees. The same
`is_text_safe_for_default_output` sensitivity check that gates the
original-payload scheme handler is re-asserted inside the generator
before the thumbnail is written so a Private / Secret / Blocked
entry never produces a derived artifact. The thumbnail source is
normally the entry's primary image payload; a file list keeps its
primary as the joined paths (text), so for that kind the generator
falls back to an `image/*` representation the clip carried alongside
the file URLs (e.g. a presentation copied from Finder that also placed
a slide render on the clipboard). The file-list preview pane surfaces
that as a small supplementary thumbnail; the fallback reuses the same
sensitivity gate and signature validation, so it adds no new exposure.
The scheme handler returns
`503 Service Unavailable` + `Retry-After: 1` on miss; the frontend
re-fetches once on a fixed cadence (the `<img onerror>` event exposes
neither the status code nor headers), and on a second miss falls
back to the original payload URL so the row still renders. The
`MaintenanceService` applies `enforce_thumbnail_budget` after the
regular retention sweep, evicting the least-recently-accessed rows
first.

**Retention budget.** `enforce_total_bytes` sums every live, unpinned
entry's denormalised `total_byte_count` (maintained by triggers on
`entry_representations`, so the budget total is a single-table
aggregate over the live partition rather than a JOIN+SUM) and evicts
oldest-first when the budget is exceeded. Pinned entries sit outside
`max_total_bytes` entirely, the same way `history_retention_count`
counts only unpinned rows: they are never evicted and their bytes are
not charged against the cap. Charging them would let a pinned set
larger than the cap empty the unpinned history on every sweep while
the total still stayed over budget. The on-disk total can therefore
exceed `max_total_bytes` by the size of the pinned set. Eviction — like the count /
age sweeps and clear-on-quit — **hard-deletes** the
parent `entries` row, so `ON DELETE CASCADE` (plus `recursive_triggers`
firing the `search_documents_ad_fts` sync trigger) drops the row's
representations, blobs, embeddings, thumbnails, and search / ngram
index in the same transaction. Retention therefore reclaims disk (a
later vacuum from the maintenance sweep then shrinks the file) rather
than tombstoning rows that grow it forever. The count and age sweeps
commit in rounds of at most `HARD_DELETE_BATCH` rows and the byte budget in
rounds of at most `TOTAL_BYTES_EVICTION_BATCH`, each on a freshly checked-out
connection opened with `BEGIN IMMEDIATE`, and pause for `HARD_DELETE_YIELD`
(longer than the busy handler's 100 ms retry ceiling) whenever they have held
the writer for `HARD_DELETE_HOLD` since the last pause, so a capture waiting on the writer is guaranteed its turn; a round that fails
still checkpoints the ones already committed. Shrinking a 20k-entry history
to one row in a single transaction measured ~25 s and made a concurrent
capture fail with `database is locked`, losing any clip copied before the
capture loop's retry. A round also stops at `HARD_DELETE_BATCH_BYTES`
(512 KiB) of payload, but always takes at least one row: the cost of a delete
follows the text the FTS indexes have to drop, and one 512 KB entry of dense
Japanese measured ~2.5 s, so a full row batch of large texts would outlast the
busy timeout by itself. Each round re-selects from the current table, so a
capture committed between rounds is trimmed or budgeted like any other
row. Per-entry deletes
(`delete_entry`) soft-delete by default, but
`permanent_delete_on_delete` switches that surface to the same immediate
hard-delete primitive. Secret rows are always hard-deleted immediately, and
`purge_deleted` / the desktop's **Purge deleted entries now** command reclaim
any remaining tombstones.

**Clear history is two-phase.** The hard delete above is far too slow to sit on
an interactive path: on a 100k-entry history the single cascading transaction
measures ~129 s (~13 s at 20k), and readers stay on the pre-commit snapshot for
its whole duration — the user clears their clipboard and the palette keeps
serving it. `tombstone_non_pinned` therefore stamps `deleted_at` on every
non-pinned row instead (~1 s at 100k, ~170 ms at 20k) and hard-deletes `Secret`
rows inline; every live query already filters `deleted_at IS NULL`, so the
history leaves the palette, the CLI, and search the moment it commits. The
runtime then fires a maintenance kick (a watch channel the maintenance
supervisor selects on beside its periodic timer) so the deferred
`purge_deleted` reclaims the rows within seconds rather than at the next
30-minute tick — and a sweep that *fails* retries in a minute rather than
leaving those bodies for the full interval. `purge_deleted` itself commits in the same
short rounds, so a 100k backlog cannot hold
the single writer for the whole reclaim and starve captures behind it. Unlike
`mark_deleted` — which drops a tombstoned row's search / ngram rows eagerly
because that tombstone can sit until the next sweep — the bulk tombstone leaves
them to the same cascade that drops the bodies, which is exactly the expensive
part being deferred. Clear-on-quit keeps the synchronous `clear_non_pinned`:
the app is exiting, so there is no later moment to run a purge in. The same goes
for `nagori clear --all` run against the store directly: `purge_history`
hard-deletes every unpinned and every tombstoned row in batches, by row state
alone, so a row stamped in the future does not survive a clock that was set
back. The maintenance sweep's vacuum is batched for the same reason. Databases run in
`auto_vacuum = INCREMENTAL`, so the sweep hands free pages back to the
filesystem with `incremental_vacuum` in 2048-page chunks, each its own short
write transaction, rather than rewriting the whole file under the single
writer. A database created before that mode is `auto_vacuum = NONE`; its first
vacuum is a one-time full `VACUUM` that switches the mode. That rebuild runs
with `temp_store = FILE` because `VACUUM` builds a complete temporary copy of
the database, and under the connections' usual `temp_store = MEMORY` that
copy sits in RAM (peak RSS ~790 MB for a 600 MB database, versus ~180 MB with
`FILE`). The vacuum is also deferred one round: the one-time rebuild holds the
writer long enough to push a concurrent capture past its `busy_timeout`, and
the sweep that would earn it is the one the user's clear just kicked. A
qualifying sweep arms the vacuum and the *next* one pays for it, typically
while the app is idle.

Hard-delete reclaims the rows; `secure_delete = ON` (set on every pooled
connection) zeroes their freed pages so the content is not recoverable
from the freelist, and the explicit purge paths (`clear_non_pinned`,
`clear_older_than`, `purge_history`, `purge_deleted`, `hard_delete_entry`) follow up with
`wal_checkpoint(TRUNCATE)` so the pre-deletion bytes do not survive in
historical WAL frames. This is residue reduction inside the file, **not**
encryption — see [Security notes](./security.md#security-notes). The maintenance vacuum
ends with the same truncate, since it writes every page it moves through the
WAL. Outside those paths `journal_size_limit` (16 MiB) bounds the sidecar: a
checkpoint alone only rewinds the WAL and leaves the file at its high-water
mark, so without the limit one large image capture would pin a sidecar that
size for the life of the process.

**At-rest protection:** the database file mode is forced to `0600` and
the parent directory to `0700` on creation. The DB itself is **not**
encrypted — full-disk encryption is the at-rest baseline and app-level DB
encryption is intentionally deferred (see [Security notes](./security.md#security-notes)
for the decision and its rationale). Encryption-at-rest migration is
therefore unscoped; if it is ever revisited, an export/import path is
preferred over an in-place plaintext→encrypted flip, which would have to
fold the WAL/SHM sidecars back into the main file before re-keying.
`MIGRATIONS` stays plaintext schema-only regardless — encryption would
live below the schema in `SqliteStore::open`, not in a migration.
`detect_cloud_sync` (`nagori-core::storage_location`) flags the one
at-rest leak a user can trip into without disk encryption — the data
directory sitting inside a cloud-sync folder — surfaced by the desktop
Privacy panel and `nagori doctor`'s local-DB arm (see
[Security notes](./security.md#security-notes)).
