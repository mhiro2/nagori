import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { en } from '../../lib/i18n/locales/en';
import type { AppSettings } from '../../lib/types';
import HistoryRetention from './HistoryRetention.svelte';

const DEBOUNCE = 400;

const renderRetention = (overrides: Partial<AppSettings> = {}) => {
  const settings = $state({
    historyRetentionCount: 1000,
    historyRetentionDays: null,
    maxTotalBytes: null,
    ...overrides,
  } as AppSettings);
  const scheduleSave = vi.fn();
  render(HistoryRetention, { settings, t: en, debounceNumberMs: DEBOUNCE, scheduleSave });
  return { settings, scheduleSave };
};

const field = (label: string): HTMLInputElement => screen.getByLabelText<HTMLInputElement>(label);

afterEach(cleanup);

describe('HistoryRetention', () => {
  it('keeps at least one item', () => {
    renderRetention();
    expect(field(en.settings.retention.maxCount).min).toBe('1');
  });

  it('shows no limit as 0 and stores 0 as no limit', async () => {
    const { settings, scheduleSave } = renderRetention();
    const days = field(en.settings.retention.maxDays);
    const storage = field(en.settings.retention.maxTotalBytes);
    expect([days.value, storage.value]).toEqual(['0', '0']);

    await fireEvent.input(days, { target: { value: '30' } });
    await fireEvent.input(storage, { target: { value: '512' } });
    expect(settings.historyRetentionDays).toBe(30);
    expect(settings.maxTotalBytes).toBe(512 * 1024 * 1024);

    await fireEvent.input(days, { target: { value: '0' } });
    await fireEvent.input(storage, { target: { value: '0' } });
    expect(settings.historyRetentionDays).toBeNull();
    expect(settings.maxTotalBytes).toBeNull();
    expect(scheduleSave).toHaveBeenCalledWith(DEBOUNCE);
  });

  it('says what a limit removes and what it spares', () => {
    renderRetention();
    expect(screen.getByText(en.settings.retention.sectionHelp)).toBeTruthy();
  });
});
