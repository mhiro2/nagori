# `nagori` CLI

The CLI is a single binary, `nagori`, that can either talk directly to the
SQLite database or to a running nagori over its IPC endpoint (Unix-domain
socket on macOS / Linux, Win32 named pipe on Windows). Both the desktop
app and the headless `nagori daemon run` serve that endpoint, so the CLI
works the same whichever one is running.

## Installation

The `nagori` binary ships **inside the desktop app bundle** rather than as a
separate download — there is one artifact to install and update.

* **Homebrew (macOS).** `brew install --cask mhiro2/tap/nagori` links the
  bundled binary onto Homebrew's PATH automatically (via the cask `binary`
  stanza), so `nagori` is usable from a terminal as soon as the cask is
  installed.
* **Manual / direct install (macOS or Linux).** Apps launched from a file
  manager don't put the bundled binary on your PATH. Open
  **Settings → CLI → Command-line tool** and click **Install nagori CLI**: it
  symlinks the bundled binary into `~/.local/bin` (no admin prompt). If that
  directory isn't on your PATH yet, the dialog shows the line to add to your
  shell profile:

  ```sh
  export PATH="$HOME/.local/bin:$PATH"
  ```

  The installer links against the binary inside the installed app, so the app
  must live in a stable location. If you launch it straight from the `.dmg` or
  an unmoved download (where macOS *translocates* the app to a temporary copy),
  or from a Linux AppImage's transient mount, the installer refuses rather than
  create a link that would break on quit — move the app to Applications (or use
  the `.deb`) and relaunch first.

* **Windows.** One-click install isn't wired up; copy the bundled `nagori.exe`
  from inside the app to a directory already on your PATH.

## Modes

| Mode        | When to use                                                  | Flag                |
|-------------|--------------------------------------------------------------|---------------------|
| Direct DB   | Default for reads. Opens the local SQLite history file       |  *(none)*           |
| Auto IPC    | Try the IPC endpoint; fall back to direct DB if unreachable  | `--auto-ipc`        |
| Forced IPC  | Always go through IPC; error if the endpoint is missing      | `--ipc <endpoint>`  |

Write commands (`add`, `copy`, `paste`, `pin`, `unpin`, `delete`,
`clear`) route by the single-instance lock the desktop app and the
daemon hold for their lifetime, decided once per invocation: when the
lock is free, nothing owns the store and the CLI writes the local DB
directly; when it is held, the write goes through the owner's IPC
endpoint so its search cache is invalidated and the palette updates —
a direct write can never desync a running instance:

| What's running                      | Where the write goes                       |
|-------------------------------------|--------------------------------------------|
| Desktop app or daemon, IPC on       | IPC (palette updates immediately)          |
| Nothing                             | Direct DB write (instance lock acquired)   |
| Instance running, IPC toggle off    | Refused — enable **Settings → CLI** or quit |

`--db <path>` follows the same rule: reads are always allowed, but a
write with `--db` is refused while a running instance owns that DB.

Defaults:

* **macOS** — DB at `~/Library/Application Support/nagori/nagori.sqlite`,
  socket at `~/Library/Application Support/nagori/nagori.sock`.
* **Windows** — DB under `%LOCALAPPDATA%\nagori\nagori.sqlite`, named pipe
  at `\\.\pipe\nagori`. Pass `--ipc \\.\pipe\<name>` to override.

Set `NAGORI_DB_PATH=/path/to/nagori.sqlite` to redirect the store away
from the platform default. The desktop shell honours the same variable,
so both processes target the same DB when launched with it. Note the
IPC endpoint does **not** move with the variable: the desktop always
serves the default endpoint, so whichever process owns it serves the
CLI. Before routing a write there, the CLI checks that the instance on
the default endpoint holds the store the variable points at; if it holds
another store, the write is refused with a hint to pass `--ipc` rather
than applied to the wrong history (`--auto-ipc` reads fall back to the
local DB instead). To address two instances deterministically, start the
daemon with a custom `--ipc <endpoint>` and pass the same flag to the
CLI; the desktop then owns the default endpoint uncontended.

## Output formats

Every read command supports both human and machine output:

* `--json` — pretty-printed single JSON document.
* `--jsonl` — newline-delimited JSON, one record per line.
* *(none)* — concise human table.

In the human table every field taken from a clip is escaped so it cannot
drive the terminal or break the row: tab, newline and carriage return
print as `\t`, `\n` and `\r`, and any other control character (such as
the ESC that starts a terminal escape sequence) or Unicode bidirectional
override prints as `\u{..}`. `nagori get` prints the full text unchanged
when its output is piped, and escapes the same characters except newline
and tab when it prints to a terminal. Use `--json` / `--jsonl` for the
exact text in structured form.

## Subcommands

### `nagori list [--limit N] [--pinned]`

Show recent or pinned entries. `--limit` (default 20, must be ≥ 1) caps the
recent listing; with `--pinned` it has no effect — the full pinned set is
always returned.

```sh
nagori list --limit 5
nagori list --pinned --json
```

### `nagori search <query> [--limit N]`

Run the ranker. `query` is normalised to NFKC + lowercase before matching.
`--limit` defaults to 50 and must be between 1 and 200 (the search service
caps results at 200, so a larger value is rejected rather than silently
clamped).

```sh
nagori search "kubectl"
nagori search "クリップ" --jsonl
```

### `nagori get <id> [--include-sensitive]`

Print one entry. By default the full text is suppressed for `Private` and
`Secret` entries; `--include-sensitive` opts back in.

### `nagori add [--text <s> | --stdin]`

Insert an entry. `--stdin` reads the full standard input as the payload.
If the built-in secret classifier flags the whole body as a secret and the
default `Store masked` handling would reduce it to nothing but
`[REDACTED]` markers (e.g. a bare token), `add` fails with an error
instead of inserting an empty row; see
[`docs/privacy.md`](privacy.md#secret-redaction).

### `nagori delete <id>` / `nagori pin <id>` / `nagori unpin <id>`

Mutate metadata. `delete` soft-deletes by default (sets `deleted_at`), unless
the desktop setting **Delete entries permanently** is enabled in the running
owner process. Direct offline deletes always use the storage default: Secret
rows are hard-deleted immediately, while non-Secret rows are tombstoned until
maintenance or **Purge deleted entries now** reclaims them.

### `nagori copy <id>` / `nagori paste <id>`

`copy` writes to the system clipboard. `paste` additionally synthesises
the platform paste shortcut into the frontmost app — Cmd+V on macOS
(via `CGEventPost`, or `CGEventPostToPid` when macOS 27.3 or later allows
Nagori for chosen apps only) or Ctrl+V on Windows (via `SendInput`).
Success means the shortcut was sent; the OS does not report whether the
app received it.

### `nagori clear (--all | --older-than-days N)`

Delete unpinned entries — the row and its representations, blobs, embeddings,
and search index all go, via cascade. One scope flag is required: `--all`
deletes every unpinned entry, while `--older-than-days N` deletes only
unpinned entries created before that cutoff. A bare `nagori clear` with no
flag is rejected at parse time so the command can't wipe history by
accident.

`N` runs from 1 to 3650 (~10 years), the same window
`history_retention_days` accepts, and is checked at parse time. `0` is
outside it on purpose: it would mean every entry, which is what `--all`
says explicitly. Anything out of range exits 2 naming the range.

With a running instance to talk to, `--all` shares the desktop's *Clear
history*: it returns as soon as the entries are out of every view (a large
history would otherwise block the command for minutes) and that instance
reclaims the rows in the background, so an open palette reflects the clear
immediately. Without one, the command opens the store itself and there is no
process left afterwards to run a deferred reclaim, so it hard-deletes inline
and takes as long as that needs; entries deleted earlier but not yet purged go
with it and are part of the reported count. Neither path looks at when an entry
was copied, so one stamped in the future by a clock that was later set back is
deleted too. `--older-than-days` is a direct hard delete on
both paths — the same operation retention performs, with its row count bounded
by the window. Through a running instance it finishes even if the command gives
up waiting. Neither prompts; the confirmation lives on the GUI surfaces.

### `nagori quick <action> <id>`

Run a deterministic on-device quick action against an entry. These never touch a
language model and are always available regardless of the AI provider
configuration. Actions: `format-json`, `extract-tasks`, `redact-secrets`,
`summarize-first-sentence`. `Secret` entries are blocked unless the action is
`redact-secrets`; `Private` entries are redacted first.

### `nagori ai <action> <id> [--to <lang>] [--from <lang>]`

Run a model-backed AI action against an entry, streaming the result by default
(`--no-stream` prints only the final text; `--json` / `--jsonl` select the
output shape). Actions: `summarize`, `translate`, `rewrite`, `format-markdown`,
`extract-tasks`, `explain-code` — all are wired on macOS; on other platforms
they report a capability mismatch since no engine is available. `Secret`
entries are blocked; `Private` entries are redacted before the model sees them.

`translate` requires `--to <lang>` (a BCP-47 / ISO code such as `ja`, `en`, or
`zh-Hans`); `--from <lang>` is optional and the source is auto-detected when
omitted, e.g. `nagori ai translate <id> --to ja`. On-device translation uses the
Apple Translation framework, which needs the desktop app-bundle runtime context,
so the headless CLI path is available but live translation is exercised in the
app.

### `nagori doctor`

Print database / IPC paths, capture and AI flags, and per-platform
permission status (TCC kinds on macOS; Clipboard / Accessibility =
`Granted` and the rest = `Unsupported` on Windows).

When `nagori doctor` successfully connects to a daemon via
`--ipc <endpoint>` (or runs alongside the desktop app's in-process
runtime), three extra health rows are included in the daemon-driven
report:

- `maintenance\t<ok|degraded>\tconsecutive_failures=N[\t<last error>]`
  — retention loop status (cleared on the next successful run).
- `capture\t<state>\tconsecutive_failures=N\tlast_event=<category>\tlast_tick=<time|never>[\theld_since=<time>][\t<last error>][\t<what to do>]`
  — steady-state capture-loop status; the states are listed below.
  `last_tick` is when the loop last finished a look at the clipboard,
  whatever came of it. `consecutive_failures` counts
  adapter / settings-load / storage errors (intentional drops do not
  contribute); `last_event` is the most recent non-success category,
  one of `none`, `adapter`, `settings_load`, `storage`, `policy`,
  `oversized_drop`. The desktop tray shows the same state in its tooltip so
  the CLI and tray never disagree.
- `startup\t<ready|failed|pending>[\t<last error>]` — outcome of the
  capture loop's pre-poll initialisation. `pending` means the host
  process is still loading settings; `failed` means the loop aborted
  before polling (typically a settings-load error) and is the same
  signal the desktop app reads when deciding whether to surface a
  "Nagori is running" notification.
- `ipc\tpanic_count=N\tpanics_last_5m=M\tmax_connections=<N|(unknown)>[\t<last panic>]`
  — `panic_count` is the total IPC handler tasks the accept loop has
  observed to panic over this daemon's lifetime; `panics_last_5m` is how
  many of those landed in the last five minutes (so a current panic loop
  is distinguishable from one stale fluke); `max_connections` is the
  active in-flight handler ceiling (`(unknown)` for a daemon that hasn't
  stamped it yet). The optional trailing field names where the last
  panic happened (`task panicked at <file>:<line>:<column>`) for
  one-glance triage; the panic message itself is never recorded, since it
  could quote clipboard content. A non-zero count is a hint to grep the
  daemon log for the matching location; it does not flip the top-level `ok`
  flag because a single panic does not have the same operational impact
  as a wedged retention loop.

The `capture` states:

| State      | Meaning                                                                                  |
|------------|------------------------------------------------------------------------------------------|
| `starting` | The loop has not finished its first look yet.                                            |
| `running`  | Watching the clipboard. A copy left out on purpose — a password field, the denylist, an app's own "do not record" marker — keeps this state, and so does a quiet clipboard. |
| `paused`   | You switched capture off.                                                                |
| `held`     | A copy is waiting because Nagori could not tell whether a password field has focus. It is recorded once a check succeeds; switch to another app, or copy it again if something else was copied since. If every app does this, turn Nagori off and on under System Settings → Privacy & Security → Accessibility. |
| `failing`  | At least three looks in a row failed; the row ends with the error. Nagori keeps trying, less often. |
| `stalled`  | The loop stopped, or finished no look for a minute longer than planned. Restart Nagori. Time the computer spent asleep does not count. |
| `unknown`  | The report was built from the database alone, with no running instance to ask.             |

`nagori doctor` also prints a thumbnail cache row in both
daemon-driven and direct-DB reports:

- `thumbnails\tused=<bytes>\tcap=<bytes|disabled>` — aggregate
  `entry_thumbnails` footprint versus the
  `max_thumbnail_total_bytes` LRU budget (default 64 MiB; `disabled`
  means the eviction sweep is off and the cache may grow unbounded).
  Thumbnails are derived from the original image payloads and are
  regenerable, so the row is a performance signal — a `used` value
  hovering near `cap` combined with sluggish image previews suggests
  raising the budget. If the footprint read fails, `used` falls back
  to `(unknown)`.

The local fallback (no daemon available — runs directly against the
SQLite store) prints settings / paths / permissions and that
`thumbnails` row; the maintenance / capture / startup health rows
require a daemon process to report on.

### `nagori capabilities`

Print the host adapter's static capability matrix — what nagori can
do on this OS given the right permissions and tools — for each of
clipboard capture / copy-back / auto-paste / global hotkey /
frontmost-app / permission UI / updater. Rows use one of `available`,
`experimental`, `unsupported`, `requires_permission`, or
`requires_external_tool`; pair with `nagori doctor` to see the live
permission and tool state.

Works against a running daemon when `--ipc <endpoint>` is set (the
daemon returns the same matrix as a local probe, since the report is
static and wired in at startup), and falls back to a local probe
otherwise.

### `nagori daemon run [--capture-interval-ms N] [--maintenance-interval-min N] [--ipc-max-connections N]`

Boot the daemon. Holds the SQLite handle, runs the capture loop, and serves
the IPC endpoint (Unix socket on macOS / Linux, named pipe on Windows).
Available on macOS, Windows, and Linux; other platforms exit with
"daemon run is only available on macOS, Windows, and Linux in this build".

`--capture-interval-ms` accepts `1`–`3600000` (default `500`) and
`--maintenance-interval-min` accepts `1`–`525600` (default `30`); `0` is
rejected at parse time so neither loop can be spun into a busy loop.

`--ipc-max-connections` caps concurrent IPC handlers and accepts `1`–`4096`
(default `32`). `0` would deadlock every connection, and a count past the
ceiling reaches the accept loop's semaphore, which refuses to be built that
large — so both ends are rejected at parse time rather than at startup.
`nagori --ipc <endpoint> doctor` reports the count in effect as
`max_connections` in its `ipc` row (JSON: `ipc.max_concurrent_connections`);
see [`nagori doctor`](#nagori-doctor).

### `nagori daemon stop`

Send a shutdown request via IPC. Requires `--ipc <endpoint>`.

The request stops whichever process serves the endpoint: a headless
daemon exits, and a running desktop app quits as if Quit were chosen
from the tray. Both honour `clear_on_quit` on the way out.

### `nagori daemon status`

Report status for the store the command can see. Without `--ipc` /
`--auto-ipc` the command reads the local DB directly and **does not
probe a daemon** — the output is prefixed `local (daemon not probed)`
(JSON: `"source": "local", "daemon_probed": false`) so a dead daemon is
never reported as healthy. With `--ipc <endpoint>` (or `--auto-ipc` when
the endpoint is reachable) the running instance itself answers
(JSON: `"source": "daemon"`). The first line is its verdict and version,
followed by the `capture` and `maintenance` rows of
[`nagori doctor`](#nagori-doctor); JSON carries the verdict as `status` and
the rows as `capture` and `maintenance`. The verdict also sets the exit code,
so a script can branch on it without parsing:

| Verdict     | Exit code | When                                                              |
|-------------|-----------|-------------------------------------------------------------------|
| `ok`        | `0`       | Capture is `running`, `starting`, or `paused`, and retention works |
| `degraded`  | `3`       | Capture is `held` or `failing`, or retention keeps failing         |
| `unhealthy` | `9`       | Capture is `stalled`                                              |

An instance that answers with an error exits with the code of that error, and
so does one that cannot be reached through `--ipc`; `--auto-ipc` reads the
local DB when nothing answers. `nagori doctor` reports the same states but
always exits `0` once it has a report to print.

## Exit codes

The CLI returns the following exit codes. Codes `2`, `4`, `5`, `6`, `7`,
and `8` map onto the typed `AppError` variants returned from the
`nagori-core` services. Any error that cannot be classified as a typed
`AppError` is treated as an internal failure and also returns `8`. Codes `3`
and `9` carry the verdict of
[`nagori daemon status`](#nagori-daemon-status) and of no other command.

| Code | Meaning            | Underlying `AppError`                                |
|------|--------------------|------------------------------------------------------|
| 0    | Success            | —                                                    |
| 2    | Invalid input      | `InvalidInput`                                       |
| 3    | Degraded           | — (`daemon status` only)                             |
| 4    | Not found          | `NotFound`                                           |
| 5    | Policy violation   | `Policy`                                             |
| 6    | Permission denied  | `Permission`                                         |
| 7    | Unsupported        | `Unsupported` (e.g. unsupported `SearchMode`, or a running instance that speaks another IPC protocol version) |
| 8    | Internal error     | `Storage`, `Search`, `Platform`, `Ai`, `Configuration`, or any unclassified error |
| 9    | Unhealthy          | — (`daemon status` only)                             |
