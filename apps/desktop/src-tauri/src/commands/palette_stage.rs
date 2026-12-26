//! The compact layout's window, which is larger than the palette drawn in it.
//!
//! The list never moves and the window is never resized while a preview opens,
//! changes size or switches sides, because the window already covers every
//! place a preview can take: the palette paints two cards on a clear "stage".
//! Two things follow from that and live here:
//!
//! - The window's place is reckoned from the list, the part the user sees and
//!   drags. [`StageInsets`] is the clear space around it; `window_commands`
//!   takes it off every frame it reads and adds it to every frame it sets.
//! - The clear space must not take clicks meant for what is behind it. The
//!   palette reports the areas it painted ([`set_palette_regions`]) and, while
//!   it is on screen, the pointer is compared against them
//!   ([`watch_pointer`]); GTK takes the areas as they are.

use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::Deserialize;
use tauri::{Manager, State, WebviewWindow};
#[cfg(not(target_os = "linux"))]
use {
    std::time::Duration,
    tauri::{AppHandle, Emitter},
};

use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

/// Clear space between the window's edges and the list, in logical pixels.
/// All zero in the layouts where the palette fills its window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
pub struct StageInsets {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

impl StageInsets {
    pub(crate) fn is_valid(&self) -> bool {
        [self.left, self.top, self.right, self.bottom]
            .iter()
            .all(|side| side.is_finite() && *side >= 0.0)
    }

    /// Whether there is any: the palette is drawn on a stage.
    pub(crate) fn staged(&self) -> bool {
        *self != Self::default()
    }
}

/// An area the palette painted, in logical pixels from the window's top-left
/// corner.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct StageRegion {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl StageRegion {
    fn is_valid(&self) -> bool {
        [self.x, self.y, self.width, self.height]
            .iter()
            .all(|value| value.is_finite())
    }

    #[cfg(any(not(target_os = "linux"), test))]
    fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.x + self.width && y >= self.y && y < self.y + self.height
    }
}

#[derive(Debug, Default)]
struct Stage {
    insets: StageInsets,
    /// The insets changed and the window has yet to be sized for them.
    resize_due: bool,
    /// What the palette painted; empty while it is hidden or fills its window.
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    regions: Vec<StageRegion>,
    #[cfg(not(target_os = "linux"))]
    watching: bool,
    /// Whether the pointer was last seen over a region. `None` until looked at.
    #[cfg(not(target_os = "linux"))]
    inside: Option<bool>,
}

/// The palette window's stage, kept across showings.
#[derive(Debug, Default)]
pub struct PaletteStage(Mutex<Stage>);

impl PaletteStage {
    fn lock(&self) -> MutexGuard<'_, Stage> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn insets(&self) -> StageInsets {
        self.lock().insets
    }

    /// Returns whether they changed.
    pub(crate) fn set_insets(&self, insets: StageInsets) -> bool {
        let mut stage = self.lock();
        if stage.insets == insets {
            return false;
        }
        stage.insets = insets;
        stage.resize_due = true;
        true
    }

    pub(crate) fn take_resize_due(&self) -> bool {
        std::mem::take(&mut self.lock().resize_due)
    }
}

/// The stage insets of `window`: none for any window but the palette.
pub(super) fn insets_of(window: &WebviewWindow) -> StageInsets {
    if window.label() != "main" {
        return StageInsets::default();
    }
    window
        .try_state::<AppState>()
        .map_or_else(StageInsets::default, |state| state.palette_stage.insets())
}

/// Dress the window for its stage, or for filling itself again. The system's
/// shadow follows the outline painted when it was last drawn, which a card
/// appearing beside the list would leave behind, so the cards bring their own;
/// and the window's edges lie in the clear, where there is nothing to grab.
pub(super) fn dress(window: &WebviewWindow, insets: StageInsets) {
    let staged = insets.staged();
    let _ = window.set_shadow(!staged);
    // GTK sizes a window that cannot be resized to its content instead.
    #[cfg(not(target_os = "linux"))]
    let _ = window.set_resizable(!staged);
    // Windows keeps a window within the size of the desktop unless it states
    // a larger maximum; the stage may reach past the edges.
    #[cfg(target_os = "windows")]
    let _ = window.set_max_size(staged.then(|| tauri::LogicalSize::new(8192.0, 8192.0)));
}

/// Take in what the palette painted: `regions`, in logical pixels from the
/// window's top-left corner. Everywhere else the window lets clicks through to
/// what is behind it. An empty list makes the whole window solid again.
#[allow(clippy::needless_pass_by_value)]
#[tauri::command]
pub fn set_palette_regions(
    window: WebviewWindow,
    window_state: State<'_, AppState>,
    regions: Vec<StageRegion>,
) -> CommandResult<()> {
    if regions.len() > 16 || !regions.iter().all(StageRegion::is_valid) {
        return Err(CommandError::invalid_input(
            "palette regions must be a few finite rectangles",
        ));
    }
    #[cfg(target_os = "linux")]
    {
        let _ = window_state;
        shape_input(&window, regions);
    }
    #[cfg(not(target_os = "linux"))]
    {
        let start = {
            let mut stage = window_state.palette_stage.lock();
            stage.regions = regions;
            !stage.regions.is_empty() && !std::mem::replace(&mut stage.watching, true)
        };
        if start {
            watch_pointer(window.app_handle().clone());
        }
    }
    Ok(())
}

/// The palette is off screen: forget what it painted, which also ends the
/// watch, and have its next showing take the pointer everywhere until it has
/// reported again.
pub(super) fn forget_regions(window: &WebviewWindow) {
    #[cfg(target_os = "linux")]
    shape_input(window, Vec::new());
    #[cfg(not(target_os = "linux"))]
    {
        let Some(app_state) = window.try_state::<AppState>() else {
            return;
        };
        let let_through = {
            let mut stage = app_state.palette_stage.lock();
            stage.regions.clear();
            stage.inside.take() == Some(false)
        };
        if let_through {
            let _ = window.set_ignore_cursor_events(false);
        }
    }
}

/// GTK takes the input area as a shape, on X11 and Wayland alike, so the
/// compositor itself lets everything else through.
#[cfg(target_os = "linux")]
fn shape_input(window: &WebviewWindow, regions: Vec<StageRegion>) {
    use gtk::cairo::{RectangleInt, Region};
    use gtk::prelude::WidgetExt;

    let target = window.clone();
    let _ = window.run_on_main_thread(move || {
        let Ok(gtk_window) = target.gtk_window() else {
            return;
        };
        if regions.is_empty() {
            gtk_window.input_shape_combine_region(None);
            return;
        }
        #[allow(clippy::cast_possible_truncation)]
        let rectangles: Vec<RectangleInt> = regions
            .iter()
            .map(|region| {
                RectangleInt::new(
                    region.x.floor() as i32,
                    region.y.floor() as i32,
                    region.width.ceil() as i32,
                    region.height.ceil() as i32,
                )
            })
            .collect();
        gtk_window.input_shape_combine_region(Some(&Region::create_rectangles(&rectangles)));
    });
}

/// How often the pointer is looked at close to the window: often enough that
/// a click just after moving onto a card reaches it.
#[cfg(not(target_os = "linux"))]
const WATCH_NEAR: Duration = Duration::from_millis(25);
/// The same with the pointer well away from the window.
#[cfg(not(target_os = "linux"))]
const WATCH_FAR: Duration = Duration::from_millis(100);
/// How far from the window the pointer counts as well away, logical pixels.
#[cfg(not(target_os = "linux"))]
const NEAR_MARGIN: f64 = 160.0;

/// Compare the pointer with the painted regions for as long as the palette is
/// on screen: neither macOS nor Windows lets a window name the parts of itself
/// that take clicks, and a window that lets them through is not told about
/// pointer moves either.
#[cfg(not(target_os = "linux"))]
fn watch_pointer(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            let (tx, rx) = tokio::sync::oneshot::channel();
            let on_main = app.clone();
            // Window calls from a worker each wait for the main thread; one
            // hop covers a whole look.
            let posted = app.run_on_main_thread(move || {
                let _ = tx.send(look_at_pointer(&on_main));
            });
            let next = if posted.is_ok() {
                rx.await.ok().flatten()
            } else {
                None
            };
            let Some(delay) = next else {
                break;
            };
            tokio::time::sleep(delay).await;
        }
    });
}

/// One look; returns when to look next, or `None` once there is nothing left
/// to watch.
#[cfg(not(target_os = "linux"))]
fn look_at_pointer(app: &AppHandle) -> Option<Duration> {
    let app_state = app.try_state::<AppState>()?;
    let window = app.get_webview_window("main");
    let visible = window
        .as_ref()
        .is_some_and(|window| window.is_visible().unwrap_or(false));
    let mut stage = app_state.palette_stage.lock();
    let Some(window) = window.filter(|_| visible && !stage.regions.is_empty()) else {
        stage.watching = false;
        let let_through = stage.inside.take() == Some(false);
        drop(stage);
        if let_through && let Some(window) = app.get_webview_window("main") {
            let _ = window.set_ignore_cursor_events(false);
        }
        return None;
    };
    let Some((x, y, width, height)) = super::window_commands::pointer_in_window(&window) else {
        return Some(WATCH_FAR);
    };
    let near =
        x > -NEAR_MARGIN && y > -NEAR_MARGIN && x < width + NEAR_MARGIN && y < height + NEAR_MARGIN;
    let delay = if near { WATCH_NEAR } else { WATCH_FAR };
    // A press belongs to whichever window it began in until it is released:
    // text being marked past the card's edge, or a drag in another app
    // crossing it.
    if mouse_button_held() {
        return Some(delay);
    }
    let inside = stage.regions.iter().any(|region| region.contains(x, y));
    if stage.inside == Some(inside) {
        return Some(delay);
    }
    stage.inside = Some(inside);
    drop(stage);
    let _ = window.set_ignore_cursor_events(!inside);
    let _ = window.emit_to(window.label(), crate::PALETTE_POINTER_EVENT, inside);
    Some(delay)
}

#[cfg(target_os = "macos")]
fn mouse_button_held() -> bool {
    nagori_platform_macos::mouse_button_held()
}

#[cfg(target_os = "windows")]
fn mouse_button_held() -> bool {
    nagori_platform_windows::mouse_button_held()
}

#[cfg(test)]
mod tests {
    use super::{PaletteStage, StageInsets, StageRegion};

    #[test]
    fn a_region_holds_its_near_edges_and_not_its_far_ones() {
        let region = StageRegion {
            x: 10.0,
            y: 20.0,
            width: 100.0,
            height: 50.0,
        };
        assert!(region.contains(10.0, 20.0));
        assert!(region.contains(109.9, 69.9));
        assert!(!region.contains(110.0, 30.0));
        assert!(!region.contains(30.0, 70.0));
        assert!(!region.contains(9.9, 30.0));
    }

    #[test]
    fn a_new_stage_asks_for_one_resize() {
        let stage = PaletteStage::default();
        assert!(!stage.insets().staged());
        let insets = StageInsets {
            left: 500.0,
            top: 12.0,
            right: 500.0,
            bottom: 200.0,
        };
        assert!(stage.set_insets(insets));
        assert!(stage.insets().staged());
        assert!(stage.take_resize_due());
        assert!(!stage.take_resize_due());
        // The same insets again change nothing.
        assert!(!stage.set_insets(insets));
        assert!(!stage.take_resize_due());
    }

    #[test]
    fn insets_must_be_finite_lengths() {
        assert!(StageInsets::default().is_valid());
        for left in [-1.0, f64::NAN, f64::INFINITY] {
            let insets = StageInsets {
                left,
                ..StageInsets::default()
            };
            assert!(!insets.is_valid());
        }
    }
}
