<script lang="ts">
  import type { Messages } from '../../lib/i18n/locales/en';
  import { refreshPermissionsOnce, resolvePermissionUiState } from '../../lib/permissions';
  import type { AppSettings, PasteFormat, PlatformCapabilities } from '../../lib/types';
  import { accessibilityState, settingsState } from '../../stores/settings.svelte';
  import SettingsRow from './SettingsRow.svelte';
  import SettingsSection from './SettingsSection.svelte';
  import SettingsToggle from './SettingsToggle.svelte';

  type Props = {
    settings: AppSettings;
    capabilities: PlatformCapabilities | null;
    paletteHotkeyFailed: boolean;
    t: Messages;
    scheduleSave: (delay: number) => void;
    // Where "Allow…" under the auto-paste row takes the user.
    onGrantAccessibility: () => void;
  };

  let {
    settings = $bindable(),
    capabilities,
    paletteHotkeyFailed,
    t,
    scheduleSave,
    onGrantAccessibility,
  }: Props = $props();

  const uid = $props.id();
  const ids = {
    capture: `${uid}-capture`,
    autoPaste: `${uid}-auto-paste`,
    pasteFormat: `${uid}-paste-format`,
    initialClipboard: `${uid}-initial-clipboard`,
    autoLaunch: `${uid}-auto-launch`,
    menuBar: `${uid}-menu-bar`,
  };

  const paletteShortcutUnavailable = $derived(
    paletteHotkeyFailed ||
      settings.globalHotkey.trim() === '' ||
      capabilities?.globalHotkey.status === 'unsupported',
  );
  const menuBarLocked = $derived(settings.showInMenuBar && paletteShortcutUnavailable);

  // The switch is the user's wish; the OS grant is a separate fact, told in
  // the row's description. Only a host whose auto-paste waits on a
  // permission says anything, and only while the switch is on. A failed
  // probe wins over any earlier answer: the store keeps the last snapshot
  // when a re-check fails, so an old "not granted" (or "granted") must not be
  // shown as if it were current.
  const needsPermission = $derived(
    settings.autoPasteEnabled && capabilities?.autoPaste.status === 'requiresPermission',
  );
  const accessibility = $derived(accessibilityState());
  const accessibilityUiState = $derived(
    resolvePermissionUiState(accessibility, settings.onboarding, capabilities?.platform),
  );
  const permissionState = $derived.by((): 'ok' | 'missing' | 'unknown' => {
    if (!needsPermission) return 'ok';
    if (settingsState.permissionsErrorMessage !== undefined) return 'unknown';
    if (accessibility === undefined) return 'ok';
    if (
      accessibilityUiState === 'NotRequested' ||
      accessibilityUiState === 'PromptShownNotGranted' ||
      accessibilityUiState === 'RevokedAfterGranted'
    ) {
      return 'missing';
    }
    return 'ok';
  });
  const autoPasteDescription = $derived(
    permissionState === 'missing'
      ? t.settings.general.autoPastePermissionNeeded
      : permissionState === 'unknown'
        ? t.settings.general.autoPastePermissionUnknown
        : t.settings.capture.autoPasteHelp,
  );
  const menuBarLabel = $derived(
    capabilities?.platform === 'macos'
      ? t.settings.integration.menuBarMacos
      : t.settings.integration.menuBar,
  );
</script>

<SettingsSection title={t.settings.general.recordingSection}>
  <SettingsRow label={t.settings.capture.enabled} controlId={ids.capture}>
    <SettingsToggle
      id={ids.capture}
      bind:checked={settings.captureEnabled}
      onchange={() => scheduleSave(0)}
    />
  </SettingsRow>

  <SettingsRow
    label={t.settings.capture.autoPaste}
    description={autoPasteDescription}
    controlId={ids.autoPaste}
    testId="auto-paste-row"
  >
    {#snippet children({ descriptionId })}
      {#if permissionState === 'missing'}
        <button
          type="button"
          class="settings-button pill"
          data-testid="auto-paste-permission"
          onclick={onGrantAccessibility}
        >
          {t.settings.general.autoPastePermissionGrant}
        </button>
      {:else if permissionState === 'unknown'}
        <button
          type="button"
          class="settings-button pill"
          data-testid="auto-paste-permission-unknown"
          onclick={() => void refreshPermissionsOnce()}
        >
          {t.settings.general.autoPastePermissionRecheck}
        </button>
      {/if}
      <SettingsToggle
        id={ids.autoPaste}
        bind:checked={settings.autoPasteEnabled}
        describedby={descriptionId}
        onchange={() => scheduleSave(0)}
      />
    {/snippet}
  </SettingsRow>

  <SettingsRow label={t.settings.capture.pasteFormatDefault} controlId={ids.pasteFormat}>
    <select
      id={ids.pasteFormat}
      bind:value={settings.pasteFormatDefault}
      onchange={(e) => {
        settings.pasteFormatDefault = (e.target as HTMLSelectElement).value as PasteFormat;
        scheduleSave(0);
      }}
    >
      <option value="preserve">{t.settings.capture.pasteFormatOptions.preserve}</option>
      <option value="plain_text">{t.settings.capture.pasteFormatOptions.plain_text}</option>
    </select>
  </SettingsRow>

  <SettingsRow label={t.settings.capture.captureInitialClipboard} controlId={ids.initialClipboard}>
    <SettingsToggle
      id={ids.initialClipboard}
      bind:checked={settings.captureInitialClipboardOnLaunch}
      onchange={() => scheduleSave(0)}
    />
  </SettingsRow>
</SettingsSection>

<SettingsSection title={t.settings.general.startupSection}>
  <SettingsRow label={t.settings.integration.autoLaunch} controlId={ids.autoLaunch}>
    <SettingsToggle
      id={ids.autoLaunch}
      bind:checked={settings.autoLaunch}
      onchange={() => scheduleSave(0)}
    />
  </SettingsRow>

  <SettingsRow label={menuBarLabel} controlId={ids.menuBar} disabled={menuBarLocked}>
    <SettingsToggle
      id={ids.menuBar}
      bind:checked={settings.showInMenuBar}
      disabled={menuBarLocked}
      describedby={paletteShortcutUnavailable ? `${uid}-menu-bar-required` : undefined}
      onchange={() => scheduleSave(0)}
    />
    {#snippet below()}
      {#if paletteShortcutUnavailable}
        <p class="reason" id="{uid}-menu-bar-required" data-testid="menu-bar-required">
          {t.settings.integration.menuBarRequired}
        </p>
      {/if}
    {/snippet}
  </SettingsRow>
</SettingsSection>

<style>
  .reason {
    margin: 0;
    color: var(--muted);
    line-height: 1.4;
  }
</style>
