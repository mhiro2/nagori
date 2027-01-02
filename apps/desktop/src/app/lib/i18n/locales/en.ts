// English is the base locale. The `Messages` interface defines the canonical
// translation key set; every other dictionary must satisfy it structurally.

import type {
  CombineBlock,
  CombineSeparator,
  LeftOutCounts,
  PaletteLayout,
  PalettePosition,
} from '../../types';
import { joinCounts } from '../joinCounts';

export type CountFormatter = (count: number) => string;

type SecretExampleMessages = {
  label: string;
  copied: string;
  option: string;
  stored: string;
  nothing: string;
  // Beside a value that is saved whole but never drawn that way.
  maskedOnScreen: string;
  note: string;
};

export type Messages = {
  palette: {
    placeholder: string;
    // Accessible names for the search combobox and the result listbox.
    searchLabel: string;
    resultsLabel: string;
    searching: string;
    resultCount: CountFormatter;
    empty: string;
    emptyStates: {
      start: string;
      noMatches: string;
      // The fast search found nothing; a full-history search is offered.
      noQuickMatches: string;
      searchFullHistory: string;
      // The full-history search found nothing either.
      noFullHistoryMatches: string;
      // Lead-in under a non-empty quick-search result list, beside the
      // full-history search button.
      notInResults: string;
      noFilterMatches: string;
      capturePaused: string;
      retry: string;
      clearSearch: string;
    };
    fallback: string;
    // Compact badge on image result rows whose source app is a screenshot
    // tool, so "the screenshot I just took" is scannable in the list.
    screenshotBadge: string;
    // The recent listing keeps pinned entries in a foldable section above the
    // history: `title` labels its header, `history` the rows below the pins.
    // Status note when a paste / copy / pin / delete was dropped because the
    // highlighted entry left the list while the action waited for a refresh.
    selectionLeftList: string;
    // A bulk action dropped because its rows changed before it ran: a row the
    // right-click menu was opened for left the list, or the selection changed
    // while the action waited for a search.
    selectionChanged: string;
    // A row's checkbox, which adds the row to the multi-selection or takes it
    // out. `start` names it while nothing is selected yet.
    multiSelect: {
      start: string;
      add: string;
      remove: string;
      // Where a selected row goes in the joined text, or that it does not.
      order: CountFormatter;
      notJoined: string;
      // The row a Shift+click extends the selection from.
      rangeStart: string;
    };
    // The pane shown while rows are multi-selected: what the combined paste /
    // copy produces and the controls for its order and separator.
    combine: {
      title: CountFormatter;
      result: string;
      orderList: string;
      orderReversed: string;
      separator: string;
      separators: Record<CombineSeparator, string>;
      // Rows the join leaves out, by why. Never called with nothing left out.
      leftOut: (counts: LeftOutCounts) => string;
      // Why the combined copy / paste is unavailable for the selection.
      blocked: Record<CombineBlock, string>;
      changed: string;
      // The preview shows only the start of a long join.
      truncated: CountFormatter;
      loading: string;
    };
    pinnedSection: {
      title: string;
      history: string;
      // Header tooltip while selected pins keep the section open.
      held: string;
      // Shown under the header once the section reaches the backend cap.
      capped: CountFormatter;
      // Lists the pins past the first few of an open section.
      showAll: CountFormatter;
    };
    // Footer under a result list that filled its page: `showing` labels the
    // page with a "show more" button, `reached` replaces both once the backend
    // cap is hit and suggests narrowing the search instead.
    resultLimit: {
      showing: CountFormatter;
      showMore: string;
      loadFailed: string;
      // Too many entries match to list them all.
      reached: CountFormatter;
      // The last page came back short: every match is on screen.
      allShown: CountFormatter;
    };
    hints: {
      paste: string;
      // Enter on a multi-selection: paste the joined rows, or copy them and
      // return when auto-paste is off.
      pasteCombined: CountFormatter;
      copyCombinedAndReturn: CountFormatter;
      copyCombined: CountFormatter;
      actions: string;
      settings: string;
      // Shown only while the side preview is not on screen (narrow window or
      // turned off), as the mouse path to the full-width preview.
      preview: string;
      // The search row's toggle that keeps the palette up after pastes and
      // while the user works in other apps; `keepOpenOn` is its tooltip
      // while held.
      keepOpen: string;
      keepOpenOn: string;
    };
    filters: {
      // The filter menu at the search field's trailing edge: its name, and
      // the trigger's name while `n` conditions are in force.
      menuLabel: string;
      menuActive: (n: number) => string;
      // Date presets (single-select): clicking the active one clears it.
      today: string;
      yesterday: string;
      last7days: string;
      last30days: string;
      pinned: string;
      // Content-kind chips (multi-select). Each chip maps to exactly one
      // `ContentKind`; `richText` / `unknown` are intentionally not surfaced.
      kindText: string;
      kindUrl: string;
      kindCode: string;
      kindImage: string;
      kindFiles: string;
      // Section headings in the filter menu.
      dateGroup: string;
      typeGroup: string;
      sourceGroup: string;
      // Leading "no app filter" option in the source-app dropdown, so a
      // single-select source app can be cleared without an obscure re-click.
      allApps: string;
      // The source-app list that replaces the filters in the panel: the
      // button back to the filters, its search field, and its empty result.
      backToFilters: string;
      searchApps: string;
      noAppMatches: string;
      // Row of the conditions in force under the search field: its group
      // name, each chip's remove button, and the button removing them all.
      appliedLabel: string;
      remove: (label: string) => string;
      clearAll: string;
      // Shown beside active filters that survived a reopen, until one changes.
      retained: string;
    };
    // Clear-history confirmation dialog. Shown by the palette chord and by the
    // tray item, which defers to this dialog rather than acting on the click.
    clearHistory: {
      title: string;
      description: string;
      pinnedKept: string;
      undoWarning: string;
      cancel: string;
      confirm: string;
      // Fallback when `clear_history` rejects with no describable code.
      failed: string;
    };
    // Basename-first labels for `fileList` result rows.
    fileList: {
      // "+N" overflow appended after the named files when the list holds more.
      more: (overflow: number) => string;
      // Distinct-location count shown when files span more than one folder.
      locations: (count: number) => string;
      // Accessible name for a file row. `names` is the comma-joined
      // representative basenames (with any "+N"); `location` is the shared
      // folder, a location count, or null when neither applies.
      rowAria: (parts: { total: number; names: string; location: string | null }) => string;
    };
  };
  // What a sensitivity classification means for the user (masked preview,
  // hidden content, no paste), shown instead of the raw classifier name.
  privacyOutcome: {
    secret: { label: string; description: string };
    private: { label: string; description: string };
    blocked: { label: string; description: string };
  };
  // Short labels for `RankReason` variants. Shared by the per-row reason chip
  // (ResultItem) and the full labelled list in the preview footer.
  rankReason: {
    // The query matched the entry's user-given name or an alias.
    name: string;
    exact: string;
    prefix: string;
    substring: string;
    fullText: string;
    fuzzy: string;
    semantic: string;
    recent: string;
    frequent: string;
    pinned: string;
  };
  preview: {
    // The preview header's copy button: copies the entry and never pastes it,
    // even with auto-paste on.
    copy: string;
    copied: string;
    empty: string;
    loading: string;
    // Offered after a preview fetch fails.
    retry: string;
    // Stepper over the search matches in a text / code body.
    matches: {
      label: string;
      count: CountFormatter;
      position: (current: number, total: number) => string;
      previous: string;
      next: string;
    };
    selectedCharacters: CountFormatter;
    // Summary label for the collapsible holding the technical fields
    // (id / sensitivity / size / rank).
    details: string;
    truncated: string;
    truncation: {
      // Head-only fallback (legacy / tiny caps): "First 64 KB of 2.3 MB shown."
      headOnly: (parts: { shown: string; total: string }) => string;
      // Head + tail with middle elision: "First and last shown; 1.9 MB elided."
      headAndTail: (parts: { elided: string }) => string;
      // Warning shown when the active query matches text inside the elided
      // middle. Combined with `headAndTail` above it tells the user the hit
      // is real but hidden — expanding will surface it.
      elidedMatch: string;
      expand: string;
      expanding: string;
    };
    fields: {
      id: string;
      sensitivity: string;
      source: string;
      size: string;
      rank: string;
      // Strongest match reason, shown in the resting footer for search hits.
      match: string;
    };
    // Label + coarse value categories for the "extra formats this clip kept
    // beyond its primary kind" row in the resting footer (e.g. "Additional
    // clipboard data: Image, Text"). Categories are user-facing, never raw MIME
    // types.
    additionalData: string;
    clipboardCategory: { image: string; text: string; files: string };
    none: string;
    summary: {
      lines: CountFormatter;
      // Composed image chip. Each part is pre-formatted (e.g. "1920×1080",
      // "PNG", "2.3 MB"); null entries are skipped so the locale controls
      // both the join separator and the ordering.
      image: (parts: { dimensions: string | null; format: string | null; bytes: string }) => string;
    };
    image: {
      loading: string;
      unavailable: string;
      alt: string;
      // Heading of the recognized-text section under an image preview.
      recognizedText: string;
    };
    fileList: {
      summary: (shown: number, total: number) => string;
      moreFiles: CountFormatter;
      // Common-parent header shown above the list when every row shares the
      // same directory prefix. The prefix string already includes the
      // trailing separator.
      inFolder: (prefix: string) => string;
      // Visible label for the single-file "Location" row in the preview pane.
      location: string;
      // Accessible name for a file row, basename-first. `location` is the
      // parent directory (trailing separator already stripped) or null when
      // the path has no parent segment.
      fileRowAria: (parts: { name: string; location: string | null }) => string;
      // Accessible name for the supplementary thumbnail shown when the clip
      // kept an image render alongside the file list.
      thumbnailAlt: string;
    };
    url: {
      // Phishing-resistance badge surfaced when the IDN punycode form
      // differs from the displayed Unicode host. Hover/title reveals the
      // raw `xn--…` ASCII string.
      punycodeBadge: string;
      punycodeBadgeTitle: (parts: { ascii: string }) => string;
      // "Enter" kbd hint shown when external open is allowed (Public
      // entry + allowlisted scheme). Hidden otherwise so the user is
      // never told to press a key that won't work.
      openHint: string;
      // Confirm modal labels. The host is shown on its own line under
      // `confirmHostLabel`.
      confirmTitle: string;
      confirmDescription: string;
      confirmHostLabel: string;
      confirm: string;
      cancel: string;
      // Toast surfaced when `open_url_external` rejects the request
      // (allowlist hit, sensitivity mismatch, OS handler missing).
      openFailed: string;
    };
  };
  status: {
    captureOn: string;
    capturePaused: string;
    // Rows currently listed. Worded as "shown" because the palette only knows
    // the page it fetched, not the size of the whole history.
    entryCount: CountFormatter;
    // The same count in the compact layout's narrow footer.
    entryCountShort: CountFormatter;
    selectedCount: CountFormatter;
    // Marks results that came from the full-history search.
    fullHistorySearch: string;
    // Shown beside the multi-select count: combining the selection writes the
    // joined text to the clipboard *and* keeps it as a new history entry, so
    // the bulk copy doesn't look like a silent extra capture.
    combinedCopyHint: string;
    // Selection-bar button that leaves multi-select mode.
    clearSelection: string;
    // Shown beside the count when growing the selection stopped at the
    // bulk-action limit.
    selectionLimit: CountFormatter;
    // Announced when the multi-selection is emptied.
    selectionCleared: string;
    // Compact accessibility indicator surfaced in the palette StatusBar
    // when the OS permission required to drive auto-paste is missing. The
    // indicator is a single clickable chip that opens the permissions window:
    //   - `autoPasteOffShort` is the visible chip label (kept short so the
    //     status bar never wraps),
    //   - `autoPasteOff` is the full sentence reused as the chip `title`,
    //   - `autoPasteOffAria` is the accessible name (reason + action)
    //     so screen-reader / keyboard users get the detail the short label
    //     omits.
    autoPasteOff: string;
    autoPasteOffShort: string;
    autoPasteOffAria: string;
    // Persistent auto-paste failure diagnostic. The daemon classifies why a
    // synthetic paste failed (`PasteFailureReason`); the palette leaves a chip
    // in the StatusBar so the failure outlives the toast. `label` is the chip
    // text, `hint` (keyed by the camelCase reason token) is the per-reason
    // remediation surfaced in the chip `title`, and `toolFallback` stands in
    // for a missing tool name. `accessibilityMissing` folds into the dedicated
    // accessibility chip, so its hint is only a fallback.
    pasteDiagnostics: {
      label: string;
      toolFallback: string;
      // Titles of the OS notification raised while the palette is hidden:
      // the copy landed but the keystroke did not, or nothing of ours was
      // pasted because the clipboard changed underneath.
      notice: {
        copiedNotPasted: string;
        nothingPasted: string;
      };
      hint: {
        accessibilityMissing: string;
        toolMissing: (params: { tool: string }) => string;
        timeout: string;
        synthUnsupported: string;
        previousAppLost: string;
        clipboardChanged: string;
        targetNotAllowed: string;
        unknown: string;
      };
    };
    // Privacy notice shown when the built-in secret policy dropped the most
    // recent copy so it was never stored (OTP-shaped / fully-redacted body, or
    // `secret_handling = block`). `label` is the chip text; `otp` and `secret`
    // are the explanations surfaced in the chip `title` — `otp` for a
    // one-time-code match, `secret` for every other secret classification.
    captureSkipped: {
      label: string;
      otp: string;
      secret: string;
      passwordManagerExtension: string;
    };
  };
  actionMenu: {
    title: string;
    // Accessible name for the panel's × dismiss control.
    close: string;
    back: string;
    original: string;
    originalPartial: string;
    actions: {
      SummarizeFirstSentence: string;
      FormatJson: string;
      ExtractTasks: string;
      RedactSecrets: string;
    };
    // Labels for the streaming, model-backed AI actions (one button each).
    aiActions: {
      Summarize: string;
      Translate: string;
      Rewrite: string;
      FormatMarkdown: string;
      ExtractTasks: string;
      ExplainCode: string;
    };
    // Pill shown beside AI actions in the single, unified action list.
    // Heads the list of languages shown for the translate action.
    translateTo: string;
    translationLanguageMissing: string;
    aiBadge: string;
    aiCancel: string;
    aiUnavailable: string;
    // Why the AI actions cannot run, when the backend gave no remediation:
    // the availability probe is still running, AI is off in Settings, the
    // model is still getting ready, or the language is unsupported.
    aiChecking: string;
    aiDisabled: string;
    aiPreparing: string;
    aiLanguageUnsupported: string;
    // Hover hint when an action can't run on the focused entry's content kind:
    // an image carries no text, and file lists / bare URLs only carry incidental
    // text (paths, the URL itself) the text actions would mangle. Keyed by the
    // kinds the action picker actually gates.
    notApplicable: {
      image: string;
      fileList: string;
      url: string;
    };
    // Localized remediation hints, keyed by the backend's `Remediation.i18n_key`.
    aiRemediation: Record<string, string>;
    tauriRequired: string;
    // Work-area status labels: a streaming AI run, a slow deterministic run,
    // and the brief completion flash.
    generating: string;
    working: string;
    done: string;
    resultTitle: string;
    copyResult: string;
    copyFailed: string;
    saveFailed: string;
    copied: string;
    saveResult: string;
    saved: string;
    // Heading for a result kept from earlier in the palette session.
    previousResult: string;
    // Pastes the result into the source app without storing it.
    pasteResult: string;
    pasteFailed: string;
    // Picker items: name the entry (pins it), and load its own body into the
    // editor; `notEditable` explains why a masked entry cannot be edited.
    nameEntry: string;
    editText: string;
    // Reads the text in an image entry on device; `notReadable` explains why a
    // masked image is not read.
    extractText: string;
    notReadable: string;
    // The extract action read the image but found no text.
    noTextFound: string;
    // Why extract-text is disabled on a non-image entry.
    imageOnly: string;
    notEditable: string;
    // Result header: switch the result to the editor, the editor's accessible
    // name, and replacing the stored body with the edit.
    editResult: string;
    editorLabel: string;
    updateEntry: string;
    updated: string;
    updateFailed: string;
    // Follows `updateFailed`: the stored body is no longer the one that was
    // opened for editing.
    updateChanged: string;
    // Picker item on a named text pin: fill its `{{field}}` placeholders.
    fillTemplate: string;
    fillForm: {
      title: string;
      // Under the inputs: how fields work and that the result is not kept.
      hint: string;
      fill: string;
      cancel: string;
      // The pin has no `{{field}}` placeholders.
      noFields: string;
      // The filled text exceeds the entry size limit.
      tooLarge: string;
      // The pin asks for more distinct fields than the form offers.
      tooManyFields: CountFormatter;
    };
    nameForm: {
      title: string;
      name: string;
      aliases: string;
      aliasesHint: string;
      save: string;
      remove: string;
      cancel: string;
      // Shown when naming an unnamed entry: naming also pins it.
      pinNote: string;
    };
  };
  // The "paste as <format>" picker, surfaced from the alternate-format chord
  // when the selected entry offers more than one pasteable representation.
  pastePicker: {
    // Title while auto-paste is on / off (the choice is then only copied).
    pasteTitle: string;
    copyTitle: string;
    // Status notes from the alternate-format chord: the entry offers a single
    // format, or listing its formats failed. Neither pastes anything.
    noAlternative: string;
    optionsFailed: string;
    // The leading row: re-paste the entry as captured (every publishable
    // format at once), identical to a plain Enter.
    keepOriginal: string;
    // Row labels keyed by the representation's category token. HTML / RTF
    // and image subtypes are told apart by a format badge beside the label.
    categories: {
      files: string;
      image: string;
      plainText: string;
      html: string;
      richText: string;
    };
    // One short line per row on what lands in the target app, keyed like
    // `categories` plus `original` for the keep-original row.
    descriptions: {
      original: string;
      files: string;
      image: string;
      plainText: string;
      html: string;
      richText: string;
    };
    // The key guide along the picker's foot: ↑↓ / Enter / Esc. Enter reads
    // `copy` while auto-paste is off.
    keys: {
      select: string;
      paste: string;
      copy: string;
      cancel: string;
    };
  };
  // Per-row right-click context menu.
  contextMenu: {
    // Accessible name for the menu itself.
    label: string;
    paste: string;
    copy: string;
    // "Paste as" — opens the representation picker (≥2 formats) or pastes in
    // the alternate format; same flow as the alternate-format chord.
    pasteAs: string;
    copyAndReturn: string;
    copyAs: string;
    pin: string;
    unpin: string;
    // Adds the right-clicked row to the multi-selection (starting one).
    addToSelection: string;
    // Offered instead when the right-clicked row is the whole selection.
    removeFromSelection: string;
    // Shown for a right-click on the multi-selection: leaves multi-select.
    clearSelection: string;
    // Bulk delete of the selection, with how many entries it removes.
    deleteCount: CountFormatter;
    // Opens the action inspector (quick / AI transforms) for the entry.
    actions: string;
    delete: string;
  };
  settings: {
    title: string;
    backToPalette: string;
    loading: string;
    statusSaving: string;
    statusError: string;
    tauriRequired: string;
    // Opens the longer explanation folded under a settings row.
    moreInfo: string;
    // Unit shown after size fields.
    unitMib: string;
    tabs: {
      general: string;
      appearance: string;
      shortcuts: string;
      privacy: string;
      ai: string;
      cli: string;
      advanced: string;
    };
    // Page list: its accessible name, and the label of the page menu that
    // replaces it when the window is too narrow for the sidebar.
    nav: {
      label: string;
      pageSelect: string;
    };
    general: {
      recordingSection: string;
      startupSection: string;
      // Shown under the auto-paste row while it is on but the OS has not
      // granted what it needs.
      autoPastePermissionNeeded: string;
      autoPastePermissionGrant: string;
      autoPastePermissionUnknown: string;
      autoPasteLimited: string;
      autoPasteChangeApps: string;
      autoPastePermissionRecheck: string;
      // Linux: auto-paste waits on the `wtype` helper, not a permission.
      autoPasteToolNeeded: string;
    };
    shortcuts: {
      openPaletteSection: string;
    };
    advanced: {
      pasteSection: string;
    };
    ai: {
      enabled: string;
      enabledHelp: string;
      usage: {
        label: string;
        // `keys`: the shortcut that opens the actions, as it is bound now.
        open: (keys: string) => string;
        // With no shortcut bound: through the context menu's `menu` entry.
        openByMenu: (menu: string) => string;
        actions: Record<'Summarize' | 'Translate' | 'Rewrite', string>;
      };
      otherSection: string;
      dataHandling: { label: string; items: readonly string[] };
      advanced: string;
      allowStreaming: string;
      allowStreamingHelp: string;
      semanticIndex: string;
      semanticIndexHelp: string;
      semanticIndexStorage: string;
      semanticIndexAcPowerOnly: string;
      semanticIndexAcPowerOnlyHelp: string;
      imageTextIndex: string;
      imageTextIndexHelp: string;
      imageTextIndexDetails: (extract: string) => readonly string[];
      semanticIndexRebuild: string;
      semanticIndexStatus: string;
      // Progress detail shown while the index is still building, so "Indexing…"
      // carries a percentage and the remaining backlog rather than only a
      // running count.
      semanticIndexProgress: (info: {
        percent: number;
        indexed: number;
        total: number;
        pending: number;
      }) => string;
      semanticIndexStateReady: string;
      semanticIndexStateIndexing: string;
      semanticIndexStatePaused: string;
      semanticIndexStateUnavailable: string;
      semanticIndexStateUnsupported: string;
      textActions: string;
      textActionsHelp: string;
      statusAvailable: string;
      statusSupported: string;
      statusUnavailable: string;
      statusUnsupported: string;
      statusNeedsSetup: string;
      // Shown while AI is on but the availability probe has not answered
      // for the current settings yet.
      statusDisabled: string;
      statusChecking: string;
      // The availability probe failed, so the state is not known.
      statusUnknown: string;
    };
    capture: {
      captureKinds: string;
      captureKindsHelp: string;
      captureKindOptions: {
        text: string;
        url: string;
        code: string;
        image: string;
        fileList: string;
        richText: string;
        unknown: string;
      };
      enabled: string;
      autoPaste: string;
      autoPasteHelp: string;
      pasteFormatDefault: string;
      pasteFormatOptions: { preserve: string; plain_text: string };
      hotkey: string;
    };
    retention: {
      maxCount: string;
      section: string;
      sectionHelp: string;
      maxDays: string;
      maxDaysPlaceholder: string;
      maxDaysHelp: string;
      maxTotalBytes: string;
      maxTotalBytesPlaceholder: string;
      maxTotalBytesHelp: string;
      pasteDelayMs: string;
    };
    privacy: {
      appDenylistPasswordManagers: string;
      appDenylistPasswordManagersHelp: string;
      appDenylistPresetLoading: string;
      appDenylistPresetFailed: string;
      appDenylistPresetRetry: string;
      appDenylistPatterns: string;
      appDenylistPatternsHelp: string;
      appDenylistPatternsExample: string;
      appDenylistUnsupported: string;
      regexDenylist: string;
      regexDenylistHelp: string;
      regexDenylistExample: string;
      // The folded exclusion lists: their summary (count, nothing set, or
      // the number of invalid lines) and the button that opens the editor.
      exclusionNone: string;
      exclusionCount: CountFormatter;
      exclusionErrors: CountFormatter;
      exclusionEdit: string;
      exclusionDone: string;
      secretHandling: string;
      secretHandlingOptions: {
        block: string;
        store_redacted: string;
        store_full: string;
      };
      // What each option leaves in the history; the picked one shows under the choice.
      secretHandlingDescriptions: {
        block: string;
        store_redacted: string;
        store_full: string;
      };
      // The formats `nagori-core`'s classifier knows, in the user's words.
      secretDetection: { label: string; items: string[]; note: string; images: string };
      secretExamples: SecretExampleMessages;
      otpDetection: string;
      otpDetectionHelp: string;
      storeFullWarning: string;
      storeFullConfirm: {
        title: string;
        body: string;
        // The consequence, set apart from the body in the dialog.
        risk: string;
        cancel: string;
        confirm: string;
      };
      permanentDeleteOnDelete: string;
      permanentDeleteOnDeleteHelp: string;
      purgeDeletedRunning: string;
      purgeDeletedDone: string;
      cloudSyncTitle: string;
      cloudSyncBody: (provider: string) => string;
      cloudSyncPath: string;
      regexDenylistAutosaveHint: string;
      regexErrors: {
        lineLabel: string;
        tooLong: string;
        tooNested: string;
        invalidSyntax: string;
        empty: string;
      };
      exclusionSection: string;
      sensitiveSection: string;
      sensitiveSectionHelp: string;
      exclusionSectionHelp: string;
      deletionSection: string;
      deletionSectionHelp: string;
      purgeDeletedLabel: string;
      purgeDeletedButton: string;
      // One-line summaries shown above the pattern lists; the full rules
      // fold behind "More info".
      appDenylistPatternsShort: string;
      regexDenylistShort: string;
    };
    cli: {
      ipcEnabled: string;
      install: {
        legend: string;
        help: string;
        button: string;
        reinstall: string;
        installing: string;
        statusInstalled: string;
        statusNotInstalled: string;
        installed: string;
        installedNeedsPath: string;
        notOnPath: string;
        pathExport: string;
        unavailable: string;
        unsupported: string;
      };
    };
    appearance: {
      paletteSection: string;
      locale: string;
      theme: string;
      themeOptions: { system: string; light: string; dark: string };
      recentOrder: string;
      recentOrderOptions: {
        by_recency: string;
        by_use_count: string;
      };
    };
    integration: {
      autoLaunch: string;
      menuBar: string;
      // macOS calls the tray the menu bar.
      menuBarMacos: string;
      menuBarRequired: string;
      clearOnQuit: string;
      clearOnQuitHelp: string;
    };
    display: {
      rowCount: string;
      rowCountHelp: string;
      paletteLayout: string;
      // Under the compact layout's picture.
      paletteLayoutCompactNote: string;
      paletteLayoutOptions: Record<PaletteLayout, string>;
      palettePosition: string;
      palettePositionHelp: string;
      palettePositionOptions: Record<PalettePosition, string>;
    };
    hotkeys: {
      paletteHeading: string;
      secondaryHeading: string;
      secondaryHelp: string;
      placeholder: string;
      recordingHint: string;
      recordingCancelHint: string;
      clearAriaLabel: string;
      defaultMarker: string;
      notSet: string;
      off: string;
      reset: string;
      fieldAriaLabel: string;
      restoreDefault: string;
      removeShortcut: string;
      disableShortcut: string;
      // A refused or colliding palette binding: the key, and the action that
      // already uses it.
      conflict: string;
      typingKey: string;
      paletteActions: {
        'select-next': string;
        'select-previous': string;
        pin: string;
        'keep-open': string;
        'open-actions': string;
        'multi-select': string;
        delete: string;
        'paste-as-plain': string;
        'copy-without-paste': string;
        clear: string;
        'open-preview': string;
      };
      // The 'paste-as-plain' chord's label while auto-paste is off: the
      // chosen format is then only copied.
      copyAsAction: string;
      secondaryActions: {
        'repaste-last': string;
      };
    };
    updates: {
      legend: string;
      currentVersion: string;
      currentVersionUnavailable: string;
      autoCheck: string;
      channel: string;
      checkNow: string;
      checking: string;
      upToDate: string;
      available: string;
      availableManual: string;
      viewRelease: string;
      downloadManual: string;
      installAndRestart: string;
      installHelp: string;
      installHelpMacos: string;
      downloading: string;
      downloadingProgress: string;
      installingUpdate: string;
      installChanged: string;
      installInProgress: string;
    };
    capabilities: {
      legend: string;
      help: string;
      platform: string;
      tier: string;
      statuses: {
        available: string;
        unsupported: string;
        requiresPermission: string;
        requiresExternalTool: string;
        experimental: string;
      };
      rows: {
        captureText: string;
        captureImage: string;
        captureFiles: string;
        writeText: string;
        writeImage: string;
        clipboardMultiRepresentationWrite: string;
        autoPaste: string;
        globalHotkey: string;
        frontmostApp: string;
        permissionsUi: string;
        updateCheck: string;
        previewQuickLook: string;
      };
    };
  };
  keybindings: {
    selectNext: string;
    selectPrev: string;
    selectFirst: string;
    selectLast: string;
    confirm: string;
    openActions: string;
    togglePin: string;
    delete: string;
    openSettings: string;
    close: string;
    clearHistory: string;
    selectAll: string;
    extendNext: string;
    extendPrev: string;
    quickLook: string;
  };
  time: {
    justNow: string;
    minutesAgo: CountFormatter;
    hoursAgo: CountFormatter;
    daysAgo: CountFormatter;
  };
  errors: {
    unknown: string;
    storage: string;
    search: string;
    platform: string;
    permission: string;
    ai: string;
    policy: string;
    notFound: string;
    invalidInput: string;
    unsupported: string;
    configuration: string;
    internal: string;
    forbidden: string;
    paste: string;
  };
  locales: {
    system: string;
    en: string;
    ja: string;
    ko: string;
    'zh-Hans': string;
    'zh-Hant': string;
    de: string;
    fr: string;
    es: string;
  };
  // The permissions window (assisted Accessibility grant).
  permissionsWindow: {
    titleWelcome: string;
    titleManage: string;
    later: string;
    done: string;
    copyOnlyNote: string;
    bannerTitle: string;
    bannerNote: string;
    manualToggle: string;
    manualSteps: string;
    manualPath: (pane: string) => string;
    // System Settings' own names for the list, as the OS shows them in this
    // language: before macOS 27.3, and from 27.3 on.
    panes: { accessibilityList: string; protectionOverride: string };
    autoPasteTitle: string;
    autoPasteDescription: string;
    checklistLabel: string;
    stepDone: string;
    steps: {
      open: (pane: string) => string;
      addApp: string;
      addAppDetail: string;
      chooseApps: string;
      chooseAppsDetail: string;
      checkPerApp: string;
      checkPerAppDetail: string;
      dragIntoList: string;
      dragIntoListDetail: string;
      switchOn: string;
    };
    allow: string;
    checking: string;
    granted: string;
    limited: string;
    limitedNote: string;
    changeApps: string;
    unknown: string;
    recheck: string;
    retry: string;
    paneFailed: string;
    paneClosed: string;
    reopen: string;
    timedOut: string;
    shortcutTitle: string;
    shortcutSet: string;
    shortcutChange: string;
    windowLabel: string;
  };
  toasts: {
    autoPasteFailedTitle: string;
    autoPasteFailedFallback: string;
    hotkeyRegisterFailedTitle: string;
    hotkeyRegisterFailedFallback: string;
    openSettings: string;
    dismiss: string;
    // Brief confirmation surfaced on the palette when the Accessibility
    // grant flips from not-granted to granted, so the user gets immediate
    // feedback that the grant worked.
    accessibilityGrantedTitle: string;
  };
};

export const en: Messages = {
  palette: {
    placeholder: 'Search history…',
    searchLabel: 'Search clipboard history',
    resultsLabel: 'Clipboard history',
    searching: 'Searching…',
    resultCount: (count) => (count === 1 ? '1 result' : `${count.toLocaleString('en')} results`),
    empty: 'No history yet.',
    emptyStates: {
      start: 'Copy some text to start your history.',
      noMatches: 'No entries match this search.',
      noQuickMatches:
        'The quick search found nothing. Search all history to also look inside older entries.',
      searchFullHistory: 'Search all history',
      noFullHistoryMatches: 'No entries contain this text.',
      notInResults: 'Not in this list?',
      noFilterMatches: 'No entries match these filters.',
      capturePaused: 'Capture is paused. Resume capture below to save new entries.',
      retry: 'Try again',
      clearSearch: 'Clear search and filters',
    },
    fallback: '(Tauri runtime not started) Recently copied items will appear here.',
    screenshotBadge: 'Screenshot',
    selectionLeftList:
      'The selected entry left the list, so nothing was done. Choose an entry again.',
    selectionChanged:
      'The selection changed before this could run, so nothing was done. Select again.',
    multiSelect: {
      start: 'Select multiple',
      add: 'Select',
      remove: 'Deselect',
      order: (n) => `Number ${n.toLocaleString('en')} in the joined text`,
      notJoined: 'Not in the joined text',
      rangeStart: 'Range starts here',
    },
    combine: {
      title: (n) => `Joining ${n.toLocaleString('en')}`,
      result: 'Joined text',
      orderList: 'List order',
      orderReversed: 'Reversed',
      separator: 'Separator',
      separators: {
        newline: 'New line',
        blank_line: 'Blank line',
        space: 'Space',
      },
      leftOut: ({ images, files, masked, other }) =>
        `${joinCounts('en', ', ', [
          [images, '{n} image', '{n} images'],
          [files, '{n} file item', '{n} file items'],
          [masked, '{n} masked item', '{n} masked items'],
          [other, '{n} other item', '{n} other items'],
        ])} left out`,
      blocked: {
        nothing: 'Nothing selected can be joined: images, files and masked entries are left out.',
        tooLarge: 'Joined, these entries exceed the size limit for one item. Select fewer.',
      },
      changed:
        'A selected item was edited, masked or deleted, so nothing was copied or pasted. Check the selection and try again.',
      truncated: (n) =>
        `Showing the first ${n.toLocaleString('en')} characters; copy and paste join the full text.`,
      loading: 'Loading the joined text…',
    },
    pinnedSection: {
      title: 'Pinned',
      history: 'History',
      held: 'Selected pins keep this section open. Clear the selection to fold it.',
      capped: (count) =>
        `Showing the first ${count.toLocaleString('en')} pins. Search to find the others.`,
      showAll: (count) => `Show all (${count.toLocaleString('en')} more)`,
    },
    resultLimit: {
      showing: (count) => `Showing the top ${count.toLocaleString('en')} entries.`,
      showMore: 'Show more',
      loadFailed: "More entries couldn't be loaded.",
      reached: (count) =>
        `Showing the top ${count.toLocaleString('en')} entries. Refine the search or use filters to reach older entries.`,
      allShown: (count) => `Showing all ${count.toLocaleString('en')} entries.`,
    },
    hints: {
      paste: 'Paste',
      pasteCombined: (n) => (n === 1 ? 'Paste 1 item' : `Paste ${n.toLocaleString('en')} items`),
      copyCombinedAndReturn: (n) =>
        n === 1 ? 'Copy 1 item and return' : `Copy ${n.toLocaleString('en')} items and return`,
      copyCombined: (n) => (n === 1 ? 'Copy 1 item' : `Copy ${n.toLocaleString('en')} items`),
      actions: 'Actions',
      settings: 'Settings',
      preview: 'Preview',
      keepOpen: 'Keep palette open',
      keepOpenOn: 'Kept open — Esc closes it',
    },
    filters: {
      menuLabel: 'Filters',
      menuActive: (n) => `Filters (${n} applied)`,
      today: 'Today',
      yesterday: 'Yesterday',
      last7days: 'Last 7 days',
      last30days: 'Last 30 days',
      pinned: 'Pinned',
      kindText: 'Text',
      kindUrl: 'URL',
      kindCode: 'Code',
      kindImage: 'Image',
      kindFiles: 'Files',
      dateGroup: 'Date',
      typeGroup: 'Type',
      sourceGroup: 'Source app',
      allApps: 'All apps',
      backToFilters: 'Back to filters',
      searchApps: 'Search apps',
      noAppMatches: 'No matching apps',
      appliedLabel: 'Applied filters',
      remove: (label) => `Remove filter: ${label}`,
      clearAll: 'Clear all',
      retained: 'Kept from last time',
    },
    clearHistory: {
      title: 'Clear history?',
      description: 'All unpinned items will be deleted.',
      pinnedKept: 'Pinned items are kept.',
      undoWarning: "You can't undo this.",
      cancel: 'Cancel',
      confirm: 'Clear history',
      failed: 'Could not clear the history.',
    },
    fileList: {
      more: (overflow) => `+${overflow.toLocaleString('en')}`,
      locations: (count) =>
        count === 1 ? '1 location' : `${count.toLocaleString('en')} locations`,
      rowAria: ({ total, names, location }) => {
        const head = total === 1 ? names : `${total.toLocaleString('en')} files: ${names}`;
        return location ? `${head}, in ${location}` : head;
      },
    },
  },
  privacyOutcome: {
    secret: {
      label: 'Masked',
      description:
        'Contains a secret: the preview masks it, and deleting the item erases it right away.',
    },
    private: {
      label: 'Private',
      description: 'Treated as private: the preview is masked and images get no thumbnail.',
    },
    blocked: {
      label: 'Hidden',
      description: "Blocked by a privacy rule: the content is hidden and can't be pasted.",
    },
  },
  rankReason: {
    name: 'Name',
    exact: 'Exact',
    prefix: 'Prefix',
    substring: 'Match',
    fullText: 'Text',
    fuzzy: 'Fuzzy',
    semantic: 'Semantic',
    recent: 'Recent',
    frequent: 'Frequent',
    pinned: 'Pinned',
  },
  preview: {
    copy: 'Copy',
    copied: 'Copied',
    empty: 'Select an item to preview.',
    loading: 'Loading preview…',
    retry: 'Try again',
    matches: {
      label: 'Search matches',
      count: (count) => (count === 1 ? '1 match' : `${count.toLocaleString('en')} matches`),
      position: (current, total) =>
        `${current.toLocaleString('en')} / ${total.toLocaleString('en')}`,
      previous: 'Previous match',
      next: 'Next match',
    },
    selectedCharacters: (n) =>
      n === 1 ? '1 character selected' : `${n.toLocaleString('en')} characters selected`,
    details: 'Details',
    truncated: 'Preview truncated.',
    truncation: {
      headOnly: ({ shown, total }) => `First ${shown} of ${total} shown.`,
      headAndTail: ({ elided }) => `First and last shown; middle ${elided} elided.`,
      elidedMatch: 'A search match lies inside the elided middle.',
      expand: 'Show full body',
      expanding: 'Loading full body…',
    },
    fields: {
      id: 'id',
      sensitivity: 'sensitivity',
      source: 'source',
      size: 'size',
      rank: 'rank',
      match: 'match',
    },
    additionalData: 'Additional clipboard data',
    clipboardCategory: { image: 'Image', text: 'Text', files: 'Files' },
    none: '—',
    summary: {
      lines: (count) => (count === 1 ? '1 line' : `${count.toLocaleString('en')} lines`),
      image: ({ dimensions, format, bytes }) =>
        [dimensions, format, bytes].filter((p): p is string => !!p).join(' · '),
    },
    image: {
      loading: 'Loading image…',
      unavailable: 'Image unavailable.',
      alt: 'Clipboard image preview',
      recognizedText: 'Text in image',
    },
    fileList: {
      summary: (shown, total) =>
        total === shown
          ? `${total.toLocaleString('en')} ${total === 1 ? 'file' : 'files'}`
          : `${shown.toLocaleString('en')} / ${total.toLocaleString('en')} files`,
      moreFiles: (count) =>
        count === 1 ? '+1 more file' : `+${count.toLocaleString('en')} more files`,
      inFolder: (prefix) => `in ${prefix}`,
      location: 'Location',
      fileRowAria: ({ name, location }) => (location ? `${name}, in ${location}` : name),
      thumbnailAlt: 'Accompanying image',
    },
    url: {
      punycodeBadge: 'punycode',
      punycodeBadgeTitle: ({ ascii }) => `IDN host. Raw ASCII form: ${ascii}`,
      openHint: 'Enter to open',
      confirmTitle: 'Open this link?',
      confirmDescription: 'The link opens in your default browser.',
      confirmHostLabel: 'Site',
      confirm: 'Open',
      cancel: 'Cancel',
      openFailed: 'Could not open the URL.',
    },
  },
  status: {
    captureOn: 'Capture on',
    capturePaused: 'Capture paused',
    entryCount: (n) => (n === 1 ? '1 item shown' : `${n.toLocaleString('en')} items shown`),
    entryCountShort: (n) => n.toLocaleString('en'),
    selectedCount: (n) => (n === 1 ? '1 selected' : `${n.toLocaleString('en')} selected`),
    fullHistorySearch: 'Full-history search',
    combinedCopyHint: 'The copied rows are joined and saved as a new item',
    clearSelection: 'Clear selection',
    selectionLimit: (n) => `Up to ${n.toLocaleString('en')} entries can be selected at once`,
    selectionCleared: 'Selection cleared',
    autoPasteOff: 'Auto-paste off — not allowed yet',
    autoPasteOffShort: '⚠ Auto-paste off',
    autoPasteOffAria: 'Auto-paste off: allow it in System Settings. Set up auto-paste.',
    pasteDiagnostics: {
      label: '⚠ Auto-paste failed',
      toolFallback: 'the paste tool',
      notice: {
        copiedNotPasted: 'Copied, but not pasted',
        nothingPasted: 'Nothing was pasted',
      },
      hint: {
        accessibilityMissing:
          'Auto-paste needs permission in System Settings. Copied — paste manually.',
        toolMissing: ({ tool }) =>
          `Auto-paste failed: ${tool} is not installed. Copied — install ${tool} or paste manually.`,
        timeout:
          'Auto-paste timed out — the compositor may be busy. Copied — paste manually or retry.',
        synthUnsupported: 'Auto-paste is not available on this platform. Copied — paste manually.',
        previousAppLost:
          'Auto-paste skipped: could not refocus the source app. Copied — paste manually.',
        clipboardChanged:
          'Auto-paste cancelled: the clipboard changed after the copy, so nothing was pasted. Copy again to retry.',
        targetNotAllowed:
          "Not pasted: auto-paste isn't allowed in this app. Copied — press ⌘V, or add the app in System Settings.",
        unknown: 'Auto-paste failed. Copied — paste manually.',
      },
    },
    captureSkipped: {
      label: '⚠ Copy not saved',
      otp: 'The last copy looked like a one-time code and was not saved.',
      secret: 'The last copy was classified as a secret and was not saved.',
      passwordManagerExtension:
        'The last copy came from a password manager browser extension and was not saved.',
    },
  },
  actionMenu: {
    title: 'Quick actions',
    close: 'Close',
    back: 'Back to actions',
    original: 'Original',
    originalPartial: 'Partly shown',
    actions: {
      SummarizeFirstSentence: 'Summarize (first sentence)',
      FormatJson: 'Format JSON',
      ExtractTasks: 'Extract tasks',
      RedactSecrets: 'Redact secrets',
    },
    aiActions: {
      Summarize: 'Summarize',
      Translate: 'Translate',
      Rewrite: 'Rewrite',
      FormatMarkdown: 'Format as Markdown',
      ExtractTasks: 'Organize tasks',
      ExplainCode: 'Explain code',
    },
    translateTo: 'Translate to',
    translationLanguageMissing:
      'macOS does not have a language needed for this translation. Download it under System Settings → General → Language & Region → Translation Languages.',
    aiBadge: 'AI',
    aiCancel: 'Cancel',
    aiUnavailable: 'AI actions are unavailable right now.',
    aiChecking: 'Checking whether AI actions are available…',
    aiDisabled: 'AI actions are turned off in Settings.',
    aiPreparing: 'The on-device model is still getting ready. Try again shortly.',
    aiLanguageUnsupported: "AI actions don't support this language yet.",
    notApplicable: {
      image: "Actions don't apply to images.",
      fileList: "Actions don't apply to files.",
      url: "This action doesn't apply to URLs.",
    },
    aiRemediation: {
      'ai.unavailable.apple_intelligence_not_enabled':
        'Enable Apple Intelligence in System Settings to use AI actions.',
      'ai.unavailable.device_not_eligible':
        'This Mac is not eligible for Apple Intelligence (Apple silicon required).',
      'ai.unavailable.model_not_ready':
        'The on-device model is still downloading. Try again shortly.',
      'ai.unavailable.asset_missing': 'A required on-device asset is unavailable.',
      'ai.unavailable.rate_limited': 'The on-device model is busy. Try again shortly.',
    },
    tauriRequired: 'Quick actions require the Tauri runtime.',
    generating: 'Generating…',
    working: 'Working…',
    done: 'Done',
    resultTitle: 'Result',
    copyResult: 'Copy',
    copyFailed: 'Could not copy the result.',
    saveFailed: 'Could not save the result.',
    copied: 'Copied',
    saveResult: 'Save as new entry',
    saved: 'Saved',
    previousResult: 'Previous result',
    pasteResult: 'Paste',
    pasteFailed: 'Could not paste the result.',
    nameEntry: 'Name…',
    editText: 'Edit text',
    extractText: 'Extract text',
    notReadable: "Masked images aren't read.",
    noTextFound: 'No text was found in this image.',
    imageOnly: 'Only images carry text to extract.',
    notEditable: "Masked items can't be edited.",
    editResult: 'Edit',
    editorLabel: 'Editable result text',
    updateEntry: 'Update item',
    updated: 'Updated',
    updateFailed: "Couldn't update the item:",
    updateChanged:
      'It changed since you opened it. Save your text as a new entry, or reopen the editor to start from the current text.',
    fillTemplate: 'Fill in fields…',
    fillForm: {
      title: 'Fill in fields',
      hint: 'Each {{field}} is asked once and filled everywhere it appears. The pin stays unchanged and the filled text is not saved.',
      fill: 'Fill in',
      cancel: 'Cancel',
      noFields: 'This pin has no {{field}} placeholders to fill.',
      tooLarge: 'The filled text is larger than the item size limit.',
      tooManyFields: (n) => `This pin has more than ${n} different fields to fill.`,
    },
    nameForm: {
      title: 'Name this item',
      name: 'Name',
      aliases: 'Also found by',
      aliasesHint: 'Separate words with commas.',
      save: 'Save name',
      remove: 'Remove name',
      cancel: 'Cancel',
      pinNote: 'Naming an item also pins it.',
    },
  },
  pastePicker: {
    pasteTitle: 'Paste as',
    copyTitle: 'Copy as',
    noAlternative: 'No other format',
    optionsFailed: "Couldn't load formats",
    keepOriginal: 'Keep original format',
    categories: {
      files: 'Files',
      image: 'Image',
      plainText: 'Plain text',
      html: 'Formatted text',
      richText: 'Formatted text',
    },
    descriptions: {
      original: 'Keeps every format it was copied with',
      files: 'The files themselves, as from a file manager',
      image: 'The picture, for image editors and chats',
      plainText: 'Text only, without fonts, links or layout',
      html: 'Keeps links, bold and lists',
      richText: 'Keeps fonts and styles, for word processors',
    },
    keys: {
      select: 'Select',
      paste: 'Paste',
      copy: 'Copy',
      cancel: 'Cancel',
    },
  },
  contextMenu: {
    label: 'Entry actions',
    paste: 'Paste',
    copy: 'Copy',
    pasteAs: 'Paste as…',
    copyAndReturn: 'Copy and return',
    copyAs: 'Copy as…',
    pin: 'Pin',
    unpin: 'Unpin',
    addToSelection: 'Select',
    removeFromSelection: 'Deselect',
    clearSelection: 'Clear selection',
    deleteCount: (n) => `Delete (${n.toLocaleString('en')})`,
    actions: 'Actions…',
    delete: 'Delete',
  },
  settings: {
    title: 'Settings',
    backToPalette: 'Back to palette',
    loading: 'Loading…',
    statusSaving: 'Saving…',
    statusError: 'Changes not saved ({error})',
    tauriRequired: 'Saving settings requires the Tauri runtime.',
    moreInfo: 'More info',
    unitMib: 'MiB',
    tabs: {
      general: 'General',
      appearance: 'Appearance',
      shortcuts: 'Shortcuts',
      privacy: 'Privacy',
      ai: 'AI',
      cli: 'CLI',
      advanced: 'Advanced',
    },
    nav: {
      label: 'Settings pages',
      pageSelect: 'Page',
    },
    general: {
      recordingSection: 'History and pasting',
      startupSection: 'Startup and visibility',
      autoPastePermissionNeeded: 'Allow it in System Settings to use it. Copying works without it.',
      autoPastePermissionGrant: 'Allow…',
      autoPastePermissionUnknown: 'Couldn’t check the permission.',
      autoPasteLimited:
        'Auto-paste works in the apps set to “Always”. Apps set to “Ask First” get a copy only.',
      autoPasteChangeApps: 'Change apps…',
      autoPastePermissionRecheck: 'Check again',
      autoPasteToolNeeded:
        'Auto-paste on Wayland uses the wtype helper. Install it with your package manager.',
    },
    shortcuts: {
      openPaletteSection: 'Open the palette',
    },
    advanced: {
      pasteSection: 'Pasting',
    },
    ai: {
      enabled: 'AI actions',
      enabledHelp: 'Summarize, translate and rewrite text you copied.',
      usage: {
        label: 'How to use',
        open: (keys) =>
          `Choose text in the history, then open the actions with ${keys} or a right-click.`,
        openByMenu: (menu) => `Right-click text in the history, then choose “${menu}”.`,
        actions: {
          Summarize: 'shorten a long text',
          Translate: 'turn it into another language',
          Rewrite: 'polish the wording',
        },
      },
      dataHandling: {
        label: 'How your data is handled',
        items: [
          'AI runs on this Mac.',
          'The text you copied is not sent anywhere.',
          'Models and language data it needs are downloaded from Apple.',
          'Translation may send Apple usage figures, without the text.',
        ],
      },
      otherSection: 'Other',
      advanced: 'Advanced settings',
      allowStreaming: 'Stream results as they generate',
      allowStreamingHelp:
        'Show partial output while the model writes. Turn off to reveal only the final result.',
      semanticIndex: 'Index for search by meaning',
      semanticIndexHelp: 'No search uses this yet. It only builds the index.',
      semanticIndexStorage:
        'Stores numbers computed on this device from your items in the local database. Turning this off stops building; what is already built stays.',
      semanticIndexAcPowerOnly: 'Build only while on AC power',
      semanticIndexAcPowerOnlyHelp: 'Waits while on battery to save power.',
      imageTextIndex: 'Search text in images',
      imageTextIndexHelp: 'Find screenshots in the history by the text they show.',
      imageTextIndexDetails: (extract) => [
        'Separate from AI actions. The text is recognized on this Mac.',
        'Text that looks sensitive is stored masked, and its image is hidden.',
        'Turning this off erases the recognized text; the images stay.',
        `“${extract}” in an image’s actions works either way.`,
      ],
      semanticIndexRebuild: 'Rebuild index',
      semanticIndexStatus: 'Index status',
      semanticIndexProgress: ({ percent, indexed, total, pending }) =>
        `${percent}% (${indexed.toLocaleString('en')} / ${total.toLocaleString('en')}, ${pending.toLocaleString('en')} pending)`,
      semanticIndexStateReady: 'Up to date',
      semanticIndexStateIndexing: 'Indexing…',
      semanticIndexStatePaused: 'Waiting for AC power',
      semanticIndexStateUnavailable:
        "Can't build right now. The on-device model may be missing or still downloading.",
      semanticIndexStateUnsupported: 'Not supported on this device',
      textActions: 'Summarize and rewrite',
      textActionsHelp: 'Turn on Apple Intelligence in System Settings.',
      statusAvailable: 'Available',
      statusSupported: 'Supported',
      statusUnavailable: 'Unavailable',
      statusUnsupported: 'Not supported on this Mac',
      statusNeedsSetup: 'Needs setup',
      statusDisabled: 'Off',
      statusChecking: 'Checking…',
      statusUnknown: 'Could not check',
    },
    capture: {
      captureKinds: 'Capture kinds',
      captureKindsHelp: 'Kinds you turn off are not saved.',
      captureKindOptions: {
        text: 'Text',
        url: 'URL',
        code: 'Code',
        image: 'Image',
        fileList: 'Files',
        richText: 'Rich text',
        unknown: 'Unknown',
      },
      enabled: 'Record clipboard history',
      autoPaste: 'Auto-paste',
      autoPasteHelp: 'Pastes the chosen item into the app you were using.',
      pasteFormatDefault: 'Default paste format',
      pasteFormatOptions: {
        preserve: 'Preserve',
        plain_text: 'Plain text',
      },
      hotkey: 'Global hotkey',
    },
    retention: {
      maxCount: 'Maximum items',
      section: 'History limits',
      sectionHelp:
        'Items over a limit are removed oldest first, those already in the history included. Pinned items are always kept.',
      maxDays: 'Retention (days)',
      maxDaysPlaceholder: '0 = unlimited',
      maxDaysHelp: '0 keeps items however old they are.',
      maxTotalBytes: 'Total storage limit',
      maxTotalBytesPlaceholder: '0 = unlimited',
      maxTotalBytesHelp: '0 sets no limit. Pinned items do not count.',
      pasteDelayMs: 'Paste delay (ms)',
    },
    privacy: {
      appDenylistPatterns: 'Apps to exclude',
      appDenylistPatternsExample: 'Example: Slack or com.example.app',
      regexDenylist: 'Patterns to exclude',
      regexDenylistExample: 'Example: INTERNAL-\\d+',
      exclusionNone: 'None',
      exclusionCount: (count) =>
        count === 1 ? '1 entry' : `${count.toLocaleString('en')} entries`,
      exclusionErrors: (count) =>
        count === 1 ? '1 error' : `${count.toLocaleString('en')} errors`,
      exclusionEdit: 'Edit',
      exclusionDone: 'Done',
      secretHandling: 'When detected',
      secretHandlingOptions: {
        block: "Don't store",
        store_redacted: 'Store masked (default)',
        store_full: 'Store as is',
      },
      secretHandlingDescriptions: {
        block: 'Leaves the whole item out of the history.',
        store_redacted:
          'Saves the item with the detected part masked. If nothing else is left, it is not saved.',
        store_full: 'Saves the original, and masks it in the list and the preview.',
      },
      secretDetection: {
        label: 'What can be detected',
        items: [
          'API keys and access tokens (AWS, GitHub)',
          'Settings that contain a password, token or key (password=…, api_key: …)',
          'Sign-in tokens (JWT)',
          'Private keys (PEM, PuTTY)',
          'Credit card numbers',
        ],
        note: 'Not all sensitive information can be detected. A password on its own, names, addresses, phone numbers and email addresses are not.',
        images:
          'If one is found in the text of an image, the image is kept but hidden, whichever way you choose.',
      },
      secretExamples: {
        label: 'Compare with an example',
        copied: 'Copied (made up):',
        option: 'Choice',
        stored: 'Kept in the history',
        nothing: 'Nothing',
        maskedOnScreen: 'masked on screen',
        note: 'The history is not encrypted, whichever way you choose.',
      },
      appDenylistPasswordManagers: 'Block password managers',
      appDenylistPasswordManagersHelp:
        'Drops captures from bundled password managers (1Password, Bitwarden, KeePassXC, Apple Passwords) by exact app identifier. The preset is fixed; recommended on unless you actively copy from a password manager via the clipboard. On macOS, copies from the 1Password, Bitwarden, and LastPass Chrome extensions are also dropped when the browser identifies them as the source.',
      appDenylistPresetLoading: 'Loading the password manager list…',
      appDenylistPresetFailed:
        "Couldn't load the password manager list, so this protection can't be turned on yet.",
      appDenylistPresetRetry: 'Try again',
      appDenylistPatternsHelp:
        'One substring per line — captures whose source-app name, bundle ID, or executable path contains any of these are dropped (case-insensitive). Use this to cover apps not in the preset above, such as Dashlane, LastPass, or internal tools.',
      appDenylistUnsupported:
        'Your desktop session does not expose the frontmost app, so per-app blocking would silently match nothing. Use “Patterns to exclude” below, or “Capture kinds” under General, to restrict what is recorded.',
      regexDenylistHelp:
        'One pattern per line (e.g. INTERNAL-\\d+). Anything that matches is dropped before it reaches history. Keep each pattern under 256 bytes (UTF-8) and limit unescaped ( ) groups to 3 levels — split complex rules across multiple lines instead of nesting them.',
      otpDetection: 'Detect one-time codes',
      otpDetectionHelp:
        'Treats an item that is only a 6–8 digit number as a one-time code and never saves it, whatever you choose below for sensitive information.',
      storeFullWarning:
        'Secrets are saved unencrypted, as copied. Anyone who can read your files or their backups can read them.',
      storeFullConfirm: {
        title: 'Store secrets in plaintext?',
        body: 'API keys, tokens and private keys will be saved exactly as copied, without masking or encryption.',
        risk: 'The database is not encrypted. Anyone who can read the data directory or its backups can recover the original values.',
        cancel: 'Cancel',
        confirm: 'Store in plaintext',
      },
      permanentDeleteOnDelete: 'Delete entries permanently',
      permanentDeleteOnDeleteHelp:
        'When on, deleting an entry erases it from disk immediately. When off, a deleted entry disappears from the list right away but is erased from disk a little later during routine cleanup. Secret entries are always erased immediately. Copies in backups are not affected.',
      purgeDeletedRunning: 'Purging…',
      purgeDeletedDone: 'Purged {count} deleted entries.',
      cloudSyncTitle: 'Data folder is inside a synced folder',
      cloudSyncBody: (provider) =>
        `Your clipboard history is stored inside ${provider} and is not encrypted, so the sync client may upload your full history to the cloud. Move the data folder out of the synced folder (or exclude it from syncing), and turn on full-disk encryption.`,
      cloudSyncPath: 'Location',
      regexDenylistAutosaveHint: 'Changes auto-save once the highlighted errors are fixed.',
      regexErrors: {
        lineLabel: 'Line {line}:',
        tooLong:
          'too long ({bytes} bytes > {limit}). Split it across multiple lines or drop unused alternation branches.',
        tooNested:
          'parenthesis nesting {depth} exceeds the limit of {limit}. Flatten the groups (use non-capturing (?: … ) once) or split into multiple lines.',
        invalidSyntax:
          'invalid regex syntax: {error}. Escape literal metacharacters with \\\\ or rewrite the pattern.',
        empty: 'empty entry — drop the blank line or write a pattern.',
      },
      exclusionSection: 'What is not recorded',
      sensitiveSection: 'How sensitive information is handled',
      sensitiveSectionHelp:
        'Looks for information in known formats, such as API keys, password settings, private keys and credit card numbers.',
      exclusionSectionHelp:
        'Applies to new copies. Items already in the history stay until you delete them.',
      deletionSection: 'Erasing history',
      deletionSectionHelp:
        'Deleting an item removes it from the list at once. Items with secrets are erased from disk right away too; the others a little later, unless you choose otherwise below.',
      purgeDeletedLabel: 'Erase deleted items from disk',
      purgeDeletedButton: 'Erase now',
      appDenylistPatternsShort: 'One app name, bundle ID or path fragment per line.',
      regexDenylistShort: 'One regular expression per line. Matching content is not saved.',
    },
    cli: {
      ipcEnabled: 'Allow connections from the CLI',
      install: {
        legend: 'Command-line tool',
        help: 'Install the bundled `nagori` command-line tool into ~/.local/bin so you can search and paste history from a terminal.',
        button: 'Install nagori CLI',
        reinstall: 'Reinstall',
        installing: 'Installing…',
        statusInstalled: 'nagori is linked at {path}.',
        statusNotInstalled: 'The nagori command-line tool is not installed yet.',
        installed: 'Installed nagori to {path}.',
        installedNeedsPath:
          'Installed nagori to {path}. Add the directory below to your PATH to use it.',
        notOnPath:
          '{dir} is not on your PATH yet. Add this line to your shell profile (e.g. ~/.zshrc), then open a new terminal:',
        pathExport: 'export PATH="$HOME/.local/bin:$PATH"',
        unavailable: 'The bundled CLI ships only with the packaged app, not development builds.',
        unsupported:
          'One-click install is not available on this platform. Copy the bundled nagori executable to a directory on your PATH.',
      },
    },
    appearance: {
      paletteSection: 'Palette',
      locale: 'Language',
      theme: 'Theme',
      themeOptions: {
        system: 'System',
        light: 'Light',
        dark: 'Dark',
      },
      recentOrder: 'History order',
      recentOrderOptions: {
        by_recency: 'Most recent',
        by_use_count: 'Most used',
      },
    },
    integration: {
      autoLaunch: 'Launch at login',
      menuBar: 'Show tray icon',
      menuBarMacos: 'Show in menu bar',
      menuBarRequired:
        'No global shortcut can open the palette right now, so the tray icon stays visible as the way back into Nagori. Set a shortcut that works to hide it.',
      clearOnQuit: 'Clear non-pinned history on quit',
      clearOnQuitHelp:
        'When the app exits, all non-pinned entries are removed. Pinned entries are preserved.',
    },
    display: {
      rowCount: 'Visible rows',
      rowCountHelp: 'Maximum number of result rows shown before scrolling (3–20).',
      palettePosition: 'Where the palette opens',
      palettePositionHelp:
        'Near the pointer puts the newest entry under the mouse; the center is the same place every time; where you last moved it reopens where you dragged it on that screen.',
      palettePositionOptions: {
        center: 'Center of the screen',
        pointer: 'Near the pointer',
        last: 'Where you last moved it',
      },
      paletteLayout: 'Palette layout',
      paletteLayoutCompactNote: 'Pause on a row to see a floating preview beside the list.',
      paletteLayoutOptions: {
        split: 'Standard',
        compact: 'Compact',
      },
    },
    hotkeys: {
      paletteHeading: 'Palette shortcuts',
      secondaryHeading: 'Global shortcuts',
      secondaryHelp: 'Run these without opening the palette.',
      placeholder: 'Set shortcut',
      recordingHint: 'Press shortcut…',
      recordingCancelHint: 'Esc to cancel',
      clearAriaLabel: 'Clear shortcut',
      defaultMarker: 'Default',
      notSet: 'Not set',
      off: 'Off',
      reset: 'Reset',
      fieldAriaLabel: '{action} shortcut',
      restoreDefault: 'Restore default for {action}',
      removeShortcut: 'Remove shortcut for {action}',
      disableShortcut: 'Disable {action}',
      conflict: '{key} is already used by “{action}”.',
      typingKey: '{key} on its own types into the search field. Add a modifier key.',
      paletteActions: {
        'select-next': 'Next item (extra key)',
        'select-previous': 'Previous item (extra key)',
        pin: 'Pin / unpin item',
        'keep-open': 'Keep palette open',
        'open-actions': 'Open / close Quick actions',
        'multi-select': 'Add to / remove from selection',
        delete: 'Delete item',
        'paste-as-plain': 'Paste as…',
        'copy-without-paste': 'Copy to clipboard',
        clear: 'Clear search',
        'open-preview': 'Toggle expanded preview',
      },
      copyAsAction: 'Copy as…',
      secondaryActions: {
        'repaste-last': 'Repaste latest item',
      },
    },
    updates: {
      legend: 'Updates',
      currentVersion: 'Current version',
      currentVersionUnavailable: 'Not available',
      autoCheck: 'Check for updates automatically',
      channel: 'Channel',
      checkNow: 'Check now',
      checking: 'Checking…',
      upToDate: 'You are running the latest release.',
      available: 'Update available: {version}',
      availableManual:
        'Update available: {version}. Your install medium does not support in-app upgrade — download the new build from GitHub.',
      viewRelease: 'View release',
      downloadManual: 'Download from GitHub',
      installAndRestart: 'Install and restart',
      installHelp: 'Downloads the update, checks its signature, replaces Nagori, and restarts it.',
      installHelpMacos:
        'macOS treats each update as a new app, so you may need to allow auto-paste again in System Settings to keep using it.',
      downloading: 'Downloading update…',
      downloadingProgress: 'Downloading update… {percent}%',
      installingUpdate: 'Installing update — Nagori will restart shortly.',
      installChanged: 'The available update changed. Check for updates again.',
      installInProgress: 'An update is already being installed.',
    },
    capabilities: {
      legend: 'Platform capabilities',
      help: 'What Nagori can use on your current OS. Features shown as "Needs permission" become available after you grant access in your operating system’s settings.',
      platform: 'Platform',
      tier: 'Tier',
      statuses: {
        available: 'Available',
        unsupported: 'Unsupported',
        requiresPermission: 'Needs permission',
        requiresExternalTool: 'External tool',
        experimental: 'Experimental',
      },
      rows: {
        captureText: 'Capture text',
        captureImage: 'Capture image',
        captureFiles: 'Capture files',
        writeText: 'Write text',
        writeImage: 'Write image',
        clipboardMultiRepresentationWrite: 'Multi-representation copy-back',
        autoPaste: 'Auto-paste',
        globalHotkey: 'Global hotkey',
        frontmostApp: 'Frontmost app',
        permissionsUi: 'Permissions UI',
        updateCheck: 'Update check',
        previewQuickLook: 'Preview (Quick Look)',
      },
    },
  },
  keybindings: {
    selectNext: 'Next result',
    selectPrev: 'Previous result',
    selectFirst: 'Jump to first',
    selectLast: 'Jump to last',
    confirm: 'Paste selection',
    openActions: 'Open Quick actions',
    togglePin: 'Pin / unpin',
    delete: 'Delete',
    openSettings: 'Open settings',
    close: 'Close',
    clearHistory: 'Clear history',
    selectAll: 'Select all',
    extendNext: 'Extend selection down',
    extendPrev: 'Extend selection up',
    quickLook: 'Quick Look',
  },
  time: {
    justNow: 'just now',
    minutesAgo: (n) => (n === 1 ? '1 min ago' : `${n} min ago`),
    hoursAgo: (n) => (n === 1 ? '1 hr ago' : `${n} hr ago`),
    daysAgo: (n) => (n === 1 ? '1 day ago' : `${n} days ago`),
  },
  errors: {
    unknown: 'Unknown error.',
    storage: 'Storage error.',
    search: 'Search error.',
    platform: 'Platform error.',
    permission: 'Missing permission.',
    ai: 'Quick action error.',
    policy: 'Action blocked by policy.',
    notFound: 'Not found.',
    invalidInput: 'Invalid input.',
    unsupported: 'Unsupported on this platform.',
    configuration: 'Configuration error. This is a build defect — please report it.',
    internal: 'Something went wrong. Please try again.',
    forbidden: 'Not available for this entry.',
    paste: 'Auto-paste failed. Copied — paste manually.',
  },
  locales: {
    system: 'System (follow OS)',
    en: 'English',
    ja: '日本語',
    ko: '한국어',
    'zh-Hans': '简体中文',
    'zh-Hant': '繁體中文',
    de: 'Deutsch',
    fr: 'Français',
    es: 'Español',
  },
  permissionsWindow: {
    titleWelcome: 'Welcome to Nagori',
    titleManage: 'Auto-paste',
    later: 'Later',
    done: 'Done',
    copyOnlyNote: 'Without it, Nagori copies the item and you paste with ⌘V.',
    bannerTitle: 'Drag the icon above into the list in System Settings',
    bannerNote: 'If Nagori is already there, turn its switch on.',
    manualToggle: 'Set it up without dragging',
    manualSteps:
      'Click + below the list in System Settings, choose Nagori in Applications, and click Open.',
    manualPath: (pane) => `System Settings → Privacy & Security → ${pane}`,
    panes: {
      accessibilityList: 'Accessibility',
      protectionOverride: 'System & App Protection Override',
    },
    autoPasteTitle: 'Auto-paste',
    autoPasteDescription: 'Pastes the item you pick straight into the app you’re using.',
    checklistLabel: 'Setup steps',
    stepDone: 'Done',
    steps: {
      open: (pane) => `Open “${pane}” in System Settings`,
      addApp: 'Click + below the list, choose “Choose App…”, and add Nagori',
      addAppDetail: 'Pick Nagori in Applications and click Open.',
      chooseApps: 'Choose the apps to paste into',
      chooseAppsDetail:
        'Use “Choose Apps” and set each app to “Always”. Turn on “Control Your Entire Mac and All Apps” only if you want it everywhere. Apps set to “Ask First” get a copy only.',
      checkPerApp: 'Check each app you paste into',
      checkPerAppDetail:
        'Nagori can’t tell “Always” from “Ask First”. If the apps you paste into are set to “Always”, nothing more is needed — you don’t have to turn on “Control Your Entire Mac and All Apps”.',
      dragIntoList: 'Drag the icon above into the list',
      dragIntoListDetail: 'If dragging is awkward, click + below the list and choose Nagori.',
      switchOn: 'Turn on Nagori’s switch',
    },
    allow: 'Allow…',
    checking: 'Checking…',
    granted: 'Allowed',
    limited: 'Allowed per app',
    limitedNote:
      'Auto-paste works in the apps set to “Always”. Apps set to “Ask First” get a copy only.',
    changeApps: 'Change apps…',
    unknown: 'Couldn’t check',
    recheck: 'Check again',
    retry: 'Try again',
    paneFailed: 'System Settings didn’t open. Open it here:',
    paneClosed: 'System Settings was closed.',
    reopen: 'Open System Settings',
    timedOut: 'The permission isn’t on yet.',
    shortcutTitle: 'Open the palette',
    shortcutSet: 'Set shortcut…',
    shortcutChange: 'Change…',
    windowLabel: 'Permissions',
  },
  toasts: {
    autoPasteFailedTitle: 'Auto-paste failed',
    autoPasteFailedFallback: 'Auto-paste failed.',
    hotkeyRegisterFailedTitle: 'Hotkey unavailable',
    hotkeyRegisterFailedFallback: 'Failed to register the configured global hotkey.',
    openSettings: 'Settings',
    dismiss: 'Dismiss',
    accessibilityGrantedTitle: 'Auto-paste is ready',
  },
};
