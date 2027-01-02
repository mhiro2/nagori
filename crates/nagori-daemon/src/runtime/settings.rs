//! Settings read/write, onboarding-marker bookkeeping, and the OS
//! permission probes that stamp those markers.

use nagori_core::{AppError, AppSettings, OnboardingSettings, Result, SettingsRepository};
use nagori_platform::{PermissionCheckContext, PermissionKind, PermissionStatus};
use time::OffsetDateTime;
use tokio::sync::OwnedMutexGuard;
use tracing::error;

use super::NagoriRuntime;

impl NagoriRuntime {
    fn publish_settings(&self, settings: AppSettings) {
        // `watch::Sender::send` only fails when *every* receiver has been
        // dropped — i.e. the daemon is mid-teardown or every subscriber
        // (capture loop, maintenance, IPC) has crashed. There is no
        // "stale config" downstream in that case because there is no
        // downstream left, but the absence of subscribers itself is the
        // signal: the daemon's settings fanout has effectively shut down
        // while the runtime keeps accepting writes. Surface it loudly
        // instead of silently swallowing it so this is visible in logs
        // rather than discovered when reload-after-restart "fixes"
        // things.
        // Bump before sending so a capture tick that could observe the paused
        // value — or a resume that overwrites it before the loop looks — has
        // already seen the pause counter move.
        if !settings.capture_enabled {
            self.capture_pause_epoch.note_pause();
        }
        if let Err(err) = self.settings_tx.send(settings) {
            error!(error = %err, "settings_broadcast_failed reason=no_receivers");
        }
        // From here the watch reflects a persisted value (every publish is
        // preceded by a store read or write), so watch readers no longer need
        // the store-read fallback for pre-seed correctness.
        self.mark_settings_seeded();
    }

    /// Run `save`, which persists `settings`, and publish them.
    ///
    /// Takes the write lock from the caller and keeps it until both are done,
    /// even when the caller is dropped. Otherwise the save could commit
    /// without the publish and leave the old settings in force, or commit
    /// after a later save and undo it.
    async fn save_and_publish<T: Send + 'static>(
        &self,
        write_lock: OwnedMutexGuard<()>,
        settings: AppSettings,
        save: impl Future<Output = Result<T>> + Send + 'static,
    ) -> Result<T> {
        let runtime = self.clone();
        self.run_to_completion(async move {
            let _write_lock = write_lock;
            let saved = save.await?;
            // The save may have withdrawn recognized text from the search.
            runtime.invalidate_search_cache();
            runtime.publish_settings(settings);
            Ok(saved)
        })
        .await
    }

    /// Re-read the persisted settings and publish them on the watch channel.
    ///
    /// Runs under the settings write lock like every writer: multiple
    /// startup tasks (capture supervisor, CLI IPC host, settings
    /// subscriber) refresh concurrently, and an unlocked read → publish
    /// could interleave with a concurrent save so that the *stale*
    /// snapshot is published last — resurrecting on the watch channel a
    /// value (e.g. `cli_ipc_enabled`) the user just changed, while the
    /// store holds the new one. With the lock, whichever publish lands
    /// last always matches the store.
    pub async fn refresh_settings_from_store(&self) -> Result<AppSettings> {
        let _guard = self.settings_write_lock.lock().await;
        let settings = self.store.get_settings().await?;
        self.publish_settings(settings.clone());
        Ok(settings)
    }

    /// The settings the user saved, for work that must not act on defaults.
    ///
    /// The watch holds `AppSettings::default()` until the first publish, and a
    /// default is not a safe stand-in for deletions: its retention window may
    /// be shorter than the user's. Until then this reads the store, and an
    /// unreadable row is an error rather than a default.
    pub(crate) async fn persisted_settings(&self) -> Result<AppSettings> {
        if self.settings_watch_seeded() {
            Ok(self.current_settings())
        } else {
            self.refresh_settings_from_store().await
        }
    }

    /// Returns the current OS permission status as a list. When no
    /// `PermissionChecker` is wired (e.g. headless tests, non-macOS desktop
    /// builds), returns an empty list rather than erroring so the UI can
    /// still render an "unsupported" hint.
    ///
    /// Side effect: when the checker reports `Accessibility = Granted`
    /// for the first time on this install, the runtime stamps
    /// `settings.onboarding.accessibility_first_granted_at`. The marker
    /// is sticky (a later revoke does not clear it) so the permission UI
    /// can distinguish `RevokedAfterGranted` from a fresh
    /// `PromptShownNotGranted` state.
    pub async fn permission_check(&self) -> Result<Vec<PermissionStatus>> {
        let Some(checker) = self.permissions.clone() else {
            return Ok(Vec::new());
        };
        let current = self.current_settings();
        let ctx = PermissionCheckContext {
            accessibility_prompted_at: current.onboarding.accessibility_prompted_at,
        };
        let statuses = checker.check(&ctx).await?;
        self.stamp_first_grant_if_observed(&statuses).await;
        Ok(statuses)
    }

    /// Idempotently set `onboarding.accessibility_first_granted_at` the
    /// first time we observe `Accessibility = Granted`. Persistence
    /// failures are logged rather than propagated: the marker is
    /// best-effort UX bookkeeping, and the checker's primary contract
    /// is to return the current permission state.
    async fn stamp_first_grant_if_observed(&self, statuses: &[PermissionStatus]) {
        // Cheap guard against re-acquiring the write lock when the
        // marker is already set — the authoritative re-check happens
        // inside `mutate_onboarding`, but skipping the lock entirely on
        // the steady-state hot path keeps the doctor / permission_check
        // poll from serialising behind unrelated settings updates.
        if self
            .current_settings()
            .onboarding
            .accessibility_first_granted_at
            .is_some()
        {
            return;
        }
        let observed_grant = statuses
            .iter()
            .any(|s| s.kind == PermissionKind::Accessibility && s.state.is_granted());
        if !observed_grant {
            return;
        }
        let result = self
            .mutate_onboarding(|onboarding| {
                // Re-check inside the lock: another writer may have set
                // the marker between the guard above and now.
                if onboarding.accessibility_first_granted_at.is_none() {
                    onboarding.accessibility_first_granted_at = Some(OffsetDateTime::now_utc());
                }
            })
            .await;
        if let Err(err) = result {
            tracing::warn!(error = %err, "onboarding_first_grant_persist_failed");
        }
    }

    /// Trigger the host's accessibility prompt and report the resulting
    /// status. When `prompt = true` the runtime stamps
    /// `onboarding.accessibility_prompted_at` so subsequent
    /// `permission_check` calls discriminate `Denied` from
    /// `NotDetermined`. A `Granted` result also stamps
    /// `accessibility_first_granted_at` (sticky marker).
    pub async fn request_accessibility(&self, prompt: bool) -> Result<PermissionStatus> {
        let checker = self.permissions.clone().ok_or_else(|| {
            AppError::Unsupported("no permission checker is wired in this runtime".to_owned())
        })?;
        let status = checker.request_accessibility(prompt).await?;
        if prompt {
            // Always refresh the timestamp so dashboards can see "we
            // most recently asked at <t>" rather than the first-ever ask.
            // The UI's NotRequested vs PromptShownNotGranted branch only
            // cares about presence, so overwriting is safe.
            self.mutate_onboarding(|onboarding| {
                onboarding.accessibility_prompted_at = Some(OffsetDateTime::now_utc());
            })
            .await?;
        }
        if status.state.is_granted() {
            self.stamp_first_grant_if_observed(std::slice::from_ref(&status))
                .await;
        }
        Ok(status)
    }

    pub async fn get_settings(&self) -> Result<AppSettings> {
        self.store.get_settings().await
    }

    /// Persist updated settings *and* re-publish them on the watch channel
    /// so the capture loop and other subscribers pick up the change without
    /// the caller having to remember the second step.
    ///
    /// The runtime owns the `onboarding` markers: any value the caller
    /// passes in that field is silently replaced with the currently
    /// persisted state inside the write lock, so an `update_settings`
    /// from the desktop shell can never wipe an `accessibility_*` marker
    /// it didn't know about. Marker writes themselves go through
    /// [`Self::mutate_onboarding`], which acquires the same lock.
    pub async fn save_settings(&self, settings: AppSettings) -> Result<()> {
        let write_lock = self.settings_write_lock.clone().lock_owned().await;
        let persisted = self.store.get_settings().await?;
        let mut merged = settings;
        merged.onboarding = persisted.onboarding;
        let (store, saved) = (self.store.clone(), merged.clone());
        self.save_and_publish(write_lock, merged, async move {
            store.save_settings(saved).await
        })
        .await
    }

    /// Read the persisted settings and their optimistic-concurrency token as a
    /// single consistent pair. A full-blob client (the settings window) echoes
    /// the revision back through [`Self::save_settings_checked`] so a stale
    /// snapshot cannot silently revert a concurrent single-field change.
    /// Reading both in one statement is what makes the compare-and-swap sound:
    /// a body/revision pair fetched in two steps could pair body N with
    /// revision N+1 and let the stale body pass the check.
    pub async fn get_settings_with_revision(&self) -> Result<(AppSettings, u64)> {
        self.store.get_settings_with_revision().await
    }

    /// Compare-and-swap variant of [`Self::save_settings`]: persist only when
    /// the stored revision still equals `expected_revision`, returning the
    /// post-write revision. A mismatch surfaces as [`AppError::Conflict`].
    ///
    /// Routes through the same write lock and onboarding-marker merge as
    /// `save_settings`, so a stale full-blob save can neither wipe an
    /// `accessibility_*` marker nor — now — clobber a `capture_enabled` toggle
    /// the tray made after the snapshot was loaded. The runtime lock serialises
    /// writers; the revision check catches a caller whose *snapshot* predates a
    /// committed change even though no write is racing in the moment.
    pub async fn save_settings_checked(
        &self,
        settings: AppSettings,
        expected_revision: u64,
    ) -> Result<u64> {
        let write_lock = self.settings_write_lock.clone().lock_owned().await;
        let persisted = self.store.get_settings().await?;
        let mut merged = settings;
        merged.onboarding = persisted.onboarding;
        let (store, saved) = (self.store.clone(), merged.clone());
        self.save_and_publish(write_lock, merged, async move {
            store.save_settings_checked(saved, expected_revision).await
        })
        .await
    }

    /// Read-modify-write the persisted settings under the settings write
    /// lock, returning the post-update snapshot.
    ///
    /// The read happens *inside* the critical section, so `f` always
    /// observes — and the follow-up save always carries — every other
    /// field's latest value. That is the invariant a plain `get_settings`
    /// → mutate → `save_settings` *outside* the lock breaks: a concurrent
    /// write landing between the read and the save is silently rolled back
    /// by the stale snapshot. Routing single-field toggles through here
    /// (rather than round-tripping a full blob the caller read earlier)
    /// keeps the tray's pause/resume from clobbering a `global_hotkey`
    /// edit the desktop shell made in parallel, and vice versa.
    async fn mutate_settings<F>(&self, f: F) -> Result<AppSettings>
    where
        F: FnOnce(&mut AppSettings),
    {
        let write_lock = self.settings_write_lock.clone().lock_owned().await;
        let mut settings = self.store.get_settings().await?;
        f(&mut settings);
        let (store, saved) = (self.store.clone(), settings.clone());
        self.save_and_publish(write_lock, settings.clone(), async move {
            store.save_settings(saved).await
        })
        .await?;
        Ok(settings)
    }

    /// Apply `f` to the `onboarding` namespace under the settings write
    /// lock, reading the latest persisted state inside the critical
    /// section so a concurrent [`Self::save_settings`] cannot lose the
    /// marker. The other settings fields are left untouched.
    async fn mutate_onboarding<F>(&self, f: F) -> Result<()>
    where
        F: FnOnce(&mut OnboardingSettings),
    {
        self.mutate_settings(|settings| f(&mut settings.onboarding))
            .await
            .map(|_| ())
    }

    /// Record that the user closed the first-run welcome, so it is not shown
    /// again. Idempotent: an existing `completed_at` is kept. A narrow
    /// mutation for the same reason as [`Self::set_capture_enabled`] — the
    /// permissions webview never gets `update_settings`.
    pub async fn dismiss_onboarding(&self) -> Result<()> {
        self.mutate_onboarding(|onboarding| {
            if onboarding.completed_at.is_none() {
                onboarding.completed_at = Some(OffsetDateTime::now_utc());
            }
        })
        .await
    }

    /// Toggle `capture_enabled` without round-tripping the entire settings
    /// blob — used by the tray menu and the `set_capture_enabled` Tauri
    /// command. Returns the post-update settings.
    ///
    /// The read-modify-write runs inside [`Self::mutate_settings`], so a
    /// concurrent `update_settings` can neither be rolled back by this
    /// toggle nor leave the returned snapshot stale.
    pub async fn set_capture_enabled(&self, enabled: bool) -> Result<AppSettings> {
        self.mutate_settings(|settings| settings.capture_enabled = enabled)
            .await
    }
}
