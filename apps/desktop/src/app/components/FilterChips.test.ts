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

import { setFiltersRetained } from '../stores/paletteSession.svelte';
import { clearFilters, filterState, setDatePreset } from '../stores/searchFilters.svelte';
import { searchState } from '../stores/searchQuery.svelte';
import FilterChips from './FilterChips.svelte';

beforeEach(() => {
  clearFilters();
  searchState.query = '';
  searchState.results = [];
});

afterEach(cleanup);

describe('FilterChips', () => {
  it('renders nothing while no filter is in force', () => {
    const { queryByTestId } = render(FilterChips);
    expect(queryByTestId('applied-filters')).toBeNull();
  });

  it('lists each condition in force as its own removable chip', () => {
    setDatePreset('today');
    filterState.pinnedOnly = true;
    filterState.kinds = ['url'];
    filterState.sourceApp = 'Chrome';
    const { getByRole, getByTestId } = render(FilterChips);
    expect(getByTestId('applied-filters').getAttribute('aria-label')).toBe('Applied filters');
    for (const label of ['Today', 'Pinned', 'URL', 'Chrome']) {
      expect(getByRole('button', { name: `Remove filter: ${label}` })).toBeDefined();
    }
  });

  it('removes one condition and keeps the rest', async () => {
    setDatePreset('today');
    filterState.kinds = ['url', 'code'];
    const user = userEvent.setup();
    const { getByRole, queryByRole } = render(FilterChips);
    await user.click(getByRole('button', { name: 'Remove filter: URL' }));
    expect(filterState.kinds).toEqual(['code']);
    expect(filterState.datePreset).toBe('today');
    expect(queryByRole('button', { name: 'Remove filter: URL' })).toBeNull();
    // Focus moves on to the neighbouring chip.
    expect(document.activeElement).toBe(getByRole('button', { name: 'Remove filter: Code' }));
  });

  it('clears every condition and hands focus back when emptied', async () => {
    setDatePreset('today');
    filterState.sourceApp = 'Slack';
    const onEmptied = vi.fn();
    const user = userEvent.setup();
    const { getByRole, queryByTestId } = render(FilterChips, { props: { onEmptied } });
    await user.click(getByRole('button', { name: 'Clear all' }));
    expect(filterState.datePreset).toBe('none');
    expect(filterState.sourceApp).toBeUndefined();
    expect(queryByTestId('applied-filters')).toBeNull();
    expect(onEmptied).toHaveBeenCalledOnce();
  });

  it('hands focus back once the last chip is removed', async () => {
    filterState.pinnedOnly = true;
    const onEmptied = vi.fn();
    const user = userEvent.setup();
    const { getByRole } = render(FilterChips, { props: { onEmptied } });
    await user.click(getByRole('button', { name: 'Remove filter: Pinned' }));
    expect(filterState.pinnedOnly).toBe(false);
    expect(onEmptied).toHaveBeenCalledOnce();
  });

  it('notes filters kept from last time until one changes', async () => {
    const user = userEvent.setup();
    setDatePreset('today');
    filterState.pinnedOnly = true;
    setFiltersRetained(true);
    const { getByRole, getByTestId, queryByTestId } = render(FilterChips);
    expect(getByTestId('filters-retained').textContent).toBe('Kept from last time');
    await user.click(getByRole('button', { name: 'Remove filter: Pinned' }));
    expect(queryByTestId('filters-retained')).toBeNull();
  });
});
