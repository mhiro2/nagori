<script lang="ts">
  import {
    getAiAvailability,
    getSemanticIndexStatus,
    rebuildSemanticIndex,
  } from '../../lib/commands';
  import type { Messages } from '../../lib/i18n/locales/en';
  import { isTauri } from '../../lib/tauri';
  import type {
    AiAvailability,
    AiProviderKind,
    AppSettings,
    SemanticIndexStatus,
  } from '../../lib/types';
  import { imageTextRecognitionSupported } from '../../stores/capabilities.svelte';
  import SettingsRow from './SettingsRow.svelte';
  import SettingsSection from './SettingsSection.svelte';
  import SettingsToggle from './SettingsToggle.svelte';

  type Props = {
    settings: AppSettings;
    t: Messages;
    scheduleSave: (delay: number) => void;
    // Bumped by the parent after each successful settings save. The probe
    // reads the stored settings, so a toggle answered before its save lands
    // would describe the previous state; re-probing on each save catches up.
    savedRevision?: number;
  };

  let { settings = $bindable(), t, scheduleSave, savedRevision = 0 }: Props = $props();

  let availability = $state<AiAvailability | undefined>(undefined);
  let availabilityFailed = $state(false);
  let semanticStatus = $state<SemanticIndexStatus | undefined>(undefined);

  // Re-probe availability whenever AI is turned on, the provider changes or a
  // save lands, so the status line reflects the live Apple Intelligence state.
  // A probe that a newer one has replaced drops its answer.
  let probeSeq = 0;
  $effect(() => {
    const enabled = settings.ai.enabled;
    void settings.ai.provider;
    void savedRevision;
    probeSeq += 1;
    const seq = probeSeq;
    if (!isTauri() || !enabled) {
      availability = undefined;
      availabilityFailed = false;
      return;
    }
    void (async () => {
      try {
        const next = await getAiAvailability();
        if (seq !== probeSeq) return;
        availability = next;
        availabilityFailed = false;
      } catch {
        if (seq !== probeSeq) return;
        availability = undefined;
        availabilityFailed = true;
      }
    })();
  });

  const refreshSemanticStatus = async (): Promise<void> => {
    try {
      semanticStatus = await getSemanticIndexStatus();
    } catch {
      semanticStatus = undefined;
    }
  };

  // Poll the semantic index status while the index is enabled so the progress
  // line tracks the background worker as it embeds the backlog.
  $effect(() => {
    if (!isTauri() || !settings.ai.semanticIndexEnabled) {
      semanticStatus = undefined;
      return;
    }
    void refreshSemanticStatus();
    const timer = setInterval(() => void refreshSemanticStatus(), 2000);
    return () => clearInterval(timer);
  });

  // The AI switch and the provider are both user choices; the status line
  // only reports what the probe found for them. A probe that has not answered,
  // failed, or still describes the previous provider or switch position is
  // not reported as "off".
  const statusLabel = $derived.by(() => {
    if (!settings.ai.enabled) return t.settings.ai.statusDisabled;
    if (settings.ai.provider === 'disabled') return t.settings.ai.statusNoProvider;
    if (availabilityFailed) return t.settings.ai.statusUnknown;
    if (!availability || availability.provider !== settings.ai.provider) {
      return t.settings.ai.statusChecking;
    }
    switch (availability.overallStatus) {
      case 'available':
        return t.settings.ai.statusAvailable;
      case 'unavailable':
        return t.settings.ai.statusUnavailable;
      default:
        return t.settings.ai.statusChecking;
    }
  });

  const semanticStateLabel = $derived.by(() => {
    switch (semanticStatus?.state) {
      case 'ready':
        return t.settings.ai.semanticIndexStateReady;
      case 'indexing':
        return t.settings.ai.semanticIndexStateIndexing;
      case 'paused':
        return t.settings.ai.semanticIndexStatePaused;
      case 'unavailable':
        return t.settings.ai.semanticIndexStateUnavailable;
      case 'unsupported':
        return t.settings.ai.semanticIndexStateUnsupported;
      default:
        return t.settings.ai.semanticIndexStateDisabled;
    }
  });

  // Detail appended to the state label. While the worker is still embedding the
  // backlog, show how far along it is (percent + remaining) so "Indexing…"
  // carries progress, not just a running count; once it settles — or there's
  // nothing to index — fall back to the plain indexed/total.
  const semanticDetail = $derived.by(() => {
    if (!semanticStatus || semanticStatus.total === 0) return undefined;
    const { state, indexed, total, pending } = semanticStatus;
    if (state === 'indexing') {
      const percent = Math.floor((indexed / total) * 100);
      return t.settings.ai.semanticIndexProgress({ percent, indexed, total, pending });
    }
    return `(${indexed} / ${total})`;
  });

  const onProviderChange = (event: Event): void => {
    const value = (event.currentTarget as HTMLSelectElement).value as AiProviderKind;
    settings.ai.provider = value;
    scheduleSave(0);
  };

  const onRebuild = (): void => {
    if (!isTauri()) return;
    void rebuildSemanticIndex();
  };

  const uid = $props.id();
  const ids = {
    enabled: `${uid}-enabled`,
    provider: `${uid}-provider`,
    streaming: `${uid}-streaming`,
    semantic: `${uid}-semantic`,
    acPower: `${uid}-ac-power`,
    imageText: `${uid}-image-text`,
  };
</script>

<SettingsSection>
  <SettingsRow
    label={t.settings.ai.enabled}
    description={t.settings.ai.enabledHelp}
    controlId={ids.enabled}
  >
    {#snippet children({ descriptionId })}
      <SettingsToggle
        id={ids.enabled}
        bind:checked={settings.ai.enabled}
        describedby={descriptionId}
        onchange={() => scheduleSave(0)}
      />
    {/snippet}
  </SettingsRow>
  <SettingsRow label={t.settings.ai.provider} controlId={ids.provider}>
    <select id={ids.provider} value={settings.ai.provider} onchange={onProviderChange}>
      <option value="disabled">{t.settings.ai.providerDisabled}</option>
      <option value="appleNative">{t.settings.ai.providerApple}</option>
    </select>
  </SettingsRow>
  <SettingsRow
    label={t.settings.ai.allowStreaming}
    description={t.settings.ai.allowStreamingHelp}
    controlId={ids.streaming}
  >
    {#snippet children({ descriptionId })}
      <SettingsToggle
        id={ids.streaming}
        bind:checked={settings.ai.allowStreaming}
        describedby={descriptionId}
        onchange={() => scheduleSave(0)}
      />
    {/snippet}
  </SettingsRow>
  <SettingsRow label={t.settings.ai.status}>
    <span class="value" data-testid="ai-status" aria-live="polite">{statusLabel}</span>
  </SettingsRow>
</SettingsSection>

<SettingsSection title={t.settings.ai.semanticIndex}>
  <SettingsRow
    label={t.settings.ai.indexEnable}
    description={t.settings.ai.semanticIndexHelp}
    controlId={ids.semantic}
  >
    {#snippet children({ descriptionId })}
      <SettingsToggle
        id={ids.semantic}
        bind:checked={settings.ai.semanticIndexEnabled}
        describedby={descriptionId}
        onchange={() => scheduleSave(0)}
      />
    {/snippet}
  </SettingsRow>

  {#if settings.ai.semanticIndexEnabled}
    <SettingsRow
      label={t.settings.ai.semanticIndexAcPowerOnly}
      description={t.settings.ai.semanticIndexAcPowerOnlyHelp}
      controlId={ids.acPower}
    >
      {#snippet children({ descriptionId })}
        <SettingsToggle
          id={ids.acPower}
          bind:checked={settings.ai.semanticIndexAcPowerOnly}
          describedby={descriptionId}
          onchange={() => scheduleSave(0)}
        />
      {/snippet}
    </SettingsRow>
    <SettingsRow
      label={t.settings.ai.semanticIndexStatus}
      description={
        semanticStatus
          ? `${semanticStateLabel}${semanticDetail ? ` ${semanticDetail}` : ''}`
          : undefined
      }
    >
      <button type="button" class="settings-button" onclick={onRebuild}>
        {t.settings.ai.semanticIndexRebuild}
      </button>
    </SettingsRow>
  {/if}
</SettingsSection>

{#if imageTextRecognitionSupported()}
  <SettingsSection title={t.settings.ai.imageTextIndex}>
    <SettingsRow
      label={t.settings.ai.indexEnable}
      description={t.settings.ai.imageTextIndexHelp}
      controlId={ids.imageText}
    >
      {#snippet children({ descriptionId })}
        <SettingsToggle
          id={ids.imageText}
          testId="image-text-index-toggle"
          bind:checked={settings.ai.imageTextIndexEnabled}
          describedby={descriptionId}
          onchange={() => scheduleSave(0)}
        />
      {/snippet}
    </SettingsRow>
  </SettingsSection>
{/if}

<style>
  .value {
    color: var(--muted);
    font-size: 0.9286rem;
  }
</style>
