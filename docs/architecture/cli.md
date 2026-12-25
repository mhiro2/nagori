# CLI and health reports

How the CLI reaches the store, the health snapshots behind `nagori doctor`, and
how the binary ships. The command reference is in [`docs/cli.md`](../cli.md).

## CLI

`nagori-cli` parses arguments, formats output and chooses between IPC and
direct access to the database. Capture, search and AI logic stay in
`nagori-daemon` and `nagori-core`.

- **Reads** open the database directly. With `--auto-ipc` they ask a running
  instance first and fall back to the database.
- **Writes** follow the store lock. If it is free, the CLI takes it and writes
  directly. If an app or daemon holds it, the write goes to that instance over
  IPC, so its cache stays right and the palette updates. With `--db` a write is
  refused in that case and not redirected.
- Output and exit codes are a contract for scripts and stay English; see
  [Internationalization](./i18n.md).

## Health

**Startup** (`StartupHealth`). The host loads the settings once and records
whether capture could start. On the desktop, capture, the IPC host and the
settings subscriber wait for that one result (`state/startup.rs`), so they see
the same settings and all stay down if loading fails. The first outcome sticks,
so a later retry cannot hide it.

**Capture** (`CaptureHealth`). One state that `Health`, `doctor`, `daemon
status` and the tray all show, worst first:

| State      | Source                                                        | `degraded` |
|------------|---------------------------------------------------------------|------------|
| `stalled`  | no tick for the planned sleep plus a minute, or never started | yes        |
| `failing`  | `CAPTURE_DEGRADED_THRESHOLD` errors in a row                  | yes        |
| `held`     | a copy waits for an Accessibility answer                      | yes        |
| `paused`   | capture is switched off                                       | no         |
| `starting` | no tick finished yet                                          | no         |
| `running`  | a tick finished, whatever it decided about a copy             | no         |

- A copy that was refused on purpose is counted apart from errors
  (`record_drop`), so many policy drops cannot hide a broken adapter.
- A loop that hangs reports nothing, so `CaptureHealth::watch` runs beside it
  and counts five-second samples since the last tick. It counts samples and
  does not read a clock, so a machine that slept does not look stalled. The
  loop announces each sleep, so a long interval does not either.
- The startup notification says so when capture is degraded, and does not claim
  to be ready.

## Distribution

The `nagori` binary ships inside the desktop bundle as a Tauri `externalBin`
sidecar, so there is one thing to install and update.
`scripts/build-cli-sidecar.mjs` builds it.

`tauri-build` checks that an `externalBin` exists on *every* compile. The key
is therefore in `tauri.bundle.conf.json`, which only bundle builds merge in,
and a plain `cargo check` works without the sidecar.

The Homebrew cask links the binary onto the PATH. For a `.dmg` install,
**Settings → CLI** links it into `~/.local/bin` without an admin prompt
(`commands::install_cli`). It checks the PATH of the user's login shell, since
an app started from Finder has only launchd's.
