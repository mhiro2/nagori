//! How auto-paste is granted on this Mac, and whether it may paste into a
//! given app.
//!
//! macOS 27.3 moved the grant from *Privacy & Security → Accessibility* to
//! *System & App Protection Override*, where the user may allow the app to
//! control only the apps they choose. There `AXIsProcessTrusted()` answers
//! `true` as soon as one app is allowed, so it no longer means "auto-paste
//! works everywhere": the per-app answer comes from
//! `AXIsProcessTrustedWithOptions` with `kAXTrustedCheckOptionTargetBundleIdentifier`,
//! and the whole-Mac answer from the same key set to
//! `kAXTrustedCheckTargetAllApplications`.
//!
//! Both keys exist only from 27.3, and the build links against older
//! systems too, so they are looked up at run time: their presence is what
//! decides the flow, and the only place this crate tells OS releases apart.

use nagori_platform::PasteGrantFlow;

#[cfg(target_os = "macos")]
mod imp {
    use std::ffi::{CStr, c_void};
    use std::sync::OnceLock;

    use core_foundation::base::{CFType, TCFType};
    use core_foundation::boolean::CFBoolean;
    use core_foundation::dictionary::CFDictionary;
    use core_foundation::string::{CFString, CFStringRef};

    /// `RTLD_DEFAULT` on Darwin: search every image already loaded.
    const RTLD_DEFAULT: *mut c_void = -2_isize as *mut c_void;

    unsafe extern "C" {
        fn dlsym(handle: *mut c_void, symbol: *const std::ffi::c_char) -> *mut c_void;
    }

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn AXIsProcessTrustedWithOptions(
            options: core_foundation::dictionary::CFDictionaryRef,
        ) -> bool;
        static kAXTrustedCheckOptionPrompt: CFStringRef;
        fn AXIsProcessTrusted() -> bool;
    }

    pub(super) fn trusted() -> bool {
        // SAFETY: takes no arguments and only reads the grant.
        unsafe { AXIsProcessTrusted() }
    }

    pub(super) struct TargetKeys {
        target: CFStringRef,
        all_apps: CFStringRef,
    }

    // SAFETY: the two values are immutable CFString constants owned by the
    // framework for the life of the process.
    unsafe impl Send for TargetKeys {}
    unsafe impl Sync for TargetKeys {}

    fn lookup(name: &CStr) -> Option<CFStringRef> {
        // SAFETY: `dlsym` only reads the loaded images' symbol tables. A hit
        // is the address of a `CFStringRef const` global.
        let address = unsafe { dlsym(RTLD_DEFAULT, name.as_ptr()) };
        if address.is_null() {
            return None;
        }
        // SAFETY: see above; the global holds a valid constant CFString.
        let value = unsafe { *address.cast::<CFStringRef>() };
        (!value.is_null()).then_some(value)
    }

    pub(super) fn target_keys() -> Option<&'static TargetKeys> {
        static KEYS: OnceLock<Option<TargetKeys>> = OnceLock::new();
        KEYS.get_or_init(|| {
            Some(TargetKeys {
                target: lookup(c"kAXTrustedCheckOptionTargetBundleIdentifier")?,
                all_apps: lookup(c"kAXTrustedCheckTargetAllApplications")?,
            })
        })
        .as_ref()
    }

    /// `AXIsProcessTrustedWithOptions` for one target value, never prompting.
    fn trusted_for(keys: &TargetKeys, target: &CFType) -> bool {
        // SAFETY: both keys are framework constants (get rule).
        let target_key = unsafe { CFString::wrap_under_get_rule(keys.target) };
        let prompt_key = unsafe { CFString::wrap_under_get_rule(kAXTrustedCheckOptionPrompt) };
        let options = CFDictionary::from_CFType_pairs(&[
            (target_key.as_CFType(), target.clone()),
            (prompt_key.as_CFType(), CFBoolean::false_value().as_CFType()),
        ]);
        // SAFETY: a valid dictionary for the duration of the call.
        unsafe { AXIsProcessTrustedWithOptions(options.as_concrete_TypeRef()) }
    }

    pub(super) fn trusted_for_all(keys: &TargetKeys) -> bool {
        // SAFETY: framework constant (get rule).
        let all = unsafe { CFString::wrap_under_get_rule(keys.all_apps) };
        trusted_for(keys, &all.as_CFType())
    }

    pub(super) fn trusted_for_app(keys: &TargetKeys, bundle_id: &str) -> bool {
        trusted_for(keys, &CFString::new(bundle_id).as_CFType())
    }
}

/// How this Mac grants auto-paste. Off macOS these only return the
/// fallback, which clippy would make `const`; on macOS they cannot be.
#[must_use]
#[cfg_attr(not(target_os = "macos"), allow(clippy::missing_const_for_fn))]
pub fn paste_grant_flow() -> PasteGrantFlow {
    #[cfg(target_os = "macos")]
    if imp::target_keys().is_some() {
        return PasteGrantFlow::ProtectionOverride;
    }
    PasteGrantFlow::AccessibilityList
}

/// Whether the app may paste into every app. `None` where the grant has no
/// per-app scope (before macOS 27.3): there `AXIsProcessTrusted` alone says.
#[must_use]
#[cfg_attr(not(target_os = "macos"), allow(clippy::missing_const_for_fn))]
pub fn trusted_for_all_apps() -> Option<bool> {
    #[cfg(target_os = "macos")]
    if let Some(keys) = imp::target_keys() {
        return Some(imp::trusted_for_all(keys));
    }
    None
}

/// Whether the app may paste into the app `bundle_id`. `None` where the grant
/// has no per-app scope (before macOS 27.3).
#[must_use]
#[cfg_attr(not(target_os = "macos"), allow(clippy::missing_const_for_fn))]
pub fn trusted_for_app(bundle_id: &str) -> Option<bool> {
    #[cfg(target_os = "macos")]
    if let Some(keys) = imp::target_keys() {
        return Some(imp::trusted_for_app(keys, bundle_id));
    }
    let _ = bundle_id;
    None
}

/// Whether this process may query the app `bundle_id` through the
/// Accessibility API, asked without prompting. The query itself is not a
/// harmless way to find out: one the user has not allowed makes macOS show its
/// own permission warning.
#[cfg(target_os = "macos")]
pub(crate) fn may_query_app(bundle_id: Option<&str>) -> bool {
    may_query(
        trusted_for_all_apps(),
        bundle_id,
        trusted_for_app,
        imp::trusted,
    )
}

/// [`may_query_app`] over the OS's answers: `any_app` is
/// `AXIsProcessTrusted`, the only one there is before macOS 27.3.
#[cfg(target_os = "macos")]
fn may_query(
    all_apps: Option<bool>,
    bundle_id: Option<&str>,
    app: impl FnOnce(&str) -> Option<bool>,
    any_app: impl FnOnce() -> bool,
) -> bool {
    match all_apps {
        Some(true) => true,
        Some(false) => bundle_id.and_then(app) == Some(true),
        None => any_app(),
    }
}

/// Where the paste keystroke has to be posted for the target to receive it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasteRoute {
    /// The system-wide event stream, which hands the keys to the app in front.
    EventStream,
    /// The target's process. Under a grant limited to chosen apps the window
    /// server drops everything posted to the event stream, whoever is in
    /// front, and only takes events addressed to an allowed app's process.
    /// `CGEventPost` returns nothing, so the drop is invisible to the caller.
    TargetProcess,
}

/// How a paste into `target_bundle_id` has to be sent, or why it must not be.
///
/// Only a grant limited to chosen apps can refuse: the target must be
/// one of them, and a target that cannot be identified is refused too, since
/// an unanswered question is not a permission. An app the user set to "Ask
/// First" is refused as well until it is allowed — the paste stays on the
/// clipboard for a manual ⌘V instead of waiting on a system prompt that could
/// land the keystroke later in another app.
pub fn route_for_target(target_bundle_id: Option<&str>) -> std::result::Result<PasteRoute, String> {
    route_for(trusted_for_all_apps(), target_bundle_id, trusted_for_app)
}

/// [`route_for_target`] over the OS's answers: `all_apps` is
/// [`trusted_for_all_apps`], `app` is [`trusted_for_app`].
fn route_for(
    all_apps: Option<bool>,
    target_bundle_id: Option<&str>,
    app: impl FnOnce(&str) -> Option<bool>,
) -> std::result::Result<PasteRoute, String> {
    if all_apps != Some(false) {
        return Ok(PasteRoute::EventStream);
    }
    let Some(bundle_id) = target_bundle_id else {
        return Err(
            "auto-paste is allowed for chosen apps only and the app in front could not be identified"
                .to_owned(),
        );
    };
    if app(bundle_id) == Some(true) {
        Ok(PasteRoute::TargetProcess)
    } else {
        Err(format!(
            "auto-paste is not allowed into {bundle_id}; the item is on the clipboard"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EDITOR: Option<&str> = Some("com.example.editor");

    #[test]
    fn a_grant_without_a_per_app_scope_uses_the_event_stream() {
        for all_apps in [None, Some(true)] {
            for target in [None, EDITOR] {
                let route = route_for(all_apps, target, |_| panic!("no per-app question"));
                assert_eq!(
                    route,
                    Ok(PasteRoute::EventStream),
                    "{all_apps:?} {target:?}"
                );
            }
        }
    }

    #[test]
    fn a_limited_grant_addresses_the_process_of_an_allowed_app() {
        assert_eq!(
            route_for(Some(false), EDITOR, |_| Some(true)),
            Ok(PasteRoute::TargetProcess),
        );
    }

    #[test]
    fn a_limited_grant_refuses_every_app_not_known_to_be_allowed() {
        for answer in [Some(false), None] {
            assert!(route_for(Some(false), EDITOR, |_| answer).is_err());
        }
        assert!(route_for(Some(false), None, |_| Some(true)).is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn an_app_may_be_queried_only_when_the_grant_covers_it() {
        // Before 27.3 there is one answer for every app.
        for trusted in [true, false] {
            assert_eq!(may_query(None, EDITOR, |_| None, || trusted), trusted);
        }
        assert!(may_query(Some(true), None, |_| None, || true));
        // `AXIsProcessTrusted` is true as soon as one app is allowed, so it
        // must not stand in for the per-app answer.
        assert!(may_query(Some(false), EDITOR, |_| Some(true), || true));
        assert!(!may_query(Some(false), EDITOR, |_| Some(false), || true));
        assert!(!may_query(Some(false), EDITOR, |_| None, || true));
        assert!(!may_query(Some(false), None, |_| Some(true), || true));
    }
}
