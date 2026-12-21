import { beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('./tauri', () => ({
  isTauri: vi.fn(() => true),
}));

vi.mock('../stores/settings.svelte', () => ({
  refreshSettings: vi.fn(async () => undefined),
}));

import { refreshSettings } from '../stores/settings.svelte';
import { refreshPermissionsOnce, resolvePermissionUiState } from './permissions';
import { isTauri } from './tauri';
import type { OnboardingSettings, PermissionStatus, Platform } from './types';

const onboarding = (overrides: Partial<OnboardingSettings> = {}): OnboardingSettings => ({
  accessibilityPromptedAt: null,
  accessibilityFirstGrantedAt: null,
  completedAt: null,
  ...overrides,
});

const accessibility = (state: PermissionStatus['state']): PermissionStatus => ({
  kind: 'accessibility',
  state,
});

beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(isTauri).mockReturnValue(true);
});

describe('resolvePermissionUiState', () => {
  it('reports a grant for chosen apps as Limited, even after an earlier revoke', () => {
    const revoked = onboarding({ accessibilityFirstGrantedAt: '2026-01-01T00:00:00Z' });
    expect(resolvePermissionUiState(accessibility('limited'), revoked, 'macos')).toBe('Limited');
  });

  it('returns Unavailable when the platform itself is unsupported', () => {
    expect(
      resolvePermissionUiState(undefined, onboarding(), 'unsupported' satisfies Platform),
    ).toBe('Unavailable');
  });

  it('returns Unavailable off macOS when no record has arrived yet', () => {
    expect(resolvePermissionUiState(undefined, onboarding(), 'windows')).toBe('Unavailable');
    expect(resolvePermissionUiState(undefined, onboarding(), 'linuxWayland')).toBe('Unavailable');
  });

  it('returns NotRequested when the backend snapshot is missing', () => {
    expect(resolvePermissionUiState(undefined, onboarding(), 'macos')).toBe('NotRequested');
  });

  it('returns Unavailable when the backend marks the kind unsupported', () => {
    expect(resolvePermissionUiState(accessibility('unsupported'), onboarding(), 'macos')).toBe(
      'Unavailable',
    );
  });

  it('returns Granted when the backend reports a live grant', () => {
    expect(resolvePermissionUiState(accessibility('granted'), onboarding(), 'macos')).toBe(
      'Granted',
    );
  });

  it('returns RevokedAfterGranted when the user previously granted then turned it off', () => {
    expect(
      resolvePermissionUiState(
        accessibility('denied'),
        onboarding({
          accessibilityPromptedAt: '2024-01-01T00:00:00Z',
          accessibilityFirstGrantedAt: '2024-01-02T00:00:00Z',
        }),
        'macos',
      ),
    ).toBe('RevokedAfterGranted');
  });

  it('returns PromptShownNotGranted after the prompt has fired without a grant', () => {
    expect(
      resolvePermissionUiState(
        accessibility('notDetermined'),
        onboarding({ accessibilityPromptedAt: '2024-01-01T00:00:00Z' }),
        'macos',
      ),
    ).toBe('PromptShownNotGranted');
  });

  it('treats a backend denial without an onboarding marker as PromptShownNotGranted', () => {
    expect(resolvePermissionUiState(accessibility('denied'), onboarding(), 'macos')).toBe(
      'PromptShownNotGranted',
    );
  });

  it('returns NotRequested when nothing has happened yet', () => {
    expect(resolvePermissionUiState(accessibility('notDetermined'), onboarding(), 'macos')).toBe(
      'NotRequested',
    );
  });

  it('returns Granted on Windows where the daemon reports a synthetic grant', () => {
    // Windows does not gate global keyboard access behind a TCC-equivalent
    // prompt, so the daemon always reports `granted` — the resolver must
    // honour that before the non-macOS short-circuit kicks in.
    expect(resolvePermissionUiState(accessibility('granted'), onboarding(), 'windows')).toBe(
      'Granted',
    );
  });

  it('returns Unavailable on Windows when the backend reports anything but granted', () => {
    expect(resolvePermissionUiState(accessibility('denied'), onboarding(), 'windows')).toBe(
      'Unavailable',
    );
  });

  it('returns Unavailable on Linux Wayland regardless of the denied reason', () => {
    // The Wayland surface reports `denied` when the `wtype` helper is missing
    // — that is an install step, not a TCC retry, so we route to the same
    // Unavailable copy as Windows.
    expect(resolvePermissionUiState(accessibility('denied'), onboarding(), 'linuxWayland')).toBe(
      'Unavailable',
    );
  });

  it('returns Granted on Linux Wayland when the helper is present', () => {
    expect(resolvePermissionUiState(accessibility('granted'), onboarding(), 'linuxWayland')).toBe(
      'Granted',
    );
  });
});

describe('refreshPermissionsOnce', () => {
  it('skips IPC outside the Tauri runtime', async () => {
    vi.mocked(isTauri).mockReturnValue(false);
    await refreshPermissionsOnce();
    expect(refreshSettings).not.toHaveBeenCalled();
  });

  it('routes through refreshSettings inside Tauri', async () => {
    await refreshPermissionsOnce();
    expect(refreshSettings).toHaveBeenCalledTimes(1);
  });
});
