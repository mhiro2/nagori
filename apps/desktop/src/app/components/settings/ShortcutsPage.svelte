<script lang="ts">
  import type { Messages } from '../../lib/i18n/locales/en';
  import { defaultPaletteAccelerator } from '../../lib/keybindings';
  import type {
    AppSettings,
    PaletteHotkeyAction,
    PlatformCapabilities,
    SecondaryHotkeyAction,
  } from '../../lib/types';
  import HotkeyInput from '../HotkeyInput.svelte';
  import SettingsRow from './SettingsRow.svelte';
  import SettingsSection from './SettingsSection.svelte';

  type Props = {
    settings: AppSettings;
    capabilities: PlatformCapabilities | null;
    hotkeyError: string | undefined;
    t: Messages;
    paletteHotkeyActions: readonly PaletteHotkeyAction[];
    secondaryHotkeyActions: readonly SecondaryHotkeyAction[];
    onGlobalHotkeyChange: (next: string) => void;
    onPaletteHotkeyChange: (action: PaletteHotkeyAction, next: string) => void;
    onSecondaryHotkeyChange: (action: SecondaryHotkeyAction, next: string) => void;
  };

  const {
    settings,
    capabilities,
    hotkeyError,
    t,
    paletteHotkeyActions,
    secondaryHotkeyActions,
    onGlobalHotkeyChange,
    onPaletteHotkeyChange,
    onSecondaryHotkeyChange,
  }: Props = $props();

  const uid = $props.id();
  const globalHotkeyId = `${uid}-global-hotkey`;

  const sub = (template: string, action: string): string => template.replace('{action}', action);
</script>

<SettingsSection title={t.settings.shortcuts.openPaletteSection}>
  <SettingsRow label={t.settings.capture.hotkey} controlId={globalHotkeyId}>
    <HotkeyInput
      id={globalHotkeyId}
      value={settings.globalHotkey}
      platform={capabilities?.platform}
      target="tauri-global"
      placeholder={t.settings.hotkeys.placeholder}
      recordingLabel={t.settings.hotkeys.recordingHint}
      recordingCancelHint={t.settings.hotkeys.recordingCancelHint}
      clearLabel={t.settings.hotkeys.clearAriaLabel}
      onChange={onGlobalHotkeyChange}
    />
    {#snippet below()}
      {#if hotkeyError}
        <p class="error" role="alert">{hotkeyError}</p>
      {/if}
    {/snippet}
  </SettingsRow>
</SettingsSection>

<SettingsSection title={t.settings.hotkeys.paletteHeading}>
  {#each paletteHotkeyActions as action (action)}
    {@const label =
      action === 'paste-as-plain' && !settings.autoPasteEnabled
        ? t.settings.hotkeys.copyAsAction
        : t.settings.hotkeys.paletteActions[action]}
    {@const def = defaultPaletteAccelerator(action, capabilities?.platform)}
    <SettingsRow {label}>
      <HotkeyInput
        value={settings.paletteHotkeys[action] ?? ''}
        platform={capabilities?.platform}
        target="palette-binding"
        variant={def !== null ? 'palette' : 'palette-optional'}
        defaultDisplay={def}
        ariaLabel={sub(t.settings.hotkeys.fieldAriaLabel, label)}
        placeholder={t.settings.hotkeys.placeholder}
        recordingLabel={t.settings.hotkeys.recordingHint}
        recordingCancelHint={t.settings.hotkeys.recordingCancelHint}
        clearLabel={t.settings.hotkeys.clearAriaLabel}
        defaultMarker={t.settings.hotkeys.defaultMarker}
        notSet={t.settings.hotkeys.notSet}
        restoreText={t.settings.hotkeys.reset}
        restoreLabel={sub(t.settings.hotkeys.restoreDefault, label)}
        removeLabel={sub(t.settings.hotkeys.removeShortcut, label)}
        onChange={(next) => onPaletteHotkeyChange(action, next)}
      />
    </SettingsRow>
  {/each}
</SettingsSection>

<SettingsSection
  title={t.settings.hotkeys.secondaryHeading}
  description={t.settings.hotkeys.secondaryHelp}
>
  {#each secondaryHotkeyActions as action (action)}
    {@const label = t.settings.hotkeys.secondaryActions[action]}
    <SettingsRow {label}>
      <HotkeyInput
        value={settings.secondaryHotkeys[action] ?? ''}
        platform={capabilities?.platform}
        target="tauri-global"
        variant="secondary"
        ariaLabel={sub(t.settings.hotkeys.fieldAriaLabel, label)}
        placeholder={t.settings.hotkeys.placeholder}
        recordingLabel={t.settings.hotkeys.recordingHint}
        recordingCancelHint={t.settings.hotkeys.recordingCancelHint}
        clearLabel={t.settings.hotkeys.clearAriaLabel}
        notSet={t.settings.hotkeys.notSet}
        removeLabel={sub(t.settings.hotkeys.disableShortcut, label)}
        onChange={(next) => onSecondaryHotkeyChange(action, next)}
      />
    </SettingsRow>
  {/each}
</SettingsSection>

<style>
  .error {
    margin: 0;
    color: var(--danger);
    line-height: 1.4;
  }
</style>
