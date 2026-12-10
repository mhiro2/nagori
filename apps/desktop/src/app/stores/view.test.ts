import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../lib/tauri', async () => (await import('../test-helpers/moduleMocks')).tauriMock());

vi.mock('../lib/commands', async () =>
  (await import('../test-helpers/moduleMocks')).commandsMock(),
);

import { searchClipboard } from '../lib/commands';
import { resetSearchRuntimeForTest, scheduleQuery, searchState } from './searchQuery.svelte';
import { showPalette, showSettings, viewState } from './view.svelte';

beforeEach(() => {
  vi.useFakeTimers();
  searchState.query = '';
  searchState.appliedQuery = '';
  showPalette();
});

afterEach(() => {
  vi.useRealTimers();
  resetSearchRuntimeForTest();
});

describe('view store', () => {
  it('leaves a throttled search to fire while the palette stays up', async () => {
    vi.mocked(searchClipboard).mockResolvedValue({
      results: [],
      totalCandidates: 0,
      searchElapsedMs: 0,
      summaryElapsedMs: 0,
      totalElapsedMs: 0,
    });
    scheduleQuery('needl');
    scheduleQuery('needle');
    showPalette();
    await vi.runAllTimersAsync();
    expect(searchClipboard).toHaveBeenCalledTimes(2);
    expect(searchClipboard).toHaveBeenLastCalledWith(expect.objectContaining({ query: 'needle' }));
  });

  it('switching to settings drops a throttled palette search', async () => {
    scheduleQuery('needl');
    scheduleQuery('needle');
    showSettings();
    expect(viewState.current).toBe('settings');

    // The parked search would otherwise fire against the hidden palette.
    await vi.runAllTimersAsync();
    expect(searchClipboard).toHaveBeenCalledTimes(1);
    expect(searchClipboard).not.toHaveBeenCalledWith(expect.objectContaining({ query: 'needle' }));

    showPalette();
    expect(viewState.current).toBe('palette');
  });
});
