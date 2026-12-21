import { cleanup, fireEvent, render } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { en } from '../../lib/i18n/locales/en';
import type { AppSettings } from '../../lib/types';
import AppearancePage from './AppearancePage.svelte';

const settings = (overrides: Partial<AppSettings> = {}): AppSettings =>
  ({
    appearance: 'system',
    locale: 'system',
    paletteRowCount: 12,
    paletteLayout: 'split',
    palettePosition: 'center',
    recentOrder: 'by_recency',
    ...overrides,
  }) as AppSettings;

const props = (value: AppSettings) => ({
  settings: value,
  t: en,
  debounceNumberMs: 0,
  scheduleSave: vi.fn(),
  clampRowCount: (raw: number) => raw,
  onLocaleChange: vi.fn(),
  onAppearanceChange: vi.fn(),
});

afterEach(() => {
  cleanup();
});

describe('AppearancePage', () => {
  it('offers the three layouts as pictures, with the current one checked', () => {
    const { getByRole, getByText } = render(AppearancePage, { props: props(settings()) });
    const options = en.settings.display.paletteLayoutOptions;
    expect((getByRole('radio', { name: options.split }) as HTMLInputElement).checked).toBe(true);
    expect((getByRole('radio', { name: options.list_only }) as HTMLInputElement).checked).toBe(
      false,
    );
    expect((getByRole('radio', { name: options.compact }) as HTMLInputElement).checked).toBe(false);
    // The note on compact sits under the pictures, not inside one card.
    const note = getByText(new RegExp(en.settings.display.paletteLayoutCompactNote));
    expect(note.closest('label')).toBeNull();
  });

  it('saves the layout picked from its picture', async () => {
    const value = settings();
    const view = props(value);
    const { getByRole } = render(AppearancePage, { props: view });
    await fireEvent.click(
      getByRole('radio', { name: en.settings.display.paletteLayoutOptions.list_only }),
    );
    expect(value.paletteLayout).toBe('list_only');
    expect(view.scheduleSave).toHaveBeenCalledWith(0);
  });

  it('offers the last place as a third opening position and saves it', async () => {
    const value = settings();
    const view = props(value);
    const { getByLabelText } = render(AppearancePage, { props: view });
    const select = getByLabelText(en.settings.display.palettePosition) as HTMLSelectElement;
    expect([...select.options].map((option) => option.value)).toEqual([
      'center',
      'pointer',
      'last',
    ]);
    await fireEvent.change(select, { target: { value: 'last' } });
    expect(value.palettePosition).toBe('last');
    expect(view.scheduleSave).toHaveBeenCalled();
  });
});
