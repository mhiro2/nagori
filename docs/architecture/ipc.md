# IPC server

Who serves the endpoint, and the locks and the token around it. The wire
protocol, the endpoint locations and the error codes are in
[`docs/ipc.md`](../ipc.md).

## Hosts

The desktop app and `nagori daemon run` serve the same IPC through the same
supervisor (`spawn_cli_ipc_supervisor`), so the CLI reaches whichever of them
owns the store. The desktop always serves the default endpoint; the daemon can
take a custom one with `--ipc`.

`cli_ipc_enabled` takes effect while running: switching it off drains the
server and removes the socket and token. A request that is already connected
while the server drains is refused, except for `Health`, `Doctor`,
`Capabilities` and `Shutdown`.

`Shutdown` stops the process on both hosts. The desktop goes through its normal
quit: a tray and palette over a stopped runtime would look healthy while
recording nothing.

## Single-instance & stale-socket handling

Two independent advisory locks (`nagori_storage::ProcessLock`) are held for the
life of a process. The kernel releases them on exit, also after a crash, so
there is no stale lock to clean up.

**The store lock** is on the directory of the database, taken *before* the
store is opened. It keeps a second daemon or app from recording into the same
history, and the CLI takes it for direct writes. Every host gets the directory
from `store_lock_dir`, which resolves symlinks, so two aliases of one store
meet at one lock.

**The endpoint lock** is keyed on the endpoint. Two processes with *different*
stores can run at once and both want the default endpoint; the one that binds
first keeps it and the other retries. The lock also makes it safe to remove a
leftover socket: its holder knows that no live peer owns the file, which a
`connect()` probe could not prove. A socket that still has a listener is
refused anyway. The lock is released only after the socket and token are gone,
so the next owner cannot bind in the middle of the cleanup.

Because reaching the endpoint does not say which store is behind it, `Health`
reports the store's path. The CLI compares it before it sends a write aimed at
`NAGORI_DB_PATH`, and refuses if another store is served.

> **Local storage only.** File locks are not reliable on NFS and some SMB
> mounts, so two owners could both get the lock. A data directory on a network
> share is not supported.

## Access

- **Socket and pipe.** The socket is created owner-only under a tight umask,
  with no `chmod` afterwards, which could follow a planted symlink. The pipe
  has a DACL for the current user, refuses remote clients, and
  `first_pipe_instance(true)` keeps a second process from taking its name.
- **Token.** A new one per launch, compared in constant time. It always lives
  in the private app-data directory, even if a custom socket is in a shared
  one. It is written to a temporary file and renamed into place, so it is never
  readable by others for a moment and a symlink is replaced instead of
  followed.
- **Peer check.** Before it sends the token, the client checks on Unix that the
  server runs as the same user.
- **Version.** The server reads `version` before the token and refuses another
  one, so an old client learns that instead of getting a parse error. There is
  no negotiation. A new field with a default does not change the version.

## Limits

`MAX_IPC_BYTES` caps one message. Each connection carries one request, runs as
one task and takes one of a limited number of permits.

While a handler runs, the server watches the connection for EOF. A client that
gives up ends its handler, which frees the permit and cancels the query or AI
run. `HANDLER_DEADLINE` covers a client that neither reads nor closes; it is
longer than the longest legitimate request. An accept loop that waits for a
permit still reports that it is alive, so the supervisor does not restart a
server that is only busy.

A write that has started outlives a dropped handler, together with what follows
the commit: the cache invalidation, the purge, the settings broadcast and the
palette refresh. The commit cannot be called back, so skipping the rest would
leave the app out of step with the database. Shutdown waits for these writes
before clear on quit.

A clipboard write that has already been handed to the OS outlives a dropped
handler; see [Publish-then-paste
atomicity](./platform.md#publish-then-paste-atomicity).
