# Storage

The SQLite schema, thumbnails and source icons, retention, and how deletes
reach the disk.

## Engine

SQLite through `rusqlite`, one connection pool, WAL, `synchronous = NORMAL`.
`SqliteStore` implements the repositories and the `SearchCandidateProvider`.

**Waiting for a connection.** A call waits at most 7 s and then fails with an
error that `is_wait_timeout` tells apart from SQLite's own busy error. Nothing
was read or written by then, and a capture tries again on the next tick. The
limit is longer than the 5 s `busy_timeout`, so a connection stuck behind the
writer comes back first, and two waits in a row still end before the IPC
client's 15 s deadline.

**Migrations.** `PRAGMA user_version` and the static `MIGRATIONS` table,
forward only. A migration can be code that runs in the same transaction as its
version stamp.

**Timestamps.** Every `*_at` column is written only through `format_time`: UTC
RFC 3339 text with nine fractional digits. Retention, period filters and
ordering compare these columns as text, which is correct only because all
values have one offset and one width.

## Tables

| Table | Purpose |
|-------|---------|
| `entries` | Metadata. `representation_set_hash` is the unique dedupe key over live rows. `total_byte_count` is kept by triggers, so budgets read one column. |
| `entry_representations` | The payloads: one row per representation, with `role` (`primary` / `plain_fallback` / `alternative`), `mime_type`, `ordinal`, and either `text_content` or `payload_blob`. |
| `entry_thumbnails` | Previews of images. A cache: made on demand, evicted by last access (`max_thumbnail_total_bytes`). Separate from the payloads so that a copy-back can never hand out a scaled-down picture. |
| `entry_text_recognition` | Text recognized in images, bound to the image by `content_hash`. A failed read is recorded, so it is not tried again. |
| `entry_labels` | A user-given name and aliases. |
| `search_documents` | Title, preview and normalized text: what every index is built from. The explicit `doc_id` keeps the FTS pointer valid across `VACUUM`. |
| `search_fts` | FTS5 (`unicode61`) over `search_documents`, kept in sync by triggers. |
| `search_trigram` | FTS5 `trigram` over the normalized text, `detail = 'none'`, for substrings of three or more characters. |
| `ngrams` | CJK n-grams, for at most `MAX_NGRAM_INPUT_CHARS` characters per entry. |
| `entry_embeddings` | Vectors for semantic search. |
| `semantic_index_meta` | The model and the privacy policy the vectors were made with. A change of either clears them. |
| `semantic_exclusions` | Entries the current policy refuses to embed, so they do not stay in the backlog. |
| `settings` | `AppSettings` as one row with a `revision`. |
| `audit_events` | Capture and policy events. Never clipboard content. |

Every per-entry table has a foreign key with `ON DELETE CASCADE`: a hard delete
removes everything derived from the entry in the same transaction. A new
derived table must do the same. Both FTS5 tables use `secure-delete`, since
FTS5 otherwise only adds a delete marker and leaves the tokens readable.

Images are stored inline. Typical clipboard images are below 1 MiB, which
SQLite handles well, and a separate file store would add ways to fail.

## Serving images

The WebView loads images from the `nagori-image://` scheme, one entry at a
time.

| Path | Serves | Refuses |
|------|--------|---------|
| `/<entry_id>` | The original payload | `Private`, `Secret`, `Blocked` (403) |
| `/thumb/<entry_id>` | The cached thumbnail; `503` + `Retry-After` while it is being made | The same, checked again in the generator |
| `/app-icon/<entry_id>` | The source app's icon (macOS) | `Blocked` |

Thumbnails are generated outside the request. One decoder runs per entry, and a
global pool is checked *before* a task is spawned, so scrolling past many
images does not pile up decode buffers. The pool has half the cores, at most
four, which leaves the rest to typing and capture. A header check rejects a
picture whose advertised size exceeds `MAX_DECODED_IMAGE_PIXELS`.

An icon names only the app, so it is served for masked entries too. The answer
is cached in memory per app, and a row never waits for it.

## Retention

Count, age and total size each have a sweep. Pinned entries are outside all
three: they are never evicted and their bytes are not counted, because a pinned
set larger than the cap would otherwise empty the rest of the history on every
sweep. The total on disk can therefore exceed `max_total_bytes`.

**A sweep runs only under the settings the user saved.** The deletes are final
and the default window can be shorter than the user's. If the settings cannot
be read, the sweep skips retention, purges only what was already deleted, and
tries again after a minute.

**Deletes run in short rounds.** One transaction that shrank a 20,000-entry
history to one row took about 25 s, and a capture meanwhile failed with
`database is locked`. A round ends at a number of rows or at
`HARD_DELETE_BATCH_BYTES` of payload, whichever comes first: the cost follows
the text the indexes have to drop, and one dense 512 KB Japanese entry took
about 2.5 s. Between rounds the sweep pauses longer than the busy handler's
retry interval, so a waiting capture gets its turn.

## Deletes

| Path | What it does |
|------|--------------|
| Delete one entry | Tombstone (`deleted_at`), index rows dropped at once. Hard delete for `Secret` rows or with `permanent_delete_on_delete` |
| *Clear history* | Hard-deletes unpinned `Secret` rows, tombstones the other unpinned ones, then starts the purge |
| Retention, clear on quit, `clear --older-than-days` | Hard delete |
| `nagori clear --all` with no Nagori running | Hard delete, since nobody would purge later |
| Maintenance, *Purge deleted entries now* | Hard-deletes the tombstones |

*Clear history* has two phases because a hard delete of 100,000 entries takes
about 129 s, and readers see the old history until it commits. Tombstoning
takes about 1 s. The purge follows within seconds, and a failed one tries again
after a minute instead of the usual 30. Clear on quit has no later moment, so
it hard-deletes.

`nagori clear --all` selects by row state and not by time, so an entry stamped
in the future does not survive a clock that was set back.

## Leaving nothing behind

- `secure_delete = ON` zeroes freed pages, and explicit purges end with
  `wal_checkpoint(TRUNCATE)`, so deleted content does not stay in the WAL. A
  reader that is active at that moment can keep the WAL from being truncated;
  this is logged, the delete still counts as done, and a later checkpoint
  clears it.
- `journal_size_limit` keeps one large image from holding the WAL at its peak
  size.
- `auto_vacuum = INCREMENTAL` returns pages in small chunks. A database from
  before that mode gets one full `VACUUM`, one sweep later than it is due, so
  it does not block the user's clear. That one uses `temp_store = FILE`: with
  the usual `MEMORY`, a 600 MB database needed about 790 MB of RAM.

This reduces residue inside the file. It is not encryption: the database is
plaintext, and full-disk encryption is the baseline. See [Data at
rest](./security.md#data-at-rest).

Encryption would sit below the schema, in `SqliteStore::open`, so `MIGRATIONS`
stays plain schema work. If it is ever added, an export and import is preferred
over converting in place, which would have to fold the WAL back first.
