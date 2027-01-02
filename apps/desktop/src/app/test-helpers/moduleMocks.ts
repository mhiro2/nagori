import { vi } from 'vitest';

// Factories for the two modules almost every component/store test has to
// mock. `vi.mock` hoists its factory above imports, so consume these through
// a dynamic import inside the factory:
//
//   vi.mock('../lib/tauri', async () => {
//     const { tauriMock } = await import('../test-helpers/moduleMocks');
//     return tauriMock({ isTauri: vi.fn(() => false) });
//   });
//
// Pass overrides for anything a test needs to deviate from the defaults.

// The real `lib/tauri` event-name map. Taken from the actual module (not a
// hand-kept copy) so a component subscribing to a key the production map
// lacks — or a renamed wire value — fails against the mock too, instead of
// two missing keys comparing equal as `undefined`.
export const { TAURI_EVENTS } =
  await vi.importActual<typeof import('../lib/tauri')>('../lib/tauri');

// `lib/tauri` module shape. Defaults: running inside Tauri, subscriptions
// attach instantly (onReady fires synchronously, like the real wrapper after
// the listener resolves) and return a no-op unlisten.
export const tauriMock = (overrides: Record<string, unknown> = {}): Record<string, unknown> => ({
  isTauri: vi.fn(() => true),
  currentWindowLabel: vi.fn((): string | undefined => undefined),
  subscribe: vi.fn((_event: string, _handler: (payload: unknown) => void, onReady?: () => void) => {
    onReady?.();
    return () => {};
  }),
  TAURI_EVENTS,
  ...overrides,
});

// `lib/commands` module shape: every export stubbed as a bare `vi.fn()`.
// Tests give specific commands behaviour via overrides or
// `vi.mocked(...).mockResolvedValue(...)`.
export const commandsMock = (overrides: Record<string, unknown> = {}): Record<string, unknown> => ({
  searchClipboard: vi.fn(),
  cancelSearch: vi.fn(async () => undefined),
  searchRest: vi.fn(async () => ({ results: [], next: null, truncated: false })),
  searchNext: vi.fn(async () => ({ results: [], next: null, truncated: false })),
  refreshSearchRows: vi.fn(async () => []),
  listSourceApps: vi.fn(async () => []),
  closePalette: vi.fn(),
  fitPaletteHeight: vi.fn(async () => undefined),
  currentPaletteSession: vi.fn(async () => null),
  fitPaletteWidth: vi.fn(async () => undefined),
  paletteRoom: vi.fn(async () => ({ left: 800, top: 300, right: 800, bottom: 300 })),
  setPaletteRegions: vi.fn(async () => undefined),
  alignPaletteToPointer: vi.fn(async () => undefined),
  dragPalette: vi.fn(async () => true),
  palettePlacedAtPointer: vi.fn(async () => false),
  setPaletteKeptOpen: vi.fn(async (_session: number | undefined, kept: boolean) => kept),
  notifyPasteFailure: vi.fn(async () => undefined),
  pasteEntryFromPalette: vi.fn(),
  pasteEntryRepresentationFromPalette: vi.fn(),
  listPasteOptions: vi.fn(),
  copyEntryFromPalette: vi.fn(),
  copyEntryInPalette: vi.fn(async () => undefined),
  copyTextFromPalette: vi.fn(async () => undefined),
  copySelectionFromPalette: vi.fn(async () => undefined),
  pasteTextFromPalette: vi.fn(async () => undefined),
  getEntryPreview: vi.fn(),
  getEntryPreviewFull: vi.fn(),
  addEntry: vi.fn(),
  deleteEntry: vi.fn(),
  deleteEntries: vi.fn(),
  purgeDeletedEntries: vi.fn(),
  clearHistory: vi.fn(),
  copyEntriesCombined: vi.fn(),
  pasteEntriesCombined: vi.fn(),
  previewEntriesCombined: vi.fn(),
  pinEntry: vi.fn(),
  getEntryLabel: vi.fn(async () => null),
  setEntryLabel: vi.fn(async () => undefined),
  getEditableEntryText: vi.fn(),
  updateEntryText: vi.fn(async () => 'hash-updated'),
  recognizeImageText: vi.fn(),
  runQuickAction: vi.fn(),
  startAiAction: vi.fn(),
  cancelAiAction: vi.fn(),
  getAiAvailability: vi.fn(),
  getSemanticIndexStatus: vi.fn(),
  rebuildSemanticIndex: vi.fn(),
  getSettings: vi.fn(),
  passwordManagerPreset: vi.fn(),
  updateSettings: vi.fn(),
  hidePalette: vi.fn(),
  openSettingsWindow: vi.fn(),
  getPermissions: vi.fn(),
  getCapabilities: vi.fn(),
  setCaptureEnabled: vi.fn(),
  saveAiResult: vi.fn(),
  openPermissionsWindow: vi.fn(async () => undefined),
  watchPermissionAssist: vi.fn(),
  beginPermissionAssist: vi.fn(async () => undefined),
  recheckPermission: vi.fn(async () => undefined),
  setDragSourceRect: vi.fn(async () => undefined),
  fitPermissionsWindow: vi.fn(async () => undefined),
  closePermissionsWindow: vi.fn(async () => undefined),
  openShortcutSettings: vi.fn(async () => undefined),
  openUrlExternal: vi.fn(),
  previewEntry: vi.fn(),
  getAppVersion: vi.fn(async () => '0.0.0'),
  checkForUpdates: vi.fn(),
  openReleasePage: vi.fn(async () => undefined),
  installUpdate: vi.fn(async () => undefined),
  cliInstallStatus: vi.fn(),
  installCli: vi.fn(),
  lastHotkeyFailure: vi.fn(),
  paletteShortcutBound: vi.fn(async () => true),
  ...overrides,
});
