<script lang="ts">
  import { tick } from 'svelte';

  import { messages } from '../lib/i18n/index.svelte';
  import { isImeComposing, menuStepChord } from '../lib/keybindings';
  import { tooltip } from '../lib/tooltip';
  import type { ContentKind } from '../lib/types';
  import { currentPaletteBindings } from '../stores/paletteBindings.svelte';
  import { setFiltersRetained } from '../stores/paletteSession.svelte';
  import {
    activeFilterCount,
    type DatePreset,
    FILTERABLE_KINDS,
    filterState,
    refreshSourceApps,
    setDatePreset,
    setSourceApp,
    sourceAppOptions,
    toggleKind,
    togglePinnedOnly,
  } from '../stores/searchFilters.svelte';
  import { runQuery, searchState } from '../stores/searchQuery.svelte';
  import { DATE_PRESETS, datePresetLabel, kindLabel } from './filterLabels';
  import Icon from './Icon.svelte';

  const t = $derived(messages());
  const f = $derived(t.palette.filters);
  const count = $derived(activeFilterCount());

  // Source-app options: the backend's whole-history list (`refreshSourceApps`),
  // led by the active selection and followed by any app on screen that the
  // last fetch predates. Deduped; the backend caps the list.
  const sourceApps = $derived.by((): string[] => {
    const seen = new Set<string>();
    const apps: string[] = [];
    const push = (name: string | undefined): void => {
      if (name === undefined || seen.has(name)) return;
      seen.add(name);
      apps.push(name);
    };
    push(filterState.sourceApp);
    for (const app of sourceAppOptions.apps) push(app);
    for (const result of searchState.results) push(result.sourceAppName);
    return apps;
  });
  // Sentinel for the leading "All apps" row, which clears the source app. The
  // prefix keeps it from colliding with a real app name.
  const ALL_APPS = '__nagori_all_apps__';
  type AppItem = { value: string; label: string; selected: boolean; alwaysShown?: boolean };
  const appItems = $derived<AppItem[]>(
    sourceApps.length === 0
      ? []
      : [
          {
            value: ALL_APPS,
            label: f.allApps,
            selected: filterState.sourceApp === undefined,
            alwaysShown: true,
          },
          ...sourceApps.map((app) => ({
            value: app,
            label: app,
            selected: filterState.sourceApp === app,
          })),
        ],
  );

  // Re-run the active query so a change takes effect right away; an empty
  // query falls through to the recent listing, which honours the same filter
  // set. Touching a filter also retires the "kept from last time" note.
  const rerun = (): Promise<void> => {
    setFiltersRetained(false);
    return runQuery(searchState.query);
  };
  const onDate = async (key: DatePreset): Promise<void> => {
    setDatePreset(key);
    await rerun();
  };
  const onKind = async (kind: ContentKind): Promise<void> => {
    toggleKind(kind);
    await rerun();
  };
  const onPinned = async (): Promise<void> => {
    togglePinnedOnly();
    await rerun();
  };
  const onSource = async (app: string): Promise<void> => {
    setSourceApp(app === ALL_APPS ? undefined : app);
    await rerun();
  };

  // The panel shows the filters, or — once the source-app row is chosen — the
  // list of apps in its place. Swapping the panel's content rather than
  // opening a second menu below it keeps every row inside the panel, which
  // scrolls on its own in a short window.
  let view = $state<'filters' | 'apps'>('filters');
  let appQuery = $state('');
  let appSearchEl: HTMLInputElement | undefined = $state();
  let sourceRowEl: HTMLButtonElement | undefined = $state();
  // A short list is scanned faster than it is searched.
  const APP_SEARCH_THRESHOLD = 8;
  const appSearchable = $derived(appItems.length > APP_SEARCH_THRESHOLD);
  const visibleApps = $derived.by(() => {
    const needle = appQuery.trim().toLocaleLowerCase();
    if (!appSearchable || needle === '') return appItems;
    return appItems.filter(
      (item) => item.alwaysShown === true || item.label.toLocaleLowerCase().includes(needle),
    );
  });

  const showApps = async (): Promise<void> => {
    void refreshSourceApps();
    appQuery = '';
    view = 'apps';
    await tick();
    if (appSearchable) {
      appSearchEl?.focus();
      return;
    }
    const els = controls();
    const current = els.findIndex((el) => el.getAttribute('aria-pressed') === 'true');
    focusControl(current >= 0 ? current : 0);
  };

  const showFilters = async (): Promise<void> => {
    view = 'filters';
    await tick();
    sourceRowEl?.focus();
  };

  const pickApp = async (app: string): Promise<void> => {
    await showFilters();
    await onSource(app);
  };

  let open = $state(false);
  let wrapperEl: HTMLDivElement | undefined = $state();
  let triggerEl: HTMLButtonElement | undefined = $state();
  let panelEl: HTMLDivElement | undefined = $state();
  const panelId = $props.id();

  const controls = (): HTMLElement[] =>
    panelEl ? Array.from(panelEl.querySelectorAll<HTMLElement>('button:not(:disabled)')) : [];

  const focusControl = (index: number): void => {
    const els = controls();
    if (els.length === 0) return;
    els[((index % els.length) + els.length) % els.length]?.focus();
  };

  const openPanel = async (): Promise<void> => {
    void refreshSourceApps();
    view = 'filters';
    open = true;
    await tick();
    // Land on the first condition in force, so reopening shows where the
    // current choice is; otherwise start at the top.
    const els = controls();
    const pressed = els.findIndex((el) => el.getAttribute('aria-pressed') === 'true');
    focusControl(pressed >= 0 ? pressed : 0);
  };

  const closePanel = (returnFocus = true): void => {
    if (!open) return;
    open = false;
    if (returnFocus) triggerEl?.focus();
  };

  const onTriggerClick = (): void => {
    if (open) closePanel(false);
    else void openPanel();
  };

  // While the panel is open, every key pressed in the menu — on the trigger
  // as well as in the panel (Shift+Tab can bring focus back to the trigger
  // with the panel still open) — stays here: the palette routes keys at the
  // window level, so an arrow would otherwise move the result selection,
  // Enter would paste, and Escape would dismiss the whole palette. Buttons
  // still activate on Enter / Space through their own default action. While
  // closed, only ↓ on the trigger is taken, to open the panel. The list's
  // other step chords (Ctrl+N / Ctrl+P on macOS) count as ↓ / ↑ throughout.
  const onKeydown = (event: KeyboardEvent): void => {
    const step = menuStepChord(event, currentPaletteBindings());
    if (!open) {
      if ((event.key !== 'ArrowDown' && step !== 'next') || event.target !== triggerEl) return;
      // Keep the palette from also moving the result selection.
      event.preventDefault();
      event.stopPropagation();
      void openPanel();
      return;
    }
    event.stopPropagation();
    if (isImeComposing(event)) return;
    const els = controls();
    const current = els.findIndex((el) => el === document.activeElement);
    // The app search field keeps its editing keys; ↓ moves into the list and
    // Enter picks the first app that matches.
    if (event.target === appSearchEl) {
      if (event.key === 'ArrowDown' || step === 'next') {
        event.preventDefault();
        els.find((el) => el.dataset.app !== undefined)?.focus();
      } else if (event.key === 'Enter') {
        event.preventDefault();
        const first = visibleApps.find((item) => item.alwaysShown !== true) ?? visibleApps[0];
        if (first) void pickApp(first.value);
      } else if (event.key === 'Escape') {
        event.preventDefault();
        void showFilters();
      }
      return;
    }
    if (step !== undefined) {
      event.preventDefault();
      focusControl(current + (step === 'next' ? 1 : -1));
      return;
    }
    switch (event.key) {
      case 'Escape':
        event.preventDefault();
        // From the app list, Escape steps back to the filters first.
        if (view === 'apps') void showFilters();
        else closePanel();
        break;
      case 'ArrowDown':
      case 'ArrowRight':
        event.preventDefault();
        focusControl(current + 1);
        break;
      case 'ArrowUp':
      case 'ArrowLeft':
        event.preventDefault();
        focusControl(current - 1);
        break;
      case 'Home':
        event.preventDefault();
        focusControl(0);
        break;
      case 'End':
        event.preventDefault();
        focusControl(els.length - 1);
        break;
    }
  };

  // Focus leaving the menu (Tab past its last control, a click on the list)
  // closes it, so it never lingers open over the results.
  const onFocusOut = (event: FocusEvent): void => {
    const next = event.relatedTarget;
    if (next instanceof Node && wrapperEl?.contains(next)) return;
    if (next === null) return;
    closePanel(false);
  };

  const onOutsidePointerDown = (event: PointerEvent): void => {
    if (wrapperEl && !wrapperEl.contains(event.target as Node)) closePanel(false);
  };
  $effect(() => {
    if (!open) return;
    window.addEventListener('pointerdown', onOutsidePointerDown, true);
    return () => window.removeEventListener('pointerdown', onOutsidePointerDown, true);
  });

  const appLabel = $derived(filterState.sourceApp ?? f.allApps);
  const triggerLabel = $derived(count > 0 ? f.menuActive(count) : f.menuLabel);
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="filter-menu" bind:this={wrapperEl} onfocusout={onFocusOut} onkeydown={onKeydown}>
  <button
    bind:this={triggerEl}
    type="button"
    class="tool"
    class:active={count > 0}
    data-testid="filter-menu-trigger"
    aria-haspopup="dialog"
    aria-expanded={open}
    aria-controls={open ? panelId : undefined}
    aria-label={triggerLabel}
    use:tooltip={triggerLabel}
    onclick={onTriggerClick}
  >
    <Icon name="sliders" size={18} />
    {#if count > 0}<span class="badge" aria-hidden="true">{count}</span>{/if}
  </button>

  {#if open}
    <div
      bind:this={panelEl}
      id={panelId}
      class="panel"
      role="dialog"
      aria-label={f.menuLabel}
      tabindex="-1"
    >
      {#if view === 'filters'}
        <div class="section" role="group" aria-labelledby={`${panelId}-date`}>
          <p class="heading" id={`${panelId}-date`}>{f.dateGroup}</p>
          <div class="options">
            {#each DATE_PRESETS as key (key)}
              <button
                type="button"
                class="option"
                aria-pressed={filterState.datePreset === key}
                onclick={() => void onDate(key)}>{datePresetLabel(key, f)}</button
              >
            {/each}
          </div>
        </div>
        <div class="section" role="group" aria-labelledby={`${panelId}-type`}>
          <p class="heading" id={`${panelId}-type`}>{f.typeGroup}</p>
          <div class="options">
            {#each FILTERABLE_KINDS as kind (kind)}
              <button
                type="button"
                class="option"
                aria-pressed={filterState.kinds.includes(kind)}
                onclick={() => void onKind(kind)}>{kindLabel(kind, f)}</button
              >
            {/each}
          </div>
        </div>
        <div class="section">
          <p class="heading" id={`${panelId}-source`}>{f.sourceGroup}</p>
          <button
            bind:this={sourceRowEl}
            type="button"
            class="source-row"
            class:active={filterState.sourceApp !== undefined}
            data-testid="filter-source-row"
            aria-describedby={`${panelId}-source`}
            disabled={appItems.length === 0}
            onclick={() => void showApps()}
          >
            <span class="source-label">{appLabel}</span>
            <span class="chevron" aria-hidden="true">›</span>
          </button>
        </div>
        <div class="section">
          <div class="options">
            <button
              type="button"
              class="option"
              aria-pressed={filterState.pinnedOnly}
              onclick={() => void onPinned()}>{f.pinned}</button
            >
          </div>
        </div>
      {:else}
        <div class="apps-head">
          <button
            type="button"
            class="back"
            data-testid="filter-apps-back"
            aria-label={f.backToFilters}
            onclick={() => void showFilters()}><span aria-hidden="true">‹</span></button
          >
          <p class="heading">{f.sourceGroup}</p>
        </div>
        {#if appSearchable}
          <input
            bind:this={appSearchEl}
            bind:value={appQuery}
            class="app-search"
            type="search"
            spellcheck="false"
            autocomplete="off"
            placeholder={f.searchApps}
            aria-label={f.searchApps}
          />
        {/if}
        <div class="app-list" role="group" aria-label={f.sourceGroup}>
          {#each visibleApps as item (item.value)}
            <button
              type="button"
              class="app"
              data-app={item.value}
              aria-pressed={item.selected}
              title={item.label}
              onclick={() => void pickApp(item.value)}
            >
              <span class="indicator" class:on={item.selected} aria-hidden="true"></span>
              <span class="app-label">{item.label}</span>
            </button>
          {/each}
          {#if appSearchable && visibleApps.every((item) => item.alwaysShown === true)}
            <p class="no-matches" role="status">{f.noAppMatches}</p>
          {/if}
        </div>
      {/if}
    </div>
  {/if}
</div>

<style>
  .filter-menu {
    position: relative;
    display: inline-flex;
  }
  .tool {
    position: relative;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 30px;
    height: 30px;
    padding: 0;
    border: none;
    border-radius: 7px;
    background: transparent;
    color: var(--muted, rgba(255, 255, 255, 0.55));
    cursor: pointer;
  }
  .tool:hover,
  .tool[aria-expanded='true'] {
    background: color-mix(in srgb, var(--fg, #f5f5f5) 8%, transparent);
    color: var(--fg, #f5f5f5);
  }
  .tool.active {
    color: var(--accent, #6c8dff);
  }
  .tool:focus-visible {
    outline: 2px solid var(--accent, #6c8dff);
    outline-offset: 1px;
  }
  .badge {
    position: absolute;
    top: 1px;
    right: 0;
    min-width: 14px;
    height: 14px;
    padding: 0 3px;
    border-radius: 999px;
    background: var(--accent, #6c8dff);
    color: var(--accent-fg, #14161a);
    font-size: 10px;
    font-weight: 700;
    line-height: 14px;
    text-align: center;
  }
  .panel {
    position: absolute;
    top: calc(100% + 0.6rem);
    right: -2.4rem;
    z-index: 30;
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
    width: 19rem;
    max-width: calc(100vw - 2rem);
    /* Never taller than the window below the search field: in a short
       window the panel scrolls instead of being cut off by the palette. */
    max-height: calc(100vh - 5.5rem);
    overflow-y: auto;
    padding: 0.75rem;
    /* Opaque: the panel overlays the result list. */
    background: var(--bg-overlay, #1d1f23);
    border: 1px solid var(--border-strong, rgba(255, 255, 255, 0.24));
    border-radius: 12px;
    box-shadow: 0 0.75rem 2rem rgba(0, 0, 0, 0.4);
  }
  .section {
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
  }
  .source-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.5rem;
    width: 100%;
    padding: 0.3rem 0.6rem;
    border: 1px solid var(--border-strong, rgba(255, 255, 255, 0.2));
    border-radius: 8px;
    background: transparent;
    color: var(--fg-secondary, rgba(255, 255, 255, 0.72));
    font: inherit;
    font-size: 0.8rem;
    text-align: left;
    cursor: pointer;
  }
  .source-row.active {
    border-color: var(--accent, #6c8dff);
    color: var(--fg, #f5f5f5);
  }
  .source-row:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }
  .source-label,
  .app-label {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .chevron {
    flex: none;
    color: var(--muted, rgba(255, 255, 255, 0.55));
  }
  .apps-head {
    display: flex;
    align-items: center;
    gap: 0.35rem;
  }
  .back {
    width: 24px;
    height: 24px;
    padding: 0;
    border: none;
    border-radius: 6px;
    background: transparent;
    color: var(--fg, #f5f5f5);
    font: inherit;
    font-size: 1.1rem;
    line-height: 1;
    cursor: pointer;
  }
  .back:hover,
  .app:hover,
  .source-row:hover:not(:disabled) {
    background: color-mix(in srgb, var(--fg, #f5f5f5) 8%, transparent);
  }
  .app-search {
    padding: 0.3rem 0.5rem;
    border: 1px solid var(--border-strong, rgba(255, 255, 255, 0.2));
    border-radius: 6px;
    background: transparent;
    color: var(--fg, #f5f5f5);
    font: inherit;
    font-size: 0.8rem;
  }
  .app-list {
    display: flex;
    flex-direction: column;
    gap: 0.1rem;
  }
  .app {
    display: flex;
    align-items: center;
    gap: 0.45rem;
    padding: 0.3rem 0.45rem;
    border: none;
    border-radius: 6px;
    background: transparent;
    color: var(--fg-secondary, rgba(255, 255, 255, 0.72));
    font: inherit;
    font-size: 0.8rem;
    text-align: left;
    cursor: pointer;
  }
  .app[aria-pressed='true'] {
    color: var(--fg, #f5f5f5);
  }
  .indicator {
    flex: none;
    position: relative;
    width: 0.8rem;
    height: 0.8rem;
    border: 1.5px solid var(--border-strong, rgba(255, 255, 255, 0.24));
    border-radius: 50%;
  }
  .indicator.on {
    border-color: var(--accent, #6c8dff);
  }
  .indicator.on::after {
    content: '';
    position: absolute;
    inset: 0.15rem;
    border-radius: 50%;
    background: var(--accent, #6c8dff);
  }
  .no-matches {
    margin: 0;
    padding: 0.3rem 0.45rem;
    color: var(--muted, rgba(255, 255, 255, 0.55));
    font-size: 0.8rem;
  }
  .back:focus-visible,
  .app:focus-visible,
  .source-row:focus-visible,
  .app-search:focus-visible {
    outline: 2px solid var(--accent, #6c8dff);
    outline-offset: -2px;
  }
  .heading {
    margin: 0;
    color: var(--muted, rgba(255, 255, 255, 0.55));
    font-size: 0.72rem;
  }
  .options {
    display: flex;
    flex-wrap: wrap;
    gap: 0.3rem;
  }
  .option {
    padding: 0.2rem 0.65rem;
    border: 1px solid var(--border-strong, rgba(255, 255, 255, 0.2));
    border-radius: 999px;
    background: transparent;
    color: var(--fg-secondary, rgba(255, 255, 255, 0.72));
    font: inherit;
    font-size: 0.78rem;
    white-space: nowrap;
    cursor: pointer;
  }
  .option:hover {
    color: var(--fg, #f5f5f5);
    border-color: var(--border-hover, rgba(255, 255, 255, 0.32));
  }
  .option[aria-pressed='true'] {
    color: var(--accent-fg, #14161a);
    background: var(--accent, #6c8dff);
    border-color: var(--accent, #6c8dff);
  }
  .option:focus-visible {
    outline: 2px solid var(--accent, #6c8dff);
    outline-offset: 2px;
  }
</style>
