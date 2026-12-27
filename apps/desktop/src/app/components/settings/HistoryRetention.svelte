<script lang="ts">
  import type { Messages } from '../../lib/i18n/locales/en';
  import type { AppSettings } from '../../lib/types';
  import { bytesToMib, mibToBytes } from './bytes';
  import SettingsRow from './SettingsRow.svelte';
  import SettingsSection from './SettingsSection.svelte';

  // How much history is kept. Lowering a limit also removes what is already
  // over it, oldest first and from disk too; pinned entries are exempt.
  type Props = {
    settings: AppSettings;
    t: Messages;
    debounceNumberMs: number;
    scheduleSave: (delay: number) => void;
  };

  let { settings = $bindable(), t, debounceNumberMs, scheduleSave }: Props = $props();

  const uid = $props.id();
  const ids = {
    maxCount: `${uid}-max-count`,
    maxDays: `${uid}-max-days`,
    maxTotalBytes: `${uid}-max-total-bytes`,
  };
</script>

<SettingsSection
  title={t.settings.retention.section}
  description={t.settings.retention.sectionHelp}
>
  <SettingsRow label={t.settings.retention.maxCount} controlId={ids.maxCount}>
    <input
      id={ids.maxCount}
      class="wide"
      type="number"
      min="1"
      step="1"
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
