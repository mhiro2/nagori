<script lang="ts">
  import type { Messages } from '../../lib/i18n/locales/en';
  import {
    defaultPaletteAccelerator,
    formatBinding,
    type GlobalShortcut,
    type HotkeyOwner,
    type PaletteAction,
    type PaletteHotkeyOverrides,
    type PaletteHotkeyProblem,
    paletteHotkeyProblem,
  } from '../../lib/keybindings';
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
    onGlobalHotkeyChange: (next: string | undefined) => void;
    onPaletteHotkeyChange: (action: PaletteHotkeyAction, next: string | undefined) => void;
    onSecondaryHotkeyChange: (action: SecondaryHotkeyAction, next: string | undefined) => void;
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
  const platform = $derived(capabilities?.platform);

  const paletteLabel = (action: PaletteHotkeyAction): string =>
    action === 'paste-as-plain' && !settings.autoPasteEnabled
      ? t.settings.hotkeys.copyAsAction
      : t.settings.hotkeys.paletteActions[action];

  // Names for the keys no setting can change, for telling the user what a
  // refused chord already does.
  const FIXED_LABELS: Partial<Record<PaletteAction, keyof Messages['keybindings']>> = {
    'select-next': 'selectNext',
    'select-prev': 'selectPrev',
    'select-first': 'selectFirst',
    'select-last': 'selectLast',
    confirm: 'confirm',
    'clear-history': 'clearHistory',
    'open-settings': 'openSettings',
    'multi-select-all': 'selectAll',
    'multi-extend-next': 'extendNext',
    'multi-extend-prev': 'extendPrev',
    'preview-quick-look': 'quickLook',
    close: 'close',
  };
  const ownerLabel = (owner: HotkeyOwner): string => {
    if (owner.kind === 'setting') return paletteLabel(owner.action);
    if (owner.kind === 'global') {
      return owner.action === 'open-palette'
        ? t.settings.capture.hotkey
        : t.settings.hotkeys.secondaryActions[owner.action];
    }
    const key = FIXED_LABELS[owner.action];
    return key ? t.keybindings[key] : owner.action;
  };
  const problemText = (problem: PaletteHotkeyProblem): string => {
    const key = formatBinding(problem.binding, platform);
    return problem.kind === 'typing'
      ? t.settings.hotkeys.typingKey.replace('{key}', key)
      : t.settings.hotkeys.conflict
          .replace('{key}', key)
          .replace('{action}', ownerLabel(problem.owner));
  };

  // The global shortcuts, which take their keys before the palette sees them.
  const globals = $derived<GlobalShortcut[]>([
    { action: 'open-palette', accelerator: settings.globalHotkey },
    ...secondaryHotkeyActions.flatMap((action) => {
      const accelerator = settings.secondaryHotkeys[action];
      return accelerator ? [{ action, accelerator }] : [];
    }),
  ]);

  // The last value refused for a row; it stays shown until a change goes
  // through. Nothing else moves: the refused value is never stored, and the
  // binding that holds the chord keeps it.
  let refused = $state<{ action: PaletteHotkeyAction; problem: PaletteHotkeyProblem } | null>(null);

  // A new key, or a return to the default, must not land on a chord another
  // action already uses on this platform. Switching off can always go through.
  const changePaletteHotkey = (action: PaletteHotkeyAction, next: string | undefined): void => {
    const proposed: PaletteHotkeyOverrides = { ...settings.paletteHotkeys };
    if (next === undefined) delete proposed[action];
    else proposed[action] = next;
    const problem = paletteHotkeyProblem(proposed, action, platform, globals);
    if (problem) {
      refused = { action, problem };
      return;
    }
    refused = null;
    onPaletteHotkeyChange(action, next);
  };

  // A refused value for the row, else a collision already in the stored
  // settings (one saved by an earlier version, say), so the user can see
  // which binding to move.
  const rowProblem = (action: PaletteHotkeyAction): PaletteHotkeyProblem | null =>
    refused?.action === action
      ? refused.problem
      : paletteHotkeyProblem(settings.paletteHotkeys, action, platform, globals);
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
    {const label = $derived(paletteLabel(action))}
    {const def = $derived(defaultPaletteAccelerator(action, platform))}
    {const problem = $derived(rowProblem(action))}
    {const problemId = $derived(`${uid}-${action}-problem`)}
    <!-- Passed only while there is something to say, so a row without a
         problem keeps the usual height. -->
    {#snippet problemNote()}
      {#if problem}
        <p class="error" id={problemId} role={refused?.action === action ? 'alert' : undefined}>
          {problemText(problem)}
        </p>
      {/if}
    {/snippet}
    <SettingsRow
      {label}
      testId={`palette-hotkey-${action}`}
      below={problem ? problemNote : undefined}
    >
      <HotkeyInput
        value={settings.paletteHotkeys[action]}
        {platform}
        target="palette-binding"
        variant="palette"
        defaultDisplay={def}
        invalid={problem !== null}
        describedBy={problem ? problemId : undefined}
        ariaLabel={sub(t.settings.hotkeys.fieldAriaLabel, label)}
        placeholder={t.settings.hotkeys.placeholder}
        recordingLabel={t.settings.hotkeys.recordingHint}
        recordingCancelHint={t.settings.hotkeys.recordingCancelHint}
        clearLabel={t.settings.hotkeys.clearAriaLabel}
        defaultMarker={t.settings.hotkeys.defaultMarker}
        notSet={t.settings.hotkeys.notSet}
        offText={t.settings.hotkeys.off}
        restoreText={t.settings.hotkeys.reset}
        restoreLabel={sub(t.settings.hotkeys.restoreDefault, label)}
        disableLabel={sub(t.settings.hotkeys.disableShortcut, label)}
        removeLabel={sub(t.settings.hotkeys.removeShortcut, label)}
        onChange={(next) => changePaletteHotkey(action, next)}
      />
    </SettingsRow>
  {/each}
</SettingsSection>

<SettingsSection
  title={t.settings.hotkeys.secondaryHeading}
  description={t.settings.hotkeys.secondaryHelp}
>
  {#each secondaryHotkeyActions as action (action)}
    {const label = $derived(t.settings.hotkeys.secondaryActions[action])}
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
