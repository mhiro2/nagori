<script lang="ts">
  import type { Messages } from '../../lib/i18n/locales/en';
  import type { AppSettings, CliInstallStatus } from '../../lib/types';
  import SettingsRow from './SettingsRow.svelte';
  import SettingsSection from './SettingsSection.svelte';
  import SettingsToggle from './SettingsToggle.svelte';

  type Props = {
    settings: AppSettings;
    t: Messages;
    cliStatus: CliInstallStatus | null;
    cliInstalling: boolean;
    cliStatusMessage: string | undefined;
    cliStatusKind: 'info' | 'error';
    scheduleSave: (delay: number) => void;
    runCliInstall: () => Promise<void>;
  };

  let {
    settings = $bindable(),
    t,
    cliStatus,
    cliInstalling,
    cliStatusMessage,
    cliStatusKind,
    scheduleSave,
    runCliInstall,
  }: Props = $props();

  const uid = $props.id();
  const ipcId = `${uid}-ipc`;

  // The install row's state line: why it cannot be installed here, or
  // where it is linked. The action sits beside it.
  const installState = $derived.by((): string | undefined => {
    if (!cliStatus) return undefined;
    if (!cliStatus.supported) return t.settings.cli.install.unsupported;
    if (!cliStatus.bundled) return t.settings.cli.install.unavailable;
    return cliStatus.installed
      ? t.settings.cli.install.statusInstalled.replace('{path}', cliStatus.installedPath)
      : t.settings.cli.install.statusNotInstalled;
  });
  const canInstall = $derived(cliStatus?.supported === true && cliStatus.bundled);
</script>

<SettingsSection>
  <SettingsRow label={t.settings.cli.ipcEnabled} controlId={ipcId}>
    <SettingsToggle
      id={ipcId}
      bind:checked={settings.cliIpcEnabled}
      onchange={() => scheduleSave(0)}
    />
  </SettingsRow>
</SettingsSection>

<SettingsSection description={t.settings.cli.install.help}>
  <SettingsRow label={t.settings.cli.install.legend} description={installState}>
    {#if canInstall && cliStatus}
      <button
        type="button"
        class="settings-button"
        disabled={cliInstalling}
        onclick={runCliInstall}
      >
        {#if cliInstalling}
          {t.settings.cli.install.installing}
        {:else if cliStatus.installed}
          {t.settings.cli.install.reinstall}
        {:else}
          {t.settings.cli.install.button}
        {/if}
      </button>
    {/if}
    {#snippet below()}
      {#if canInstall && cliStatus?.installed && !cliStatus.onPath}
        <p class="muted">{t.settings.cli.install.notOnPath.replace('{dir}', cliStatus.binDir)}</p>
        <pre class="path-export"><code>{t.settings.cli.install.pathExport}</code></pre>
      {/if}
      {#if cliStatusMessage}
        <p class:muted={cliStatusKind !== 'error'} class:error={cliStatusKind === 'error'}>
          {cliStatusMessage}
        </p>
      {/if}
    {/snippet}
  </SettingsRow>
</SettingsSection>

<style>
  .muted,
  .error {
    margin: 0;
    line-height: 1.4;
  }
  .muted {
    color: var(--muted);
  }
  .error {
    color: var(--danger);
  }
  /* Selectable and wrapping, so the line can be copied as is. */
  .path-export {
    margin: 0;
    padding: 0.4rem 0.6rem;
    border-radius: 6px;
    background: var(--settings-control-solid);
    font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
    font-size: 0.8125rem;
    white-space: pre-wrap;
    word-break: break-all;
    user-select: all;
  }
</style>
