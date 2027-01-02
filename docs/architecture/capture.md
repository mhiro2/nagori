# Capture pipeline

How a copy becomes a history entry, and every check that can drop it on the
way.

```text
ClipboardReader.current_sequence_with_max()
                                            (cheap pre-check; byte-read
                                             adapters receive the entry cap)
  → ClipboardReader.matches_self_write()   (the app's own copy-back of an
                                            existing entry → anchor + drop
                                            without reading the body)
  → frontmost_app() snapshot               (before reading the body)
  → frontmost_focused_is_secure()          (AX kAXSecureTextField guard, or
                                            secure keyboard input for an app
                                            AX may not read;
                                            true → audit + drop without
                                            touching the body)
  → ClipboardReader.current_snapshot_with_max()
                                            (pre-read size guard where
                                             platform supports it; every
                                             adapter also detects an owner
                                             exclusion marker here → Excluded
                                             → audit + drop without reading
                                             the body)
  → EntryFactory.from_snapshot()           (decode → ClipboardEntry +
                                            SHA-256 content hash +
                                            search document +
                                            pending_representations for
                                            every validated rep)
  → kind guard  (settings.capture_kinds)
  → primary-size guard (per content kind:
                        MAX_IMAGE_ENTRY_SIZE_BYTES for images,
                        MAX_ENTRY_SIZE_BYTES otherwise)
  → SensitivityClassifier.classify()       (built-in detectors +
                                            app_denylist + user regexes)
        ├─ Blocked → audit + drop
        └─ otherwise → take redacted preview
  → SecretHandling
        ├─ Block         → audit + drop
        ├─ StoreRedacted → rewrite body / hash / FTS / ngrams
        └─ StoreFull     → keep raw bytes
  → transport guard    (text kinds only: the *stored* body's JSON-escaped
                        length must fit MAX_ENTRY_TEXT_WIRE_BYTES, so anything
                        storage accepts a client can read back; checked after
                        redaction, which can shorten the body)
  → Secret? clear pending_representations   (alternatives still hold the
                                             raw secret — drop them and
                                             reset representation_set_hash
                                             to the primary body alone)
  → trim_alternatives_to_budget             (enforce per-kind budgets over
                                             the full rep set — image reps
                                             against MAX_IMAGE_ENTRY_SIZE_BYTES,
                                             text/rich/file reps against
                                             MAX_ENTRY_SIZE_BYTES; recompute
                                             representation_set_hash)
  → search-cache invalidate (pre)
  → EntryRepository.insert()               (single SQLite tx writes
                                            entries + entry_representations
                                            + search_documents + ngrams;
                                            search_fts stays in sync via
                                            AFTER INSERT/DELETE/UPDATE
                                            triggers on search_documents)
  → search-cache invalidate (post)
```

Code: `crates/nagori-daemon/src/capture_loop/`,
`crates/nagori-core/src/factory.rs`, `crates/nagori-core/src/policy.rs`.

The loop polls. A cheap sequence check comes first, so an unchanged clipboard
is never read. `EntryFactory` decodes and hashes but does not know the
settings; size limits, the content-kind filter and classification are the
loop's job.

## Order matters

- The **source app** is sampled before the body, which shortens the time in
  which an app switch can be mistaken for the source. A switch before the poll
  still credits the copy to the wrong app, and a failed query leaves it without
  one.
- The **secure-field check** and the **exclusion markers** come before the body
  read, so a password is normally never in the daemon's memory.
- The **transport check** comes after redaction, because the stored body is
  what has to fit an IPC frame.
- The **search cache** is invalidated before and after the insert; see [Cache
  invalidation](./search.md#cache-invalidation).
- The entry, its representations, the search document and the n-grams are
  written in one transaction, so a clip is searchable as soon as it exists.

## Which copies count as new

**Nagori's own writes.** Copying an entry back changes the clipboard. The
adapter records the sequence of each write (`SelfWriteTracker`), and the loop
skips a sequence it recognises. Without that, using an old entry would move it
to the top or store it twice. The reader and the writer must be the same
adapter instance. On Wayland a write returns before its selection event, so it
waits for the event (500 ms at most) and a reader waits for the write. The event
counts as Nagori's own only if it is the next one and offers the types written;
otherwise another app copied at the same time and nothing is recorded, because a
second look at an old entry is cheaper than a lost copy. A private MIME type in
the offer was rejected: `wl-clipboard-rs` offers the types in no fixed order, and
a reader that takes the first one (`wl-paste` for an image) could get the marker.

**An empty read is not a decision.** On macOS the clear and the write of one
copy share a `changeCount`, so a read in between sees nothing. The loop
re-reads that sequence, at growing intervals while it stays empty, and keeps
the source app of the first read so that switching apps does not escape a
denylist rule.

**A torn read is not a decision either.** On macOS and Windows one read takes
several clipboard queries. If the sequence moves between the first and the
last, body, size and marker may belong to different copies. The adapter retries
a few times and then reports `CapturedSnapshot::Torn`: nothing of the read is
kept, and the newest sequence is read again on the next tick like an empty one,
with the source app of the torn tick, or with the app in front at the re-read if
that one is denylisted: the newer copy can come from either. It is not an error,
so it does not slow the loop down. Wayland reads one offer and cannot tear. A copy replaced before
any read of it finished is lost, as with any polling.

**After sleep.** `changeCount` can lap across sleep. A wall-clock gap of 30 s
or more between two ticks makes the next one compare the content hash even if
the number matches. The clock is `SystemTime`, because `Instant` stops during
sleep on Darwin.

**At launch.** What is on the clipboard at launch was copied while Nagori was
not running and is not recorded. The first read only sets the baseline, with
the usual size limits. A failed read tries again.

**While paused.** Nothing is read, not even the sequence. The first tick after
a resume sets a new baseline, so a copy made during the pause is not recorded;
one made between the resume and that tick is lost with it. Settings arrive over
a `watch` channel that keeps only the latest value, so a quick pause and resume
could go unseen. `CapturePauseEpoch` counts every pause and is checked again
right before the insert.

## Exclusion markers

A clipboard owner can declare "do not record this". Nagori always honours it
and has no setting for it. Every adapter reports it as
`CapturedSnapshot::Excluded`, and the loop audits the skip.

- **macOS:** the nspasteboard.org types and the older app-specific ones
  (`CONCEALED_MARKERS`, `TRANSIENT_MARKERS`). They are checked before the read
  and again after it, because a marker can arrive while the body is being read.
- **Windows:** `Clipboard Viewer Ignore`,
  `ExcludeClipboardContentFromMonitorProcessing`, and
  `CanIncludeInClipboardHistory` set to `0` (an unreadable value counts as
  `0`). If the clipboard cannot be opened to check, the capture fails without
  anchoring the sequence and the next tick reads again.
- **Wayland:** KDE's `x-kde-passwordManagerHint` in the offer.

## Browser extensions (macOS)

A password manager's extension copies from inside the browser, so the source
app is the browser. Chromium tags a copy with the page's URL
(`org.chromium.source-url`), and the adapter compares that with the IDs from
`AppSettings::excluded_browser_extensions`.

- Chromium writes the tag after the text, under the same `changeCount`. If the
  tag is missing while an extension is excluded, the adapter waits once
  (`SOURCE_TAG_SETTLE`, 15 ms) and looks again. A slower writer is a known gap,
  and so is a menu drawn inside a web page, which carries that page's URL.
- The tag can be forged. It may only add an exclusion or a name.
- A copy from any other extension is stored under the extension's name, read
  from its `manifest.json` within a short timeout. The classifier runs on the
  real browser first and the name is applied afterwards, so a name never
  affects a rule.

## Password fields

Before the body is read, the loop asks whether the focused element is a secure
text field.

- **An app Accessibility may read** is asked directly. A secure field, or a
  system password UI from `SECURE_FOCUS_BUNDLE_OVERRIDES`, drops the copy.
- **Any other app** (no grant, or on 27.3 an app outside a per-app grant) is
  not queried, since macOS would show a permission warning for it.
  `IsSecureEventInputEnabled()` answers instead: system password fields and
  browsers turn it on. It is one switch for the session, so while Terminal's
  *Secure Keyboard Entry* holds it, copies from such apps are skipped.
- **When Accessibility fails** and secure input is on, the copy is dropped.
  With secure input off, a first or second failure in a row counts as "not
  secure", so a hiccup does not stop capture. From
  `SECURE_FOCUS_FAIL_CLOSED_THRESHOLD` failures in a row copies are held: the
  sequence is not anchored, and the clip is examined when Accessibility answers
  again, attributed to the app that was in front when it was first seen. An
  answer from secure input does not end the streak.

A skipped sequence is remembered, so the check after sleep does not pick the
password up later. Test hosts without Accessibility can set
`NAGORI_DISABLE_SECURE_FOCUS_FAIL_CLOSED=1`; production leaves it unset.

## Images

`nagori-core` has no image dependency, so the loop reads the dimensions from
the header right before the insert, bounded by `MAX_DECODED_IMAGE_PIXELS`. A
header that cannot be read leaves them empty and the image is still stored.
