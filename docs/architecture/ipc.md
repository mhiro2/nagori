# IPC server

Who serves the endpoint, the locks and the token around it. The wire protocol is in [`docs/ipc.md`](../ipc.md).

**Transport.** Newline-delimited JSON over a per-platform stream
transport: Unix-domain sockets on macOS / Linux, Win32 named pipes on
Windows. The client writes one `IpcEnvelope { version, token, request:
IpcRequest }` line and reads one `IpcResponse` line. `version` is the
wire-protocol version (currently `1`); the daemon refuses a request that
names another one, or none, before it looks at the rest. Defaults:

- **Unix.** Socket at
  `~/Library/Application Support/nagori/nagori.sock` (macOS) or the
  equivalent XDG location on Linux. The bind sets a tight umask so the
  socket inode is born owner-only (`0o700`); the owner-execute bit is
  irrelevant for a socket, and there is no follow-up `chmod` to avoid a
  symlink-follow race in a shared parent.
- **Windows.** Named pipe `\\.\pipe\nagori`. The first instance is
  bound synchronously during daemon startup with
  `ServerOptions::first_pipe_instance(true)` so a second daemon trying
  to publish the same name fails the launch (rather than only logging a
  warn line from a background task). The accept loop then chains fresh
  `NamedPipeServer` instances after each connect, mirroring the Unix
  `accept` semantics. Every instance — first and chained alike — is
  created with an explicit DACL whose single ACE grants only the daemon's
  user (`GENERIC_READ | GENERIC_WRITE`), and `reject_remote_clients(true)`
  closes the UNC/SMB surface, so the pipe ACL and the sibling token file
  act as two independent gates.

**Single-instance & stale-socket handling.** A daemon takes a
process-lifetime advisory lock (`nagori_storage::ProcessLock`, an
`flock(LOCK_EX)` / `LockFileEx` over a `nagori.lock` file) on the
**directory that holds its SQLite store**, acquired *before* it opens
the store (`acquire_data_dir_lock`, called from the CLI's `daemon run`)
and held for its whole run. The desktop shell locks the same directory
in `AppState::try_new_at`, so on **every** platform a second daemon — or
a daemon vs. the desktop app — against the same store refuses to start
rather than co-owning it and double-capturing. (Windows additionally
gets daemon-vs-daemon exclusion from the named pipe's
`first_pipe_instance(true)`, but the store-directory lock is the gate
that also covers the app.) The store lock is the authoritative
single-instance gate for the **store**. Every host — the desktop, the
daemon, and the CLI's direct writes and clear-on-quit recovery — derives
the directory from `nagori_storage::store_lock_dir`, the parent of the
symlink-resolved DB path, so two hosts that reached one store through
different aliases (a symlinked DB file or data directory) still contend
for a single `nagori.lock`.

Binding the IPC endpoint is gated by a *second*, independent
process-lifetime lock keyed on the **endpoint** rather than the store
directory: `ProcessLock::try_acquire_at` over a `<token>.lock` file
(the token path is already derived per endpoint and lives under the
per-user app-data dir, so it is filesystem-backed even where the socket
is a Windows pipe name). `spawn_ipc_server` takes it before binding and
the bound server holds it for its lifetime, releasing it only *after*
shutdown has removed the socket / token files — so the next owner cannot
bind mid-cleanup. Only the endpoint-lock holder may bind, which is what
makes `bind_unix_replacing_stale` sound: `bind_unix` (the conservative
primitive used by `serve_unix` and tests) refuses any pre-existing
socket, while `bind_unix_replacing_stale` reclaims one only when the
socket is **dead** — a crashed predecessor's, or its own after a
supervisor restart. Re-holding the endpoint lock (not a fragile
`connect()` probe, which a dead process can fool) is what proves no live
peer owns it, so the leftover socket is known-stale; this holds even when
the store lock lives in a *different* directory (custom `--db` /
`NAGORI_DB_PATH`). A socket with a *live* listener is still refused
rather than unlinked as defense in depth, so removal never hinges on a
connect failure alone. The kernel drops both locks on process exit —
including a crash — so there is no stale-lock file to clean up.

> **Local storage only.** Both locks rely on the kernel honouring
> `flock` / `LockFileEx`, which holds on local filesystems but is *not*
> guaranteed across hosts (or even across processes on one host) on NFS —
> older `nolock` mounts especially — and some SMB/CIFS configurations.
> Pointing the data directory at a network share is therefore unsupported:
> two owners could both acquire the lock and double-capture. There is no
> portable code-level mitigation.

An auth-token file is written into the daemon's private per-user app-data
directory (`0o700` on Unix). On Unix it is `0600` (created `O_CREAT|O_EXCL`
under a `0o077` umask, then `rename(2)`d into place, so it is never
world-readable for an instant and a planted symlink is replaced rather than
followed); on Windows it lives under `dirs::data_local_dir()/nagori/` with an
explicit DACL granting the current user, `BUILTIN\Administrators`, and
`NT AUTHORITY\SYSTEM` (forced onto every launch via a `CREATE_NEW` temp file
with the descriptor attached plus an atomic `MoveFileExW`, since a plain
`CREATE_ALWAYS` write would truncate but inherit whatever descriptor a prior
launch left behind). On Unix the default endpoint's socket lives in that same
directory (token and socket side by side), while a custom `--ipc` socket can
sit in a world-writable parent — the token stays in the app-data dir rather
than following it there, keeping its symlink / ownership guarantees
independent of where the endpoint lives. (A Windows pipe name has no
filesystem location, so the token directory is always the app-data dir.)
When the user passes `--ipc <custom>` to either the daemon or the CLI, both
sides derive the token filename from the endpoint with one scheme on every
platform: the default endpoint keeps the historic `nagori.token`, while every
other endpoint becomes `<sanitised>-<8 hex>.token` — the endpoint's last
path / pipe segment with filesystem-unsafe characters replaced, plus the
first eight hex characters of `SHA-256(<full endpoint>)`. So `…/dev.sock`
becomes `dev.sock-<8 hex>.token` and `\\.\pipe\nagori-dev` becomes
`nagori-dev-<8 hex>.token`; without the hash, two endpoints whose sanitised
tail collides (e.g. `\\.\pipe\a:b` and `\\.\pipe\a?b`, both reducing to
`a_b`) would race for the same token file. The server rejects envelopes
whose token does not match via constant-time comparison.

Two checks come before the token. On Unix the client compares the peer's
effective uid (`SO_PEERCRED` / `getpeereid`) with its own and sends nothing to
a socket another user serves, since the envelope would hand over the token. The
server reads the envelope's `version` on its own first and refuses anything but
`IPC_PROTOCOL_VERSION` with `unsupported_protocol_version`, so a client from an
incompatible release learns that instead of a parse error about a request this
build does not know. There is no negotiation and no older format to fall back
to. An added field that has a default does not change the version.

`cli_ipc_enabled` is enforced live, not only at daemon startup. The
daemon supervises the IPC server from the settings watch channel: enabling
the toggle binds the endpoint and writes a fresh token, while disabling it
drains the accept loop and removes the socket/token files. The runtime
also rejects non-control IPC requests while the toggle is off; `Health`,
`Doctor`, `Capabilities`, and `Shutdown` remain available to support
diagnostics and orderly exit.

**Hosts.** The IPC server is not daemon-only: the desktop shell runs the
same supervisor (`spawn_cli_ipc_supervisor`) against its in-process
runtime, so the CLI reaches whichever surface currently owns the store —
both serve byte-identical IPC on the same default endpoint, and the
store-directory lock guarantees at most one of them runs per store. One
caveat when `NAGORI_DB_PATH` / `--db` point a process at a non-default
store: the store lock is per store directory while the default endpoint
is one per system, so a custom-store desktop and a default-store daemon
can run concurrently and both want the endpoint. The endpoint-ownership
lock makes that deterministic: whichever binds first owns the endpoint,
the other is refused at the lock and retries with backoff, and when the
owner exits (releasing the lock after its files are cleaned) the waiter
takes over cleanly — a race-free hand-off rather than a `connect()`-probe
contest. Which store the CLI reaches is still "whichever process owns the
endpoint", so to address two instances *intentionally* start the
*daemon* with a custom `--ipc <endpoint>` and point the CLI at it; the
desktop always serves the default endpoint (it is not configurable) and
then owns it uncontended. Because reaching the endpoint does not identify
the store behind it, both hosts report the canonical path of the store
they opened in `Health`, and the CLI checks it before routing a
lock-gated write: a write aimed at a `NAGORI_DB_PATH` store that another
instance serves the endpoint for is refused (pass `--ipc` for the owner of
that store) instead of landing in the wrong history, and an `--auto-ipc`
read in the same situation reads the targeted store locally.

`Shutdown` means "stop the process that serves this endpoint" on both
hosts. The daemon exits; the desktop routes the cancelled runtime into
its normal quit path (the same `ExitRequested` cleanup as tray Quit, so
workers drain, the socket / token files are removed, and `clear_on_quit`
is honoured). A desktop that kept its tray and palette up over a stopped
runtime would look healthy while capturing nothing, so it never stays
running after `nagori daemon stop`.

**Request / response types** (`nagori-ipc::protocol`):

```rust
enum IpcRequest {
    Search, GetEntry, ListRecent, ListPinned,
    AddEntry, CopyEntry, PasteEntry,
    DeleteEntry, PinEntry, Clear,
    RunQuickAction, RunAiAction,
    GetSettings, UpdateSettings,
    Doctor, Health, Capabilities, Shutdown,
}

enum IpcResponse {
    Search, Entry, Entries, Settings,
    AiOutput, Cleared,
    Doctor, Health, Capabilities,
    Ack, Error,
}
```

Permissions are not exposed over IPC; CLI clients query them through
`nagori doctor`, which is a separate request that aggregates version,
paths, daemon status, and `PermissionChecker::check()` output.

**Backpressure & limits.** `MAX_IPC_BYTES` caps per-message size. The
server uses an `accept_loop` over a `bind_unix` listener; each
connection runs on a tokio task and shares the same `NagoriRuntime`.
Beyond the read/write timeouts, the handler itself runs under a
`HANDLER_DEADLINE` backstop and a concurrent peer-disconnect watch: while a
handler runs the read half is watched for EOF, so when a client gives up and
closes (its own request timeout is far shorter than the deadline) the handler
future is dropped — cancelling its in-flight work and freeing the connection
permit, the AI permit, and any pending DB query — instead of finishing a
response no one will read. The deadline only fires for the degenerate case where
the peer neither reads nor closes while a handler is wedged; it is sized above
the longest legitimate handler (a `RunAiAction` bounded by its own absolute
deadline). Because every handler is bounded this way, an accept loop parked on
a saturated permit pool is busy rather than wedged: it keeps refreshing the
liveness timestamp while it waits, so the supervisor's wedge probe does not
abort a healthy server that is serving a long request (e.g. an AI action under
`--ipc-max-connections 1`).

**Error model.** `IpcError` carries a stable `code` (English) plus a
human-readable `message`. The desktop frontend maps `code` to
localized copy; the CLI prints `message` directly.

See [`docs/ipc.md`](../ipc.md) for the full request/response
schema.
