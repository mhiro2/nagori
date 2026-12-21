//! Where the user last dragged the palette, per monitor, for
//! `PalettePosition::Last`.
//!
//! Kept per monitor because the palette opens on the monitor under the
//! pointer: a place dragged to on one screen says nothing about another, and
//! restoring it there would put the palette where the user is not looking.
//! Each place is the window's top-left corner as an offset from the
//! monitor's work-area origin (logical points on macOS / GTK, physical
//! pixels on Windows — the space placement uses), so it survives the
//! monitor being moved in the arrangement; the caller moves it back on
//! screen when the work area or the palette's size changed since.
//!
//! Stored as a small JSON file beside the database (its file name plus a
//! suffix), so an isolated store (`NAGORI_DB_PATH`) keeps its own places.
//! Read once at startup; a missing or unreadable file means no places yet.

use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

/// Monitors remembered at most, most recently used first.
const MAX_PLACES: usize = 8;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedPlace {
    /// The monitor's name (or, without one, its origin).
    pub monitor: String,
    pub dx: f64,
    pub dy: f64,
}

#[derive(Debug, Default)]
pub(crate) struct PalettePlaces {
    file: Option<PathBuf>,
    places: Mutex<Vec<SavedPlace>>,
}

impl PalettePlaces {
    /// Read the places stored in `file`; `None` keeps them in memory only.
    pub(crate) fn load(file: Option<PathBuf>) -> Self {
        let places = file
            .as_deref()
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice::<Vec<SavedPlace>>(&bytes).ok())
            .map(|places| {
                places
                    .into_iter()
                    .filter(|p| p.dx.is_finite() && p.dy.is_finite())
                    .take(MAX_PLACES)
                    .collect()
            })
            .unwrap_or_default();
        Self {
            file,
            places: Mutex::new(places),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<SavedPlace>> {
        self.places
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The offset last saved for `monitor`.
    pub(crate) fn offset_on(&self, monitor: &str) -> Option<(f64, f64)> {
        self.lock()
            .iter()
            .find(|place| place.monitor == monitor)
            .map(|place| (place.dx, place.dy))
    }

    /// Remember `offset` for `monitor`. Returns whether anything changed, so
    /// the caller writes the file only then.
    pub(crate) fn remember(&self, monitor: &str, offset: (f64, f64)) -> bool {
        if !offset.0.is_finite() || !offset.1.is_finite() {
            return false;
        }
        let mut places = self.lock();
        let fresh = SavedPlace {
            monitor: monitor.to_owned(),
            dx: offset.0.round(),
            dy: offset.1.round(),
        };
        if places.first() == Some(&fresh) {
            return false;
        }
        places.retain(|place| place.monitor != monitor);
        places.insert(0, fresh);
        places.truncate(MAX_PLACES);
        true
    }

    /// Write the places to the file, replacing it whole. Blocking; errors are
    /// logged and otherwise ignored (the places stay in memory).
    pub(crate) fn save(&self) {
        let Some(path) = &self.file else {
            return;
        };
        let encoded = serde_json::to_vec(&*self.lock());
        let json = match encoded {
            Ok(json) => json,
            Err(err) => {
                tracing::warn!(error = %err, "palette_place_encode_failed");
                return;
            }
        };
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".tmp");
        let tmp = std::path::PathBuf::from(tmp);
        if let Err(err) = std::fs::write(&tmp, json).and_then(|()| std::fs::rename(&tmp, path)) {
            tracing::warn!(error = %err, "palette_place_save_failed");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_one_place_per_monitor_most_recent_first() {
        let places = PalettePlaces::load(None);
        assert!(places.remember("A", (10.0, 20.0)));
        assert!(places.remember("B", (30.0, 40.0)));
        assert!(!places.remember("B", (30.0, 40.0)));
        assert!(places.remember("A", (11.4, 19.6)));
        assert_eq!(places.offset_on("A"), Some((11.0, 20.0)));
        assert_eq!(places.offset_on("B"), Some((30.0, 40.0)));
        assert_eq!(places.offset_on("C"), None);
        assert_eq!(places.lock()[0].monitor, "A");
        assert!(!places.remember("A", (f64::NAN, 0.0)));
    }

    #[test]
    fn forgets_the_least_recent_monitor_beyond_the_limit() {
        let places = PalettePlaces::load(None);
        for i in 0..=MAX_PLACES {
            places.remember(&format!("M{i}"), (0.0, 0.0));
        }
        assert_eq!(places.offset_on("M0"), None);
        assert!(places.offset_on(&format!("M{MAX_PLACES}")).is_some());
    }

    #[test]
    fn round_trips_through_the_file_and_ignores_a_broken_one() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("palette-place.json");
        let places = PalettePlaces::load(Some(file.clone()));
        places.remember("Studio Display", (120.0, -4.0));
        places.save();
        let reread = PalettePlaces::load(Some(file.clone()));
        assert_eq!(reread.offset_on("Studio Display"), Some((120.0, -4.0)));
        std::fs::write(&file, b"{not json").expect("write");
        assert_eq!(
            PalettePlaces::load(Some(file)).offset_on("Studio Display"),
            None
        );
    }
}
