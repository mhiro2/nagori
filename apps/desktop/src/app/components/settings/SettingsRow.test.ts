import { cleanup, fireEvent, render } from '@testing-library/svelte';
import { createRawSnippet } from 'svelte';
import { afterEach, describe, expect, it } from 'vitest';

import type { SettingsRowIds } from './rowIds';
import SettingsRow from './SettingsRow.svelte';

const checkbox = createRawSnippet<[SettingsRowIds]>((ids) => ({
  render: () =>
    `<input id="row-control" type="checkbox" aria-describedby="${ids().descriptionId ?? ''}" />`,
}));
const below = createRawSnippet(() => ({ render: () => '<p class="row-error">Needs fixing</p>' }));

describe('SettingsRow', () => {
  afterEach(() => {
    cleanup();
  });

  it('names its control with a real label, so clicking the label toggles it once', async () => {
    const { getByLabelText, getByText } = render(SettingsRow, {
      props: { label: 'Auto-paste', controlId: 'row-control', children: checkbox },
    });
    const box = getByLabelText('Auto-paste') as HTMLInputElement;
    expect(box.checked).toBe(false);
    await fireEvent.click(getByText('Auto-paste'));
    expect(box.checked).toBe(true);
  });

  it('hands the description id to the control', () => {
    const { getByLabelText, getByText } = render(SettingsRow, {
      props: {
        label: 'Auto-paste',
        description: 'Pastes the chosen item.',
        controlId: 'row-control',
        children: checkbox,
      },
    });
    const description = getByText('Pastes the chosen item.');
    expect(getByLabelText('Auto-paste').getAttribute('aria-describedby')).toBe(description.id);
  });

  it('renders content under the row when given', () => {
    const { container } = render(SettingsRow, {
      props: { label: 'Regex', below },
    });
    expect(container.querySelector('.below .row-error')?.textContent).toBe('Needs fixing');
  });
});
