pub mod errors;
pub mod factory;
pub mod image_signature;
pub mod limits;
pub mod model;
pub mod panic_report;
pub mod policy;
pub mod repositories;
pub mod services;
pub mod settings;
pub mod storage_location;
pub mod text;

// Payload type of `ImageContent::pending_bytes` / `DatabaseBlob`, re-exported
// so adapters can name it without a direct `bytes` dependency.
pub use bytes::Bytes;
pub use errors::{AppError, PasteFailureReason, Result};
pub use factory::EntryFactory;
pub use image_signature::{
    ImageFormat, SUPPORTED_IMAGE_MIMES, detect as detect_image_signature, matches_declared_mime,
};
pub use limits::{
    CAPTURE_READ_BUDGET, IPC_ENVELOPE_RESERVE_BYTES, IPC_RANK_REASON_BYTES, IPC_ROW_OVERHEAD_BYTES,
    IPC_ROW_SCALAR_BYTES, IPC_SUMMARY_SCALAR_BYTES, MAX_COMBINED_COPY_ENTRIES,
    MAX_DECODED_IMAGE_PIXELS, MAX_DTO_LABEL_BYTES, MAX_DTO_LANGUAGE_BYTES, MAX_DTO_MIME_BYTES,
    MAX_DTO_REPRESENTATION_SUMMARIES, MAX_DTO_SOURCE_APP_NAME_BYTES, MAX_ENTRY_SIZE_BYTES,
    MAX_ENTRY_TEXT_WIRE_BYTES, MAX_IMAGE_ENTRY_SIZE_BYTES, MAX_IPC_BYTES,
    MAX_RESPONSE_TEXT_WIRE_BYTES, ReadBudget, entry_text_fits_wire, json_escaped_len,
    truncate_on_char_boundary,
};
pub use model::*;
pub use policy::{
    MAX_USER_REGEX_LEN, MAX_USER_REGEX_NESTING, SecretAction, SecretDropReason,
    SensitivityClassification, SensitivityClassifier, compile_user_regex,
};
pub use repositories::{AuditLog, EntryRepository, SearchRepository, SettingsRepository};
pub use services::{
    FtsCandidate, FtsQueryMode, MAX_RANKED_CANDIDATES, MAX_RESULT_LIMIT,
    MAX_SEARCH_CANDIDATE_BYTES, NgramCandidate, NgramQueryMode, RankSignals, RankedEntry, Ranker,
    Ranking, SearchCandidateBudget, SearchCandidateProvider, SearchPlan, SearchService,
};
pub use settings::{
    AiSettings, AppDenyRule, AppSettings, Appearance, EARLIEST_CUTOFF, Locale,
    MAX_PALETTE_ROW_COUNT, MAX_PASTE_DELAY_MS, MAX_RETENTION_COUNT, MAX_RETENTION_DAYS,
    OnboardingSettings, PASSWORD_MANAGER_EXTENSIONS, PASSWORD_MANAGER_PRESET, PaletteHotkeyAction,
    PaletteLayout, PalettePosition, PasswordManagerExtension, PasteFormat, PresetEntry,
    REQUIRED_PRIVACY_KEYS, RecentOrder, RetentionDays, RuleSource, SecondaryHotkeyAction,
    SecretHandling, SourceAppIdKind, UpdateChannel, password_manager_preset_rules, validate_hotkey,
};
pub use storage_location::{CloudSyncMatch, CloudSyncProvider, detect_cloud_sync};
pub use text::{has_cjk, is_normalization_boundary, normalize_text};
