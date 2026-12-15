//! Panic reports that say where a panic happened, never what it said.
//!
//! A panic message can be built from whatever value was at hand (an
//! `expect` on a parsed clip, a `{:?}` of a struct holding its text), so it
//! may carry clipboard content. The process-wide hook [`install_hook`] keeps
//! only the source location of each panic; [`summarize_join_panic`] turns a
//! panicked task's `JoinError` into a line built from that location, and is
//! what the IPC health ring, `nagori doctor` and the worker logs record.
//!
//! Debug builds still print the full message through the default hook, so
//! development keeps its diagnostics. Release builds print and log only the
//! location.

use std::collections::VecDeque;
use std::path::{Component, Path};
use std::sync::{Mutex, PoisonError};

use tokio::task::{Id, JoinError};

/// How many task-id → location pairs the hook remembers. A panicked task's
/// `JoinError` is usually observed within one poll of the panic, so a small
/// ring is enough; older entries only matter in a panic storm, where losing
/// the location of an early one is harmless.
const REMEMBERED_TASK_PANICS: usize = 32;

static TASK_PANIC_LOCATIONS: Mutex<VecDeque<(Id, String)>> = Mutex::new(VecDeque::new());

/// Install the process-wide panic hook. Call once, early in `main`.
///
/// The hook records the location of a panic raised inside a tokio task so
/// [`summarize_join_panic`] can name it. In release builds it then prints
/// `thread '<name>' panicked at <location>` to stderr and emits the same as
/// a `tracing` error, without the message; debug builds hand over to the
/// previous (default) hook so the message is still shown.
pub fn install_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info.location().map_or_else(
            || "<unknown location>".to_owned(),
            |loc| display_location(loc.file(), loc.line(), loc.column()),
        );
        if let Some(id) = tokio::task::try_id() {
            remember_task_panic(id, location.clone());
        }
        if cfg!(debug_assertions) {
            previous(info);
            return;
        }
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("<unnamed>");
        tracing::error!(thread = name, location = %location, "panicked");
        eprintln!("thread '{name}' panicked at {location} (message withheld)");
    }));
}

/// One-line, content-free description of a panicked task: where it panicked
/// when the hook saw it, or that the location is unknown (hook not
/// installed, or the entry already aged out).
#[must_use]
pub fn summarize_join_panic(err: &JoinError) -> String {
    match take_task_panic(err.id()) {
        Some(location) => format!("task panicked at {location}"),
        None => "task panicked (location unavailable)".to_owned(),
    }
}

/// Content-free description of a failed task join, for logs and errors.
///
/// It is the [`summarize_join_panic`] line for a panic, and
/// `task was cancelled` otherwise. Use it instead of the `JoinError`'s own
/// `Display`, which carries the panic message.
#[must_use]
pub fn describe_join_error(err: &JoinError) -> String {
    if err.is_panic() {
        summarize_join_panic(err)
    } else {
        "task was cancelled".to_owned()
    }
}

fn remember_task_panic(id: Id, location: String) {
    let mut ring = TASK_PANIC_LOCATIONS
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if ring.len() == REMEMBERED_TASK_PANICS {
        ring.pop_front();
    }
    ring.push_back((id, location));
}

fn take_task_panic(id: Id) -> Option<String> {
    let mut ring = TASK_PANIC_LOCATIONS
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let index = ring.iter().position(|(task, _)| *task == id)?;
    ring.remove(index).map(|(_, location)| location)
}

/// Render a panic location without the absolute path a dependency's source
/// lives under: those paths sit in the cargo registry inside the user's home
/// directory, so only the last two components are kept. Workspace paths are
/// already relative and pass through. Components are always joined with `/`,
/// so a Windows build reports the same `crates/...` path as the others.
fn display_location(file: &str, line: u32, column: u32) -> String {
    let path = Path::new(file);
    let absolute = path.has_root() || path.components().any(|c| matches!(c, Component::Prefix(_)));
    let parts: Vec<_> = path
        .components()
        .filter(|c| matches!(c, Component::Normal(_) | Component::ParentDir))
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    let shown = if absolute {
        let tail = &parts[parts.len().saturating_sub(2)..];
        format!(".../{}", tail.join("/"))
    } else {
        parts.join("/")
    };
    format!("{shown}:{line}:{column}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_locations_pass_through() {
        assert_eq!(
            display_location("crates/nagori-core/src/factory.rs", 12, 5),
            "crates/nagori-core/src/factory.rs:12:5"
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_locations_use_forward_slashes() {
        assert_eq!(
            display_location(r"crates\nagori-core\src\factory.rs", 12, 5),
            "crates/nagori-core/src/factory.rs:12:5"
        );
        assert_eq!(
            display_location(
                r"C:\Users\someone\.cargo\registry\src\index\regex-1.0.0\src\lib.rs",
                3,
                9
            ),
            ".../src/lib.rs:3:9"
        );
    }

    #[test]
    fn absolute_locations_drop_the_home_directory() {
        let shown = display_location(
            "/Users/someone/.cargo/registry/src/index/regex-1.0.0/src/lib.rs",
            3,
            9,
        );
        assert_eq!(shown, ".../src/lib.rs:3:9");
        assert!(!shown.contains("someone"));
    }

    #[tokio::test]
    async fn a_cancelled_join_is_described_without_a_location() {
        let handle = tokio::spawn(std::future::pending::<()>());
        handle.abort();
        let err = handle.await.expect_err("task was aborted");
        assert_eq!(describe_join_error(&err), "task was cancelled");
    }

    #[tokio::test]
    async fn blocking_task_panics_are_described_by_location() {
        install_hook();
        let err = tokio::task::spawn_blocking(|| panic!("clipboard body: hunter2"))
            .await
            .expect_err("task panicked");
        let described = describe_join_error(&err);
        assert!(!described.contains("hunter2"), "{described}");
        assert!(described.starts_with("task panicked at "), "{described}");
    }

    #[tokio::test]
    async fn summary_names_the_location_but_not_the_message() {
        install_hook();
        let handle = tokio::spawn(async {
            panic!("clipboard body: hunter2");
        });
        let err = handle.await.expect_err("task panicked");
        let summary = summarize_join_panic(&err);
        assert!(
            summary.starts_with("task panicked at crates/nagori-core/src/panic_report.rs:"),
            "unexpected summary: {summary}"
        );
        assert!(!summary.contains("hunter2"));
        // The location is handed out once.
        assert_eq!(
            summarize_join_panic(&err),
            "task panicked (location unavailable)"
        );
    }
}
