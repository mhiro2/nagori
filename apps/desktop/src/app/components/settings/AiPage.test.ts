import { cleanup, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../../lib/tauri', async () =>
  (await import('../../test-helpers/moduleMocks')).tauriMock(),
);

vi.mock('../../lib/commands', async () =>
  (await import('../../test-helpers/moduleMocks')).commandsMock(),
);

import { getAiAvailability } from '../../lib/commands';
import { en } from '../../lib/i18n/locales/en';
import type { AiAvailability, AiSettings, AppSettings } from '../../lib/types';
import AiPage from './AiPage.svelte';

const aiSettings = (overrides: Partial<AiSettings> = {}): AiSettings => ({
  enabled: true,
  allowedActions: [],
  allowStreaming: true,
  requestTimeoutMs: 30000,
  semanticIndexEnabled: false,
  semanticIndexAcPowerOnly: true,
  imageTextIndexEnabled: false,
  ...overrides,
});

// The tab reads only `settings.ai`; the rest of the DTO is irrelevant here.
const settingsWith = (ai: AiSettings): AppSettings => ({ ai }) as unknown as AppSettings;

const availability = (overallStatus: AiAvailability['overallStatus']): AiAvailability => ({
  overallStatus,
  actions: [],
});

const renderTab = (ai: AiSettings, savedRevision = 0) =>
  render(AiPage, {
    props: { settings: settingsWith(ai), t: en, scheduleSave: vi.fn(), savedRevision },
  });

const statusText = (): string => screen.getByTestId('ai-status').textContent?.trim() ?? '';

describe('AiPage status line', () => {
  beforeEach(() => {
    vi.mocked(getAiAvailability).mockReset();
  });
  afterEach(() => {
    cleanup();
  });

  it('reads Off without probing while the AI switch is off', () => {
    renderTab(aiSettings({ enabled: false }));
    expect(statusText()).toBe(en.settings.ai.statusDisabled);
    expect(getAiAvailability).not.toHaveBeenCalled();
  });

  it('shows Checking until the probe answers, then the probed state', async () => {
    const probe = Promise.withResolvers<AiAvailability>();
    vi.mocked(getAiAvailability).mockReturnValue(probe.promise);
    renderTab(aiSettings());
    expect(statusText()).toBe(en.settings.ai.statusChecking);
    probe.resolve(availability('available'));
    await waitFor(() => expect(statusText()).toBe(en.settings.ai.statusAvailable));
  });

  it('says the state is unknown when the probe fails', async () => {
    vi.mocked(getAiAvailability).mockRejectedValue(new Error('ipc down'));
    renderTab(aiSettings());
    await waitFor(() => expect(statusText()).toBe(en.settings.ai.statusUnknown));
  });

  it('does not report a probe of the previous settings as off', async () => {
    // The switch was just turned on and its save has not landed: the stored
    // settings still say AI is off.
    vi.mocked(getAiAvailability).mockResolvedValue(availability('disabled'));
    renderTab(aiSettings());
    await waitFor(() => expect(getAiAvailability).toHaveBeenCalledTimes(1));
    expect(statusText()).toBe(en.settings.ai.statusChecking);
  });
});
