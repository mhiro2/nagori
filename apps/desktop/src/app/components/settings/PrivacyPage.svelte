<script lang="ts">
  import { onMount } from 'svelte';

  import { getDataDirSyncWarning } from '../../lib/commands';
  import type { Messages } from '../../lib/i18n/locales/en';
  import type { UserRegexError } from '../../lib/policyValidation';
  import {
    CONTENT_KINDS,
    type AppSettings,
    type Capability,
    type ContentKind,
    type DataDirSyncWarning,
    type SecretHandling,
  } from '../../lib/types';
  import { bytesToMib, mibToBytes } from './bytes';
  import ExclusionListRow from './ExclusionListRow.svelte';
  import SettingsCallout from './SettingsCallout.svelte';
  import SettingsMore from './SettingsMore.svelte';
  import SettingsRow from './SettingsRow.svelte';
  import SettingsSection from './SettingsSection.svelte';
  import SettingsToggle from './SettingsToggle.svelte';
  import StoreFullConfirmDialog from './StoreFullConfirmDialog.svelte';

  type Props = {
    settings: AppSettings;
    t: Messages;
    // Whether the host can tell which app is in front at all. Linux/Wayland
    // reports `unsupported`, where an app rule could never match: the app
    // controls are disabled and the page says why.
    frontmostAppCapability: Capability | undefined;
    appDenylistPresetEnabled: boolean;
    // Whether the bundled password-manager rules are available to switch the
    // preset on with.
    passwordManagerPresetStatus: 'loading' | 'ready' | 'failed';
    onRetryPasswordManagerPreset: () => Promise<void>;
    appDenylistPatternsText: string;
    regexDenylistText: string;
    regexDenylistErrors: UserRegexError[];
    purgeDeletedBusy: boolean;
    purgeDeletedStatus: string | undefined;
    purgeDeletedStatusKind: 'info' | 'error';
    debounceNumberMs: number;
    debounceTextareaMs: number;
    scheduleSave: (delay: number) => void;
    onPasswordManagerPresetToggle: (next: boolean) => void;
    describeRegexError: (err: UserRegexError) => string;
    toggleCaptureKind: (kind: ContentKind, enabled: boolean) => void;
    runPurgeDeletedEntries: () => Promise<void>;
  };

  let {
    settings = $bindable(),
    t,
    frontmostAppCapability,
    appDenylistPresetEnabled = $bindable(),
    passwordManagerPresetStatus,
    onRetryPasswordManagerPreset,
    appDenylistPatternsText = $bindable(),
    regexDenylistText = $bindable(),
    regexDenylistErrors,
    purgeDeletedBusy,
    purgeDeletedStatus,
    purgeDeletedStatusKind,
    debounceNumberMs,
    debounceTextareaMs,
    scheduleSave,
    onPasswordManagerPresetToggle,
    describeRegexError,
    toggleCaptureKind,
    runPurgeDeletedEntries,
  }: Props = $props();

  const uid = $props.id();
  const ids = {
    secretHandling: `${uid}-secret-handling`,
    blockSensitive: `${uid}-block-sensitive`,
    otp: `${uid}-otp`,
    passwordManagers: `${uid}-password-managers`,
    patterns: `${uid}-patterns`,
    regex: `${uid}-regex`,
    maxCount: `${uid}-max-count`,
    maxDays: `${uid}-max-days`,
    maxTotalBytes: `${uid}-max-total-bytes`,
    permanentDelete: `${uid}-permanent-delete`,
    clearOnQuit: `${uid}-clear-on-quit`,
  };

  const denylistDisabled = $derived(frontmostAppCapability?.status === 'unsupported');
  // Turning the preset on needs its rules; until they load (or if loading
  // failed) the switch stays off rather than turning on in the UI only.
  // Switching an enabled preset off never needs them.
  const presetSwitchBlocked = $derived(
    !appDenylistPresetEnabled && passwordManagerPresetStatus !== 'ready',
  );
  const regexHasErrors = $derived(regexDenylistErrors.length > 0);

  // The history is plain text on disk, so a data folder inside a cloud-sync
  // folder gets copied off the machine. Read once on mount; a failure leaves
  // the note hidden rather than breaking the page.
  let dataDirSyncWarning = $state<DataDirSyncWarning | null>(null);
  onMount(async () => {
    try {
      dataDirSyncWarning = await getDataDirSyncWarning();
    } catch {
      dataDirSyncWarning = null;
    }
  });

  // Which change the store-full confirmation is guarding: picking "store as
  // is", or switching the all-out block off while "store as is" is picked
  // (which would start storing secrets in full).
  let storeFullConfirm = $state<'select' | 'unblock' | undefined>(undefined);

  // The exclusion lists fold to a count; a blank line is not an entry.
  const countLines = (text: string): number =>
    text.split(/\r?\n/).filter((line) => line.trim() !== '').length;
  const listSummary = (count: number): string =>
    count === 0 ? t.settings.privacy.exclusionNone : t.settings.privacy.exclusionCount(count);
  const SECRET_HANDLINGS: readonly SecretHandling[] = ['block', 'store_redacted', 'store_full'];

  const onSecretHandlingChange = (event: Event): void => {
    const select = event.currentTarget as HTMLSelectElement;
    const next = select.value as SecretHandling;
    if (next === 'store_full' && settings.secretHandling !== 'store_full') {
      // Plaintext storage cannot be taken back from a copied disk image, and
      // the database is not encrypted at rest — so the switch to it needs an
      // explicit confirmation rather than a stray click. The select shows the
      // current value until the dialog is accepted.
      select.value = settings.secretHandling;
      storeFullConfirm = 'select';
      return;
    }
    settings.secretHandling = next;
    scheduleSave(0);
  };

  const onBlockSensitiveChange = (next: boolean): void => {
    if (!next && settings.secretHandling === 'store_full') {
      // Turning the block off would start storing secrets in full under the
      // choice made earlier; keep it on until the user confirms that.
      settings.blockSensitiveCaptures = true;
      storeFullConfirm = 'unblock';
      return;
    }
    scheduleSave(0);
  };

  const acceptStoreFull = (): void => {
    if (storeFullConfirm === 'unblock') {
      settings.blockSensitiveCaptures = false;
    } else {
      settings.secretHandling = 'store_full';
    }
    storeFullConfirm = undefined;
    scheduleSave(0);
  };
</script>

{#if dataDirSyncWarning}
  <SettingsCallout title={t.settings.privacy.cloudSyncTitle} role="status">
    <p>{t.settings.privacy.cloudSyncBody(dataDirSyncWarning.provider)}</p>
    <p class="muted">{t.settings.privacy.cloudSyncPath}: <code>{dataDirSyncWarning.path}</code></p>
  </SettingsCallout>
{/if}

<SettingsSection title={t.settings.privacy.recordingSection}>
  <fieldset class="kinds">
    <legend class="kinds-legend">
      <span class="label">{t.settings.privacy.captureKinds}</span>
      <span class="description">{t.settings.privacy.captureKindsHelp}</span>
    </legend>
    <div class="kind-grid">
      {#each CONTENT_KINDS as kind (kind)}
        <label class="kind">
          <input
            type="checkbox"
            checked={settings.captureKinds.includes(kind)}
            onchange={(e) => toggleCaptureKind(kind, (e.target as HTMLInputElement).checked)}
          />
          {t.settings.privacy.captureKindOptions[kind]}
        </label>
      {/each}
    </div>
  </fieldset>

  <!-- The all-out block comes first: while it is on, nothing sensitive is
       stored and the per-secret choice below does not apply, so it is hidden. -->
  <SettingsRow
    label={t.settings.privacy.blockSensitiveCaptures}
    description={t.settings.privacy.blockSensitiveCapturesHelp}
    controlId={ids.blockSensitive}
  >
    {#snippet children({ descriptionId })}
      <SettingsToggle
        id={ids.blockSensitive}
        bind:checked={settings.blockSensitiveCaptures}
        describedby={descriptionId}
        onchange={onBlockSensitiveChange}
      />
    {/snippet}
  </SettingsRow>

  {#if !settings.blockSensitiveCaptures}
    <SettingsRow
      label={t.settings.privacy.secretHandling}
      description={t.settings.privacy.secretHandlingHelp}
      controlId={ids.secretHandling}
      testId="secret-handling-row"
    >
      {#snippet children({ descriptionId })}
        <select
          id={ids.secretHandling}
          value={settings.secretHandling}
          aria-describedby="{descriptionId} {ids.secretHandling}-notes"
          onchange={onSecretHandlingChange}
        >
          {#each SECRET_HANDLINGS as handling (handling)}
            <option value={handling}>{t.settings.privacy.secretHandlingOptions[handling]}</option>
          {/each}
        </select>
      {/snippet}
      {#snippet below()}
        <!-- What the picked option leaves in the history; the others are a
             pick away, so their descriptions stay out of the way. -->
        <p class="handling-note" id="{ids.secretHandling}-notes">
          {t.settings.privacy.secretHandlingDescriptions[settings.secretHandling]}
        </p>
        {#if settings.secretHandling === 'store_full'}
          <SettingsCallout tone="danger" role="alert">
            <p>{t.settings.privacy.storeFullWarning}</p>
          </SettingsCallout>
        {/if}
      {/snippet}
    </SettingsRow>
  {/if}

  <SettingsRow
    label={t.settings.privacy.otpDetection}
    description={t.settings.privacy.otpDetectionHelp}
    controlId={ids.otp}
  >
    {#snippet children({ descriptionId })}
      <SettingsToggle
        id={ids.otp}
        bind:checked={settings.otpDetection}
        describedby={descriptionId}
        onchange={() => scheduleSave(0)}
      />
    {/snippet}
  </SettingsRow>
</SettingsSection>

<SettingsSection title={t.settings.privacy.exclusionSection}>
  {#if denylistDisabled}
    <div class="group-note">
      <SettingsCallout tone="info" role="status">
        <p>{t.settings.privacy.appDenylistUnsupported}</p>
      </SettingsCallout>
    </div>
  {/if}

  <SettingsRow
    label={t.settings.privacy.appDenylistPasswordManagers}
    controlId={ids.passwordManagers}
    disabled={denylistDisabled}
  >
    <SettingsToggle
      id={ids.passwordManagers}
      checked={appDenylistPresetEnabled}
      disabled={denylistDisabled || presetSwitchBlocked}
      onchange={onPasswordManagerPresetToggle}
    />
    {#snippet below()}
      {#if presetSwitchBlocked && passwordManagerPresetStatus === 'failed'}
        <div class="inline-problem" role="status" data-testid="password-manager-preset-failed">
          <p>{t.settings.privacy.appDenylistPresetFailed}</p>
          <button
            type="button"
            class="settings-button pill"
            onclick={() => void onRetryPasswordManagerPreset()}
          >
            {t.settings.privacy.appDenylistPresetRetry}
          </button>
        </div>
      {:else if presetSwitchBlocked}
        <p class="muted" data-testid="password-manager-preset-loading">
          {t.settings.privacy.appDenylistPresetLoading}
        </p>
      {/if}
      <SettingsMore
        label={t.settings.moreInfo}
        text={t.settings.privacy.appDenylistPasswordManagersHelp}
      />
    {/snippet}
  </SettingsRow>

  <ExclusionListRow
    label={t.settings.privacy.appDenylistPatterns}
    summary={listSummary(countLines(appDenylistPatternsText))}
    editLabel={t.settings.privacy.exclusionEdit}
    doneLabel={t.settings.privacy.exclusionDone}
    disabled={denylistDisabled}
    testId="app-denylist-row"
  >
    {#snippet editor()}
      <p class="description" id="{ids.patterns}-help">
        {t.settings.privacy.appDenylistPatternsShort}
        {t.settings.privacy.appDenylistPatternsExample}
      </p>
      <textarea
        id={ids.patterns}
        rows="4"
        aria-label={t.settings.privacy.appDenylistPatterns}
        bind:value={appDenylistPatternsText}
        disabled={denylistDisabled || undefined}
        aria-describedby="{ids.patterns}-help"
        oninput={() => scheduleSave(debounceTextareaMs)}
      ></textarea>
      <SettingsMore label={t.settings.moreInfo} text={t.settings.privacy.appDenylistPatternsHelp} />
    {/snippet}
  </ExclusionListRow>

  <ExclusionListRow
    label={t.settings.privacy.regexDenylist}
    summary={listSummary(countLines(regexDenylistText))}
    problem={
      regexHasErrors ? t.settings.privacy.exclusionErrors(regexDenylistErrors.length) : undefined
    }
    editLabel={t.settings.privacy.exclusionEdit}
    doneLabel={t.settings.privacy.exclusionDone}
    testId="regex-denylist-row"
  >
    {#snippet editor()}
      <!-- The help keeps its own id: the errors and the autosave note below
           extend the description while the pattern list is invalid. -->
      <p class="description" id="regex-denylist-help">
        {t.settings.privacy.regexDenylistShort}
        {t.settings.privacy.regexDenylistExample}
      </p>
      <textarea
        id={ids.regex}
        rows="4"
        aria-label={t.settings.privacy.regexDenylist}
        bind:value={regexDenylistText}
        oninput={() => scheduleSave(debounceTextareaMs)}
        aria-invalid={regexHasErrors || undefined}
        aria-describedby={
          regexHasErrors
            ? 'regex-denylist-help regex-denylist-errors regex-denylist-autosave'
            : 'regex-denylist-help regex-denylist-autosave'
        }
      ></textarea>
      <SettingsMore label={t.settings.moreInfo} text={t.settings.privacy.regexDenylistHelp} />
    {/snippet}
    {#snippet after()}
      {#if regexHasErrors}
        <ul id="regex-denylist-errors" class="regex-errors" role="alert">
          {#each regexDenylistErrors as err (`${err.index}:${err.kind}`)}
            <li>
              <strong>
                {t.settings.privacy.regexErrors.lineLabel.replace('{line}', String(err.index + 1))}
              </strong>
              {describeRegexError(err)}
            </li>
          {/each}
        </ul>
        <p class="muted" id="regex-denylist-autosave">
          {t.settings.privacy.regexDenylistAutosaveHint}
        </p>
      {:else}
        <span id="regex-denylist-autosave" hidden></span>
      {/if}
    {/snippet}
  </ExclusionListRow>
</SettingsSection>

<SettingsSection title={t.settings.retention.legend}>
  <SettingsRow label={t.settings.retention.maxCount} controlId={ids.maxCount}>
    <input
      id={ids.maxCount}
      class="wide"
      type="number"
      min="0"
      step="100"
      bind:value={settings.historyRetentionCount}
      oninput={() => scheduleSave(debounceNumberMs)}
    />
  </SettingsRow>
  <SettingsRow
    label={t.settings.retention.maxDays}
    description={t.settings.retention.maxDaysHelp}
    controlId={ids.maxDays}
  >
    {#snippet children({ descriptionId })}
      <input
        id={ids.maxDays}
        class="wide"
        type="number"
        min="0"
        step="1"
        placeholder={t.settings.retention.maxDaysPlaceholder}
        aria-describedby={descriptionId}
        value={settings.historyRetentionDays ?? 0}
        oninput={(e) => {
          const next = Number((e.target as HTMLInputElement).value);
          settings.historyRetentionDays = Number.isFinite(next) && next > 0 ? next : null;
          scheduleSave(debounceNumberMs);
        }}
      />
    {/snippet}
  </SettingsRow>
  <SettingsRow
    label={t.settings.retention.maxTotalBytes}
    description={t.settings.retention.maxTotalBytesHelp}
    controlId={ids.maxTotalBytes}
  >
    {#snippet children({ descriptionId })}
      <input
        id={ids.maxTotalBytes}
        class="wide"
        type="number"
        min="0"
        step="any"
        placeholder={t.settings.retention.maxTotalBytesPlaceholder}
        aria-describedby={descriptionId}
        value={bytesToMib(settings.maxTotalBytes ?? 0)}
        oninput={(e) => {
          const next = Number((e.target as HTMLInputElement).value);
          settings.maxTotalBytes = Number.isFinite(next) && next > 0 ? mibToBytes(next) : null;
          scheduleSave(debounceNumberMs);
        }}
      />
      <span class="unit">{t.settings.unitMib}</span>
    {/snippet}
  </SettingsRow>
</SettingsSection>

<SettingsSection title={t.settings.privacy.deletionSection}>
  <SettingsRow label={t.settings.privacy.permanentDeleteOnDelete} controlId={ids.permanentDelete}>
    <SettingsToggle
      id={ids.permanentDelete}
      bind:checked={settings.permanentDeleteOnDelete}
      onchange={() => scheduleSave(0)}
    />
    {#snippet below()}
      <SettingsMore
        label={t.settings.moreInfo}
        text={t.settings.privacy.permanentDeleteOnDeleteHelp}
      />
    {/snippet}
  </SettingsRow>

  <SettingsRow label={t.settings.privacy.purgeDeletedLabel}>
    <!-- The short button text alone does not say what gets erased, so the
         row label is part of the button's name. -->
    {#snippet children({ labelId })}
      <button
        type="button"
        id="{uid}-purge"
        class="settings-button"
        aria-labelledby="{labelId} {uid}-purge"
        disabled={purgeDeletedBusy}
        onclick={runPurgeDeletedEntries}
      >
        {purgeDeletedBusy
          ? t.settings.privacy.purgeDeletedRunning
          : t.settings.privacy.purgeDeletedButton}
      </button>
    {/snippet}
    {#snippet below()}
      {#if purgeDeletedStatus}
        <p
          class:muted={purgeDeletedStatusKind !== 'error'}
          class:error={purgeDeletedStatusKind === 'error'}
        >
          {purgeDeletedStatus}
        </p>
      {/if}
    {/snippet}
  </SettingsRow>

  <SettingsRow
    label={t.settings.integration.clearOnQuit}
    description={t.settings.integration.clearOnQuitHelp}
    controlId={ids.clearOnQuit}
  >
    {#snippet children({ descriptionId })}
      <SettingsToggle
        id={ids.clearOnQuit}
        bind:checked={settings.clearOnQuit}
        describedby={descriptionId}
        onchange={() => scheduleSave(0)}
      />
    {/snippet}
  </SettingsRow>
</SettingsSection>

<!-- Outside every section: a settings group positions its rows relatively,
     which would pin the fixed overlay inside the group instead of the window. -->
{#if storeFullConfirm !== undefined}
  <StoreFullConfirmDialog
    labels={
      storeFullConfirm === 'unblock'
        ? { ...t.settings.privacy.storeFullConfirm, body: t.settings.privacy.storeFullUnblockBody }
        : t.settings.privacy.storeFullConfirm
    }
    onConfirm={acceptStoreFull}
    onCancel={() => {
      storeFullConfirm = undefined;
    }}
  />
{/if}

<style>
  .kinds {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    min-width: 0;
    margin: 0;
    padding: 0.55rem 0.75rem 0.65rem;
    border: none;
  }
  /* The legend is laid out like a row label; `float` takes it out of the
     fieldset border slot so it flows as ordinary content. */
  .kinds-legend {
    display: flex;
    float: left;
    flex-direction: column;
    gap: 0.1rem;
    width: 100%;
    padding: 0;
  }
  .kinds-legend .label {
    font-size: 0.9286rem;
  }
  .kinds-legend .description {
    color: var(--muted);
    font-size: 0.8571rem;
  }
  .kind-grid {
    display: grid;
    clear: both;
    grid-template-columns: repeat(auto-fill, minmax(8.5rem, 1fr));
    gap: 0.35rem 0.75rem;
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
  .group-note {
    padding: 0.6rem 0.75rem 0.1rem;
  }
  .description {
    margin: 0;
    color: var(--muted);
    font-size: 0.8571rem;
    line-height: 1.4;
  }
  textarea {
    width: 100%;
    min-height: 5.5rem;
    padding: 0.4rem 0.55rem;
    border: 1px solid var(--settings-field-border);
    border-radius: 6px;
    background: var(--settings-control-solid);
    color: var(--fg);
    font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
    font-size: 0.8571rem;
    resize: vertical;
  }
  textarea:focus-visible {
    border-color: var(--accent);
    outline: none;
  }
  textarea:disabled {
    opacity: 0.55;
  }
  textarea[aria-invalid='true'] {
    border-color: var(--danger);
  }
  .inline-problem {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 0.4rem 0.75rem;
  }
  .inline-problem p,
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
  .handling-note {
    margin: 0;
    color: var(--muted);
    font-size: 0.8571rem;
    line-height: 1.4;
  }
  .regex-errors {
    margin: 0;
    padding: 0 0 0 1.1rem;
    color: var(--danger);
    line-height: 1.4;
  }
  .regex-errors li + li {
    margin-top: 0.2rem;
  }
  .regex-errors strong {
    margin-right: 0.35rem;
  }
</style>
