// Frontend data contracts mirrored from `nagori-core` domain types.

export type ContentKind = 'text' | 'url' | 'code' | 'image' | 'fileList' | 'richText' | 'unknown';

export const CONTENT_KINDS: readonly ContentKind[] = [
  'text',
  'url',
  'code',
  'image',
  'fileList',
  'richText',
  'unknown',
];

export type Sensitivity = 'Unknown' | 'Public' | 'Private' | 'Secret' | 'Blocked';

export type SearchMode = 'Auto' | 'Recent' | 'Exact' | 'Fuzzy' | 'FullText' | 'Semantic';

export type RankReason =
  | 'NameMatch'
  | 'ExactMatch'
  | 'PrefixMatch'
  | 'SubstringMatch'
  | 'FullTextMatch'
  | 'NgramMatch'
  | 'SemanticMatch'
  | 'Recent'
  | 'FrequentlyUsed'
  | 'Pinned';

// Deterministic on-device quick actions (no language model). Mirrors
// `nagori_core::QuickActionId`.
export type QuickActionId =
  | 'FormatJson'
  | 'ExtractTasks'
  | 'RedactSecrets'
  | 'SummarizeFirstSentence';

// Model-backed AI actions resolved through the engine. Mirrors
// `nagori_core::AiActionId`. The text-generation actions (everything but
// `Translate`) and `Translate` are wired on macOS; on other platforms they
// report `capabilityMismatch`.
export type AiActionId =
  | 'Summarize'
  | 'Translate'
  | 'Rewrite'
  | 'FormatMarkdown'
  | 'ExtractTasks'
  | 'ExplainCode';

// Which provider family backs the AI actions. Mirrors
// `nagori_core::AiProviderKind`.
export type AiProviderKind = 'disabled' | 'appleNative' | 'openAiCompatible';

// Mirrors `nagori_core::AiSettings`.
export type AiSettings = {
  enabled: boolean;
  provider: AiProviderKind;
  allowedActions: AiActionId[];
  allowStreaming: boolean;
  requestTimeoutMs: number;
  semanticIndexEnabled: boolean;
  semanticIndexAcPowerOnly: boolean;
  // Recognize text in images in the background so screenshots are found by
  // the text they show. Turning it off erases the recognized text.
  imageTextIndexEnabled: boolean;
  onboardingDismissed: boolean;
  allowOpenaiFallbackPrompt: boolean;
};

// Coarse state of the semantic index. Mirrors `nagori_core::SemanticIndexState`
// (snake_case via serde).
export type SemanticIndexState =
  | 'disabled'
  | 'unsupported'
  | 'unavailable'
  | 'ready'
  | 'indexing'
  | 'paused';

// Mirrors the desktop `SemanticIndexStatusDto`.
export type SemanticIndexStatus = {
  state: SemanticIndexState;
  indexed: number;
  pending: number;
  total: number;
  model?: string;
};

// Per-action availability status. Mirrors `nagori_core::PerActionStatus`
// (snake_case via serde).
export type AiActionStatus =
  | 'available'
  | 'disabled_by_settings'
  | 'capability_mismatch'
  | 'os_unavailable'
  | 'asset_missing'
  | 'language_unsupported'
  | 'not_configured'
  | 'unknown';

export type AiActionAvailability = {
  action: AiActionId;
  status: AiActionStatus;
  available: boolean;
  remediation?: string;
};

export type AiOverallStatus = 'available' | 'unavailable' | 'disabled';

export type AiAvailability = {
  provider: AiProviderKind;
  overallStatus: AiOverallStatus;
  actions: AiActionAvailability[];
};

// Payloads of the messages a model-backed action streams on its channel (see
// `startAiAction`).
export type AiDeltaEvent = { requestId: string; seq: number; text: string };
export type AiReplaceEvent = { requestId: string; seq: number; text: string };
export type AiDoneEvent = {
  requestId: string;
  finalText: string;
  createdEntryId?: string | null;
  warnings: string[];
};
export type AiErrorEvent = {
  requestId: string;
  code: string;
  message: string;
  remediation?: string | null;
};
export type AiCancelledEvent = { requestId: string };
// One streamed message, tagged with its kind. A run streams `delta` (appended
// text) and/or `replace` (full-snapshot reset) and ends with exactly one of
// `done`, `cancelled` or `error`. Keep the kinds in lockstep with the `AI_*`
// constants in `src-tauri/src/commands/ai_commands.rs`.
export type AiStreamEvent =
  | { kind: 'delta'; payload: AiDeltaEvent }
  | { kind: 'replace'; payload: AiReplaceEvent }
  | { kind: 'done'; payload: AiDoneEvent }
  | { kind: 'error'; payload: AiErrorEvent }
  | { kind: 'cancelled'; payload: AiCancelledEvent };

export type SearchResultDto = {
  id: string;
  kind: ContentKind;
  preview: string;
  score: number;
  createdAt: string;
  pinned: boolean;
  sensitivity: Sensitivity;
  // Hash of the body behind the row, on rows a combined copy takes. Absent on
  // the rest: images, files and masked entries.
  contentHash?: string;
  rankReasons: RankReason[];
  sourceAppName?: string;
  // Canonical code language id (`json`, `rust`, …) for `code` rows, detected
  // by the daemon. Drives the result-row language badge; absent for non-code
  // rows and for legacy code rows captured before detection landed (the row
  // falls back to a client-side sniff then).
  language?: string;
  // Pixel dimensions for `image` rows when a capture-time header probe
  // recorded them. Absent for non-image rows and for images captured before
  // the probe landed.
  imageWidth?: number;
  imageHeight?: number;
  // User-given name, shown ahead of the preview. Absent for unnamed entries.
  label?: string;
  representationSummary: RepresentationSummary[];
  // Basename-first projection for `fileList` rows, hydrated by the backend.
  // Absent for other kinds and for sensitive file lists (those fall back to
  // the redacted `preview`).
  fileSummary?: FileSummary;
};

// One line of text recognized in an image. The box is a fraction of the
// image size with a top-left origin. Mirrors `RecognizedLineDto`.
export type RecognizedLine = {
  text: string;
  x: number;
  y: number;
  width: number;
  height: number;
};

// Text extracted from an image. Mirrors `RecognizedTextDto`.
export type RecognizedText = {
  text: string;
  lines: RecognizedLine[];
  // The image was masked because its text read as private or secret.
  masked: boolean;
};

// An entry's user-given name and the extra words that find it. Mirrors
// `EntryLabelDto`.
export type EntryLabel = {
  name: string;
  aliases: string[];
};

// Width-independent summary of a captured file list. Strings are already
// home-folded (`~`) and trimmed to trailing segments; the row fits them to the
// available width with plain CSS truncation.
export type FileSummary = {
  total: number;
  // Basenames of the first one or two paths, in clipboard order.
  representativeNames: string[];
  // Trailing-trimmed shared directory, present only when every path lives in
  // one folder.
  commonParentDisplay?: string;
  // Distinct parent count, present only when the paths span more than one.
  locationCount?: number;
};

export type RepresentationRole = 'primary' | 'plainFallback' | 'alternative';

export type RepresentationSummary = {
  mimeType: string;
  role: RepresentationRole;
  byteCount: number;
};

// User-facing grouping for a representation the entry can be pasted as,
// surfaced by the "paste as <format>" picker. Mirrors the backend
// `PasteCategoryDto` tokens and keys the localized label.
export type PasteCategory = 'files' | 'image' | 'plainText' | 'html' | 'richText';

// One representation the user can re-paste on its own. `mime` is the canonical
// MIME echoed straight back to the paste command; `category` selects the label.
export type PasteOption = {
  mime: string;
  category: PasteCategory;
};

export type EntryDto = {
  id: string;
  kind: ContentKind;
  text?: string;
  preview: string;
  createdAt: string;
  updatedAt: string;
  lastUsedAt?: string;
  useCount: number;
  pinned: boolean;
  sourceAppName?: string;
  sensitivity: Sensitivity;
  representationSummary: RepresentationSummary[];
};

// File-vs-directory kind for a preview file row. Always `'unknown'` today —
// captured paths carry no reliable kind signal — but the union mirrors the
// backend's forward-compat wire contract so a future platform probe needs no
// renderer change. The colour dot still squares off for a folder by reading the
// trailing separator on `name`.
export type FileEntryKind = 'file' | 'directory' | 'unknown';

// One file in a `fileList` preview body, decomposed basename-first by the
// backend so the renderer never parses a raw path. Strings are already
// home-folded (`~`); the row fits them to the available width with plain CSS.
export type FileEntry = {
  // Final segment, with a trailing separator re-attached for a directory.
  name: string;
  // Home-folded parent directory, trailing separator stripped (a filesystem
  // root stays intact). Empty when the path has no parent segment.
  parentDisplay: string;
  // The un-folded absolute parent, surfaced only as a hover `title`. Absent
  // when there is no parent or it already equals `parentDisplay`.
  parentRaw?: string | null;
  // Lowercased extension, absent for dotfiles / extensionless names.
  extension?: string | null;
  kind: FileEntryKind;
};

export type EntryPreviewBody =
  | { type: 'text'; text: string }
  | { type: 'code'; text: string; language?: string | null }
  | {
      type: 'url';
      url: string;
      domain?: string | null;
      // Three-way decomposition supplied by `UrlParts::from_raw` on the
      // backend. All four extra fields are absent when the URL failed
      // to parse, in which case the renderer falls back to the flat
      // `url` string.
      scheme?: string | null;
      hostDisplay?: string | null;
      // Only present when the IDN punycode form differs from
      // `hostDisplay` — the renderer surfaces a phishing-resistance
      // badge when this is truthy.
      hostPunycode?: string | null;
      pathAndQuery?: string | null;
    }
  | {
      type: 'image';
      mimeType?: string | null;
      byteCount: number;
      width?: number | null;
      height?: number | null;
      // Text recognized in the image, when it has been read.
      recognizedLines?: RecognizedLine[];
    }
  | {
      type: 'fileList';
      entries: FileEntry[];
      total: number;
      // Home-folded directory prefix shared by every path, hoisted into a
      // header. Absent when the paths share only a lone filesystem root.
      commonParentDisplay?: string | null;
    }
  | { type: 'richText'; text: string }
  | { type: 'unknown'; text: string };

// Mirrors `TruncationDto` in `apps/desktop/src-tauri/src/dto.rs`. The
// frontend dispatches on `kind` and falls back to `truncated: boolean`
// only when older builds emit the DTO without this field.
export type PreviewTruncation =
  | { kind: 'none' }
  | { kind: 'headOnly' }
  | { kind: 'headAndTail'; elidedBytes: number };

export type EntryPreviewDto = {
  id: string;
  kind: ContentKind;
  title?: string | null;
  previewText: string;
  body: EntryPreviewBody;
  metadata: {
    byteCount: number;
    charCount: number;
    lineCount: number;
    truncated: boolean;
    truncation?: PreviewTruncation;
    sensitive: boolean;
    fullContentAvailable: boolean;
    domain?: string | null;
    language?: string | null;
    // best-effort signal: when the body was truncated, indicates whether
    // the current search query matches text inside the elided middle.
    // `undefined` when no query was passed or nothing was elided.
    elidedContainsMatch?: boolean;
  };
};

export type SearchFilters = {
  kinds?: ContentKind[];
  pinnedOnly?: boolean;
  sourceApp?: string;
  createdAfter?: string;
  createdBefore?: string;
};

// One entry of a combined copy / paste, with the `contentHash` its row carried:
// the daemon refuses the join once the entry is gone, masked or edited.
export type CombinePart = { id: string; contentHash: string };

// What goes between the bodies of a combined copy / paste.
export type CombineSeparator = 'newline' | 'blank_line' | 'space';

// Selected rows the combined copy / paste leaves out, by why.
export type LeftOutCounts = { images: number; files: number; masked: number; other: number };

// Why the combined copy / paste cannot run for a selection: nothing in it can
// be joined, or the join would exceed the entry limit.
export type CombineBlock = 'nothing' | 'tooLarge';

// What a combined copy / paste would produce (`preview_entries_combined`):
// the start of the joined text as stored, whether it goes on past that, how
// many entries the join takes, and whether it would be refused for size.
export type CombinedPreview = {
  text: string;
  truncated: boolean;
  included: number;
  overLimit: boolean;
};

export type SearchRequest = {
  query: string;
  mode?: SearchMode;
  limit?: number;
  filters?: SearchFilters;
  // Return the recent listing as every pinned entry followed by `limit`
  // unpinned ones, so the palette can show the pins as their own section.
  pinnedSection?: boolean;
  // Tags the search so `cancelSearch` can abort it while it is in flight.
  requestId?: number;
};

export type SearchResponse = {
  results: SearchResultDto[];
  totalCandidates: number;
  // Timing breakdown from `search_clipboard`. `totalElapsedMs` is the
  // end-to-end value the status bar shows; `searchElapsedMs` /
  // `summaryElapsedMs` split it into the search pipeline vs. representation
  // summary hydration for diagnosing which dominates a slow query.
  searchElapsedMs: number;
  summaryElapsedMs: number;
  totalElapsedMs: number;
};

// Where the next page of a search starts. Opaque: handed back as received.
export type SearchCursor = { session: number; offset: number };

export type SearchPage = {
  results: SearchResultDto[];
  next: SearchCursor | null;
  // More entries match than the backend could order, so the last page is not
  // the end of the matches.
  truncated: boolean;
};

// Mirrors `SourceAppIdKind` (snake_case via serde) in `nagori-core`.
// Identifies which platform-specific identifier an `AppDenyRule` carries
// so the daemon can match exact bundle IDs / exe basenames instead of
// substring-matching a free-form display name.
export type SourceAppIdKind =
  | 'macos_bundle_id'
  | 'windows_exe_name'
  | 'windows_executable_path'
  | 'linux_desktop_id'
  | 'linux_flatpak_id'
  | 'x11_wm_class';

// `manual` (default) flags rules typed in by the user; `preset` flags
// rules pulled from a bundled list (e.g. password managers). The
// distinction lets the UI tell preset-managed entries apart from
// custom patterns when re-rendering the form.
export type RuleSource = 'manual' | 'preset';

// Internally-tagged union: `type: 'source_app'` carries a typed identifier
// (bundle ID, exe name) for exact-match blocking, `type: 'pattern'` keeps
// the legacy substring behaviour so old user-typed entries still work.
export type AppDenyRule =
  | {
      type: 'source_app';
      kind: SourceAppIdKind;
      value: string;
      label?: string | null;
      source?: RuleSource;
    }
  | { type: 'pattern'; value: string };

// Concrete UI locales that have a translation dictionary on disk.
export type Locale = 'en' | 'ja' | 'ko' | 'zh-Hans' | 'zh-Hant' | 'de' | 'fr' | 'es';

// What the persisted setting can hold. `'system'` is a sentinel — the
// frontend resolves it to one of the concrete locales above by negotiating
// the OS / WebView language preferences on each load, so toggling the OS
// language follows through without touching settings.
export type LocaleSetting = Locale | 'system';

// Wire format mirrors `SecretHandlingDto` (snake_case via serde) — the
// camelCase rename on the parent struct only affects field names, not enum
// variants. Keep this string-union in lockstep with the Rust enum.
export type SecretHandling = 'block' | 'store_redacted' | 'store_full';
export type PasteFormat = 'preserve' | 'plain_text';

// Classified reason an auto-paste attempt failed, mirroring
// `nagori_core::PasteFailureReason::token()`. Rides on the
// `nagori://paste_failed` event payload so the StatusBar can render a
// per-reason hint. Keep in lockstep with the Rust tokens.
export type PasteFailureReason =
  | 'accessibilityMissing'
  | 'toolMissing'
  | 'timeout'
  | 'synthUnsupported'
  | 'previousAppLost'
  | 'clipboardChanged'
  | 'targetNotAllowed'
  | 'unknown';
export type RecentOrder = 'by_recency' | 'by_use_count';

// Where the palette opens: centred on the monitor under the pointer, or with
// the pointer over its first result row.
export type PalettePosition = 'center' | 'pointer' | 'last';

// An action-menu entry the preview pane can open straight into.
export type DirectAction = 'entry-edit' | 'entry-fill-template';

// `split`: list and preview side by side. `compact`: a narrow list that
// widens to the right while the preview is open or rows are multi-selected.
export type PaletteLayout = 'split' | 'list_only' | 'compact';
export type Appearance = 'light' | 'dark' | 'system';
export type UpdateChannel = 'stable';

export type PaletteHotkeyAction =
  | 'select-next'
  | 'select-previous'
  | 'pin'
  | 'keep-open'
  | 'open-actions'
  | 'multi-select'
  | 'delete'
  | 'paste-as-plain'
  | 'copy-without-paste'
  | 'clear'
  | 'open-preview';

export type SecondaryHotkeyAction = 'repaste-last';

// Mirrors `OnboardingSettings` in `nagori-core`. The three timestamps are
// sticky onboarding markers stamped by the daemon (never by the frontend);
// the desktop must still round-trip them through `updateSettings` so a
// concurrent settings write does not zero them via `#[serde(default)]` on
// the Rust DTO. All RFC3339 strings; `null` means "never observed".
export type OnboardingSettings = {
  accessibilityPromptedAt: string | null;
  accessibilityFirstGrantedAt: string | null;
  completedAt: string | null;
};

export type AppSettings = {
  globalHotkey: string;
  historyRetentionCount: number;
  historyRetentionDays: number | null;
  captureKinds: ContentKind[];
  maxTotalBytes: number | null;
  captureEnabled: boolean;
  autoPasteEnabled: boolean;
  pasteFormatDefault: PasteFormat;
  pasteDelayMs: number;
  appDenylist: AppDenyRule[];
  regexDenylist: string[];
  ai: AiSettings;
  cliIpcEnabled: boolean;
  locale: LocaleSetting;
  recentOrder: RecentOrder;
  appearance: Appearance;
  autoLaunch: boolean;
  secretHandling: SecretHandling;
  paletteHotkeys: Partial<Record<PaletteHotkeyAction, string>>;
  secondaryHotkeys: Partial<Record<SecondaryHotkeyAction, string>>;
  paletteRowCount: number;
  palettePosition: PalettePosition;
  paletteLayout: PaletteLayout;
  showInMenuBar: boolean;
  clearOnQuit: boolean;
  permanentDeleteOnDelete: boolean;
  blockSensitiveCaptures: boolean;
  otpDetection: boolean;
  autoUpdateCheck: boolean;
  updateChannel: UpdateChannel;
  maxThumbnailTotalBytes: number | null;
  onboarding: OnboardingSettings;
  // Optimistic-concurrency token, not a user setting. `getSettings` and the
  // `settings_changed` broadcast carry the current value; `updateSettings`
  // sends it back as the compare-and-swap base so a stale full-blob save is
  // rejected instead of reverting a concurrent change. Optional because it is
  // backend-managed metadata that the form never edits and never sends inside
  // the snapshot body.
  revision?: number;
};

export type UpdateProgress =
  | { phase: 'downloading'; downloaded: number; total: number | null }
  | { phase: 'installing' };

export type UpdateInfo = {
  version: string;
  currentVersion: string;
  releaseNotes?: string | null;
  downloadSupported: boolean;
};

// Mirrors `CliInstallStatusDto` — the read-only state behind the Settings →
// CLI install affordance. `supported` is false on Windows (no one-click
// installer yet); `bundled` is false under `tauri dev`, where the sidecar is
// not staged beside the dev binary.
export type CliInstallStatus = {
  supported: boolean;
  bundled: boolean;
  installed: boolean;
  installedPath: string;
  binDir: string;
  onPath: boolean;
};

// Mirrors `CliInstallResultDto` — returned by a successful `install_cli`.
export type CliInstallResult = {
  installedPath: string;
  binDir: string;
  sourcePath: string;
  onPath: boolean;
};

export type PermissionKind =
  | 'accessibility'
  | 'inputMonitoring'
  | 'clipboard'
  | 'notifications'
  | 'autoLaunch';

export type PermissionState = 'granted' | 'limited' | 'denied' | 'notDetermined' | 'unsupported';

export type PermissionStatus = {
  kind: PermissionKind;
  state: PermissionState;
  message?: string;
  // Machine-readable diagnostic / deep-link hints. `reasonCode`
  // is a stable identifier the UI can branch on (e.g.
  // `"accessibility_not_prompted"`), `setupRoute` is the in-app route
  // that walks the user through the fix, `docsUrl` points to the public
  // docs for the same kind. All optional — older platform adapters
  // continue to omit them.
  reasonCode?: string;
  setupRoute?: string;
  docsUrl?: string;
};

// Mirrors `DataDirSyncWarningDto`: set when the data directory sits inside
// a cloud-sync folder (iCloud Drive, Dropbox, OneDrive, …), which would
// copy the plaintext clipboard history off-device. `provider` is a
// human-readable vendor name, `path` the detected sync root.
export type DataDirSyncWarning = {
  provider: string;
  path: string;
};

// Mirrors the `nagori://hotkey_register_failed` emit envelope and the
// `last_hotkey_failure` query response. `kind` is absent for the primary
// palette shortcut and `"secondary"` for repaste-last
// accelerators — the UI collapses both into a single error surface but
// the tag is preserved for future routing. `action` carries the
// kebab-case wire value of the failing secondary action (absent for
// primaries); the store reads it so a later resolved event scoped to a
// different secondary action doesn't wipe the displayed banner.
export type HotkeyFailure = {
  hotkey: string;
  error: string;
  kind?: string;
  action?: string;
};

export type Platform = 'macos' | 'windows' | 'linuxWayland' | 'unsupported';

export type SupportTier = 'supported' | 'experimental' | 'unsupported';

export type Capability =
  | { status: 'available' }
  | { status: 'unsupported'; reason: string }
  | { status: 'requiresPermission'; permission: PermissionKind; message: string }
  | { status: 'requiresExternalTool'; tool: string; installHint?: string }
  | { status: 'experimental'; message: string };

export type PlatformCapabilities = {
  platform: Platform;
  tier: SupportTier;
  captureText: Capability;
  captureImage: Capability;
  captureFiles: Capability;
  writeText: Capability;
  writeImage: Capability;
  clipboardMultiRepresentationWrite: Capability;
  autoPaste: Capability;
  globalHotkey: Capability;
  frontmostApp: Capability;
  permissionsUi: Capability;
  updateCheck: Capability;
  previewQuickLook: Capability;
  // Whether model-backed AI actions have a wired backend on this host.
  // Reflects the actually-wired engine (today macOS only); the desktop
  // hides every AI surface when this is `unsupported`.
  aiActions: Capability;
  // On-device text recognition in images (Vision on macOS). The desktop hides
  // the extract-text action and the image text search setting when this is
  // `unsupported`.
  imageTextRecognition: Capability;
};

export type CommandError = {
  code: string;
  message: string;
  recoverable: boolean;
};

export type AiActionResult = {
  text: string;
  createdEntryId?: string;
  warnings: string[];
};

// ---- Permissions window ----------------------------------------------------

export type AssistMode = 'welcome' | 'manage';
// What the OS reports, as the permissions window shows it. `unknown` is a
// failed or timed-out check, never "not granted".
export type AssistPermission =
  | 'checking'
  | 'unknown'
  | 'missing'
  | 'granted'
  // Allowed into the apps the user chose only (macOS 27.3).
  | 'limited'
  | 'unavailable';
export type AssistPhase =
  | 'idle'
  | 'openingPane'
  | 'assisting'
  | 'paneFailed'
  | 'paneClosed'
  | 'timedOut';

// `accessibilityList`: before macOS 27.3, the app is dragged into the list
// and switched on, for every app. `protectionOverride`: macOS 27.3 and later,
// the app is added with "+" and allowed into chosen apps or the whole Mac.
export type PasteGrantFlow = 'none' | 'accessibilityList' | 'protectionOverride';

export type PermissionAssistSnapshot = {
  // A new session (each time the window is shown from hidden) bumps
  // `generation`; every change bumps `revision`. Compare the pair.
  generation: number;
  revision: number;
  mode: AssistMode;
  platform: Platform;
  permission: AssistPermission;
  assist: AssistPhase;
  // How this OS grants auto-paste (decided by the backend's platform layer).
  grantFlow: PasteGrantFlow;
  docked: boolean;
  dragAvailable: boolean;
  expandManual: boolean;
  paletteShortcut: string | null;
  locale: LocaleSetting;
  appearance: Appearance;
};

// The app icon's rectangle in CSS pixels from the top-left of the page.
export type IconRect = { x: number; y: number; width: number; height: number };

export type PermissionsCloseReason = 'later' | 'done' | 'close';
