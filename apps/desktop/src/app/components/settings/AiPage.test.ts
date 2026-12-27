import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../../lib/tauri', async () =>
  (await import('../../test-helpers/moduleMocks')).tauriMock(),
);

vi.mock('../../lib/commands', async () =>
  (await import('../../test-helpers/moduleMocks')).commandsMock(),
);

import { getAiAvailability, getSemanticIndexStatus } from '../../lib/commands';
import { en } from '../../lib/i18n/locales/en';
import type {
  AiActionAvailability,
  AiAvailability,
  AiSettings,
  AppSettings,
  PlatformCapabilities,
  SemanticIndexStatus,
} from '../../lib/types';
import { capabilitiesState } from '../../stores/capabilities.svelte';
import { settingsState } from '../../stores/settings.svelte';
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

const action = (
  id: AiActionAvailability['action'],
  status: AiActionAvailability['status'],
  remediation?: string,
): AiActionAvailability => ({
  action: id,
  status,
  available: status === 'available',
  ...(remediation === undefined ? {} : { remediation }),
});

const availability = (...actions: AiActionAvailability[]): AiAvailability => ({
  overallStatus: actions.some((entry) => entry.available) ? 'available' : 'unavailable',
  actions,
});

const renderTab = (ai: AiSettings, savedRevision = 0) =>
  render(AiPage, {
    props: { settings: settingsWith(ai), t: en, scheduleSave: vi.fn(), savedRevision },
  });

const statusText = (id: 'text' | 'translate'): string =>
  screen.getByTestId(`ai-status-${id}`).textContent?.trim() ?? '';

const status = (state: SemanticIndexStatus['state']): SemanticIndexStatus => ({
  state,
  indexed: 3,
  pending: 7,
  total: 10,
});

// The text the control labelled `label` points at with `aria-describedby`.
const describedBy = (label: string): string | undefined => {
  const id = screen.getByLabelText(label).getAttribute('aria-describedby') ?? '';
  return document.querySelector(`#${CSS.escape(id)}`)?.textContent?.trim();
};

const ai = en.settings.ai;

describe('AiPage action states', () => {
  beforeEach(() => {
    vi.mocked(getAiAvailability).mockReset();
  });
  afterEach(() => {
    cleanup();
  });

  it('shows only the switch, without probing, while AI is off', () => {
    renderTab(aiSettings({ enabled: false }));
    expect(screen.getByLabelText(ai.enabled)).toBeTruthy();
    expect(screen.queryByTestId('ai-status-text')).toBeNull();
    expect(screen.queryByTestId('ai-status-translate')).toBeNull();
    expect(getAiAvailability).not.toHaveBeenCalled();
  });

  it('folds how data is handled and the settings few people change', () => {
    vi.mocked(getAiAvailability).mockResolvedValue(availability());
    renderTab(aiSettings());
    for (const text of [ai.dataHandling.items[1] ?? '', ai.allowStreaming]) {
      expect(screen.getByText(text).closest('details')?.open).toBe(false);
    }
  });

  it('shows Checking until the probe answers, then each action on its own', async () => {
    const probe = Promise.withResolvers<AiAvailability>();
    vi.mocked(getAiAvailability).mockReturnValue(probe.promise);
    renderTab(aiSettings());
    expect(statusText('text')).toBe(ai.statusChecking);
    expect(statusText('translate')).toBe(ai.statusChecking);
    probe.resolve(
      availability(
        action('Summarize', 'os_unavailable', 'ai.unavailable.apple_intelligence_not_enabled'),
        action('Translate', 'available'),
      ),
    );
    // Which languages are on the Mac is not known, so never "available".
    await waitFor(() => expect(statusText('translate')).toBe(ai.statusSupported));
    expect(statusText('text')).toBe(ai.statusNeedsSetup);
    // What is missing is said only where something is.
    expect(screen.getByText(ai.textActionsHelp)).toBeTruthy();
  });

  it('tells a Mac that cannot run the model from one still to be set up', async () => {
    vi.mocked(getAiAvailability).mockResolvedValue(
      availability(action('Summarize', 'os_unavailable', 'ai.unavailable.device_not_eligible')),
    );
    renderTab(aiSettings());
    await waitFor(() => expect(statusText('text')).toBe(ai.statusUnsupported));
    expect(
      screen.getByText(en.actionMenu.aiRemediation['ai.unavailable.device_not_eligible'] ?? ''),
    ).toBeTruthy();
  });

  it('tells an action the settings leave out from one that is ready', async () => {
    vi.mocked(getAiAvailability).mockResolvedValue(
      availability(
        action('Summarize', 'disabled_by_settings'),
        action('Rewrite', 'available'),
        action('Translate', 'disabled_by_settings'),
      ),
    );
    renderTab(aiSettings({ allowedActions: ['Rewrite'] }));
    await waitFor(() => expect(statusText('text')).toBe(ai.statusAvailable));
    expect(statusText('translate')).toBe(ai.statusDisabled);
  });

  it('says the state is unknown when the probe fails', async () => {
    vi.mocked(getAiAvailability).mockRejectedValue(new Error('ipc down'));
    renderTab(aiSettings());
    await waitFor(() => expect(statusText('text')).toBe(ai.statusUnknown));
  });

  it('does not report a probe of the previous settings as off', async () => {
    // The switch was just turned on and its save has not landed: the stored
    // settings still say AI is off.
    vi.mocked(getAiAvailability).mockResolvedValue(
      availability(action('Summarize', 'disabled_by_settings')),
    );
    renderTab(aiSettings());
    await waitFor(() => expect(getAiAvailability).toHaveBeenCalledTimes(1));
    expect(statusText('text')).toBe(ai.statusChecking);
  });

  it('asks again when the window is returned to, and drops the older answer', async () => {
    const first = Promise.withResolvers<AiAvailability>();
    vi.mocked(getAiAvailability).mockReturnValueOnce(first.promise);
    renderTab(aiSettings());
    vi.mocked(getAiAvailability).mockResolvedValue(availability(action('Summarize', 'available')));
    await fireEvent.focus(window);
    await waitFor(() => expect(statusText('text')).toBe(ai.statusAvailable));
    first.resolve(availability(action('Summarize', 'os_unavailable')));
    await first.promise;
    await Promise.resolve();
    expect(statusText('text')).toBe(ai.statusAvailable);
  });
});

const usage = (): string => screen.getByTestId('ai-usage').textContent ?? '';
const bind = (hotkeys: AppSettings['paletteHotkeys'], platform: string): void => {
  settingsState.settings = { paletteHotkeys: hotkeys } as AppSettings;
  capabilitiesState.capabilities = { platform } as PlatformCapabilities;
};

describe('AiPage how to use', () => {
  afterEach(() => {
    cleanup();
    settingsState.settings = undefined;
    capabilitiesState.capabilities = undefined;
  });

  it('names the shortcut as it is bound on this platform', () => {
    bind({}, 'macos');
    renderTab(aiSettings({ enabled: false }));
    expect(usage()).toContain('⌘K');
    cleanup();
    bind({ 'open-actions': 'CmdOrCtrl+Shift+J' }, 'windows');
    renderTab(aiSettings({ enabled: false }));
    expect(usage()).toContain('Ctrl+Shift+J');
    expect(usage()).not.toContain('⌘');
  });

  it('points at the context menu when no shortcut opens the actions', () => {
    // Taken by another action, which leaves this one without a chord.
    bind({ 'open-preview': 'CmdOrCtrl+K' }, 'macos');
    renderTab(aiSettings({ enabled: false }));
    expect(usage()).toContain(ai.usage.openByMenu(en.contextMenu.actions));
  });
});

describe('AiPage index for search by meaning', () => {
  afterEach(() => {
    cleanup();
  });

  it('is folded away and says that search does not use it', () => {
    renderTab(aiSettings({ enabled: false }));
    expect(screen.getByTestId<HTMLDetailsElement>('ai-advanced').open).toBe(false);
    expect(describedBy(ai.semanticIndex)).toBe(ai.semanticIndexHelp);
    expect(screen.queryByText(ai.semanticIndexRebuild)).toBeNull();
  });

  it.each([
    ['paused', ai.semanticIndexStatePaused],
    ['unavailable', ai.semanticIndexStateUnavailable],
    ['disabled', ai.statusChecking],
  ] as const)('reads %s apart from the other reasons nothing is built', async (state, label) => {
    vi.mocked(getSemanticIndexStatus).mockResolvedValue(status(state));
    renderTab(aiSettings({ enabled: false, semanticIndexEnabled: true }));
    await waitFor(() =>
      expect(screen.getByTestId('semantic-index-status').textContent).toContain(
        `${label} (3 / 10)`,
      ),
    );
  });

  it('says so when its state cannot be read', async () => {
    vi.mocked(getSemanticIndexStatus).mockRejectedValue(new Error('storage'));
    renderTab(aiSettings({ enabled: false, semanticIndexEnabled: true }));
    await waitFor(() =>
      expect(screen.getByTestId('semantic-index-status').textContent).toContain(ai.statusUnknown),
    );
  });
});
