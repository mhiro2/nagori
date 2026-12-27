<script lang="ts">
  import {
    getAiAvailability,
    getSemanticIndexStatus,
    rebuildSemanticIndex,
  } from '../../lib/commands';
  import type { Messages } from '../../lib/i18n/locales/en';
  import { formatBinding } from '../../lib/keybindings';
  import { isTauri } from '../../lib/tauri';
  import type {
    AiActionId,
    AiAvailability,
    AppSettings,
    SemanticIndexStatus,
  } from '../../lib/types';
  import {
    capabilitiesState,
    imageTextRecognitionSupported,
  } from '../../stores/capabilities.svelte';
  import { currentPaletteBindings } from '../../stores/paletteBindings.svelte';
  import SettingsMore from './SettingsMore.svelte';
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
  let semanticStatusFailed = $state(false);
  // Bumped when the window gets the focus back: the user may be returning from
  // turning Apple Intelligence on in System Settings.
  let focusRevision = $state(0);

  // Re-probe availability whenever AI is turned on, a save lands or
  // the window is returned to, so the states below are live.
  // A probe that a newer one has replaced drops its answer.
  let probeSeq = 0;
  $effect(() => {
    const enabled = settings.ai.enabled;
    void savedRevision;
    void focusRevision;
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

  // Poll the semantic index status while the index is enabled so the progress
  // line tracks the background worker as it embeds the backlog. An answer that
  // arrives after the index was turned off is dropped.
  $effect(() => {
    semanticStatus = undefined;
    semanticStatusFailed = false;
    if (!isTauri() || !settings.ai.semanticIndexEnabled) return;
    let stopped = false;
    const refresh = async (): Promise<void> => {
      let next: SemanticIndexStatus | undefined;
      try {
        next = await getSemanticIndexStatus();
      } catch {
        next = undefined;
      }
      if (stopped) return;
      semanticStatus = next;
      semanticStatusFailed = next === undefined;
    };
    void refresh();
    const timer = setInterval(() => void refresh(), 2000);
    return () => {
      stopped = true;
      clearInterval(timer);
    };
  });

  const TEXT_ACTIONS: readonly AiActionId[] = [
    'Summarize',
    'Rewrite',
    'FormatMarkdown',
    'ExtractTasks',
    'ExplainCode',
  ];

  type ActionState = { label: string; hint?: string | undefined };

  // What one kind of action can do right now, and what is missing where
  // something is. Text generation and translation depend on different parts of
  // the OS, so each is reported on its own. A probe that has not answered,
  // failed, or still describes the previous switch position is not reported as
  // "off".
  // The actions of a kind share their backend, so any one the settings allow
  // (an empty list allows all) speaks for them.
  const actionState = (actions: readonly AiActionId[], ready: string): ActionState => {
    const a = t.settings.ai;
    const allowed = settings.ai.allowedActions;
    const action = actions.find((id) => allowed.length === 0 || allowed.includes(id));
    if (action === undefined) return { label: a.statusDisabled };
    if (availabilityFailed) return { label: a.statusUnknown };
    const entry = availability?.actions.find((candidate) => candidate.action === action);
    const hint = entry?.remediation ? t.actionMenu.aiRemediation[entry.remediation] : undefined;
    switch (entry?.status) {
      case undefined:
      case 'disabled_by_settings':
        return { label: a.statusChecking };
      case 'available':
        return { label: ready };
      case 'capability_mismatch':
        return { label: a.statusUnsupported, hint };
      case 'language_unsupported':
        return { label: a.statusUnavailable, hint: hint ?? t.actionMenu.aiLanguageUnsupported };
      default:
    }
    switch (entry?.remediation) {
      case 'ai.unavailable.apple_intelligence_not_enabled':
        return { label: a.statusNeedsSetup, hint: a.textActionsHelp };
      case 'ai.unavailable.device_not_eligible':
        return { label: a.statusUnsupported, hint };
      default:
        return { label: a.statusUnavailable, hint };
    }
  };

  // Translation reports only that the OS can translate: which languages are on
  // this Mac is not known until one is asked for, so it is never "available".
  const actionRows = $derived([
    {
      id: 'text',
      label: t.settings.ai.textActions,
      state: actionState(TEXT_ACTIONS, t.settings.ai.statusAvailable),
    },
    {
      id: 'translate',
      label: t.actionMenu.aiActions.Translate,
      state: actionState(['Translate'], t.settings.ai.statusSupported),
    },
  ]);

  // How to reach the actions: by the shortcut as it is bound now, or through
  // the row's context menu when there is none.
  const usage = $derived.by(() => {
    const binding = currentPaletteBindings().find(({ action }) => action === 'open-actions');
    const { actions, open, openByMenu } = t.settings.ai.usage;
    const names = t.actionMenu.aiActions;
    return {
      steps: binding
        ? open(formatBinding(binding, capabilitiesState.capabilities?.platform))
        : openByMenu(t.contextMenu.actions),
      actions: (['Summarize', 'Translate', 'Rewrite'] as const).map((id) => ({
        id,
        name: names[id],
        what: actions[id],
      })),
    };
  });

  const semanticStateLabel = $derived.by(() => {
    if (semanticStatusFailed) return t.settings.ai.statusUnknown;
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
      // The row only shows while the switch is on, so `disabled` is the worker
      // not having picked the switch up yet.
      default:
        return t.settings.ai.statusChecking;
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

  const onRebuild = (): void => {
    if (!isTauri()) return;
    void rebuildSemanticIndex();
  };

  const uid = $props.id();
  const ids = {
    enabled: `${uid}-enabled`,
    streaming: `${uid}-streaming`,
    semantic: `${uid}-semantic`,
    acPower: `${uid}-ac-power`,
    imageText: `${uid}-image-text`,
  };
</script>

<svelte:window onfocus={() => (focusRevision += 1)} />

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
    {#snippet below()}
      <SettingsMore label={t.settings.ai.usage.label} testId="ai-usage">
        <p>{usage.steps}</p>
        <ul>
          {#each usage.actions as action (action.id)}
            <li>{action.name} — {action.what}</li>
          {/each}
        </ul>
      </SettingsMore>
    {/snippet}
  </SettingsRow>
  {#if settings.ai.enabled}
    {#each actionRows as row (row.id)}
      <SettingsRow label={row.label}>
        {#snippet children()}
          <span class="value" data-testid={`ai-status-${row.id}`} aria-live="polite">
            {row.state.label}
          </span>
        {/snippet}
        {#snippet below()}
          {#if row.state.hint}
            <p class="note strong">{row.state.hint}</p>
          {/if}
        {/snippet}
      </SettingsRow>
    {/each}
  {/if}
</SettingsSection>

{#if imageTextRecognitionSupported()}
  <SettingsSection>
    <SettingsRow
      label={t.settings.ai.imageTextIndex}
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
      {#snippet below()}
        <SettingsMore
          label={t.settings.moreInfo}
          testId="image-text-details"
          items={t.settings.ai.imageTextIndexDetails(t.actionMenu.extractText)}
        />
      {/snippet}
    </SettingsRow>
  </SettingsSection>
{/if}

<SettingsSection title={t.settings.ai.otherSection}>
  <details class="fold" data-testid="ai-data-handling">
    <summary>{t.settings.ai.dataHandling.label}</summary>
    <ul>
      {#each t.settings.ai.dataHandling.items as item (item)}
        <li>{item}</li>
      {/each}
    </ul>
  </details>
  <details class="fold" data-testid="ai-advanced">
    <summary>{t.settings.ai.advanced}</summary>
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

    <!-- No search uses the index yet, so it is not offered next to the
         features that work. -->
    <SettingsRow
      label={t.settings.ai.semanticIndex}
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
      {#snippet below()}
        <p class="note">{t.settings.ai.semanticIndexStorage}</p>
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
        description={`${semanticStateLabel}${semanticDetail ? ` ${semanticDetail}` : ''}`}
        testId="semantic-index-status"
      >
        {#if semanticStatus?.state !== 'unsupported'}
          <button type="button" class="settings-button" onclick={onRebuild}>
            {t.settings.ai.semanticIndexRebuild}
          </button>
        {/if}
      </SettingsRow>
    {/if}
  </details>
</SettingsSection>

<style>
  .value {
    color: var(--muted);
    font-size: 0.9286rem;
  }
  .note {
    margin: 0;
    color: var(--muted);
    font-size: 0.8571rem;
    line-height: 1.45;
  }
  .note.strong {
    color: var(--fg);
  }
  .fold {
    padding-block: 0.6rem;
  }
  .fold summary {
    padding-inline: 0.75rem;
    cursor: pointer;
  }
  .fold summary:focus-visible {
    border-radius: 3px;
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .fold ul {
    margin: 0.4rem 0 0;
    padding-inline: 1.95rem 0.75rem;
    color: var(--muted);
    font-size: 0.9286rem;
    line-height: 1.5;
  }
</style>
