<script lang="ts">
  import { LOCALE_PREFERENCES } from '../../lib/i18n/index.svelte';
  import type { Messages } from '../../lib/i18n/locales/en';
  import type {
    Appearance,
    AppSettings,
    LocaleSetting,
    PaletteLayout,
    PalettePosition,
    RecentOrder,
  } from '../../lib/types';
  import Icon from '../Icon.svelte';
  import SettingsRow from './SettingsRow.svelte';
  import SettingsSection from './SettingsSection.svelte';

  type Props = {
    settings: AppSettings;
    t: Messages;
    debounceNumberMs: number;
    scheduleSave: (delay: number) => void;
    clampRowCount: (raw: number) => number;
    onLocaleChange: (next: LocaleSetting) => void;
    onAppearanceChange: (next: Appearance) => void;
  };

  let {
    settings = $bindable(),
    t,
    debounceNumberMs,
    scheduleSave,
    clampRowCount,
    onLocaleChange,
    onAppearanceChange,
  }: Props = $props();

  const uid = $props.id();
  const ids = {
    locale: `${uid}-locale`,
    rowCount: `${uid}-row-count`,
    palettePosition: `${uid}-palette-position`,
    recentOrder: `${uid}-recent-order`,
  };

  const THEMES: readonly Appearance[] = ['system', 'light', 'dark'];
  const LAYOUTS: readonly PaletteLayout[] = ['split', 'list_only', 'compact'];

  const onLayoutChange = (layout: PaletteLayout): void => {
    settings.paletteLayout = layout;
    scheduleSave(0);
  };
</script>

<SettingsSection title={t.settings.appearance.theme}>
  <!-- A radio group of small palette pictures, so the difference is visible
       before choosing. The selection is shown by the ring and a check mark,
       not by colour alone. -->
  <fieldset class="themes">
    <legend class="visually-hidden">{t.settings.appearance.theme}</legend>
    {#each THEMES as theme (theme)}
      <label class="theme" class:selected={settings.appearance === theme}>
        <input
          type="radio"
          name="{uid}-theme"
          value={theme}
          checked={settings.appearance === theme}
          onchange={() => onAppearanceChange(theme)}
        />
        <span class="swatch" data-theme-swatch={theme} aria-hidden="true">
          <span class="mini-window">
            <span class="mini-search"></span>
            <span class="mini-row selected"></span>
            <span class="mini-row"></span>
            <span class="mini-row short"></span>
          </span>
          {#if settings.appearance === theme}
            <span class="check"><Icon name="check" size={11} /></span>
          {/if}
        </span>
        <span class="theme-label">{t.settings.appearance.themeOptions[theme]}</span>
      </label>
    {/each}
  </fieldset>
</SettingsSection>

<SettingsSection title={t.settings.display.paletteLayout}>
  <!-- The same picture radio group as the theme: each picture shows how wide
       the palette is and where the preview goes. -->
  <fieldset class="themes layouts">
    <legend class="visually-hidden">{t.settings.display.paletteLayout}</legend>
    {#each LAYOUTS as layout (layout)}
      <label class="theme" class:selected={settings.paletteLayout === layout}>
        <input
          type="radio"
          name="{uid}-layout"
          value={layout}
          checked={settings.paletteLayout === layout}
          onchange={() => onLayoutChange(layout)}
        />
        <span class="layout-swatch" data-layout-swatch={layout} aria-hidden="true">
          <span class="layout-window">
            <span class="layout-list">
              <span class="mini-search"></span>
              <span class="mini-row selected"></span>
              <span class="mini-row"></span>
              <span class="mini-row short"></span>
            </span>
            {#if layout === 'split'}
              <span class="layout-preview"></span>
            {/if}
          </span>
          {#if layout === 'compact'}
            <span class="layout-grow"></span>
          {/if}
          {#if settings.paletteLayout === layout}
            <span class="check"><Icon name="check" size={11} /></span>
          {/if}
        </span>
        <span class="theme-label">{t.settings.display.paletteLayoutOptions[layout]}</span>
      </label>
    {/each}
  </fieldset>
  <!-- Under the pictures rather than inside one card, so the three cards keep
       one height. -->
  <p class="layout-note">
    {t.settings.display.paletteLayoutOptions.compact}: {t.settings.display.paletteLayoutCompactNote}
  </p>
</SettingsSection>

<SettingsSection>
  <SettingsRow label={t.settings.appearance.locale} controlId={ids.locale}>
    <select
      id={ids.locale}
      bind:value={settings.locale}
      onchange={(e) => onLocaleChange((e.target as HTMLSelectElement).value as LocaleSetting)}
    >
      {#each LOCALE_PREFERENCES as code (code)}
        <option value={code}>{t.locales[code]}</option>
      {/each}
    </select>
  </SettingsRow>
</SettingsSection>

<SettingsSection title={t.settings.appearance.paletteSection}>
  <SettingsRow
    label={t.settings.display.rowCount}
    description={t.settings.display.rowCountHelp}
    controlId={ids.rowCount}
  >
    {#snippet children({ descriptionId })}
      <input
        id={ids.rowCount}
        type="number"
        min="3"
        max="20"
        step="1"
        aria-describedby={descriptionId}
        value={settings.paletteRowCount}
        oninput={(e) => {
          settings.paletteRowCount = clampRowCount(Number((e.target as HTMLInputElement).value));
          scheduleSave(debounceNumberMs);
        }}
      />
    {/snippet}
  </SettingsRow>
  <SettingsRow
    label={t.settings.display.palettePosition}
    description={t.settings.display.palettePositionHelp}
    controlId={ids.palettePosition}
  >
    {#snippet children({ descriptionId })}
      <select
        id={ids.palettePosition}
        aria-describedby={descriptionId}
        bind:value={settings.palettePosition}
        onchange={(e) => {
          settings.palettePosition = (e.target as HTMLSelectElement).value as PalettePosition;
          scheduleSave(0);
        }}
      >
        <option value="center">{t.settings.display.palettePositionOptions.center}</option>
        <option value="pointer">{t.settings.display.palettePositionOptions.pointer}</option>
        <option value="last">{t.settings.display.palettePositionOptions.last}</option>
      </select>
    {/snippet}
  </SettingsRow>
  <SettingsRow label={t.settings.appearance.recentOrder} controlId={ids.recentOrder}>
    <select
      id={ids.recentOrder}
      bind:value={settings.recentOrder}
      onchange={(e) => {
        settings.recentOrder = (e.target as HTMLSelectElement).value as RecentOrder;
        scheduleSave(0);
      }}
    >
      <option value="by_recency">{t.settings.appearance.recentOrderOptions.by_recency}</option>
      <option value="by_use_count">{t.settings.appearance.recentOrderOptions.by_use_count}</option>
    </select>
  </SettingsRow>
</SettingsSection>

<style>
  /* Theme and layout pictures share one three-column grid, so both groups
     line up at the same left and right edges across the page width. */
  .themes {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 1rem;
    margin: 0;
    padding: 0.9rem 0.75rem 0.75rem;
    border: none;
  }
  .visually-hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
  .theme {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 0.4rem;
    cursor: pointer;
  }
  .theme input {
    position: absolute;
    opacity: 0;
    pointer-events: none;
  }
  .swatch {
    position: relative;
    display: block;
    width: 100%;
    height: 4.3rem;
    padding: 0.45rem;
    border-radius: 9px;
    box-shadow: 0 0 0 1px var(--settings-group-border);
    overflow: hidden;
  }
  .theme.selected .swatch {
    box-shadow: 0 0 0 2px var(--accent);
  }
  .theme input:focus-visible + .swatch {
    outline: 2px solid var(--accent);
    outline-offset: 4px;
  }
  /* Fixed colours on purpose: each swatch pictures its own theme whatever
     the current one is. */
  .swatch[data-theme-swatch='light'] {
    background: #e9eaee;
  }
  .swatch[data-theme-swatch='dark'] {
    background: #24262b;
  }
  .swatch[data-theme-swatch='system'] {
    background: linear-gradient(135deg, #e9eaee 50%, #24262b 50%);
  }
  .mini-window {
    display: flex;
    flex-direction: column;
    gap: 0.2rem;
    height: 100%;
    padding: 0.3rem;
    border-radius: 5px;
    background: #ffffff;
    box-shadow: 0 1px 2px rgba(0, 0, 0, 0.18);
  }
  .swatch[data-theme-swatch='dark'] .mini-window {
    background: #191a1d;
  }
  .swatch[data-theme-swatch='system'] .mini-window {
    background: linear-gradient(135deg, #ffffff 50%, #191a1d 50%);
  }
  .mini-search,
  .mini-row {
    display: block;
    height: 0.28rem;
    border-radius: 2px;
    background: rgba(0, 0, 0, 0.14);
  }
  .mini-search {
    height: 0.36rem;
    margin-bottom: 0.05rem;
  }
  .mini-row.selected {
    background: #3156b8;
  }
  .mini-row.short {
    width: 60%;
  }
  .swatch[data-theme-swatch='dark'] .mini-search,
  .swatch[data-theme-swatch='dark'] .mini-row:not(.selected) {
    background: rgba(255, 255, 255, 0.16);
  }
  .swatch[data-theme-swatch='dark'] .mini-row.selected {
    background: #6c8dff;
  }
  .swatch[data-theme-swatch='system'] .mini-search,
  .swatch[data-theme-swatch='system'] .mini-row:not(.selected) {
    background: rgba(128, 128, 128, 0.35);
  }
  .check {
    position: absolute;
    right: 0.25rem;
    bottom: 0.25rem;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 1rem;
    height: 1rem;
    border-radius: 50%;
    background: var(--accent);
    color: var(--accent-fg);
  }
  .theme-label {
    font-size: 0.8571rem;
  }
  /* Layout pictures follow the current theme. Every picture shares one
     height; the width of the window inside it is the difference shown. */
  .layout-swatch {
    position: relative;
    display: flex;
    align-items: stretch;
    gap: 0.2rem;
    width: 100%;
    height: 4.3rem;
    padding: 0.45rem;
    border-radius: 9px;
    background: var(--settings-control-bg);
    box-shadow: 0 0 0 1px var(--settings-group-border);
    overflow: hidden;
  }
  .theme.selected .layout-swatch {
    box-shadow: 0 0 0 2px var(--accent);
  }
  .theme input:focus-visible + .layout-swatch {
    outline: 2px solid var(--accent);
    outline-offset: 4px;
  }
  .layout-window {
    display: flex;
    flex: 1 1 auto;
    gap: 0.25rem;
    padding: 0.3rem;
    border-radius: 5px;
    background: var(--bg);
    box-shadow: 0 1px 2px rgba(0, 0, 0, 0.18);
  }
  .layout-swatch[data-layout-swatch='compact'] .layout-window {
    flex: 0 0 55%;
  }
  .layout-list {
    display: flex;
    flex: 1 1 auto;
    flex-direction: column;
    gap: 0.2rem;
  }
  .layout-preview {
    flex: 0 0 42%;
    border-radius: 3px;
    background: color-mix(in srgb, var(--fg) 9%, transparent);
  }
  /* Where the compact palette widens to when the preview is asked for. */
  .layout-grow {
    flex: 1 1 auto;
    border: 1px dashed color-mix(in srgb, var(--fg) 30%, transparent);
    border-radius: 5px;
  }
  .layout-swatch .mini-search,
  .layout-swatch .mini-row:not(.selected) {
    background: color-mix(in srgb, var(--fg) 16%, transparent);
  }
  .layout-swatch .mini-row.selected {
    background: var(--accent);
  }
  .layout-note {
    margin: 0;
    padding: 0 0.75rem 0.75rem;
    color: var(--muted);
    font-size: 0.8125rem;
  }
  .theme.selected .theme-label {
    font-weight: 600;
  }
</style>
