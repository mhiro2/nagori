import { cleanup, render } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { en } from '../../lib/i18n/locales/en';
import type { AppSettings } from '../../lib/types';
import AppearancePage from './AppearancePage.svelte';

const settings = (overrides: Partial<AppSettings> = {}): AppSettings =>
  ({
    appearance: 'system',
    locale: 'system',
    paletteRowCount: 12,
    showPreviewPane: true,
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
  it('keeps the preview pane switch for the side-by-side layout', () => {
    const { getByRole } = render(AppearancePage, { props: props(settings()) });
    const toggle = getByRole('checkbox', { name: en.settings.display.previewPane });
    expect((toggle as HTMLInputElement).disabled).toBe(false);
  });

  it('disables the preview pane switch in the compact layout and says why', () => {
    const value = settings({ paletteLayout: 'compact', showPreviewPane: false });
    const { getByRole, getByText } = render(AppearancePage, { props: props(value) });
    const toggle = getByRole('checkbox', { name: en.settings.display.previewPane });
    expect((toggle as HTMLInputElement).disabled).toBe(true);
    // The stored value is left alone for when the side-by-side layout returns.
    expect((toggle as HTMLInputElement).checked).toBe(false);
    expect(getByText(en.settings.display.previewPaneCompactNote)).toBeTruthy();
  });
});
