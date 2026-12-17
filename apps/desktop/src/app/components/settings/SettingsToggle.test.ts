import { cleanup, fireEvent, render } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';

import SettingsToggle from './SettingsToggle.svelte';

describe('SettingsToggle', () => {
  afterEach(() => {
    cleanup();
  });

  it('is a native checkbox that reports the new value once per click', async () => {
    const onchange = vi.fn();
    const { getByRole } = render(SettingsToggle, { props: { checked: false, onchange } });
    const box = getByRole('checkbox') as HTMLInputElement;
    await fireEvent.click(box);
    expect(box.checked).toBe(true);
    expect(onchange).toHaveBeenCalledTimes(1);
    expect(onchange).toHaveBeenCalledWith(true);
  });

  it('does not change while disabled', async () => {
    const onchange = vi.fn();
    const { getByRole } = render(SettingsToggle, {
      props: { checked: true, disabled: true, onchange },
    });
    const box = getByRole('checkbox') as HTMLInputElement;
    expect(box.disabled).toBe(true);
    await userEvent.click(box);
    expect(box.checked).toBe(true);
    expect(onchange).not.toHaveBeenCalled();
  });

  it('carries the label and description references it is given', () => {
    const { getByRole } = render(SettingsToggle, {
      props: { checked: false, labelledby: 'l', describedby: 'd' },
    });
    const box = getByRole('checkbox');
    expect(box.getAttribute('aria-labelledby')).toBe('l');
    expect(box.getAttribute('aria-describedby')).toBe('d');
  });
});
