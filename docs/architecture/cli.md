# CLI and health reports

How the CLI reaches the store, the health snapshots behind `nagori doctor`, and how the binary ships. The command reference is in [`docs/cli.md`](../cli.md).

`nagori-cli` should stay **thin**: argument parsing, output formatting,
and a choice between IPC client and direct DB access. Capture, search,
and AI logic stay in `nagori-daemon` / `nagori-core`.

**Modes.**

- `--ipc <socket>` — talk to a running daemon.
- `--auto-ipc` — probe the default socket and fall back to direct DB
  access when the daemon is not running.
- `--db <path>` — repair / offline mode. Bypasses the daemon and
  cannot invalidate its in-memory search cache; documented as such.

**Output formats.**

- Plain text (default) for humans.
- `--json` — single document per command.
- `--jsonl` — one record per line for streaming and agent pipelines.
- CLI surface stays English-only on purpose (see
  [Internationalization](./i18n.md)).

**Stable exit codes.** `0` success, `2` invalid input, `4` not found,
`5` policy denied, `6` permission denied, `7` unsupported, `8`
internal error; `daemon status` adds `3` degraded and `9` unhealthy. Agents and scripts can branch on these without parsing
text. See [`docs/cli.md`](../cli.md) for the full command list.

**Doctor.** `nagori doctor` prints version, paths, daemon status,
permission states (Accessibility, Input Monitoring, Notifications,
AutoLaunch), and three background-health rows: `maintenance` for the
retention loop, `capture` for the steady-state capture loop, and
`startup` for the capture loop's pre-poll initialisation. The
canonical first step for support tickets.

**Startup health.** `NagoriRuntime::startup_health()` returns a
shared `StartupHealth` snapshot. The host loads persisted settings
once, up front — the daemon in `run_daemon`, the desktop in a single
settings-load coordinator (`state/startup.rs`) — and records either
`record_capture_ready()` on success or `record_capture_failed(reason)`
on the silent-abort path that used to leave the user staring at a
"Clipboard history is ready." notification while capture quietly never
started. On the desktop the coordinator broadcasts the outcome through a
startup gate: the capture loop, the CLI IPC host, and the settings
subscriber each wait on the gate rather than re-reading the store, so
they observe one consistent snapshot and all stay down together if the
load fails (a coordinator that dies before publishing resolves every
waiter to failed, fail-closed). The snapshot is sticky after the first
outcome, so transient re-inits cannot mask the original failure — both
`nagori doctor` and the desktop's gated startup notification read the
same signal.

**Capture health.** `NagoriRuntime::capture_health()` returns a shared
`CaptureHealth` snapshot covering the capture loop's *steady-state*
polling (where `StartupHealth` covers one-shot pre-poll init). It resolves
to one `CaptureState`, which `Health`, `doctor`, `daemon status`, and the
tray tooltip all show, worst first:

| State      | Source                                                       | `degraded` |
|------------|--------------------------------------------------------------|------------|
| `stalled`  | no tick for the planned sleep plus a minute, or never started | yes        |
| `failing`  | `CAPTURE_DEGRADED_THRESHOLD` `record_error` ticks in a row   | yes        |
| `held`     | `record_held`: a copy waits for an Accessibility answer      | yes        |
| `paused`   | `record_paused`: capture is switched off                     | no         |
| `starting` | no tick finished yet                                         | no         |
| `running`  | `record_success`, whatever the tick decided about a copy     | no         |

A held tick is neither a failure nor a success: it adds nothing to the
failure counter and slows nothing down, but leaves `last_success_at` alone.
The fail-closed rule itself is unchanged, and no body or source app goes into
the report. The hold ends with the next tick that decides the clipboard.
Intentional refusals go through `record_drop` with a `Policy` /
`OversizedDrop` category, apart from the failure counter, so a burst of
policy drops cannot mask a real adapter outage.

A loop that hangs or dies posts nothing, so `CaptureHealth::watch` runs next
to its supervisor and counts five-second samples since the last tick. Counting
samples instead of reading a clock is what keeps a machine that slept from
looking stalled on any OS. The loop announces each sleep before it starts, so
a long capture interval or a backoff is not a stall either.

The startup-ready notification body switches to "Nagori is running, but
clipboard capture is currently degraded." instead of falsely claiming
readiness when the state is degraded.

**Distribution.** The `nagori` binary is **not shipped as a separate
download** — it rides inside the desktop bundle as a Tauri
`bundle.externalBin` sidecar so there is a single artifact to install
and version. `scripts/build-cli-sidecar.mjs` (run from
`beforeBuildCommand`) compiles `nagori-cli` for the target triple and
copies it to `apps/desktop/src-tauri/binaries/nagori-<triple>`; Tauri
strips the triple and lands it at `Contents/MacOS/nagori` inside the
`.app`. Because `tauri-build`'s `build.rs` validates `externalBin`
existence on *every* `cargo` compile, the `externalBin` key lives in a
bundle-only `tauri.bundle.conf.json` that is merged via
`tauri build --config` (the `desktop-build` Makefile target and
`release.yaml`) rather than the base `tauri.conf.json` — plain `cargo
check` / CI jobs that never build the sidecar stay green.

Getting that bundled binary onto a user's PATH has two paths. The
Homebrew cask emits a `binary "#{appdir}/Nagori.app/Contents/MacOS/nagori"`
stanza (see `.github/workflows/brew-bump.yaml`) so a cask install links
it automatically. For direct `.dmg` installs — where Finder-launched
apps inherit only launchd's minimal PATH — the desktop exposes an
in-app installer (`commands::install_cli` /
`commands::cli_install_status`, surfaced in **Settings → CLI**) that
symlinks the sidecar into `~/.local/bin` without an admin prompt. The
status command probes the user's *login + interactive* shell PATH (via
`$SHELL -lic`) rather than the GUI process environment, so the UI can
tell the user when `~/.local/bin` still needs adding to PATH.
