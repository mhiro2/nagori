// Accessibility permission helpers shared by the palette chip, the Settings
// auto-paste row and the App-level grant toast: the 5-state UI model and a
// one-shot refresh.

import { refreshSettings } from '../stores/settings.svelte';
import { isTauri } from './tauri';
import type { OnboardingSettings, PermissionStatus, Platform } from './types';

// Frontend-derived UI state. Backend hands us `granted | denied | notDetermined
// | unsupported`; the UI needs a finer split that distinguishes
// `NotRequested` (we have not asked the OS yet) from `PromptShownNotGranted`
// (we asked once but the user dismissed/denied) and `RevokedAfterGranted` (a
// prior grant has since flipped off).
export type PermissionUiState =
  | 'NotRequested'
  | 'PromptShownNotGranted'
  | 'Granted'
  // Allowed for the apps the user chose only (macOS 27.3): auto-paste works
  // there and stays a copy elsewhere. Not a missing grant.
  | 'Limited'
  | 'RevokedAfterGranted'
  | 'Unavailable';

export const resolvePermissionUiState = (
  status: PermissionStatus | undefined,
  onboarding: OnboardingSettings | undefined,
  platform: Platform | undefined,
): PermissionUiState => {
  // Treat a missing capability snapshot the same as an unsupported platform
  // — there is nothing actionable for the user.
  if (platform === 'unsupported') return 'Unavailable';
  // Windows needs no grant and Linux's `wtype` is not one: with no record
  // yet there is nothing to ask for, so never report `NotRequested` there.
  if (status === undefined) {
    return platform === 'windows' || platform === 'linuxWayland' ? 'Unavailable' : 'NotRequested';
  }
  if (status.state === 'unsupported') return 'Unavailable';
  if (status.state === 'granted') return 'Granted';
  if (status.state === 'limited') return 'Limited';
  // Non-macOS surfaces never drive the TCC dance: Windows reports a synthetic
  // granted (handled above) and the Wayland helper just reports denied when
  // `wtype` is missing. In either case the actionable copy is "install the
  // helper" / "no permission needed", not the macOS retry messaging.
  if (platform === 'windows' || platform === 'linuxWayland') return 'Unavailable';
  // A prior grant is the strongest signal: even if backend currently reports
  // `denied` or `notDetermined`, we know the user once trusted the app and is
  // most likely toggling it off intentionally / hit a TCC identity reset.
  if (onboarding?.accessibilityFirstGrantedAt != null) return 'RevokedAfterGranted';
  if (onboarding?.accessibilityPromptedAt != null) return 'PromptShownNotGranted';
  if (status.state === 'denied') return 'PromptShownNotGranted';
  return 'NotRequested';
};

// Re-read settings and permissions once, e.g. when the Settings window comes
// back into focus or the user presses "Check again". The permissions window
// keeps its own watch in Rust; this only refreshes the shared store.
export const refreshPermissionsOnce = async (): Promise<void> => {
  if (!isTauri()) return;
  try {
    await refreshSettings();
  } catch {
    // refreshSettings already routes errors into the store.
  }
};
