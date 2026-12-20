import { cleanup, fireEvent, render } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { DEFAULT_LOCALE, setLocale } from '../lib/i18n/index.svelte';
import SearchBox from './SearchBox.svelte';

afterEach(() => {
  cleanup();
  setLocale(DEFAULT_LOCALE);
});

describe('SearchBox', () => {
  it('delegates each typed character to onInput, ending with the full needle', async () => {
    const user = userEvent.setup();
    // SearchBox uses one-way `{value}` binding, so the parent owns the state.
    // Mirror that here by re-rendering with the latest value after each input,
    // otherwise the controlled input keeps snapping back to ''.
    let value = '';
    const onInput = vi.fn((next: string) => {
      value = next;
      void result.rerender({ value, onInput });
    });
    const result = render(SearchBox, { props: { value, onInput } });
    const input = result.getByRole('combobox') as HTMLInputElement;
    await user.type(input, 'needle');
    expect(onInput).toHaveBeenLastCalledWith('needle');
  });

  it('auto-focuses the input on mount', () => {
    const { getByRole } = render(SearchBox, {
      props: { value: '', onInput: () => {} },
    });
    expect(document.activeElement).toBe(getByRole('combobox'));
  });

  it.each([
    ['en', undefined, 'Search history…'],
    ['ja', undefined, '履歴を検索…'],
    ['ja', 'Filter…', 'Filter…'],
  ] as const)(
    'with the %s locale and placeholder prop %s shows %s',
    (locale, placeholder, expected) => {
      setLocale(locale);
      const { getByRole } = render(SearchBox, {
        props: { value: '', onInput: () => {}, ...(placeholder ? { placeholder } : {}) },
      });
      expect((getByRole('combobox') as HTMLInputElement).placeholder).toBe(expected);
    },
  );

  it('starts a drag from the frame and the glyph only, keeping the field focused', async () => {
    const onDragStart = vi.fn();
    const { getByTestId, getByRole, container } = render(SearchBox, {
      props: { value: '', onInput: vi.fn(), onDragStart },
    });
    const input = getByRole('combobox');
    input.focus();
    const frame = getByTestId('palette-drag-area');
    const notPrevented = await fireEvent.mouseDown(frame, { button: 0 });
    expect(onDragStart).toHaveBeenCalledTimes(1);
    // Default prevented, so the press does not take the focus from the field.
    expect(notPrevented).toBe(false);
    await fireEvent.mouseDown(container.querySelector('.glyph') as Element, { button: 0 });
    await fireEvent.mouseDown(container.querySelector('.field') as Element, { button: 0 });
    expect(onDragStart).toHaveBeenCalledTimes(3);
    // The text field keeps its own presses (selecting text), and a secondary
    // button never drags.
    await fireEvent.mouseDown(input, { button: 0 });
    await fireEvent.mouseDown(frame, { button: 2 });
    expect(onDragStart).toHaveBeenCalledTimes(3);
    expect(document.activeElement).toBe(input);
    expect(frame.classList.contains('draggable')).toBe(true);
  });

  it('shows no drag affordance without a drag handler', () => {
    const { getByTestId } = render(SearchBox, { props: { value: '', onInput: vi.fn() } });
    expect(getByTestId('palette-drag-area').classList.contains('draggable')).toBe(false);
  });
});
