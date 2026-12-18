#[cfg(target_os = "macos")]
use nagori_core::ReadBudget;
#[cfg(target_os = "macos")]
use nagori_platform::ClipboardExclusionKind;
#[cfg(target_os = "macos")]
use objc2_app_kit::{
    NSPasteboard, NSPasteboardItem, NSPasteboardTypeFileURL, NSPasteboardTypeHTML,
    NSPasteboardTypePNG, NSPasteboardTypeRTF, NSPasteboardTypeString,
};
#[cfg(target_os = "macos")]
use objc2_foundation::{NSArray, NSString, NSURL};

#[cfg(target_os = "macos")]
use super::extension_name::is_extension_id;
#[cfg(target_os = "macos")]
use super::{CHROMIUM_SOURCE_URL_TYPE, MAX_SOURCE_URL_BYTES};
use super::{CONCEALED_MARKERS, MAX_FILE_URL_ITEMS, TRANSIENT_MARKERS};

#[cfg(target_os = "macos")]
pub(super) enum FileUrlPaths {
    Captured(Vec<String>),
    Oversized(usize),
}

#[cfg(target_os = "macos")]
pub(super) fn collect_file_url_paths(
    items: &NSArray<NSPasteboardItem>,
    max_bytes: Option<usize>,
) -> FileUrlPaths {
    let mut paths = Vec::new();
    let mut observed_bytes = 0_usize;
    let mut file_url_count = 0_usize;

    for item in items {
        // SAFETY: `NSPasteboardTypeFileURL` is a static AppKit pasteboard type
        // constant with framework lifetime.
        let Some(string) = item.stringForType(unsafe { NSPasteboardTypeFileURL }) else {
            continue;
        };
        file_url_count = file_url_count.saturating_add(1);
        observed_bytes = observed_bytes.saturating_add(string.len());

        // Cap the item count unconditionally — including the unbounded
        // (`max_bytes == None`) `current_snapshot` path — so a pasteboard
        // advertising millions of file URLs cannot grow `paths` without bound.
        // Mirrors Windows' unconditional `MAX_PATHS` cap; the byte-budget check
        // below still only runs when a caller passes a limit.
        if file_url_count > MAX_FILE_URL_ITEMS {
            let observed = max_bytes.map_or(observed_bytes, |limit| {
                observed_bytes.max(limit_exceeded_bytes(limit))
            });
            return FileUrlPaths::Oversized(observed);
        }
        if let Some(limit) = max_bytes
            && observed_bytes > limit
        {
            return FileUrlPaths::Oversized(observed_bytes);
        }

        // Finder frequently lands a *file reference URL* on the pasteboard;
        // resolve it to a path-based URL before decoding so the palette shows
        // the real path instead of the `/.file/id=…` handle. An unresolvable
        // reference URL is dropped so the handle never leaks to the palette.
        let raw = match resolve_file_url(&string) {
            FileUrlResolution::Resolved(resolved) => resolved,
            FileUrlResolution::Raw => string.to_string(),
            FileUrlResolution::Drop => continue,
        };
        if let Some(path) = file_url_to_path(&raw) {
            paths.push(path);
        }
    }

    FileUrlPaths::Captured(paths)
}

/// Detect an owner-declared "do not record this" marker on the general
/// pasteboard, returning the [`ClipboardExclusionKind`] when present. Without
/// a marker, a copy whose Chromium source origin is one of `extensions` is
/// reported as [`ClipboardExclusionKind::PasswordManagerExtension`].
///
/// `availableTypeFromArray` returns the first candidate type the pasteboard
/// offers, so listing `Concealed` before `Transient` fixes the priority the
/// capture loop relies on: when an owner sets both markers, the concealed
/// (secret) signal wins. Only the marker's *presence* matters — we never ask
/// for its data — so the secret body is never pulled into our address space.
/// This runs before the `oversized_payload` probe and the `get_text` body
/// read in [`capture_attempt`], mirroring how the capture loop skips a secure
/// focus before reading the clipboard.
#[cfg(target_os = "macos")]
pub(super) fn pasteboard_exclusion(extensions: &[&str]) -> Option<ClipboardExclusionKind> {
    // Same autoreleasepool discipline as `oversized_payload` /
    // `pasteboard_sequence`: drain the AppKit temporaries (`+generalPasteboard`,
    // the candidate NSStrings, the returned type) on every call so the
    // blocking-pool thread does not accumulate them across polls.
    objc2::rc::autoreleasepool(|_pool| {
        let pb = NSPasteboard::generalPasteboard();
        // Owner markers first: they are honoured whatever the settings say,
        // and a marked clip keeps its `Concealed` / `Transient` kind.
        exclusion_for(&pb).or_else(|| extension_exclusion_for(&pb, extensions))
    })
}

/// The post-read probe on the general pasteboard: owner markers first, then
/// [`late_extension_exclusion_for`], sleeping for `settle` when it has to
/// wait. The source tag is fetched once per decision.
#[cfg(target_os = "macos")]
pub(super) fn post_read_exclusion(
    extensions: &[&str],
    name_origin: bool,
    settle: std::time::Duration,
) -> LateSourceTag {
    objc2::rc::autoreleasepool(|_pool| {
        let pb = NSPasteboard::generalPasteboard();
        exclusion_for(&pb).map_or_else(
            || {
                late_extension_exclusion_for(&pb, extensions, name_origin, || {
                    std::thread::sleep(settle);
                })
            },
            LateSourceTag::Excluded,
        )
    })
}

/// Source-origin test for a specific pasteboard, split out like
/// [`exclusion_for`] so a unit test can run it on an isolated pasteboard.
///
/// Reads only the `org.chromium.source-url` tag — never the body — and only
/// when there is an extension to look for.
#[cfg(target_os = "macos")]
pub(super) fn extension_exclusion_for(
    pb: &NSPasteboard,
    extensions: &[&str],
) -> Option<ClipboardExclusionKind> {
    if extensions.is_empty() {
        return None;
    }
    let raw = source_url_tag(pb)?;
    is_excluded_extension_source(&raw, extensions)
        .then_some(ClipboardExclusionKind::PasswordManagerExtension)
}

/// The first [`MAX_SOURCE_URL_BYTES`] of the pasteboard's
/// `org.chromium.source-url` tag, or `None` when it has none. Only that
/// prefix is copied out of the `NSData`.
#[cfg(target_os = "macos")]
fn source_url_tag(pb: &NSPasteboard) -> Option<Vec<u8>> {
    let data = pb.dataForType(&NSString::from_str(CHROMIUM_SOURCE_URL_TYPE))?;
    // SAFETY: `dataForType` hands us our own retained `NSData`; nothing else
    // holds it, so its bytes cannot change while this borrow lives.
    let bytes = unsafe { data.as_bytes_unchecked() };
    Some(bytes[..bytes.len().min(MAX_SOURCE_URL_BYTES)].to_vec())
}

/// Outcome of [`late_extension_exclusion_for`].
#[cfg(target_os = "macos")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum LateSourceTag {
    /// The tag names an excluded extension.
    Excluded(ClipboardExclusionKind),
    /// Not an excluded extension's copy. Carries the ID of the extension the
    /// tag names, if it names one, so the copy can be shown under that
    /// extension's name.
    Clear(Option<String>),
}

/// Wait once for a source tag that may still be on its way, then re-test it.
///
/// Chromium publishes a copy as separate `setString:forType:` calls after a
/// single `prepareForNewContents`, and writes `org.chromium.source-url` after
/// the text. `changeCount` only moves at the start, so a read that lands
/// between the two sees an untagged clip under the final sequence, and no
/// later poll would look at it again. When there is an extension to look for
/// and no tag yet, `wait` gives the writer time to finish; a clip that already
/// carries a tag is decided from that tag without waiting. The tag is read
/// once per decision, so one that lands between two probes cannot be seen as
/// present by one and skipped by the other.
///
/// With `name_origin` set (the copy was made in a browser whose extensions can
/// be named) the tag is read even when no extension is excluded, without
/// waiting, to learn which extension made the copy. Naming is best effort: a
/// tag that lands later leaves the copy under the browser's name.
#[cfg(target_os = "macos")]
pub(super) fn late_extension_exclusion_for(
    pb: &NSPasteboard,
    extensions: &[&str],
    name_origin: bool,
    wait: impl FnOnce(),
) -> LateSourceTag {
    if extensions.is_empty() && !name_origin {
        return LateSourceTag::Clear(None);
    }
    let decide = |raw: Option<Vec<u8>>| {
        let id = raw.as_deref().and_then(extension_id_of_source);
        if id.as_deref().is_some_and(|id| extensions.contains(&id)) {
            LateSourceTag::Excluded(ClipboardExclusionKind::PasswordManagerExtension)
        } else {
            LateSourceTag::Clear(id)
        }
    };
    if let Some(raw) = source_url_tag(pb) {
        return decide(Some(raw));
    }
    if extensions.is_empty() {
        return LateSourceTag::Clear(None);
    }
    wait();
    decide(source_url_tag(pb))
}

/// Whether a raw `org.chromium.source-url` payload names one of `extensions`.
///
/// Only the first [`MAX_SOURCE_URL_BYTES`] are examined: the scheme and host
/// come first, and a long path or query on an extension page must not push
/// the match out of reach. The prefix must parse as a URL with the
/// `chrome-extension` scheme and a host equal to one of the IDs. No substring
/// or prefix test on the host: a web page whose URL merely contains an
/// extension ID, or an ID one character off, is not a match, and anything
/// malformed falls back to a normal capture.
#[cfg(target_os = "macos")]
pub(super) fn is_excluded_extension_source(raw: &[u8], extensions: &[&str]) -> bool {
    extension_id_of_source(raw).is_some_and(|id| extensions.contains(&id.as_str()))
}

/// The extension ID a raw `org.chromium.source-url` payload names: the host of
/// a `chrome-extension://` URL in its first [`MAX_SOURCE_URL_BYTES`], when that
/// host has the shape of an extension ID. A web page's tag, or anything
/// malformed, names none.
#[cfg(target_os = "macos")]
pub(super) fn extension_id_of_source(raw: &[u8]) -> Option<String> {
    let head = &raw[..raw.len().min(MAX_SOURCE_URL_BYTES)];
    // A cut through a multi-byte character only loses the tail of the path.
    let text = match std::str::from_utf8(head) {
        Ok(text) => text,
        Err(err) if err.error_len().is_none() => {
            std::str::from_utf8(&head[..err.valid_up_to()]).unwrap_or_default()
        }
        Err(_) => return None,
    };
    let url = url::Url::parse(text.trim()).ok()?;
    if url.scheme() != "chrome-extension" {
        return None;
    }
    url.host_str()
        .filter(|host| is_extension_id(host))
        .map(str::to_owned)
}

/// Marker test for a specific pasteboard. Split out from
/// [`pasteboard_exclusion`] so a unit test can exercise the detection and
/// `Concealed`-priority logic against an isolated `pasteboardWithUniqueName`
/// rather than clobbering the shared general pasteboard.
///
/// `availableTypeFromArray` returns the first candidate the receiver offers,
/// so listing every [`CONCEALED_MARKERS`] type before the
/// [`TRANSIENT_MARKERS`] makes a concealed secret win when an owner sets
/// both. It is a presence test on the receiver's declared types and is
/// unrelated to the `NSPasteboard` Filter Services that convert between known
/// UTIs, so it never spuriously reports an opaque marker type.
#[cfg(target_os = "macos")]
pub(super) fn exclusion_for(pb: &NSPasteboard) -> Option<ClipboardExclusionKind> {
    let candidates: Vec<_> = CONCEALED_MARKERS
        .iter()
        .chain(TRANSIENT_MARKERS)
        .map(|ty| NSString::from_str(ty))
        .collect();
    let present = pb.availableTypeFromArray(&NSArray::from_retained_slice(&candidates))?;
    Some(exclusion_kind_for_marker(&present.to_string()))
}

/// Kind of a marker type `availableTypeFromArray` returned. It only returns
/// a type we listed, so anything outside [`CONCEALED_MARKERS`] is transient.
#[cfg(target_os = "macos")]
fn exclusion_kind_for_marker(ty: &str) -> ClipboardExclusionKind {
    if CONCEALED_MARKERS.contains(&ty) {
        ClipboardExclusionKind::Concealed
    } else {
        ClipboardExclusionKind::Transient
    }
}

/// Probe `NSPasteboard` for any single representation whose byte length
/// exceeds its content kind's budget, returning `(observed_length, limit)` on
/// first hit.
///
/// PNG image data answers to `budget.image_bytes`; file URLs and the
/// HTML / RTF / plain text representations answer to `budget.text_bytes`.
/// `NSData::length` is constant-time and avoids the `to_vec()` copy that
/// `ns_data_to_vec` would otherwise perform. `NSString::len` reports exact
/// UTF-8 byte length without materialising a Rust `String`, so text and file
/// URL probes can be compared directly against the budget.
#[cfg(target_os = "macos")]
pub(super) fn oversized_payload(budget: ReadBudget) -> Option<(usize, usize)> {
    let text_limit = budget.text_bytes;
    let image_limit = budget.image_bytes;
    // Same rationale as `collect_macos_extras`: drain the AppKit
    // autoreleased temporaries on every call so the blocking-pool thread
    // does not retain pasteboard data past return.
    objc2::rc::autoreleasepool(|_pool| {
        // SAFETY: AppKit FFI on the shared pasteboard. All getters return
        // optional retained references and we only read lengths on the
        // returned objects, which has no observable side effects and does
        // not require holding the pasteboard lock beyond the call itself.
        unsafe {
            let pb = NSPasteboard::generalPasteboard();

            if let Some(items) = pb.pasteboardItems()
                && let Some(observed) = oversized_file_urls(&items, text_limit)
            {
                return Some((observed, text_limit));
            }
            if let Some(data) = pb.dataForType(NSPasteboardTypePNG)
                && data.length() > image_limit
            {
                return Some((data.length(), image_limit));
            }
            if let Some(string) = pb.stringForType(NSPasteboardTypeHTML)
                && string.len() > text_limit
            {
                return Some((string.len(), text_limit));
            }
            if let Some(string) = pb.stringForType(NSPasteboardTypeRTF)
                && string.len() > text_limit
            {
                return Some((string.len(), text_limit));
            }
            if let Some(string) = pb.stringForType(NSPasteboardTypeString)
                && string.len() > text_limit
            {
                return Some((string.len(), text_limit));
            }
        }
        None
    })
}

/// Byte length of the plain-text (`NSPasteboardTypeString`) representation, if
/// present, without materialising it into a Rust `String`.
///
/// `NSString::len` reports the UTF-8 byte length directly. The unbounded
/// `current_snapshot` path uses this to apply a defence-in-depth text ceiling
/// before `get_text` copies the payload — the bounded path already covers this
/// via [`oversized_payload`].
#[cfg(target_os = "macos")]
pub(super) fn plain_text_byte_len() -> Option<usize> {
    objc2::rc::autoreleasepool(|_pool| {
        // SAFETY: AppKit FFI on the shared pasteboard; we read only the byte
        // length of the optional returned NSString, which has no side effects.
        unsafe {
            NSPasteboard::generalPasteboard()
                .stringForType(NSPasteboardTypeString)
                .map(|string| string.len())
        }
    })
}

#[cfg(target_os = "macos")]
pub(super) fn oversized_file_urls(
    items: &NSArray<NSPasteboardItem>,
    max_bytes: usize,
) -> Option<usize> {
    let mut observed_bytes = 0_usize;
    let mut file_url_count = 0_usize;

    for item in items {
        // SAFETY: `NSPasteboardTypeFileURL` is a static AppKit pasteboard type
        // constant with framework lifetime.
        let Some(string) = item.stringForType(unsafe { NSPasteboardTypeFileURL }) else {
            continue;
        };
        file_url_count = file_url_count.saturating_add(1);
        observed_bytes = observed_bytes.saturating_add(string.len());

        if file_url_count > MAX_FILE_URL_ITEMS {
            return Some(observed_bytes.max(limit_exceeded_bytes(max_bytes)));
        }
        if observed_bytes > max_bytes {
            return Some(observed_bytes);
        }
    }

    None
}

#[cfg(target_os = "macos")]
const fn limit_exceeded_bytes(limit: usize) -> usize {
    limit.saturating_add(1)
}

#[cfg(target_os = "macos")]
pub(super) fn ns_data_to_vec(data: &objc2_foundation::NSData) -> Option<Vec<u8>> {
    if data.is_empty() {
        return None;
    }
    Some(data.to_vec())
}

/// Outcome of inspecting a pasteboard file URL string.
#[cfg(target_os = "macos")]
enum FileUrlResolution {
    /// A file reference URL resolved to this path-based `file://` URL string.
    Resolved(String),
    /// Not a reference URL (or unparseable as an `NSURL`) — decode the raw
    /// pasteboard string directly, preserving prior behaviour for plain path
    /// URLs.
    Raw,
    /// A file reference URL whose target no longer resolves (deleted file,
    /// unmounted volume). There is no real path to show, so the entry is
    /// dropped rather than leaking the `/.file/id=…` handle.
    Drop,
}

/// Resolve a pasteboard file URL string to a path-based `file://` URL.
///
/// Finder copies often publish a *file reference URL*
/// (`file:///.file/id=6571367.5488049`, an inode-based handle) rather than a
/// path URL. The `url` crate can't resolve that form, so [`file_url_to_path`]
/// would surface the literal `/.file/id=…` to the palette even though pasting
/// the entry elsewhere yields the real path. `NSURL::filePathURL` resolves a
/// reference URL to its path-based equivalent; only file reference URLs are
/// routed through it so an unresolvable handle is dropped while plain path
/// URLs keep their existing raw-string decode.
#[cfg(target_os = "macos")]
fn resolve_file_url(raw: &NSString) -> FileUrlResolution {
    let Some(url) = NSURL::URLWithString(raw) else {
        return FileUrlResolution::Raw;
    };
    if !url.isFileReferenceURL() {
        return FileUrlResolution::Raw;
    }
    match url
        .filePathURL()
        .and_then(|resolved| resolved.absoluteString())
    {
        Some(abs) => FileUrlResolution::Resolved(abs.to_string()),
        None => FileUrlResolution::Drop,
    }
}

#[cfg(target_os = "macos")]
fn file_url_to_path(raw: &str) -> Option<String> {
    let parsed = url::Url::parse(raw).ok()?;
    if parsed.scheme() != "file" {
        return None;
    }
    parsed
        .to_file_path()
        .ok()
        .and_then(|path| path.into_os_string().into_string().ok())
}
