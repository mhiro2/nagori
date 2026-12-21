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

/// Why a paste into the app in front must not be sent, or `None` when it
/// may.
///
/// Only a grant limited to chosen apps can refuse: the target must be
/// one of them, and a target that cannot be identified is refused too, since
/// an unanswered question is not a permission. An app the user set to "Ask
/// First" is refused as well until it is allowed — the paste stays on the
/// clipboard for a manual ⌘V instead of waiting on a system prompt that could
/// land the keystroke later in another app.
#[must_use]
pub fn refusal_for_target(target_bundle_id: Option<&str>) -> Option<String> {
    if trusted_for_all_apps() != Some(false) {
        return None;
    }
    let Some(bundle_id) = target_bundle_id else {
        return Some(
            "auto-paste is allowed for chosen apps only and the app in front could not be identified"
                .to_owned(),
        );
    };
    match trusted_for_app(bundle_id) {
        Some(true) | None => None,
        Some(false) => Some(format!(
            "auto-paste is not allowed into {bundle_id}; the item is on the clipboard"
        )),
    }
}
