<script lang="ts" module>
  import type { IconName } from '../Icon.svelte';

  export type SettingsNavItem<Page extends string> = {
    page: Page;
    label: string;
    icon: IconName;
  };
</script>

<script lang="ts" generics="Page extends string">
  import Icon from '../Icon.svelte';

  // Left-hand page list of the Settings window. A vertical tablist: ↑ / ↓
  // move between pages (and select them), Home / End jump to the ends, and
  // Tab leaves the list for the page. Only the selected page is in the tab
  // order, so the list is one stop when tabbing through the window.
  type Props = {
    groups: readonly (readonly SettingsNavItem<Page>[])[];
    active: Page;
    label: string;
    panelId: string;
    tabId: (page: Page) => string;
    onSelect: (page: Page) => void;
  };

  const { groups, active, label, panelId, tabId, onSelect }: Props = $props();

  let listEl: HTMLDivElement | undefined = $state();

  const flat = $derived(groups.flat());

  const focusPage = (page: Page): void => {
    onSelect(page);
    // Focus after the selection so the roving tabindex already points here.
    queueMicrotask(() => {
      listEl?.querySelector<HTMLButtonElement>(`[data-page="${page}"]`)?.focus();
    });
  };

  const onKeydown = (event: KeyboardEvent, page: Page): void => {
    const index = flat.findIndex((item) => item.page === page);
    if (index < 0) return;
    let next: number | undefined;
    if (event.key === 'ArrowDown') next = (index + 1) % flat.length;
    else if (event.key === 'ArrowUp') next = (index - 1 + flat.length) % flat.length;
    else if (event.key === 'Home') next = 0;
    else if (event.key === 'End') next = flat.length - 1;
    if (next === undefined) return;
    event.preventDefault();
    const target = flat[next];
    if (target) focusPage(target.page);
  };
</script>

<nav class="sidebar">
  <div
    class="list"
    role="tablist"
    aria-orientation="vertical"
    aria-label={label}
    bind:this={listEl}
  >
    {#each groups as group, groupIndex (groupIndex)}
      {#if groupIndex > 0}
        <div class="separator" role="presentation"></div>
      {/if}
      {#each group as item (item.page)}
        <button
          type="button"
          role="tab"
          id={tabId(item.page)}
          data-page={item.page}
          aria-selected={active === item.page}
          aria-controls={panelId}
          tabindex={active === item.page ? 0 : -1}
          class={{ active: active === item.page }}
          onclick={() => onSelect(item.page)}
          onkeydown={(event) => onKeydown(event, item.page)}
        >
          <span class="tile" data-page={item.page}><Icon name={item.icon} size={13} /></span>
          <span class="label">{item.label}</span>
        </button>
      {/each}
    {/each}
  </div>
</nav>

<style>
  .sidebar {
    display: flex;
    flex-direction: column;
    min-height: 0;
    padding: 0.75rem 0.5rem;
    border-right: 1px solid var(--settings-divider);
    background: var(--settings-sidebar-bg);
    overflow-y: auto;
  }
  .list {
    display: flex;
    flex-direction: column;
    gap: 0.1rem;
  }
  .separator {
    height: 0.65rem;
  }
  button {
    display: flex;
    align-items: center;
    gap: 0.55rem;
    width: 100%;
    min-height: 2.25rem;
    padding: 0.25rem 0.5rem;
    border: none;
    border-radius: 7px;
    background: transparent;
    color: var(--fg);
    font: inherit;
    font-size: 0.9286rem;
    text-align: left;
    cursor: default;
  }
  button:hover:not(.active) {
    background: var(--card-hover);
  }
  button.active {
    background: var(--settings-nav-selected);
    font-weight: 600;
  }
  button:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .label {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  /* Coloured glyph tiles, one hue per page, white glyph in both themes so
     the list is scannable at a glance the way the macOS settings list is. */
  .tile {
    display: inline-flex;
    flex: none;
    align-items: center;
    justify-content: center;
    width: 1.35rem;
    height: 1.35rem;
    border-radius: 6px;
    background: #8e8e93;
    color: #ffffff;
  }
  .tile[data-page='general'] {
    background: #8e8e93;
  }
  .tile[data-page='appearance'] {
    background: linear-gradient(135deg, #5e5ce6, #bf5af2);
  }
  .tile[data-page='shortcuts'] {
    background: #636366;
  }
  .tile[data-page='privacy'] {
    background: #0a84ff;
  }
  .tile[data-page='ai'] {
    background: linear-gradient(135deg, #ff375f, #bf5af2);
  }
  .tile[data-page='cli'] {
    background: #2c2c2e;
    color: #32d74b;
  }
  .tile[data-page='advanced'] {
    background: #7c7c82;
  }
  .tile[data-page='setup'] {
    background: #0a84ff;
  }
</style>
