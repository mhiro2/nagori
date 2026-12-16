//! Native pieces of the Accessibility grant assistant.
//!
//! Finds System Settings' window and the screens' usable areas so the
//! permissions window can sit beside it, opens the Accessibility pane, and
//! lays a transparent view over the app icon that starts a real drag of the
//! app bundle.
//!
//! Coordinates are Core Graphics global ones throughout: points, origin at
//! the top-left of the primary display, y growing downwards. That is also
//! what a Tauri `LogicalPosition` means on macOS, so the caller can place its
//! window with them directly.

use std::cell::RefCell;
use std::ffi::c_void;
use std::path::{Path, PathBuf};

use core_foundation::array::CFArray;
use core_foundation::base::{CFType, TCFType};
use core_foundation::dictionary::CFDictionary;
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{
    AllocAnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send,
};
use objc2_app_kit::{
    NSAccessibility, NSDragOperation, NSDraggingContext, NSDraggingItem, NSDraggingSession,
    NSDraggingSource, NSEvent, NSRunningApplication, NSScreen, NSView, NSWindow, NSWorkspace,
};
use objc2_foundation::{NSArray, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, NSURL};

/// Re-exported so callers can prove they are on the main thread without
/// depending on objc2 themselves.
pub use objc2::MainThreadMarker as MainThread;

/// A rectangle in Core Graphics global coordinates (see the module docs).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlobalRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// System Settings' main window as last seen in the window list.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SystemSettingsWindow {
    pub window_id: u32,
    pub bounds: GlobalRect,
}

const SYSTEM_SETTINGS_BUNDLE_ID: &str = "com.apple.systempreferences";
const ACCESSIBILITY_PANE_URL: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility";
/// Smaller windows are sheets, popovers or the toolbar's search field.
const MIN_MAIN_WINDOW_SIDE: f64 = 200.0;

/// Process id of System Settings, if it is running.
#[must_use]
pub fn system_settings_pid() -> Option<i32> {
    let id = NSString::from_str(SYSTEM_SETTINGS_BUNDLE_ID);
    let apps = NSRunningApplication::runningApplicationsWithBundleIdentifier(&id);
    apps.iter().next().map(|app| app.processIdentifier())
}

/// System Settings' main window.
///
/// Uses only the owner pid, layer, number and bounds of each window, none of which needs the Screen Recording
/// permission. Once a window has been chosen the caller passes its id back
/// as `pinned`, so a sheet or file picker System Settings opens later is
/// never taken for it. Returns `None` when System Settings is not running,
/// has no main window on screen, or two candidates tie for the largest.
#[must_use]
pub fn find_system_settings_window(pinned: Option<u32>) -> Option<SystemSettingsWindow> {
    let pid = system_settings_pid()?;
    let candidates = on_screen_windows()
        .into_iter()
        .filter(|w| w.pid == pid && w.layer == 0)
        .filter(|w| {
            w.bounds.width >= MIN_MAIN_WINDOW_SIDE && w.bounds.height >= MIN_MAIN_WINDOW_SIDE
        })
        .collect::<Vec<_>>();
    choose_main_window(&candidates, pinned)
}

#[derive(Debug, Clone, Copy)]
struct ListedWindow {
    number: u32,
    pid: i32,
    layer: i64,
    bounds: GlobalRect,
}

fn choose_main_window(
    candidates: &[ListedWindow],
    pinned: Option<u32>,
) -> Option<SystemSettingsWindow> {
    if let Some(id) = pinned {
        return candidates
            .iter()
            .find(|w| w.number == id)
            .map(|w| SystemSettingsWindow {
                window_id: w.number,
                bounds: w.bounds,
            });
    }
    let area = |w: &ListedWindow| w.bounds.width * w.bounds.height;
    let largest = candidates
        .iter()
        .max_by(|a, b| area(a).total_cmp(&area(b)))?;
    let ties = candidates
        .iter()
        .filter(|w| (area(w) - area(largest)).abs() < 1.0)
        .count();
    (ties == 1).then_some(SystemSettingsWindow {
        window_id: largest.number,
        bounds: largest.bounds,
    })
}

fn on_screen_windows() -> Vec<ListedWindow> {
    // kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements
    const OPTIONS: u32 = 1 | 16;
    let raw = unsafe { ffi::CGWindowListCopyWindowInfo(OPTIONS, 0) };
    if raw.is_null() {
        return Vec::new();
    }
    let windows: CFArray<CFDictionary<CFString, CFType>> =
        unsafe { CFArray::wrap_under_create_rule(raw) };
    let key =
        |raw: core_foundation::string::CFStringRef| unsafe { CFString::wrap_under_get_rule(raw) };
    let (pid_key, layer_key, number_key, bounds_key) = unsafe {
        (
            key(ffi::kCGWindowOwnerPID),
            key(ffi::kCGWindowLayer),
            key(ffi::kCGWindowNumber),
            key(ffi::kCGWindowBounds),
        )
    };
    windows
        .iter()
        .filter_map(|window| {
            let number = window.find(&number_key)?.downcast::<CFNumber>()?.to_i64()?;
            let pid = window.find(&pid_key)?.downcast::<CFNumber>()?.to_i64()?;
            let layer = window.find(&layer_key)?.downcast::<CFNumber>()?.to_i64()?;
            let bounds = window.find(&bounds_key)?.downcast::<CFDictionary>()?;
            let mut rect = ffi::CGRect::default();
            let ok = unsafe {
                ffi::CGRectMakeWithDictionaryRepresentation(
                    bounds.as_concrete_TypeRef(),
                    &raw mut rect,
                )
            };
            if !ok {
                return None;
            }
            Some(ListedWindow {
                number: u32::try_from(number).ok()?,
                pid: i32::try_from(pid).ok()?,
                layer,
                bounds: GlobalRect {
                    x: rect.origin.x,
                    y: rect.origin.y,
                    width: rect.size.width,
                    height: rect.size.height,
                },
            })
        })
        .collect()
}

/// The usable area of every screen (menu bar and Dock excluded).
///
/// In global coordinates: `AppKit` measures screens from the bottom-left of the primary
/// display, so each frame is flipped against the primary screen's height.
#[must_use]
pub fn screen_work_areas(mtm: MainThreadMarker) -> Vec<GlobalRect> {
    let screens = NSScreen::screens(mtm);
    let Some(primary_height) = screens.iter().next().map(|s| s.frame().size.height) else {
        return Vec::new();
    };
    screens
        .iter()
        .map(|screen| flip_to_global(screen.visibleFrame(), primary_height))
        .collect()
}

fn flip_to_global(frame: NSRect, primary_height: f64) -> GlobalRect {
    GlobalRect {
        x: frame.origin.x,
        y: primary_height - (frame.origin.y + frame.size.height),
        width: frame.size.width,
        height: frame.size.height,
    }
}

/// Bundle id and pid of the frontmost application.
#[must_use]
pub fn frontmost_app() -> Option<(Option<String>, i32)> {
    let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
    let bundle_id = app.bundleIdentifier().map(|id| id.to_string());
    Some((bundle_id, app.processIdentifier()))
}

/// Whether `bundle_id` is System Settings.
#[must_use]
pub fn is_system_settings(bundle_id: Option<&str>) -> bool {
    bundle_id == Some(SYSTEM_SETTINGS_BUNDLE_ID)
}

/// Open System Settings on the Accessibility list. Blocking (`open(1)`
/// forks and waits): call it from a blocking thread.
///
/// # Errors
///
/// Fails when `open` cannot be started or reports failure.
pub fn open_accessibility_pane() -> std::io::Result<()> {
    let status = std::process::Command::new("open")
        .arg(ACCESSIBILITY_PANE_URL)
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "the Accessibility pane failed to open ({status})"
        )))
    }
}

/// The running app's `.app` bundle, or `None` when it runs outside one (a
/// development build), where there is nothing meaningful to drag.
#[must_use]
pub fn running_app_bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    crate::app_bundle_root(&exe)
}

// ---------------------------------------------------------------------------
// Drag source over the app icon
// ---------------------------------------------------------------------------

/// What the drag source reports back. Whether the OS then grants anything is
/// decided by polling the permission, never from these.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragEvent {
    Began,
    /// `accepted` is false when the drop target refused the item or the
    /// drag was cancelled; the icon simply slides back.
    Ended {
        accepted: bool,
    },
}

/// The icon's rectangle in CSS pixels from the top-left of the window's
/// content (the page is never zoomed, so one CSS pixel is one point).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContentRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

type DragCallback = Box<dyn Fn(DragEvent)>;

struct DragSourceIvars {
    bundle_path: Retained<NSString>,
    mouse_down: RefCell<Option<Retained<NSEvent>>>,
    on_event: DragCallback,
}

/// Movement before a press becomes a drag, so a click stays a click.
const DRAG_THRESHOLD: f64 = 3.0;
const DRAG_IMAGE_SIDE: f64 = 64.0;

define_class!(
    // SAFETY: NSView has no subclassing requirements beyond being used on
    // the main thread, which `MainThreadOnly` enforces; no `Drop` impl.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "NagoriPermissionDragSourceView"]
    #[ivars = DragSourceIvars]
    struct DragSourceView;

    unsafe impl NSObjectProtocol for DragSourceView {}

    impl DragSourceView {
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            // The first press on an inactive window starts the drag too.
            true
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            self.ivars().mouse_down.replace(Some(event.retain()));
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, _event: &NSEvent) {
            self.ivars().mouse_down.replace(None);
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            let Some(down) = self.ivars().mouse_down.borrow().clone() else {
                return;
            };
            let start = down.locationInWindow();
            let now = event.locationInWindow();
            if (now.x - start.x).hypot(now.y - start.y) <= DRAG_THRESHOLD {
                return;
            }
            self.ivars().mouse_down.replace(None);
            self.begin_drag(&down, event);
        }
    }

    unsafe impl NSDraggingSource for DragSourceView {
        #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
        fn source_operation_mask(
            &self,
            _session: &NSDraggingSession,
            context: NSDraggingContext,
        ) -> NSDragOperation {
            if context == NSDraggingContext::OutsideApplication {
                NSDragOperation::Copy
            } else {
                NSDragOperation::None
            }
        }

        #[unsafe(method(draggingSession:endedAtPoint:operation:))]
        fn ended(&self, _session: &NSDraggingSession, _point: NSPoint, operation: NSDragOperation) {
            (self.ivars().on_event)(DragEvent::Ended {
                accepted: operation != NSDragOperation::None,
            });
        }
    }
);

impl DragSourceView {
    fn new(mtm: MainThreadMarker, bundle_path: &Path, on_event: DragCallback) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(DragSourceIvars {
            bundle_path: NSString::from_str(&bundle_path.to_string_lossy()),
            mouse_down: RefCell::new(None),
            on_event,
        });
        let zero = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0));
        let view: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: zero] };
        // Invisible to assistive technology; the page offers a keyboard path.
        view.setAccessibilityElement(false);
        view
    }

    fn begin_drag(&self, down: &NSEvent, event: &NSEvent) {
        let path = &self.ivars().bundle_path;
        let url = NSURL::fileURLWithPath(path);
        let item = NSDraggingItem::initWithPasteboardWriter(
            NSDraggingItem::alloc(),
            ProtocolObject::from_ref(&*url),
        );
        let icon = NSWorkspace::sharedWorkspace().iconForFile(path);
        icon.setSize(NSSize::new(DRAG_IMAGE_SIDE, DRAG_IMAGE_SIDE));
        let at = self.convertPoint_fromView(down.locationInWindow(), None);
        let half = DRAG_IMAGE_SIDE / 2.0;
        let frame = NSRect::new(
            NSPoint::new(at.x - half, at.y - half),
            NSSize::new(DRAG_IMAGE_SIDE, DRAG_IMAGE_SIDE),
        );
        unsafe { item.setDraggingFrame_contents(frame, Some(&icon)) };
        let items = NSArray::from_retained_slice(&[item]);
        (self.ivars().on_event)(DragEvent::Began);
        let _session = self.beginDraggingSessionWithItems_event_source(
            &items,
            event,
            ProtocolObject::from_ref(self),
        );
    }
}

thread_local! {
    // The one drag source, owned by the main thread, with the token of the
    // session that placed it. Removed from its window and dropped by
    // `clear_drag_source` for that token, or replaced when another session
    // places its own.
    static DRAG_SOURCE: RefCell<Option<(u64, Retained<DragSourceView>)>> = const { RefCell::new(None) };
}

/// Put the drag source over `rect` in the window behind `ns_window`.
///
/// `token` names the session placing it: a view left by another session is
/// replaced, so `on_event` always belongs to the caller. Returns `false` when it could not be placed (no content
/// view), so the caller can fall back to the manual steps.
///
/// # Safety
///
/// `ns_window` must be a live `NSWindow *` (as Tauri's `ns_window()` returns)
/// and this must run on the main thread.
pub unsafe fn place_drag_source(
    mtm: MainThreadMarker,
    ns_window: *mut c_void,
    bundle_path: &Path,
    rect: ContentRect,
    token: u64,
    on_event: DragCallback,
) -> bool {
    let window: &NSWindow = unsafe { &*ns_window.cast::<NSWindow>() };
    let Some(content) = window.contentView() else {
        return false;
    };
    let bounds = content.bounds();
    let y = if content.isFlipped() {
        rect.y
    } else {
        bounds.size.height - rect.y - rect.height
    };
    let frame = NSRect::new(
        NSPoint::new(rect.x, y),
        NSSize::new(rect.width, rect.height),
    );
    DRAG_SOURCE.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.as_ref().is_some_and(|(owner, _)| *owner != token)
            && let Some((_, old)) = slot.take()
        {
            old.removeFromSuperview();
        }
        let (_, view) =
            slot.get_or_insert_with(|| (token, DragSourceView::new(mtm, bundle_path, on_event)));
        let attached = unsafe { view.superview() }
            .is_some_and(|parent| Retained::as_ptr(&parent) == Retained::as_ptr(&content));
        if !attached {
            view.removeFromSuperview();
            content.addSubview(view);
        }
        view.setFrame(frame);
        true
    })
}

/// Remove and drop the drag source placed under `token`, if it is still
/// the one on screen; another session's view is left alone. Main thread
/// only.
pub fn clear_drag_source(_mtm: MainThreadMarker, token: u64) {
    DRAG_SOURCE.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.as_ref().is_some_and(|(owner, _)| *owner == token)
            && let Some((_, view)) = slot.take()
        {
            view.removeFromSuperview();
        }
    });
}

mod ffi {
    use core_foundation::array::CFArrayRef;
    use core_foundation::dictionary::CFDictionaryRef;
    use core_foundation::string::CFStringRef;

    #[repr(C)]
    #[derive(Debug, Default, Clone, Copy)]
    pub struct CGPoint {
        pub x: f64,
        pub y: f64,
    }

    #[repr(C)]
    #[derive(Debug, Default, Clone, Copy)]
    pub struct CGSize {
        pub width: f64,
        pub height: f64,
    }

    #[repr(C)]
    #[derive(Debug, Default, Clone, Copy)]
    pub struct CGRect {
        pub origin: CGPoint,
        pub size: CGSize,
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        pub fn CGWindowListCopyWindowInfo(option: u32, relative_to_window: u32) -> CFArrayRef;
        pub fn CGRectMakeWithDictionaryRepresentation(
            dict: CFDictionaryRef,
            rect: *mut CGRect,
        ) -> bool;
        pub static kCGWindowOwnerPID: CFStringRef;
        pub static kCGWindowLayer: CFStringRef;
        pub static kCGWindowNumber: CFStringRef;
        pub static kCGWindowBounds: CFStringRef;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(number: u32, width: f64, height: f64) -> ListedWindow {
        ListedWindow {
            number,
            pid: 1,
            layer: 0,
            bounds: GlobalRect {
                x: 0.0,
                y: 0.0,
                width,
                height,
            },
        }
    }

    #[test]
    fn picks_the_largest_window_when_nothing_is_pinned() {
        let windows = [listed(1, 300.0, 300.0), listed(2, 700.0, 600.0)];
        assert_eq!(
            choose_main_window(&windows, None).map(|w| w.window_id),
            Some(2)
        );
    }

    #[test]
    fn refuses_to_guess_between_equally_large_windows() {
        let windows = [listed(1, 700.0, 600.0), listed(2, 600.0, 700.0)];
        assert_eq!(choose_main_window(&windows, None), None);
    }

    #[test]
    fn follows_the_pinned_window_even_when_a_larger_one_appears() {
        let windows = [listed(1, 700.0, 600.0), listed(9, 1200.0, 900.0)];
        assert_eq!(
            choose_main_window(&windows, Some(1)).map(|w| w.window_id),
            Some(1)
        );
        assert_eq!(choose_main_window(&windows, Some(5)), None);
    }

    #[test]
    fn flips_appkit_frames_to_global_coordinates() {
        // A 1440×900 primary screen with a 25pt menu bar, and an external
        // screen above-left of it.
        let primary = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1440.0, 875.0));
        assert_eq!(
            flip_to_global(primary, 900.0),
            GlobalRect {
                x: 0.0,
                y: 25.0,
                width: 1440.0,
                height: 875.0
            }
        );
        let external = NSRect::new(NSPoint::new(-1920.0, 900.0), NSSize::new(1920.0, 1080.0));
        assert_eq!(
            flip_to_global(external, 900.0),
            GlobalRect {
                x: -1920.0,
                y: -1080.0,
                width: 1920.0,
                height: 1080.0
            }
        );
    }
}
