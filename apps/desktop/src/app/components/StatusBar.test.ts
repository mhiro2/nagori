import { cleanup, fireEvent, render } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../lib/tauri', async () => (await import('../test-helpers/moduleMocks')).tauriMock());

vi.mock('../lib/commands', async () => {
  const { commandsMock } = await import('../test-helpers/moduleMocks');
  return commandsMock({
    openSettingsWindow: vi.fn(async () => undefined),
    openPermissionsWindow: vi.fn(async () => undefined),
  });
});

import {
  getPermissions,
  getSettings,
  openPermissionsWindow,
  openSettingsWindow,
  setCaptureEnabled,
} from '../lib/commands';
import { buildBindings } from '../lib/keybindings';
import type { AppSettings, PermissionStatus, PlatformCapabilities } from '../lib/types';
import { capabilitiesState } from '../stores/capabilities.svelte';
import {
  captureSkippedState,
  clearCaptureSkip,
  recordCaptureSkip,
} from '../stores/captureSkipped.svelte';
import {
  clearPasteDiagnostics,
  pasteDiagnosticsState,
  recordPasteFailure,
} from '../stores/pasteDiagnostics.svelte';
import { refreshSettings, settingsState } from '../stores/settings.svelte';
import StatusBar from './StatusBar.svelte';

const capabilities = (platform: PlatformCapabilities['platform']): PlatformCapabilities => {
  const cap = { status: 'unsupported', reason: 'test stub' } as const;
  return {
    platform,
    tier: 'supported',
    captureText: cap,
    captureImage: cap,
    captureFiles: cap,
    writeText: cap,
    writeImage: cap,
    clipboardMultiRepresentationWrite: cap,
    // What each platform's auto-paste really reports.
    autoPaste:
      platform === 'macos'
        ? { status: 'requiresPermission', permission: 'accessibility', message: '' }
        : platform === 'windows'
          ? { status: 'available' }
          : platform === 'linuxWayland'
            ? { status: 'requiresExternalTool', tool: 'wtype' }
            : cap,
    globalHotkey: cap,
    frontmostApp: cap,
    permissionsUi: cap,
    updateCheck: cap,
    previewQuickLook: cap,
    aiActions: cap,
    imageTextRecognition: { status: 'unsupported', reason: 'n/a' },
  };
};

// Seed the shared stores so the accessibility indicator resolves a known
// 5-state value. `platform` defaults to macOS — the only platform that
// drives the TCC grant the indicator nudges toward.
const seedAccessibility = (
  perm: PermissionStatus | undefined,
  onboardingOverrides: Partial<AppSettings['onboarding']> = {},
  platform: PlatformCapabilities['platform'] = 'macos',
): void => {
  settingsState.settings = baseSettings({
    onboarding: {
      accessibilityPromptedAt: null,
      accessibilityFirstGrantedAt: null,
      completedAt: null,
      ...onboardingOverrides,
    },
  });
  settingsState.permissions = perm ? [perm] : [];
  settingsState.loaded = true;
  capabilitiesState.capabilities = capabilities(platform);
  capabilitiesState.loaded = true;
};

const baseSettings = (overrides: Partial<AppSettings> = {}): AppSettings => ({
  globalHotkey: 'Cmd+Shift+V',
  historyRetentionCount: 1000,
  historyRetentionDays: null,
  captureKinds: ['text', 'url', 'code', 'image', 'fileList', 'richText', 'unknown'],
  maxTotalBytes: null,
  captureEnabled: true,
  autoPasteEnabled: true,
  pasteFormatDefault: 'preserve',
  pasteDelayMs: 50,
  appDenylist: [],
  regexDenylist: [],
  ai: {
    enabled: false,
    provider: 'disabled',
    allowedActions: [],
    allowStreaming: true,
    requestTimeoutMs: 30000,
    semanticIndexEnabled: false,
    semanticIndexAcPowerOnly: true,
    imageTextIndexEnabled: false,
    onboardingDismissed: false,
    allowOpenaiFallbackPrompt: true,
  },
  cliIpcEnabled: true,
  locale: 'en',
  recentOrder: 'by_recency',
  appearance: 'system',
  autoLaunch: false,
  secretHandling: 'store_redacted',
  paletteHotkeys: {},
  secondaryHotkeys: {},
  paletteRowCount: 8,
  palettePosition: 'center',
  paletteLayout: 'split',
  showInMenuBar: true,
  clearOnQuit: false,
  permanentDeleteOnDelete: false,
  blockSensitiveCaptures: false,
  otpDetection: true,
  autoUpdateCheck: true,
  updateChannel: 'stable',
  maxThumbnailTotalBytes: 64 * 1024 * 1024,
  onboarding: {
    accessibilityPromptedAt: null,
    accessibilityFirstGrantedAt: null,
    completedAt: null,
  },
  ...overrides,
});

beforeEach(() => {
  settingsState.settings = undefined;
  settingsState.permissions = [];
  settingsState.loaded = false;
  settingsState.errorMessage = undefined;
  settingsState.permissionsErrorMessage = undefined;
  capabilitiesState.capabilities = undefined;
  capabilitiesState.loaded = false;
  clearPasteDiagnostics();
  clearCaptureSkip();
});

afterEach(cleanup);

// The count/timing summary as one whitespace-normalised string, so a check
// pins the whole segment (numbers *and* units) rather than a stray digit.
const summaryText = (container: HTMLElement): string =>
  (container.querySelector('.left .summary')?.textContent ?? '').replaceAll(/\s+/g, ' ').trim();

describe('StatusBar', () => {
  it('renders how many rows are shown, without the search timing', () => {
    const { container } = render(StatusBar, {
      props: {
        entryCount: 7,
        loading: false,
        errorMessage: undefined,
      },
    });
    expect(summaryText(container)).toBe('7 items shown');
  });

  it('shows the loading hint in place of the count while a search is in flight', () => {
    const { container } = render(StatusBar, {
      props: { entryCount: 7, loading: true, errorMessage: undefined },
    });
    expect(summaryText(container)).toBe('Searching…');
  });

  it('surfaces an errorMessage in place of the count when set', () => {
    const { getByText } = render(StatusBar, {
      props: {
        entryCount: 99,
        loading: false,
        errorMessage: 'backend offline',
      },
    });
    expect(getByText('backend offline')).toBeTruthy();
  });

  it('reflects capture badge state from the settings store', async () => {
    vi.mocked(getSettings).mockResolvedValue(baseSettings({ captureEnabled: false }));
    vi.mocked(getPermissions).mockResolvedValue([]);
    await refreshSettings();

    const { getByText } = render(StatusBar, {
      props: { entryCount: 0, loading: false, errorMessage: undefined },
    });
    expect(getByText(/Capture paused/i)).toBeTruthy();
  });

  it('toggles capture through the backend and adopts the returned settings', async () => {
    vi.mocked(getSettings).mockResolvedValue(baseSettings({ captureEnabled: true }));
    vi.mocked(getPermissions).mockResolvedValue([]);
    vi.mocked(setCaptureEnabled).mockResolvedValue(baseSettings({ captureEnabled: false }));
    await refreshSettings();

    const { getByRole, findByText } = render(StatusBar, {
      props: { entryCount: 0, loading: false, errorMessage: undefined },
    });
    const chip = getByRole('button', { name: /Capture on/i });
    expect(chip.getAttribute('aria-pressed')).toBe('true');

    await fireEvent.click(chip);
    expect(setCaptureEnabled).toHaveBeenCalledWith(false);
    // The chip flips to the paused label once the awaited settings land.
    expect(await findByText(/Capture paused/i)).toBeTruthy();
  });

  it('surfaces a toggle failure on the error channel instead of throwing', async () => {
    vi.mocked(getSettings).mockResolvedValue(baseSettings({ captureEnabled: true }));
    vi.mocked(getPermissions).mockResolvedValue([]);
    vi.mocked(setCaptureEnabled).mockRejectedValue(new Error('backend gone'));
    await refreshSettings();

    const { getByRole } = render(StatusBar, {
      props: { entryCount: 0, loading: false, errorMessage: undefined },
    });
    await fireEvent.click(getByRole('button', { name: /Capture on/i }));
    // The rejection lands on settingsState.errorMessage (Palette feeds that
    // into the bar's errorMessage prop) rather than going unhandled.
    await vi.waitFor(() => expect(settingsState.errorMessage).toMatch(/backend gone/));
    // The chip stays on — we don't optimistically flip before the IPC lands.
    expect(getByRole('button', { name: /Capture on/i })).toBeTruthy();
  });
});

describe('StatusBar action hints', () => {
  const props = { entryCount: 5, loading: false, errorMessage: undefined };

  it('tracks the current confirm behavior across settings, multi-selection, and URL preview', async () => {
    settingsState.settings = baseSettings();
    const { getByTestId, rerender } = render(StatusBar, { props });
    expect(getByTestId('status-confirm-hint').textContent).toContain('Paste');

    settingsState.settings = baseSettings({ autoPasteEnabled: false });
    await vi.waitFor(() =>
      expect(getByTestId('status-confirm-hint').textContent).toContain('Copy'),
    );
    expect(getByTestId('status-confirm-hint').textContent).not.toContain('Paste');

    await rerender({ ...props, enterOpensUrl: true });
    expect(getByTestId('status-confirm-hint').textContent).toContain('Open');
    expect(getByTestId('status-confirm-hint').textContent).not.toContain('Copy');
  });

  it('keeps the compact footer to the capture dot, a short count and keys', () => {
    const { getByRole, getByTestId, container } = render(StatusBar, {
      props: { ...props, entryCount: 50, compact: true, onOpenActions: vi.fn() },
    });
    const capture = getByRole('button', { name: 'Capture on' });
    expect(capture.textContent?.trim()).toBe('');
    expect(capture.getAttribute('title')).toBe('Capture on');
    expect(container.querySelector('.summary')?.textContent?.trim()).toBe('50');
    expect(getByTestId('status-open-actions').getAttribute('title')).toBe('Actions');
  });

  it('lets a note take the compact footer whole, then brings the key guide back', async () => {
    const { getByText, queryByTestId, rerender } = render(StatusBar, {
      props: { ...props, compact: true, errorMessage: 'No other format' },
    });
    expect(getByText('No other format')).toBeTruthy();
    expect(queryByTestId('status-actions')).toBeNull();
    await rerender({ ...props, compact: true, errorMessage: undefined });
    expect(queryByTestId('status-actions')).toBeTruthy();
    // The wide footer keeps its guide beside a note.
    await rerender({ ...props, compact: false, errorMessage: 'No other format' });
    expect(queryByTestId('status-actions')).toBeTruthy();
  });

  it('says why the selection stopped growing at the limit', async () => {
    const { getByTestId, queryByTestId, rerender } = render(StatusBar, {
      props: { ...props, selectedCount: 100 },
    });
    expect(queryByTestId('status-selection-limit')).toBeNull();
    await rerender({ ...props, selectedCount: 100, selectionLimit: 100 });
    expect(getByTestId('status-selection-limit').textContent).toContain('100');
  });

  it('labels the multi-selection Enter as copy-and-return when auto-paste is off', async () => {
    settingsState.settings = baseSettings({ autoPasteEnabled: false });
    const { getByTestId } = render(StatusBar, {
      props: {
        ...props,
        selectedCount: 2,
        combinableCount: 2,
        onPasteSelection: vi.fn(),
        onCopySelection: vi.fn(),
        onClearSelection: vi.fn(),
      },
    });
    await vi.waitFor(() =>
      expect(getByTestId('status-paste-selection').textContent).toContain(
        'Copy 2 items and return',
      ),
    );
  });

  it('counts what the join takes and disables it with the reason when blocked', async () => {
    const { getByTestId, rerender } = render(StatusBar, {
      props: {
        ...props,
        selectedCount: 3,
        selectionLeftOut: { images: 1, files: 0, masked: 0, other: 0 },
        combinableCount: 2,
        onPasteSelection: vi.fn(),
        onCopySelection: vi.fn(),
        onClearSelection: vi.fn(),
      },
    });
    expect(getByTestId('status-selected-count').textContent).toBe('3 selected');
    expect(getByTestId('status-selection-left-out').textContent?.trim()).toBe('1 image left out');
    expect(getByTestId('status-paste-selection').textContent).toContain('Paste 2 items');
    expect(getByTestId('status-copy-selection').getAttribute('aria-label')).toBe('Copy 2 items');
    await rerender({
      ...props,
      selectedCount: 2,
      selectionLeftOut: { images: 1, files: 0, masked: 1, other: 0 },
      explainBlocked: true,
      combinableCount: 0,
      combineBlocked: 'Nothing to join',
      onPasteSelection: vi.fn(),
      onCopySelection: vi.fn(),
      onClearSelection: vi.fn(),
    });
    const paste = getByTestId('status-paste-selection') as HTMLButtonElement;
    expect(paste.disabled).toBe(true);
    expect(paste.title).toBe('Nothing to join');
    expect(getByTestId('status-selection-blocked').textContent).toBe('Nothing to join');
    expect((getByTestId('status-copy-selection') as HTMLButtonElement).disabled).toBe(true);
    expect((getByTestId('status-clear-selection') as HTMLButtonElement).disabled).toBe(false);
  });

  it('swaps the actions for the bulk copy and its way out while rows are selected', async () => {
    const onCopySelection = vi.fn();
    const onClearSelection = vi.fn();
    const { getByTestId, queryByTestId } = render(StatusBar, {
      props: {
        ...props,
        selectedCount: 3,
        combinableCount: 3,
        onPasteSelection: vi.fn(),
        onCopySelection,
        onClearSelection,
        onOpenActions: vi.fn(),
      },
    });
    expect(getByTestId('status-selected-count').textContent).toBe('3 selected');
    expect(queryByTestId('status-confirm-hint')).toBeNull();
    expect(queryByTestId('status-open-actions')).toBeNull();
    const copy = getByTestId('status-copy-selection');
    expect(copy.textContent).toContain('Copy');
    expect(getByTestId('status-paste-selection').textContent).toContain('Paste 3 items');
    // What the combined copy produces stays available as its description.
    const describedBy = copy.getAttribute('aria-describedby') ?? '';
    expect(document.getElementById(describedBy)?.textContent).toBe(
      'The copied rows are joined and saved as a new item',
    );
    await fireEvent.click(copy);
    expect(onCopySelection).toHaveBeenCalledOnce();
    await fireEvent.click(getByTestId('status-clear-selection'));
    expect(onClearSelection).toHaveBeenCalledOnce();
  });

  it('shows only the confirm and action hints at rest', () => {
    capabilitiesState.capabilities = capabilities('macos');
    const { container, getByTestId } = render(StatusBar, {
      props: { ...props, bindings: buildBindings({}, 'macos'), onOpenActions: vi.fn() },
    });
    expect(getByTestId('status-confirm-hint').textContent?.trim()).toBe('↩Paste');
    expect(getByTestId('status-open-actions').textContent?.trim()).toBe('⌘KActions');
    expect(container.querySelectorAll('.actions kbd')).toHaveLength(2);
  });

  it.each(['macos', 'windows'] as const)(
    'drops hints whose key a remap took over on %s while keeping the mouse action',
    (platform) => {
      capabilitiesState.capabilities = capabilities(platform);
      const bindings = buildBindings(
        { pin: 'CmdOrCtrl+K', 'copy-without-paste': 'Enter' },
        platform,
      );
      const { getByTestId, queryByTestId } = render(StatusBar, {
        props: { ...props, bindings, onOpenActions: vi.fn() },
      });
      expect(getByTestId('status-open-actions').querySelector('kbd')).toBeNull();
      // Enter is protected: a stored value cannot take it from pasting.
      expect(queryByTestId('status-confirm-hint')).not.toBeNull();
    },
  );
});

describe('StatusBar accessibility indicator', () => {
  const props = { entryCount: 0, loading: false, errorMessage: undefined };

  // The warning is now a single clickable chip: its visible label is the
  // short "⚠ Auto-paste off", while the "Accessibility …" detail lives in the
  // accessible name (aria-label) and the `title` tooltip — so the indicator
  // tests key off the button's accessible name.
  it('stays hidden until the capability snapshot has loaded', () => {
    // Default beforeEach state: no capabilities, no permissions. The
    // indicator must not flash before `get_capabilities` resolves even
    // though the resolver would otherwise read `NotRequested`.
    const { queryByRole } = render(StatusBar, { props });
    expect(queryByRole('button', { name: /allow it in System Settings/ })).toBeNull();
  });

  it('shows the warning chip when Accessibility is not granted', () => {
    seedAccessibility({ kind: 'accessibility', state: 'notDetermined' });
    const { getByText, getByRole } = render(StatusBar, { props });
    expect(getByText(/Auto-paste off/)).toBeTruthy();
    // Accessible name carries the reason + action the short label omits.
    expect(getByRole('button', { name: /allow it in System Settings/ })).toBeTruthy();
  });

  it('shows the warning for a revoked-after-granted state', () => {
    seedAccessibility(
      { kind: 'accessibility', state: 'denied' },
      {
        accessibilityPromptedAt: '2024-01-01T00:00:00Z',
        accessibilityFirstGrantedAt: '2024-01-02T00:00:00Z',
      },
    );
    const { getByRole } = render(StatusBar, { props });
    expect(getByRole('button', { name: /allow it in System Settings/ })).toBeTruthy();
  });

  it('hides the warning once Accessibility is granted', () => {
    seedAccessibility({ kind: 'accessibility', state: 'granted' });
    const { queryByRole } = render(StatusBar, { props });
    expect(queryByRole('button', { name: /allow it in System Settings/ })).toBeNull();
  });

  it('hides the warning on Unavailable platforms', () => {
    seedAccessibility({ kind: 'accessibility', state: 'unsupported' }, {}, 'linuxWayland');
    const { queryByRole } = render(StatusBar, { props });
    expect(queryByRole('button', { name: /allow it in System Settings/ })).toBeNull();
  });

  it('keeps the primary hint and actions available while permission is missing', () => {
    seedAccessibility({ kind: 'accessibility', state: 'notDetermined' });
    const onOpenActions = vi.fn();
    const { getByTestId } = render(StatusBar, { props: { ...props, onOpenActions } });
    expect(getByTestId('status-confirm-hint')).toBeTruthy();
    expect(getByTestId('status-open-actions')).toBeTruthy();
  });

  it('opens the permissions window without starting the grant when the chip is clicked', async () => {
    seedAccessibility({ kind: 'accessibility', state: 'notDetermined' });
    vi.mocked(openSettingsWindow).mockClear();
    const { getByRole } = render(StatusBar, { props });
    await fireEvent.click(getByRole('button', { name: /allow it in System Settings/ }));
    expect(openPermissionsWindow).toHaveBeenCalledWith(false);
    expect(openSettingsWindow).not.toHaveBeenCalled();
  });

  it('hides the warning while auto-paste is switched off', () => {
    seedAccessibility({ kind: 'accessibility', state: 'notDetermined' });
    if (settingsState.settings) settingsState.settings.autoPasteEnabled = false;
    const { queryByRole } = render(StatusBar, { props });
    expect(queryByRole('button', { name: /allow it in System Settings/ })).toBeNull();
  });

  it('hides the warning when the permission read failed', () => {
    seedAccessibility({ kind: 'accessibility', state: 'notDetermined' });
    settingsState.permissionsErrorMessage = 'probe failed';
    const { queryByRole } = render(StatusBar, { props });
    expect(queryByRole('button', { name: /allow it in System Settings/ })).toBeNull();
  });

  it('hides the warning when the permission probe timed out', () => {
    seedAccessibility({ kind: 'accessibility', state: 'denied', reasonCode: 'probe_timed_out' });
    const { queryByRole } = render(StatusBar, { props });
    expect(queryByRole('button', { name: /allow it in System Settings/ })).toBeNull();
  });

  it('hides the warning on Windows before any permission record arrives', () => {
    seedAccessibility(undefined, {}, 'windows');
    const { queryByRole } = render(StatusBar, { props });
    expect(queryByRole('button', { name: /allow it in System Settings/ })).toBeNull();
  });

  it('hides the warning on Linux even when wtype is missing', () => {
    seedAccessibility(
      { kind: 'accessibility', state: 'denied', reasonCode: 'accessibility_wtype_missing' },
      {},
      'linuxWayland',
    );
    const { queryByRole } = render(StatusBar, { props });
    expect(queryByRole('button', { name: /allow it in System Settings/ })).toBeNull();
  });

  it('waits for the permission record on macOS before warning', () => {
    seedAccessibility(undefined);
    const { queryByRole } = render(StatusBar, { props });
    expect(queryByRole('button', { name: /allow it in System Settings/ })).toBeNull();
  });

  it('hides the warning on Windows, which needs no grant', () => {
    seedAccessibility({ kind: 'accessibility', state: 'denied' }, {}, 'windows');
    const { queryByRole } = render(StatusBar, { props });
    expect(queryByRole('button', { name: /allow it in System Settings/ })).toBeNull();
  });
});

describe('StatusBar paste diagnostic', () => {
  const props = { entryCount: 5, loading: false, errorMessage: undefined };

  it('shows the diagnostic chip with a tool-specific hint for a missing tool', () => {
    recordPasteFailure({ reason: 'toolMissing', message: 'raw detail', tool: 'wtype' });
    const { getByTestId } = render(StatusBar, { props });
    const chip = getByTestId('paste-diagnostic-chip');
    expect(chip.getAttribute('data-reason')).toBe('toolMissing');
    // The remediation rides in the title and names the missing tool.
    expect(chip.getAttribute('title')).toMatch(/wtype/);
  });

  it('expands the diagnostic without dismissing it and offers Settings', async () => {
    recordPasteFailure({ reason: 'timeout', message: 'timed out' });
    const { getByTestId, getByText, getByRole } = render(StatusBar, { props });
    await fireEvent.click(getByTestId('paste-diagnostic-chip'));
    expect(pasteDiagnosticsState.failure?.reason).toBe('timeout');
    expect(getByTestId('paste-diagnostic-chip').getAttribute('aria-expanded')).toBe('true');
    expect(getByText(/Auto-paste timed out/)).toBeTruthy();
    await fireEvent.click(getByRole('button', { name: 'Settings' }));
    expect(openSettingsWindow).toHaveBeenCalledWith('advanced');
  });

  it('sends a missing helper tool to the auto-paste row on General', async () => {
    recordPasteFailure({ reason: 'toolMissing', message: 'no wtype', tool: 'wtype' });
    const { getByTestId, getByRole } = render(StatusBar, { props });
    await fireEvent.click(getByTestId('paste-diagnostic-chip'));
    await fireEvent.click(getByRole('button', { name: 'Settings' }));
    expect(openSettingsWindow).toHaveBeenCalledWith('general');
  });

  it('dismisses a diagnostic only through its explicit dismiss control', async () => {
    recordPasteFailure({ reason: 'timeout', message: 'timed out' });
    const { getByRole, queryByTestId } = render(StatusBar, { props });
    await fireEvent.click(getByRole('button', { name: /Dismiss:.*Auto-paste failed/ }));
    expect(pasteDiagnosticsState.failure).toBeNull();
    expect(queryByTestId('paste-diagnostic-chip')).toBeNull();
  });

  it('closes expanded details when a new failure replaces the old one', async () => {
    recordPasteFailure({ reason: 'timeout', message: 'timed out' });
    const { getByTestId } = render(StatusBar, { props });
    await fireEvent.click(getByTestId('paste-diagnostic-chip'));
    recordPasteFailure({ reason: 'previousAppLost', message: 'target gone' });
    await vi.waitFor(() =>
      expect(getByTestId('paste-diagnostic-chip').getAttribute('aria-expanded')).toBe('false'),
    );
  });

  it('keeps the primary hint and actions available while a paste diagnostic is showing', () => {
    recordPasteFailure({ reason: 'unknown', message: 'failed' });
    const onOpenActions = vi.fn();
    const { getByTestId } = render(StatusBar, { props: { ...props, onOpenActions } });
    expect(getByTestId('status-confirm-hint')).toBeTruthy();
    expect(getByTestId('status-open-actions')).toBeTruthy();
  });

  it('folds an accessibilityMissing failure into the accessibility chip (no second chip)', () => {
    // The accessibility chip already explains + fixes this case, so the paste
    // diagnostic must defer rather than stack a redundant second chip.
    seedAccessibility({ kind: 'accessibility', state: 'notDetermined' });
    recordPasteFailure({ reason: 'accessibilityMissing', message: 'grant required' });
    const { queryByTestId, getByRole } = render(StatusBar, { props });
    expect(queryByTestId('paste-diagnostic-chip')).toBeNull();
    expect(getByRole('button', { name: /allow it in System Settings/ })).toBeTruthy();
  });
});

describe('StatusBar capture-skip notice', () => {
  const props = { entryCount: 5, loading: false, errorMessage: undefined };

  it('shows the OTP-specific hint when the reasons include a one-time-code match', () => {
    recordCaptureSkip({
      kind: 'secret_redacted_dropped',
      reasons: ['one_time_password_pattern'],
    });
    const { getByTestId } = render(StatusBar, { props });
    const chip = getByTestId('capture-skip-chip');
    expect(chip.getAttribute('data-kind')).toBe('secret_redacted_dropped');
    expect(chip.getAttribute('title')).toMatch(/one-time code/);
  });

  it('shows the generic secret hint for a blocked capture', () => {
    recordCaptureSkip({ kind: 'secret_blocked', reasons: [] });
    const { getByTestId } = render(StatusBar, { props });
    const chip = getByTestId('capture-skip-chip');
    expect(chip.getAttribute('data-kind')).toBe('secret_blocked');
    expect(chip.getAttribute('title')).toMatch(/classified as a secret/);
  });

  it('names the password-manager extension when its copy was skipped', () => {
    recordCaptureSkip({ kind: 'password_manager_extension', reasons: [] });
    const { getByTestId } = render(StatusBar, { props });
    const chip = getByTestId('capture-skip-chip');
    expect(chip.getAttribute('data-kind')).toBe('password_manager_extension');
    expect(chip.getAttribute('title')).toMatch(/password manager browser extension/);
  });

  it('expands the notice without dismissing it and offers privacy settings', async () => {
    recordCaptureSkip({ kind: 'secret_blocked', reasons: [] });
    const { getByTestId, getByText, getByRole } = render(StatusBar, { props });
    await fireEvent.click(getByTestId('capture-skip-chip'));
    expect(captureSkippedState.notice?.kind).toBe('secret_blocked');
    expect(getByTestId('capture-skip-chip').getAttribute('aria-expanded')).toBe('true');
    expect(getByText(/last copy was classified as a secret/)).toBeTruthy();
    await fireEvent.click(getByRole('button', { name: 'Privacy' }));
    expect(openSettingsWindow).toHaveBeenCalledWith('privacy');
  });

  it('dismisses a capture notice only through its explicit dismiss control', async () => {
    recordCaptureSkip({ kind: 'secret_blocked', reasons: [] });
    const { getByRole, queryByTestId } = render(StatusBar, { props });
    await fireEvent.click(getByRole('button', { name: /Dismiss:.*Copy not saved/ }));
    expect(captureSkippedState.notice).toBeNull();
    expect(queryByTestId('capture-skip-chip')).toBeNull();
  });

  it('defers to a genuine paste-failure chip (privacy notice is lower priority)', () => {
    recordPasteFailure({ reason: 'timeout', message: 'timed out' });
    recordCaptureSkip({ kind: 'secret_blocked', reasons: [] });
    const { getByTestId, queryByTestId } = render(StatusBar, { props });
    expect(getByTestId('paste-diagnostic-chip')).toBeTruthy();
    expect(queryByTestId('capture-skip-chip')).toBeNull();
  });
});
