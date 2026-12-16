<script lang="ts">
  import type { Messages } from '../../lib/i18n/locales/en';
  import type {
    AppSettings,
    Capability,
    PlatformCapabilities,
    UpdateProgress,
  } from '../../lib/types';
  import { bytesToMib, mibToBytes } from './bytes';
  import SettingsRow from './SettingsRow.svelte';
  import SettingsSection from './SettingsSection.svelte';
  import SettingsToggle from './SettingsToggle.svelte';

  type CapabilityRowKey = keyof Messages['settings']['capabilities']['rows'];

  type CapabilityRow = {
    key: CapabilityRowKey;
    label: string;
    capability: Capability;
    unchecked?: boolean;
  };

  type Props = {
    settings: AppSettings;
    t: Messages;
    capabilities: PlatformCapabilities | null;
    capabilityRows: CapabilityRow[];
    updateChecking: boolean;
    updateStatus: string | undefined;
    updateStatusKind: 'info' | 'error';
    updateReleaseVersion: string | undefined;
    updateReleaseOpenError: string | undefined;
    updateDownloadSupported: boolean;
    updateInstalling: boolean;
    updateInstallProgress: UpdateProgress | undefined;
    updateInstallError: string | undefined;
    debounceNumberMs: number;
    scheduleSave: (delay: number) => void;
    runUpdateCheck: () => Promise<void>;
    openUpdateReleasePage: () => Promise<void>;
    runInstallUpdate: () => Promise<void>;
    capabilityStatusLabel: (capability: Capability) => string;
    capabilityDetail: (capability: Capability) => string;
    showGrantButton: (capability: Capability) => boolean;
    onGrantAccessibility: () => void;
    onRecheckPermission: () => void;
  };

  let {
    settings = $bindable(),
    t,
    capabilities,
    capabilityRows,
    updateChecking,
    updateStatus,
    updateStatusKind,
    updateReleaseVersion,
    updateReleaseOpenError,
    updateDownloadSupported,
    updateInstalling,
    updateInstallProgress,
    updateInstallError,
    debounceNumberMs,
    scheduleSave,
    runUpdateCheck,
    openUpdateReleasePage,
    runInstallUpdate,
    capabilityStatusLabel,
    capabilityDetail,
    showGrantButton,
    onGrantAccessibility,
    onRecheckPermission,
  }: Props = $props();

  const uid = $props.id();
  const ids = {
    autoCheck: `${uid}-auto-check`,
    maxBytes: `${uid}-max-bytes`,
    maxImageBytes: `${uid}-max-image-bytes`,
    pasteDelay: `${uid}-paste-delay`,
  };

  // Size fields take MiB; a value that is not a number yet (an empty field
  // mid-edit) leaves the stored byte count alone.
  const onMibInput = (event: Event, store: (bytes: number) => void): void => {
    const next = Number((event.target as HTMLInputElement).value);
    if (!Number.isFinite(next) || next < 0) return;
    store(mibToBytes(next));
    scheduleSave(debounceNumberMs);
  };

  const updateInstallStatus = $derived.by((): string => {
    const updates = t.settings.updates;
    if (updateInstallProgress?.phase === 'installing') return updates.installingUpdate;
    if (updateInstallProgress?.phase === 'downloading' && updateInstallProgress.total) {
      const percent = Math.min(
        100,
        Math.floor((updateInstallProgress.downloaded / updateInstallProgress.total) * 100),
      );
      return updates.downloadingProgress.replace('{percent}', String(percent));
    }
    return updates.downloading;
  });
</script>

<SettingsSection title={t.settings.updates.legend}>
  <SettingsRow label={t.settings.updates.autoCheck} controlId={ids.autoCheck}>
    <SettingsToggle
      id={ids.autoCheck}
      bind:checked={settings.autoUpdateCheck}
      onchange={() => scheduleSave(0)}
    />
  </SettingsRow>

  <SettingsRow label={t.settings.updates.channel} description={settings.updateChannel}>
    <button
      type="button"
      class="settings-button"
      disabled={updateChecking || updateInstalling}
      onclick={runUpdateCheck}
    >
      {updateChecking ? t.settings.updates.checking : t.settings.updates.checkNow}
    </button>
    {#snippet below()}
      {#if updateStatus}
        <div class="update-status">
          <p class:muted={updateStatusKind !== 'error'} class:error={updateStatusKind === 'error'}>
            {updateStatus}
          </p>
          {#if updateReleaseVersion}
            <button type="button" class="link" onclick={openUpdateReleasePage}>
              {updateDownloadSupported
                ? t.settings.updates.viewRelease
                : t.settings.updates.downloadManual}
            </button>
          {/if}
        </div>
        {#if updateReleaseOpenError}
          <p class="error" role="alert">{updateReleaseOpenError}</p>
        {/if}
        {#if updateReleaseVersion && updateDownloadSupported}
          <div class="install">
            <p class="muted">
              {t.settings.updates.installHelp}
              {#if capabilities?.platform === 'macos'}
                {t.settings.updates.installHelpMacos}
              {/if}
            </p>
            <button
              type="button"
              class="settings-button primary"
              disabled={updateInstalling}
              onclick={runInstallUpdate}
            >
              {t.settings.updates.installAndRestart}
            </button>
          </div>
          {#if updateInstalling}
            <p class="muted" role="status">{updateInstallStatus}</p>
          {/if}
          {#if updateInstallError}
            <p class="error" role="alert">{updateInstallError}</p>
          {/if}
        {/if}
      {/if}
    {/snippet}
  </SettingsRow>
</SettingsSection>

<SettingsSection title={t.settings.advanced.limitsSection}>
  <SettingsRow label={t.settings.retention.maxBytes} controlId={ids.maxBytes}>
    <input
      id={ids.maxBytes}
      class="wide"
      type="number"
      min="0"
      step="any"
      value={bytesToMib(settings.maxEntrySizeBytes)}
      oninput={(e) => onMibInput(e, (bytes) => (settings.maxEntrySizeBytes = bytes))}
    />
    <span class="unit">{t.settings.unitMib}</span>
  </SettingsRow>
  <SettingsRow
    label={t.settings.retention.maxImageBytes}
    description={t.settings.retention.maxImageBytesHelp}
    controlId={ids.maxImageBytes}
  >
    {#snippet children({ descriptionId })}
      <input
        id={ids.maxImageBytes}
        class="wide"
        type="number"
        min="0"
        step="any"
        aria-describedby={descriptionId}
        value={bytesToMib(settings.maxImageEntrySizeBytes)}
        oninput={(e) => onMibInput(e, (bytes) => (settings.maxImageEntrySizeBytes = bytes))}
      />
      <span class="unit">{t.settings.unitMib}</span>
    {/snippet}
  </SettingsRow>
  <SettingsRow label={t.settings.retention.pasteDelayMs} controlId={ids.pasteDelay}>
    <input
      id={ids.pasteDelay}
      type="number"
      min="0"
      max="1000"
      step="10"
      bind:value={settings.pasteDelayMs}
      oninput={() => scheduleSave(debounceNumberMs)}
    />
  </SettingsRow>
</SettingsSection>

{#if capabilities}
  <SettingsSection
    title={t.settings.capabilities.legend}
    description={t.settings.capabilities.help}
  >
    {#snippet headingTrailing()}
      <span class="capability-meta">
        <span>{t.settings.capabilities.platform}: {capabilities.platform}</span>
        <span>{t.settings.capabilities.tier}: {capabilities.tier}</span>
      </span>
    {/snippet}
    {#each capabilityRows as row (row.key)}
      <div class="capability-row">
        <div class="capability-text">
          <span class="capability-label">{row.label}</span>
          <span class="capability-detail">
            {#if row.unchecked}
              <button
                type="button"
                class="link capability-recheck-link"
                onclick={onRecheckPermission}
              >
                {t.settings.general.autoPastePermissionRecheck}
              </button>
            {:else if showGrantButton(row.capability)}
              <button
                type="button"
                class="link capability-grant-link"
                onclick={onGrantAccessibility}
              >
                {t.settings.general.autoPastePermissionGrant}
              </button>
            {:else}
              {capabilityDetail(row.capability)}
            {/if}
          </span>
        </div>
        <span
          class="capability-status"
          data-status={row.unchecked ? 'unchecked' : row.capability.status}
        >
          {row.unchecked ? t.permissionsWindow.unknown : capabilityStatusLabel(row.capability)}
        </span>
      </div>
    {/each}
  </SettingsSection>
{/if}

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
  .update-status,
  .install {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 0.4rem 0.75rem;
  }
  .update-status p,
  .install p {
    flex: 1 1 14rem;
  }
  .link {
    padding: 0;
    border: none;
    background: transparent;
    color: var(--accent);
    font: inherit;
    cursor: pointer;
  }
  .link:hover {
    text-decoration: underline;
  }
  .link:focus-visible {
    border-radius: 2px;
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .capability-meta {
    display: inline-flex;
    gap: 0.75rem;
    color: var(--muted);
    font-size: 0.8571rem;
  }
  .capability-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
    min-height: 2.75rem;
    padding: 0.5rem 0.75rem;
  }
  .capability-text {
    display: flex;
    flex-direction: column;
    gap: 0.1rem;
    min-width: 0;
  }
  .capability-label {
    font-size: 0.9286rem;
  }
  .capability-detail {
    color: var(--muted);
    font-size: 0.8571rem;
    overflow-wrap: anywhere;
  }
  .capability-detail:empty {
    display: none;
  }
  /* State in words and colour; the text carries it on its own. */
  .capability-status {
    flex: none;
    padding: 0.1rem 0.55rem;
    border-radius: 999px;
    background: var(--settings-control-bg);
    color: var(--muted);
    font-size: 0.8rem;
    white-space: nowrap;
  }
  .capability-status[data-status='available'] {
    background: var(--success-pill-bg, rgba(48, 209, 88, 0.18));
    color: var(--success);
  }
  .capability-status[data-status='unsupported'] {
    background: color-mix(in srgb, var(--danger) 12%, transparent);
    color: var(--danger);
  }
  .capability-status[data-status='requiresPermission'],
  .capability-status[data-status='unchecked'],
  .capability-status[data-status='requiresExternalTool'],
  .capability-status[data-status='experimental'] {
    background: color-mix(in srgb, var(--warning) 14%, transparent);
    color: var(--warning);
  }
</style>
