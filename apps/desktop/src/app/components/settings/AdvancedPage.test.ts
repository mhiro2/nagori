import { cleanup, fireEvent, render, waitFor } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';

vi.mock('../../lib/tauri', async () =>
  (await import('../../test-helpers/moduleMocks')).tauriMock(),
);
vi.mock('../../lib/commands', async () =>
  (await import('../../test-helpers/moduleMocks')).commandsMock(),
);

import { checkForUpdates, getAppVersion } from '../../lib/commands';
import { en } from '../../lib/i18n/locales/en';
import type { AppSettings } from '../../lib/types';
import AdvancedPage from './AdvancedPage.svelte';

const renderPage = (overrides: Record<string, unknown> = {}) => {
  const runUpdateCheck = vi.fn(async () => undefined);
  const view = render(AdvancedPage, {
    props: {
      settings: {
        autoUpdateCheck: false,
        updateChannel: 'stable',
        pasteDelayMs: 50,
      } as AppSettings,
      t: en,
      capabilities: null,
      capabilityRows: [],
      updateChecking: false,
      updateStatus: undefined,
      updateStatusKind: 'info' as const,
      updateReleaseVersion: undefined,
      updateReleaseOpenError: undefined,
      updateDownloadSupported: true,
      updateInstalling: false,
      updateInstallProgress: undefined,
      updateInstallError: undefined,
      debounceNumberMs: 0,
      scheduleSave: vi.fn(),
      runUpdateCheck,
      openUpdateReleasePage: vi.fn(async () => undefined),
      runInstallUpdate: vi.fn(async () => undefined),
      capabilityStatusLabel: () => '',
      capabilityDetail: () => '',
      showGrantButton: () => false,
      onGrantAccessibility: vi.fn(),
      onRecheckPermission: vi.fn(),
      ...overrides,
    },
  });
  return { ...view, runUpdateCheck };
};

describe('AdvancedPage current version', () => {
  afterEach(() => {
    cleanup();
    vi.clearAllMocks();
  });

  it('shows the running version without checking for updates', async () => {
    vi.mocked(getAppVersion).mockResolvedValueOnce('1.2.3');
    const { getByTestId } = renderPage();
    await waitFor(() => expect(getByTestId('current-version').textContent?.trim()).toBe('1.2.3'));
    expect(checkForUpdates).not.toHaveBeenCalled();
  });

  it('keeps the running version apart from the one on offer', async () => {
    vi.mocked(getAppVersion).mockResolvedValueOnce('1.2.3');
    const { getByTestId, getByText } = renderPage({
      updateStatus: 'Update available: 1.3.0',
      updateReleaseVersion: '1.3.0',
    });
    await waitFor(() => expect(getByTestId('current-version').textContent?.trim()).toBe('1.2.3'));
    expect(getByText('Update available: 1.3.0')).toBeTruthy();
  });

  it('leaves update checks usable when the version cannot be read', async () => {
    vi.mocked(getAppVersion).mockRejectedValueOnce(new Error('no version'));
    const { getByTestId, getByRole, runUpdateCheck } = renderPage();
    await waitFor(() =>
      expect(getByTestId('current-version').textContent?.trim()).toBe(
        en.settings.updates.currentVersionUnavailable,
      ),
    );
    await fireEvent.click(getByRole('button', { name: en.settings.updates.checkNow }));
    expect(runUpdateCheck).toHaveBeenCalledTimes(1);
  });
});
