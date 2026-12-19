//! Display names for Chromium extensions whose copies carry a
//! `chrome-extension://<id>/` source tag.
//!
//! A copy made from an extension's popup comes from the browser's process, so
//! the frontmost app the capture loop records is the browser. The extension ID
//! in the tag names the real origin; this module turns it into the name the
//! palette shows in place of the browser's.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, TryLockError};
use std::time::Duration;

use nagori_core::PASSWORD_MANAGER_EXTENSIONS;

/// Length of a Chromium extension ID: 32 characters from `a`–`p`.
const EXTENSION_ID_LEN: usize = 32;

/// Longest name kept, in characters. Extension names are short; the cap keeps a
/// hostile manifest from filling the source column.
const MAX_NAME_CHARS: usize = 64;

/// Largest `manifest.json` or `messages.json` read. Real ones are a few KiB.
const MAX_JSON_BYTES: u64 = 1024 * 1024;

/// Directory entries looked at per listing (profiles, installed versions), so
/// a data directory with an unusual layout cannot turn a lookup into a scan.
const MAX_DIR_ENTRIES: usize = 64;

/// How long a capture waits for a manifest lookup before keeping the
/// browser's name. The lookup runs off the clipboard read, so a slow disk
/// delays one capture by at most this much and never holds the pasteboard; a
/// lookup that has not started by then is cancelled.
pub(super) const NAME_LOOKUP_TIMEOUT: Duration = Duration::from_millis(50);

/// A Chromium-based browser whose copies can be named after an extension.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct ChromiumBrowser {
    pub(super) bundle_id: &'static str,
    /// Data directory relative to `~/Library/Application Support`. It holds
    /// one directory per profile (`Default`, `Profile 1`, …) with the
    /// installed extensions under `Extensions/<id>/<version>/`.
    pub(super) data_dir: &'static str,
}

pub(super) const CHROMIUM_BROWSERS: &[ChromiumBrowser] = &[
    ChromiumBrowser {
        bundle_id: "com.google.Chrome",
        data_dir: "Google/Chrome",
    },
    ChromiumBrowser {
        bundle_id: "com.google.Chrome.beta",
        data_dir: "Google/Chrome Beta",
    },
    ChromiumBrowser {
        bundle_id: "com.google.Chrome.dev",
        data_dir: "Google/Chrome Dev",
    },
    ChromiumBrowser {
        bundle_id: "com.google.Chrome.canary",
        data_dir: "Google/Chrome Canary",
    },
    ChromiumBrowser {
        bundle_id: "org.chromium.Chromium",
        data_dir: "Chromium",
    },
    ChromiumBrowser {
        bundle_id: "com.brave.Browser",
        data_dir: "BraveSoftware/Brave-Browser",
    },
    ChromiumBrowser {
        bundle_id: "com.microsoft.edgemac",
        data_dir: "Microsoft Edge",
    },
    ChromiumBrowser {
        bundle_id: "com.vivaldi.Vivaldi",
        data_dir: "Vivaldi",
    },
    ChromiumBrowser {
        bundle_id: "company.thebrowser.Browser",
        data_dir: "Arc/User Data",
    },
];

/// The browser in [`CHROMIUM_BROWSERS`] with this bundle ID.
pub(super) fn chromium_browser(bundle_id: &str) -> Option<&'static ChromiumBrowser> {
    CHROMIUM_BROWSERS
        .iter()
        .find(|browser| browser.bundle_id.eq_ignore_ascii_case(bundle_id))
}

/// Where a settled read's copy came from: an extension running in `browser`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ExtensionOrigin {
    pub(super) browser: &'static ChromiumBrowser,
    pub(super) extension_id: String,
}

/// Held while a manifest lookup runs, so lookups never queue behind a slow
/// one. Nothing is cached: a lookup is a handful of small reads, and the
/// answer then always reflects what the browser has installed now.
static LOOKUP: Mutex<()> = Mutex::new(());

/// Whether `id` has the shape of a Chromium extension ID. Anything else is
/// never looked up, so a forged tag cannot point the lookup at another path.
pub(super) fn is_extension_id(id: &str) -> bool {
    id.len() == EXTENSION_ID_LEN && id.bytes().all(|b| (b'a'..=b'p').contains(&b))
}

/// The name to show for a copy from `origin`, or `None` when it cannot be
/// named in time (the copy then keeps the browser's name).
///
/// The password managers nagori knows by ID are named from that list. Any
/// other extension is named from its manifest in that browser's profiles, on
/// the blocking pool, waiting at most [`NAME_LOOKUP_TIMEOUT`]. One lookup runs
/// at a time: while one is in flight, or stuck on a slow disk, later captures
/// skip naming instead of queueing behind it.
pub(super) async fn extension_display_name(origin: ExtensionOrigin) -> Option<String> {
    if !is_extension_id(&origin.extension_id) {
        return None;
    }
    if let Some(known) = PASSWORD_MANAGER_EXTENSIONS
        .iter()
        .find(|ext| ext.extension_id == origin.extension_id)
    {
        return Some(known.label.to_owned());
    }
    let lookup = tokio::task::spawn_blocking(move || single_flight_lookup(&origin));
    let abort = lookup.abort_handle();
    if let Ok(joined) = tokio::time::timeout(NAME_LOOKUP_TIMEOUT, lookup).await {
        joined.ok().flatten()
    } else {
        // Cancels the lookup if it has not started; one already running
        // finishes on its own and its answer is dropped.
        abort.abort();
        None
    }
}

fn single_flight_lookup(origin: &ExtensionOrigin) -> Option<String> {
    let _running = match LOOKUP.try_lock() {
        Ok(guard) => guard,
        Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        // Another lookup is in flight.
        Err(TryLockError::WouldBlock) => return None,
    };
    let root = dirs::data_dir()?.join(origin.browser.data_dir);
    name_from_browser_data(&root, &origin.extension_id)
}

/// Look `id` up in the profiles of the browser data directory `root` and
/// return the name in the newest installed version across them. Split out so
/// a test can point it at a temporary directory.
///
/// Symbolic links met below `root` are skipped and only regular files are
/// read.
pub(super) fn name_from_browser_data(root: &Path, id: &str) -> Option<String> {
    if !is_extension_id(id) {
        return None;
    }
    let mut installs: Vec<(Version, PathBuf)> = fs::read_dir(root)
        .ok()?
        .filter_map(Result::ok)
        .take(MAX_DIR_ENTRIES)
        .filter(is_real_dir)
        .flat_map(|profile| {
            let extensions = profile.path().join("Extensions");
            let versions = extensions.join(id);
            if is_real_dir_path(&extensions) && is_real_dir_path(&versions) {
                installed_versions(&versions)
            } else {
                Vec::new()
            }
        })
        .collect();
    // Newest first; an unreadable newest install falls back to the next.
    installs.sort_by(|a, b| b.0.cmp(&a.0));
    installs
        .iter()
        .find_map(|(_, dir)| name_from_manifest_dir(dir))
}

/// A directory entry that is a directory itself, not a link to one.
fn is_real_dir(entry: &fs::DirEntry) -> bool {
    entry.file_type().is_ok_and(|ty| ty.is_dir())
}

fn is_real_dir_path(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir())
}

/// An installed version: the extension's version numbers without trailing
/// zeroes (Chromium treats `1.2` and `1.2.0` as the same version), then the
/// install counter Chromium appends. `1.2.1_0` is newer than `1.2_2`, and
/// `1.2_3` newer than `1.2.0_0`.
type Version = (Vec<u64>, u64);

/// The installed version directories of one extension in one profile.
/// Chromium keeps the previous version's directory around briefly after an
/// update.
fn installed_versions(versions: &Path) -> Vec<(Version, PathBuf)> {
    let Ok(entries) = fs::read_dir(versions) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .take(MAX_DIR_ENTRIES)
        .filter(is_real_dir)
        .filter_map(|entry| {
            let version = parse_version(&entry.file_name().to_string_lossy())?;
            Some((version, entry.path()))
        })
        .collect()
}

/// `1.2.3_0` → `([1, 2, 3], 0)`. Chromium names version directories
/// `<version>_<n>`; anything else is not an installed version.
pub(super) fn parse_version(name: &str) -> Option<Version> {
    let (version, install) = name.rsplit_once('_')?;
    let mut numbers = version
        .split('.')
        .map(|part| part.parse().ok())
        .collect::<Option<Vec<u64>>>()?;
    while numbers.last() == Some(&0) {
        numbers.pop();
    }
    Some((numbers, install.parse().ok()?))
}

/// The `name` field of the manifest in `dir`, resolved through the
/// extension's default-locale messages when it is a `__MSG_<key>__`
/// placeholder.
fn name_from_manifest_dir(dir: &Path) -> Option<String> {
    let manifest = read_json(&dir.join("manifest.json"))?;
    let raw = manifest.get("name")?.as_str()?;
    let name = match raw
        .strip_prefix("__MSG_")
        .and_then(|rest| rest.strip_suffix("__"))
    {
        Some(key) => {
            let locale = manifest.get("default_locale")?.as_str()?;
            // The locale names a directory: refuse anything that could leave
            // `_locales`.
            if locale.is_empty()
                || !locale
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            {
                return None;
            }
            let locales = dir.join("_locales");
            let locale_dir = locales.join(locale);
            if !is_real_dir_path(&locales) || !is_real_dir_path(&locale_dir) {
                return None;
            }
            let messages = read_json(&locale_dir.join("messages.json"))?;
            // Message keys are case-insensitive.
            let (_, entry) = messages
                .as_object()?
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(key))?;
            entry.get("message")?.as_str()?.to_owned()
        }
        None => raw.to_owned(),
    };
    clean_name(&name)
}

/// Parse a regular file (not a link) of at most [`MAX_JSON_BYTES`] as JSON.
/// The cap is enforced on the bytes read, not on a size probed beforehand.
fn read_json(path: &Path) -> Option<serde_json::Value> {
    if !fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file()) {
        return None;
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(MAX_JSON_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_JSON_BYTES {
        return None;
    }
    // Chromium accepts a UTF-8 byte-order mark in these files.
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    serde_json::from_slice(bytes).ok()
}

/// Trim, drop control characters, and cap the length. An empty result is no
/// name at all.
fn clean_name(name: &str) -> Option<String> {
    let cleaned: String = name
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME_CHARS)
        .collect();
    let cleaned = cleaned.trim();
    (!cleaned.is_empty()).then(|| cleaned.to_owned())
}
