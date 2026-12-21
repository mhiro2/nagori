import { cleanup, fireEvent, render, waitFor } from '@testing-library/svelte';
import { tick } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../lib/tauri', async () => (await import('../test-helpers/moduleMocks')).tauriMock());

vi.mock('../lib/commands', async () => {
  const { commandsMock } = await import('../test-helpers/moduleMocks');
  return commandsMock({ passwordManagerPreset: vi.fn(async () => []) });
});

// `onMount` reaches into `@tauri-apps/api/event` to subscribe to hotkey
// failures. The runtime is unavailable in jsdom, so stub the dynamic import.
vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(async () => () => {}),
}));

import {
  checkForUpdates,
  cliInstallStatus,
  getCapabilities,
  getPermissions,
  getSettings,
  installCli,
  installUpdate,
  openPermissionsWindow,
  openReleasePage,
  paletteShortcutBound,
  passwordManagerPreset,
  updateSettings,
} from '../lib/commands';
import { en } from '../lib/i18n/locales/en';
import { isTauri, subscribe } from '../lib/tauri';
import type {
  AppDenyRule,
  AppSettings,
  CliInstallStatus,
  PermissionStatus,
  PlatformCapabilities,
  UpdateProgress,
} from '../lib/types';
import { setHotkeyFailure } from '../stores/hotkeyFailure.svelte';
import { settingsState } from '../stores/settings.svelte';
import SettingsView from './SettingsView.svelte';

const baseSettings = (): AppSettings => ({
  globalHotkey: 'Cmd+Shift+V',
  historyRetentionCount: 1000,
  historyRetentionDays: null,
  captureKinds: ['text', 'url', 'code', 'image', 'fileList', 'richText', 'unknown'],
  maxTotalBytes: null,
  captureEnabled: true,
  autoPasteEnabled: true,
  pasteFormatDefault: 'preserve',
  pasteDelayMs: 50,
  // Use an empty list so the "Block password managers" toggle starts
  // OFF and the patterns textarea starts blank — keeps the per-test
  // typing assertions focused on the exact value the test wrote, not
  // the bundled preset that would otherwise round-trip alongside it.
  appDenylist: [] as AppDenyRule[],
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
    // Post-onboarding fixture: a non-null `completedAt` opts the user out
    // of the first-launch Setup-tab heuristic, so these tests land on the
    // General pane where their controls live.
    completedAt: '2024-01-01T00:00:00Z',
  },
});

// Capability fixtures mirror what `nagori-platform-{macos,windows,linux}`
// emit from their `capabilities()` adapter. They're not aiming for an
// exhaustive enumeration — just the shape of each status variant so the
// Advanced tab's row + badge renderer is locked down per platform. If
// the backend matrix shifts (e.g. Linux gains in-process global hotkey
// support), bump the fixture and the test will catch any UI drift.
const macosCapabilities = (): PlatformCapabilities => ({
  platform: 'macos',
  tier: 'supported',
  captureText: { status: 'available' },
  captureImage: { status: 'available' },
  captureFiles: { status: 'available' },
  writeText: { status: 'available' },
  writeImage: { status: 'available' },
  clipboardMultiRepresentationWrite: { status: 'available' },
  autoPaste: {
    status: 'requiresPermission',
    permission: 'accessibility',
    message: 'Grant Accessibility access in System Settings.',
  },
  globalHotkey: { status: 'available' },
  frontmostApp: { status: 'available' },
  permissionsUi: { status: 'available' },
  updateCheck: { status: 'available' },
  previewQuickLook: { status: 'available' },
  aiActions: { status: 'available' },
  imageTextRecognition: { status: 'unsupported', reason: 'n/a' },
});

const windowsCapabilities = (): PlatformCapabilities => ({
  platform: 'windows',
  tier: 'supported',
  captureText: { status: 'available' },
  captureImage: { status: 'available' },
  captureFiles: { status: 'available' },
  writeText: { status: 'available' },
  writeImage: { status: 'available' },
  // Windows publishes CF_UNICODETEXT + CF_HTML + RTF + CF_DIBV5 + the
  // registered "PNG" companion + CF_HDROP in one transaction (see
  // `crates/nagori-platform-windows/src/capability.rs`), so Preserve
  // copy-back keeps every captured representation alive — multi-rep is
  // Available, not Unsupported.
  clipboardMultiRepresentationWrite: { status: 'available' },
  autoPaste: { status: 'available' },
  globalHotkey: { status: 'available' },
  frontmostApp: { status: 'available' },
  permissionsUi: {
    status: 'unsupported',
    reason:
      'Windows does not gate clipboard / input synthesis behind a user-managed permission UI; the doctor probe is a no-op.',
  },
  updateCheck: { status: 'available' },
  previewQuickLook: {
    status: 'unsupported',
    reason:
      "Windows has no OS-provided Quick-Look-equivalent overlay; the palette's preview shortcut is disabled.",
  },
  aiActions: {
    status: 'unsupported',
    reason: 'no model-backed AI backend is wired for this platform yet',
  },
  imageTextRecognition: {
    status: 'unsupported',
    reason: 'on-device text recognition in images is not available on this platform yet',
  },
});

const linuxWaylandCapabilities = (): PlatformCapabilities => ({
  platform: 'linuxWayland',
  tier: 'experimental',
  captureText: { status: 'available' },
  captureImage: { status: 'available' },
  captureFiles: { status: 'available' },
  writeText: { status: 'available' },
  writeImage: { status: 'available' },
  clipboardMultiRepresentationWrite: { status: 'available' },
  // Off by default: Wayland cannot confirm which surface receives the
  // synthesised Ctrl+V. The row flips to `requiresExternalTool` (wtype)
  // only when the process opted in with NAGORI_LINUX_AUTO_PASTE=1.
  autoPaste: {
    status: 'unsupported',
    reason:
      'auto-paste is off by default on Linux Wayland: the compositor cannot confirm which window will receive the synthesised Ctrl+V. Set NAGORI_LINUX_AUTO_PASTE=1 to opt in.',
  },
  globalHotkey: {
    status: 'unsupported',
    reason: 'tauri-plugin-global-shortcut is X11-only; pure Wayland sessions fail to register.',
  },
  frontmostApp: {
    status: 'unsupported',
    reason: 'Wayland refuses to expose a portable foreground-surface query.',
  },
  permissionsUi: {
    status: 'unsupported',
    reason:
      'Wayland sessions do not gate clipboard / input synthesis behind a user-managed permission UI; the doctor probe is a no-op.',
  },
  updateCheck: { status: 'available' },
  previewQuickLook: {
    status: 'unsupported',
    reason:
      "Linux Wayland has no DE-agnostic Quick-Look-equivalent overlay; the palette's preview shortcut is disabled.",
  },
  aiActions: {
    status: 'unsupported',
    reason: 'no model-backed AI backend is wired for this platform yet',
  },
  imageTextRecognition: {
    status: 'unsupported',
    reason: 'on-device text recognition in images is not available on this platform yet',
  },
});

beforeEach(() => {
  vi.mocked(isTauri).mockReturnValue(true);
  vi.mocked(getSettings).mockResolvedValue(baseSettings());
  // Default permissions response: empty array means `accessibilityGranted()`
  // returns false, preserving the "Needs permission" status on the
  // Auto-paste capability row for tests that don't opt in to granted state.
  vi.mocked(getPermissions).mockResolvedValue([]);
  // `settingsState` is a module-level Svelte store, so its `permissions`
  // array survives across tests. Reset it here so a previous granted-state
  // fixture cannot leak into a subsequent test that mounts before its own
  // `refreshSettings()` round-trip resolves.
  settingsState.permissions = [];
  // Default capabilities response so the existing test suite — which
  // already exercises the Advanced tab — has a deterministic stub. The
  // platform-specific tests below override this per-case.
  vi.mocked(getCapabilities).mockResolvedValue(macosCapabilities());
  vi.mocked(paletteShortcutBound).mockResolvedValue(true);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  setHotkeyFailure(undefined);
  settingsState.permissionsErrorMessage = undefined;
});

// Route the `subscribe` mock so a test can fire a `nagori://settings_changed`
// event into the SettingsView listener. The Settings view now only
// subscribes to `settings_changed`; hotkey-failure subscription lives at
// the App level (see `App.test.ts`), driven through the shared
// `hotkeyFailureState` store this view derives `hotkeyError` from.
// The exclusion lists fold to a summary; open both editors so their
// textareas are in the DOM.
const openExclusionEditors = async (container: HTMLElement): Promise<void> => {
  const folded = container.querySelectorAll<HTMLButtonElement>(
    '[data-testid$="-denylist-row"] button[aria-expanded="false"]',
  );
  await Promise.all(Array.from(folded, (button) => fireEvent.click(button)));
};

// The Advanced tab's paste-delay field, a debounced number input.
const pasteDelayField = (container: HTMLElement): HTMLInputElement =>
  container.querySelector('input[type="number"]') as HTMLInputElement;

const captureSettingsChangedHandler = (): {
  fire: (snapshot: AppSettings) => void;
} => {
  const slot: { handler?: (payload: AppSettings) => void } = {};
  vi.mocked(subscribe).mockImplementation((event, handler) => {
    if (event === 'nagori://settings_changed') {
      slot.handler = handler;
    }
    return () => {};
  });
  return {
    fire: (snapshot) => {
      if (!slot.handler) throw new Error('settings_changed handler not registered');
      slot.handler(snapshot);
    },
  };
};

const openAdvancedTab = async (capabilities: PlatformCapabilities) => {
  vi.mocked(getCapabilities).mockResolvedValue(capabilities);
  const view = render(SettingsView);
  const advanced = await view.findByRole('tab', { name: 'Advanced' });
  await fireEvent.click(advanced);
  // Wait for the capability table to mount — `getCapabilities` is
  // resolved off the main render path, so the fieldset only appears
  // once the promise settles.
  await view.findByText('Platform capabilities');
  return view;
};

describe('SettingsView', () => {
  it('loads settings on mount and hydrates the form fields', async () => {
    const { findByRole, container } = render(SettingsView);

    // Wait for the form to render — proxied for "hydration complete" by
    // the appearance of the Back-to-palette button.
    await findByRole('button', { name: 'Back to palette' });
    expect(getSettings).toHaveBeenCalled();
    // The hotkey input on the Shortcuts page reflects the loaded settings.
    await fireEvent.click(await findByRole('tab', { name: 'Shortcuts' }));
    // Rendered as a record-style button showing the OS-formatted accelerator
    // (⌘⇧V on macOS) rather than the raw `Cmd+Shift+V` wire format.
    const hotkeyButton = container.querySelector('.hotkey-input .display') as HTMLButtonElement;
    expect(hotkeyButton.textContent?.trim()).toBe('⇧⌘V');

    // Switching to Privacy reveals the patterns textarea hydrated from
    // the `Pattern` rules in the app-denylist payload. The fixture
    // injects a single `pattern` rule so the value is deterministic;
    // preset / source_app rules don't surface in this textarea.
    vi.mocked(getSettings).mockResolvedValueOnce({
      ...baseSettings(),
      appDenylist: [{ type: 'pattern', value: '1Password' }],
    });
    cleanup();
    const view2 = render(SettingsView);
    await view2.findByRole('button', { name: 'Back to palette' });
    const privacyTab = await view2.findByRole('tab', { name: 'Privacy' });
    await fireEvent.click(privacyTab);
    // Folded, the list shows how many entries it holds.
    expect(
      view2.container.querySelector('[data-testid="app-denylist-row"]')?.textContent,
    ).toContain('1 entry');
    await openExclusionEditors(view2.container);
    await waitFor(() => {
      const textareas = view2.container.querySelectorAll('textarea');
      // First textarea on Privacy is the custom-patterns one; the
      // regex denylist is rendered immediately below it.
      expect((textareas[0] as HTMLTextAreaElement)?.value).toBe('1Password');
    });
  });

  it('switches the visible fieldset when a tab is clicked', async () => {
    const { findByRole, queryByText } = render(SettingsView);
    const privacyTab = await findByRole('tab', { name: 'Privacy' });
    await fireEvent.click(privacyTab);
    expect(queryByText('Apps to exclude')).toBeTruthy();
    expect(privacyTab.getAttribute('aria-selected')).toBe('true');
  });

  it('keeps the header and the tab bar outside the scrolling region', async () => {
    const { container, findByRole } = render(SettingsView);
    const tab = await findByRole('tab', { name: 'Privacy' });
    const body = container.querySelector<HTMLElement>('.settings .main > .body');
    expect(body).toBeTruthy();
    expect(body?.contains(tab)).toBe(false);
    expect(body?.contains(container.querySelector('.settings h1'))).toBe(false);
    expect(body?.querySelector('form')).toBeTruthy();
  });

  it('returns to the top of the scrolling region when the tab changes', async () => {
    const { container, findByRole } = render(SettingsView);
    const privacyTab = await findByRole('tab', { name: 'Privacy' });
    const body = container.querySelector<HTMLElement>('.settings .main > .body');
    if (!body) throw new Error('scrolling region missing');
    body.scrollTop = 180;
    await fireEvent.click(privacyTab);
    await waitFor(() => expect(body.scrollTop).toBe(0));
  });

  it('opens on General on first launch — the welcome lives in the permissions window', async () => {
    // A fresh profile used to land on a Setup tab. That tab is gone: the
    // first-launch welcome is the permissions window, so Settings simply
    // opens on its first page and offers no Setup page at all.
    vi.mocked(getSettings).mockResolvedValue({
      ...baseSettings(),
      onboarding: {
        accessibilityPromptedAt: null,
        accessibilityFirstGrantedAt: null,
        completedAt: null,
      },
    });
    const { findByRole, queryByRole } = render(SettingsView);
    const generalTab = await findByRole('tab', { name: 'General' });
    await waitFor(() => expect(generalTab.getAttribute('aria-selected')).toBe('true'));
    expect(queryByRole('tab', { name: 'Setup' })).toBeNull();
  });

  it('stays on General on a host with nothing to set up (Windows)', async () => {
    // Same incomplete onboarding, but Windows auto-paste just works — the
    // Setup tab (and its macOS Accessibility copy) must never render, and the
    // first-launch request must not land there. Regression guard: the
    // deferred-request resolver drops the parked Setup request once the
    // Windows capability snapshot proves the tab hidden.
    vi.mocked(getSettings).mockResolvedValue({
      ...baseSettings(),
      onboarding: {
        accessibilityPromptedAt: null,
        accessibilityFirstGrantedAt: null,
        completedAt: null,
      },
    });
    vi.mocked(getCapabilities).mockResolvedValue(windowsCapabilities());
    const { findByRole, queryByRole, queryByText } = render(SettingsView);
    const generalTab = await findByRole('tab', { name: 'General' });
    await waitFor(() => {
      expect(queryByRole('tab', { name: 'Setup' })).toBeNull();
      expect(generalTab.getAttribute('aria-selected')).toBe('true');
    });
    // AI is gated the same way on a backendless host.
    expect(queryByRole('tab', { name: 'AI' })).toBeNull();
    // The macOS "open the dialog" copy must never reach the screen.
    expect(queryByText(/open the macOS dialog/)).toBeNull();
  });

  it('auto-saves a checkbox change with no debounce', async () => {
    vi.mocked(updateSettings).mockResolvedValue();
    const { findByRole, container } = render(SettingsView);

    await findByRole('button', { name: 'Back to palette' });
    const captureCheckbox = container.querySelector('input[type="checkbox"]') as HTMLInputElement;
    expect(captureCheckbox.checked).toBe(true);
    await fireEvent.click(captureCheckbox);

    await waitFor(() => {
      expect(updateSettings).toHaveBeenCalled();
    });
    const sent = vi.mocked(updateSettings).mock.calls[0]?.[0];
    expect(sent?.captureEnabled).toBe(false);
  });

  it('coalesces a burst of number-input edits into a single update_settings call', async () => {
    // The Advanced tab's "Max bytes per entry" / "Paste delay (ms)" inputs
    // debounce on `oninput` so rapid typing doesn't fan out into one
    // round-trip per keystroke. The exact delay is an implementation
    // detail; advancing the fake clock past the upper bound (350 ms text
    // input + slack) proves the debounce fires exactly once after the
    // burst settles.
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.mocked(updateSettings).mockResolvedValue();
    const { findByRole, container } = render(SettingsView);
    const advanced = await findByRole('tab', { name: 'Advanced' });
    await fireEvent.click(advanced);

    const pasteDelay = pasteDelayField(container);
    expect(pasteDelay).toBeTruthy();

    // Three rapid edits — only the final value should reach the backend.
    await fireEvent.input(pasteDelay, { target: { value: '20' } });
    await fireEvent.input(pasteDelay, { target: { value: '30' } });
    await fireEvent.input(pasteDelay, { target: { value: '40' } });

    // Before the debounce window elapses, no save has fired.
    expect(updateSettings).not.toHaveBeenCalled();

    // Advance past the textarea-class window (covers number debounce too).
    await vi.advanceTimersByTimeAsync(600);
    await waitFor(() => {
      expect(updateSettings).toHaveBeenCalledTimes(1);
    });
    const sent = vi.mocked(updateSettings).mock.calls[0]?.[0];
    expect(sent?.pasteDelayMs).toBe(40);
  });

  it('does not save while a regex denylist entry is invalid', async () => {
    // The privacy preflight runs the same `compile_user_regex` checks
    // the daemon would; surfacing per-line inline guidance is more
    // actionable than letting the daemon round-trip a single opaque
    // `invalid_input`. When the user has only edited the broken regex
    // textarea, the snapshot we'd ship is identical to what's on disk
    // (we substitute the last valid list) and the equality check in
    // `commitSave` short-circuits the round-trip.
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.mocked(updateSettings).mockResolvedValue();
    const { findByRole, container, queryByRole } = render(SettingsView);
    const privacyTab = await findByRole('tab', { name: 'Privacy' });
    await fireEvent.click(privacyTab);

    await openExclusionEditors(container);
    const textareas = container.querySelectorAll('textarea');
    expect(textareas.length).toBeGreaterThanOrEqual(2);
    const regexTextarea = textareas[1] as HTMLTextAreaElement;
    // Unbalanced parens are the cheapest way to provoke an invalid-syntax
    // error without bumping the length cap.
    await fireEvent.input(regexTextarea, { target: { value: '(' } });

    await waitFor(() => {
      const alert = queryByRole('alert');
      expect(alert).toBeTruthy();
      expect(alert?.textContent ?? '').toMatch(/Line 1/);
      expect(alert?.textContent ?? '').toMatch(/invalid regex/i);
    });

    await vi.advanceTimersByTimeAsync(600);
    expect(updateSettings).not.toHaveBeenCalled();
  });

  it('saves other-tab edits with the last valid regex while the textarea is broken', async () => {
    // The earlier silent-skip blocked every tab's save behind a broken
    // regex line — confusing if the user toggled a checkbox on General
    // and "Saved" never showed. Now `buildSnapshotPayload` substitutes
    // the last valid regex list (here: the loaded `[]`), so unrelated
    // edits still reach disk while the user is mid-fix on Privacy.
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.mocked(updateSettings).mockResolvedValue();
    const { findByRole, container } = render(SettingsView);
    const privacyTab = await findByRole('tab', { name: 'Privacy' });
    await fireEvent.click(privacyTab);

    await openExclusionEditors(container);
    const regexTextarea = container.querySelectorAll('textarea')[1] as HTMLTextAreaElement;
    await fireEvent.input(regexTextarea, { target: { value: '(' } });
    await vi.advanceTimersByTimeAsync(600);
    expect(updateSettings).not.toHaveBeenCalled();

    const generalTab = await findByRole('tab', { name: 'General' });
    await fireEvent.click(generalTab);
    const captureCheckbox = container.querySelector('input[type="checkbox"]') as HTMLInputElement;
    expect(captureCheckbox.checked).toBe(true);
    await fireEvent.click(captureCheckbox);

    await waitFor(() => {
      expect(updateSettings).toHaveBeenCalledTimes(1);
    });
    const sent = vi.mocked(updateSettings).mock.calls[0]?.[0];
    expect(sent?.captureEnabled).toBe(false);
    // The persisted regex list is the last-valid one (the loaded `[]`),
    // not the broken `["("]` currently in the textarea.
    expect(sent?.regexDenylist).toEqual([]);
  });

  // The save/queue/retry/unmount-flush interleavings of the autosave state
  // machine are unit-tested against the controller in
  // ../lib/settingsSave.test.ts; the specs below prove the component wires
  // its form controls and lifecycle into that controller.
  it('flushes a pending debounced edit when the component unmounts', async () => {
    // The user types into a debounced field (textarea / number) then
    // navigates away (Escape -> palette) before the 350/500 ms window
    // elapses. Without the unmount flush, the in-memory edit is dropped
    // when `pendingTimer` is cleared. The webview context outlives the
    // Svelte component so a fire-and-forget `updateSettings` still
    // lands.
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.mocked(updateSettings).mockResolvedValue();
    const { findByRole, container, unmount } = render(SettingsView);
    const advanced = await findByRole('tab', { name: 'Advanced' });
    await fireEvent.click(advanced);

    const pasteDelay = pasteDelayField(container);
    await fireEvent.input(pasteDelay, { target: { value: '80' } });
    // Mid-debounce: nothing has reached the backend yet.
    expect(updateSettings).not.toHaveBeenCalled();

    unmount();
    await waitFor(() => {
      expect(updateSettings).toHaveBeenCalledTimes(1);
    });
    const sent = vi.mocked(updateSettings).mock.calls[0]?.[0];
    expect(sent?.pasteDelayMs).toBe(80);
  });

  it('flushes a textarea edit on unmount even without a blur event', async () => {
    // Textarea fields (app denylist, regex denylist) commit on
    // debounce-elapsed `oninput` because each keystroke fires. Escape ->
    // palette can tear the focused control off the DOM before the debounce
    // window closes; the unmount flush is the only thing keeping the
    // partial-but-complete edit alive. Hotkey fields used to share this
    // shape, but the record-style input commits on capture so they no
    // longer rely on the unmount path.
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.mocked(updateSettings).mockResolvedValue();
    const { findByRole, container, unmount } = render(SettingsView);
    await findByRole('button', { name: 'Back to palette' });

    // Switch to Privacy so the app-denylist textarea is mounted.
    const privacyTab = await findByRole('tab', { name: 'Privacy' });
    await fireEvent.click(privacyTab);
    await openExclusionEditors(container);
    const textarea = container.querySelector('textarea') as HTMLTextAreaElement;
    await fireEvent.input(textarea, { target: { value: 'NewApp' } });
    // Inside the debounce window — without the unmount flush this would
    // silently vanish.
    expect(updateSettings).not.toHaveBeenCalled();

    unmount();
    await waitFor(() => {
      expect(updateSettings).toHaveBeenCalledTimes(1);
    });
    const sent = vi.mocked(updateSettings).mock.calls[0]?.[0];
    expect(sent?.appDenylist).toEqual([{ type: 'pattern', value: 'NewApp' }]);
  });

  it('reloads the baseline and retries when a save hits a settings_conflict', async () => {
    // A compare-and-swap conflict means the window's revision baseline is
    // stale (e.g. a broadcast was missed during the startup attach/hydrate
    // gap). The save path must re-fetch the authoritative settings — refreshing
    // the revision and reconciling values — so the follow-up retry succeeds
    // instead of looping on the stale revision forever.
    vi.mocked(getSettings).mockResolvedValue({ ...baseSettings(), revision: 7 });
    vi.mocked(updateSettings)
      .mockRejectedValueOnce({ code: 'settings_conflict', message: 'stale', recoverable: true })
      .mockResolvedValueOnce(undefined);

    const { findByRole, container } = render(SettingsView);
    await findByRole('button', { name: 'Back to palette' });
    // Let the mount-time getSettings / refreshSettings round-trips settle so
    // the post-save reload is attributable to the conflict, not startup.
    await waitFor(() => {
      expect(getSettings).toHaveBeenCalled();
    });
    const getCallsBeforeSave = vi.mocked(getSettings).mock.calls.length;

    const captureCheckbox = container.querySelector('input[type="checkbox"]') as HTMLInputElement;
    await fireEvent.click(captureCheckbox);

    // The first dispatch conflicts; the closure re-fetches settings and the
    // controller's follow-up retry then lands the edit.
    await waitFor(() => {
      expect(updateSettings).toHaveBeenCalledTimes(2);
    });
    // The conflict triggered an extra getSettings (the baseline reload).
    expect(vi.mocked(getSettings).mock.calls.length).toBeGreaterThan(getCallsBeforeSave);
    // The user's edit survived the reload+retry.
    const retried = vi.mocked(updateSettings).mock.calls[1]?.[0];
    expect(retried?.captureEnabled).toBe(false);
  });

  it('settles to a non-error state on a conflict that reconciles to no delta', async () => {
    // When the reload after a conflict leaves no local delta (another client
    // already made the same edit, or the user reverted mid-flight), the
    // controller's follow-up dedups. The save path must treat that as handled
    // rather than re-throwing, or the UI would stay stuck on "Save failed"
    // even though settings are synchronized — and no extra IPC should fire.
    let reloaded = false;
    vi.mocked(getSettings).mockImplementation(async () =>
      reloaded
        ? { ...baseSettings(), captureEnabled: false, revision: 6 }
        : { ...baseSettings(), captureEnabled: true, revision: 5 },
    );
    vi.mocked(updateSettings).mockRejectedValueOnce({
      code: 'settings_conflict',
      message: 'stale',
      recoverable: true,
    });

    const { findByRole, container } = render(SettingsView);
    await findByRole('button', { name: 'Back to palette' });
    // From here, a reload reflects another client having already applied the
    // same capture toggle the user is about to make.
    reloaded = true;

    const captureCheckbox = container.querySelector('input[type="checkbox"]') as HTMLInputElement;
    await fireEvent.click(captureCheckbox);

    // The dispatch conflicts; the reload reconciles to the same value with no
    // delta, so the status settles to a non-error terminal state.
    await waitFor(() => {
      const status = container.querySelector('.save-status')?.getAttribute('data-status') ?? 'idle';
      expect(status).toBe('idle');
    });
    // No re-send: the deduped follow-up must not fan out a second IPC.
    expect(updateSettings).toHaveBeenCalledTimes(1);
  });

  it('resumes auto-save once the regex denylist is fixed', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.mocked(updateSettings).mockResolvedValue();
    const { findByRole, container } = render(SettingsView);
    const privacyTab = await findByRole('tab', { name: 'Privacy' });
    await fireEvent.click(privacyTab);

    await openExclusionEditors(container);
    const regexTextarea = container.querySelectorAll('textarea')[1] as HTMLTextAreaElement;
    await fireEvent.input(regexTextarea, { target: { value: '(' } });
    await vi.advanceTimersByTimeAsync(600);
    expect(updateSettings).not.toHaveBeenCalled();

    // Repair the pattern; the next debounce tick should commit it.
    await fireEvent.input(regexTextarea, { target: { value: 'foo' } });
    await vi.advanceTimersByTimeAsync(600);
    await waitFor(() => {
      expect(updateSettings).toHaveBeenCalledTimes(1);
    });
    const sent = vi.mocked(updateSettings).mock.calls[0]?.[0];
    expect(sent?.regexDenylist).toEqual(['foo']);
  });

  it('commits a captured combo as a single atomic save', async () => {
    // The record-style HotkeyInput resolves the "partial accelerator
    // leak" problem at the source — `settings.globalHotkey` only mutates
    // when a complete combo is captured, so a single save fires per
    // capture rather than per keystroke.
    vi.mocked(updateSettings).mockResolvedValue();
    const { findByRole, container } = render(SettingsView);
    await findByRole('button', { name: 'Back to palette' });
    await fireEvent.click(await findByRole('tab', { name: 'Shortcuts' }));

    const hotkeyButton = container.querySelector('.hotkey-input .display') as HTMLButtonElement;
    expect(hotkeyButton).toBeTruthy();
    await fireEvent.click(hotkeyButton);
    // Pure-modifier press while composing — no save yet.
    await fireEvent.keyDown(hotkeyButton, {
      key: 'Meta',
      code: 'MetaLeft',
      metaKey: true,
    });
    expect(updateSettings).not.toHaveBeenCalled();

    // Complete combo lands; capture commits and triggers exactly one save.
    await fireEvent.keyDown(hotkeyButton, {
      key: 'z',
      code: 'KeyZ',
      metaKey: true,
      shiftKey: true,
    });
    await waitFor(() => {
      expect(updateSettings).toHaveBeenCalledTimes(1);
    });
    const sent = vi.mocked(updateSettings).mock.calls[0]?.[0];
    expect(sent?.globalHotkey).toBe('CmdOrCtrl+Shift+Z');
  });

  it('saves a switched-off palette key as empty and shows it as off after a reload', async () => {
    vi.mocked(updateSettings).mockResolvedValue();
    const first = render(SettingsView);
    await first.findByRole('button', { name: 'Back to palette' });
    await fireEvent.click(await first.findByRole('tab', { name: 'Shortcuts' }));
    await fireEvent.click(
      await first.findByRole('button', { name: 'Disable Next item (extra key)' }),
    );
    await waitFor(() => expect(updateSettings).toHaveBeenCalledTimes(1));
    const sent = vi.mocked(updateSettings).mock.calls[0]?.[0];
    // Empty = switched off; absent would mean "use the default".
    expect(sent?.paletteHotkeys).toEqual({ 'select-next': '' });
    cleanup();

    vi.mocked(getSettings).mockResolvedValue({
      ...baseSettings(),
      paletteHotkeys: { ...sent?.paletteHotkeys },
    });
    const second = render(SettingsView);
    await second.findByRole('button', { name: 'Back to palette' });
    await fireEvent.click(await second.findByRole('tab', { name: 'Shortcuts' }));
    const row = await second.findByTestId('palette-hotkey-select-next');
    expect(row.querySelector('.display')?.textContent).toContain('Off');
    // Restoring drops the entry again.
    await fireEvent.click(
      second.getByRole('button', { name: 'Restore default for Next item (extra key)' }),
    );
    await waitFor(() => expect(updateSettings).toHaveBeenCalledTimes(2));
    expect(vi.mocked(updateSettings).mock.calls[1]?.[0]?.paletteHotkeys).toEqual({});
  });

  it('does not save a palette key that another action uses', async () => {
    vi.mocked(updateSettings).mockResolvedValue();
    const { findByRole, findByTestId } = render(SettingsView);
    await findByRole('button', { name: 'Back to palette' });
    await fireEvent.click(await findByRole('tab', { name: 'Shortcuts' }));
    const row = await findByTestId('palette-hotkey-delete');
    const display = row.querySelector('.display') as HTMLButtonElement;
    await fireEvent.click(display);
    await fireEvent.keyDown(display, { key: 'k', code: 'KeyK', metaKey: true });
    expect(row.querySelector('[role="alert"]')?.textContent).toContain('⌘K is already used by');
    expect(updateSettings).not.toHaveBeenCalled();
  });

  it('requires confirmation before switching to store_full and skips save on cancel', async () => {
    vi.mocked(updateSettings).mockResolvedValue();
    const { findByRole, getByDisplayValue, getByTestId } = render(SettingsView);
    const privacyTab = await findByRole('tab', { name: 'Privacy' });
    await fireEvent.click(privacyTab);

    const select = getByDisplayValue('Store masked (default)') as HTMLSelectElement;

    // The macOS webview answers `window.confirm` with false without showing
    // anything, so the switch must never depend on it.
    const confirmSpy = vi.spyOn(window, 'confirm').mockReturnValue(false);
    select.focus();
    await fireEvent.change(select, { target: { value: 'store_full' } });
    expect(confirmSpy).not.toHaveBeenCalled();

    const dialog = await findByRole('alertdialog', { name: 'Store secrets in plaintext?' });
    // The dropdown keeps the current value while the dialog is open, and
    // focus starts on Cancel so a reflexive Enter does not opt in.
    expect(select.value).toBe('store_redacted');
    expect(document.activeElement).toBe(getByTestId('store-full-confirm-cancel'));
    // The risk stays part of what the dialog announces, not only its body.
    const desc = document.getElementById(dialog.getAttribute('aria-describedby')!);
    expect(desc?.textContent).toContain('The database is not encrypted.');
    expect(desc?.textContent).toContain('backups');

    await fireEvent.click(getByTestId('store-full-confirm-cancel'));
    await waitFor(() => {
      expect(dialog.isConnected).toBe(false);
    });
    // Declining is the explicit "do not store secrets in plaintext" signal:
    // nothing reaches the backend.
    expect(select.value).toBe('store_redacted');
    expect(updateSettings).not.toHaveBeenCalled();
    expect(document.activeElement).toBe(select);
    confirmSpy.mockRestore();
  });

  it('closes the store_full confirmation on Escape without saving', async () => {
    vi.mocked(updateSettings).mockResolvedValue();
    const { findByRole, getByDisplayValue, queryByRole } = render(SettingsView);
    const privacyTab = await findByRole('tab', { name: 'Privacy' });
    await fireEvent.click(privacyTab);

    const select = getByDisplayValue('Store masked (default)') as HTMLSelectElement;
    await fireEvent.change(select, { target: { value: 'store_full' } });
    const dialog = await findByRole('alertdialog');
    await fireEvent.keyDown(dialog, { key: 'Escape' });

    await waitFor(() => {
      expect(queryByRole('alertdialog')).toBeNull();
    });
    expect(select.value).toBe('store_redacted');
    expect(updateSettings).not.toHaveBeenCalled();
  });

  it('keeps Tab cycling between the store_full confirmation buttons', async () => {
    vi.mocked(updateSettings).mockResolvedValue();
    const { findByRole, getByDisplayValue, getByTestId } = render(SettingsView);
    const privacyTab = await findByRole('tab', { name: 'Privacy' });
    await fireEvent.click(privacyTab);

    const select = getByDisplayValue('Store masked (default)') as HTMLSelectElement;
    await fireEvent.change(select, { target: { value: 'store_full' } });
    await findByRole('alertdialog');
    const cancel = getByTestId('store-full-confirm-cancel');
    const accept = getByTestId('store-full-confirm-accept');
    expect(document.activeElement).toBe(cancel);

    // The dialog moves focus itself on every Tab (the macOS webview skips
    // buttons on its own Tab), so each press must be cancelled and land on
    // the next button.
    const forward = new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true });
    cancel.dispatchEvent(forward);
    expect(forward.defaultPrevented).toBe(true);
    expect(document.activeElement).toBe(accept);
    await fireEvent.keyDown(accept, { key: 'Tab' });
    expect(document.activeElement).toBe(cancel);
    await fireEvent.keyDown(cancel, { key: 'Tab', shiftKey: true });
    expect(document.activeElement).toBe(accept);
    expect(updateSettings).not.toHaveBeenCalled();
  });

  it('cancels the store_full confirmation when the window is hidden', async () => {
    vi.mocked(updateSettings).mockResolvedValue();
    const { findByRole, getByDisplayValue, queryByRole } = render(SettingsView);
    const privacyTab = await findByRole('tab', { name: 'Privacy' });
    await fireEvent.click(privacyTab);

    const select = getByDisplayValue('Store masked (default)') as HTMLSelectElement;
    await fireEvent.change(select, { target: { value: 'store_full' } });
    await findByRole('alertdialog');

    // Closing Settings only hides the window; the dialog must not survive
    // into the next showing.
    const visibility = vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('hidden');
    try {
      document.dispatchEvent(new Event('visibilitychange'));
      await waitFor(() => {
        expect(queryByRole('alertdialog')).toBeNull();
      });
    } finally {
      visibility.mockRestore();
    }
    expect(select.value).toBe('store_redacted');
    expect(updateSettings).not.toHaveBeenCalled();
  });

  it('reports the original textarea row when blank lines precede the bad regex', async () => {
    // Regression: `linesToList` used to trim + drop empty lines before
    // validation, so the `Line N` label counted non-blank entries instead
    // of the row the user was editing. The validator now keys off the raw
    // split index so a leading blank line still produces `Line 2`.
    vi.mocked(updateSettings).mockResolvedValue();
    const { findByRole, container, queryByRole } = render(SettingsView);
    const privacyTab = await findByRole('tab', { name: 'Privacy' });
    await fireEvent.click(privacyTab);

    await openExclusionEditors(container);
    const regexTextarea = container.querySelectorAll('textarea')[1] as HTMLTextAreaElement;
    await fireEvent.input(regexTextarea, { target: { value: '\n(' } });

    await waitFor(() => {
      const alert = queryByRole('alert');
      expect(alert).toBeTruthy();
      expect(alert?.textContent ?? '').toMatch(/Line 2/);
      expect(alert?.textContent ?? '').not.toMatch(/Line 1/);
    });
  });

  it('commits the store_full switch when the user accepts the warning', async () => {
    vi.mocked(updateSettings).mockResolvedValue();
    const { findByRole, getByDisplayValue, getByTestId, queryByRole } = render(SettingsView);
    const privacyTab = await findByRole('tab', { name: 'Privacy' });
    await fireEvent.click(privacyTab);

    const select = getByDisplayValue('Store masked (default)') as HTMLSelectElement;

    await fireEvent.change(select, { target: { value: 'store_full' } });
    await findByRole('alertdialog');
    expect(updateSettings).not.toHaveBeenCalled();
    await fireEvent.click(getByTestId('store-full-confirm-accept'));

    await waitFor(() => {
      expect(queryByRole('alertdialog')).toBeNull();
    });
    await waitFor(() => {
      expect(queryByRole('alert')).toBeTruthy();
    });
    expect(select.value).toBe('store_full');
    await waitFor(() => {
      expect(updateSettings).toHaveBeenCalled();
    });
    const sent = vi.mocked(updateSettings).mock.calls[0]?.[0];
    expect(sent?.secretHandling).toBe('store_full');
  });

  it('hides the per-secret choice while sensitive information is blocked outright', async () => {
    vi.mocked(updateSettings).mockResolvedValue();
    const { findByRole, findByLabelText, queryByTestId, getByText, queryByText } =
      render(SettingsView);
    await fireEvent.click(await findByRole('tab', { name: 'Privacy' }));
    // Off: the choice is shown with what the picked option leaves behind,
    // and only that one.
    expect(queryByTestId('secret-handling-row')).toBeTruthy();
    expect(
      getByText('Replaces the secret part with a mask; the original value is not kept.'),
    ).toBeTruthy();
    expect(queryByText('Leaves nothing in the history.')).toBeNull();

    const block = (await findByLabelText('Never store sensitive information')) as HTMLInputElement;
    await fireEvent.click(block);
    await waitFor(() => expect(queryByTestId('secret-handling-row')).toBeNull());
    await waitFor(() => expect(updateSettings).toHaveBeenCalled());
    expect(vi.mocked(updateSettings).mock.calls.at(-1)?.[0]?.blockSensitiveCaptures).toBe(true);
  });

  it('asks before an unblock would start storing secrets as is', async () => {
    vi.mocked(getSettings).mockResolvedValueOnce({
      ...baseSettings(),
      blockSensitiveCaptures: true,
      secretHandling: 'store_full',
    });
    vi.mocked(updateSettings).mockResolvedValue();
    const { findByRole, findByLabelText, getByTestId, queryByRole, queryByTestId } =
      render(SettingsView);
    await fireEvent.click(await findByRole('tab', { name: 'Privacy' }));
    const block = (await findByLabelText('Never store sensitive information')) as HTMLInputElement;

    await fireEvent.click(block);
    await findByRole('alertdialog');
    // Still blocked while the question is open, and cancelling keeps it so.
    expect(block.checked).toBe(true);
    await fireEvent.click(getByTestId('store-full-confirm-cancel'));
    await waitFor(() => expect(queryByRole('alertdialog')).toBeNull());
    expect(block.checked).toBe(true);
    expect(queryByTestId('secret-handling-row')).toBeNull();
    expect(updateSettings).not.toHaveBeenCalled();

    await fireEvent.click(block);
    await findByRole('alertdialog');
    await fireEvent.click(getByTestId('store-full-confirm-accept'));
    await waitFor(() => expect(updateSettings).toHaveBeenCalled());
    const sent = vi.mocked(updateSettings).mock.calls.at(-1)?.[0];
    expect(sent?.blockSensitiveCaptures).toBe(false);
    expect(sent?.secretHandling).toBe('store_full');
  });

  it('never mixes a local unblock with a remote store-as-is choice', async () => {
    // The user unblocks (with "store masked" picked) while another client
    // switches to "store as is" with the block still on. Neither change alone
    // stores secrets in full, so the merge must not combine them.
    let resolveFirst!: () => void;
    vi.mocked(updateSettings)
      .mockImplementationOnce(
        () =>
          new Promise<void>((resolve) => {
            resolveFirst = resolve;
          }),
      )
      .mockResolvedValue();
    vi.mocked(getSettings).mockResolvedValueOnce({
      ...baseSettings(),
      blockSensitiveCaptures: true,
      secretHandling: 'store_redacted',
    });
    const events = captureSettingsChangedHandler();
    const { findByRole, findByLabelText } = render(SettingsView);
    await fireEvent.click(await findByRole('tab', { name: 'Privacy' }));
    const block = (await findByLabelText('Never store sensitive information')) as HTMLInputElement;
    await fireEvent.click(block);
    await waitFor(() => expect(updateSettings).toHaveBeenCalledTimes(1));

    events.fire({ ...baseSettings(), blockSensitiveCaptures: true, secretHandling: 'store_full' });
    resolveFirst();
    // The local pair is kept whole: unblocked, with "store masked".
    const select = (await findByLabelText(
      'API keys, private keys and similar',
    )) as HTMLSelectElement;
    expect(select.value).toBe('store_redacted');
    await tick();
    for (const [sent] of vi.mocked(updateSettings).mock.calls) {
      expect(!sent.blockSensitiveCaptures && sent.secretHandling === 'store_full').toBe(false);
    }
  });

  it('keeps regex errors in sight after the pattern editor is closed', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const { findByRole, container, queryByRole } = render(SettingsView);
    await fireEvent.click(await findByRole('tab', { name: 'Privacy' }));
    const regexRow = container.querySelector('[data-testid="regex-denylist-row"]') as HTMLElement;
    expect(regexRow.textContent).toContain('None');

    await openExclusionEditors(container);
    const regexTextarea = container.querySelectorAll('textarea')[1] as HTMLTextAreaElement;
    await fireEvent.input(regexTextarea, { target: { value: '(' } });
    const done = regexRow.querySelector('button[aria-expanded="true"]') as HTMLButtonElement;
    await fireEvent.click(done);

    expect(regexRow.querySelector('textarea')).toBeNull();
    expect(regexRow.textContent).toContain('1 error');
    expect(queryByRole('alert')?.textContent ?? '').toMatch(/Line 1/);
  });

  it('saves the OTP detection toggle from the Privacy tab', async () => {
    vi.mocked(updateSettings).mockResolvedValue();
    const { findByRole, getByLabelText } = render(SettingsView);
    const privacyTab = await findByRole('tab', { name: 'Privacy' });
    await fireEvent.click(privacyTab);

    const otpCheckbox = getByLabelText('Detect one-time codes') as HTMLInputElement;
    expect(otpCheckbox.checked).toBe(true);
    await fireEvent.click(otpCheckbox);

    await waitFor(() => {
      expect(updateSettings).toHaveBeenCalled();
    });
    const sent = vi.mocked(updateSettings).mock.calls[0]?.[0];
    expect(sent?.otpDetection).toBe(false);
  });

  it('renders the tauriRequired hint outside the runtime', () => {
    vi.mocked(isTauri).mockReturnValue(false);
    const { getByText } = render(SettingsView);
    expect(getByText('Saving settings requires the Tauri runtime.')).toBeTruthy();
  });

  it('surfaces a load error if get_settings rejects', async () => {
    vi.mocked(getSettings).mockRejectedValue(new Error('backend offline'));
    const { findByText } = render(SettingsView);
    expect(await findByText('backend offline')).toBeTruthy();
  });

  it('renders the CLI tab fieldset and saves the IPC toggle', async () => {
    vi.mocked(updateSettings).mockResolvedValue();
    const { findByRole, container } = render(SettingsView);
    const cliTab = await findByRole('tab', { name: 'CLI' });
    await fireEvent.click(cliTab);

    const cliCheckbox = container.querySelector('input[type="checkbox"]') as HTMLInputElement;
    expect(cliCheckbox).toBeTruthy();
    await fireEvent.click(cliCheckbox);

    await waitFor(() => {
      expect(updateSettings).toHaveBeenCalled();
    });
    const sent = vi.mocked(updateSettings).mock.calls[0]?.[0];
    expect(sent?.cliIpcEnabled).toBe(false);
  });

  it('updates the active locale when the language picker changes', async () => {
    vi.mocked(updateSettings).mockResolvedValue();
    const { findByRole, container } = render(SettingsView);
    await fireEvent.click(await findByRole('tab', { name: 'Appearance' }));
    const select = Array.from(container.querySelectorAll('select')).find((candidate) =>
      Array.from(candidate.options).some((option) => option.value === 'ja'),
    );
    expect(select).toBeTruthy();
    if (select) {
      select.value = 'ja';
      await fireEvent.change(select, { target: { value: 'ja' } });
    }
    // After the change the back-to-palette button reflects Japanese copy.
    await waitFor(() => {
      expect(container.textContent).toMatch(/パレット|戻る/);
    });
    // Locale change is a select onchange so it commits immediately.
    await waitFor(() => {
      expect(updateSettings).toHaveBeenCalled();
    });
  });

  it("round-trips the 'system' locale preference and renders the OS-resolved language", async () => {
    vi.mocked(updateSettings).mockResolvedValue();
    vi.mocked(getSettings).mockResolvedValue({ ...baseSettings(), locale: 'system' });
    // Stub navigator.languages so setLocale('system') resolves to de.
    const originalLanguages = Object.getOwnPropertyDescriptor(window.navigator, 'languages');
    Object.defineProperty(window.navigator, 'languages', {
      value: ['de-DE'],
      configurable: true,
    });

    try {
      const { findByText, findByRole, container } = render(SettingsView);

      // The back-to-palette button renders the German label, proving
      // setLocale('system') routed through navigator.languages to the
      // de dictionary.
      expect(await findByText('Zurück zur Palette')).toBeTruthy();
      await fireEvent.click(await findByRole('tab', { name: 'Darstellung' }));

      // The dropdown keeps the 'system' preference selected rather than
      // collapsing into the concrete resolved locale.
      const localeSelect = Array.from(container.querySelectorAll('select')).find((candidate) =>
        Array.from(candidate.options).some((option) => option.value === 'system'),
      );
      expect(localeSelect).toBeTruthy();
      expect(localeSelect?.value).toBe('system');
    } finally {
      if (originalLanguages) {
        Object.defineProperty(window.navigator, 'languages', originalLanguages);
      }
    }
  });

  // ---------------- settings_changed merge (external mutations) ----------------

  it('adopts an external captureEnabled toggle from a settings_changed event', async () => {
    // The tray's "Pause Capture" menu item bypasses SettingsView and writes
    // through `set_capture_enabled`. The backend then broadcasts the new
    // snapshot via `nagori://settings_changed`; without merging, an open
    // Settings window would silently revert the tray edit on its next
    // autosave (full-snapshot semantics). The merge keeps the local view
    // in sync.
    vi.mocked(updateSettings).mockResolvedValue();
    const events = captureSettingsChangedHandler();
    const { findByRole, container } = render(SettingsView);

    await findByRole('button', { name: 'Back to palette' });
    const captureCheckbox = container.querySelector('input[type="checkbox"]') as HTMLInputElement;
    expect(captureCheckbox.checked).toBe(true);

    events.fire({ ...baseSettings(), captureEnabled: false });

    await waitFor(() => {
      const cb = container.querySelector('input[type="checkbox"]') as HTMLInputElement;
      expect(cb.checked).toBe(false);
    });
    // The event itself must not trigger an autosave — only the user's
    // edits do. Adopting remote here would otherwise echo the value
    // straight back to the backend.
    expect(updateSettings).not.toHaveBeenCalled();
  });

  it('preserves a user-edited textarea when an external settings_changed event arrives', async () => {
    // Scenario: the user is mid-edit on the regex-denylist textarea
    // (debounces per keystroke) when the tray flips capture from
    // another window. The merge must adopt the remote `captureEnabled`
    // change (user hasn't touched it) without clobbering the
    // in-progress textarea content.
    //
    // (The hotkey field was the original carrier for this contract, but
    // the record-style HotkeyInput now commits atomically — `settings.
    // globalHotkey` never holds intermediate state, so the merge has
    // nothing per-keystroke to protect there. The textarea path is the
    // remaining live-binding surface that exercises the same merge
    // logic.)
    vi.mocked(updateSettings).mockResolvedValue();
    const events = captureSettingsChangedHandler();
    const { findByRole, container } = render(SettingsView);

    await findByRole('button', { name: 'Back to palette' });
    const privacyTab = await findByRole('tab', { name: 'Privacy' });
    await fireEvent.click(privacyTab);

    await openExclusionEditors(container);
    const appDenylistTextarea = container.querySelectorAll('textarea')[0] as HTMLTextAreaElement;
    expect(appDenylistTextarea).toBeTruthy();
    await fireEvent.input(appDenylistTextarea, { target: { value: 'MyApp' } });
    // Inside the debounce window — no save yet.
    expect(updateSettings).not.toHaveBeenCalled();

    events.fire({ ...baseSettings(), captureEnabled: false });

    // Adopted: capture flipped to false in the UI (need to flip back to
    // General to assert, since the textarea is on Privacy).
    const generalTab = await findByRole('tab', { name: 'General' });
    await fireEvent.click(generalTab);
    await waitFor(() => {
      const captureCheckbox = container.querySelector('input[type="checkbox"]') as HTMLInputElement;
      expect(captureCheckbox.checked).toBe(false);
    });
    // Preserved: the user's textarea edit is untouched.
    await fireEvent.click(privacyTab);
    await openExclusionEditors(container);
    const preserved = container.querySelectorAll('textarea')[0] as HTMLTextAreaElement;
    expect(preserved.value).toBe('MyApp');
    // And no autosave fires from the merge itself.
    expect(updateSettings).not.toHaveBeenCalled();
  });

  it('treats an echo of our own write as confirmation, not as an external change', async () => {
    // After a successful save the backend re-emits the full snapshot.
    // The echo arrives with `remoteJson === lastSentJson`; the handler
    // must not adopt or re-render — adopting a field would clobber any
    // local edits the user has started since the IPC went out.
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.mocked(updateSettings).mockResolvedValue();
    const events = captureSettingsChangedHandler();
    const { findByRole, container } = render(SettingsView);

    await findByRole('button', { name: 'Back to palette' });
    const captureCheckbox = container.querySelector('input[type="checkbox"]') as HTMLInputElement;
    await fireEvent.click(captureCheckbox);
    await waitFor(() => {
      expect(updateSettings).toHaveBeenCalledTimes(1);
    });

    // Mid-flight, the user starts editing the app-denylist textarea. The
    // echo for the just-sent payload arrives afterwards. If the merge
    // ran for the echo and adopted `appDenylist` from the snapshot, it
    // would overwrite the user's in-progress edit — verify the echo
    // path leaves the textarea alone.
    const privacyTab = await findByRole('tab', { name: 'Privacy' });
    await fireEvent.click(privacyTab);
    await openExclusionEditors(container);
    const appDenylistTextarea = container.querySelectorAll('textarea')[0] as HTMLTextAreaElement;
    expect(appDenylistTextarea).toBeTruthy();
    await fireEvent.input(appDenylistTextarea, { target: { value: 'EchoTest' } });

    // Fire the echo (matches what we sent — captureEnabled false, original denylist).
    events.fire({ ...baseSettings(), captureEnabled: false });

    expect(appDenylistTextarea.value).toBe('EchoTest');
  });

  it('preserves a mid-typed denylist textarea when an external settings_changed event arrives', async () => {
    // Denylist fields live in textarea state (`appDenylistText`) and only
    // roll into `settings.appDenylist` at save time. A naive merge that
    // compares `settings.appDenylist` against the baseline would classify
    // the field as clean while the user is mid-typing and silently
    // overwrite the textarea on the next remote event. The merge must
    // consult the textarea-derived value for the dirty check.
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.mocked(updateSettings).mockResolvedValue();
    const events = captureSettingsChangedHandler();
    const { findByRole, container } = render(SettingsView);

    const privacyTab = await findByRole('tab', { name: 'Privacy' });
    await fireEvent.click(privacyTab);

    await openExclusionEditors(container);
    const appDenylistTextarea = container.querySelectorAll('textarea')[0] as HTMLTextAreaElement;
    expect(appDenylistTextarea).toBeTruthy();
    // The user types a new entry — debounce is pending, no save has fired.
    await fireEvent.input(appDenylistTextarea, { target: { value: 'KeePassXC' } });
    expect(updateSettings).not.toHaveBeenCalled();

    // External event arrives with a different appDenylist (and a different
    // captureEnabled). The merge should adopt the unrelated captureEnabled
    // change but preserve the user's in-progress textarea content.
    events.fire({
      ...baseSettings(),
      captureEnabled: false,
      appDenylist: [{ type: 'pattern', value: 'Bitwarden' }],
    });

    // Textarea is untouched (user-edited).
    expect(appDenylistTextarea.value).toBe('KeePassXC');

    // Let the textarea debounce fire — the snapshot dispatched should
    // carry the user's typed value, not the remote's `appDenylist`.
    await vi.advanceTimersByTimeAsync(600);
    await waitFor(() => {
      expect(updateSettings).toHaveBeenCalledTimes(1);
    });
    const sent = vi.mocked(updateSettings).mock.calls[0]?.[0];
    expect(sent?.appDenylist).toEqual([{ type: 'pattern', value: 'KeePassXC' }]);
    // And the adopted captureEnabled went out on the same snapshot.
    expect(sent?.captureEnabled).toBe(false);
  });

  it('dispatches the debounced edit after a remote merge advances the dedup baseline', async () => {
    // Regression: `applyRemoteSettings` used to realign `lastSentJson` to
    // `buildSnapshotPayload()`, which folds in the user's debounce-pending
    // edits. When the debounce timer fired, the dedup check at the top of
    // `commitSave` would short-circuit because the snapshot it built now
    // equalled the (incorrectly advanced) `lastSentJson`, silently
    // dropping the edit. The fix realigns to the *remote* snapshot so a
    // preserved-dirty field still diverges from the dedup baseline.
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.mocked(updateSettings).mockResolvedValue();
    const events = captureSettingsChangedHandler();
    const { findByRole, container } = render(SettingsView);

    const advanced = await findByRole('tab', { name: 'Advanced' });
    await fireEvent.click(advanced);

    // Edit the first number input (debounce ~350 ms). Stay short of the
    // debounce window so the save has not fired yet.
    const pasteDelay = pasteDelayField(container);
    expect(pasteDelay).toBeTruthy();
    await fireEvent.input(pasteDelay, { target: { value: '40' } });
    expect(updateSettings).not.toHaveBeenCalled();

    // External event mid-debounce. The merge preserves the dirty number
    // field and adopts the unrelated `captureEnabled` flip.
    events.fire({ ...baseSettings(), captureEnabled: false });

    // Now let the debounce window elapse — the save must fire with the
    // user's typed number, even though the merge moved the dedup baseline.
    await vi.advanceTimersByTimeAsync(600);
    await waitFor(() => {
      expect(updateSettings).toHaveBeenCalledTimes(1);
    });
    const sent = vi.mocked(updateSettings).mock.calls[0]?.[0];
    expect(sent?.pasteDelayMs).toBe(40);
    expect(sent?.captureEnabled).toBe(false);
  });

  it('fires a follow-up commit when an external merge lands during an in-flight save', async () => {
    // Before this fix, the success branch of `commitSave` unconditionally
    // restored `lastPersistedJson` to the in-flight snapshot, clobbering
    // the merge baseline that `applyRemoteSettings` had just advanced to
    // the remote value. The follow-up event would then be classified as
    // an echo and silently dropped, and the user's local view would
    // diverge from the backend with no IPC to reconcile.
    let firstResolve!: () => void;
    let firstCallCaptured: AppSettings | undefined;
    let secondCallCaptured: AppSettings | undefined;
    let callIndex = 0;
    vi.mocked(updateSettings).mockImplementation((s: AppSettings) => {
      const idx = callIndex;
      callIndex += 1;
      if (idx === 0) {
        firstCallCaptured = s;
        return new Promise<void>((resolve) => {
          firstResolve = resolve;
        });
      }
      secondCallCaptured = s;
      return Promise.resolve();
    });
    const events = captureSettingsChangedHandler();
    const { findByRole, container } = render(SettingsView);

    await findByRole('button', { name: 'Back to palette' });
    // Trigger the first save (autoPasteEnabled is the second checkbox).
    const checkboxes = Array.from(
      container.querySelectorAll<HTMLInputElement>('input[type="checkbox"]'),
    );
    const autoPaste = checkboxes[1];
    if (!autoPaste) throw new Error('expected at least two checkboxes');
    await fireEvent.click(autoPaste);

    await waitFor(() => {
      expect(updateSettings).toHaveBeenCalledTimes(1);
    });
    expect(firstCallCaptured?.autoPasteEnabled).toBe(false);

    // External event arrives while the first save is still in flight.
    events.fire({ ...baseSettings(), captureEnabled: false });

    // Resolve the in-flight save; the finally hook must dispatch a
    // follow-up that carries both the original local edit and the
    // adopted remote field.
    firstResolve();
    await waitFor(() => {
      expect(updateSettings).toHaveBeenCalledTimes(2);
    });
    expect(secondCallCaptured?.autoPasteEnabled).toBe(false);
    expect(secondCallCaptured?.captureEnabled).toBe(false);
  });

  it('dispatches a follow-up commit when an in-flight save fails after an external merge', async () => {
    // Failure-path counterpart to the success follow-up: when the merged
    // live snapshot happens to equal the failed dispatch (e.g. a no-op
    // external event arrives during the in-flight window, so all the
    // user's preserved-dirty fields are unchanged), leaving `lastSentJson`
    // at the failed payload would short-circuit the follow-up commit's
    // dedup check and silently drop the user's edit. The catch realigns
    // `lastSentJson` to `lastPersistedJson` (the merged remote baseline)
    // unconditionally so the follow-up still dispatches.
    let firstReject!: (e: Error) => void;
    let callIndex = 0;
    let secondCallCaptured: AppSettings | undefined;
    vi.mocked(updateSettings).mockImplementation((s: AppSettings) => {
      const idx = callIndex;
      callIndex += 1;
      if (idx === 0) {
        return new Promise<void>((_resolve, reject) => {
          firstReject = reject;
        });
      }
      secondCallCaptured = s;
      return Promise.resolve();
    });
    const events = captureSettingsChangedHandler();
    const { findByRole, container } = render(SettingsView);

    await findByRole('button', { name: 'Back to palette' });
    const checkboxes = Array.from(
      container.querySelectorAll<HTMLInputElement>('input[type="checkbox"]'),
    );
    const autoPaste = checkboxes[1];
    if (!autoPaste) throw new Error('expected at least two checkboxes');
    await fireEvent.click(autoPaste);
    await waitFor(() => {
      expect(updateSettings).toHaveBeenCalledTimes(1);
    });

    // No-op external merge while the first save is in flight: the user's
    // preserved-dirty field stays at its edited value and every other
    // field already matched the baseline, so the post-merge live
    // snapshot equals the dispatched (and about-to-fail) payload L.
    events.fire(baseSettings());

    firstReject(new Error('boom'));
    // Without the fix, `lastSentJson` would still be L; the follow-up
    // commit would build a snapshot equal to L and dedup. With the fix,
    // `lastSentJson` is realigned to the merged baseline and the
    // follow-up dispatches.
    await waitFor(() => {
      expect(updateSettings).toHaveBeenCalledTimes(2);
    });
    expect(secondCallCaptured?.autoPasteEnabled).toBe(false);
  });

  it('still classifies a later external update correctly after the success follow-up dedups', async () => {
    // When an in-flight save succeeds but the post-merge follow-up
    // dedups (live snapshot equalled the dispatched payload, e.g. after
    // a no-op external merge), `lastPersistedJson` is intentionally left
    // at the merged remote baseline R rather than advanced to the
    // succeeded payload L. The merge algorithm is robust to this
    // divergence: user-edited fields stay dirty against R (preserved),
    // and clean fields stay clean against R (adopted from any later
    // external T). Lock that in so a future "advance to L for safety"
    // refactor cannot silently regress the preserved-dirty contract.
    let firstResolve!: () => void;
    let callIndex = 0;
    vi.mocked(updateSettings).mockImplementation(() => {
      const idx = callIndex;
      callIndex += 1;
      if (idx === 0) {
        return new Promise<void>((resolve) => {
          firstResolve = resolve;
        });
      }
      return Promise.resolve();
    });
    const events = captureSettingsChangedHandler();
    const { findByRole, container } = render(SettingsView);

    await findByRole('button', { name: 'Back to palette' });
    const checkboxes = Array.from(
      container.querySelectorAll<HTMLInputElement>('input[type="checkbox"]'),
    );
    const autoPaste = checkboxes[1];
    if (!autoPaste) throw new Error('expected at least two checkboxes');
    // User flips autoPaste (dirty edit). Dispatched as L.
    await fireEvent.click(autoPaste);
    await waitFor(() => {
      expect(updateSettings).toHaveBeenCalledTimes(1);
    });

    // No-op external merge during the in-flight L. Local snapshot is
    // unchanged so the follow-up will dedup.
    events.fire(baseSettings());
    firstResolve();
    // Drain finally + the dedup'd follow-up.
    await Promise.resolve();
    await Promise.resolve();

    // Now a real external T flips captureEnabled. With baseline still
    // at the no-op R (=base), captureEnabled is clean (local=true=R)
    // and gets adopted; autoPaste is still dirty (local=false vs
    // R=true) and stays preserved at the user's value.
    events.fire({ ...baseSettings(), captureEnabled: false });

    const captureCheckbox = container.querySelector('input[type="checkbox"]') as HTMLInputElement;
    await waitFor(() => {
      expect(captureCheckbox.checked).toBe(false);
    });
    expect(autoPaste.checked).toBe(false);
  });

  it('preserves an invalid mid-typed regex denylist when an external event arrives', async () => {
    // When the regex textarea is invalid the snapshot wire format
    // substitutes `lastValidRegexList`, so an "effective value" based
    // dirty check (the original fix's first attempt) would see local
    // equal to baseline and overwrite the user's broken-but-in-progress
    // textarea on the next remote event. The fix compares raw textarea
    // text instead, so a half-typed regex like `(` is correctly
    // classified as user-edited and preserved.
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.mocked(updateSettings).mockResolvedValue();
    const events = captureSettingsChangedHandler();
    const { findByRole, container } = render(SettingsView);

    const privacyTab = await findByRole('tab', { name: 'Privacy' });
    await fireEvent.click(privacyTab);

    await openExclusionEditors(container);
    const textareas = container.querySelectorAll('textarea');
    const regexTextarea = textareas[1] as HTMLTextAreaElement;
    await fireEvent.input(regexTextarea, { target: { value: '(' } });

    // External event with a different `regexDenylist` value. The merge
    // must keep the user's invalid in-progress text intact.
    events.fire({
      ...baseSettings(),
      captureEnabled: false,
      regexDenylist: ['valid.*pattern'],
    });

    expect(regexTextarea.value).toBe('(');
    // The captureEnabled flip is adopted into local state — verify it on
    // the General tab. Privacy doesn't render the captureEnabled
    // checkbox so we can't assert on it without switching back.
    const generalTab = await findByRole('tab', { name: 'General' });
    await fireEvent.click(generalTab);
    await waitFor(() => {
      const cb = container.querySelector('input[type="checkbox"]') as HTMLInputElement;
      expect(cb.checked).toBe(false);
    });
    // The invalid regex never reaches the backend — even if the debounce
    // window elapses, the snapshot dedup short-circuits because the
    // wire-format value (substituted `lastValidRegexList` = `[]`) matches
    // what was last sent.
    await vi.advanceTimersByTimeAsync(600);
    // captureEnabled toggle adopted from remote does not re-emit either
    // (the merge only mutates local state).
    expect(updateSettings).not.toHaveBeenCalled();
  });

  it('schedules a fresh commit after an external merge cancels a retry timer', async () => {
    // If a previous save failed and a retry is armed (`pendingRetryJson`
    // captured the rejected snapshot), an external event must not just
    // cancel the timer — the user's preserved-dirty edit would then sit
    // unflushed until the next manual edit or unmount. The merge path
    // schedules an immediate follow-up commit so the merged live state
    // still reaches the backend.
    let callIndex = 0;
    let secondCallCaptured: AppSettings | undefined;
    vi.mocked(updateSettings).mockImplementation((s: AppSettings) => {
      const idx = callIndex;
      callIndex += 1;
      if (idx === 0) return Promise.reject(new Error('boom'));
      secondCallCaptured = s;
      return Promise.resolve();
    });
    const events = captureSettingsChangedHandler();
    const { findByRole, container } = render(SettingsView);

    await findByRole('button', { name: 'Back to palette' });
    // First save fails — autoPasteEnabled flip dispatches and rejects.
    const checkboxes = Array.from(
      container.querySelectorAll<HTMLInputElement>('input[type="checkbox"]'),
    );
    const autoPaste = checkboxes[1];
    if (!autoPaste) throw new Error('expected at least two checkboxes');
    await fireEvent.click(autoPaste);
    await waitFor(() => {
      expect(updateSettings).toHaveBeenCalledTimes(1);
    });
    // The catch branch arms a retry timer with the failed snapshot.

    // External event arrives before the retry fires. The merge cancels
    // the retry and schedules a fresh commit from current live state
    // (which still has the user's autoPasteEnabled flip).
    events.fire({ ...baseSettings(), captureEnabled: false });

    await waitFor(() => {
      expect(updateSettings).toHaveBeenCalledTimes(2);
    });
    // The follow-up snapshot carries both the user's original flip and
    // the adopted remote field — not the stale failed snapshot.
    expect(secondCallCaptured?.autoPasteEnabled).toBe(false);
    expect(secondCallCaptured?.captureEnabled).toBe(false);
  });

  it('keeps the merged baseline when a pre-merge echo arrives after an in-flight external merge', async () => {
    // After [in-flight L] → [external merge R1 advances `lastPersistedJson`]
    // → [echo of L lands] the echo handler used to rewind
    // `lastPersistedJson` to the pre-merge snapshot. A subsequent
    // external R2 then evaluated against a stale baseline and could
    // mis-classify already-adopted fields as user-edited (preserving
    // them and silently dropping R2's update). The fix skips the echo
    // baseline-advance while `externalMergeDuringInflight` is set.
    let firstResolve!: () => void;
    let callIndex = 0;
    vi.mocked(updateSettings).mockImplementation(() => {
      const idx = callIndex;
      callIndex += 1;
      if (idx === 0) {
        return new Promise<void>((resolve) => {
          firstResolve = resolve;
        });
      }
      return Promise.resolve();
    });
    const events = captureSettingsChangedHandler();
    const { findByRole, container } = render(SettingsView);

    await findByRole('button', { name: 'Back to palette' });
    const checkboxes = Array.from(
      container.querySelectorAll<HTMLInputElement>('input[type="checkbox"]'),
    );
    const autoPaste = checkboxes[1];
    if (!autoPaste) throw new Error('expected at least two checkboxes');
    // L = post-click snapshot (autoPasteEnabled = false).
    await fireEvent.click(autoPaste);
    await waitFor(() => {
      expect(updateSettings).toHaveBeenCalledTimes(1);
    });

    // R1 flips captureEnabled externally. Merge adopts capture, preserves
    // autoPaste (user edited). Baseline advances to R1.
    events.fire({ ...baseSettings(), captureEnabled: false });
    const captureCheckbox = container.querySelector('input[type="checkbox"]') as HTMLInputElement;
    await waitFor(() => {
      expect(captureCheckbox.checked).toBe(false);
    });

    // Echo of L (matches `lastSentJson`) lands before the IPC resolves.
    // Without the fix, this would rewind `lastPersistedJson` to L.
    events.fire({ ...baseSettings(), autoPasteEnabled: false });

    // R2 arrives. It flips captureEnabled back to true and autoPasteEnabled
    // back to true. With the correct baseline (R1), `captureEnabled` is
    // local==baseline==false → clean → adopt R2's true. `autoPasteEnabled`
    // is local(false)==baseline(true)? No, baseline R1 has autoPaste=true
    // (R1 didn't change it), local has autoPaste=false (user) → dirty →
    // preserve. With a rewound baseline (L), captureEnabled would be
    // local(false) vs baseline(true) → dirty → preserved at false.
    events.fire({ ...baseSettings(), captureEnabled: true, autoPasteEnabled: true });

    // Adopted: captureEnabled flipped back to true (proves baseline was
    // R1, not the stale L).
    await waitFor(() => {
      expect(captureCheckbox.checked).toBe(true);
    });
    // Preserved: autoPaste stays at the user's edited value.
    expect(autoPaste.checked).toBe(false);

    // Drain the in-flight save so the test doesn't leak a pending
    // promise into the next case. The follow-up commit scheduled by
    // `externalMergeDuringInflight` may dedup (post-merge local state
    // can equal the pre-merge dispatch — here it does, since R2's
    // adoption of `captureEnabled` cancels the user's `autoPaste` edit
    // back to the L snapshot net of both fields) and that is correct:
    // the wire-format equality short-circuit is the whole point of
    // `lastSentJson`. The behavioural assertion above (captureCheckbox
    // adopted R2's value) already proves the baseline was R1, not the
    // stale L, which is what this test is gating against.
    firstResolve();
    await Promise.resolve();
    await Promise.resolve();
  });
});

// Each row label rendered by `capabilityRows` in SettingsView.svelte.
// Order matters for the readout assertion: rows are rendered in this
// order and the test pairs them positionally with the per-platform
// expectations below.
const CAPABILITY_LABELS = [
  'Capture text',
  'Capture image',
  'Capture files',
  'Write text',
  'Write image',
  'Multi-representation copy-back',
  'Auto-paste',
  'Global hotkey',
  'Frontmost app',
  'Permissions UI',
  'Update check',
  'Preview (Quick Look)',
] as const;

// Status badge labels emitted by `capabilityStatusLabel`. Locks the
// human-readable mapping so a refactor to the enum surface can't
// silently change what shows up in the table.
const STATUS_BADGE = {
  available: 'Available',
  unsupported: 'Unsupported',
  requiresPermission: 'Needs permission',
  requiresExternalTool: 'External tool',
  experimental: 'Experimental',
} as const;

const readCapabilityTable = (
  container: HTMLElement,
): {
  platform: string;
  tier: string;
  rows: { label: string; status: string; detail: string; hasGrantButton: boolean }[];
} => {
  const meta = container.querySelector('.capability-meta');
  const platform =
    meta?.querySelector('span:nth-of-type(1)')?.textContent?.replace('Platform:', '').trim() ?? '';
  const tier =
    meta?.querySelector('span:nth-of-type(2)')?.textContent?.replace('Tier:', '').trim() ?? '';
  const rows = Array.from(container.querySelectorAll('.capability-row')).map((row) => {
    const detailCell = row.querySelector('.capability-detail');
    const grantButton = detailCell?.querySelector('.capability-grant-link') ?? null;
    return {
      label: row.querySelector('.capability-label')?.textContent?.trim() ?? '',
      status: row.querySelector('.capability-status')?.textContent?.trim() ?? '',
      // When a row's remediation is the Accessibility grant the detail line
      // holds only the "Allow…" button — strip it so `detail` stays a pure
      // free-form-text accessor for the rows that still carry copy.
      detail: grantButton ? '' : (detailCell?.textContent?.trim() ?? ''),
      hasGrantButton: grantButton !== null,
    };
  });
  return { platform, tier, rows };
};

const openPrivacy = async () => {
  const view = render(SettingsView);
  await view.findByRole('button', { name: 'Back to palette' });
  await fireEvent.click(await view.findByRole('tab', { name: 'Privacy' }));
  const toggle = (await view.findByLabelText('Block password managers')) as HTMLInputElement;
  return { view, toggle };
};

const trayToggle = async () => {
  const view = render(SettingsView);
  await view.findByRole('button', { name: 'Back to palette' });
  // macOS calls the tray the menu bar; the label follows the host.
  const toggle = (await view.findByLabelText(
    /^(Show tray icon|Show in menu bar)$/,
  )) as HTMLInputElement;
  return { view, toggle };
};

describe('SettingsView Privacy page', () => {
  it('names the erase button after what it erases', async () => {
    const view = render(SettingsView);
    await view.findByRole('button', { name: 'Back to palette' });
    await fireEvent.click(await view.findByRole('tab', { name: 'Privacy' }));
    const button = await view.findByRole('button', {
      name: 'Erase deleted items from disk Erase now',
    });
    expect(button.textContent?.trim()).toBe('Erase now');
  });
});

describe('SettingsView access guards', () => {
  const presetRules: AppDenyRule[] = [
    {
      type: 'source_app',
      kind: 'macos_bundle_id',
      value: 'com.1password.1password',
      label: '1Password',
      source: 'preset',
    },
  ];

  it('keeps the password-manager switch off until its rules arrive, then saves them', async () => {
    let resolvePreset: ((rules: AppDenyRule[]) => void) | undefined;
    vi.mocked(passwordManagerPreset).mockReturnValueOnce(
      new Promise((resolve) => {
        resolvePreset = resolve;
      }),
    );
    vi.mocked(updateSettings).mockResolvedValue();
    const { view, toggle } = await openPrivacy();

    // Turning it on now would save an empty preset and show a protection
    // that is not in effect, so the switch waits for the rules.
    expect(toggle.checked).toBe(false);
    expect(toggle.disabled).toBe(true);
    expect(view.getByTestId('password-manager-preset-loading')).toBeTruthy();

    resolvePreset?.(presetRules);
    await waitFor(() => expect(toggle.disabled).toBe(false));
    await fireEvent.click(toggle);

    await waitFor(() => expect(updateSettings).toHaveBeenCalled());
    const sent = vi.mocked(updateSettings).mock.calls.at(-1)?.[0];
    expect(sent?.appDenylist).toEqual(presetRules);
  });

  it('shows when the password-manager rules could not be loaded and retries on request', async () => {
    vi.mocked(passwordManagerPreset).mockRejectedValueOnce(new Error('ipc down'));
    const { view, toggle } = await openPrivacy();

    await waitFor(() => expect(view.getByTestId('password-manager-preset-failed')).toBeTruthy());
    expect(toggle.disabled).toBe(true);
    expect(updateSettings).not.toHaveBeenCalled();

    // Reopening the (hidden, not destroyed) window would not fetch again, so
    // the retry lives on the message itself.
    vi.mocked(passwordManagerPreset).mockResolvedValueOnce(presetRules);
    await fireEvent.click(view.getByRole('button', { name: 'Try again' }));
    await waitFor(() => expect(toggle.disabled).toBe(false));
    expect(view.queryByTestId('password-manager-preset-failed')).toBeNull();
  });

  it('lets an enabled preset be switched off while the fetch is still pending', async () => {
    vi.mocked(passwordManagerPreset).mockReturnValueOnce(new Promise(() => {}));
    vi.mocked(getSettings).mockResolvedValue({ ...baseSettings(), appDenylist: presetRules });
    const { toggle } = await openPrivacy();

    // The loaded settings already carry the rules, so nothing blocks it.
    expect(toggle.checked).toBe(true);
    expect(toggle.disabled).toBe(false);
  });

  it('keeps the tray icon on while the palette shortcut is not bound', async () => {
    vi.mocked(paletteShortcutBound).mockResolvedValue(false);
    const { view, toggle } = await trayToggle();

    await waitFor(() => expect(toggle.disabled).toBe(true));
    expect(toggle.checked).toBe(true);
    expect(view.getByTestId('menu-bar-required')).toBeTruthy();
  });

  it('follows the palette shortcut as it becomes unbound', async () => {
    let onShortcutChanged: ((payload: { bound: boolean }) => void) | undefined;
    vi.mocked(subscribe).mockImplementation((event, handler) => {
      if (event === 'nagori://palette_shortcut_changed') {
        onShortcutChanged = handler;
      }
      return () => {};
    });
    const { toggle } = await trayToggle();
    await waitFor(() => expect(paletteShortcutBound).toHaveBeenCalled());
    expect(toggle.disabled).toBe(false);

    onShortcutChanged?.({ bound: false });
    await waitFor(() => expect(toggle.disabled).toBe(true));
  });

  it('keeps the tray icon on where global shortcuts are unsupported', async () => {
    vi.mocked(getCapabilities).mockResolvedValue({
      ...macosCapabilities(),
      globalHotkey: { status: 'unsupported', reason: 'pure Wayland session' },
    });
    const { toggle } = await trayToggle();

    await waitFor(() => expect(toggle.disabled).toBe(true));
  });

  it('allows hiding the tray icon when a failed rebind rolled back to a working shortcut', async () => {
    // The failure for the requested accelerator stays on screen, but the
    // previous binding still opens the palette.
    setHotkeyFailure({ hotkey: 'Cmd+Shift+X', error: 'already registered', kind: 'primary' });
    const { view, toggle } = await trayToggle();

    await waitFor(() => expect(paletteShortcutBound).toHaveBeenCalled());
    expect(toggle.disabled).toBe(false);
    expect(view.queryByTestId('menu-bar-required')).toBeNull();
  });
});

describe('SettingsView Advanced tab — capability table', () => {
  it('starts the assisted grant from the auto-paste row on macOS', async () => {
    const { container } = await openAdvancedTab(macosCapabilities());
    const grant = container.querySelector('.capability-grant-link') as HTMLButtonElement;
    await fireEvent.click(grant);
    await waitFor(() => expect(openPermissionsWindow).toHaveBeenCalledWith(true));
  });

  it('says it could not check, with a re-check, when the macOS probe timed out', async () => {
    vi.mocked(getPermissions).mockResolvedValue([
      { kind: 'accessibility', state: 'denied', reasonCode: 'probe_timed_out' },
    ]);
    const { container, findByText } = await openAdvancedTab(macosCapabilities());
    const status = await findByText('Couldn’t check');
    expect(status.getAttribute('data-status')).toBe('unchecked');
    expect(container.querySelector('.capability-grant-link')).toBeNull();
    const recheck = container.querySelector('.capability-recheck-link') as HTMLButtonElement;
    vi.mocked(getPermissions).mockResolvedValue([{ kind: 'accessibility', state: 'granted' }]);
    await fireEvent.click(recheck);
    await waitFor(() => expect(container.querySelector('.capability-recheck-link')).toBeNull());
  });

  it('does not keep an earlier grant "Available" once a re-check fails', async () => {
    vi.mocked(getPermissions).mockResolvedValue([{ kind: 'accessibility', state: 'granted' }]);
    const { container, findByText } = await openAdvancedTab(macosCapabilities());
    await waitFor(() =>
      expect(
        readCapabilityTable(container).rows.find((r) => r.label === 'Auto-paste')?.status,
      ).toBe(STATUS_BADGE.available),
    );
    // The store keeps the granted snapshot; only the error is new.
    settingsState.permissionsErrorMessage = 'probe failed';
    const status = await findByText('Couldn’t check');
    expect(status.getAttribute('data-status')).toBe('unchecked');
    expect(container.querySelector('.capability-recheck-link')).not.toBeNull();
  });

  it('keeps the wtype install hint as text on Linux, with no grant button', async () => {
    const { container } = await openAdvancedTab({
      ...linuxWaylandCapabilities(),
      autoPaste: {
        status: 'requiresExternalTool',
        tool: 'wtype',
        installHint: 'Install the wtype package',
      },
    });
    const autoPaste = readCapabilityTable(container).rows.find((r) => r.label === 'Auto-paste');
    expect(autoPaste?.hasGrantButton).toBe(false);
    expect(autoPaste?.status).toBe(STATUS_BADGE.requiresExternalTool);
    expect(autoPaste?.detail).toBe('Install the wtype package');
  });

  it('renders macOS capabilities — every cap available except Accessibility-gated auto-paste', async () => {
    const { container } = await openAdvancedTab(macosCapabilities());
    const table = readCapabilityTable(container);

    expect(table.platform).toBe('macos');
    expect(table.tier).toBe('supported');
    expect(table.rows.map((r) => r.label)).toEqual([...CAPABILITY_LABELS]);

    // Auto-paste is the only Permission-gated cap on macOS. The row carries
    // no free-form text — just the "Allow…" button that opens the
    // permissions window.
    const autoPaste = table.rows.find((r) => r.label === 'Auto-paste');
    expect(autoPaste?.status).toBe(STATUS_BADGE.requiresPermission);
    expect(autoPaste?.detail).toBe('');
    expect(autoPaste?.hasGrantButton).toBe(true);

    // Every other cap should be `Available`.
    const others = table.rows.filter((r) => r.label !== 'Auto-paste');
    for (const row of others) {
      expect(row.status, `${row.label} should be Available on macOS`).toBe(STATUS_BADGE.available);
    }
  });

  it('flips Auto-paste to Available when Accessibility is granted', async () => {
    // The backend capability matrix is intentionally static — it only
    // reports "the OS could do it, given the Accessibility permission",
    // and is unaware of the live grant state. Merging the
    // `PermissionChecker` snapshot in the view layer is what turns the
    // row from "Needs permission" into "Available" once the user has
    // actually toggled Accessibility on in System Settings; this test
    // pins that merge so a regression cannot silently strand the row at
    // "Needs permission" while real paste flows succeed.
    const grantedAccessibility: PermissionStatus = {
      kind: 'accessibility',
      state: 'granted',
    };
    vi.mocked(getPermissions).mockResolvedValue([grantedAccessibility]);

    const { container } = await openAdvancedTab(macosCapabilities());

    // The capability table mounts as soon as `getCapabilities` resolves,
    // but `getPermissions` rides a separate promise — wait for the
    // merged badge to land instead of asserting synchronously.
    await waitFor(() => {
      const table = readCapabilityTable(container);
      const autoPaste = table.rows.find((r) => r.label === 'Auto-paste');
      expect(autoPaste?.status).toBe(STATUS_BADGE.available);
      // The "requires permission" detail string must also disappear so
      // the row reads cleanly as `Available` without trailing
      // onboarding-style hint text.
      expect(autoPaste?.detail).toBe('');
    });
  });

  it('shows a per-app grant as such, with a way to change the apps', async () => {
    vi.mocked(getPermissions).mockResolvedValue([{ kind: 'accessibility', state: 'limited' }]);
    const { container, getByRole } = await openAdvancedTab(macosCapabilities());
    await waitFor(() => {
      const autoPaste = readCapabilityTable(container).rows.find((r) => r.label === 'Auto-paste');
      expect(autoPaste?.status).toBe(en.permissionsWindow.limited);
    });
    expect(getByRole('button', { name: en.settings.general.autoPasteChangeApps })).toBeTruthy();
  });

  it('renders Windows capabilities — permissions UI Unsupported, updates Available', async () => {
    const { container } = await openAdvancedTab(windowsCapabilities());
    const table = readCapabilityTable(container);

    expect(table.platform).toBe('windows');
    expect(table.tier).toBe('supported');

    const expectedStatus: Record<string, string> = {
      'Capture text': STATUS_BADGE.available,
      'Capture image': STATUS_BADGE.available,
      'Capture files': STATUS_BADGE.available,
      'Write text': STATUS_BADGE.available,
      'Write image': STATUS_BADGE.available,
      'Multi-representation copy-back': STATUS_BADGE.available,
      'Auto-paste': STATUS_BADGE.available,
      'Global hotkey': STATUS_BADGE.available,
      'Frontmost app': STATUS_BADGE.available,
      'Permissions UI': STATUS_BADGE.unsupported,
      'Update check': STATUS_BADGE.available,
      'Preview (Quick Look)': STATUS_BADGE.unsupported,
    };
    for (const row of table.rows) {
      expect(row.status, `unexpected badge for ${row.label}`).toBe(expectedStatus[row.label]);
    }

    // The unsupported reasons should surface as detail text — the
    // onboarding UI reads these to explain why a feature is greyed out.
    const permissions = table.rows.find((r) => r.label === 'Permissions UI');
    expect(permissions?.detail).toContain('permission UI');
  });

  it('renders Linux Wayland capabilities — experimental tier, auto-paste off by default, global hotkey unsupported', async () => {
    const { container } = await openAdvancedTab(linuxWaylandCapabilities());
    const table = readCapabilityTable(container);

    expect(table.platform).toBe('linuxWayland');
    expect(table.tier).toBe('experimental');

    const expectedStatus: Record<string, string> = {
      'Capture text': STATUS_BADGE.available,
      'Capture image': STATUS_BADGE.available,
      'Capture files': STATUS_BADGE.available,
      'Write text': STATUS_BADGE.available,
      'Write image': STATUS_BADGE.available,
      'Multi-representation copy-back': STATUS_BADGE.available,
      'Auto-paste': STATUS_BADGE.unsupported,
      'Global hotkey': STATUS_BADGE.unsupported,
      'Frontmost app': STATUS_BADGE.unsupported,
      'Permissions UI': STATUS_BADGE.unsupported,
      'Update check': STATUS_BADGE.available,
      'Preview (Quick Look)': STATUS_BADGE.unsupported,
    };
    for (const row of table.rows) {
      expect(row.status, `unexpected badge for ${row.label}`).toBe(expectedStatus[row.label]);
    }

    // Auto-paste is off by default on Linux: the row explains the opt-in
    // instead of the wtype hint, which only applies once the process opted
    // in.
    const autoPaste = table.rows.find((r) => r.label === 'Auto-paste');
    expect(autoPaste?.detail).toContain('NAGORI_LINUX_AUTO_PASTE');
    expect(autoPaste?.hasGrantButton).toBe(false);

    // Global hotkey explanation covers the X11-only upstream constraint
    // that motivates the README's Linux footnote.
    const globalHotkey = table.rows.find((r) => r.label === 'Global hotkey');
    expect(globalHotkey?.detail).toContain('X11-only');
  });
});

const cliStatus = (overrides: Partial<CliInstallStatus> = {}): CliInstallStatus => ({
  supported: true,
  bundled: true,
  installed: false,
  installedPath: '/Users/me/.local/bin/nagori',
  binDir: '/Users/me/.local/bin',
  onPath: false,
  ...overrides,
});

const openCliTab = async () => {
  const view = render(SettingsView);
  const cliTab = await view.findByRole('tab', { name: 'CLI' });
  await fireEvent.click(cliTab);
  return view;
};

describe('SettingsView CLI install', () => {
  it('offers an install button when the bundled CLI is present but not yet linked', async () => {
    vi.mocked(cliInstallStatus).mockResolvedValue(cliStatus());
    const { findByRole, findByText } = await openCliTab();

    await findByText('The nagori command-line tool is not installed yet.');
    const button = await findByRole('button', { name: 'Install nagori CLI' });
    expect(button).toBeTruthy();
    expect(installCli).not.toHaveBeenCalled();
  });

  it('links the CLI and surfaces the PATH hint when ~/.local/bin is not on PATH', async () => {
    // First probe (CLI tab open) sees nothing installed; the post-install
    // refresh reports the freshly created symlink so the persistent
    // "not on PATH" block — including the export snippet — renders.
    vi.mocked(cliInstallStatus)
      .mockResolvedValueOnce(cliStatus())
      .mockResolvedValueOnce(cliStatus({ installed: true, onPath: false }));
    vi.mocked(installCli).mockResolvedValue({
      installedPath: '/Users/me/.local/bin/nagori',
      binDir: '/Users/me/.local/bin',
      sourcePath: '/Applications/Nagori.app/Contents/MacOS/nagori',
      onPath: false,
    });
    const { findByRole, findByText } = await openCliTab();

    const button = await findByRole('button', { name: 'Install nagori CLI' });
    await fireEvent.click(button);

    await waitFor(() => {
      expect(installCli).toHaveBeenCalled();
    });
    await findByText(/Add the directory below to your PATH/);
    await findByText('export PATH="$HOME/.local/bin:$PATH"');
  });

  it('confirms a clean install without the PATH hint when the directory is already on PATH', async () => {
    vi.mocked(cliInstallStatus).mockResolvedValue(cliStatus());
    vi.mocked(installCli).mockResolvedValue({
      installedPath: '/Users/me/.local/bin/nagori',
      binDir: '/Users/me/.local/bin',
      sourcePath: '/Applications/Nagori.app/Contents/MacOS/nagori',
      onPath: true,
    });
    const { findByRole, findByText, queryByText } = await openCliTab();

    const button = await findByRole('button', { name: 'Install nagori CLI' });
    await fireEvent.click(button);

    await findByText('Installed nagori to /Users/me/.local/bin/nagori.');
    expect(queryByText('export PATH="$HOME/.local/bin:$PATH"')).toBeNull();
  });

  it('explains that the bundled CLI is missing in development builds', async () => {
    vi.mocked(cliInstallStatus).mockResolvedValue(cliStatus({ bundled: false }));
    const { findByText, queryByRole } = await openCliTab();

    await findByText('The bundled CLI ships only with the packaged app, not development builds.');
    expect(queryByRole('button', { name: 'Install nagori CLI' })).toBeNull();
  });

  it('falls back to manual guidance on platforms without one-click install', async () => {
    vi.mocked(cliInstallStatus).mockResolvedValue(cliStatus({ supported: false }));
    const { findByText, queryByRole } = await openCliTab();

    await findByText(/One-click install is not available on this platform/);
    expect(queryByRole('button', { name: 'Install nagori CLI' })).toBeNull();
  });
});

describe('SettingsView update check', () => {
  const updateInfo = { version: '9.9.9', currentVersion: '0.2.0', downloadSupported: true };

  it('opens the release page through the backend instead of a webview link', async () => {
    vi.mocked(checkForUpdates).mockResolvedValue(updateInfo);
    const view = await openAdvancedTab(macosCapabilities());

    await fireEvent.click(view.getByRole('button', { name: 'Check now' }));
    const viewRelease = await view.findByRole('button', { name: 'View release' });
    // A plain `<a target="_blank">` is a no-op in the Tauri webview.
    expect(view.container.querySelector('a[target="_blank"]')).toBeNull();

    await fireEvent.click(viewRelease);
    expect(openReleasePage).toHaveBeenCalledWith('9.9.9');
  });

  it('surfaces an error when the release page cannot be opened', async () => {
    vi.mocked(checkForUpdates).mockResolvedValue(updateInfo);
    vi.mocked(openReleasePage).mockRejectedValueOnce({
      code: 'internal_error',
      message: 'open(1) exited with 1',
    });
    const view = await openAdvancedTab(macosCapabilities());

    await fireEvent.click(view.getByRole('button', { name: 'Check now' }));
    await fireEvent.click(await view.findByRole('button', { name: 'View release' }));

    expect(await view.findByRole('alert')).toBeTruthy();
  });

  it('installs the confirmed update and reports download progress', async () => {
    vi.mocked(checkForUpdates).mockResolvedValue(updateInfo);
    const slot: { handler?: (payload: UpdateProgress) => void } = {};
    vi.mocked(subscribe).mockImplementation((event, handler) => {
      if (event === 'nagori://update_progress') {
        slot.handler = handler;
      }
      return () => {};
    });
    // A successful install restarts the app, so the promise never settles.
    vi.mocked(installUpdate).mockReturnValueOnce(new Promise(() => {}));
    const view = await openAdvancedTab(macosCapabilities());

    await fireEvent.click(view.getByRole('button', { name: 'Check now' }));
    const install = await view.findByRole('button', { name: 'Install and restart' });
    expect(view.getByText(/allow auto-paste again in System Settings/)).toBeTruthy();

    await fireEvent.click(install);
    expect(installUpdate).toHaveBeenCalledWith('9.9.9');
    expect((install as HTMLButtonElement).disabled).toBe(true);
    expect((view.getByRole('button', { name: 'Check now' }) as HTMLButtonElement).disabled).toBe(
      true,
    );
    expect(view.getByRole('status').textContent).toBe('Downloading update…');

    slot.handler?.({ phase: 'downloading', downloaded: 50, total: 200 });
    await waitFor(() => {
      expect(view.getByRole('status').textContent).toBe('Downloading update… 25%');
    });
    slot.handler?.({ phase: 'installing' });
    await waitFor(() => {
      expect(view.getByRole('status').textContent).toBe(
        'Installing update — Nagori will restart shortly.',
      );
    });
  });

  it('surfaces an install failure and lets the user retry', async () => {
    vi.mocked(checkForUpdates).mockResolvedValue(updateInfo);
    vi.mocked(installUpdate).mockRejectedValueOnce({
      code: 'update_changed',
      message: 'the available update changed to 9.9.10; check for updates again',
    });
    const view = await openAdvancedTab(macosCapabilities());

    await fireEvent.click(view.getByRole('button', { name: 'Check now' }));
    const install = await view.findByRole('button', { name: 'Install and restart' });
    await fireEvent.click(install);

    const alert = await view.findByRole('alert');
    expect(alert.textContent).toBe('The available update changed. Check for updates again.');
    expect((install as HTMLButtonElement).disabled).toBe(false);
    expect(view.queryByRole('status')).toBeNull();
  });

  it('offers only the GitHub download when the install cannot update in place', async () => {
    vi.mocked(checkForUpdates).mockResolvedValue({ ...updateInfo, downloadSupported: false });
    const view = await openAdvancedTab(linuxWaylandCapabilities());

    await fireEvent.click(view.getByRole('button', { name: 'Check now' }));
    await view.findByRole('button', { name: 'Download from GitHub' });
    expect(view.queryByRole('button', { name: 'Install and restart' })).toBeNull();
  });
});
