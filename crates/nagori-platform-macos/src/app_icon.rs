//! Application icons for the palette's leading column.
//!
//! The palette shows the icon of the app an entry was copied from, so a row
//! is recognisable by where it came from before its text is read. The icon is
//! the one Finder shows for the app bundle (`NSWorkspace::iconForFile`),
//! rendered locally to a small PNG; nothing leaves the machine.

use std::path::{Path, PathBuf};

/// Edge length, in points, of the icon rendered for a row. Twice the 22px
/// slot it fills, so it stays sharp on a Retina display.
pub const APP_ICON_SIZE: f64 = 44.0;

/// The `.app` bundle an executable lives in: the outermost `*.app` among its
/// ancestors, so a helper process nested inside an app (a browser's renderer
/// helper, say) resolves to the app the user knows.
#[must_use]
pub fn app_bundle_root(executable_path: &Path) -> Option<PathBuf> {
    executable_path
        .ancestors()
        .filter(|dir| {
            dir.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
        })
        .last()
        .map(Path::to_path_buf)
}

/// The app's icon as PNG bytes, or `None` when no app bundle can be found.
///
/// The bundle is located by bundle id first and by the bundle around the
/// executable otherwise. A missing bundle yields `None`, so the caller falls
/// back to its own glyph rather than showing the generic document icon
/// `iconForFile` returns for a path that does not exist.
///
/// Blocking: call it from a blocking thread.
#[cfg(target_os = "macos")]
#[must_use]
pub fn app_icon_png(bundle_id: Option<&str>, executable_path: Option<&str>) -> Option<Vec<u8>> {
    use objc2::AllocAnyThread;
    use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSWorkspace};
    use objc2_foundation::{NSDictionary, NSPoint, NSRect, NSSize, NSString};

    // A blocking worker has no autorelease pool of its own, so the AppKit
    // temporaries made here are drained before returning rather than piling
    // up on the worker across renders.
    objc2::rc::autoreleasepool(|_| {
        let workspace = NSWorkspace::sharedWorkspace();
        let bundle = bundle_id
            .and_then(|id| workspace.URLForApplicationWithBundleIdentifier(&NSString::from_str(id)))
            .and_then(|url| url.path())
            .map(|path| PathBuf::from(path.to_string()))
            .or_else(|| executable_path.and_then(|path| app_bundle_root(Path::new(path))))
            .filter(|path| path.is_dir())?;

        let image = workspace.iconForFile(&NSString::from_str(&bundle.to_string_lossy()));
        let mut rect = NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(APP_ICON_SIZE, APP_ICON_SIZE),
        );
        // SAFETY: `rect` is a valid, exclusively borrowed `NSRect` for the call,
        // and no context or hints are passed.
        let cg_image = unsafe {
            image.CGImageForProposedRect_context_hints(std::ptr::from_mut(&mut rect), None, None)
        }?;
        let rep = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &cg_image);
        let properties = NSDictionary::new();
        // SAFETY: an empty property dictionary is a valid argument for PNG.
        let data = unsafe {
            rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &properties)
        }?;
        Some(data.to_vec())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_the_outermost_app_bundle() {
        let exe = Path::new(
            "/Applications/Google Chrome.app/Contents/Frameworks/Helper.app/Contents/MacOS/Helper",
        );
        assert_eq!(
            app_bundle_root(exe),
            Some(PathBuf::from("/Applications/Google Chrome.app"))
        );
    }

    #[test]
    fn has_no_bundle_outside_an_app() {
        assert_eq!(app_bundle_root(Path::new("/usr/bin/ssh")), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "reads the icon of an installed app; run on a Mac with `--ignored`"]
    fn renders_an_installed_app_icon_as_png() {
        let png = app_icon_png(Some("com.apple.finder"), None).expect("Finder icon");
        assert!(png.starts_with(b"\x89PNG"));
    }
}
