import { cleanup, fireEvent, render } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../../lib/tauri', async () =>
  (await import('../../test-helpers/moduleMocks')).tauriMock(),
);
vi.mock('../../lib/commands', async () =>
  (await import('../../test-helpers/moduleMocks')).commandsMock(),
);

import { getPermissions, getSettings } from '../../lib/commands';
import { en } from '../../lib/i18n/locales/en';
import type { AppSettings, PlatformCapabilities } from '../../lib/types';
import { settingsState } from '../../stores/settings.svelte';
import GeneralPage from './GeneralPage.svelte';

const settings = (overrides: Partial<AppSettings> = {}): AppSettings =>
  ({
    globalHotkey: 'Cmd+Shift+V',
    captureEnabled: true,
    captureKinds: ['text'],
    autoPasteEnabled: true,
    pasteFormatDefault: 'preserve',
    autoLaunch: false,
    showInMenuBar: true,
    onboarding: {
      accessibilityPromptedAt: '2024-01-01T00:00:00Z',
      accessibilityFirstGrantedAt: null,
      completedAt: '2024-01-01T00:00:00Z',
    },
    ...overrides,
  }) as AppSettings;

const macos = {
  platform: 'macos',
  autoPaste: { status: 'requiresPermission', permission: 'accessibility', message: '' },
  globalHotkey: { status: 'available' },
} as unknown as PlatformCapabilities;

const windows = {
  platform: 'windows',
  autoPaste: { status: 'available' },
  globalHotkey: { status: 'available' },
} as unknown as PlatformCapabilities;

const linuxWayland = {
  platform: 'linuxWayland',
  autoPaste: { status: 'requiresExternalTool', tool: 'wtype' },
  globalHotkey: { status: 'unsupported', reason: '' },
} as unknown as PlatformCapabilities;

const renderPage = (
  props: { settings?: AppSettings; capabilities?: PlatformCapabilities } = {},
) => {
  const onGrant = vi.fn();
  const view = render(GeneralPage, {
    props: {
      settings: props.settings ?? settings(),
      capabilities: props.capabilities ?? macos,
      paletteHotkeyFailed: false,
      debounceNumberMs: 0,
      t: en,
      scheduleSave: vi.fn(),
      onGrantAccessibility: onGrant,
    },
  });
  return { ...view, onGrant };
};

describe('GeneralPage', () => {
  beforeEach(() => {
    settingsState.permissions = [];
    settingsState.permissionsErrorMessage = undefined;
  });

  afterEach(() => {
    cleanup();
  });

  it('puts recording, auto-paste and paste format first', () => {
    const { container } = renderPage();
    const labels = Array.from(container.querySelectorAll('.settings-row .label')).map(
      (el) => el.textContent,
    );
    expect(labels.slice(0, 3)).toEqual([
      en.settings.capture.enabled,
      en.settings.capture.autoPaste,
      en.settings.capture.pasteFormatDefault,
    ]);
  });

  it('says auto-paste needs the permission and offers Allow… while it is on and not granted', async () => {
    settingsState.permissions = [{ kind: 'accessibility', state: 'denied' }];
    const { getByTestId, getByText, onGrant } = renderPage();
    expect(getByText(en.settings.general.autoPastePermissionNeeded)).toBeTruthy();
    await fireEvent.click(getByTestId('auto-paste-permission'));
    expect(onGrant).toHaveBeenCalledOnce();
  });

  it('describes what auto-paste does once the permission is granted', () => {
    settingsState.permissions = [{ kind: 'accessibility', state: 'granted' }];
    const { queryByTestId, getByText } = renderPage();
    expect(getByText(en.settings.capture.autoPasteHelp)).toBeTruthy();
    expect(queryByTestId('auto-paste-permission')).toBeNull();
  });

  it('says auto-paste works in the chosen apps only and offers to change them', async () => {
    settingsState.permissions = [{ kind: 'accessibility', state: 'limited' }];
    const { getByTestId, getByText, queryByTestId, onGrant } = renderPage();
    expect(getByText(en.settings.general.autoPasteLimited)).toBeTruthy();
    expect(queryByTestId('auto-paste-permission')).toBeNull();
    await fireEvent.click(getByTestId('auto-paste-change-apps'));
    expect(onGrant).toHaveBeenCalledOnce();
  });

  it('does not nag about the permission while auto-paste is off', () => {
    settingsState.permissions = [{ kind: 'accessibility', state: 'denied' }];
    const { queryByTestId } = renderPage({ settings: settings({ autoPasteEnabled: false }) });
    expect(queryByTestId('auto-paste-permission')).toBeNull();
  });

  it('shows a failed re-check instead of the stale snapshot the store kept', () => {
    // The store keeps the previous permissions when a later probe fails, so
    // an old "denied" is still there alongside the error.
    settingsState.permissions = [{ kind: 'accessibility', state: 'denied' }];
    settingsState.permissionsErrorMessage = 'probe failed';
    const { queryByTestId, getByTestId, getByText } = renderPage();
    expect(getByText(en.settings.general.autoPastePermissionUnknown)).toBeTruthy();
    expect(getByTestId('auto-paste-permission-unknown')).toBeTruthy();
    expect(queryByTestId('auto-paste-permission')).toBeNull();
  });

  it('treats a timed-out macOS probe as unknown, not missing', () => {
    settingsState.permissions = [
      { kind: 'accessibility', state: 'denied', reasonCode: 'probe_timed_out' },
    ];
    const { getByText, queryByTestId } = renderPage();
    expect(getByText(en.settings.general.autoPastePermissionUnknown)).toBeTruthy();
    expect(queryByTestId('auto-paste-permission')).toBeNull();
  });

  it('says nothing about permissions where auto-paste needs none', () => {
    settingsState.permissions = [{ kind: 'accessibility', state: 'denied' }];
    const { queryByTestId } = renderPage({ capabilities: windows });
    expect(queryByTestId('auto-paste-permission')).toBeNull();
    expect(queryByTestId('auto-paste-permission-unknown')).toBeNull();
  });

  it('explains the wtype helper on Linux instead of asking for a permission', async () => {
    settingsState.permissions = [
      { kind: 'accessibility', state: 'denied', reasonCode: 'accessibility_wtype_missing' },
    ];
    const { getByText, getByTestId, queryByTestId, onGrant } = renderPage({
      capabilities: linuxWayland,
    });
    expect(getByText(en.settings.general.autoPasteToolNeeded)).toBeTruthy();
    // No macOS grant: the only action is checking again after installing.
    expect(queryByTestId('auto-paste-permission')).toBeNull();
    // "Check again" re-reads settings and permissions: wtype is found now.
    vi.mocked(getSettings).mockResolvedValueOnce(settings());
    vi.mocked(getPermissions).mockResolvedValueOnce([{ kind: 'accessibility', state: 'granted' }]);
    await fireEvent.click(getByTestId('auto-paste-tool-recheck'));
    await vi.waitFor(() => expect(queryByTestId('auto-paste-tool-recheck')).toBeNull());
    expect(onGrant).not.toHaveBeenCalled();
  });

  it('says nothing on Linux once wtype is found', () => {
    settingsState.permissions = [{ kind: 'accessibility', state: 'granted' }];
    const { getByText, queryByTestId } = renderPage({ capabilities: linuxWayland });
    expect(getByText(en.settings.capture.autoPasteHelp)).toBeTruthy();
    expect(queryByTestId('auto-paste-tool-recheck')).toBeNull();
  });

  it('treats a timed-out wtype probe as unknown, not missing', () => {
    settingsState.permissions = [
      { kind: 'accessibility', state: 'denied', reasonCode: 'probe_timed_out' },
    ];
    const { getByText, queryByText } = renderPage({ capabilities: linuxWayland });
    expect(getByText(en.settings.general.autoPastePermissionUnknown)).toBeTruthy();
    expect(queryByText(en.settings.general.autoPasteToolNeeded)).toBeNull();
  });

  it('does not mention wtype on Linux while auto-paste is off', () => {
    settingsState.permissions = [{ kind: 'accessibility', state: 'denied' }];
    const { queryByText } = renderPage({
      settings: settings({ autoPasteEnabled: false }),
      capabilities: linuxWayland,
    });
    expect(queryByText(en.settings.general.autoPasteToolNeeded)).toBeNull();
  });

  it('names the tray the menu bar on macOS', () => {
    const mac = renderPage();
    expect(mac.getByLabelText(en.settings.integration.menuBarMacos)).toBeTruthy();
    cleanup();
    const win = renderPage({ capabilities: windows });
    expect(win.getByLabelText(en.settings.integration.menuBar)).toBeTruthy();
  });

  it('keeps the menu-bar switch on and explains why when no shortcut can open the palette', () => {
    const { getByLabelText, getByTestId } = renderPage({
      settings: settings({ globalHotkey: '' }),
    });
    const toggle = getByLabelText(en.settings.integration.menuBarMacos) as HTMLInputElement;
    expect(toggle.disabled).toBe(true);
    const reason = getByTestId('menu-bar-required');
    expect(toggle.getAttribute('aria-describedby')).toBe(reason.id);
  });
});
