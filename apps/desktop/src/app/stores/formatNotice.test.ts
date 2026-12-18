import { afterEach, describe, expect, it, vi } from 'vitest';

import { clearFormatNotice, showFormatNotice } from './formatNotice';
import { searchState } from './searchQuery.svelte';

afterEach(() => {
  clearFormatNotice();
  searchState.errorMessage = undefined;
  vi.useRealTimers();
});

describe('format notice', () => {
  it('clears itself after a few seconds', () => {
    vi.useFakeTimers();
    showFormatNotice('No other format');
    expect(searchState.errorMessage).toBe('No other format');
    vi.advanceTimersByTime(2999);
    expect(searchState.errorMessage).toBe('No other format');
    vi.advanceTimersByTime(1);
    expect(searchState.errorMessage).toBeUndefined();
  });

  it('clears on request but leaves a message that replaced it', () => {
    showFormatNotice('No other format');
    clearFormatNotice();
    expect(searchState.errorMessage).toBeUndefined();

    showFormatNotice('No other format');
    searchState.errorMessage = 'paste failed';
    clearFormatNotice();
    expect(searchState.errorMessage).toBe('paste failed');
  });
});
