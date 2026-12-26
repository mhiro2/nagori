<script lang="ts">
  import type { Messages } from '../../lib/i18n/locales/en';
  import type { SecretHandling } from '../../lib/types';
  import SettingsMore from './SettingsMore.svelte';

  // What each way to store a secret leaves in the history, on one made-up
  // copy. Never drawn from the history.
  type Props = { options: readonly SecretHandling[]; t: Messages };

  const { options, t }: Props = $props();
  const e = $derived(t.settings.privacy.secretExamples);

  // `nagori-core` tests that this is what masking makes of it.
  const COPIED = 'Wi-Fi password: sample12345';
  const KEPT: Record<SecretHandling, string | undefined> = {
    block: undefined,
    store_redacted: 'Wi-Fi [REDACTED]',
    store_full: COPIED,
  };
</script>

<SettingsMore label={e.label} testId="secret-handling-examples">
  <p>{e.copied} <code>{COPIED}</code></p>
  <table>
    <thead>
      <tr>
        <th scope="col">{e.option}</th>
        <th scope="col">{e.stored}</th>
      </tr>
    </thead>
    <tbody>
      {#each options as option (option)}
        <tr>
          <th scope="row">{t.settings.privacy.secretHandlingOptions[option]}</th>
          <td>
            {#if KEPT[option] === undefined}
              {e.nothing}
            {:else}
              <code>{KEPT[option]}</code>
              {#if option === 'store_full'}
                <span>({e.maskedOnScreen})</span>
              {/if}
            {/if}
          </td>
        </tr>
      {/each}
    </tbody>
  </table>
  <p>{e.note}</p>
</SettingsMore>

<style>
  p {
    margin: 0;
    line-height: 1.45;
  }
  table {
    width: 100%;
    margin: 0.85rem 0;
    border: 1px solid var(--settings-group-border);
    border-spacing: 0;
    border-radius: 0.55rem;
    overflow: hidden;
    line-height: 1.45;
  }
  th,
  td {
    padding: 0.6rem 0.8rem;
    border-top: 1px solid var(--settings-group-border);
    text-align: left;
    vertical-align: top;
    font-weight: 400;
  }
  thead th {
    border-top: none;
    background: color-mix(in srgb, var(--fg) 6%, transparent);
    font-weight: 600;
  }
  tbody th,
  code {
    color: var(--fg);
  }
  code {
    font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
    overflow-wrap: anywhere;
  }
</style>
