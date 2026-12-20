import { cleanup, render } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { tick } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

// Spy on the action handlers so the test asserts the picker's wiring, not the
// downstream paste IPC.
vi.mock('../stores/searchActions', () => ({
  confirmPasteFormat: vi.fn(),
  cancelPasteFormat: vi.fn(),
}));

import { closePasteFormatPicker, openPasteFormatPicker } from '../stores/pasteFormatPicker.svelte';
import { cancelPasteFormat, confirmPasteFormat } from '../stores/searchActions';
import { searchState } from '../stores/searchQuery.svelte';
import { settingsState } from '../stores/settings.svelte';
import { sampleSearchResult } from '../test-helpers/fixtures';
import PasteFormatPicker from './PasteFormatPicker.svelte';

afterEach(() => {
  cleanup();
  closePasteFormatPicker();
  vi.clearAllMocks();
});

beforeEach(() => {
  settingsState.settings = undefined;
  openPasteFormatPicker('e1', [
    { mime: 'text/uri-list', category: 'files' },
    { mime: 'image/png', category: 'image' },
  ]);
});

describe('PasteFormatPicker', () => {
  it('updates its title, accessible name and Enter hint for copy-only mode', async () => {
    const user = userEvent.setup();
    const { getByRole, container } = render(PasteFormatPicker);
    const footer = (): string => container.querySelector('.footer')?.textContent ?? '';
    expect(getByRole('dialog', { name: 'Paste as' })).toBeTruthy();
    expect(footer()).toContain('↵Paste');
    settingsState.settings = { autoPasteEnabled: false } as NonNullable<
      typeof settingsState.settings
    >;
    await tick();
    const dialog = getByRole('dialog', { name: 'Copy as' });
    expect(dialog.querySelector('.title')?.textContent).toBe('Copy as');
    // The title and the footer say the choice is copied; no separate note.
    expect(footer()).toContain('↵Copy');
    expect(footer()).not.toContain('Paste');
    expect(footer()).toContain('↑↓Select');
    expect(footer()).toContain('EscCancel');
    await user.click(getByRole('menuitem', { name: 'Image (PNG)' }));
    expect(confirmPasteFormat).toHaveBeenCalledWith({ mime: 'image/png', category: 'image' });
  });

  it('renders a keep-original row plus a row per option, with image subtype disambiguated', () => {
    const { getByRole } = render(PasteFormatPicker);
    expect(getByRole('menuitem', { name: 'Keep original format' })).toBeTruthy();
    expect(getByRole('menuitem', { name: 'Files' })).toBeTruthy();
    // Image rows append the concrete subtype so two image formats stay distinct.
    expect(getByRole('menuitem', { name: 'Image (PNG)' })).toBeTruthy();
  });

  it('focuses the first row on open so the keyboard owns the picker', () => {
    const { getByRole } = render(PasteFormatPicker);
    // Synchronous focus on mount — no await — so arrows work without a click.
    expect(document.activeElement).toBe(getByRole('menuitem', { name: 'Keep original format' }));
  });

  it('moves focus between rows with the arrow keys', async () => {
    const user = userEvent.setup();
    const { getByRole } = render(PasteFormatPicker);
    await user.keyboard('{ArrowDown}');
    expect(document.activeElement).toBe(getByRole('menuitem', { name: 'Files' }));
    await user.keyboard('{ArrowDown}');
    expect(document.activeElement).toBe(getByRole('menuitem', { name: 'Image (PNG)' }));
    await user.keyboard('{ArrowUp}');
    expect(document.activeElement).toBe(getByRole('menuitem', { name: 'Files' }));
  });

  it('moves between rows with Ctrl+N / Ctrl+P, without reaching the palette', async () => {
    const user = userEvent.setup();
    const windowKeys: string[] = [];
    const spy = (event: KeyboardEvent): void => {
      windowKeys.push(event.key);
    };
    window.addEventListener('keydown', spy);
    try {
      const { getByRole } = render(PasteFormatPicker);
      await user.keyboard('{Control>}n{/Control}');
      expect(document.activeElement).toBe(getByRole('menuitem', { name: 'Files' }));
      await user.keyboard('{Control>}n{/Control}');
      expect(document.activeElement).toBe(getByRole('menuitem', { name: 'Image (PNG)' }));
      await user.keyboard('{Control>}p{/Control}');
      expect(document.activeElement).toBe(getByRole('menuitem', { name: 'Files' }));
      expect(windowKeys).toEqual([]);
    } finally {
      window.removeEventListener('keydown', spy);
    }
  });

  it('moves with the cursor keys set in Settings, without reaching the palette', async () => {
    settingsState.settings = {
      paletteHotkeys: { 'select-next': 'Alt+J', 'select-previous': '' },
    } as unknown as NonNullable<typeof settingsState.settings>;
    const user = userEvent.setup();
    const windowKeys: string[] = [];
    const spy = (event: KeyboardEvent): void => {
      windowKeys.push(event.key);
    };
    window.addEventListener('keydown', spy);
    try {
      const { getByRole } = render(PasteFormatPicker);
      await user.keyboard('{Alt>}j{/Alt}');
      expect(document.activeElement).toBe(getByRole('menuitem', { name: 'Files' }));
      // Switched off: Ctrl+P no longer steps back.
      await user.keyboard('{Control>}p{/Control}');
      expect(document.activeElement).toBe(getByRole('menuitem', { name: 'Files' }));
      expect(windowKeys).toEqual([]);
    } finally {
      window.removeEventListener('keydown', spy);
    }
  });

  it('keep-original applies the default paste (undefined option)', async () => {
    const user = userEvent.setup();
    const { getByRole } = render(PasteFormatPicker);
    await user.click(getByRole('menuitem', { name: 'Keep original format' }));
    expect(confirmPasteFormat).toHaveBeenCalledWith(undefined);
  });

  it('an option row applies exactly that representation', async () => {
    const user = userEvent.setup();
    const { getByRole } = render(PasteFormatPicker);
    await user.click(getByRole('menuitem', { name: 'Image (PNG)' }));
    expect(confirmPasteFormat).toHaveBeenCalledWith({ mime: 'image/png', category: 'image' });
  });

  it('Escape cancels the picker', async () => {
    const user = userEvent.setup();
    render(PasteFormatPicker);
    await user.keyboard('{Escape}');
    expect(cancelPasteFormat).toHaveBeenCalledTimes(1);
  });

  it('describes what each format pastes and names the target entry', () => {
    searchState.results = [sampleSearchResult({ id: 'e1', preview: 'quarterly   report.pdf' })];
    const { getByRole } = render(PasteFormatPicker);
    const files = getByRole('menuitem', { name: 'Files' });
    expect(files.getAttribute('aria-describedby')).toBe('paste-format-desc-text/uri-list');
    expect(document.getElementById('paste-format-desc-text/uri-list')?.textContent).toBe(
      'The files themselves, as from a file manager',
    );
    const dialog = getByRole('dialog', { name: 'Paste as' });
    expect(dialog.getAttribute('aria-describedby')).toBe('paste-picker-target');
    expect(document.getElementById('paste-picker-target')?.textContent).toBe(
      'quarterly report.pdf',
    );
    searchState.results = [];
  });

  // An image row has no preview text; the target names its dimensions, as the
  // result row does, instead of showing an empty box.
  it('names an image target by its dimensions', () => {
    searchState.results = [
      sampleSearchResult({
        id: 'e1',
        kind: 'image',
        preview: '',
        imageWidth: 800,
        imageHeight: 600,
      }),
    ];
    render(PasteFormatPicker);
    expect(document.getElementById('paste-picker-target')?.textContent).toBe('800×600');
    searchState.results = [];
  });

  // Every category the backend can offer gets a row, in the order given,
  // with a badge where the label alone does not name the format.
  it('labels every format, badging HTML / RTF and image subtypes', async () => {
    closePasteFormatPicker();
    openPasteFormatPicker('e1', [
      { mime: 'text/uri-list', category: 'files' },
      { mime: 'image/png', category: 'image' },
      { mime: 'image/jpeg', category: 'image' },
      { mime: 'text/html', category: 'html' },
      { mime: 'application/rtf', category: 'richText' },
      { mime: 'text/plain', category: 'plainText' },
    ]);
    const user = userEvent.setup();
    const { getAllByRole, getByRole } = render(PasteFormatPicker);
    expect(getAllByRole('menuitem').map((row) => row.getAttribute('aria-label'))).toEqual([
      'Keep original format',
      'Files',
      'Image (PNG)',
      'Image (JPEG)',
      'Formatted text (HTML)',
      'Formatted text (RTF)',
      'Plain text',
    ]);
    const html = getByRole('menuitem', { name: 'Formatted text (HTML)' });
    expect(html.querySelector('.badge')?.textContent).toBe('HTML');
    expect(getByRole('menuitem', { name: 'Plain text' }).querySelector('.badge')).toBeNull();
    // Each row pastes exactly its own representation.
    await user.click(getByRole('menuitem', { name: 'Image (JPEG)' }));
    expect(confirmPasteFormat).toHaveBeenLastCalledWith({ mime: 'image/jpeg', category: 'image' });
    await user.click(getByRole('menuitem', { name: 'Formatted text (RTF)' }));
    expect(confirmPasteFormat).toHaveBeenLastCalledWith({
      mime: 'application/rtf',
      category: 'richText',
    });
    await user.click(getByRole('menuitem', { name: 'Plain text' }));
    expect(confirmPasteFormat).toHaveBeenLastCalledWith({
      mime: 'text/plain',
      category: 'plainText',
    });
  });

  it('runs the focused row on Enter and on Space, without reaching the palette', async () => {
    const user = userEvent.setup();
    const windowKeys: string[] = [];
    const spy = (event: KeyboardEvent): void => {
      windowKeys.push(event.key);
    };
    window.addEventListener('keydown', spy);
    try {
      render(PasteFormatPicker);
      await user.keyboard('{Enter}');
      expect(confirmPasteFormat).toHaveBeenLastCalledWith(undefined);
      await user.keyboard('{End} ');
      expect(confirmPasteFormat).toHaveBeenLastCalledWith({ mime: 'image/png', category: 'image' });
      await user.keyboard('{Home}');
      expect(document.activeElement?.getAttribute('aria-label')).toBe('Keep original format');
      expect(windowKeys).toEqual([]);
    } finally {
      window.removeEventListener('keydown', spy);
    }
  });

  it('cancels on a click outside the panel', async () => {
    const user = userEvent.setup();
    const { container } = render(PasteFormatPicker);
    await user.pointer({ keys: '[MouseLeft]', target: container.querySelector('.backdrop')! });
    expect(cancelPasteFormat).toHaveBeenCalledTimes(1);
  });

  it('keeps Tab inside the picker and returns focus when it closes', async () => {
    const user = userEvent.setup();
    const outside = document.createElement('input');
    document.body.append(outside);
    outside.focus();
    const { getByRole, unmount } = render(PasteFormatPicker);
    await user.keyboard('{Shift>}{Tab}{/Shift}');
    expect(document.activeElement).toBe(getByRole('menuitem', { name: 'Image (PNG)' }));
    await user.keyboard('{Tab}');
    expect(document.activeElement).toBe(getByRole('menuitem', { name: 'Keep original format' }));
    unmount();
    expect(document.activeElement).toBe(outside);
    outside.remove();
  });
});
