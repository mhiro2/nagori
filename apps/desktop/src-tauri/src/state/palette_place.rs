//! Where the user last dragged the palette, per monitor, for
//! `PalettePosition::Last`.
//!
//! Kept per monitor because the palette opens on the monitor under the
//! pointer: a place dragged to on one screen says nothing about another, and
//! restoring it there would put the palette where the user is not looking.
//! Each place is the window's top-left corner as an offset from the
//! monitor's work-area origin (logical points on macOS / GTK, physical
//! pixels on Windows — the space placement uses); the caller moves it back
//! on screen when the work area or the palette's size changed since.
//!
//! A monitor is keyed by its name plus its origin in the arrangement, so two
//! displays of the same model keep separate places. The flip side is that
//! moving a display in the arrangement changes its key: the palette opens
//! there at whatever place is saved under the new key — none, so centred,
//! unless another display of the same name was dragged at that origin before
//! (swapping two identical displays swaps their places) — until it is dragged
//! again.
//!
//! Stored as a small JSON file beside the database (its file name plus a
//! suffix), so an isolated store (`NAGORI_DB_PATH`) keeps its own places.
//! Read once at startup; a missing or unreadable file means no places yet.
//!
//! Writes go through one writer at a time: moves only mark the places dirty,
//! a single scheduled writer saves the latest places once a burst settles and
//! goes round again if more moves landed meanwhile, and quitting flushes
//! whatever is still unsaved.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

/// Monitors remembered at most, most recently used first.
const MAX_PLACES: usize = 8;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedPlace {
    /// The monitor's key: its name and its origin in the arrangement.
    pub monitor: String,
    pub dx: f64,
    pub dy: f64,
}

#[derive(Debug, Default)]
pub(crate) struct PalettePlaces {
    file: Option<PathBuf>,
    places: Mutex<Vec<SavedPlace>>,
    /// Bumped on every change to `places`, under its lock.
    revision: AtomicU64,
    /// The revision the file holds. Its lock is held for the whole write, so
    /// two writers never share the temp file or land out of order.
    saved: Mutex<u64>,
    /// Whether a writer is scheduled or running.
    writer_scheduled: AtomicBool,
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
            ..Self::default()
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
        self.revision.fetch_add(1, Ordering::SeqCst);
        true
    }

    /// Whether a change has not reached the file yet.
    fn is_dirty(&self) -> bool {
        self.revision.load(Ordering::SeqCst) != *lock_saved(&self.saved)
    }

    /// Take the writer role. `false` when a writer is already scheduled; it
    /// will pick up this change too.
    pub(crate) fn claim_writer(&self) -> bool {
        !self.writer_scheduled.swap(true, Ordering::SeqCst)
    }

    /// Give the writer role back after a save. Returns `true` when the writer
    /// should go round again because a change landed after its snapshot;
    /// `retry` false (the save failed) stops it until the next move.
    pub(crate) fn finish_writer(&self, retry: bool) -> bool {
        self.writer_scheduled.store(false, Ordering::SeqCst);
        retry && self.is_dirty() && self.claim_writer()
    }

    /// Write the places to the file, replacing it whole, unless it already
    /// holds the latest ones. Blocking; returns whether the file is current.
    /// Errors are logged and otherwise ignored (the places stay in memory).
    pub(crate) fn save_if_dirty(&self) -> bool {
        let Some(path) = &self.file else {
            return true;
        };
        let mut saved = lock_saved(&self.saved);
        let (revision, encoded) = {
            let places = self.lock();
            (
                self.revision.load(Ordering::SeqCst),
                serde_json::to_vec(&*places),
            )
        };
        if revision == *saved {
            return true;
        }
        let json = match encoded {
            Ok(json) => json,
            Err(err) => {
                tracing::warn!(error = %err, "palette_place_encode_failed");
                return false;
            }
        };
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".tmp");
        let tmp = std::path::PathBuf::from(tmp);
        match std::fs::write(&tmp, json).and_then(|()| std::fs::rename(&tmp, path)) {
            Ok(()) => {
                *saved = revision;
                true
            }
            Err(err) => {
                tracing::warn!(error = %err, "palette_place_save_failed");
                false
            }
        }
    }
}

fn lock_saved(saved: &Mutex<u64>) -> std::sync::MutexGuard<'_, u64> {
    saved
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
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
        assert!(places.save_if_dirty());
        let reread = PalettePlaces::load(Some(file.clone()));
        assert_eq!(reread.offset_on("Studio Display"), Some((120.0, -4.0)));
        std::fs::write(&file, b"{not json").expect("write");
        assert_eq!(
            PalettePlaces::load(Some(file)).offset_on("Studio Display"),
            None
        );
    }

    #[test]
    fn saves_only_when_a_change_has_not_reached_the_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("palette-place.json");
        let places = PalettePlaces::load(Some(file.clone()));
        assert!(places.save_if_dirty());
        assert!(!file.exists(), "nothing to write before any move");

        places.remember("A", (1.0, 2.0));
        assert!(places.save_if_dirty());
        std::fs::remove_file(&file).expect("remove");
        assert!(places.save_if_dirty());
        assert!(!file.exists(), "an unchanged place is not written again");
    }

    #[test]
    fn concurrent_saves_leave_the_latest_places_and_no_temp_file() {
        // Writers that overlap (a slow disk outlasting the settle delay, or the
        // quit flush meeting the background writer) must not share the temp
        // file, and the last one to finish must hold the newest places.
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("palette-place.json");
        let places = std::sync::Arc::new(PalettePlaces::load(Some(file.clone())));
        std::thread::scope(|scope| {
            for i in 0..8_u8 {
                let places = std::sync::Arc::clone(&places);
                scope.spawn(move || {
                    for step in 0..20_u8 {
                        places.remember("A", (f64::from(i), f64::from(step)));
                        assert!(places.save_if_dirty());
                    }
                });
            }
        });
        let latest = places.offset_on("A");
        assert!(places.save_if_dirty());
        assert_eq!(
            PalettePlaces::load(Some(file.clone())).offset_on("A"),
            latest
        );
        let mut tmp = file.into_os_string();
        tmp.push(".tmp");
        assert!(!std::path::PathBuf::from(tmp).exists());
    }

    #[test]
    fn the_writer_goes_round_again_for_a_move_made_during_its_save() {
        let dir = tempfile::tempdir().expect("tempdir");
        let places = PalettePlaces::load(Some(dir.path().join("p.json")));
        places.remember("A", (1.0, 1.0));
        assert!(places.claim_writer());
        assert!(!places.claim_writer(), "one writer at a time");

        // The writer snapshots and saves, then a move lands before it is done.
        let _ = places.save_if_dirty();
        places.remember("A", (2.0, 2.0));
        assert!(
            places.finish_writer(true),
            "the later move still needs saving"
        );
        let _ = places.save_if_dirty();
        assert!(!places.finish_writer(true), "nothing left to save");
        assert!(places.claim_writer(), "the role is free again");
        assert!(!places.finish_writer(false));
    }
}
