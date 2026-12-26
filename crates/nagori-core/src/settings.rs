use std::collections::BTreeMap;
use std::collections::BTreeSet;

use serde::{Deserialize, Deserializer, Serialize};
use time::OffsetDateTime;

use crate::ContentKind;
use crate::errors::{AppError, Result};
use crate::model::{AiActionId, AiProviderKind, ContentHash};
use crate::policy::compile_user_regex;

/// Maximum entries the user can ask retention to keep. Beyond this the
/// retention sweep would no longer fit in a single transaction without
/// risking commit timeouts on slower disks.
pub const MAX_RETENTION_COUNT: usize = 1_000_000;

/// Upper bound for `history_retention_days`. ~10 years of capture; values
/// above this stop being meaningful for a clipboard manager and start
/// hurting retention sweep performance.
pub const MAX_RETENTION_DAYS: u32 = 3650;

/// Smallest `max_total_bytes` a save accepts.
///
/// The field is a raw byte count, so a budget of a few bytes (a half-typed number in the settings form, or
/// `0` sent over IPC) would evict every unpinned entry on the next sweep;
/// 1 MiB still holds a useful amount of text history while ruling that out.
pub const MIN_MAX_TOTAL_BYTES: u64 = 1024 * 1024;

/// The floor [`RetentionDays::cutoff`] saturates to.
///
/// Year zero rather than [`time::PrimitiveDateTime::MIN`], because a cutoff
/// is only useful if it can be compared against stored timestamps, and those
/// are RFC 3339 — a format with no negative years. Saturating past this would
/// hand callers an instant that fails to format instead of one that selects
/// nothing.
pub const EARLIEST_CUTOFF: OffsetDateTime = match time::Date::from_ordinal_date(0, 1) {
    Ok(date) => date.midnight().assume_utc(),
    Err(_) => panic!("day 1 of year zero is a valid date"),
};

/// A validated "older than N days" window, the unit every delete-by-age
/// caller works in.
///
/// The bound is [`MAX_RETENTION_DAYS`] at the top and 1 at the bottom, the
/// same range `history_retention_days` accepts — the two describe the same
/// sweep from opposite ends, so they cannot disagree on what a legal window
/// is. Both ends of the range are load-bearing:
///
/// - Zero is not "no window", it is *every* entry. A caller that means that
///   has to say so (`ClearRequest::All`, `--all`), so a mistyped or defaulted
///   `0` can never turn a bounded sweep into a full wipe.
/// - The ceiling keeps [`RetentionDays::cutoff`] meaningful. Subtracting an
///   unbounded day count from the current instant overflows
///   [`OffsetDateTime`]'s year range and panics — `u32::MAX` days is ~11.7
///   million years — which took down whatever computed it: exit 101 for the
///   CLI, a killed worker for the daemon. Ten years of days leaves the
///   representable range only for an instant already within ten years of the
///   start of time, which `cutoff` saturates rather than panics on.
///
/// `Deserialize` goes through [`RetentionDays::new`], so an out-of-range
/// value arriving over IPC is a decode error at the boundary rather than a
/// panic inside the handler. The representation is a bare integer, so the
/// wire form is unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct RetentionDays(u32);

impl RetentionDays {
    /// Validate a day count against `1..=MAX_RETENTION_DAYS`.
    pub fn new(days: u32) -> Result<Self> {
        if days == 0 || days > MAX_RETENTION_DAYS {
            return Err(AppError::InvalidInput(format!(
                "days must be between 1 and {MAX_RETENTION_DAYS}"
            )));
        }
        Ok(Self(days))
    }

    /// The validated day count.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }

    /// The instant this window starts at: entries created before it are in
    /// scope, entries at or after it are not.
    ///
    /// Total for every `OffsetDateTime`, not just the ones a healthy clock
    /// reports. `now - window` leaves the representable range only when `now`
    /// is itself within the window of the start of time, and that saturates
    /// to [`EARLIEST_CUTOFF`]: no entry is created before it, so such a clock
    /// makes the sweep select nothing. The bare `-` this replaced panicked
    /// instead, and took the caller with it.
    #[must_use]
    pub fn cutoff(self, now: OffsetDateTime) -> OffsetDateTime {
        now.checked_sub(time::Duration::days(i64::from(self.0)))
            .unwrap_or(EARLIEST_CUTOFF)
    }
}

impl<'de> Deserialize<'de> for RetentionDays {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let days = u32::deserialize(deserializer)?;
        Self::new(days).map_err(serde::de::Error::custom)
    }
}

/// Upper bound for `paste_delay_ms`.
///
/// The synthesised ⌘V keystroke needs a few-tens-of-ms wait after focus
/// restoration, but anything beyond a second is indistinguishable from
/// "paste hung" to the user — and at `u64::MAX` the palette would deadlock
/// until the OS killed the daemon.
pub const MAX_PASTE_DELAY_MS: u64 = 1000;

/// Visible row range for the palette result list. Below 1 the palette is
/// empty; above 64 layout overflows the popup and wastes the LRU.
pub const MAX_PALETTE_ROW_COUNT: u32 = 64;

/// Upper bound for `ai.request_timeout_ms`.
///
/// A zero timeout collapses every AI request into an instant deadline (the
/// `Duration::from_millis(0)` the daemon hands `guard_event_stream`), so it
/// is rejected separately. Ten minutes is far longer than any on-device or
/// remote action should need; beyond it a wedged provider could pin a
/// concurrency permit for an unreasonable stretch.
pub const MAX_AI_REQUEST_TIMEOUT_MS: u64 = 600_000;

/// Maximum number of `regex_denylist` patterns the user can configure.
///
/// Each pattern is run against every captured clip, so the per-pattern `DoS`
/// limits (length / nesting / NFA + DFA size) bound a single rule but not the
/// aggregate: thousands of rules would turn each capture into thousands of
/// regex executions. 128 is far above any realistic redaction rule set while
/// keeping the per-capture classifier cost bounded.
pub const MAX_USER_REGEX_COUNT: usize = 128;

/// Identifier kind for a [`AppDenyRule::SourceApp`] entry.
///
/// Each variant pins which `SourceApp` field the matcher should compare
/// against. The split exists so a macOS bundle ID, a Windows executable
/// name, and a Linux desktop ID can sit side-by-side on the same
/// denylist without sharing an opaque string column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceAppIdKind {
    /// macOS bundle identifier (`com.example.app`).
    MacosBundleId,
    /// Basename of the Windows executable, without the `.exe` suffix.
    WindowsExeName,
    /// Fully-qualified Windows executable path. Compared with separator
    /// + case normalisation.
    WindowsExecutablePath,
    /// Linux freedesktop application ID (matches `.desktop` file basename).
    LinuxDesktopId,
    /// Linux Flatpak application ID (`org.example.App`).
    LinuxFlatpakId,
    /// X11 `WM_CLASS` value (reserved for the future X11 platform path).
    X11WmClass,
}

/// Provenance of an [`AppDenyRule`].
///
/// Distinguishes rules that the user explicitly added (`Manual`) from
/// rules that came from a curated preset (`Preset`). The UI uses this
/// to decide whether a row is editable, and the audit story benefits
/// from being able to point at the preset that introduced a rule.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleSource {
    #[default]
    Manual,
    Preset,
}

/// A single entry on the source-app denylist.
///
/// `SourceApp` rules carry a typed identifier (e.g. a macOS bundle ID)
/// and are matched by exact value against the corresponding `SourceApp`
/// field — drift-free in the common "block 1Password" case.
/// `Pattern` rules preserve the original free-text substring matching
/// behaviour so existing settings keep working and advanced users have
/// a hatch for cases the typed identifiers do not cover.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AppDenyRule {
    /// Typed identifier match. Carries the kind, the identifier value,
    /// an optional human-readable label for UI, and the rule's
    /// provenance.
    SourceApp {
        kind: SourceAppIdKind,
        value: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        #[serde(default)]
        source: RuleSource,
    },
    /// Free-text substring match against
    /// `name + bundle_id + executable_path`. Case-insensitive.
    Pattern { value: String },
}

/// One entry in a bundled preset dictionary. Static, owned by the
/// crate, expanded into [`AppDenyRule::SourceApp`] entries on demand.
#[derive(Debug, Clone, Copy)]
pub struct PresetEntry {
    pub kind: SourceAppIdKind,
    pub value: &'static str,
    pub label: &'static str,
}

impl PresetEntry {
    /// Materialise this preset entry as a concrete [`AppDenyRule`].
    /// `source` is stamped `Preset` so the settings UI can render the
    /// row read-only and the audit log keeps track of where the rule
    /// originated.
    #[must_use]
    pub fn to_rule(self) -> AppDenyRule {
        AppDenyRule::SourceApp {
            kind: self.kind,
            value: self.value.to_owned(),
            label: Some(self.label.to_owned()),
            source: RuleSource::Preset,
        }
    }
}

/// Curated password-manager preset. Covers the apps the project's
/// privacy guarantee names explicitly, with both macOS bundle IDs and
/// Windows executable names so the rule fires on either platform.
///
/// Kept hardcoded (not loaded over the network) so an offline install,
/// a hostile DNS, or a supply-chain compromise of an update channel
/// cannot widen or narrow the policy without an app release.
pub const PASSWORD_MANAGER_PRESET: &[PresetEntry] = &[
    // 1Password — modern and Setapp builds share the v8 bundle ID, v7
    // ships under its own. Listing both rules out the "I'm on the v7
    // build" miss.
    PresetEntry {
        kind: SourceAppIdKind::MacosBundleId,
        value: "com.1password.1password",
        label: "1Password",
    },
    PresetEntry {
        kind: SourceAppIdKind::MacosBundleId,
        value: "com.agilebits.onepassword7",
        label: "1Password 7",
    },
    PresetEntry {
        kind: SourceAppIdKind::MacosBundleId,
        value: "com.agilebits.onepassword4",
        label: "1Password (legacy)",
    },
    // Bitwarden desktop. The browser extensions live in the browser
    // process, so the host browser's bundle ID would shadow them —
    // the desktop client is the meaningful target.
    PresetEntry {
        kind: SourceAppIdKind::MacosBundleId,
        value: "com.bitwarden.desktop",
        label: "Bitwarden",
    },
    PresetEntry {
        kind: SourceAppIdKind::MacosBundleId,
        value: "org.keepassxc.keepassxc",
        label: "KeePassXC",
    },
    PresetEntry {
        kind: SourceAppIdKind::MacosBundleId,
        value: "com.apple.Passwords",
        label: "Apple Passwords",
    },
    // Windows side: compare the executable basename (no `.exe`),
    // case-insensitively. The exe name is the most stable identifier
    // we can pin without bringing in MSIX / Program Files (x86) path
    // normalisation.
    PresetEntry {
        kind: SourceAppIdKind::WindowsExeName,
        value: "1password",
        label: "1Password (Windows)",
    },
    PresetEntry {
        kind: SourceAppIdKind::WindowsExeName,
        value: "bitwarden",
        label: "Bitwarden (Windows)",
    },
    PresetEntry {
        kind: SourceAppIdKind::WindowsExeName,
        value: "keepassxc",
        label: "KeePassXC (Windows)",
    },
];

/// A password manager's Chromium browser extension.
///
/// The extension runs inside the browser process, so the browser's own bundle
/// ID is what the source-app denylist sees: blocking Chrome would also drop
/// every ordinary copy from it. Chromium instead tags a renderer-initiated
/// copy with the origin that made it, and for an extension popup or offscreen
/// document that origin is `chrome-extension://<extension_id>/`. Adapters that
/// can read that tag compare its host with [`Self::extension_id`] by exact
/// match.
#[derive(Debug, Clone, Copy)]
pub struct PasswordManagerExtension {
    /// Chrome Web Store extension ID: the host of the extension's
    /// `chrome-extension://` origin. Lowercase `a`–`p`, 32 characters.
    pub extension_id: &'static str,
    pub label: &'static str,
    /// macOS bundle IDs of the same manager's desktop app in
    /// [`PASSWORD_MANAGER_PRESET`], empty when the preset carries none.
    /// Besides the preset itself, a rule that blocks any of them by bundle ID
    /// keeps the extension excluded (see
    /// [`AppSettings::excluded_browser_extensions`]).
    pub desktop_bundle_ids: &'static [&'static str],
}

/// Password-manager browser extensions whose copies are skipped before the
/// clipboard body is read.
///
/// Hardcoded for the same reason as [`PASSWORD_MANAGER_PRESET`]. The source
/// tag is written by whoever publishes the clip, so a third party can forge
/// it: the list only ever adds exclusions, it never makes a clip *more* likely
/// to be recorded.
pub const PASSWORD_MANAGER_EXTENSIONS: &[PasswordManagerExtension] = &[
    PasswordManagerExtension {
        extension_id: "aeblfdkhhhdcdjpifhhbdiojplfjncoa",
        label: "1Password",
        desktop_bundle_ids: &[
            "com.1password.1password",
            "com.agilebits.onepassword7",
            "com.agilebits.onepassword4",
        ],
    },
    PasswordManagerExtension {
        extension_id: "nngceckbapebfimnlniiiahkandclblb",
        label: "Bitwarden",
        desktop_bundle_ids: &["com.bitwarden.desktop"],
    },
    PasswordManagerExtension {
        extension_id: "hdokiejnpimakedhajhdlcegeplioahd",
        label: "LastPass",
        // The preset carries no LastPass desktop app, so only the preset
        // toggle itself covers this extension.
        desktop_bundle_ids: &[],
    },
];

/// Expand [`PASSWORD_MANAGER_PRESET`] into concrete [`AppDenyRule`]s.
///
/// Each rule is stamped with `RuleSource::Preset` so the Settings UI
/// can tell preset-managed entries apart from user-typed patterns.
/// Default settings call this so fresh installs ship with canonical
/// bundle IDs instead of the old hand-typed display-name strings
/// that may or may not have matched the real `SourceApp::name`.
#[must_use]
pub fn password_manager_preset_rules() -> Vec<AppDenyRule> {
    PASSWORD_MANAGER_PRESET
        .iter()
        .copied()
        .map(PresetEntry::to_rule)
        .collect()
}

/// Settings keys whose absence would silently relax a privacy decision.
///
/// [`AppSettings`] carries `#[serde(default)]` so a blob written before a
/// non-privacy field existed still loads. That default is fail-open for these
/// keys specifically. A blob missing `app_denylist` would load with the
/// password-manager preset the user had removed; one missing `regex_denylist`
/// with no user patterns at all; one missing `capture_kinds` would start
/// capturing kinds the user had turned off; one missing `cli_ipc_enabled` would re-open the
/// CLI endpoint; and one missing either size budget would admit clips larger
/// than the user allowed. The retention keys are here for the same reason from
/// the other end: defaulting `history_retention_count` /
/// `history_retention_days` / `max_total_bytes` keeps history the user had
/// asked to be swept, defaulting `clear_on_quit` /
/// `permanent_delete_on_delete` drops deletion guarantees they had turned on,
/// and defaulting `auto_update_check` re-enables a startup network request
/// they had opted out of. Each turns a partially damaged row into a *quietly
/// wider* capture, retention, or network policy.
///
/// [`AppSettings::from_complete_json`] therefore requires every key here to
/// be present before it deserialises anything, so a damaged blob fails the
/// read outright. The daemon and the desktop both refuse to start capture on a
/// settings-load failure, which is the fail-closed behaviour this list exists
/// to trigger.
///
/// A key only belongs here once every release that could have written the row
/// we are reading already persisted it. The completeness gate runs before
/// deserialisation, so listing a key that a shipped release did not write
/// turns that release's rows into an unreadable settings blob: the user
/// upgrades and the app refuses to start with no way back. `otp_detection` is
/// the counter-example and is deliberately absent — it postdates every
/// shipped release, and [`default_otp_detection`] resolves a missing key to
/// the always-on behaviour those releases had, so defaulting it narrows the
/// capture policy instead of widening it. A privacy field added from here on
/// defaults to its strictest value for the same reason rather than joining
/// this list.
pub const REQUIRED_PRIVACY_KEYS: &[&str] = &[
    "app_denylist",
    "regex_denylist",
    "capture_kinds",
    "capture_enabled",
    "cli_ipc_enabled",
    "secret_handling",
    "history_retention_count",
    "history_retention_days",
    "max_total_bytes",
    "clear_on_quit",
    "permanent_delete_on_delete",
    "auto_update_check",
];

/// Settings that used to narrow what is stored and have since been folded into
/// another one. Unknown keys are otherwise ignored, but a caller still sending
/// one of these asked for a protection this build would silently not apply, so
/// [`AppSettings::from_complete_value`] refuses the blob. Stored settings are
/// migrated before they are read and never carry them.
const RETIRED_PRIVACY_KEYS: &[(&str, &str)] =
    &[("block_sensitive_captures", "secret_handling = \"block\"")];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub global_hotkey: String,
    pub history_retention_count: usize,
    pub history_retention_days: Option<u32>,
    #[serde(default = "default_capture_kinds")]
    pub capture_kinds: BTreeSet<ContentKind>,
    /// Byte budget for unpinned live history. Pinned entries are neither
    /// counted nor evicted, so the stored total can exceed this by the size
    /// of the pinned set. `None` disables the byte-budget sweep.
    pub max_total_bytes: Option<u64>,
    /// Cap on the aggregate `entry_thumbnails.byte_count`. `None` disables
    /// the LRU eviction sweep entirely; `Some(0)` evicts every thumbnail
    /// after each generation. The default budget (64 MiB) sits comfortably
    /// below the per-image cap of 256 KiB × ~256 entries, so a typical
    /// history can hold roughly a screen's worth of recent imagery cached.
    /// Thumbnails are derived from the original payload and regenerable on
    /// demand, so the budget can be cleared without losing user data.
    #[serde(default = "default_max_thumbnail_total_bytes")]
    pub max_thumbnail_total_bytes: Option<u64>,
    pub capture_enabled: bool,
    pub auto_paste_enabled: bool,
    pub paste_format_default: PasteFormat,
    pub paste_delay_ms: u64,
    /// Source-app denylist. Mixes typed identifier rules (preferred
    /// for the bundled "Password managers" preset) with free-text
    /// pattern rules (substring match against name / bundle id /
    /// executable path, for cases the typed identifiers do not cover).
    ///
    /// Deserialised strictly: a rule this build cannot parse fails the
    /// whole settings read. Skipping the unreadable rule and keeping the
    /// rest — which this field used to do — silently narrows the
    /// denylist, so the user goes on copying from an app they had
    /// blocked with nothing to tell them the rule stopped applying.
    // `default` resolves to `password_manager_preset_rules` rather than
    // `Vec::default`. Field-level `#[serde(default)]` would call
    // `<Vec<AppDenyRule>>::default()` (empty), but the struct-level
    // intent for a missing field is "user has not opted out of the
    // preset" — i.e. fall back to the same preset the struct's
    // `Default::default()` ships with. Without this, a pre-1.0 settings
    // row that omitted the field would silently drop the password-
    // manager preset on read.
    #[serde(default = "password_manager_preset_rules")]
    pub app_denylist: Vec<AppDenyRule>,
    pub regex_denylist: Vec<String>,
    /// AI feature configuration. Replaces the former flat `ai_enabled` /
    /// `ai_provider` / `semantic_search_enabled` triple. Older settings rows
    /// that still carry those keys deserialize cleanly because unknown fields
    /// are ignored and the new `ai` namespace falls back to its default
    /// (`enabled = false`), matching the previous "AI off" behaviour.
    #[serde(default)]
    pub ai: AiSettings,
    pub cli_ipc_enabled: bool,
    pub locale: Locale,
    pub recent_order: RecentOrder,
    pub appearance: Appearance,
    /// Launch Nagori automatically when the user signs in. Surfaced
    /// through `tauri-plugin-autostart`, which writes a macOS
    /// `LaunchAgent` plist, a Windows `HKCU\…\Run` registry entry, or a
    /// Linux `~/.config/autostart/<bundle>.desktop` file depending on
    /// the OS. Defaults to `false` so existing installations stay
    /// opt-in.
    pub auto_launch: bool,
    /// What the capture pipeline does when an entry classifies as
    /// `Sensitivity::Secret` (api keys, JWTs, private keys, etc). Defaults to
    /// `StoreRedacted` so the durable copy on disk is the redacted form, not
    /// the raw secret — even if the user later exports the DB.
    pub secret_handling: SecretHandling,
    /// User-overridable bindings for in-palette local actions. A missing key
    /// keeps the built-in default defined on the frontend, an empty string
    /// switches the binding off, and any other value replaces the default.
    /// The map is intentionally sparse so users only record their changes.
    #[serde(default)]
    pub palette_hotkeys: BTreeMap<PaletteHotkeyAction, String>,
    /// Optional auxiliary global shortcuts beyond `global_hotkey`. The value
    /// is the same accelerator-string format `tauri-plugin-global-shortcut`
    /// accepts. Empty entries are ignored.
    #[serde(default, deserialize_with = "deserialize_secondary_hotkeys")]
    pub secondary_hotkeys: BTreeMap<SecondaryHotkeyAction, String>,
    /// Number of result rows displayed in the palette before scrolling kicks
    /// in. Used purely for visual sizing — search itself is independent.
    #[serde(default = "default_palette_row_count")]
    pub palette_row_count: u32,
    /// Where the palette opens on the monitor under the pointer.
    #[serde(default)]
    pub palette_position: PalettePosition,
    /// How the palette lays out the list and the preview: side by side, the
    /// list alone at full width, or a narrow list that widens on demand.
    #[serde(default)]
    pub palette_layout: PaletteLayout,
    /// Whether the system tray icon is visible — the macOS menu bar
    /// entry, the Windows notification-area icon, or the Linux
    /// `StatusNotifierItem` / app-indicator. When `false` the user
    /// reaches Nagori only through the global hotkey / CLI. The field
    /// name predates Windows / Linux support and is kept for settings
    /// persistence compatibility.
    #[serde(default = "default_show_in_menu_bar")]
    pub show_in_menu_bar: bool,
    /// When `true`, all non-pinned entries are cleared during app shutdown.
    /// Pinned entries are always preserved.
    #[serde(default)]
    pub clear_on_quit: bool,
    /// When `true`, per-entry delete performs an immediate hard delete instead
    /// of writing a tombstone for the maintenance loop to reclaim later.
    #[serde(default)]
    pub permanent_delete_on_delete: bool,
    /// Gates the digit-only 6–8 character OTP heuristic in the classifier.
    /// When `true` (the default), a clip whose entire trimmed body is a run of
    /// 6–8 ASCII digits is flagged `OneTimePasswordPattern` → `Blocked`; when
    /// `false`, that heuristic is skipped so such bodies classify on their
    /// other signals only. A dedicated `default_otp_detection` fn keeps the
    /// default `true` so upgrading an install whose persisted JSON predates
    /// this key does not silently disable OTP detection (serde defaults are the
    /// entire migration story for the single settings blob).
    #[serde(default = "default_otp_detection")]
    pub otp_detection: bool,
    /// Whether the desktop shell probes the updater endpoint at startup to
    /// surface a "new version available" notification. Disabling this leaves
    /// the manual "Check for updates now" button as the only path.
    #[serde(default = "default_auto_update_check")]
    pub auto_update_check: bool,
    /// Release channel the updater JSON is fetched from. Only `stable` is
    /// currently shipped; the field is persisted so future channels can be
    /// added without breaking the on-disk shape.
    #[serde(default)]
    pub update_channel: UpdateChannel,
    /// Onboarding lifecycle markers. Drives the desktop's "have we ever
    /// asked the user for Accessibility?" / "have we ever observed a
    /// grant?" decisions so the UI can distinguish a real first-launch
    /// from a previously-granted-then-revoked install.
    #[serde(default)]
    pub onboarding: OnboardingSettings,
}

/// Persisted onboarding state the desktop derives its permission UI from.
///
/// All fields are optional so a fresh install starts with `None`s and the
/// frontend's decision tree collapses to `NotRequested`. The canary
/// rollout (v0.0.1, no external users) skips a `schemaIntroducedAt`
/// migration marker — older settings files that lack the namespace fall
/// through to `Default::default()` which is also all-`None`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct OnboardingSettings {
    /// First time `AXIsProcessTrustedWithOptions(prompt: true)` was
    /// invoked. Used to flip the permission UI from `NotRequested` to
    /// `PromptShownNotGranted` once the user has been shown the OS
    /// prompt at least once.
    #[serde(with = "time::serde::rfc3339::option")]
    pub accessibility_prompted_at: Option<OffsetDateTime>,
    /// First time `AXIsProcessTrusted()` was observed as `true`. Sticky:
    /// once set, the permission UI treats a later `false` as
    /// `RevokedAfterGranted` rather than re-entering the prompt
    /// onboarding flow.
    #[serde(with = "time::serde::rfc3339::option")]
    pub accessibility_first_granted_at: Option<OffsetDateTime>,
    /// When the user closed the first-launch welcome. Its presence keeps the
    /// welcome from showing again on later launches.
    #[serde(with = "time::serde::rfc3339::option")]
    pub completed_at: Option<OffsetDateTime>,
}

/// AI feature configuration.
///
/// Two independent toggles plus a provider family selector: `enabled` is the
/// master switch for the model-backed AI actions, `semantic_index_enabled`
/// gates the (separate) semantic search index, and `provider` chooses which
/// backend family resolves the actions. Quick actions are always available and
/// are not gated here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiSettings {
    /// Master toggle for all model-backed AI actions. Default `false` (opt-in).
    pub enabled: bool,
    /// Which provider family backs the AI actions. Default `Disabled`.
    pub provider: AiProviderKind,
    /// Per-action allow-list. Empty means "all actions the provider supports".
    pub allowed_actions: Vec<AiActionId>,
    /// Whether streaming output is surfaced in the UI. Default `true`.
    pub allow_streaming: bool,
    /// Per-request timeout in milliseconds. Default `30_000`.
    pub request_timeout_ms: u64,
    /// Whether the semantic search index is enabled (separate from `enabled`).
    pub semantic_index_enabled: bool,
    /// Whether the background embedding indexer only runs while on AC power.
    /// Default `true` so laptops don't drain the battery building embeddings;
    /// turning it off lets the indexer run on battery too.
    pub semantic_index_ac_power_only: bool,
    /// Whether text in image entries is recognized on device in the background
    /// so screenshots are found by the text they show. Default `false`
    /// (opt-in); turning it off erases the recognized text from the index.
    /// Independent of `enabled`: recognition uses the OS text recognizer, not
    /// a language model.
    pub image_text_index_enabled: bool,
    /// Whether the onboarding banner has been shown and dismissed. Sticky —
    /// not reset when availability changes, so the user's "later" is honoured.
    pub onboarding_dismissed: bool,
    /// Whether to offer an `OpenAI` fallback prompt when the device is not
    /// eligible for Apple Intelligence. Default `true`.
    pub allow_openai_fallback_prompt: bool,
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: AiProviderKind::default(),
            allowed_actions: Vec::new(),
            allow_streaming: true,
            request_timeout_ms: 30_000,
            semantic_index_enabled: false,
            semantic_index_ac_power_only: true,
            image_text_index_enabled: false,
            onboarding_dismissed: false,
            allow_openai_fallback_prompt: true,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PasteFormat {
    #[default]
    Preserve,
    PlainText,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecentOrder {
    #[default]
    ByRecency,
    ByUseCount,
}

/// Where the palette opens on the monitor under the pointer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PalettePosition {
    /// Centred in the monitor's work area, the same place every time.
    #[default]
    Center,
    /// With the pointer over the first result row, so a mouse user's first
    /// pick is under the hand.
    Pointer,
    /// Where the user last dragged it on the monitor under the pointer, kept
    /// per monitor and moved in to stay on screen; centred on a monitor it
    /// was never dragged on.
    Last,
}

/// How the palette lays out the result list and the preview.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaletteLayout {
    /// The list and the preview side by side, always.
    #[default]
    Split,
    /// The list alone at the full window width; the preview opens only on
    /// demand, over the list.
    ListOnly,
    /// A narrow list that widens to the right only while the preview is
    /// asked for or rows are multi-selected, keeping the list where it is.
    Compact,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Appearance {
    Light,
    Dark,
    #[default]
    System,
}

/// Updater release channel.
///
/// Persisted in `AppSettings.update_channel` so the frontend can show the
/// active channel and so tests pin the wire format — the only variant
/// today is `Stable`, but keeping this an enum lets future `Beta` /
/// `Nightly` rollouts land without a settings migration.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateChannel {
    #[default]
    Stable,
}

impl UpdateChannel {
    /// Stable wire-format token, used by the CLI doctor output and the
    /// frontend label rendering. Matches the serde rename above.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Stable => "stable",
        }
    }
}

/// Identifier for a user-rebindable in-palette action.
///
/// The frontend owns the default key bindings; this enum exists so the
/// override map has a stable wire format that does not drift if the UI
/// introduces alias actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PaletteHotkeyAction {
    /// An extra key for moving to the next row, alongside the fixed ↓.
    SelectNext,
    /// An extra key for moving to the previous row, alongside the fixed ↑.
    SelectPrevious,
    Pin,
    /// Keep the palette open across pastes (not the same as pinning an entry).
    KeepOpen,
    OpenActions,
    /// Add the selected row to the multi-selection, or take it out.
    MultiSelect,
    Delete,
    PasteAsPlain,
    CopyWithoutPaste,
    Clear,
    OpenPreview,
}

/// Identifier for an auxiliary global shortcut.
///
/// Each variant is registered alongside the primary palette hotkey
/// independently, and may be left unbound by omitting the entry from the
/// settings map.
///
/// Only non-destructive actions belong here: a global shortcut fires with no
/// palette open and no confirmation surface in front of it, so a mistyped
/// chord would erase the history with nothing to catch it. Clearing the
/// history is therefore a palette action (with its confirmation dialog), not a
/// global one — see [`deserialize_secondary_hotkeys`] for what happens to the
/// binding users had recorded for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SecondaryHotkeyAction {
    /// Re-paste the most recently used entry without opening the palette.
    RepasteLast,
}

/// Read the secondary-hotkey map, dropping bindings whose action no longer
/// exists instead of failing the whole settings row.
///
/// `clear-history` used to be bindable here. A strict map deserialize would
/// turn every stored binding for it into an unparseable settings row — which
/// the store surfaces as a hard error, so a user who had bound the retired
/// action would find the app refusing to load its settings at all. The stale
/// key is simply ignored, and the next settings write drops it for good.
fn deserialize_secondary_hotkeys<'de, D>(
    deserializer: D,
) -> std::result::Result<BTreeMap<SecondaryHotkeyAction, String>, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = BTreeMap::<String, String>::deserialize(deserializer)?;
    Ok(raw
        .into_iter()
        .filter_map(|(action, accelerator)| {
            serde_json::from_value::<SecondaryHotkeyAction>(serde_json::Value::String(action))
                .ok()
                .map(|action| (action, accelerator))
        })
        .collect())
}

/// Handling strategy for entries classified as `Sensitivity::Secret`.
///
/// The capture loop and `nagori add` consult this when a Secret-tagged
/// entry would otherwise land in storage. The default `StoreRedacted` is
/// chosen so that an exported / leaked database never contains raw secret
/// material, even at the cost of being unable to re-paste the original.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecretHandling {
    /// Refuse to store the entry at all. Equivalent to a `Blocked` outcome
    /// but driven by classification, not source-app denylist.
    Block,
    /// Persist the redacted form (built-in patterns + user regexes) as the
    /// authoritative content. Default — the most user-respecting option that
    /// still keeps disk storage safe.
    #[default]
    StoreRedacted,
    /// Persist the original text. Preview is still redacted in the UI, but
    /// the underlying entry retains the raw secret so the user can copy it
    /// back later. Opt-in only.
    StoreFull,
}

/// User-facing language for the desktop UI. Backend log/audit messages and
/// the CLI surface are English-only; this only affects the `WebView` strings.
///
/// Wire format uses BCP-47-ish tags plus the special sentinel `system`. The
/// casing of `zh-Hans` / `zh-Hant` is preserved because the script subtag is
/// the canonical disambiguator for Simplified vs. Traditional Chinese, and
/// the frontend negotiation routes any `zh-*` regional preference onto one of
/// those two based on the `Hant` script.
///
/// `System` is the default. It is the persisted *preference*, not a
/// dictionary key — the frontend resolves it to a concrete locale on each
/// load by reading the OS / `WebView` language preferences, so changing the
/// OS language follows through to the UI without touching settings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Locale {
    #[default]
    #[serde(rename = "system")]
    System,
    #[serde(rename = "en")]
    En,
    #[serde(rename = "ja")]
    Ja,
    #[serde(rename = "ko")]
    Ko,
    #[serde(rename = "zh-Hans")]
    ZhHans,
    #[serde(rename = "zh-Hant")]
    ZhHant,
    #[serde(rename = "de")]
    De,
    #[serde(rename = "fr")]
    Fr,
    #[serde(rename = "es")]
    Es,
}

impl Locale {
    /// The persisted wire tag for this locale, matching the `serde` rename
    /// (`"system"`, `"ja"`, `"zh-Hans"`, …).
    ///
    /// Used to hand the UI-language preference to backends that take a plain
    /// string rather than this enum — notably the AI output-language hint,
    /// where the `system` sentinel is resolved to the OS language downstream.
    #[must_use]
    pub const fn as_tag(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::En => "en",
            Self::Ja => "ja",
            Self::Ko => "ko",
            Self::ZhHans => "zh-Hans",
            Self::ZhHant => "zh-Hant",
            Self::De => "de",
            Self::Fr => "fr",
            Self::Es => "es",
        }
    }
}

impl AppSettings {
    /// Extension IDs from [`PASSWORD_MANAGER_EXTENSIONS`] whose copies the
    /// clipboard reader should skip, given the current source-app denylist.
    ///
    /// Every extension is listed while the password-manager preset is on —
    /// the denylist holds any rule stamped [`RuleSource::Preset`], which is
    /// how the Settings toggle reads it. The test is deliberately not "the
    /// denylist holds this manager's preset rule": a saved denylist keeps the
    /// preset rules of the build that saved it, and some listed managers have
    /// no desktop rule in the preset at all.
    ///
    /// With the preset off, an extension stays listed while another rule
    /// blocks its manager's macOS desktop app by bundle ID. Pattern rules do
    /// not count: their substring match was written against app names, not
    /// against this list.
    #[must_use]
    pub fn excluded_browser_extensions(&self) -> Vec<&'static str> {
        let preset_on = self.app_denylist.iter().any(|rule| {
            matches!(
                rule,
                AppDenyRule::SourceApp {
                    source: RuleSource::Preset,
                    ..
                }
            )
        });
        PASSWORD_MANAGER_EXTENSIONS
            .iter()
            .filter(|ext| {
                preset_on
                    || self.app_denylist.iter().any(|rule| match rule {
                        AppDenyRule::SourceApp {
                            kind: SourceAppIdKind::MacosBundleId,
                            value,
                            ..
                        } => ext
                            .desktop_bundle_ids
                            .iter()
                            .any(|id| id.eq_ignore_ascii_case(value.trim())),
                        _ => false,
                    })
            })
            .map(|ext| ext.extension_id)
            .collect()
    }

    /// Fingerprint of every setting that decides *what content* may reach the
    /// embedding model: the user `regex_denylist`, the source-app denylist,
    /// and OTP detection. Stored in `semantic_index_meta` alongside the vectors so a
    /// later policy edit is detected as an index-invalidating change — the old
    /// vectors may embed content the new policy forbids, so they must be
    /// purged and rebuilt rather than trusted.
    ///
    /// Order-insensitive over the two rule lists (sorted + deduped) so
    /// reordering rules in the settings UI does not force a spurious rebuild.
    /// Code-revision changes to the classifier / redactor themselves are
    /// covered separately by the indexer's `INDEX_VERSION`.
    #[must_use]
    pub fn semantic_policy_hash(&self) -> String {
        let mut regex_rules = self.regex_denylist.clone();
        regex_rules.sort_unstable();
        regex_rules.dedup();
        let mut app_rules: Vec<String> = self
            .app_denylist
            .iter()
            .map(|rule| serde_json::to_string(rule).unwrap_or_default())
            .collect();
        app_rules.sort_unstable();
        app_rules.dedup();
        // `serde_json`'s default map is ordered (BTreeMap), so this canonical
        // payload serializes deterministically.
        let payload = serde_json::json!({
            "version": 1,
            "regex_denylist": regex_rules,
            "app_denylist": app_rules,
            "otp_detection": self.otp_detection,
        });
        ContentHash::sha256(payload.to_string().as_bytes()).value
    }

    /// Read a settings blob, failing closed on anything this build cannot
    /// fully reconstruct. Used for both halves of the settings lifecycle: the
    /// row read back out of `SQLite`, and a client's full-blob update over
    /// IPC.
    ///
    /// Three gates, in order:
    ///
    /// 1. Every key in [`REQUIRED_PRIVACY_KEYS`] must be present. Struct-level
    ///    `#[serde(default)]` would otherwise substitute a default for a
    ///    missing privacy field, which is fail-open: capture would run under a
    ///    policy the user never chose and nothing would say so.
    /// 2. The blob must deserialise in full. A rule shape this build does not
    ///    know — a hand-edited row, or a newer variant seen after a
    ///    downgrade — fails the read instead of being dropped from the list.
    /// 3. [`AppSettings::validate`] must pass, so an out-of-range value in a
    ///    hand-edited row surfaces here rather than wedging a consumer.
    ///
    /// Callers are expected to propagate the error rather than fall back to
    /// [`AppSettings::default`]: the daemon refuses to start and the desktop
    /// leaves its startup gate closed, so capture stays off until the blob is
    /// repaired.
    pub fn from_complete_json(raw: &str) -> Result<Self> {
        let value: serde_json::Value = serde_json::from_str(raw).map_err(|err| {
            AppError::InvalidInput(format!("settings blob is not valid JSON: {err}"))
        })?;
        Self::from_complete_value(value)
    }

    /// [`AppSettings::from_complete_json`] for a blob that is already parsed
    /// (the IPC `UpdateSettings` payload arrives as a `Value`).
    pub fn from_complete_value(value: serde_json::Value) -> Result<Self> {
        let Some(object) = value.as_object() else {
            return Err(AppError::InvalidInput(
                "settings blob must be a JSON object".to_owned(),
            ));
        };
        let missing: Vec<&str> = REQUIRED_PRIVACY_KEYS
            .iter()
            .copied()
            .filter(|key| !object.contains_key(*key))
            .collect();
        if !missing.is_empty() {
            return Err(AppError::InvalidInput(format!(
                "settings blob is missing privacy fields ({}); refusing to substitute defaults",
                missing.join(", ")
            )));
        }
        if let Some((key, instead)) = RETIRED_PRIVACY_KEYS
            .iter()
            .find(|(key, _)| object.contains_key(*key))
        {
            return Err(AppError::InvalidInput(format!(
                "settings blob carries the retired field {key}; use {instead} instead"
            )));
        }
        let settings: Self = serde_json::from_value(value).map_err(|err| {
            AppError::InvalidInput(format!("settings blob could not be read: {err}"))
        })?;
        settings.validate()?;
        Ok(settings)
    }

    /// Validate value-range invariants that the wire format alone cannot
    /// enforce. Run on every entry point that mutates persisted settings —
    /// the storage `save_settings` path, the IPC `UpdateSettings` handler,
    /// and the desktop / CLI startup load — so a hand-edited config file or
    /// a buggy frontend cannot wedge the daemon with values like
    /// `paste_delay_ms = u64::MAX` or `palette_row_count = 0`.
    ///
    /// Besides the scalar ranges this also rejects the structural mistakes
    /// that would otherwise only surface much later (or silently): malformed
    /// auxiliary hotkeys, an empty `capture_kinds` set that would capture
    /// nothing while `capture_enabled` is still on, a degenerate AI request
    /// timeout, and `regex_denylist` patterns that fail to compile under the
    /// same DoS-resistant limits the classifier applies — so a corrupt rule is
    /// caught at the validation boundary rather than when the capture loop
    /// next refreshes settings.
    pub fn validate(&self) -> Result<()> {
        validate_accelerator("global_hotkey", &self.global_hotkey)?;
        if !(1..=MAX_RETENTION_COUNT).contains(&self.history_retention_count) {
            return Err(AppError::InvalidInput(format!(
                "history_retention_count must be between 1 and {MAX_RETENTION_COUNT}"
            )));
        }
        if let Some(days) = self.history_retention_days
            && (days == 0 || days > MAX_RETENTION_DAYS)
        {
            return Err(AppError::InvalidInput(format!(
                "history_retention_days must be between 1 and {MAX_RETENTION_DAYS}"
            )));
        }
        if self.paste_delay_ms > MAX_PASTE_DELAY_MS {
            return Err(AppError::InvalidInput(format!(
                "paste_delay_ms must be <= {MAX_PASTE_DELAY_MS}"
            )));
        }
        if !(1..=MAX_PALETTE_ROW_COUNT).contains(&self.palette_row_count) {
            return Err(AppError::InvalidInput(format!(
                "palette_row_count must be between 1 and {MAX_PALETTE_ROW_COUNT}"
            )));
        }
        if self.capture_kinds.is_empty() {
            return Err(AppError::InvalidInput(
                "capture_kinds must list at least one content kind; use capture_enabled=false to pause capture instead".to_owned(),
            ));
        }
        if self.ai.request_timeout_ms == 0 {
            return Err(AppError::InvalidInput(
                "ai.request_timeout_ms must be greater than 0".to_owned(),
            ));
        }
        if self.ai.request_timeout_ms > MAX_AI_REQUEST_TIMEOUT_MS {
            return Err(AppError::InvalidInput(format!(
                "ai.request_timeout_ms must be <= {MAX_AI_REQUEST_TIMEOUT_MS}"
            )));
        }
        // `max_total_bytes` and `max_thumbnail_total_bytes` are intentionally
        // not cross-validated: the desktop UI exposes the former but not the
        // latter (default 64 MiB), so requiring `thumb <= total` would make an
        // otherwise-reasonable small total budget unsavable with no UI knob to
        // fix it. The two budgets govern independent tables and eviction
        // sweeps, so an inverted pair is suboptimal, not incoherent.
        //
        // Auxiliary shortcuts share `global_hotkey`'s accelerator grammar.
        // Empty values mean "no binding" (a secondary shortcut left unset, a
        // palette binding switched off), so they are skipped rather than
        // rejected.
        for (action, accel) in &self.palette_hotkeys {
            if accel.trim().is_empty() {
                continue;
            }
            validate_accelerator_with(
                &format!("palette_hotkeys[{action:?}]"),
                accel,
                is_valid_palette_key,
            )?;
        }
        for (action, accel) in &self.secondary_hotkeys {
            if accel.trim().is_empty() {
                continue;
            }
            validate_accelerator(&format!("secondary_hotkeys[{action:?}]"), accel)?;
        }
        // Cap the rule count before compiling: each pattern runs against every
        // capture, so an unbounded list defeats the per-pattern DoS limits in
        // aggregate.
        if self.regex_denylist.len() > MAX_USER_REGEX_COUNT {
            return Err(AppError::InvalidInput(format!(
                "regex_denylist must have at most {MAX_USER_REGEX_COUNT} patterns"
            )));
        }
        // Compile every denylist pattern under the same length / nesting /
        // DFA-size limits the classifier enforces, mapping the policy-shaped
        // failure onto an input-validation error so a hostile or malformed
        // rule cannot be persisted or loaded.
        for pattern in &self.regex_denylist {
            compile_user_regex(pattern).map_err(|err| match err {
                AppError::Policy(msg) => AppError::InvalidInput(msg),
                other => other,
            })?;
        }
        Ok(())
    }
}

impl AppSettings {
    /// Validate settings about to replace `previous`, the stored row.
    ///
    /// Runs [`Self::validate`] plus the rules that were added after settings
    /// rows already existed on disk. Those are not part of `validate`, which
    /// also runs when the stored row is loaded at startup: a row saved before
    /// a rule existed must keep loading, since a load failure stops capture
    /// and maintenance. For the same reason they only judge values that
    /// differ from `previous`: an old value carried over unchanged (say, by
    /// pausing capture from the tray) stays accepted, while a newly entered
    /// one is refused. With no stored row every value counts as new.
    ///
    /// - `max_total_bytes` must be at least [`MIN_MAX_TOTAL_BYTES`].
    /// - `global_hotkey` and every set `secondary_hotkeys` binding must hold
    ///   a modifier other than Shift, unless the key is a function key: a
    ///   bare or Shift-only letter would swallow that character in every app.
    /// - A set `palette_hotkeys` binding must not be a character typed into
    ///   the search field (a letter, digit, punctuation or Space with at most
    ///   Shift), and must not resolve to the same chord as another palette
    ///   binding on this OS (`CmdOrCtrl` is Cmd on macOS, Ctrl elsewhere).
    ///   The desktop also refuses collisions with its built-in palette keys,
    ///   which live in the frontend.
    /// - An `app_denylist` rule must have a non-empty value; an empty one
    ///   never matches, so the rule the user meant to add would silently do
    ///   nothing.
    pub fn validate_for_save(&self, previous: Option<&Self>) -> Result<()> {
        self.validate()?;
        if let Some(bytes) = self.max_total_bytes
            && bytes < MIN_MAX_TOTAL_BYTES
            && previous.is_none_or(|p| p.max_total_bytes != self.max_total_bytes)
        {
            return Err(AppError::InvalidInput(format!(
                "max_total_bytes must be at least {MIN_MAX_TOTAL_BYTES} bytes (1 MiB), \
                 or unset to disable the byte budget"
            )));
        }
        if previous.is_none_or(|p| p.global_hotkey != self.global_hotkey) {
            require_global_modifier("global_hotkey", &self.global_hotkey)?;
        }
        for (action, accel) in &self.secondary_hotkeys {
            let unchanged =
                previous.is_some_and(|p| p.secondary_hotkeys.get(action) == Some(accel));
            if accel.trim().is_empty() || unchanged {
                continue;
            }
            require_global_modifier(&format!("secondary_hotkeys[{action:?}]"), accel)?;
        }
        self.validate_palette_hotkeys_for_save(previous)?;
        for (index, rule) in self.app_denylist.iter().enumerate() {
            if previous.is_some_and(|p| p.app_denylist.contains(rule)) {
                continue;
            }
            let value = match rule {
                AppDenyRule::SourceApp { value, .. } | AppDenyRule::Pattern { value } => value,
            };
            if value.trim().is_empty() {
                return Err(AppError::InvalidInput(format!(
                    "app_denylist[{index}] must have a non-empty value"
                )));
            }
        }
        Ok(())
    }
}

impl AppSettings {
    fn validate_palette_hotkeys_for_save(&self, previous: Option<&Self>) -> Result<()> {
        let bound = || {
            self.palette_hotkeys
                .iter()
                .filter(|(_, accel)| !accel.trim().is_empty())
        };
        for (action, accel) in bound() {
            if previous.is_some_and(|p| p.palette_hotkeys.get(action) == Some(accel)) {
                continue;
            }
            let field = format!("palette_hotkeys[{action:?}]");
            let chord = palette_chord(accel);
            if chord.types_text() {
                return Err(AppError::InvalidInput(format!(
                    "{field} types text in the palette's search field; \
                     add Cmd/Ctrl or Alt"
                )));
            }
            if let Some((other, _)) =
                bound().find(|(other, raw)| *other != action && palette_chord(raw) == chord)
            {
                return Err(AppError::InvalidInput(format!(
                    "{field} uses the same keys as palette_hotkeys[{other:?}]"
                )));
            }
        }
        Ok(())
    }
}

/// The chord a palette accelerator (already shape-checked by
/// [`validate_accelerator`]) resolves to on this OS, for comparing bindings.
#[derive(Debug, PartialEq, Eq)]
struct PaletteChord {
    modifiers: std::collections::BTreeSet<&'static str>,
    key: String,
}

impl PaletteChord {
    fn types_text(&self) -> bool {
        self.modifiers.iter().all(|m| *m == "shift")
            && (self.key.chars().count() == 1 || self.key == "space" || self.key == "plus")
    }
}

fn palette_chord(raw: &str) -> PaletteChord {
    let segments: Vec<&str> = raw.trim().split('+').collect();
    let (key, mods) = segments.split_last().unwrap_or((&"", &[]));
    let modifiers = mods
        .iter()
        .filter_map(|m| canonical_modifier(m))
        .map(|m| match m {
            "cmdorctrl" if cfg!(target_os = "macos") => "super",
            "cmdorctrl" => "ctrl",
            other => other,
        })
        .collect();
    PaletteChord {
        modifiers,
        key: key.to_lowercase(),
    }
}

/// Require a global accelerator (already shape-checked by
/// [`validate_accelerator`]) to hold a modifier other than Shift, unless its
/// key is a function key (`F1`–`F24`), which no app types as text.
fn require_global_modifier(field: &str, raw: &str) -> Result<()> {
    let segments: Vec<&str> = raw.trim().split('+').collect();
    let Some((key, mods)) = segments.split_last() else {
        return Ok(());
    };
    let has_non_shift_modifier = mods
        .iter()
        .filter_map(|m| canonical_modifier(m))
        .any(|m| m != "shift");
    if has_non_shift_modifier || is_function_key(key) {
        return Ok(());
    }
    Err(AppError::InvalidInput(format!(
        "{field} needs a modifier other than Shift (Cmd/Ctrl, Alt or Super), \
         or a function key"
    )))
}

fn is_function_key(key: &str) -> bool {
    key.strip_prefix(['F', 'f'])
        .and_then(|n| n.parse::<u8>().ok())
        .is_some_and(|n| (1..=24).contains(&n))
}

/// Validate a Tauri-style global accelerator string ahead of persistence.
///
/// Tauri global-shortcut format: zero or more modifiers, `+`-separated, then
/// exactly one key segment. We can't fully verify the OS will accept the
/// final binding (that depends on the Tauri parser at register time), but
/// catching the obvious shape mistakes here means a typo'd hotkey from the
/// settings UI never lands in storage and silently disables the feature
/// after the next restart.
pub fn validate_hotkey(raw: &str) -> Result<()> {
    validate_accelerator("global_hotkey", raw)
}

/// Shape-check an accelerator string, attributing any failure to `field` so
/// the error names the setting at fault (`global_hotkey`, a `palette_hotkeys`
/// entry, …). See [`validate_hotkey`] for the format the check enforces.
fn validate_accelerator(field: &str, raw: &str) -> Result<()> {
    validate_accelerator_with(field, raw, is_valid_hotkey_key)
}

/// [`validate_accelerator`] with the accepted keys given by `key_ok`.
fn validate_accelerator_with(field: &str, raw: &str, key_ok: fn(&str) -> bool) -> Result<()> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::InvalidInput(format!("{field} must not be empty")));
    }
    if trimmed != raw {
        return Err(AppError::InvalidInput(format!(
            "{field} must not have leading/trailing whitespace"
        )));
    }
    let segments: Vec<&str> = trimmed.split('+').collect();
    if segments.iter().any(|s| s.is_empty()) {
        return Err(AppError::InvalidInput(format!(
            "{field} must not contain empty `+` segments"
        )));
    }
    let (key, mods) = segments.split_last().expect("non-empty after trim check");
    let mut seen = std::collections::HashSet::new();
    for m in mods {
        let canonical = canonical_modifier(m)
            .ok_or_else(|| AppError::InvalidInput(format!("{field}: unknown modifier `{m}`")))?;
        if !seen.insert(canonical) {
            return Err(AppError::InvalidInput(format!(
                "{field}: duplicate modifier `{m}`"
            )));
        }
    }
    if canonical_modifier(key).is_some() {
        return Err(AppError::InvalidInput(format!(
            "{field} must end with a non-modifier key"
        )));
    }
    if !key_ok(key) {
        return Err(AppError::InvalidInput(format!(
            "{field}: invalid key `{key}`"
        )));
    }
    Ok(())
}

fn canonical_modifier(token: &str) -> Option<&'static str> {
    // `meta` / `win` / `windows` / `opt` are kept even though `global-hotkey`'s
    // `parse_hotkey` does not map them: the desktop hotkey recorder emits a
    // literal `Win` for the Meta key on Windows/Linux (see the frontend's
    // `captureFromKeyboardEvent`), so rejecting it here would block saving a
    // recorded binding. Aligning both sides (recorder → `Super`, validator
    // drops these) is a coordinated frontend change tracked separately. All
    // four `CmdOrCtrl` spellings the parser accepts are recognised.
    match token.to_ascii_lowercase().as_str() {
        "cmd" | "command" | "super" | "meta" | "win" | "windows" => Some("super"),
        "ctrl" | "control" => Some("ctrl"),
        "cmdorctrl" | "cmdorcontrol" | "commandorctrl" | "commandorcontrol" => Some("cmdorctrl"),
        "alt" | "option" | "opt" => Some("alt"),
        "shift" => Some("shift"),
        _ => None,
    }
}

/// A palette binding is matched against `KeyboardEvent.key` in the webview,
/// not registered with the OS, so it also takes any single printed character
/// the layout produces — `!` for Shift+1 on a US layout, `ä` on a German one —
/// and `Plus` for the `+` key, which cannot appear bare between separators.
fn is_valid_palette_key(key: &str) -> bool {
    let mut chars = key.chars();
    let single = chars
        .next()
        .filter(|c| chars.next().is_none() && !c.is_whitespace() && !c.is_control());
    single.is_some() || key.eq_ignore_ascii_case("plus") || is_valid_hotkey_key(key)
}

fn is_valid_hotkey_key(key: &str) -> bool {
    // Single printable ASCII char (letter/digit/punct), or a named key from
    // the known whitelist. The named set tracks the accept set of `parse_key`
    // in `global-hotkey` (the parser `tauri-plugin-global-shortcut` delegates
    // to via `Shortcut::from_str`) so the validator does not reject a key the
    // OS would accept at register time. Keep this in sync when bumping the
    // crate. (`RETURN` is the lone superset entry kept for the settings UI.)
    if key.chars().count() == 1 {
        let c = key.chars().next().expect("len-checked above");
        return c.is_ascii_alphanumeric() || "`-=[]\\;',./".contains(c);
    }
    let upper = key.to_ascii_uppercase();
    if let Some(rest) = upper.strip_prefix('F')
        && (1..=3).contains(&rest.len())
        && rest.chars().all(|c| c.is_ascii_digit())
        && let Ok(n) = rest.parse::<u32>()
    {
        return (1..=24).contains(&n);
    }
    // `KeyA`..`KeyZ` and `Digit0`..`Digit9` — the spelled-out forms of the
    // single-char keys handled above. `global-hotkey` accepts both spellings.
    if let Some(rest) = upper.strip_prefix("KEY") {
        return rest.len() == 1 && rest.as_bytes()[0].is_ascii_uppercase();
    }
    if let Some(rest) = upper.strip_prefix("DIGIT") {
        return rest.len() == 1 && rest.as_bytes()[0].is_ascii_digit();
    }
    matches!(
        upper.as_str(),
        // Spelled-out forms of the single-char punctuation keys above.
        "BACKQUOTE"
            | "BACKSLASH"
            | "BRACKETLEFT"
            | "BRACKETRIGHT"
            | "COMMA"
            | "EQUAL"
            | "MINUS"
            | "PERIOD"
            | "QUOTE"
            | "SEMICOLON"
            | "SLASH"
            // Whitespace / editing / navigation.
            | "SPACE"
            | "ENTER"
            | "RETURN"
            | "ESC"
            | "ESCAPE"
            | "TAB"
            | "BACKSPACE"
            | "DELETE"
            | "INSERT"
            | "PAUSE"
            | "PAUSEBREAK"
            | "UP"
            | "DOWN"
            | "LEFT"
            | "RIGHT"
            | "ARROWUP"
            | "ARROWDOWN"
            | "ARROWLEFT"
            | "ARROWRIGHT"
            | "HOME"
            | "END"
            | "PAGEUP"
            | "PAGEDOWN"
            | "CAPSLOCK"
            | "NUMLOCK"
            | "SCROLLLOCK"
            | "PRINTSCREEN"
            // Numeric keypad.
            | "NUMPAD0" | "NUM0"
            | "NUMPAD1" | "NUM1"
            | "NUMPAD2" | "NUM2"
            | "NUMPAD3" | "NUM3"
            | "NUMPAD4" | "NUM4"
            | "NUMPAD5" | "NUM5"
            | "NUMPAD6" | "NUM6"
            | "NUMPAD7" | "NUM7"
            | "NUMPAD8" | "NUM8"
            | "NUMPAD9" | "NUM9"
            | "NUMPADADD" | "NUMADD" | "NUMPADPLUS" | "NUMPLUS"
            | "NUMPADDECIMAL" | "NUMDECIMAL"
            | "NUMPADDIVIDE" | "NUMDIVIDE"
            | "NUMPADENTER" | "NUMENTER"
            | "NUMPADEQUAL" | "NUMEQUAL"
            | "NUMPADMULTIPLY" | "NUMMULTIPLY"
            | "NUMPADSUBTRACT" | "NUMSUBTRACT"
            // Media / volume keys.
            | "AUDIOVOLUMEDOWN" | "VOLUMEDOWN"
            | "AUDIOVOLUMEUP" | "VOLUMEUP"
            | "AUDIOVOLUMEMUTE" | "VOLUMEMUTE"
            | "MEDIAPLAY"
            | "MEDIAPAUSE"
            | "MEDIAPLAYPAUSE"
            | "MEDIASTOP"
            | "MEDIATRACKNEXT"
            | "MEDIATRACKPREV"
            | "MEDIATRACKPREVIOUS"
    )
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            global_hotkey: "CmdOrCtrl+Shift+V".to_owned(),
            history_retention_count: 10_000,
            history_retention_days: Some(90),
            capture_kinds: default_capture_kinds(),
            max_total_bytes: None,
            max_thumbnail_total_bytes: default_max_thumbnail_total_bytes(),
            capture_enabled: true,
            auto_paste_enabled: true,
            paste_format_default: PasteFormat::default(),
            paste_delay_ms: 60,
            app_denylist: password_manager_preset_rules(),
            regex_denylist: Vec::new(),
            ai: AiSettings::default(),
            cli_ipc_enabled: true,
            locale: Locale::default(),
            recent_order: RecentOrder::default(),
            appearance: Appearance::default(),
            auto_launch: false,
            secret_handling: SecretHandling::default(),
            palette_hotkeys: BTreeMap::new(),
            secondary_hotkeys: BTreeMap::new(),
            palette_row_count: default_palette_row_count(),
            palette_position: PalettePosition::default(),
            palette_layout: PaletteLayout::default(),
            show_in_menu_bar: default_show_in_menu_bar(),
            clear_on_quit: false,
            permanent_delete_on_delete: false,
            otp_detection: default_otp_detection(),
            auto_update_check: default_auto_update_check(),
            update_channel: UpdateChannel::default(),
            onboarding: OnboardingSettings::default(),
        }
    }
}

pub const fn default_palette_row_count() -> u32 {
    12
}

pub const fn default_show_in_menu_bar() -> bool {
    true
}

/// Default for `AppSettings::otp_detection`.
///
/// `true` preserves the prior always-on behaviour of the digit-only 6–8
/// character OTP heuristic. It must stay a named fn (not a bare
/// `#[serde(default)]`) so an existing install whose persisted settings JSON
/// lacks the key deserializes with OTP detection enabled rather than off.
/// This default is also why the key is not in [`REQUIRED_PRIVACY_KEYS`]:
/// every row written before the field existed resolves to the stricter
/// setting, so requiring it would only make those rows unreadable.
pub const fn default_otp_detection() -> bool {
    true
}

pub const fn default_auto_update_check() -> bool {
    true
}

pub const fn default_max_thumbnail_total_bytes() -> Option<u64> {
    Some(64 * 1024 * 1024)
}

pub fn default_capture_kinds() -> BTreeSet<ContentKind> {
    [
        ContentKind::Text,
        ContentKind::Url,
        ContentKind::Code,
        ContentKind::Image,
        ContentKind::FileList,
        ContentKind::RichText,
        ContentKind::Unknown,
    ]
    .into_iter()
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_preset_excludes_every_known_password_manager_extension() {
        let ids = AppSettings::default().excluded_browser_extensions();
        let known: Vec<_> = PASSWORD_MANAGER_EXTENSIONS
            .iter()
            .map(|ext| ext.extension_id)
            .collect();
        assert_eq!(ids, known);
    }

    #[test]
    fn an_empty_denylist_excludes_no_extension() {
        let settings = AppSettings {
            app_denylist: Vec::new(),
            ..AppSettings::default()
        };
        assert!(settings.excluded_browser_extensions().is_empty());
    }

    #[test]
    fn an_extension_follows_its_own_desktop_app_rule() {
        let rule = |value: &str, source| AppDenyRule::SourceApp {
            kind: SourceAppIdKind::MacosBundleId,
            value: value.to_owned(),
            label: None,
            source,
        };
        // Only Bitwarden's desktop app is blocked, by a user-typed rule.
        let settings = AppSettings {
            app_denylist: vec![rule(" com.Bitwarden.desktop ", RuleSource::Manual)],
            ..AppSettings::default()
        };
        assert_eq!(
            settings.excluded_browser_extensions(),
            vec!["nngceckbapebfimnlniiiahkandclblb"]
        );
        // Any of a manager's bundle IDs covers its extension.
        let settings = AppSettings {
            app_denylist: vec![rule("com.agilebits.onepassword7", RuleSource::Manual)],
            ..AppSettings::default()
        };
        assert_eq!(
            settings.excluded_browser_extensions(),
            vec!["aeblfdkhhhdcdjpifhhbdiojplfjncoa"]
        );
    }

    #[test]
    fn any_preset_rule_covers_every_extension() {
        // A denylist saved by an older build may hold only some preset rules,
        // and LastPass has no desktop rule in the preset at all.
        let settings = AppSettings {
            app_denylist: vec![AppDenyRule::SourceApp {
                kind: SourceAppIdKind::MacosBundleId,
                value: "com.bitwarden.desktop".to_owned(),
                label: Some("Bitwarden".to_owned()),
                source: RuleSource::Preset,
            }],
            ..AppSettings::default()
        };
        let known: Vec<_> = PASSWORD_MANAGER_EXTENSIONS
            .iter()
            .map(|ext| ext.extension_id)
            .collect();
        assert_eq!(settings.excluded_browser_extensions(), known);
    }

    #[test]
    fn every_extension_names_desktop_apps_the_preset_carries() {
        for ext in PASSWORD_MANAGER_EXTENSIONS {
            for id in ext.desktop_bundle_ids {
                assert!(
                    PASSWORD_MANAGER_PRESET.iter().any(|entry| {
                        entry.kind == SourceAppIdKind::MacosBundleId && entry.value == *id
                    }),
                    "{} names {id}, which the preset does not carry",
                    ext.label
                );
            }
        }
    }

    #[test]
    fn pattern_and_other_platform_rules_do_not_exclude_extensions() {
        let settings = AppSettings {
            app_denylist: vec![
                AppDenyRule::Pattern {
                    value: "bitwarden".to_owned(),
                },
                // Typed by hand: any preset-stamped rule would mean the
                // preset is on, which covers every extension.
                AppDenyRule::SourceApp {
                    kind: SourceAppIdKind::WindowsExeName,
                    value: "1password".to_owned(),
                    label: None,
                    source: RuleSource::Manual,
                },
                AppDenyRule::SourceApp {
                    kind: SourceAppIdKind::MacosBundleId,
                    value: "com.bitwarden".to_owned(),
                    label: None,
                    source: RuleSource::Manual,
                },
            ],
            ..AppSettings::default()
        };
        assert!(settings.excluded_browser_extensions().is_empty());
    }

    #[test]
    fn save_refuses_a_total_budget_below_one_mib() {
        for bytes in [0, 1, 5, MIN_MAX_TOTAL_BYTES - 1] {
            let settings = AppSettings {
                max_total_bytes: Some(bytes),
                ..AppSettings::default()
            };
            assert!(
                settings.validate_for_save(None).is_err(),
                "{bytes} bytes must be refused"
            );
            // A row stored before the rule existed still loads.
            assert!(settings.validate().is_ok());
        }
        for bytes in [Some(MIN_MAX_TOTAL_BYTES), None] {
            let settings = AppSettings {
                max_total_bytes: bytes,
                ..AppSettings::default()
            };
            assert!(settings.validate_for_save(None).is_ok(), "{bytes:?}");
        }
    }

    #[test]
    fn save_requires_a_non_shift_modifier_on_global_hotkeys() {
        for accel in ["A", "Shift+A", "Space", "Shift+1"] {
            let settings = AppSettings {
                global_hotkey: accel.to_owned(),
                ..AppSettings::default()
            };
            assert!(
                settings.validate_for_save(None).is_err(),
                "{accel} must be refused as a global hotkey"
            );
            assert!(settings.validate().is_ok(), "{accel} still loads");
            // Carried over unchanged from the stored row (e.g. while pausing
            // capture), the old value is still accepted.
            let mut paused = settings.clone();
            paused.capture_enabled = false;
            assert!(paused.validate_for_save(Some(&settings)).is_ok(), "{accel}");
        }
        for accel in ["CmdOrCtrl+Shift+V", "Alt+Space", "Win+V", "F13", "Shift+F5"] {
            let settings = AppSettings {
                global_hotkey: accel.to_owned(),
                ..AppSettings::default()
            };
            assert!(settings.validate_for_save(None).is_ok(), "{accel}");
        }
    }

    #[test]
    fn save_requires_a_modifier_on_secondary_hotkeys_but_not_palette_ones() {
        let mut settings = AppSettings::default();
        settings
            .secondary_hotkeys
            .insert(SecondaryHotkeyAction::RepasteLast, "R".to_owned());
        assert!(settings.validate_for_save(None).is_err());
        settings
            .secondary_hotkeys
            .insert(SecondaryHotkeyAction::RepasteLast, String::new());
        assert!(
            settings.validate_for_save(None).is_ok(),
            "unset stays allowed"
        );
        // In-palette bindings only fire while the palette has focus, so a bare
        // non-character key (Delete, F2) is legitimate there.
        let mut settings = AppSettings::default();
        settings
            .palette_hotkeys
            .insert(PaletteHotkeyAction::Delete, "Delete".to_owned());
        assert!(settings.validate_for_save(None).is_ok());
    }

    #[test]
    fn save_refuses_palette_bindings_that_type_into_the_search_field() {
        for accel in ["R", "Shift+R", "Space", "Shift+1", "/"] {
            let mut settings = AppSettings::default();
            settings
                .palette_hotkeys
                .insert(PaletteHotkeyAction::Pin, accel.to_owned());
            assert!(
                settings.validate_for_save(None).is_err(),
                "{accel} must be refused as a palette binding"
            );
        }
        for accel in ["Ctrl+N", "Alt+R", "CmdOrCtrl+Shift+P", "F2"] {
            let mut settings = AppSettings::default();
            settings
                .palette_hotkeys
                .insert(PaletteHotkeyAction::Pin, accel.to_owned());
            assert!(
                settings.validate_for_save(None).is_ok(),
                "{accel} must be accepted as a palette binding"
            );
        }
    }

    #[test]
    fn palette_bindings_take_any_printed_character() {
        for accel in ["CmdOrCtrl+Shift+!", "Alt+ä", "Ctrl+?", "Ctrl+Shift+Plus"] {
            let mut settings = AppSettings::default();
            settings
                .palette_hotkeys
                .insert(PaletteHotkeyAction::Pin, accel.to_owned());
            settings
                .validate_for_save(None)
                .unwrap_or_else(|err| panic!("{accel} must be accepted: {err}"));
        }
        // The global hotkey still follows the OS parser.
        assert!(validate_hotkey("CmdOrCtrl+Shift+!").is_err());
    }

    #[test]
    fn save_treats_an_empty_palette_binding_as_switched_off() {
        let mut settings = AppSettings::default();
        settings
            .palette_hotkeys
            .insert(PaletteHotkeyAction::SelectNext, String::new());
        settings
            .palette_hotkeys
            .insert(PaletteHotkeyAction::SelectPrevious, String::new());
        settings
            .validate_for_save(None)
            .expect("two switched-off bindings never collide");
    }

    #[test]
    fn save_refuses_two_palette_bindings_on_one_chord() {
        let mut settings = AppSettings::default();
        settings
            .palette_hotkeys
            .insert(PaletteHotkeyAction::Pin, "Ctrl+Alt+P".to_owned());
        settings.palette_hotkeys.insert(
            PaletteHotkeyAction::SelectPrevious,
            "control+alt+p".to_owned(),
        );
        let err = settings
            .validate_for_save(None)
            .expect_err("same chord for two actions");
        assert!(err.to_string().contains("palette_hotkeys"), "got: {err}");
    }

    #[test]
    fn save_compares_palette_chords_after_resolving_cmd_or_ctrl() {
        let mut settings = AppSettings::default();
        settings
            .palette_hotkeys
            .insert(PaletteHotkeyAction::Pin, "CmdOrCtrl+P".to_owned());
        settings
            .palette_hotkeys
            .insert(PaletteHotkeyAction::SelectPrevious, "Ctrl+P".to_owned());
        // ⌘P and ⌃P are distinct on macOS; both are Ctrl+P elsewhere.
        assert_eq!(
            settings.validate_for_save(None).is_ok(),
            cfg!(target_os = "macos")
        );
        settings
            .palette_hotkeys
            .insert(PaletteHotkeyAction::SelectPrevious, "Cmd+P".to_owned());
        assert_eq!(
            settings.validate_for_save(None).is_ok(),
            !cfg!(target_os = "macos")
        );
    }

    #[test]
    fn save_keeps_accepting_a_stored_palette_collision_it_did_not_change() {
        // A pair saved before this check existed must not block saving
        // unrelated settings; only a newly entered collision is refused.
        let mut previous = AppSettings::default();
        previous
            .palette_hotkeys
            .insert(PaletteHotkeyAction::Pin, "Alt+P".to_owned());
        previous
            .palette_hotkeys
            .insert(PaletteHotkeyAction::Delete, "Alt+P".to_owned());
        let mut next = previous.clone();
        next.palette_row_count = 9;
        next.validate_for_save(Some(&previous))
            .expect("unchanged collision stays loadable and saveable");
        next.palette_hotkeys
            .insert(PaletteHotkeyAction::KeepOpen, "Alt+P".to_owned());
        assert!(next.validate_for_save(Some(&previous)).is_err());
    }

    #[test]
    fn palette_hotkey_actions_use_kebab_case_on_the_wire() {
        let json = serde_json::json!({
            "select-next": "Ctrl+J",
            "select-previous": "",
            "keep-open": "CmdOrCtrl+Alt+P",
            "open-actions": "CmdOrCtrl+L",
            "multi-select": "CmdOrCtrl+M",
        });
        let map: BTreeMap<PaletteHotkeyAction, String> =
            serde_json::from_value(json).expect("known actions");
        assert_eq!(
            map.get(&PaletteHotkeyAction::SelectPrevious),
            Some(&String::new())
        );
        assert_eq!(map.len(), 5);
    }

    #[test]
    fn save_refuses_an_empty_app_denylist_value() {
        for rule in [
            AppDenyRule::SourceApp {
                kind: SourceAppIdKind::WindowsExeName,
                value: "  ".to_owned(),
                label: None,
                source: RuleSource::Manual,
            },
            AppDenyRule::Pattern {
                value: String::new(),
            },
        ] {
            let mut settings = AppSettings::default();
            settings.app_denylist.push(rule);
            assert!(settings.validate_for_save(None).is_err());
        }
    }

    #[test]
    fn validate_hotkey_accepts_common_shapes() {
        for ok in [
            "CmdOrCtrl+Shift+V",
            "Cmd+V",
            "Ctrl+Alt+P",
            "Shift+F12",
            "Alt+Space",
            "CmdOrCtrl+Enter",
        ] {
            validate_hotkey(ok).unwrap_or_else(|err| panic!("expected `{ok}` to validate: {err}"));
        }
    }

    #[test]
    fn validate_hotkey_accepts_keypad_media_and_named_keys() {
        // These are accepted by `global-hotkey`'s `parse_key`, so the
        // validator must not false-reject them (the previous whitelist did).
        for ok in [
            "Cmd+Numpad5",
            "Cmd+NumpadAdd",
            "Cmd+NumpadEnter",
            "CmdOrCtrl+VolumeUp",
            "Ctrl+MediaPlayPause",
            "Cmd+Pause",
            "Cmd+ArrowUp",
            // Spelled-out forms of single-char keys.
            "Cmd+KeyA",
            "Cmd+Digit0",
            "Cmd+BracketLeft",
            "Cmd+Comma",
            // All four CmdOrCtrl spellings global-hotkey accepts.
            "CmdOrControl+V",
            "CommandOrControl+V",
        ] {
            validate_hotkey(ok).unwrap_or_else(|err| panic!("expected `{ok}` to validate: {err}"));
        }
    }

    #[test]
    fn validate_rejects_too_many_regex_denylist_patterns() {
        let settings = AppSettings {
            regex_denylist: vec!["a".to_owned(); MAX_USER_REGEX_COUNT + 1],
            ..AppSettings::default()
        };
        assert!(matches!(
            settings.validate(),
            Err(AppError::InvalidInput(_))
        ));
        // The cap itself must remain valid.
        let at_cap = AppSettings {
            regex_denylist: vec!["a".to_owned(); MAX_USER_REGEX_COUNT],
            ..AppSettings::default()
        };
        at_cap
            .validate()
            .expect("rule count at the cap must validate");
    }

    #[test]
    fn validate_hotkey_rejects_bad_shapes() {
        for bad in [
            "",
            "  ",
            "Cmd",               // modifier only
            "Cmd+",              // empty key
            "+Cmd+V",            // empty leading segment
            "Cmd++V",            // empty middle segment
            "Cmd+Foo+V",         // unknown modifier
            "Cmd+Shift+Shift+V", // duplicate modifier (after canonicalization)
            "Cmd+F25",           // function key out of range
            "Cmd+Hyperspace",    // unknown named key
            " Cmd+V",            // leading whitespace
            "Cmd+V ",            // trailing whitespace
        ] {
            assert!(
                validate_hotkey(bad).is_err(),
                "expected `{bad}` to be rejected"
            );
        }
    }

    #[test]
    fn validate_accepts_defaults() {
        AppSettings::default()
            .validate()
            .expect("default settings must validate");
    }

    #[test]
    fn typed_denylist_rules_round_trip_through_the_strict_read() {
        // The wire shape is what persisted rows contain, so pin it as JSON:
        // a renamed tag or field would round-trip through serde on its own
        // but stop reading rows written by earlier releases.
        let rules_json = serde_json::json!([
            { "type": "pattern", "value": "Secrets" },
            {
                "type": "source_app",
                "kind": "macos_bundle_id",
                "value": "com.example.app",
                "label": "Example",
                "source": "preset"
            }
        ]);
        let mut value = serde_json::to_value(AppSettings::default()).expect("settings serialize");
        value["app_denylist"] = rules_json.clone();
        let raw = serde_json::to_string(&value).expect("blob serialize");

        let settings =
            AppSettings::from_complete_json(&raw).expect("typed rules pass the strict read");
        assert_eq!(
            settings.app_denylist,
            vec![
                AppDenyRule::Pattern {
                    value: "Secrets".to_owned()
                },
                AppDenyRule::SourceApp {
                    kind: SourceAppIdKind::MacosBundleId,
                    value: "com.example.app".to_owned(),
                    label: Some("Example".to_owned()),
                    source: RuleSource::Preset,
                },
            ]
        );

        let written = serde_json::to_value(&settings).expect("settings serialize");
        assert_eq!(written["app_denylist"], rules_json);
        let reread = AppSettings::from_complete_json(
            &serde_json::to_string(&written).expect("blob serialize"),
        )
        .expect("the written blob reads back");
        assert_eq!(reread, settings);
    }

    #[test]
    fn a_denylist_rule_this_build_cannot_read_fails_the_whole_settings_read() {
        // Previously the unreadable rule was warned about and skipped, and the
        // remaining rules loaded. That is fail-open: the user keeps copying
        // from an app they had blocked, with nothing to tell them the rule
        // stopped applying. The read must fail so capture never starts under a
        // policy we cannot reconstruct.
        let mut value = serde_json::to_value(AppSettings::default()).expect("settings serialize");
        value["app_denylist"] = serde_json::json!([
            { "type": "future_variant", "value": "x" },
            { "type": "pattern", "value": "keep-me" }
        ]);
        let raw = serde_json::to_string(&value).expect("blob serialize");
        let err = AppSettings::from_complete_json(&raw)
            .expect_err("an unreadable rule must fail the read");
        assert!(
            matches!(err, AppError::InvalidInput(_)),
            "expected InvalidInput, got {err:?}"
        );
    }

    #[test]
    fn the_legacy_free_text_denylist_shape_is_no_longer_accepted() {
        // Rules used to be persisted as bare strings and were lifted into
        // `Pattern` on read. That compatibility path is gone: the blob is read
        // strictly, so an old shape is a repair prompt rather than a silent
        // reinterpretation.
        let mut value = serde_json::to_value(AppSettings::default()).expect("settings serialize");
        value["app_denylist"] = serde_json::json!(["1Password", "Bitwarden"]);
        let raw = serde_json::to_string(&value).expect("blob serialize");
        assert!(AppSettings::from_complete_json(&raw).is_err());
    }

    #[test]
    fn a_blob_from_before_the_settings_trim_keeps_every_other_choice() {
        // Earlier releases persisted the launch-capture, clear-confirmation
        // and preview-pane switches. Their keys are simply ignored now, and
        // the privacy and retention choices stored beside them survive.
        let mut value = serde_json::to_value(AppSettings {
            regex_denylist: vec!["secret-[0-9]+".to_owned()],
            history_retention_count: 42,
            history_retention_days: Some(9),
            clear_on_quit: true,
            secret_handling: SecretHandling::Block,
            palette_layout: PaletteLayout::Compact,
            ..AppSettings::default()
        })
        .expect("settings serialize");
        let object = value
            .as_object_mut()
            .expect("settings serialize to an object");
        object.insert(
            "capture_initial_clipboard_on_launch".to_owned(),
            serde_json::json!(false),
        );
        object.insert("confirm_clear_history".to_owned(), serde_json::json!(false));
        object.insert("show_preview_pane".to_owned(), serde_json::json!(false));
        let raw = serde_json::to_string(&value).expect("blob serialize");

        let settings = AppSettings::from_complete_json(&raw).expect("the old blob still reads");
        assert_eq!(settings.regex_denylist, vec!["secret-[0-9]+".to_owned()]);
        assert_eq!(settings.history_retention_count, 42);
        assert_eq!(settings.history_retention_days, Some(9));
        assert!(settings.clear_on_quit);
        assert_eq!(settings.secret_handling, SecretHandling::Block);
        assert_eq!(settings.palette_layout, PaletteLayout::Compact);
        let written = serde_json::to_value(&settings).expect("settings serialize");
        for key in [
            "capture_initial_clipboard_on_launch",
            "confirm_clear_history",
            "show_preview_pane",
        ] {
            assert!(written.get(key).is_none(), "{key} is no longer written");
        }
    }

    #[test]
    fn the_list_only_layout_round_trips() {
        let value = serde_json::to_value(PaletteLayout::ListOnly).expect("layout serialize");
        assert_eq!(value, serde_json::json!("list_only"));
        let layout: PaletteLayout = serde_json::from_value(value).expect("layout deserialize");
        assert_eq!(layout, PaletteLayout::ListOnly);
    }

    #[test]
    fn a_blob_missing_a_privacy_field_is_refused_rather_than_defaulted() {
        // Each of these, if defaulted, silently widens what gets captured or
        // what gets stored in the clear.
        for key in REQUIRED_PRIVACY_KEYS {
            let mut value =
                serde_json::to_value(AppSettings::default()).expect("settings serialize");
            value
                .as_object_mut()
                .expect("settings serialize to an object")
                .remove(*key);
            let raw = serde_json::to_string(&value).expect("blob serialize");
            assert!(
                AppSettings::from_complete_json(&raw).is_err(),
                "a blob missing `{key}` must fail the read"
            );
        }
    }

    #[test]
    fn a_blob_with_a_retired_privacy_field_is_refused_rather_than_ignored() {
        // An old script asking for "never store" beside "store as is" must not
        // end up storing secrets because its first wish is no longer known.
        let mut value = serde_json::to_value(AppSettings {
            secret_handling: SecretHandling::StoreFull,
            ..AppSettings::default()
        })
        .expect("settings serialize");
        value["block_sensitive_captures"] = serde_json::json!(true);
        let err = AppSettings::from_complete_value(value).expect_err("the retired key is refused");
        assert!(err.to_string().contains("secret_handling"), "{err}");
    }

    #[test]
    fn a_blob_written_before_otp_detection_existed_loads_with_detection_on() {
        // Shape of a row persisted by a release that predates the field. The
        // completeness gate runs before deserialisation, so requiring
        // `otp_detection` made every such row an unreadable blob and left the
        // app refusing to start after an upgrade. Defaulting it is the
        // stricter outcome: the detector stays on, exactly as it was in the
        // release that wrote the row.
        let mut value = serde_json::to_value(AppSettings::default()).expect("settings serialize");
        value
            .as_object_mut()
            .expect("settings serialize to an object")
            .remove("otp_detection");
        let raw = serde_json::to_string(&value).expect("blob serialize");
        let settings = AppSettings::from_complete_json(&raw)
            .expect("a row written before the field existed must load");
        assert!(settings.otp_detection);
    }

    #[test]
    fn a_blob_missing_a_non_privacy_field_still_loads() {
        // The completeness gate is deliberately narrow: a blob written before
        // a cosmetic field existed must still load, or every added setting
        // would be a breaking read.
        let mut value = serde_json::to_value(AppSettings::default()).expect("settings serialize");
        value
            .as_object_mut()
            .expect("settings serialize to an object")
            .remove("palette_row_count");
        let raw = serde_json::to_string(&value).expect("blob serialize");
        let settings =
            AppSettings::from_complete_json(&raw).expect("a missing cosmetic field must load");
        assert_eq!(settings.palette_row_count, default_palette_row_count());
    }

    #[test]
    fn a_complete_blob_round_trips_through_the_strict_read() {
        let settings = AppSettings {
            regex_denylist: vec!["secret".to_owned()],
            secret_handling: SecretHandling::Block,
            ..AppSettings::default()
        };
        let raw = serde_json::to_string(&settings).expect("settings serialize");
        assert_eq!(
            AppSettings::from_complete_json(&raw).expect("a complete blob must load"),
            settings
        );
    }

    #[test]
    fn validate_rejects_empty_capture_kinds() {
        let mut settings = AppSettings::default();
        settings.capture_kinds.clear();
        assert!(matches!(
            settings.validate(),
            Err(AppError::InvalidInput(_))
        ));
    }

    #[test]
    fn validate_rejects_degenerate_ai_timeout() {
        let mut settings = AppSettings::default();
        settings.ai.request_timeout_ms = 0;
        assert!(matches!(
            settings.validate(),
            Err(AppError::InvalidInput(_))
        ));

        settings.ai.request_timeout_ms = MAX_AI_REQUEST_TIMEOUT_MS + 1;
        assert!(matches!(
            settings.validate(),
            Err(AppError::InvalidInput(_))
        ));

        settings.ai.request_timeout_ms = MAX_AI_REQUEST_TIMEOUT_MS;
        settings
            .validate()
            .expect("the boundary value must validate");
    }

    #[test]
    fn validate_allows_thumbnail_budget_above_total() {
        // The two byte budgets are not cross-validated (the UI exposes only
        // `max_total_bytes`), so a small total with the default thumbnail cap
        // must still save.
        let settings = AppSettings {
            max_total_bytes: Some(1_000),
            max_thumbnail_total_bytes: Some(64 * 1024 * 1024),
            ..AppSettings::default()
        };
        settings
            .validate()
            .expect("independent byte budgets must validate");
    }

    #[test]
    fn validate_rejects_uncompilable_regex_denylist() {
        let settings = AppSettings {
            regex_denylist: vec!["valid".to_owned(), "(".to_owned()],
            ..AppSettings::default()
        };
        assert!(matches!(
            settings.validate(),
            Err(AppError::InvalidInput(_))
        ));
    }

    #[test]
    fn validate_checks_auxiliary_hotkeys_but_skips_empty() {
        let mut settings = AppSettings::default();
        // A malformed binding is rejected and attributed to the field.
        settings
            .palette_hotkeys
            .insert(PaletteHotkeyAction::Pin, "Cmd+".to_owned());
        match settings.validate() {
            Err(AppError::InvalidInput(msg)) => {
                assert!(msg.contains("palette_hotkeys"), "got: {msg}");
            }
            other => panic!("expected InvalidInput, got {other:?}"),
        }

        // An empty value means "unset" and is skipped, not rejected.
        let mut settings = AppSettings::default();
        settings
            .secondary_hotkeys
            .insert(SecondaryHotkeyAction::RepasteLast, String::new());
        settings
            .validate()
            .expect("empty auxiliary hotkey must be treated as unset");
    }

    #[test]
    fn retention_days_accepts_the_whole_legal_window_and_nothing_else() {
        assert_eq!(RetentionDays::new(1).expect("1 day").get(), 1);
        assert_eq!(
            RetentionDays::new(MAX_RETENTION_DAYS)
                .expect("the ceiling")
                .get(),
            MAX_RETENTION_DAYS
        );
        // Zero means "everything", which callers have to ask for explicitly,
        // and the ceiling is what keeps `cutoff` from overflowing.
        for rejected in [0, MAX_RETENTION_DAYS + 1, u32::MAX] {
            assert!(
                matches!(RetentionDays::new(rejected), Err(AppError::InvalidInput(_))),
                "{rejected} days must be rejected"
            );
        }
    }

    #[test]
    fn retention_days_cutoff_stays_in_range_across_the_window() {
        let now = OffsetDateTime::now_utc();
        let one = RetentionDays::new(1).expect("1 day").cutoff(now);
        assert_eq!(now - one, time::Duration::days(1));
        // The old code subtracted an unbounded day count here and panicked
        // on the way out of `OffsetDateTime`'s year range. At the ceiling the
        // result is still an ordinary timestamp.
        let ceiling = RetentionDays::new(MAX_RETENTION_DAYS)
            .expect("the ceiling")
            .cutoff(now);
        assert!(ceiling < now);
        assert_eq!(now - ceiling, time::Duration::days(3650));

        // `cutoff` takes any timestamp, not just a clock reading, so the
        // instants where the subtraction cannot land in range saturate.
        let start_of_time = time::PrimitiveDateTime::MIN.assume_utc();
        for days in [1, MAX_RETENTION_DAYS] {
            let window = RetentionDays::new(days).expect("a legal window");
            assert_eq!(
                window.cutoff(start_of_time),
                EARLIEST_CUTOFF,
                "{days} days before the start of time must saturate, not panic"
            );
        }
        // The floor has to survive the round trip into storage, or the
        // saturated sweep fails to format its bound instead of matching no
        // rows. RFC 3339 has no negative years, which is what rules out
        // `PrimitiveDateTime::MIN` here.
        assert_eq!(
            EARLIEST_CUTOFF
                .format(&time::format_description::well_known::Rfc3339)
                .expect("the floor must render as RFC 3339"),
            "0000-01-01T00:00:00Z"
        );
    }

    #[test]
    fn retention_days_decodes_as_a_bare_integer_and_rejects_out_of_range_wire_values() {
        let days: RetentionDays = serde_json::from_str("30").expect("a legal window decodes");
        assert_eq!(days.get(), 30);
        assert_eq!(
            serde_json::to_string(&days).expect("serialize"),
            "30",
            "the wire form must stay a bare integer"
        );
        // A peer sending either of these used to panic the handler that
        // computed the cutoff; now it fails at the decode boundary.
        for raw in ["0", "4294967295"] {
            assert!(
                serde_json::from_str::<RetentionDays>(raw).is_err(),
                "{raw} must fail to decode"
            );
        }
    }

    #[test]
    fn semantic_policy_hash_is_stable_and_order_insensitive() {
        let a = AppSettings {
            regex_denylist: vec!["SECRET-\\d+".to_owned(), "INTERNAL-\\d+".to_owned()],
            ..Default::default()
        };
        let b = AppSettings {
            regex_denylist: vec!["INTERNAL-\\d+".to_owned(), "SECRET-\\d+".to_owned()],
            ..Default::default()
        };
        // Same rules in a different order fingerprint identically, so
        // reordering rules in the UI does not force a spurious rebuild.
        assert_eq!(a.semantic_policy_hash(), b.semantic_policy_hash());
        // And the fingerprint is deterministic across calls.
        assert_eq!(a.semantic_policy_hash(), a.semantic_policy_hash());
    }

    #[test]
    fn semantic_policy_hash_tracks_every_content_policy_field() {
        let base = AppSettings::default();
        let base_hash = base.semantic_policy_hash();

        let mut regex = base.clone();
        regex.regex_denylist.push("ACME-\\d+".to_owned());
        assert_ne!(regex.semantic_policy_hash(), base_hash);

        let mut otp = base.clone();
        otp.otp_detection = !otp.otp_detection;
        assert_ne!(otp.semantic_policy_hash(), base_hash);

        let mut apps = base;
        apps.app_denylist.push(AppDenyRule::Pattern {
            value: "example-vault".to_owned(),
        });
        assert_ne!(apps.semantic_policy_hash(), base_hash);
    }

    #[test]
    fn semantic_policy_hash_ignores_unrelated_settings() {
        let base = AppSettings::default();
        let mut unrelated = base.clone();
        unrelated.paste_delay_ms += 10;
        unrelated.history_retention_count += 1;
        unrelated.ai.semantic_index_enabled = !unrelated.ai.semantic_index_enabled;
        // Toggling the index or tweaking non-privacy knobs must not
        // invalidate stored vectors.
        assert_eq!(
            unrelated.semantic_policy_hash(),
            base.semantic_policy_hash()
        );
    }

    #[test]
    fn stored_binding_for_a_retired_secondary_action_is_dropped_not_fatal() {
        // Settings written before `clear-history` stopped being a global
        // shortcut must still load: the retired key is ignored and the
        // surviving binding is preserved, rather than the whole row failing to
        // parse and taking the user's settings down with it.
        let json = serde_json::json!({
            "secondary_hotkeys": {
                "repaste-last": "Cmd+Alt+V",
                "clear-history": "Cmd+Shift+X",
            }
        });
        let settings: AppSettings =
            serde_json::from_value(json).expect("a retired binding must not fail the row");
        assert_eq!(
            settings
                .secondary_hotkeys
                .get(&SecondaryHotkeyAction::RepasteLast),
            Some(&"Cmd+Alt+V".to_owned()),
        );
        assert_eq!(settings.secondary_hotkeys.len(), 1);
    }
}
