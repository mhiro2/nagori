use async_trait::async_trait;
use nagori_core::{AppError, PasteFailureReason, Result};
use nagori_platform::{PasteController, PasteResult};

/// Environment variable that opts a Linux Wayland session into synthetic
/// paste. Auto-paste is **off by default** on Linux — see
/// [`LinuxAutoPaste`] — and only `1` / `true` enable it.
pub const LINUX_AUTO_PASTE_ENV: &str = "NAGORI_LINUX_AUTO_PASTE";

/// Whether the Linux adapter is allowed to synthesise `Ctrl+V`.
///
/// On macOS and Windows a paste is only synthesised after the desktop shell
/// re-activated the window the user came from and the platform confirmed it
/// is frontmost again. Wayland offers neither half: the compositor exposes no
/// portable frontmost-surface query and no way for a client to re-focus
/// another surface, so `LinuxWindowBehavior` reports no restore target and
/// its restore step is a no-op that "succeeds". A synthesised `Ctrl+V` then
/// lands in whatever surface happens to hold focus after the palette hides —
/// usually the right one, but a focus handoff to another window (a
/// notification, a newly mapped surface, a compositor keybinding) would type
/// clipboard content into an unrelated app. Because that content can be a
/// secret, the safe default is copy-only, and users who accept the risk opt
/// in explicitly with [`LINUX_AUTO_PASTE_ENV`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LinuxAutoPaste {
    /// Copy-only: `paste_frontmost` refuses without touching the compositor
    /// and the capability report advertises auto-paste as unsupported.
    #[default]
    Disabled,
    /// Synthesise `Ctrl+V` via `wtype` into the currently focused surface,
    /// accepting that the target cannot be verified.
    Unverified,
}

impl LinuxAutoPaste {
    /// Resolve the opt-in from the process environment.
    #[must_use]
    pub fn from_env() -> Self {
        Self::from_env_value(std::env::var_os(LINUX_AUTO_PASTE_ENV).as_deref())
    }

    fn from_env_value(value: Option<&std::ffi::OsStr>) -> Self {
        match value.and_then(|value| value.to_str()) {
            Some(raw) if matches!(raw.trim(), "1" | "true") => Self::Unverified,
            _ => Self::Disabled,
        }
    }

    /// Why auto-paste is refused while disabled. Shared between the paste
    /// error, the capability report, and the doctor output so every surface
    /// tells the same story.
    #[must_use]
    pub fn disabled_reason() -> String {
        format!(
            "auto-paste is off by default on Linux Wayland: the compositor cannot confirm which \
             window will receive the synthesised Ctrl+V after the palette hides, so a focus \
             handoff could paste clipboard content into an unrelated app. Set \
             {LINUX_AUTO_PASTE_ENV}=1 to opt in (requires `wtype`)."
        )
    }
}

/// Synthesize Ctrl+V into the focused Wayland surface via `wtype`, when the
/// session has opted in ([`LinuxAutoPaste::Unverified`]).
///
/// Wayland has no portable in-process input-synthesis API: there is no
/// equivalent of `CGEventPost` or `SendInput`. The de-facto tool is
/// `wtype`, a small CLI that talks to `zwp_virtual_keyboard_v1` on
/// compositors that expose it (Sway, KDE, Hyprland, river). Shelling
/// out keeps the daemon free of compositor-specific protocol code at
/// the cost of one process spawn per paste — acceptable because paste
/// is a user-initiated event, not a hot path.
///
/// If `wtype` is not on `$PATH` (or refuses to run because the
/// compositor doesn't expose the virtual-keyboard protocol) we surface
/// the error as `AppError::Paste` so the desktop falls back to
/// copy-only behaviour, matching the macOS / Windows "Accessibility
/// missing" semantics. While auto-paste is [`LinuxAutoPaste::Disabled`]
/// (the default) the controller refuses before spawning anything.
#[derive(Debug, Default)]
pub struct LinuxPasteController {
    mode: LinuxAutoPaste,
}

impl LinuxPasteController {
    #[must_use]
    pub const fn new(mode: LinuxAutoPaste) -> Self {
        Self { mode }
    }

    /// Controller whose opt-in state follows [`LINUX_AUTO_PASTE_ENV`].
    #[must_use]
    pub fn from_env() -> Self {
        Self::new(LinuxAutoPaste::from_env())
    }

    #[must_use]
    pub const fn mode(&self) -> LinuxAutoPaste {
        self.mode
    }
}

/// Upper bound on the `wtype` round-trip. A healthy compositor returns
/// in tens of milliseconds; a hung one would otherwise leave the paste
/// command pending indefinitely, blocking the runtime's paste serialisation
/// and the UI toast that surfaces the result.
#[cfg(target_os = "linux")]
const WTYPE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);

#[async_trait]
impl PasteController for LinuxPasteController {
    async fn paste_frontmost(&self) -> Result<PasteResult> {
        if self.mode == LinuxAutoPaste::Disabled {
            return Err(AppError::Paste {
                reason: PasteFailureReason::SynthUnsupported,
                message: LinuxAutoPaste::disabled_reason(),
            });
        }
        synthesize_ctrl_v().await
    }
}

/// Run `wtype` to synthesise Ctrl+V, bounded by [`WTYPE_TIMEOUT`].
#[cfg(target_os = "linux")]
async fn synthesize_ctrl_v() -> Result<PasteResult> {
    // Spawned rather than `.output().await` so the child handle survives the
    // timeout branch and a stuck `wtype` can be killed rather than left
    // hanging on the compositor.
    let mut command = tokio::process::Command::new("wtype");
    command.args(["-M", "ctrl", "v", "-m", "ctrl"]);
    let run = run_bounded(command, WTYPE_TIMEOUT)
        .await
        .map_err(|err| AppError::Paste {
            reason: PasteFailureReason::ToolMissing {
                tool: "wtype".to_owned(),
            },
            message: format!(
                "auto-paste failed: could not invoke `wtype` ({err}). Install the \
                 `wtype` package and ensure the compositor exposes \
                 zwp_virtual_keyboard_v1.",
            ),
        })?;
    match run {
        ToolRun::Exited { status, .. } if status.success() => Ok(PasteResult {
            pasted: true,
            message: None,
        }),
        // `wtype` writes diagnostics to stderr. Surface them so the doctor /
        // toast layer can show the actual reason (e.g. "compositor does not
        // support the virtual keyboard protocol") without us having to
        // enumerate every variant.
        ToolRun::Exited { status, stderr } => Err(AppError::Paste {
            reason: PasteFailureReason::Unknown,
            message: format!(
                "auto-paste failed: wtype exited with {status} ({}).",
                stderr.trim(),
            ),
        }),
        ToolRun::WaitFailed(err) => Err(AppError::Paste {
            reason: PasteFailureReason::Unknown,
            message: format!("auto-paste failed: wtype wait error ({err})."),
        }),
        // Compositor (or wtype) is wedged. The caller keeps the completed
        // copy and tells the user the paste did not run.
        ToolRun::TimedOut { stderr } => {
            let stderr_tail = stderr.trim();
            let detail = if stderr_tail.is_empty() {
                String::new()
            } else {
                format!(" ({stderr_tail})")
            };
            Err(AppError::Paste {
                reason: PasteFailureReason::Timeout,
                message: format!(
                    "auto-paste failed: wtype did not return within {}s. The compositor \
                     or virtual-keyboard handshake may be stuck.{detail}",
                    WTYPE_TIMEOUT.as_secs(),
                ),
            })
        }
    }
}

/// Bytes of a helper's stderr kept for the error message: the tail, where a
/// tool states why it failed. The rest is read and dropped, so a chatty
/// helper cannot grow the daemon's memory.
#[cfg(any(target_os = "linux", all(test, unix)))]
const STDERR_TAIL_BYTES: usize = 4 * 1024;

/// How long the stderr reader may still run once the helper exited or was
/// killed. A wrapper's descendant that inherited the pipe keeps it open past
/// the helper's own exit, so its end-of-file may never come.
#[cfg(any(target_os = "linux", all(test, unix)))]
const STDERR_COLLECT_GRACE: std::time::Duration = std::time::Duration::from_millis(500);

/// How long reaping a killed helper may take before the paste gives up on it.
#[cfg(any(target_os = "linux", all(test, unix)))]
const KILL_REAP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(1);

/// How a bounded helper run ended. `stderr` is the tail of what it wrote.
#[cfg(any(target_os = "linux", all(test, unix)))]
#[derive(Debug)]
// Off Linux only the tests build this, and they never read a wait error.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
enum ToolRun {
    Exited {
        status: std::process::ExitStatus,
        stderr: String,
    },
    WaitFailed(std::io::Error),
    TimedOut {
        stderr: String,
    },
}

/// Run `command` with no stdin or stdout and its stderr piped, waiting at
/// most `timeout` for it to exit; a helper still running then is killed.
/// Reading its stderr, reaping it after the kill and the read once it is
/// gone are bounded too, so neither a stuck helper nor a descendant holding
/// the pipe keeps the paste from returning. Fails only when the helper
/// cannot be spawned.
#[cfg(any(target_os = "linux", all(test, unix)))]
async fn run_bounded(
    mut command: tokio::process::Command,
    timeout: std::time::Duration,
) -> std::io::Result<ToolRun> {
    use std::process::Stdio;

    // A group of its own, so a timeout can stop whatever the helper started
    // (a wrapper script's `wtype`) along with it.
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()?;
    let stderr = StderrTail::drain(child.stderr.take());
    let run = match tokio::time::timeout(timeout, child.wait()).await {
        // A helper that succeeded has nothing to explain.
        Ok(Ok(status)) if status.success() => {
            stderr.abort();
            ToolRun::Exited {
                status,
                stderr: String::new(),
            }
        }
        Ok(Ok(status)) => ToolRun::Exited {
            status,
            stderr: stderr.collect().await,
        },
        Ok(Err(err)) => {
            stderr.abort();
            ToolRun::WaitFailed(err)
        }
        Err(_elapsed) => {
            // SIGKILL the whole group first: a descendant left running could
            // still post Ctrl+V after the paste reported failure and released
            // the clipboard, pasting whatever is on it by then. The helper
            // is not reaped yet, so its group id still names its group.
            if let Some(pid) = child.id() {
                kill_process_group(pid);
            }
            // Then SIGKILL and reap the helper so no zombie is left. Whatever
            // it wrote before it got stuck explains the timeout.
            match tokio::time::timeout(KILL_REAP_TIMEOUT, child.kill()).await {
                Ok(Ok(())) => {}
                Ok(Err(err)) => tracing::warn!(error = %err, "paste_helper_kill_failed"),
                Err(_) => tracing::warn!("paste_helper_reap_timed_out"),
            }
            ToolRun::TimedOut {
                stderr: stderr.collect().await,
            }
        }
    };
    Ok(run)
}

/// SIGKILL every process in the group `leader` leads.
#[cfg(any(target_os = "linux", all(test, unix)))]
fn kill_process_group(leader: u32) {
    let Ok(group) = libc::pid_t::try_from(leader) else {
        return;
    };
    // SAFETY: `killpg` only sends a signal and touches no memory of ours.
    // `group` is the id of the group the helper was spawned to lead
    // (`process_group(0)`), and the helper is not reaped yet, so the id
    // cannot have been reused for another group.
    let rc = unsafe { libc::killpg(group, libc::SIGKILL) };
    if rc != 0 {
        tracing::warn!(
            error = %std::io::Error::last_os_error(),
            "paste_helper_group_kill_failed"
        );
    }
}

/// A helper's stderr, read while it runs so a helper whose output exceeds
/// the pipe buffer never blocks on `write()` (and so never exits), keeping
/// only the last [`STDERR_TAIL_BYTES`].
#[cfg(any(target_os = "linux", all(test, unix)))]
struct StderrTail {
    tail: std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    task: Option<tokio::task::JoinHandle<()>>,
}

#[cfg(any(target_os = "linux", all(test, unix)))]
impl StderrTail {
    fn drain(pipe: Option<tokio::process::ChildStderr>) -> Self {
        use tokio::io::AsyncReadExt;

        let tail = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let task = pipe.map(|mut pipe| {
            let tail = std::sync::Arc::clone(&tail);
            tokio::spawn(async move {
                let mut chunk = [0_u8; 1024];
                loop {
                    match pipe.read(&mut chunk).await {
                        Ok(0) | Err(_) => break,
                        Ok(read) => {
                            let mut tail = tail
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            tail.extend_from_slice(&chunk[..read]);
                            let excess = tail.len().saturating_sub(STDERR_TAIL_BYTES);
                            tail.drain(..excess);
                        }
                    }
                }
            })
        });
        Self { tail, task }
    }

    /// Stop reading.
    fn abort(&self) {
        if let Some(task) = &self.task {
            task.abort();
        }
    }

    /// Wait up to [`STDERR_COLLECT_GRACE`] for the end of the stream, then
    /// stop reading and return the tail read so far.
    async fn collect(mut self) -> String {
        if let Some(mut task) = self.task.take()
            && tokio::time::timeout(STDERR_COLLECT_GRACE, &mut task)
                .await
                .is_err()
        {
            // The pipe is still open (a descendant holds it). Dropping a
            // `JoinHandle` would only detach the reader, so stop it.
            task.abort();
        }
        let tail = self
            .tail
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        String::from_utf8_lossy(&tail).into_owned()
    }
}

#[cfg(not(target_os = "linux"))]
fn synthesize_ctrl_v() -> std::future::Ready<Result<PasteResult>> {
    std::future::ready(Err(AppError::Paste {
        reason: PasteFailureReason::SynthUnsupported,
        message: "Linux auto-paste is only available on Linux".to_owned(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn shell(script: &str) -> tokio::process::Command {
        let mut command = tokio::process::Command::new("sh");
        command.args(["-c", script]);
        command
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_chatty_helper_keeps_only_the_tail_of_its_stderr() {
        // A megabyte of output, far past the pipe buffer: the helper must
        // still exit (its stderr is read while it runs) and only the tail is
        // kept.
        let run = run_bounded(
            shell("head -c 1048576 /dev/zero | tr '\\0' x >&2; echo reason >&2; exit 3"),
            std::time::Duration::from_secs(10),
        )
        .await
        .expect("spawn sh");
        match run {
            ToolRun::Exited { status, stderr } => {
                assert_eq!(status.code(), Some(3));
                assert!(stderr.len() <= STDERR_TAIL_BYTES, "{}", stderr.len());
                assert!(stderr.trim_end().ends_with("reason"), "{stderr:?}");
            }
            other => panic!("expected an exit, got {other:?}"),
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_descendant_holding_the_pipe_does_not_hold_up_a_failed_run() {
        // The wrapper exits at once, but the process it left behind keeps
        // the stderr pipe open: the read must give up instead of waiting for
        // an end-of-file that only comes when that process exits.
        let started = std::time::Instant::now();
        let run = run_bounded(
            shell("sleep 5 & echo boom >&2; exit 1"),
            std::time::Duration::from_secs(10),
        )
        .await
        .expect("spawn sh");
        assert!(
            started.elapsed() < std::time::Duration::from_secs(3),
            "{:?}",
            started.elapsed()
        );
        match run {
            ToolRun::Exited { status, stderr } => {
                assert_eq!(status.code(), Some(1));
                assert_eq!(stderr.trim(), "boom");
            }
            other => panic!("expected an exit, got {other:?}"),
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_stuck_helper_is_stopped_with_everything_it_started() {
        // A wrapper whose own helper is still running when the paste times
        // out: that helper must not survive to post the keystroke later.
        let run = run_bounded(
            shell("sleep 30 & echo $! >&2; wait"),
            std::time::Duration::from_millis(300),
        )
        .await
        .expect("spawn sh");
        let ToolRun::TimedOut { stderr } = run else {
            panic!("expected a timeout, got {run:?}");
        };
        let descendant: libc::pid_t = stderr.trim().parse().expect("pid on stderr");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        loop {
            // SAFETY: signal 0 only checks that the process exists.
            if unsafe { libc::kill(descendant, 0) } != 0 {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the descendant {descendant} is still running"
            );
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_stuck_helper_is_killed_even_when_a_descendant_holds_the_pipe() {
        let started = std::time::Instant::now();
        let run = run_bounded(
            shell("sleep 5 & echo stuck >&2; sleep 10"),
            std::time::Duration::from_millis(300),
        )
        .await
        .expect("spawn sh");
        assert!(
            started.elapsed() < std::time::Duration::from_secs(3),
            "{:?}",
            started.elapsed()
        );
        match run {
            ToolRun::TimedOut { stderr } => assert_eq!(stderr.trim(), "stuck"),
            other => panic!("expected a timeout, got {other:?}"),
        }
    }

    #[test]
    fn auto_paste_is_disabled_unless_the_env_opts_in() {
        assert_eq!(
            LinuxAutoPaste::from_env_value(None),
            LinuxAutoPaste::Disabled
        );
        for raw in ["0", "false", "", "yes", "on"] {
            assert_eq!(
                LinuxAutoPaste::from_env_value(Some(std::ffi::OsStr::new(raw))),
                LinuxAutoPaste::Disabled,
                "{raw:?} must not opt in"
            );
        }
        for raw in ["1", "true", " 1 "] {
            assert_eq!(
                LinuxAutoPaste::from_env_value(Some(std::ffi::OsStr::new(raw))),
                LinuxAutoPaste::Unverified,
                "{raw:?} must opt in"
            );
        }
    }

    #[tokio::test]
    async fn disabled_controller_refuses_without_synthesising() {
        // The default controller must fail closed before reaching `wtype`, and
        // classify the refusal so the desktop keeps the copy and tells the
        // user to paste manually.
        let controller = LinuxPasteController::default();
        assert_eq!(controller.mode(), LinuxAutoPaste::Disabled);
        let err = controller
            .paste_frontmost()
            .await
            .expect_err("disabled auto-paste must refuse");
        match err {
            AppError::Paste { reason, message } => {
                assert_eq!(reason, PasteFailureReason::SynthUnsupported);
                assert!(message.contains(LINUX_AUTO_PASTE_ENV), "{message}");
            }
            other => panic!("expected AppError::Paste, got {other:?}"),
        }
    }
}
