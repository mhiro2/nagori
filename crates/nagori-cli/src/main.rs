use std::{
    num::NonZeroUsize,
    path::{Path, PathBuf},
    process::ExitCode,
};

use anyhow::{Context, Result};
use clap::{Args, Parser, Subcommand};
use nagori_core::{AiActionId, AppError, MAX_RETENTION_DAYS, QuickActionId};
use nagori_daemon::default_socket_path;
use nagori_ipc::{HealthStatus, IpcClient, IpcRequest, IpcResponse, IpcServerConfig};
use nagori_storage::resolve_db_path;

mod commands;
mod output;

use commands::{Executor, IpcContext, LocalContext, ipc_error_to_anyhow};

#[derive(Debug, Clone, Parser)]
#[command(name = "nagori")]
#[command(about = "Local-first clipboard history CLI")]
struct Cli {
    /// Operate directly on this DB file (repair / offline mode). Reads are
    /// always allowed; write commands take the single-instance lock first
    /// and are refused while a desktop app or daemon owns the DB.
    #[arg(long, global = true)]
    db: Option<PathBuf>,
    /// Path to the IPC endpoint of a running desktop app or daemon
    /// (Unix socket / Windows named pipe). Forces IPC: the command fails
    /// when the endpoint is unreachable.
    #[arg(long, global = true)]
    ipc: Option<PathBuf>,
    /// For read commands: try the default IPC endpoint first and fall back
    /// to reading the local DB when unreachable. Write commands route
    /// automatically (direct write when no instance is running, IPC
    /// otherwise), so the flag only changes reads.
    #[arg(long, global = true)]
    auto_ipc: bool,
    /// Pretty JSON output (single payload).
    #[arg(long, global = true)]
    json: bool,
    /// JSON Lines output (one record per line). Conflicts with --json.
    #[arg(long, global = true, conflicts_with = "json")]
    jsonl: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Clone, Subcommand)]
enum Command {
    List(ListArgs),
    Search(SearchArgs),
    Get(GetArgs),
    Add(AddArgs),
    Delete(IdArgs),
    Pin(IdArgs),
    Unpin(IdArgs),
    Copy(IdArgs),
    Paste(IdArgs),
    Clear(ClearArgs),
    /// Run a deterministic on-device quick action against an entry.
    Quick(QuickArgs),
    /// Run a model-backed AI action against an entry (streams by default).
    Ai(AiArgs),
    Doctor,
    /// Print the host adapter's capability matrix (clipboard / paste /
    /// hotkey / etc.) — what nagori can do on this OS *given the right
    /// permissions and tools*. Pair with `nagori doctor` to see the
    /// live permission/tool state.
    Capabilities,
    Daemon(DaemonArgs),
}

#[derive(Debug, Clone, Args)]
struct ListArgs {
    /// Maximum number of recent entries to show. Must be at least 1 — `0`
    /// would print nothing. Has no effect together with `--pinned`, which
    /// always returns the full pinned set.
    #[arg(long, default_value_t = 20, value_parser = clap::builder::RangedU64ValueParser::<usize>::new().range(1..))]
    limit: usize,
    /// List the full set of pinned entries instead of recent ones. `--limit`
    /// does not apply to this listing.
    #[arg(long)]
    pinned: bool,
    /// Include full text for Private/Secret entries.
    #[arg(long)]
    include_sensitive: bool,
}

#[derive(Debug, Clone, Args)]
struct SearchArgs {
    query: String,
    /// Maximum number of results to return. Must be between 1 and 200 — `0`
    /// would print nothing, and the search service caps results at 200, so a
    /// larger value is rejected here rather than silently clamped.
    #[arg(long, default_value_t = 50, value_parser = clap::builder::RangedU64ValueParser::<usize>::new().range(1..=nagori_core::MAX_RESULT_LIMIT as u64))]
    limit: usize,
}

#[derive(Debug, Clone, Args)]
struct GetArgs {
    id: String,
    #[arg(long)]
    include_sensitive: bool,
}

#[derive(Debug, Clone, Args)]
struct AddArgs {
    #[arg(long, conflicts_with = "stdin")]
    text: Option<String>,
    #[arg(long)]
    stdin: bool,
}

#[derive(Debug, Clone, Args)]
struct IdArgs {
    id: String,
}

#[derive(Debug, Clone, Args)]
#[command(group = clap::ArgGroup::new("clear_scope").required(true).args(&["older_than_days", "all"]))]
struct ClearArgs {
    /// Delete unpinned entries older than this many days (1-3650).
    ///
    /// `clap` enforces the range at parse time so an out-of-range window is
    /// a usage error naming the bound, not a failure from inside the
    /// command. `0` is excluded deliberately: it would mean every entry,
    /// which is `--all`'s job.
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..=i64::from(MAX_RETENTION_DAYS)))]
    older_than_days: Option<u32>,
    /// Wipe every unpinned entry. Required when no time window is given.
    #[arg(long)]
    all: bool,
}

#[derive(Debug, Clone, Args)]
struct QuickArgs {
    action: QuickActionId,
    id: String,
}

#[derive(Debug, Clone, Args)]
struct AiArgs {
    action: AiActionId,
    id: String,
    /// Target language for `translate` (BCP-47 / ISO code, e.g. `ja`, `en`,
    /// `zh-Hans`). Required for `translate`; ignored by other actions.
    #[arg(long)]
    to: Option<String>,
    /// Source language for `translate`; auto-detected from the input when
    /// omitted.
    #[arg(long)]
    from: Option<String>,
    /// Print only the final result instead of streaming as it is generated.
    /// Streaming (the default) emits JSON Lines under `--json`/`--jsonl`, or
    /// plain text to stdout otherwise.
    #[arg(long)]
    no_stream: bool,
}

#[derive(Debug, Clone, Args)]
struct DaemonArgs {
    #[command(subcommand)]
    command: DaemonCommand,
}

#[derive(Debug, Clone, Subcommand)]
enum DaemonCommand {
    Status,
    Run(DaemonRunArgs),
    Stop,
}

#[derive(Debug, Clone, Args)]
struct DaemonRunArgs {
    /// Clipboard poll interval. Must be non-zero — `0` would spin the
    /// capture loop into a busy loop — and is capped at one hour so a
    /// fat-fingered value can't silently disable capture for days.
    #[arg(long, default_value_t = 500, value_parser = clap::value_parser!(u64).range(1..=3_600_000))]
    capture_interval_ms: u64,
    /// Maintenance sweep interval in minutes. Non-zero (a `0` interval
    /// busy-loops the maintenance task) and capped well below the point
    /// where `* 60` would overflow the seconds `Duration`.
    #[arg(long, default_value_t = 30, value_parser = clap::value_parser!(u64).range(1..=525_600))]
    maintenance_interval_min: u64,
    /// Cap on concurrent IPC handlers. Defaults to the IPC crate's
    /// built-in ceiling; tune down in regression tests or up when the
    /// daemon serves many automated probes simultaneously. Bounded to
    /// `1..=4096` at parse time: `0` would deadlock every connection, and a
    /// value past the ceiling used to panic the accept loop's semaphore
    /// before the daemon served anything.
    #[arg(long, value_parser = parse_ipc_max_connections)]
    ipc_max_connections: Option<NonZeroUsize>,
}

/// Parse `--ipc-max-connections` against the range the accept loop can
/// actually run with.
///
/// `clap`'s numeric `range` needs an `i64`, which cannot express a `usize`
/// bound on every target, so the check is spelled out here instead.
fn parse_ipc_max_connections(raw: &str) -> Result<NonZeroUsize, String> {
    let value: usize = raw
        .parse()
        .map_err(|_| format!("`{raw}` is not a number of connections"))?;
    let max = IpcServerConfig::MAX_CONCURRENT_CONNECTIONS;
    NonZeroUsize::new(value)
        .filter(|value| value.get() <= max)
        .ok_or_else(|| format!("must be between 1 and {max}"))
}

#[tokio::main]
async fn main() -> ExitCode {
    nagori_core::panic_report::install_hook();
    let cli = Cli::parse();
    match dispatch(cli).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            // `{:#}` renders the whole cause chain, so a context hint added
            // on the way up never hides the error underneath it.
            eprintln!("error: {err:#}");
            ExitCode::from(exit_code_for(&err))
        }
    }
}

/// Decide *where* the command runs — the daemon bootstrap, a forced IPC
/// endpoint, the instance-lock-gated write routing, or the local store —
/// then hand off to [`commands::run_cli`]. This function owns routing and
/// lock acquisition only; the per-command behaviour lives in `commands/`.
async fn dispatch(cli: Cli) -> Result<()> {
    if let Command::Daemon(DaemonArgs {
        command: DaemonCommand::Run(args),
    }) = cli.command
    {
        init_tracing();
        return commands::daemon::run_server(cli.db, cli.ipc, args).await;
    }
    if let Some(socket) = cli.ipc.clone() {
        return run_over_ipc(cli, &socket).await;
    }
    let writes = is_write_command(&cli.command);
    if writes && cli.db.is_none() {
        // Route the write by the single-instance lock, decided once:
        // acquiring it proves nothing owns the store (a direct write
        // cannot desync anyone), failing it proves an owner exists (so
        // the write must go through its IPC endpoint). Probing the
        // endpoint first would leave a gap between the health check and
        // the command's own connection in which the owner can exit.
        let db_path = default_db_path();
        if let Some(lock) = try_acquire_direct_write_lock(&db_path)? {
            init_tracing();
            tracing::warn!(
                "ipc_fallback_to_local_db reason=no_running_instance mode=write-fallback"
            );
            let _write_lock = lock;
            return run_locally(cli, true).await;
        }
        let executor = connect_to_store_owner(&default_socket_path(), &db_path).await?;
        return run_write_on_owner(cli, &executor).await;
    }
    // `--auto-ipc` only changes *reads* (see the flag's help): non-read
    // commands ignore it and route exactly as they would without it. Gating
    // the whole IPC attempt on the read predicate keeps that contract — and
    // guarantees the fallback below only ever re-runs an idempotent read,
    // never an action like `ai` (which may create an entry) or a control
    // command like `daemon stop` (whose success closes the connection).
    if cli.db.is_none() && cli.auto_ipc && can_fall_back_to_local_read(&cli.command) {
        let candidate = default_socket_path();
        let probe = match nagori_ipc::token_path_for_endpoint(&candidate)
            .and_then(|token_path| nagori_ipc::read_token_file(&token_path))
        {
            Ok(token) => {
                IpcClient::new(candidate.to_string_lossy().as_ref(), token)
                    .send(IpcRequest::Health)
                    .await
            }
            Err(err) => Err(err),
        };
        if let Some(err) = refused_status(&cli.command, &probe) {
            return Err(err);
        }
        // A reachable endpoint may still belong to an instance holding a
        // different store than the `NAGORI_DB_PATH` one this read targets
        // (every instance shares the default endpoint); read that store
        // locally instead of answering from the wrong history.
        let (reachable, other_store) = match &probe {
            Ok(IpcResponse::Health(health)) => (
                true,
                !holds_store(health, &resolve_db_path(&default_db_path())),
            ),
            _ => (false, false),
        };
        if reachable && !other_store {
            // The probe succeeded, but the owner can still exit in the window
            // between it and the command's own connection (a probe→connect
            // TOCTOU). If that race makes the endpoint unreachable mid-flight,
            // fall through to the local read below instead of failing the
            // command. A *logical* error from a reachable daemon (NotFound, …)
            // is surfaced as-is, never masked by a silent local re-run.
            match run_over_ipc(cli.clone(), &candidate).await {
                Ok(()) => return Ok(()),
                Err(err) if is_ipc_transport_error(&err) => {
                    init_tracing();
                    tracing::warn!(
                        socket = %candidate.display(),
                        "ipc_fallback_to_local_db reason=owner_exited_after_probe mode=local-fallback"
                    );
                }
                Err(err) => return Err(err),
            }
        } else if other_store {
            init_tracing();
            tracing::warn!(
                socket = %candidate.display(),
                "ipc_fallback_to_local_db reason=owner_holds_another_store mode=local-fallback"
            );
        } else {
            // The endpoint had no readable token, failed the health probe, or
            // refused it. Reads fall back to opening the SQLite file directly —
            // safe against a concurrent owner, but any cache invalidation
            // we'd normally trigger via IPC isn't delivered. Surface the
            // fallback at warn! (stderr) so a user debugging stale results
            // sees the mismatch instead of having to bisect why their query
            // lags.
            init_tracing();
            tracing::warn!(
                socket = %candidate.display(),
                "ipc_fallback_to_local_db reason=endpoint_unreachable mode=local-fallback"
            );
        }
    }
    // Explicit `--db` writes are gated on the same lock; a held lock means
    // a running instance owns that store and the write must not bypass it.
    let write_lock = if writes {
        let db_path = cli.db.clone().unwrap_or_else(default_db_path);
        match try_acquire_direct_write_lock(&db_path)? {
            Some(lock) => Some(lock),
            None => anyhow::bail!(
                "a running nagori (desktop app or daemon) owns {}. Write through it \
                 instead (drop --db), or quit it before writing to the DB directly.",
                db_path.display()
            ),
        }
    } else {
        None
    };
    // Held (when taken) until the command finishes.
    let holds_store_lock = write_lock.is_some();
    let result = run_locally(cli, holds_store_lock).await;
    drop(write_lock);
    result
}

/// Connect to the endpoint of the instance that holds the store lock and
/// confirm it answers before a write is sent to it.
///
/// The "endpoint unreachable" hint is attached to this probe only: once the
/// owner has answered, a failure of the write itself (`NotFound`, a policy
/// refusal, …) is the daemon's own verdict and must reach the user — and
/// `exit_code_for` — as-is instead of being relabelled as a connection
/// problem.
///
/// Reaching the endpoint does not prove the instance behind it holds
/// `db_path`: every instance serves the same default endpoint, while the
/// lock only says *some* instance owns the store's directory. A write aimed
/// at a `NAGORI_DB_PATH` store (a `clear --all` included) would otherwise land
/// in whatever store the default-endpoint instance holds, so the store it
/// reports must match before anything is sent.
const OWNER_UNREACHABLE_HINT: &str = "a running nagori owns the store but its IPC endpoint \
     was unreachable. Enable Settings → CLI (cli_ipc_enabled) in the desktop app or start \
     `nagori daemon run`, or quit the running instance to write to the DB directly.";

async fn connect_to_store_owner(socket_path: &Path, db_path: &Path) -> Result<Executor> {
    let context = IpcContext::connect(socket_path).context(OWNER_UNREACHABLE_HINT)?;
    let health = match context.client.send(IpcRequest::Health).await {
        Ok(IpcResponse::Health(health)) => health,
        Ok(IpcResponse::Error(err)) => return Err(ipc_error_to_anyhow(&err)),
        Ok(_) => anyhow::bail!("unexpected ipc response to the health probe"),
        // Reached, but not run by this user: starting or enabling a server
        // would not help.
        Err(err @ AppError::Permission(_)) => return Err(err.into()),
        Err(err) => return Err(err).context(OWNER_UNREACHABLE_HINT),
    };
    let target = resolve_db_path(db_path);
    if health.db_path.is_empty() {
        anyhow::bail!(
            "a running nagori owns {} but the instance on {} does not report which \
             store it holds, so the write was not sent. Update the running nagori, \
             or quit it to write to the DB directly.",
            target.display(),
            socket_path.display(),
        );
    }
    if !holds_store(&health, &target) {
        anyhow::bail!(
            "a running nagori owns {} but the instance on {} holds {}. Pass \
             --ipc <endpoint> of the instance that owns {}, or quit it to write \
             to the DB directly.",
            target.display(),
            socket_path.display(),
            health.db_path,
            target.display(),
        );
    }
    Ok(Executor::Ipc(context))
}

/// Run a write on the owner [`connect_to_store_owner`] reached.
async fn run_write_on_owner(cli: Cli, executor: &Executor) -> Result<()> {
    match commands::run_cli(cli, executor).await {
        // The owner can exit between the probe and the write's own
        // connection. A transport failure alone can't say which happened
        // — a reachable daemon also reports `platform_error` for, e.g., a
        // failed paste — so ask again: only an owner that no longer
        // answers gets the recovery hint.
        Err(err) if is_ipc_transport_error(&err) && !owner_answers(executor).await => {
            Err(err.context(OWNER_UNREACHABLE_HINT))
        }
        outcome => outcome,
    }
}

/// Whether the owner behind `executor` still answers a health probe.
async fn owner_answers(executor: &Executor) -> bool {
    let Executor::Ipc(context) = executor else {
        return false;
    };
    matches!(
        context.client.send(IpcRequest::Health).await,
        Ok(IpcResponse::Health(_))
    )
}

/// Whether the instance that answered `health` holds the store at `target`
/// (an already [`resolve_db_path`]-resolved path). An instance that does not
/// report its store fails the check: without the path there is no telling
/// which store a write would land in.
///
/// Matching canonical paths is the common case. Where the filesystem can
/// spell one file several ways — a case-insensitive volume, a hard link — the
/// two paths are also compared by file identity, so the right store is never
/// refused over its spelling. A path the report could not carry losslessly
/// (non-UTF-8) matches neither way and fails closed.
fn holds_store(health: &nagori_ipc::HealthResponse, target: &Path) -> bool {
    if health.db_path.is_empty() {
        return false;
    }
    let reported = Path::new(&health.db_path);
    reported == target || is_same_file(reported, target)
}

#[cfg(unix)]
fn is_same_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
        _ => false,
    }
}

// `canonicalize` on Windows resolves through the file handle and returns the
// on-disk spelling, so the path comparison above already covers case; std
// exposes no stable file id to compare beyond that.
#[cfg(not(unix))]
fn is_same_file(_a: &Path, _b: &Path) -> bool {
    false
}

async fn run_over_ipc(cli: Cli, socket_path: &Path) -> Result<()> {
    let executor = Executor::Ipc(IpcContext::connect(socket_path)?);
    commands::run_cli(cli, &executor).await
}

/// Run `cli` against the local store. `holds_store_lock` says whether this
/// process already took the single-instance lock for a write; a read leaves
/// it untaken, and the store opener takes it itself when it has to finish a
/// pending clear-on-quit purge.
async fn run_locally(cli: Cli, holds_store_lock: bool) -> Result<()> {
    let db_path = cli.db.clone().unwrap_or_else(default_db_path);
    let executor = Executor::Local(LocalContext {
        db_path,
        holds_store_lock,
    });
    commands::run_cli(cli, &executor).await
}

/// Try to take the single-instance lock over the DB's directory before a
/// direct write — the same `nagori.lock` the desktop shell and the daemon
/// hold for their lifetime, so all three surfaces contend for one gate. A
/// held lock means writing here would land in `SQLite` without ever
/// invalidating the owner's search cache or refreshing its palette.
///
/// The lock directory comes from `nagori_storage::store_lock_dir`, the same
/// symlink-resolved derivation the desktop and the daemon use: locking the
/// lexical parent would let an alias (`--db` through a file or directory
/// symlink) acquire a different `nagori.lock` than the owner of the real
/// directory and bypass the gate.
pub(crate) fn try_acquire_direct_write_lock(
    db_path: &Path,
) -> Result<Option<nagori_storage::ProcessLock>> {
    let lexical_parent = match db_path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    nagori_storage::ensure_private_directory(lexical_parent)
        .with_context(|| format!("failed to create {}", lexical_parent.display()))?;
    Ok(nagori_storage::ProcessLock::try_acquire(
        &nagori_storage::store_lock_dir(db_path),
    )?)
}

const fn is_write_command(cmd: &Command) -> bool {
    // `Quick` / `Ai` only read the target entry and never mutate the store, so
    // they're not write commands — and `Ai` in particular runs its engine
    // in-process so it can stream, rather than routing to the daemon.
    matches!(
        cmd,
        Command::Add(_)
            | Command::Delete(_)
            | Command::Pin(_)
            | Command::Unpin(_)
            | Command::Copy(_)
            | Command::Paste(_)
            | Command::Clear(_)
    )
}

/// Whether a command is a pure, side-effect-free read that `--auto-ipc` may
/// route to the daemon and, on an unreachable endpoint, re-run against the
/// local store.
///
/// This gates the whole `--auto-ipc` IPC attempt, honouring the flag's
/// contract that it "only changes reads": non-read commands ignore it and run
/// exactly as they would without it. It also keeps the local fallback safe —
/// `ai` may create an entry (its `Done` carries a `created_entry`) and is
/// expensive, so a re-run could double the work while the daemon is still
/// generating; `quick` is an action rather than a read; `daemon stop` is a
/// control command whose very success closes the connection. The write
/// commands never reach this path (they route by the instance lock).
const fn can_fall_back_to_local_read(cmd: &Command) -> bool {
    matches!(
        cmd,
        Command::List(_)
            | Command::Search(_)
            | Command::Get(_)
            | Command::Doctor
            | Command::Capabilities
            | Command::Daemon(DaemonArgs {
                command: DaemonCommand::Status,
            })
    )
}

/// The error to end `daemon status` with when something serves the endpoint
/// but refused the health probe, or is not run by this user.
///
/// The other reads ask about the history, which the local store answers just
/// as well. This one asks about the daemon, so reading the store instead would
/// report success for a daemon that turned the question down.
fn refused_status(
    cmd: &Command,
    probe: &nagori_core::Result<IpcResponse>,
) -> Option<anyhow::Error> {
    if !matches!(
        cmd,
        Command::Daemon(DaemonArgs {
            command: DaemonCommand::Status,
        })
    ) {
        return None;
    }
    match probe {
        Ok(IpcResponse::Error(err)) => Some(ipc_error_to_anyhow(err)),
        Err(AppError::Permission(reason)) => Some(AppError::Permission(reason.clone()).into()),
        _ => None,
    }
}

/// Whether a `run_over_ipc` failure means the endpoint became unreachable —
/// the owner exited in the probe→connect window, or the socket/token vanished
/// — as opposed to a logical error the daemon returned (`NotFound`, `Policy`, …).
///
/// Transport failures surface as [`AppError::Platform`]: the client's connect
/// / connect-timeout / request-timeout paths raise it, and
/// [`IpcContext::connect`](commands::IpcContext) maps a vanished token file to
/// it too. Combined with [`can_fall_back_to_local_read`], the only commands
/// this gates are pure reads — which never produce a daemon-side
/// `platform_error` — so an `AppError::Platform` here always means the
/// exchange failed at the transport, not a logical error worth surfacing.
/// Re-running such a read locally is idempotent, so even a post-connect
/// transport failure (a slow/wedged daemon hitting the request timeout) safely
/// degrades to the authoritative on-disk read the `--auto-ipc` contract
/// promises.
fn is_ipc_transport_error(err: &anyhow::Error) -> bool {
    matches!(err.downcast_ref::<AppError>(), Some(AppError::Platform(_)))
}

fn exit_code_for(err: &anyhow::Error) -> u8 {
    if let Some(unhealthy) = err.downcast_ref::<commands::daemon::NotHealthy>() {
        return match unhealthy.status {
            HealthStatus::Ok => 0,
            HealthStatus::Degraded => 3,
            HealthStatus::Unhealthy => 9,
        };
    }
    if let Some(app) = err.downcast_ref::<AppError>() {
        return match app {
            AppError::NotFound => 4,
            AppError::Policy(_) => 5,
            AppError::InvalidInput(_) => 2,
            AppError::Permission(_) => 6,
            AppError::Unsupported(_) => 7,
            AppError::Storage { .. }
            | AppError::Search { .. }
            | AppError::Platform(_)
            | AppError::Ai(_)
            | AppError::Paste { .. }
            | AppError::Conflict(_)
            | AppError::EntriesChanged
            | AppError::Configuration(_) => 8,
        };
    }
    // No `AppError` reached us. The previous behaviour substring-matched
    // the rendered message (`"not found"`, `"policy"`, `"invalid"`) for
    // a best-effort classification, but that drifted as soon as anyhow
    // contextualised the chain — `with_context("failed to open …")`
    // hid `"NotFound"` underneath the wrapper, dumping us into the
    // generic 1 bucket. Anything that hasn't already been promoted into
    // `AppError` (IPC-level translations now go through
    // `ipc_error_to_anyhow`) is by definition an internal failure: a
    // serialiser bug, an unexpected IPC variant, missing config files,
    // etc. Map those to 8 (internal error) so the exit code is stable
    // regardless of how the message string evolves.
    8
}

fn init_tracing() {
    use tracing_subscriber::EnvFilter;
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,nagori=debug"));
    // `try_init` (instead of `init`) so callers in different branches
    // (daemon path vs. IPC-fallback warn) can both invoke this without
    // panicking on a double-set global subscriber.
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .try_init();
}

#[derive(Debug, Clone, Copy)]
enum OutputFormat {
    Text,
    Json,
    Jsonl,
}

impl OutputFormat {
    const fn from(json: bool, jsonl: bool) -> Self {
        match (json, jsonl) {
            (_, true) => Self::Jsonl,
            (true, _) => Self::Json,
            _ => Self::Text,
        }
    }

    const fn is_json(self) -> bool {
        matches!(self, Self::Json | Self::Jsonl)
    }
}

/// Environment variable that overrides the default DB path resolution.
///
/// Mirrors the desktop shell's startup-error recovery hint
/// (`apps/desktop/src-tauri/src/state/mod.rs::annotate_startup_error`): if
/// the platform-default directory is unwritable the user can redirect
/// nagori to a path they control. Honoured here so the CLI and desktop
/// processes line up on the same store when both consult the variable.
const NAGORI_DB_PATH_ENV: &str = "NAGORI_DB_PATH";

fn default_db_path() -> PathBuf {
    resolve_default_db_path(std::env::var_os(NAGORI_DB_PATH_ENV), dirs::data_local_dir())
}

/// Pure path-resolution helper so unit tests don't have to mutate the
/// process environment (which is `unsafe` and races with parallel tests).
fn resolve_default_db_path(
    override_env: Option<std::ffi::OsString>,
    data_local_dir: Option<PathBuf>,
) -> PathBuf {
    if let Some(value) = override_env
        && !value.is_empty()
    {
        return PathBuf::from(value);
    }
    data_local_dir
        .unwrap_or_else(|| PathBuf::from("."))
        .join("nagori")
        .join("nagori.sqlite")
}

#[cfg(test)]
mod tests {
    use anyhow::anyhow;

    use super::*;

    #[test]
    fn fallback_is_limited_to_pure_reads() {
        // Under `--auto-ipc`, only pure reads may re-run against the local
        // store on an IPC transport failure. Actions (`ai` can create an
        // entry; `quick` is a transform) and the `daemon stop` control command
        // must surface the IPC error instead of being silently re-run — else a
        // successful `daemon stop` whose response drops would report exit 2,
        // and an `ai` timeout would double-execute the generation.
        let cmd = |args: &[&str]| Cli::try_parse_from(args).expect("parse").command;
        for read in [
            vec!["nagori", "list"],
            vec!["nagori", "search", "q"],
            vec!["nagori", "get", "id"],
            vec!["nagori", "doctor"],
            vec!["nagori", "capabilities"],
            vec!["nagori", "daemon", "status"],
        ] {
            assert!(
                can_fall_back_to_local_read(&cmd(&read)),
                "{read:?} should be local-fallback eligible"
            );
        }
        for non_read in [
            vec!["nagori", "ai", "summarize", "id"],
            vec!["nagori", "quick", "format-json", "id"],
            vec!["nagori", "daemon", "stop"],
        ] {
            assert!(
                !can_fall_back_to_local_read(&cmd(&non_read)),
                "{non_read:?} must surface the IPC error, not fall back"
            );
        }
    }
    /// Serve `handler` on a Unix socket under `dir`, with the auth token
    /// written where [`IpcContext::connect`] looks for it.
    #[cfg(unix)]
    fn spawn_stub_owner<F, Fut>(dir: &Path, handler: F) -> (PathBuf, tokio::task::JoinHandle<()>)
    where
        F: Fn(IpcRequest) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = IpcResponse> + Send + 'static,
    {
        let socket = dir.join("owner.sock");
        let token = nagori_ipc::AuthToken::generate().expect("token should generate");
        let token_path = nagori_ipc::token_path_for_endpoint(&socket).expect("token path");
        nagori_ipc::write_token_file(&token_path, &token).expect("token file");
        let listener = nagori_ipc::bind_unix(&socket).expect("bind");
        let owner = tokio::spawn(async move {
            let _ = nagori_ipc::accept_loop(listener, token, handler).await;
        });
        (socket, owner)
    }

    #[cfg(unix)]
    fn stub_health(db_path: &Path) -> IpcResponse {
        IpcResponse::Health(nagori_ipc::HealthResponse {
            ok: true,
            version: "test".to_owned(),
            db_path: db_path.display().to_string(),
            maintenance: nagori_ipc::MaintenanceHealthReport::default(),
            capture: nagori_ipc::CaptureHealthReport::default(),
            ipc: nagori_ipc::IpcHealthReport::default(),
        })
    }

    /// Run `daemon status` against an owner answering with `response`.
    #[cfg(unix)]
    async fn daemon_status_against(response: IpcResponse) -> Result<()> {
        let dir = tempfile::tempdir().expect("tempdir");
        let (socket, _owner) = spawn_stub_owner(dir.path(), move |_request| {
            let response = response.clone();
            async move { response }
        });
        let cli = Cli::try_parse_from(["nagori", "daemon", "status"]).expect("should parse");
        run_over_ipc(cli, &socket).await
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn daemon_status_exits_by_what_the_owner_reports() {
        use nagori_ipc::{CaptureHealthReport, CaptureState};

        for (state, maintenance_degraded, expected) in [
            // Startup scripts poll this command: a fresh instance passes.
            (CaptureState::Starting, false, 0),
            (CaptureState::Running, false, 0),
            (CaptureState::Paused, false, 0),
            (CaptureState::Held, false, 3),
            (CaptureState::Failing, false, 3),
            (CaptureState::Running, true, 3),
            (CaptureState::Stalled, false, 9),
            (CaptureState::Stalled, true, 9),
        ] {
            let IpcResponse::Health(mut health) = stub_health(Path::new("")) else {
                unreachable!("the stub is a health response");
            };
            health.capture = CaptureHealthReport {
                state,
                degraded: state.is_degraded(),
                ..CaptureHealthReport::default()
            };
            health.maintenance.degraded = maintenance_degraded;
            health.ok = !health.capture.degraded && !maintenance_degraded;

            let code = match daemon_status_against(IpcResponse::Health(health)).await {
                Ok(()) => 0,
                Err(err) => exit_code_for(&err),
            };
            assert_eq!(code, expected, "{state:?}, {maintenance_degraded}");
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn daemon_status_keeps_the_reason_the_owner_refused() {
        let err = daemon_status_against(IpcResponse::Error(err_with_code("storage_error")))
            .await
            .expect_err("the owner answered with an error");
        assert_eq!(exit_code_for(&err), 8);
        let rendered = format!("{err:#}");
        assert!(
            rendered.contains("test message for storage_error"),
            "{rendered}"
        );
    }

    #[test]
    fn only_status_ends_with_a_refused_probe() {
        let status = Cli::try_parse_from(["nagori", "daemon", "status"]).expect("should parse");
        let list = Cli::try_parse_from(["nagori", "list"]).expect("should parse");
        let version = Ok(IpcResponse::Error(err_with_code(
            "unsupported_protocol_version",
        )));
        let stranger = Err(AppError::Permission("another user's socket".into()));
        for (probe, code) in [(&version, 7), (&stranger, 6)] {
            let err = refused_status(&status.command, probe).expect("status has no other answer");
            assert_eq!(exit_code_for(&err), code);
            assert!(refused_status(&list.command, probe).is_none());
        }
        let unreachable = Err(AppError::Platform("nobody listens".into()));
        assert!(refused_status(&status.command, &unreachable).is_none());
    }

    /// The error `clear --all` ends with against an endpoint that answers each
    /// request line with `answer`, or hangs up if there is none.
    #[cfg(unix)]
    async fn write_against_raw_endpoint(answer: Option<&'static str>) -> anyhow::Error {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

        let dir = tempfile::tempdir().expect("tempdir");
        let socket = dir.path().join("raw.sock");
        let token = nagori_ipc::AuthToken::generate().expect("token should generate");
        let token_path = nagori_ipc::token_path_for_endpoint(&socket).expect("token path");
        nagori_ipc::write_token_file(&token_path, &token).expect("token file");
        let listener = tokio::net::UnixListener::bind(&socket).expect("bind");
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let mut stream = BufReader::new(stream);
                let mut request = String::new();
                let _ = stream.read_line(&mut request).await;
                if let Some(answer) = answer {
                    let _ = stream.get_mut().write_all(answer.as_bytes()).await;
                }
            }
        });
        let cli = Cli::try_parse_from(["nagori", "clear", "--all"]).expect("should parse");
        run_over_ipc(cli, &socket)
            .await
            .expect_err("nothing was cleared")
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_write_the_endpoint_never_served_is_an_error_with_its_reason() {
        let refused = concat!(
            r#"{"Error":{"code":"unsupported_protocol_version","#,
            r#""message":"speaks version 2","recoverable":false}}"#,
            "\n"
        );
        let err = write_against_raw_endpoint(Some(refused)).await;
        assert_eq!(exit_code_for(&err), 7);
        assert!(format!("{err:#}").contains("speaks version 2"), "{err:#}");

        let err = write_against_raw_endpoint(None).await;
        assert_eq!(exit_code_for(&err), 8);
        assert!(is_ipc_transport_error(&err), "{err:#}");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_token_the_server_does_not_know_is_refused_as_such() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (socket, _owner) = spawn_stub_owner(dir.path(), |_request| async {
            panic!("an unauthorized request must not reach the handler")
        });
        // A server restarted since: the file holds a token of another launch.
        let token = nagori_ipc::AuthToken::generate().expect("token should generate");
        let token_path = nagori_ipc::token_path_for_endpoint(&socket).expect("token path");
        nagori_ipc::write_token_file(&token_path, &token).expect("token file");

        let Err(err) = connect_to_store_owner(&socket, &dir.path().join("nagori.sqlite")).await
        else {
            panic!("the token does not match");
        };
        assert_eq!(exit_code_for(&err), 8);
        let rendered = format!("{err:#}");
        assert!(rendered.contains("unauthorized"), "{rendered}");
        assert!(!rendered.contains("unreachable"), "{rendered}");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn owner_write_failure_keeps_the_daemon_error() {
        // Regression: the "endpoint unreachable" hint used to wrap the whole
        // write, so a daemon-side `NotFound` printed as a connection problem
        // while still exiting 4.
        let dir = tempfile::tempdir().expect("tempdir");
        let db_path = resolve_db_path(&dir.path().join("nagori.sqlite"));
        let held = db_path.clone();
        let (socket, _owner) = spawn_stub_owner(dir.path(), move |request| {
            let held = held.clone();
            async move {
                match request {
                    IpcRequest::Health => stub_health(&held),
                    _ => IpcResponse::Error(err_with_code("not_found")),
                }
            }
        });
        let cli = Cli::try_parse_from(["nagori", "delete", "00000000-0000-4000-8000-000000000000"])
            .expect("delete should parse");

        let executor = connect_to_store_owner(&socket, &db_path)
            .await
            .expect("a responsive owner should be reachable");
        let err = commands::run_cli(cli, &executor)
            .await
            .expect_err("the owner refused the delete");

        assert_eq!(exit_code_for(&err), 4);
        let rendered = format!("{err:#}");
        assert!(
            !rendered.contains("unreachable"),
            "a daemon verdict must not be relabelled as a connection failure: {rendered}",
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn unreachable_owner_explains_how_to_recover() {
        let dir = tempfile::tempdir().expect("tempdir");
        let socket = dir.path().join("missing.sock");
        let token_path = nagori_ipc::token_path_for_endpoint(&socket).expect("token path");
        let token = nagori_ipc::AuthToken::generate().expect("token should generate");
        nagori_ipc::write_token_file(&token_path, &token).expect("token file");

        let Err(err) = connect_to_store_owner(&socket, &dir.path().join("nagori.sqlite")).await
        else {
            panic!("nothing listens on the socket");
        };

        let rendered = format!("{err:#}");
        assert!(
            rendered.contains("IPC endpoint was unreachable"),
            "{rendered}"
        );
        assert!(
            is_ipc_transport_error(&err),
            "the transport cause must stay in the chain: {rendered}",
        );
    }

    fn err_with_code(code: &str) -> nagori_ipc::IpcError {
        nagori_ipc::IpcError {
            code: code.to_owned(),
            message: format!("test message for {code}"),
            recoverable: false,
        }
    }

    #[test]
    fn clear_window_parsing_spans_the_whole_legal_range() {
        // The out-of-range half of this contract is a black-box test (exit 2,
        // no panic); this is the accepted half, so a tightened bound cannot
        // quietly start rejecting a window the docs promise.
        for days in ["1", "3650"] {
            let cli = Cli::try_parse_from(["nagori", "clear", "--older-than-days", days])
                .expect("a legal window must parse");
            let Command::Clear(args) = cli.command else {
                panic!("expected the clear command");
            };
            assert_eq!(args.older_than_days, Some(days.parse().expect("digits")));
        }
    }

    #[test]
    fn ipc_max_connections_is_bounded_at_parse_time() {
        // Above the ceiling the value reached `Semaphore::new`, which panics
        // past `MAX_PERMITS` and aborted `daemon run` before it accepted
        // anything. Zero deadlocks every connection instead.
        for rejected in [
            "0",
            &(IpcServerConfig::MAX_CONCURRENT_CONNECTIONS + 1).to_string(),
            &usize::MAX.to_string(),
        ] {
            assert!(
                parse_ipc_max_connections(rejected).is_err(),
                "{rejected} connections must be refused"
            );
        }
        for accepted in [1, 32, IpcServerConfig::MAX_CONCURRENT_CONNECTIONS] {
            assert_eq!(
                parse_ipc_max_connections(&accepted.to_string())
                    .expect("a legal ceiling")
                    .get(),
                accepted
            );
        }
    }

    #[test]
    fn exit_code_for_covers_every_apperror_variant() {
        // Pin the contract: each `AppError` variant must map to a
        // distinct exit code. Updating this table without updating the
        // CLI shell wrappers (and vice versa) is the kind of drift the
        // string-match fallback used to hide.
        let table = [
            (AppError::NotFound, 4),
            (AppError::InvalidInput("x".into()), 2),
            (AppError::Policy("x".into()), 5),
            (AppError::Permission("x".into()), 6),
            (AppError::Unsupported("x".into()), 7),
            (AppError::storage("x"), 8),
            (AppError::search("x"), 8),
            (AppError::Platform("x".into()), 8),
            (AppError::Ai("x".into()), 8),
            (AppError::Configuration("x".into()), 8),
        ];
        for (err, expected) in table {
            let label = format!("{err:?}");
            let wrapped = anyhow::Error::from(err);
            assert_eq!(exit_code_for(&wrapped), expected, "variant {label}");
        }
    }

    #[test]
    fn exit_code_for_unknown_error_is_internal_not_one() {
        // The previous implementation returned 1 for any anyhow error
        // that didn't downcast. That collided with shell convention
        // ("1 = generic failure") and made it impossible to tell a
        // logic bug apart from a routine "no match" exit. Internal
        // failures get 8, same bucket as unrecoverable AppError.
        let bare = anyhow!("some opaque error");
        assert_eq!(exit_code_for(&bare), 8);
    }

    #[test]
    fn ipc_error_to_anyhow_round_trips_each_known_code() {
        let cases = [
            ("not_found", 4_u8),
            ("invalid_input", 2),
            ("policy_error", 5),
            ("permission_error", 6),
            ("unsupported", 7),
            ("unsupported_protocol_version", 7),
            ("storage_error", 8),
            ("search_error", 8),
            ("platform_error", 8),
            ("ai_error", 8),
            ("configuration_error", 8),
        ];
        for (code, expected_exit) in cases {
            let err = err_with_code(code);
            let wrapped = ipc_error_to_anyhow(&err);
            assert_eq!(
                exit_code_for(&wrapped),
                expected_exit,
                "round-trip for code `{code}`",
            );
        }
    }

    #[test]
    fn ipc_error_to_anyhow_preserves_original_message() {
        // The structured `AppError` we synthesise must carry the
        // message the daemon sent so the user-facing display still
        // describes the actual failure (path, hint, etc.) and not just
        // the bucket.
        let err = err_with_code("policy_error");
        let wrapped = ipc_error_to_anyhow(&err);
        assert!(
            wrapped
                .to_string()
                .contains("test message for policy_error"),
            "rendered error must include daemon-supplied message, got: {wrapped}",
        );
    }

    #[test]
    fn ipc_error_to_anyhow_unknown_code_falls_through_to_internal() {
        // An unknown code from a future daemon must not silently map
        // to the wrong bucket — it ends up as a non-AppError anyhow,
        // which `exit_code_for` classifies as 8 (internal).
        let err = err_with_code("future_code_we_dont_know");
        let wrapped = ipc_error_to_anyhow(&err);
        assert!(wrapped.downcast_ref::<AppError>().is_none());
        assert_eq!(exit_code_for(&wrapped), 8);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn write_is_refused_when_the_owner_holds_another_store() {
        // Regression: a `NAGORI_DB_PATH` write whose store is locked was sent
        // to the default endpoint unchecked, so `clear --all` aimed at one
        // store could wipe the everyday store another instance holds there.
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};

        let dir = tempfile::tempdir().expect("tempdir");
        let held = resolve_db_path(&dir.path().join("nagori.sqlite"));
        let target = dir.path().join("other.sqlite");
        let wrote = Arc::new(AtomicBool::new(false));
        let wrote_in_owner = wrote.clone();
        let (socket, _owner) = spawn_stub_owner(dir.path(), move |request| {
            let held = held.clone();
            let wrote = wrote_in_owner.clone();
            async move {
                if matches!(request, IpcRequest::Health) {
                    stub_health(&held)
                } else {
                    wrote.store(true, Ordering::SeqCst);
                    IpcResponse::Ack
                }
            }
        });

        let Err(err) = connect_to_store_owner(&socket, &target).await else {
            panic!("an owner of another store must not accept the write");
        };

        let rendered = format!("{err:#}");
        assert!(rendered.contains("--ipc"), "{rendered}");
        assert!(!rendered.contains("unreachable"), "{rendered}");
        assert!(
            !wrote.load(Ordering::SeqCst),
            "nothing may reach the other store"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_hard_link_to_the_held_store_is_the_same_store() {
        let dir = tempfile::tempdir().expect("tempdir");
        let held = dir.path().join("nagori.sqlite");
        std::fs::write(&held, b"").expect("store file");
        let link = dir.path().join("link.sqlite");
        std::fs::hard_link(&held, &link).expect("hard link");
        let other = dir.path().join("other.sqlite");
        std::fs::write(&other, b"").expect("other store file");
        let health = nagori_ipc::HealthResponse {
            ok: true,
            version: "test".to_owned(),
            db_path: resolve_db_path(&held).display().to_string(),
            maintenance: nagori_ipc::MaintenanceHealthReport::default(),
            capture: nagori_ipc::CaptureHealthReport::default(),
            ipc: nagori_ipc::IpcHealthReport::default(),
        };
        assert!(holds_store(&health, &resolve_db_path(&link)));
        assert!(!holds_store(&health, &resolve_db_path(&other)));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn owner_exiting_after_the_probe_keeps_the_recovery_hint() {
        let dir = tempfile::tempdir().expect("tempdir");
        let db_path = resolve_db_path(&dir.path().join("nagori.sqlite"));
        let held = db_path.clone();
        let (socket, owner) = spawn_stub_owner(dir.path(), move |_request| {
            let held = held.clone();
            async move { stub_health(&held) }
        });
        let executor = connect_to_store_owner(&socket, &db_path)
            .await
            .expect("the owner answers the first probe");
        // The owner exits between the probe and the write: its listener
        // closes, so the write's own connection is refused.
        owner.abort();
        let _ = owner.await;

        let err = run_write_on_owner(
            Cli::try_parse_from(["nagori", "delete", "00000000-0000-4000-8000-000000000000"])
                .expect("delete should parse"),
            &executor,
        )
        .await
        .expect_err("nothing serves the write");
        let rendered = format!("{err:#}");
        assert!(
            rendered.contains("IPC endpoint was unreachable"),
            "{rendered}"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_reachable_owners_platform_error_gets_no_recovery_hint() {
        // A failed paste on a live owner is a `platform_error` too; it must not
        // be relabelled as an unreachable endpoint.
        let dir = tempfile::tempdir().expect("tempdir");
        let db_path = resolve_db_path(&dir.path().join("nagori.sqlite"));
        let held = db_path.clone();
        let (socket, _owner) = spawn_stub_owner(dir.path(), move |request| {
            let held = held.clone();
            async move {
                match request {
                    IpcRequest::Health => stub_health(&held),
                    _ => IpcResponse::Error(err_with_code("platform_error")),
                }
            }
        });
        let executor = connect_to_store_owner(&socket, &db_path)
            .await
            .expect("the owner answers");
        let err = run_write_on_owner(
            Cli::try_parse_from(["nagori", "delete", "00000000-0000-4000-8000-000000000000"])
                .expect("delete should parse"),
            &executor,
        )
        .await
        .expect_err("the write fails");
        let rendered = format!("{err:#}");
        assert!(!rendered.contains("unreachable"), "{rendered}");
    }

    #[test]
    fn an_instance_that_does_not_report_its_store_holds_none() {
        let dir = tempfile::tempdir().expect("tempdir");
        let target = resolve_db_path(&dir.path().join("nagori.sqlite"));
        let mut health = nagori_ipc::HealthResponse {
            ok: true,
            version: "test".to_owned(),
            db_path: String::new(),
            maintenance: nagori_ipc::MaintenanceHealthReport::default(),
            capture: nagori_ipc::CaptureHealthReport::default(),
            ipc: nagori_ipc::IpcHealthReport::default(),
        };
        assert!(!holds_store(&health, &target));
        health.db_path = target.display().to_string();
        assert!(holds_store(&health, &target));
    }

    #[cfg(unix)]
    #[test]
    fn resolve_db_path_sees_through_a_symlinked_data_dir() {
        // The owner reports its canonical path; a CLI reaching the same
        // store through a symlinked directory must compare equal.
        let dir = tempfile::tempdir().expect("tempdir");
        let real = dir.path().join("real");
        std::fs::create_dir(&real).expect("real dir");
        let alias = dir.path().join("alias");
        std::os::unix::fs::symlink(&real, &alias).expect("symlink");
        assert_eq!(
            resolve_db_path(&alias.join("nagori.sqlite")),
            resolve_db_path(&real.join("nagori.sqlite")),
        );
    }

    /// The CLI tells users in `--help` and the desktop's startup error
    /// hint that `NAGORI_DB_PATH` redirects the store. Keep the resolver
    /// honest so that promise actually holds at runtime.
    #[test]
    fn resolve_default_db_path_honours_env_override() {
        let override_path = PathBuf::from("/custom/path/to/nagori.sqlite");
        let resolved = resolve_default_db_path(
            Some(override_path.as_os_str().to_owned()),
            Some(PathBuf::from("/should/be/ignored")),
        );
        assert_eq!(resolved, override_path);
    }

    #[test]
    fn resolve_default_db_path_treats_empty_env_as_unset() {
        let resolved = resolve_default_db_path(
            Some(std::ffi::OsString::new()),
            Some(PathBuf::from("/data/local")),
        );
        assert_eq!(resolved, PathBuf::from("/data/local/nagori/nagori.sqlite"));
    }

    #[test]
    fn resolve_default_db_path_uses_platform_default_when_env_unset() {
        let resolved = resolve_default_db_path(None, Some(PathBuf::from("/data/local")));
        assert_eq!(resolved, PathBuf::from("/data/local/nagori/nagori.sqlite"));
    }
}
