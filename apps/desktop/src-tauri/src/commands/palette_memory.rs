//! Lets go of what a palette off screen was drawn with.
//!
//! `WebKit` keeps the drawing buffers of a hidden page, and it replaces them
//! only while its window is on screen. So once the palette has been closed for
//! a while, its page is drawn a few rows high in a window that is on screen but
//! fully clear. The window itself keeps its size and place, and the page gets
//! its own size back before the next showing.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use tauri::{AppHandle, Manager, WebviewWindow};

/// How long the palette stays closed first. Opening it again sooner finds it
/// painted.
const IDLE: Duration = Duration::from_mins(1);

/// How long the clear window stays on screen for the page to be drawn small.
const REDRAW: Duration = Duration::from_millis(500);

#[derive(Debug, Default)]
pub struct PaletteMemory {
    /// Counts hides and showings, so a release can tell that it is outdated.
    turn: AtomicU64,
    /// The window is on screen only to be drawn small.
    clear: AtomicBool,
}

impl PaletteMemory {
    fn next_turn(&self) -> u64 {
        self.turn.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn is_turn(&self, turn: u64) -> bool {
        self.turn.load(Ordering::SeqCst) == turn
    }
}

/// The palette is off screen: release its buffers unless it is shown soon.
pub(crate) fn release_when_idle(app: &AppHandle) {
    let Some(memory) = app.try_state::<PaletteMemory>() else {
        return;
    };
    let turn = memory.next_turn();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(IDLE).await;
            let (drawn, drawing) = tokio::sync::oneshot::channel();
            on_page(&app, move |memory, page| {
                if !memory.is_turn(turn) {
                    return;
                }
                // SAFETY: `on_page` passes the live page on the main thread.
                #[allow(unsafe_code)]
                let begun = unsafe { nagori_platform_macos::draw_small_unseen(page) };
                memory.clear.store(begun, Ordering::SeqCst);
                let _ = drawn.send(begun);
            });
            match drawing.await {
                Ok(true) => break,
                // Nagori is in front: later.
                Ok(false) => {}
                Err(_) => return,
            }
        }
        tokio::time::sleep(REDRAW).await;
        on_page(&app, move |memory, page| {
            if memory.is_turn(turn) && memory.clear.swap(false, Ordering::SeqCst) {
                // SAFETY: as above.
                #[allow(unsafe_code)]
                unsafe {
                    nagori_platform_macos::end_unseen(page);
                }
            }
        });
    });
}

/// The palette is about to be shown: give its page the window's size back.
pub(crate) fn restore(app: &AppHandle) {
    let Some(memory) = app.try_state::<PaletteMemory>() else {
        return;
    };
    memory.next_turn();
    on_page(app, |memory, page| {
        // SAFETY: `on_page` passes the live page on the main thread.
        #[allow(unsafe_code)]
        unsafe {
            nagori_platform_macos::fill_window(page, memory.clear.swap(false, Ordering::SeqCst));
        }
    });
}

/// Whether the palette is on screen for the user.
pub(crate) fn is_shown(window: &WebviewWindow) -> bool {
    let clear = || {
        window
            .try_state::<PaletteMemory>()
            .is_some_and(|memory| memory.clear.load(Ordering::SeqCst))
    };
    // Read on both sides: a release can begin or end in between, not both.
    let before = clear();
    window.is_visible().unwrap_or(false) && !before && !clear()
}

/// Run `f` with the palette's `WKWebView`, on the main thread and in the order
/// of the window calls around it.
fn on_page(
    app: &AppHandle,
    f: impl FnOnce(&PaletteMemory, *mut std::ffi::c_void) + Send + 'static,
) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let app = app.clone();
    let _ = window.with_webview(move |webview| {
        if let Some(memory) = app.try_state::<PaletteMemory>() {
            f(&memory, webview.inner());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::PaletteMemory;

    #[test]
    fn a_later_hide_or_showing_outdates_a_release() {
        let memory = PaletteMemory::default();
        let hidden = memory.next_turn();
        assert!(memory.is_turn(hidden));
        memory.next_turn();
        assert!(!memory.is_turn(hidden));
    }
}
