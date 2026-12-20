import { cleanup, render } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../lib/tauri', async () => {
  const { tauriMock } = await import('../test-helpers/moduleMocks');
  return tauriMock({ isTauri: vi.fn(() => false) });
});

vi.mock('../lib/commands', async () =>
  (await import('../test-helpers/moduleMocks')).commandsMock(),
);

import type { SearchResultDto } from '../lib/types';
import { clearFilters, filterState, sourceAppOptions } from '../stores/searchFilters.svelte';
import { searchState } from '../stores/searchQuery.svelte';
import { settingsState } from '../stores/settings.svelte';
import FilterMenu from './FilterMenu.svelte';

const useCursorKeys = (): void => {
  settingsState.settings = {
    paletteHotkeys: { 'select-next': 'Alt+J', 'select-previous': 'Alt+K' },
  } as unknown as NonNullable<typeof settingsState.settings>;
};

const result = (id: string, sourceAppName?: string): SearchResultDto => ({
  id,
  kind: 'text',
  preview: id,
  score: 1,
  createdAt: new Date().toISOString(),
  pinned: false,
  sensitivity: 'Public',
  rankReasons: ['Recent'],
  ...(sourceAppName !== undefined ? { sourceAppName } : {}),
  representationSummary: [],
});

beforeEach(() => {
  clearFilters();
  sourceAppOptions.apps = [];
  searchState.query = '';
  searchState.results = [];
});

afterEach(cleanup);

describe('FilterMenu', () => {
  it('opens a panel holding every filter from one trigger', async () => {
    const user = userEvent.setup();
    const { getByRole, getByTestId, queryByRole } = render(FilterMenu);
    expect(queryByRole('dialog', { name: 'Filters' })).toBeNull();
    await user.click(getByRole('button', { name: 'Filters' }));
    expect(getByRole('dialog', { name: 'Filters' })).toBeDefined();
    for (const name of ['Today', 'Yesterday', 'Last 7 days', 'Last 30 days', 'Pinned']) {
      expect(getByRole('button', { name })).toBeDefined();
    }
    for (const name of ['Text', 'URL', 'Code', 'Image', 'Files']) {
      expect(getByRole('button', { name })).toBeDefined();
    }
    // No source apps known yet, so the app list cannot open.
    expect(getByTestId('filter-source-row').hasAttribute('disabled')).toBe(true);
  });

  it('toggles the date, kind and pinned conditions and counts them on the trigger', async () => {
    const user = userEvent.setup();
    const { getByRole } = render(FilterMenu);
    await user.click(getByRole('button', { name: 'Filters' }));
    await user.click(getByRole('button', { name: 'Today' }));
    expect(filterState.datePreset).toBe('today');
    await user.click(getByRole('button', { name: 'Last 7 days' }));
    expect(filterState.datePreset).toBe('last7days');
    await user.click(getByRole('button', { name: 'URL' }));
    await user.click(getByRole('button', { name: 'Code' }));
    expect(filterState.kinds).toEqual(['url', 'code']);
    const pinned = getByRole('button', { name: 'Pinned' });
    await user.click(pinned);
    expect(filterState.pinnedOnly).toBe(true);
    expect(pinned.getAttribute('aria-pressed')).toBe('true');
    expect(getByRole('button', { name: 'Filters (4 applied)' })).toBeDefined();
    // Re-clicking the active preset turns it off.
    await user.click(getByRole('button', { name: 'Last 7 days' }));
    expect(filterState.datePreset).toBe('none');
  });

  it('swaps the panel for the app list to single-select a source app', async () => {
    sourceAppOptions.apps = ['Slack', 'Chrome', 'Notes'];
    searchState.results = [result('a', 'Chrome'), result('b', 'Terminal')];
    const user = userEvent.setup();
    const { getAllByRole, getByRole, getByTestId, queryByRole } = render(FilterMenu);
    await user.click(getByRole('button', { name: 'Filters' }));
    await user.click(getByTestId('filter-source-row'));
    // The filters give way to the list, inside the same panel.
    expect(queryByRole('button', { name: 'Today' })).toBeNull();
    const apps = getAllByRole('button').filter((el) => el.dataset.app !== undefined);
    expect(apps.map((item) => item.textContent?.trim())).toEqual([
      'All apps',
      'Slack',
      'Chrome',
      'Notes',
      'Terminal',
    ]);
    await user.click(getByRole('button', { name: 'Chrome' }));
    expect(filterState.sourceApp).toBe('Chrome');
    // Picking returns to the filters, on the source row, panel still open.
    expect(document.activeElement).toBe(getByTestId('filter-source-row'));
    expect(getByTestId('filter-source-row').textContent).toContain('Chrome');
    await user.click(getByTestId('filter-source-row'));
    // Only the chosen app carries the check mark.
    const checked = getAllByRole('button').filter((el) => el.querySelector('.indicator svg'));
    expect(checked.map((el) => el.textContent?.trim())).toEqual(['Chrome']);
    expect(getByRole('button', { name: 'Chrome' }).getAttribute('aria-pressed')).toBe('true');
    await user.click(getByRole('button', { name: 'All apps' }));
    expect(filterState.sourceApp).toBeUndefined();
    expect(getByRole('dialog', { name: 'Filters' })).toBeDefined();
  });

  it('searches a long app list and steps back with Escape', async () => {
    sourceAppOptions.apps = Array.from({ length: 12 }, (_, i) => `App ${i}`).concat('Terminal');
    const user = userEvent.setup();
    const { getByRole, getByTestId, queryByRole } = render(FilterMenu);
    await user.click(getByRole('button', { name: 'Filters' }));
    await user.click(getByTestId('filter-source-row'));
    const search = getByRole('searchbox', { name: 'Search apps' });
    expect(document.activeElement).toBe(search);
    await user.keyboard('term');
    expect(queryByRole('button', { name: 'App 3' })).toBeNull();
    await user.keyboard('{Enter}');
    expect(filterState.sourceApp).toBe('Terminal');
    await user.click(getByTestId('filter-source-row'));
    await user.keyboard('{Escape}');
    // Escape leaves the list for the filters, not the panel.
    expect(getByRole('dialog', { name: 'Filters' })).toBeDefined();
    expect(document.activeElement).toBe(getByTestId('filter-source-row'));
  });

  it('lets a short window scroll the panel rather than cut it off', async () => {
    const user = userEvent.setup();
    const { getByRole } = render(FilterMenu);
    await user.click(getByRole('button', { name: 'Filters' }));
    expect(getByRole('dialog', { name: 'Filters' }).classList.contains('panel')).toBe(true);
  });

  it('is operable from the keyboard without reaching the palette', async () => {
    const user = userEvent.setup();
    const windowKeys: string[] = [];
    const spy = (event: KeyboardEvent): void => {
      windowKeys.push(event.key);
    };
    window.addEventListener('keydown', spy);
    try {
      const { getByRole, queryByRole } = render(FilterMenu);
      getByRole('button', { name: 'Filters' }).focus();
      await user.keyboard('{ArrowDown}');
      expect(getByRole('dialog', { name: 'Filters' })).toBeDefined();
      // Focus lands on the first option; arrows move between the controls.
      expect(document.activeElement).toBe(getByRole('button', { name: 'Today' }));
      await user.keyboard('{ArrowRight}');
      expect(document.activeElement).toBe(getByRole('button', { name: 'Yesterday' }));
      await user.keyboard('{Enter}');
      expect(filterState.datePreset).toBe('yesterday');
      await user.keyboard('{Escape}');
      expect(queryByRole('dialog', { name: 'Filters' })).toBeNull();
      expect(document.activeElement).toBe(getByRole('button', { name: 'Filters (1 applied)' }));
      expect(windowKeys).toEqual([]);
    } finally {
      window.removeEventListener('keydown', spy);
    }
  });

  it('steps with Ctrl+N / Ctrl+P like the result list, without moving the list', async () => {
    const user = userEvent.setup();
    const windowKeys: string[] = [];
    const spy = (event: KeyboardEvent): void => {
      windowKeys.push(event.key);
    };
    window.addEventListener('keydown', spy);
    try {
      const { getByRole } = render(FilterMenu);
      getByRole('button', { name: 'Filters' }).focus();
      // Ctrl+N on the trigger opens the panel, like ↓.
      await user.keyboard('{Control>}n{/Control}');
      expect(getByRole('dialog', { name: 'Filters' })).toBeDefined();
      expect(document.activeElement).toBe(getByRole('button', { name: 'Today' }));
      // One press, one control.
      await user.keyboard('{Control>}n{/Control}');
      expect(document.activeElement).toBe(getByRole('button', { name: 'Yesterday' }));
      await user.keyboard('{Control>}p{/Control}');
      expect(document.activeElement).toBe(getByRole('button', { name: 'Today' }));
      // Only the bare modifier pressed on the closed trigger gets through.
      expect(windowKeys.filter((key) => key !== 'Control')).toEqual([]);
    } finally {
      window.removeEventListener('keydown', spy);
    }
  });

  it('steps with the cursor keys set in Settings instead of Ctrl+N', async () => {
    useCursorKeys();
    const user = userEvent.setup();
    try {
      const { getByRole } = render(FilterMenu);
      await user.click(getByRole('button', { name: 'Filters' }));
      expect(document.activeElement).toBe(getByRole('button', { name: 'Today' }));
      await user.keyboard('{Control>}n{/Control}');
      expect(document.activeElement).toBe(getByRole('button', { name: 'Today' }));
      await user.keyboard('{Alt>}j{/Alt}');
      expect(document.activeElement).toBe(getByRole('button', { name: 'Yesterday' }));
      await user.keyboard('{Alt>}k{/Alt}');
      expect(document.activeElement).toBe(getByRole('button', { name: 'Today' }));
    } finally {
      settingsState.settings = undefined;
    }
  });

  it('moves from the app search into the list with Ctrl+N', async () => {
    sourceAppOptions.apps = Array.from({ length: 12 }, (_, i) => `App ${i}`);
    const user = userEvent.setup();
    const { getByRole, getByTestId } = render(FilterMenu);
    await user.click(getByRole('button', { name: 'Filters' }));
    await user.click(getByTestId('filter-source-row'));
    expect(document.activeElement).toBe(getByRole('searchbox', { name: 'Search apps' }));
    await user.keyboard('{Control>}n{/Control}');
    expect(document.activeElement).toBe(getByRole('button', { name: 'All apps' }));
    await user.keyboard('{Control>}n{/Control}');
    expect(document.activeElement).toBe(getByRole('button', { name: 'App 0' }));
  });

  it('keeps Escape from the palette when focus is back on the trigger with the panel open', async () => {
    const user = userEvent.setup();
    const windowKeys: string[] = [];
    const spy = (event: KeyboardEvent): void => {
      windowKeys.push(event.key);
    };
    window.addEventListener('keydown', spy);
    try {
      const { getByRole, queryByRole } = render(FilterMenu);
      await user.click(getByRole('button', { name: 'Filters' }));
      await user.keyboard('{Shift>}{Tab}{/Shift}');
      expect(document.activeElement).toBe(getByRole('button', { name: 'Filters' }));
      expect(getByRole('dialog', { name: 'Filters' })).toBeDefined();
      await user.keyboard('{Escape}');
      expect(queryByRole('dialog', { name: 'Filters' })).toBeNull();
      expect(windowKeys.filter((key) => key === 'Escape')).toEqual([]);
    } finally {
      window.removeEventListener('keydown', spy);
    }
  });

  it('reopens on the condition already in force', async () => {
    filterState.kinds = ['image'];
    const user = userEvent.setup();
    const { getByRole } = render(FilterMenu);
    await user.click(getByRole('button', { name: 'Filters (1 applied)' }));
    expect(document.activeElement).toBe(getByRole('button', { name: 'Image' }));
  });

  it('tightens the panel in the compact layout only', async () => {
    const user = userEvent.setup();
    const { getByRole, rerender } = render(FilterMenu);
    await user.click(getByRole('button', { name: 'Filters' }));
    expect(getByRole('dialog', { name: 'Filters' }).classList.contains('compact')).toBe(false);
    await rerender({ compact: true });
    expect(getByRole('dialog', { name: 'Filters' }).classList.contains('compact')).toBe(true);
  });

  it('closes on a click outside', async () => {
    const user = userEvent.setup();
    const { getByRole, queryByRole } = render(FilterMenu);
    await user.click(getByRole('button', { name: 'Filters' }));
    await user.click(document.body);
    expect(queryByRole('dialog', { name: 'Filters' })).toBeNull();
  });
});
