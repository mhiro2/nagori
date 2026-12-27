//! Palette and settings window control: show/hide/toggle the palette,
//! open/close the settings window, and the cursor-monitor recentre.

use nagori_core::PalettePosition;
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};

use super::palette_stage::{self, StageInsets};
use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

#[allow(clippy::needless_pass_by_value)]
#[tauri::command]
pub fn open_palette(app: AppHandle, state: State<'_, AppState>) -> CommandResult<()> {
    if refocus_kept_open_palette(&app, &state) {
        return Ok(());
    }
    state.begin_palette_session();
    show_main_palette(&app)
}

#[allow(clippy::needless_pass_by_value)]
#[tauri::command]
pub fn close_palette(app: AppHandle, state: State<'_, AppState>) -> CommandResult<()> {
    state.end_palette_session();
    hide_main_palette(&app)
}

// Tauri injects `WebviewWindow` by value into command parameters, so the
// pedantic `needless_pass_by_value` lint does not apply here.
#[allow(clippy::needless_pass_by_value)]
#[tauri::command]
pub fn toggle_palette(state: State<'_, AppState>, window: WebviewWindow) -> CommandResult<()> {
    let app = window.app_handle();
    let Some(target) = app.get_webview_window("main") else {
        return Ok(());
    };
    if refocus_kept_open_palette(app, &state) {
        Ok(())
    } else if target.is_visible().unwrap_or(false) {
        state.end_palette_session();
        hide_main_palette(app)
    } else {
        // Capture frontmost before we steal focus — see
        // `AppState::begin_palette_session`.
        state.begin_palette_session();
        show_main_palette(app)
    }
}

/// Bring a palette kept open back to the keyboard instead of opening or
/// toggling it: the shortcut (or tray item) pressed while the user works in
/// another app means "use the palette again", not "close it". The app in
/// front right now becomes the paste target before the palette takes focus.
/// Returns `false`, changing nothing, unless the palette is visible, kept open
/// and not already focused — then the caller's usual open / toggle applies
/// (a focused palette kept open still toggles closed).
pub(crate) fn refocus_kept_open_palette(app: &AppHandle, state: &AppState) -> bool {
    let Some(window) = app.get_webview_window("main") else {
        return false;
    };
    if !state.open_palette_kept_open()
        || !window.is_visible().unwrap_or(false)
        || window.is_focused().unwrap_or(false)
    {
        return false;
    }
    state.retarget_kept_open_palette();
    let _ = window.set_focus();
    true
}

/// Keep the palette `session` showing open after its pastes and copies and
/// while the user works in other apps (`kept`), or let it close after its
/// next action again. Returns whether it is kept open now: `false` once the
/// showing ended. Without a number (not learned yet) the open showing is
/// meant. Never carried over to the next showing.
#[allow(clippy::needless_pass_by_value)]
#[tauri::command]
pub fn set_palette_kept_open(state: State<'_, AppState>, session: Option<u64>, kept: bool) -> bool {
    let ticket = match session {
        Some(id) => crate::state::PaletteTicket::from_id(id),
        None => match state.palette_ticket() {
            Some(ticket) => ticket,
            None => return false,
        },
    };
    state.set_palette_kept_open(ticket, kept)
}

/// The number of the palette showing on screen (`PaletteTicket::id`), or
/// `None` while the palette is not open. The palette learns it each time it is
/// shown and uses it to tie its pastes, the failure notices they raise and its
/// placement requests to that one showing.
#[allow(clippy::needless_pass_by_value)]
#[tauri::command]
pub fn current_palette_session(state: State<'_, AppState>) -> Option<u64> {
    state.palette_ticket().map(crate::state::PaletteTicket::id)
}

/// Whether the `session` showing (`current_palette_session`) was placed with
/// the pointer over its rows. The palette holds row clicks until it has
/// aligned such a showing, and asks here because its own settings can lag a
/// change of the setting.
#[allow(clippy::needless_pass_by_value)]
#[tauri::command]
pub fn palette_placed_at_pointer(state: State<'_, AppState>, session: u64) -> bool {
    state.placed_at_pointer(crate::state::PaletteTicket::from_id(session))
}

#[allow(clippy::needless_pass_by_value)]
#[tauri::command]
pub fn hide_palette(window: WebviewWindow, state: State<'_, AppState>) -> CommandResult<()> {
    // Mirror `close_palette` / `toggle_palette`: dropping the palette also
    // ends its session, discarding the captured frontmost snapshot so a later
    // open re-captures from scratch rather than restoring stale focus, and
    // stopping a paste still in flight from this showing. End it before the
    // hide so nothing observes a hidden palette with a live session.
    state.end_palette_session();
    let app = window.app_handle();
    hide_main_palette(app)
}

fn show_main_palette(app: &AppHandle) -> CommandResult<()> {
    if let Some(target) = app.get_webview_window("main") {
        recenter_palette_on_cursor_monitor(&target);
        target
            .show()
            .and_then(|()| target.set_focus())
            .map_err(|err| CommandError::internal(err.to_string()))?;
    }
    Ok(())
}

/// Re-center the palette on whichever monitor currently holds the mouse
/// cursor, leaving it ready for `show()`.
///
/// `tauri.conf.json` declares the `main` window with `"center": true`, but
/// Tauri only honours that on the *primary* monitor at creation time and the
/// window keeps its position across hide/show. On a multi-monitor setup the
/// palette would therefore always reappear on the primary display rather than
/// the screen the user is working on, so we recompute the centered position
/// from the cursor's monitor on every open. Cursor — rather than the focused
/// app window — because it is the only signal Tauri exposes portably: Wayland
/// structurally withholds other surfaces' geometry from non-compositor
/// clients (see `nagori-platform`'s `frontmost_app` notes).
///
/// Coordinate spaces differ by platform and we have to honour each toolkit's
/// native expectations, otherwise the palette lands on the wrong monitor or
/// off-center under mixed-DPI:
/// - **macOS and Linux/GTK** position windows in a unified *logical points*
///   space. `cursor_position()` reports physical pixels (logical × scale), but
///   `monitor_from_point` hit-tests in logical units (`CGDisplayBounds` on
///   macOS, `gdk_display_get_monitor_at_point` on GTK), so we scale the cursor
///   back to points before the lookup and center in logical units, handing
///   `set_position` a `LogicalPosition`. That sidesteps the toolkit's
///   physical→logical round-trip, which divides by the window's *current*
///   monitor scale and would mis-center when the target monitor differs.
///   (macOS scales the cursor by the *primary* monitor; X11/GTK applies one
///   global `GDK_SCALE` across monitors — so the primary monitor's scale is
///   the right divisor on both.)
/// - **Windows** uses a unified *physical pixel* space end to end
///   (`MonitorFromPoint` + `SetWindowPos`), so cursor, monitor geometry, and
///   `set_position` all stay in physical pixels.
///
/// Best-effort: any probe failure leaves the window where it was so the
/// palette still opens. Falls back from the cursor's monitor to the window's
/// current monitor and finally the primary monitor. On Wayland `cursor_position`
/// is unavailable and `set_position` is a no-op, so the compositor keeps owning
/// placement regardless.
///
/// The cursor's monitor rather than the active window's: the active window's
/// geometry needs per-platform window-list access (and Wayland withholds it
/// outright), while the cursor is where the user's attention already is when
/// they press the hotkey, and the two agree in the common single-app-per-screen
/// case.
pub(crate) fn recenter_palette_on_cursor_monitor(window: &WebviewWindow) {
    place_palette_for_open(window, None, None);
}

/// Place the palette as a showing opens it — centred on, or at the pointer
/// within, the monitor under the pointer (see
/// [`recenter_palette_on_cursor_monitor`]) — optionally resizing it to
/// `width` logical pixels first and giving it the stage `insets` of its
/// layout, for a layout that differs from the one the window has.
pub(crate) fn place_palette_for_open(
    window: &WebviewWindow,
    width: Option<f64>,
    insets: Option<StageInsets>,
) {
    let geometry = showing_pointer(window).and_then(|(pointer, monitor)| {
        let geometry = window_geometry(window, &monitor)?;
        Some((pointer, monitor, geometry))
    });
    let Some((pointer, monitor, (area, frame, scale))) = geometry else {
        // Nothing to place by, but the layout still changes.
        if let Some(insets) = insets {
            set_stage(window, insets);
        }
        return;
    };
    let area = match insets {
        Some(insets) if set_stage(window, insets) => work_area(&monitor, insets),
        _ => area,
    };
    let target_scale = target_monitor_scale(&monitor, scale);
    // The size the window has on the target monitor: on Windows a window moved
    // to a monitor of another scale is resized by that ratio. A requested
    // width replaces it, and is compared against it, so a narrower or wider
    // layout is actually applied.
    let current = Rect {
        width: rescale(frame.width, scale, target_scale),
        height: rescale(frame.height, scale, target_scale),
        ..frame
    };
    let at = match palette_position(window) {
        PalettePosition::Center => None,
        PalettePosition::Last => saved_origin(window, &monitor, area),
        PalettePosition::Pointer => {
            if let Some(state) = window.try_state::<AppState>() {
                state.note_placed_at_pointer();
            }
            let (anchor_x, anchor_y) = pointer_anchor(window);
            Some((
                anchor_x.mul_add(-target_scale, pointer.0),
                anchor_y.mul_add(-target_scale, pointer.1),
            ))
        }
    };
    let target = plan_open(area, current, width.map(|width| width * target_scale), at);
    apply_frame(window, current, target, target_scale);
}

/// Where a showing places a window that currently measures `current`: at
/// `width` when the layout asks for one (else its own width), centred in
/// `area` or, given `at`, with its top-left corner there — moved in from the
/// edges only as far as needed.
pub(crate) fn plan_open(
    area: Rect,
    current: Rect,
    width: Option<f64>,
    at: Option<(f64, f64)>,
) -> Rect {
    let width = width.unwrap_or(current.width);
    match at {
        None => fit_centered(area, width, current.height),
        Some((x, y)) => fit_at(area, x, y, width, current.height),
    }
}

/// Whether moving a window from `current` to `target` changes its size.
pub(crate) fn needs_resize(current: Rect, target: Rect) -> bool {
    (target.width - current.width).abs() >= 1.0 || (target.height - current.height).abs() >= 1.0
}

/// The pointer, in the space `monitor_from_point` and window placement use
/// on this platform (see [`recenter_palette_on_cursor_monitor`]).
fn read_pointer(window: &WebviewWindow) -> Option<(f64, f64)> {
    let cursor = window.cursor_position().ok()?;
    // Logical points on macOS/GTK, physical pixels on Windows.
    #[cfg(not(target_os = "windows"))]
    {
        let primary_scale = window
            .primary_monitor()
            .ok()
            .flatten()
            .map_or(1.0, |monitor| monitor.scale_factor());
        Some((cursor.x / primary_scale, cursor.y / primary_scale))
    }
    #[cfg(target_os = "windows")]
    {
        Some((cursor.x, cursor.y))
    }
}

/// The monitor under `point`, falling back to the window's, then the primary
/// one.
fn monitor_at(window: &WebviewWindow, point: (f64, f64)) -> Option<tauri::Monitor> {
    window
        .monitor_from_point(point.0, point.1)
        .ok()
        .flatten()
        .or_else(|| window.current_monitor().ok().flatten())
        .or_else(|| window.primary_monitor().ok().flatten())
}

/// The pointer the open showing is placed by, and the monitor under it: where
/// the pointer was when the showing was first placed (recorded then), so a
/// later placement for the same showing never follows a pointer the user has
/// since moved on with.
fn showing_pointer(window: &WebviewWindow) -> Option<((f64, f64), tauri::Monitor)> {
    let recorded = window
        .app_handle()
        .try_state::<AppState>()
        .and_then(|state| state.open_pointer_or(|| read_pointer(window)));
    let point = recorded.or_else(|| read_pointer(window))?;
    Some((point, monitor_at(window, point)?))
}

/// The factor that turns logical lengths into placement units on the target
/// monitor. On Windows that is the target monitor's scale — the window may
/// still carry the scale of the monitor it was hidden on; on macOS / GTK
/// placement is in logical points already.
#[cfg_attr(not(target_os = "windows"), allow(clippy::missing_const_for_fn))]
fn target_monitor_scale(monitor: &tauri::Monitor, window_scale: f64) -> f64 {
    #[cfg(target_os = "windows")]
    {
        let _ = window_scale;
        monitor.scale_factor()
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = monitor;
        window_scale
    }
}

/// `length` in units of scale `from` re-expressed at scale `to`: the size a
/// window keeps when it moves between monitors of different scales.
pub(crate) fn rescale(length: f64, from: f64, to: f64) -> f64 {
    if from > 0.0 {
        length / from * to
    } else {
        length
    }
}

/// Where the pointer should land in the palette: the palette's last
/// measurement, or an estimate of the first row's text below the search box
/// until there is one.
fn pointer_anchor(window: &WebviewWindow) -> (f64, f64) {
    window
        .app_handle()
        .try_state::<AppState>()
        .and_then(|state| {
            *state
                .palette_pointer_anchor
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        })
        .unwrap_or(DEFAULT_POINTER_ANCHOR)
}

/// Move the palette so the pointer position it was opened at sits at
/// (`x`, `y`) logical points from its top-left corner — the middle of the
/// highlighted row's text, which the palette measures once it has laid out the
/// rows it opened with (a pin header, kept filters or a resumed search shift
/// them). `session` is the showing the measurement was taken in
/// (`current_palette_session`): a request from an earlier showing, or one
/// arriving after the palette closed, changes nothing. The pointer used is the
/// one recorded when the showing was placed, never a fresh read, so the window
/// does not chase a pointer the user has started moving. Moves only as far as
/// the work area allows, and only when the palette opens at the pointer; the
/// measurement is kept for the next opening's first placement either way.
#[allow(clippy::needless_pass_by_value)]
#[tauri::command]
pub fn align_palette_to_pointer(
    window: WebviewWindow,
    state: State<'_, AppState>,
    session: u64,
    x: f64,
    y: f64,
) -> CommandResult<bool> {
    if !x.is_finite() || !y.is_finite() || x < 0.0 || y < 0.0 {
        return Err(CommandError::invalid_input(
            "pointer anchor must be a non-negative position",
        ));
    }
    let ticket = crate::state::PaletteTicket::from_id(session);
    if !state.palette_session_is_current(ticket) {
        return Ok(false);
    }
    // Measured from the window's corner; the geometry is the list's.
    let insets = palette_stage::insets_of(&window);
    let (x, y) = (x - insets.left, y - insets.top);
    *state
        .palette_pointer_anchor
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((x, y));
    if palette_position(&window) != PalettePosition::Pointer || state.palette_moved_by_user() {
        return Ok(false);
    }
    let Some(pointer) = state.open_pointer(ticket) else {
        return Ok(false);
    };
    let Some(monitor) = monitor_at(&window, pointer) else {
        return Ok(false);
    };
    let Some((area, frame, scale)) = window_geometry(&window, &monitor) else {
        return Ok(false);
    };
    let target_scale = target_monitor_scale(&monitor, scale);
    let fitted = Rect {
        width: rescale(frame.width, scale, target_scale),
        height: rescale(frame.height, scale, target_scale),
        ..frame
    };
    let wanted = (
        x.mul_add(-target_scale, pointer.0),
        y.mul_add(-target_scale, pointer.1),
    );
    let target = fit_at(area, wanted.0, wanted.1, fitted.width, fitted.height);
    // The OS can refuse the move; then the row was not put under the pointer.
    let applied = apply_frame(&window, fitted, target, target_scale);
    Ok(applied && lands_at(target, wanted))
}

/// Start dragging the palette `session` showing with the mouse button held on
/// its top area. From then on the showing stays where the user puts it: size
/// changes keep its top-left corner rather than placing it again. The next
/// showing opens where the settings say. Returns `false`, not moving
/// anything, when `session` is no longer the open showing.
#[allow(clippy::needless_pass_by_value)]
#[tauri::command]
pub fn drag_palette(
    window: WebviewWindow,
    state: State<'_, AppState>,
    session: u64,
) -> CommandResult<bool> {
    if !state.note_palette_moved(crate::state::PaletteTicket::from_id(session)) {
        return Ok(false);
    }
    window
        .start_dragging()
        .map_err(|err| CommandError::internal(err.to_string()))?;
    Ok(true)
}

/// Whether the open showing keeps the place the user dragged it to.
fn moved_by_user(window: &WebviewWindow) -> bool {
    window
        .app_handle()
        .try_state::<AppState>()
        .is_some_and(|state| state.palette_moved_by_user())
}

/// Whether `target` sits where it was wanted, so the measured row is under the
/// pointer — not moved aside to stay within the work area (near a screen
/// edge), which leaves another row there.
fn lands_at(target: Rect, wanted: (f64, f64)) -> bool {
    (target.x - wanted.0).abs() < 0.5 && (target.y - wanted.1).abs() < 0.5
}

/// Where the user wants the palette, from the settings snapshot. Reads the
/// in-memory watch, so it costs no storage round-trip on the show path.
fn palette_position(window: &WebviewWindow) -> PalettePosition {
    window
        .app_handle()
        .try_state::<AppState>()
        .map_or_else(PalettePosition::default, |state| {
            state.runtime.current_settings().palette_position
        })
}

/// The key a monitor's saved palette place is stored under: its name with
/// its origin in the arrangement, so two displays of the same model (which
/// share a name) keep their own places. Rearranging the displays moves the
/// origin, and the palette then opens centred until it is dragged again.
fn monitor_key(monitor: &tauri::Monitor) -> String {
    let origin = monitor.position();
    format!(
        "{}@{},{}",
        monitor.name().map_or("", String::as_str),
        origin.x,
        origin.y
    )
}

/// Where the palette's top-left corner goes on `monitor` (work area `area`)
/// under `PalettePosition::Last`: the place the user last dragged it to
/// there, or `None` (centre it) on a monitor it was never dragged on.
/// `plan_open` then moves it in from the edges as far as the current work
/// area and palette size need.
fn saved_origin(
    window: &WebviewWindow,
    monitor: &tauri::Monitor,
    area: Rect,
) -> Option<(f64, f64)> {
    let state = window.app_handle().try_state::<AppState>()?;
    let (dx, dy) = state.palette_places.offset_on(&monitor_key(monitor))?;
    Some((area.x + dx, area.y + dy))
}

/// After the palette moved: when the user dragged this showing and the
/// palette opens at its last place, remember at once where it now is on the
/// monitor it is on (so hiding it straight after the drag keeps the place),
/// and write the places to disk once a burst of moves has settled.
///
/// One writer at a time: a move made while a save is still running (a slow
/// disk can take longer than the settle delay) is left to that writer, which
/// goes round again for it instead of a second writer racing the first.
pub(crate) fn note_palette_moved(app: &AppHandle) {
    let (Some(state), Some(window)) = (app.try_state::<AppState>(), app.get_webview_window("main"))
    else {
        return;
    };
    // The room beside the list changed with its place.
    if state.palette_stage.insets().staged() {
        let _ = window.emit_to(window.label(), crate::PALETTE_MOVED_EVENT, ());
    }
    if state.runtime.current_settings().palette_position != PalettePosition::Last
        || !state.palette_moved_by_user()
    {
        return;
    }
    let Some(monitor) = window.current_monitor().ok().flatten() else {
        return;
    };
    let Some((area, frame, _)) = window_geometry(&window, &monitor) else {
        return;
    };
    if !state
        .palette_places
        .remember(&monitor_key(&monitor), (frame.x - area.x, frame.y - area.y))
        || !state.palette_places.claim_writer()
    {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(PALETTE_PLACE_SETTLE).await;
            let writer = app.clone();
            let saved = tokio::task::spawn_blocking(move || {
                writer
                    .try_state::<AppState>()
                    .is_none_or(|state| state.palette_places.save_if_dirty())
            })
            .await
            .unwrap_or(false);
            let Some(state) = app.try_state::<AppState>() else {
                return;
            };
            if !state.palette_places.finish_writer(saved) {
                return;
            }
        }
    });
}

/// How long the palette's place must stay put before it is written to disk.
const PALETTE_PLACE_SETTLE: std::time::Duration = std::time::Duration::from_millis(300);

/// Where the pointer lands before the palette has measured itself: the middle
/// of the first row's text with no pin header or filter row above it — the
/// search box (58) and two hairlines, then half a 40px row; across, the row
/// inset, padding, the 24px source icon and its gap, plus a little way into
/// the text, clear of the row's checkbox and pin controls.
const DEFAULT_POINTER_ANCHOR: (f64, f64) = (74.0, 80.0);

/// A `width` x `height` frame with its top-left corner at (`x`, `y`), shrunk
/// to fit `area` and moved only as far as needed to stay inside it.
pub(crate) fn fit_at(area: Rect, x: f64, y: f64, width: f64, height: f64) -> Rect {
    let width = width.min(area.width).max(0.0);
    let height = height.min(area.height).max(0.0);
    Rect {
        x: x.min(area.x + area.width - width).max(area.x),
        y: y.min(area.y + area.height - height).max(area.y),
        width,
        height,
    }
}

/// Size the palette to `height` logical pixels — the height its content asks
/// for at the configured number of visible rows — within the work area of the
/// monitor it is on, then re-centre it there, or, when it opens at the
/// pointer or the user dragged it, keep its top-left corner (moving only to
/// stay on screen). The width is left as is.
#[allow(clippy::needless_pass_by_value)]
#[tauri::command]
pub fn fit_palette_height(window: WebviewWindow, height: f64) -> CommandResult<()> {
    if !height.is_finite() || height <= 0.0 {
        return Err(CommandError::invalid_input(
            "palette height must be a positive number",
        ));
    }
    let Some(monitor) = palette_monitor(&window) else {
        return Ok(());
    };
    let centred = !moved_by_user(&window)
        && match palette_position(&window) {
            PalettePosition::Center => true,
            PalettePosition::Pointer => false,
            // Opened at a saved place: keep its corner, like the pointer.
            PalettePosition::Last => window_geometry(&window, &monitor)
                .and_then(|(area, _, _)| saved_origin(&window, &monitor, area))
                .is_none(),
        };
    if centred {
        place_in_work_area(&window, &monitor, Some(height));
    } else if let Some((area, frame, scale)) = window_geometry(&window, &monitor) {
        let target = fit_at(area, frame.x, frame.y, frame.width, height * scale);
        apply_frame(&window, frame, target, scale);
    }
    Ok(())
}

/// An axis-aligned rectangle in one coordinate space (logical points on
/// macOS / GTK, physical pixels on Windows — see
/// [`recenter_palette_on_cursor_monitor`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Centre a window of `width` x `height` in `area`, shrinking it to fit. The
/// area is the monitor's *work area*, so the palette never opens under the
/// menu bar, the Dock or the taskbar, and a palette sized for a larger screen
/// (or for more rows than this one has room for) still fits whole.
pub(crate) fn fit_centered(area: Rect, width: f64, height: f64) -> Rect {
    let width = width.min(area.width).max(0.0);
    let height = height.min(area.height).max(0.0);
    Rect {
        x: area.x + (area.width - width) / 2.0,
        y: area.y + (area.height - height) / 2.0,
        width,
        height,
    }
}

impl Rect {
    /// The frame left when `insets` are taken off, at `scale`.
    fn without(self, insets: StageInsets, scale: f64) -> Self {
        Self {
            x: insets.left.mul_add(scale, self.x),
            y: insets.top.mul_add(scale, self.y),
            width: (-(insets.left + insets.right)).mul_add(scale, self.width),
            height: (-(insets.top + insets.bottom)).mul_add(scale, self.height),
        }
    }

    /// The frame with `insets` around it, at `scale`.
    fn with(self, insets: StageInsets, scale: f64) -> Self {
        Self {
            x: insets.left.mul_add(-scale, self.x),
            y: insets.top.mul_add(-scale, self.y),
            width: (insets.left + insets.right).mul_add(scale, self.width),
            height: (insets.top + insets.bottom).mul_add(scale, self.height),
        }
    }
}

/// Give the palette the stage of its layout. Returns whether it changed; the
/// next [`apply_frame`] then sizes the window for it. Read the geometry first:
/// the window still has the size of the old one.
fn set_stage(window: &WebviewWindow, insets: StageInsets) -> bool {
    let changed = window
        .try_state::<AppState>()
        .is_some_and(|state| state.palette_stage.set_insets(insets));
    if changed {
        palette_stage::dress(window, insets);
    }
    changed
}

/// The part of `monitor` a palette with the stage `insets` may lie in, in the
/// space [`window_geometry`] reports: its work area, less the clear space
/// above the list. The stage may hang over every other edge, but macOS moves a
/// window that reaches into the menu bar back down, and the list with it.
fn work_area(monitor: &tauri::Monitor, insets: StageInsets) -> Rect {
    let area = monitor.work_area();
    let scale = monitor.scale_factor();
    #[cfg(not(target_os = "windows"))]
    let (unit, top) = (scale, insets.top);
    #[cfg(target_os = "windows")]
    let (unit, top) = (1.0, insets.top * scale);
    Rect {
        x: f64::from(area.position.x) / unit,
        y: f64::from(area.position.y) / unit + top,
        width: f64::from(area.size.width) / unit,
        height: f64::from(area.size.height) / unit - top,
    }
}

/// The monitor's work area and the window's frame in the space `set_position`
/// takes on this platform (logical points on macOS / GTK, physical pixels on
/// Windows — see [`recenter_palette_on_cursor_monitor`]), plus the factor
/// that turns a logical size the frontend asks for into that space. On a stage
/// the frame is the list's, which is what the user sees and places. `None`
/// when a probe fails or the window reports a degenerate size: a window that
/// hasn't been realized yet (notably GTK before the first map) can, and
/// placing off that would scatter the palette, so callers leave it be.
fn window_geometry(window: &WebviewWindow, monitor: &tauri::Monitor) -> Option<(Rect, Rect, f64)> {
    let size = window.outer_size().ok()?;
    if size.width == 0 || size.height == 0 {
        return None;
    }
    let position = window.outer_position().ok()?;
    let insets = palette_stage::insets_of(window);
    // The window's logical size is invariant across monitors, so on macOS and
    // GTK it is derived from its own scale, whatever the monitor's.
    let window_scale = window
        .scale_factor()
        .unwrap_or_else(|_| monitor.scale_factor());
    #[cfg(not(target_os = "windows"))]
    let (unit, scale) = (window_scale, 1.0);
    #[cfg(target_os = "windows")]
    let (unit, scale) = (1.0, window_scale);
    let frame = Rect {
        x: f64::from(position.x) / unit,
        y: f64::from(position.y) / unit,
        width: f64::from(size.width) / unit,
        height: f64::from(size.height) / unit,
    };
    Some((
        work_area(monitor, insets),
        frame.without(insets, scale),
        scale,
    ))
}

/// The pointer in logical pixels from the window's top-left corner, stage
/// included, with the window's logical size.
#[cfg(not(target_os = "linux"))]
pub(super) fn pointer_in_window(window: &WebviewWindow) -> Option<(f64, f64, f64, f64)> {
    let pointer = read_pointer(window)?;
    let position = window.outer_position().ok()?;
    let size = window.outer_size().ok()?;
    let window_scale = window.scale_factor().ok()?;
    #[cfg(target_os = "macos")]
    let scale = 1.0;
    #[cfg(target_os = "windows")]
    let scale = window_scale;
    let origin_unit = window_scale / scale;
    Some((
        (pointer.0 - f64::from(position.x) / origin_unit) / scale,
        (pointer.1 - f64::from(position.y) / origin_unit) / scale,
        f64::from(size.width) / window_scale,
        f64::from(size.height) / window_scale,
    ))
}

/// Move and resize `window` to `target`, in the space [`window_geometry`]
/// reports, with `scale` the factor that turns logical lengths into it there.
/// The size is only set when it or the stage changes, so a plain re-centre
/// never fights a size the user dragged.
fn apply_frame(window: &WebviewWindow, current: Rect, target: Rect, scale: f64) -> bool {
    let stage_changed = window.label() == "main"
        && window
            .try_state::<AppState>()
            .is_some_and(|state| state.palette_stage.take_resize_due());
    let resized = stage_changed || needs_resize(current, target);
    let target = target.with(palette_stage::insets_of(window), scale);
    #[cfg(not(target_os = "windows"))]
    {
        let sized = !resized
            || window
                .set_size(tauri::LogicalSize::new(target.width, target.height))
                .is_ok();
        let moved = window
            .set_position(tauri::LogicalPosition::new(target.x, target.y))
            .is_ok();
        sized && moved
    }
    #[cfg(target_os = "windows")]
    {
        // Move first: a window moved onto a monitor of another scale is
        // resized by the ratio as it arrives, so a size set beforehand (in the
        // target monitor's pixels) would be scaled a second time.
        let moved = window
            .set_position(tauri::PhysicalPosition::new(
                target.x.round(),
                target.y.round(),
            ))
            .is_ok();
        let sized = !resized
            || window
                .set_size(tauri::PhysicalSize::new(
                    target.width.round(),
                    target.height.round(),
                ))
                .is_ok();
        moved && sized
    }
}

/// Fit and centre `window` in `monitor`'s work area. `height` (logical
/// pixels) replaces the window's current height when given. Best-effort, like
/// the callers: a failed probe leaves the window as it was.
fn place_in_work_area(window: &WebviewWindow, monitor: &tauri::Monitor, height: Option<f64>) {
    let Some((area, frame, scale)) = window_geometry(window, monitor) else {
        return;
    };
    let wanted_height = height.map_or(frame.height, |h| h * scale);
    let target = fit_centered(area, frame.width, wanted_height);
    apply_frame(window, frame, target, scale);
}

/// Resize `frame` to `width` keeping its left edge, so content laid out from
/// the left stays put, and shift it only as far as needed to stay inside
/// `area`. Height and vertical position are kept.
pub(crate) fn resize_from_left(area: Rect, frame: Rect, width: f64) -> Rect {
    let width = width.min(area.width).max(0.0);
    let x = frame.x.min(area.x + area.width - width).max(area.x);
    Rect {
        x,
        y: frame.y,
        width,
        height: frame.height,
    }
}

/// Set the palette's width to `width` logical pixels, with `insets` of clear
/// space around it (see `palette_stage`). With `recenter` the palette is
/// placed again as a showing opens it (centred, or at the pointer) — a fresh
/// showing, or another layout — unless the user dragged this showing;
/// otherwise it keeps its left edge.
#[allow(clippy::needless_pass_by_value)]
#[tauri::command]
pub fn fit_palette_width(
    window: WebviewWindow,
    width: f64,
    recenter: bool,
    insets: StageInsets,
) -> CommandResult<()> {
    if !width.is_finite() || width <= 0.0 {
        return Err(CommandError::invalid_input(
            "palette width must be a positive number",
        ));
    }
    if !insets.is_valid() {
        return Err(CommandError::invalid_input(
            "palette insets must be lengths",
        ));
    }
    if recenter && !moved_by_user(&window) {
        place_palette_for_open(&window, Some(width), Some(insets));
        return Ok(());
    }
    let Some(monitor) = palette_monitor(&window) else {
        return Ok(());
    };
    let Some((_, frame, scale)) = window_geometry(&window, &monitor) else {
        return Ok(());
    };
    set_stage(&window, insets);
    let target = resize_from_left(work_area(&monitor, insets), frame, width * scale);
    apply_frame(&window, frame, target, scale);
    Ok(())
}

/// The monitor the palette is on, else the primary one.
fn palette_monitor(window: &WebviewWindow) -> Option<tauri::Monitor> {
    window
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| window.primary_monitor().ok().flatten())
}

/// Logical pixels between the palette's edges and those of the work area it is
/// on; negative where it hangs over one.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct PaletteRoom {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

/// See [`PaletteRoom`]; `area` and `frame` in units of `scale` per logical
/// pixel.
fn room_around(area: Rect, frame: Rect, scale: f64) -> PaletteRoom {
    PaletteRoom {
        left: (frame.x - area.x) / scale,
        top: (frame.y - area.y) / scale,
        right: (area.x + area.width - frame.x - frame.width) / scale,
        bottom: (area.y + area.height - frame.y - frame.height) / scale,
    }
}

/// How much of the screen is left around the list, which is what a preview
/// beside it has to fit in. `None` when the platform does not say where the
/// window is (Wayland): the palette then goes by its window alone.
#[allow(clippy::needless_pass_by_value)]
#[tauri::command]
pub fn palette_room(window: WebviewWindow) -> Option<PaletteRoom> {
    #[cfg(target_os = "linux")]
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        return None;
    }
    let (_, frame, scale) = window_geometry(&window, &palette_monitor(&window)?)?;
    let area = work_area(&palette_monitor(&window)?, StageInsets::default());
    Some(room_around(area, frame, scale))
}

pub(super) fn hide_main_palette(app: &AppHandle) -> CommandResult<()> {
    if let Some(target) = app.get_webview_window("main") {
        hide_palette_window(&target).map_err(|err| CommandError::internal(err.to_string()))?;
    }
    Ok(())
}

/// Hide the palette window and tell its webview it is no longer on screen
/// ([`crate::PALETTE_HIDDEN_EVENT`]). Every native hide of the palette goes
/// through here, so this is also where a search being paged through ends: the
/// next opening searches afresh.
pub(crate) fn hide_palette_window(window: &WebviewWindow) -> tauri::Result<()> {
    window.hide()?;
    palette_stage::forget_regions(window);
    if let Some(state) = window.try_state::<AppState>() {
        state.runtime.close_search_session();
    }
    let _ = window.emit_to(window.label(), crate::PALETTE_HIDDEN_EVENT, ());
    Ok(())
}

/// Where a window measuring `frame` goes on a display with work area `area`:
/// left where it is when it already lies wholly inside (the user may have
/// placed it there by hand), otherwise centred there and shrunk to fit — it
/// was on another display, one that has since been unplugged, or one whose
/// resolution changed under it.
#[cfg(target_os = "macos")]
pub(crate) fn keep_or_centre(area: Rect, frame: Rect) -> Rect {
    let inside = frame.x >= area.x
        && frame.y >= area.y
        && frame.x + frame.width <= area.x + area.width
        && frame.y + frame.height <= area.y + area.height;
    if inside {
        frame
    } else {
        fit_centered(area, frame.width, frame.height)
    }
}

/// Put a decorated window (Settings, the permissions window) on the display
/// the user is working on before it is ordered front: the display of
/// `source`, the window it was opened from — the palette may have been
/// dragged away from the pointer — or, with no source (the tray, first
/// launch), the display under the pointer. A position the user chose on that
/// display is kept. Showing it then brings it to that display's current Space
/// (see `nagori_platform_macos::join_active_space`). Best-effort: a failed
/// probe leaves the window where it was.
#[cfg(target_os = "macos")]
pub(crate) fn place_on_working_display(target: &WebviewWindow, source: Option<&WebviewWindow>) {
    let monitor = source
        .and_then(|window| window.current_monitor().ok().flatten())
        .or_else(|| monitor_at(target, read_pointer(target)?));
    let Some(monitor) = monitor else {
        return;
    };
    let Some((area, frame, _)) = window_geometry(target, &monitor) else {
        return;
    };
    let placed = keep_or_centre(area, frame);
    if needs_resize(frame, placed) {
        // `set_size` takes the content size while the frame includes the
        // title bar, so take the difference off.
        let scale = target.scale_factor().unwrap_or(1.0);
        let Ok(inner) = target.inner_size() else {
            return;
        };
        let chrome_w = frame.width - f64::from(inner.width) / scale;
        let chrome_h = frame.height - f64::from(inner.height) / scale;
        let _ = target.set_size(tauri::LogicalSize::new(
            (placed.width - chrome_w).max(0.0),
            (placed.height - chrome_h).max(0.0),
        ));
    }
    if !lands_at(frame, (placed.x, placed.y)) {
        let _ = target.set_position(tauri::LogicalPosition::new(placed.x, placed.y));
    }
}

/// Let `window` follow the user across Spaces (see
/// `nagori_platform_macos::join_active_space`). Runs on the main thread, as
/// `AppKit` requires; posted from a worker it is applied before any later
/// show of the window, which goes through the same event loop.
#[cfg(target_os = "macos")]
pub(crate) fn join_active_space(window: &WebviewWindow) {
    let target = window.clone();
    let _ = window.run_on_main_thread(move || {
        if let Ok(raw) = target.ns_window() {
            // SAFETY: on the main thread, and `target` keeps the window alive
            // for this call.
            #[allow(unsafe_code)]
            unsafe {
                nagori_platform_macos::join_active_space(raw);
            }
        }
    });
}

/// Show Settings on the display the user works on (see
/// [`place_on_working_display`]) — placed before it is ordered front, so it
/// never flashes on the old display or Space — then end the palette's
/// showing. `source` is the window it was opened from, `None` from the tray.
pub(crate) fn show_settings_window(
    app: &AppHandle,
    source: Option<&WebviewWindow>,
) -> CommandResult<()> {
    #[cfg(not(target_os = "macos"))]
    let _ = source;
    let target = app.get_webview_window("settings").ok_or_else(|| {
        CommandError::internal("settings window is not registered in tauri.conf.json".to_string())
    })?;
    #[cfg(target_os = "macos")]
    place_on_working_display(&target, source);
    target
        .show()
        .and_then(|()| target.unminimize())
        .and_then(|()| target.set_focus())
        .map_err(|err| CommandError::internal(err.to_string()))?;
    if let Some(palette) = app.get_webview_window("main") {
        // Hiding the palette here ends its showing like any other dismissal.
        if let Some(state) = app.try_state::<AppState>() {
            state.end_palette_session();
        }
        let _ = hide_palette_window(&palette);
    }
    Ok(())
}

fn hide_settings_window(app: &AppHandle) -> CommandResult<()> {
    let target = app.get_webview_window("settings").ok_or_else(|| {
        CommandError::internal("settings window is not registered in tauri.conf.json".to_string())
    })?;
    target
        .hide()
        .map_err(|err| CommandError::internal(err.to_string()))?;
    Ok(())
}

#[allow(clippy::needless_pass_by_value)]
#[tauri::command]
pub fn open_settings(window: WebviewWindow, route: Option<String>) -> CommandResult<()> {
    let app = window.app_handle();
    show_settings_window(app, Some(&window))?;
    // Emit *after* the window is shown so the Settings webview is mounted
    // and its `nagori://navigate` listener is attached. `emit_to` scopes
    // the broadcast to the Settings window only — the palette's own
    // navigate handler (App.svelte) would otherwise interpret a tab name
    // as a view name and ignore it, but routing keeps the wire clean.
    if let Some(route) = route {
        let _ = app.emit_to("settings", crate::NAVIGATE_EVENT, route);
    }
    Ok(())
}

#[allow(clippy::needless_pass_by_value)]
#[tauri::command]
pub fn close_settings(window: WebviewWindow) -> CommandResult<()> {
    hide_settings_window(window.app_handle())
}

#[cfg(test)]
mod placement_tests {
    use super::{
        PaletteRoom, Rect, StageInsets, fit_at, fit_centered, lands_at, needs_resize, plan_open,
        rescale, resize_from_left, room_around,
    };

    const AREA: Rect = Rect {
        x: 0.0,
        y: 25.0,
        width: 1440.0,
        height: 875.0,
    };

    #[cfg(target_os = "macos")]
    #[test]
    fn a_window_keeps_a_place_on_its_display_and_is_centred_elsewhere() {
        let frame = Rect {
            x: 70.0,
            y: 60.0,
            width: 760.0,
            height: 620.0,
        };
        // Already on the display: the user's position stays.
        assert_eq!(super::keep_or_centre(AREA, frame), frame);
        // Another display (left of the primary): centred there.
        let left = Rect { x: -1440.0, ..AREA };
        let placed = super::keep_or_centre(left, frame);
        assert_eq!((placed.x, placed.y), (-1100.0, 152.5));
        assert!(!needs_resize(frame, placed));
        // A display smaller than the window: shrunk to its work area.
        let small = Rect {
            width: 700.0,
            height: 550.0,
            ..left
        };
        assert_eq!(super::keep_or_centre(small, frame), small);
        // Partly off the display (it was resized or unplugged): centred.
        let hanging = Rect { x: 1000.0, ..frame };
        let placed = super::keep_or_centre(AREA, hanging);
        assert_eq!((placed.x, placed.y), (340.0, 152.5));
    }

    #[test]
    fn centres_inside_the_work_area_not_the_whole_screen() {
        // A 25pt menu bar at the top: the palette centres below it.
        let placed = fit_centered(AREA, 720.0, 480.0);
        assert_eq!(
            placed,
            Rect {
                x: 360.0,
                y: 222.5,
                width: 720.0,
                height: 480.0,
            }
        );
    }

    #[test]
    fn shrinks_a_palette_larger_than_the_work_area() {
        // Twenty rows asked for more height than a small screen has.
        let placed = fit_centered(AREA, 720.0, 1200.0);
        assert!((placed.height - AREA.height).abs() < f64::EPSILON);
        assert!((placed.y - AREA.y).abs() < f64::EPSILON);
        let narrow = fit_centered(AREA, 2000.0, 480.0);
        assert!((narrow.width - AREA.width).abs() < f64::EPSILON);
        assert!(narrow.x.abs() < f64::EPSILON);
    }

    #[test]
    fn follows_a_work_area_offset_on_a_secondary_monitor() {
        let secondary = Rect {
            x: 1440.0,
            y: -200.0,
            width: 1920.0,
            height: 1040.0,
        };
        let placed = fit_centered(secondary, 720.0, 480.0);
        assert!((placed.x - 2040.0).abs() < f64::EPSILON);
        assert!((placed.y - 80.0).abs() < f64::EPSILON);
    }

    #[test]
    fn opens_at_the_requested_corner_when_it_fits() {
        let placed = fit_at(AREA, 300.0, 200.0, 740.0, 480.0);
        assert_eq!(
            placed,
            Rect {
                x: 300.0,
                y: 200.0,
                width: 740.0,
                height: 480.0,
            }
        );
    }

    #[test]
    fn moves_in_from_the_edges_only_as_far_as_needed() {
        // Pointer near the bottom-right corner: the palette slides up and left.
        let placed = fit_at(AREA, 1300.0, 850.0, 740.0, 480.0);
        assert!((placed.x - 700.0).abs() < f64::EPSILON);
        assert!((placed.y - 420.0).abs() < f64::EPSILON);
        // Above and left of the work area (under the menu bar): pinned to it.
        let placed = fit_at(AREA, -40.0, 0.0, 740.0, 480.0);
        assert!(placed.x.abs() < f64::EPSILON);
        assert!((placed.y - AREA.y).abs() < f64::EPSILON);
    }

    #[test]
    fn a_placement_moved_in_from_an_edge_does_not_land_under_the_pointer() {
        let placed = fit_at(AREA, 300.0, 200.0, 740.0, 480.0);
        assert!(lands_at(placed, (300.0, 200.0)));
        // Near the bottom edge the palette slides up, so another row is under
        // the pointer than the one measured.
        let placed = fit_at(AREA, 300.0, 850.0, 740.0, 480.0);
        assert!(!lands_at(placed, (300.0, 850.0)));
    }

    const FRAME: Rect = Rect {
        x: 500.0,
        y: 200.0,
        width: 400.0,
        height: 480.0,
    };

    const STAGE: StageInsets = StageInsets {
        left: 500.0,
        top: 12.0,
        right: 500.0,
        bottom: 200.0,
    };

    #[test]
    fn a_stage_goes_around_the_list_without_moving_it() {
        for scale in [1.0, 1.5, 2.0] {
            let window = FRAME.with(STAGE, scale);
            let close = |a: f64, b: f64| (a - b).abs() < f64::EPSILON;
            assert!(close((FRAME.x - window.x) / scale, 500.0));
            assert!(close((FRAME.y - window.y) / scale, 12.0));
            assert!(close((window.width - FRAME.width) / scale, 1000.0));
            assert!(close((window.height - FRAME.height) / scale, 212.0));
            assert_eq!(window.without(STAGE, scale), FRAME);
        }
        assert_eq!(FRAME.with(StageInsets::default(), 2.0), FRAME);
    }

    #[test]
    fn room_is_measured_from_the_list_in_logical_pixels() {
        // A display left of the primary one, at twice the scale.
        let area = Rect {
            x: -2880.0,
            y: 50.0,
            width: 2880.0,
            height: 1700.0,
        };
        let frame = Rect {
            x: -2680.0,
            y: 250.0,
            width: 960.0,
            height: 1000.0,
        };
        assert_eq!(
            room_around(area, frame, 2.0),
            PaletteRoom {
                left: 100.0,
                top: 100.0,
                right: 860.0,
                bottom: 250.0,
            }
        );
        // Pushed past an edge by hand.
        let hanging = Rect { x: -900.0, ..frame };
        assert!((room_around(area, hanging, 2.0).right + 30.0).abs() < f64::EPSILON);
    }

    #[test]
    fn widens_to_the_right_keeping_the_left_edge() {
        let placed = resize_from_left(AREA, FRAME, 740.0);
        assert_eq!(
            placed,
            Rect {
                width: 740.0,
                ..FRAME
            }
        );
        // Narrowing again returns to the same frame.
        assert_eq!(resize_from_left(AREA, placed, 400.0), FRAME);
    }

    #[test]
    fn shifts_left_only_as_far_as_the_work_area_needs() {
        let near_edge = Rect { x: 1200.0, ..FRAME };
        let placed = resize_from_left(AREA, near_edge, 740.0);
        assert!((placed.x - 700.0).abs() < f64::EPSILON);
        assert!((placed.width - 740.0).abs() < f64::EPSILON);
        let too_wide = resize_from_left(AREA, FRAME, 2000.0);
        assert!(too_wide.x.abs() < f64::EPSILON);
        assert!((too_wide.width - AREA.width).abs() < f64::EPSILON);
    }

    #[test]
    fn rescales_a_size_to_the_target_monitor() {
        // A 740 px window on a 100% monitor is 1,480 px once moved to a 200%
        // one, so it must be fitted at that size there.
        assert!((rescale(740.0, 1.0, 2.0) - 1_480.0).abs() < f64::EPSILON);
        assert!((rescale(1_480.0, 2.0, 1.0) - 740.0).abs() < f64::EPSILON);
        // Same scale (and the logical-point platforms, which pass 1.0 twice):
        // unchanged. A degenerate scale leaves the length alone.
        assert!((rescale(740.0, 1.5, 1.5) - 740.0).abs() < f64::EPSILON);
        assert!((rescale(740.0, 0.0, 2.0) - 740.0).abs() < f64::EPSILON);
    }

    #[test]
    fn fits_a_rescaled_window_inside_the_target_work_area() {
        // Opening near the right edge of a 200% monitor: fitted at its 200%
        // size, the window moves left far enough to stay on screen.
        let area = Rect {
            x: 0.0,
            y: 0.0,
            width: 2_880.0,
            height: 1_800.0,
        };
        let width = rescale(740.0, 1.0, 2.0);
        let placed = fit_at(area, 2_600.0, 100.0, width, rescale(548.0, 1.0, 2.0));
        assert!((placed.x + placed.width - area.width).abs() < f64::EPSILON);
        assert!((placed.width - 1_480.0).abs() < f64::EPSILON);
    }

    #[test]
    fn a_showing_resizes_to_the_width_its_layout_asks_for() {
        // The compact layout reopens at its 480px list after closing at 800px
        // with the pane open: the plan must change the size, not only move.
        let open = Rect {
            x: 400.0,
            y: 200.0,
            width: 800.0,
            height: 480.0,
        };
        let centred = plan_open(AREA, open, Some(480.0), None);
        assert!((centred.width - 480.0).abs() < f64::EPSILON);
        assert!(needs_resize(open, centred));
        let at_pointer = plan_open(AREA, open, Some(480.0), Some((300.0, 150.0)));
        assert!((at_pointer.width - 480.0).abs() < f64::EPSILON);
        assert!((at_pointer.x - 300.0).abs() < f64::EPSILON);
        assert!(needs_resize(open, at_pointer));
        // Without a requested width the window keeps its size and only moves.
        assert!(!needs_resize(open, plan_open(AREA, open, None, None)));
    }
}
