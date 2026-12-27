<script lang="ts">
  import type { Messages } from '../../lib/i18n/locales/en';
  import { refreshPermissionsOnce, resolvePermissionUiState } from '../../lib/permissions';
  import {
    CONTENT_KINDS,
    type AppSettings,
    type ContentKind,
    type PasteFormat,
    type PlatformCapabilities,
  } from '../../lib/types';
  import { accessibilityState, settingsState } from '../../stores/settings.svelte';
  import HistoryRetention from './HistoryRetention.svelte';
  import SettingsRow from './SettingsRow.svelte';
  import SettingsSection from './SettingsSection.svelte';
  import SettingsToggle from './SettingsToggle.svelte';

  type Props = {
    settings: AppSettings;
    capabilities: PlatformCapabilities | null;
    paletteHotkeyFailed: boolean;
    t: Messages;
    debounceNumberMs: number;
    scheduleSave: (delay: number) => void;
    // Where "Allow…" under the auto-paste row takes the user.
    onGrantAccessibility: () => void;
  };

  let {
    settings = $bindable(),
    capabilities,
    paletteHotkeyFailed,
    t,
    debounceNumberMs,
    scheduleSave,
    onGrantAccessibility,
  }: Props = $props();

  const toggleCaptureKind = (kind: ContentKind, enabled: boolean): void => {
    const next = new Set(settings.captureKinds);
    if (enabled) next.add(kind);
    else next.delete(kind);
    settings.captureKinds = CONTENT_KINDS.filter((candidate) => next.has(candidate));
    scheduleSave(0);
  };

  const uid = $props.id();
  const ids = {
    capture: `${uid}-capture`,
    autoPaste: `${uid}-auto-paste`,
    pasteFormat: `${uid}-paste-format`,
    autoLaunch: `${uid}-auto-launch`,
    menuBar: `${uid}-menu-bar`,
  };

  const paletteShortcutUnavailable = $derived(
    paletteHotkeyFailed ||
      settings.globalHotkey.trim() === '' ||
      capabilities?.globalHotkey.status === 'unsupported',
  );
  const menuBarLocked = $derived(settings.showInMenuBar && paletteShortcutUnavailable);

  // The switch is the user's wish; what the OS still needs is a separate
  // fact, told in the row's description and only while the switch is on.
  // macOS waits on the Accessibility grant ("Allow…" opens the permissions
  // window); Linux (Wayland) waits on the `wtype` helper, which only the user
  // can install, so it gets the install hint and a re-check. Windows needs
  // nothing. A failed probe wins over any earlier answer: the store keeps the
  // last snapshot when a re-check fails, so an old "not granted" (or
  // "granted") must not be shown as if it were current.
  const needsPermission = $derived(
    settings.autoPasteEnabled && capabilities?.autoPaste.status === 'requiresPermission',
  );
  const needsTool = $derived(
    settings.autoPasteEnabled && capabilities?.autoPaste.status === 'requiresExternalTool',
  );
  const accessibility = $derived(accessibilityState());
  const accessibilityUiState = $derived(
    resolvePermissionUiState(accessibility, settings.onboarding, capabilities?.platform),
  );
  const permissionState = $derived.by(
    (): 'ok' | 'limited' | 'missing' | 'toolMissing' | 'unknown' => {
      if (!needsPermission && !needsTool) return 'ok';
      if (settingsState.permissionsErrorMessage !== undefined) return 'unknown';
      if (accessibility === undefined) return 'ok';
      if (accessibility.state === 'granted') return 'ok';
      // Allowed into the apps the user chose only: works there, copies elsewhere.
      if (accessibility.state === 'limited') return 'limited';
      // A probe that timed out (macOS or the `wtype` check) is "could not
      // tell", not "missing".
      if (accessibility.reasonCode === 'probe_timed_out') return 'unknown';
      if (needsTool) return 'toolMissing';
      if (
        accessibilityUiState === 'NotRequested' ||
        accessibilityUiState === 'PromptShownNotGranted' ||
        accessibilityUiState === 'RevokedAfterGranted'
      ) {
        return 'missing';
      }
      return 'ok';
    },
  );
  const autoPasteDescription = $derived(
    permissionState === 'missing'
      ? t.settings.general.autoPastePermissionNeeded
      : permissionState === 'limited'
        ? t.settings.general.autoPasteLimited
        : permissionState === 'toolMissing'
          ? t.settings.general.autoPasteToolNeeded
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
      {:else if permissionState === 'limited'}
        <button
          type="button"
          class="settings-button pill"
          data-testid="auto-paste-change-apps"
          onclick={onGrantAccessibility}
        >
          {t.settings.general.autoPasteChangeApps}
        </button>
      {:else if permissionState === 'unknown' || permissionState === 'toolMissing'}
        <button
          type="button"
          class="settings-button pill"
          data-testid={
            permissionState === 'toolMissing'
              ? 'auto-paste-tool-recheck'
              : 'auto-paste-permission-unknown'
          }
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
</SettingsSection>

<SettingsSection
  title={t.settings.capture.captureKinds}
  description={t.settings.capture.captureKindsHelp}
>
  <div class="kind-grid" role="group" aria-label={t.settings.capture.captureKinds}>
    {#each CONTENT_KINDS as kind (kind)}
      <label class="kind">
        <input
          type="checkbox"
          checked={settings.captureKinds.includes(kind)}
          onchange={(e) => toggleCaptureKind(kind, (e.target as HTMLInputElement).checked)}
        />
        {t.settings.capture.captureKindOptions[kind]}
      </label>
    {/each}
  </div>
</SettingsSection>

<HistoryRetention bind:settings {t} {debounceNumberMs} {scheduleSave} />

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
  .kind-grid {
    display: grid;
    padding: 0.75rem;
    grid-template-columns: repeat(auto-fill, minmax(8.5rem, 1fr));
    gap: 0.65rem 0.75rem;
  }
  .kind {
    display: flex;
    align-items: center;
    gap: 0.45rem;
    font-size: 0.9286rem;
  }
  .kind input {
    accent-color: var(--accent);
  }

  .reason {
    margin: 0;
    color: var(--muted);
    line-height: 1.4;
  }
</style>
