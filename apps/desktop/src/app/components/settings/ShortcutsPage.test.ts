import { cleanup, fireEvent, render, within } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { en } from '../../lib/i18n/locales/en';
import type {
  AppSettings,
  PaletteHotkeyAction,
  Platform,
  PlatformCapabilities,
} from '../../lib/types';
import ShortcutsPage from './ShortcutsPage.svelte';

afterEach(cleanup);

const ACTIONS: readonly PaletteHotkeyAction[] = [
  'select-next',
  'select-previous',
  'paste-as-plain',
  'copy-without-paste',
  'pin',
  'multi-select',
  'delete',
  'open-actions',
  'open-preview',
  'clear',
  'keep-open',
];

const renderPage = (platform: Platform, paletteHotkeys: AppSettings['paletteHotkeys'] = {}) => {
  const onPaletteHotkeyChange = vi.fn();
  const view = render(ShortcutsPage, {
    props: {
      settings: {
        globalHotkey: 'CmdOrCtrl+Shift+V',
        autoPasteEnabled: true,
        paletteHotkeys,
        secondaryHotkeys: {},
      } as AppSettings,
      capabilities: { platform } as PlatformCapabilities,
      hotkeyError: undefined,
      t: en,
      paletteHotkeyActions: ACTIONS,
      secondaryHotkeyActions: [],
      onGlobalHotkeyChange: vi.fn(),
      onPaletteHotkeyChange,
      onSecondaryHotkeyChange: vi.fn(),
    },
  });
  const row = (action: PaletteHotkeyAction) => view.getByTestId(`palette-hotkey-${action}`);
  const display = (action: PaletteHotkeyAction) =>
    row(action).querySelector('.display') as HTMLButtonElement;
  const record = async (action: PaletteHotkeyAction, init: KeyboardEventInit) => {
    await fireEvent.click(display(action));
    await fireEvent.keyDown(display(action), init);
  };
  return { ...view, onPaletteHotkeyChange, row, display, record };
};

const labels = en.settings.hotkeys.paletteActions;

describe('ShortcutsPage — palette shortcuts', () => {
  it('lists the cursor keys first and keeps the palette toggle apart from pinning', () => {
    const { container } = renderPage('macos');
    const rows = Array.from(container.querySelectorAll('[data-testid^="palette-hotkey-"]'));
    expect(rows.map((r) => r.getAttribute('data-testid'))).toEqual(
      ACTIONS.map((a) => `palette-hotkey-${a}`),
    );
    expect(labels.pin).not.toBe(labels['keep-open']);
  });

  it.each([
    ['macos', '⌃N', '⌃P', '⇧⌘P', '⌘K', '⌘J'],
    ['windows', null, null, 'Ctrl+Shift+P', 'Ctrl+K', 'Ctrl+J'],
    ['linuxWayland', null, null, 'Ctrl+Shift+P', 'Ctrl+K', 'Ctrl+J'],
  ] as const)('shows the %s defaults', (platform, next, prev, keepOpen, actions, multi) => {
    const { display } = renderPage(platform);
    const shown = (action: PaletteHotkeyAction) =>
      display(action).querySelector('.combo')?.textContent ?? null;
    expect(shown('select-next')).toBe(next);
    expect(shown('select-previous')).toBe(prev);
    expect(shown('keep-open')).toBe(keepOpen);
    expect(shown('open-actions')).toBe(actions);
    expect(shown('multi-select')).toBe(multi);
    if (next === null) {
      expect(display('select-next').textContent).toContain(en.settings.hotkeys.notSet);
    }
  });

  it.each(['windows', 'linuxWayland'] as const)(
    'refuses Ctrl+P for the previous item on %s while pinning uses it',
    async (platform) => {
      const { record, row, onPaletteHotkeyChange } = renderPage(platform);
      await record('select-previous', { key: 'p', code: 'KeyP', ctrlKey: true });
      expect(onPaletteHotkeyChange).not.toHaveBeenCalled();
      const alert = within(row('select-previous')).getByRole('alert');
      expect(alert.textContent?.trim()).toBe(`Ctrl+P is already used by “${labels.pin}”.`);
      // Pinning keeps its key.
      expect(row('pin').querySelector('.combo')?.textContent).toBe('Ctrl+P');
    },
  );

  it.each(['windows', 'linuxWayland'] as const)(
    'accepts Ctrl+P for the previous item on %s once pinning moved',
    async (platform) => {
      const { record, row, onPaletteHotkeyChange } = renderPage(platform, {
        pin: 'CmdOrCtrl+Alt+P',
      });
      await record('select-previous', { key: 'p', code: 'KeyP', ctrlKey: true });
      expect(onPaletteHotkeyChange).toHaveBeenCalledWith('select-previous', 'CmdOrCtrl+p');
      expect(within(row('select-previous')).queryByRole('alert')).toBeNull();
    },
  );

  it('accepts ⌃P on macOS, where ⌘P pins', async () => {
    const { record, onPaletteHotkeyChange } = renderPage('macos', { 'select-previous': '' });
    await record('select-previous', { key: 'p', code: 'KeyP', ctrlKey: true });
    expect(onPaletteHotkeyChange).toHaveBeenCalledWith('select-previous', 'Ctrl+p');
  });

  it('names a fixed key a new value would take', async () => {
    const { record, row, onPaletteHotkeyChange } = renderPage('macos');
    await record('delete', { key: 'Enter', code: 'Enter' });
    expect(onPaletteHotkeyChange).not.toHaveBeenCalled();
    expect(within(row('delete')).getByRole('alert').textContent?.trim()).toBe(
      `↩ is already used by “${en.keybindings.confirm}”.`,
    );
  });

  it('refuses a key that types into the search field', async () => {
    const { record, row, onPaletteHotkeyChange } = renderPage('windows');
    await record('pin', { key: 'q', code: 'KeyQ' });
    expect(onPaletteHotkeyChange).not.toHaveBeenCalled();
    expect(within(row('pin')).getByRole('alert').textContent).toContain('Q on its own');
  });

  it('switches a default off and restores it', async () => {
    const off = renderPage('macos');
    await fireEvent.click(off.getByRole('button', { name: `Disable ${labels['select-next']}` }));
    expect(off.onPaletteHotkeyChange).toHaveBeenCalledWith('select-next', '');
    cleanup();

    const restored = renderPage('macos', { 'select-next': '' });
    expect(restored.display('select-next').textContent).toContain(en.settings.hotkeys.off);
    await fireEvent.click(
      restored.getByRole('button', { name: `Restore default for ${labels['select-next']}` }),
    );
    expect(restored.onPaletteHotkeyChange).toHaveBeenCalledWith('select-next', undefined);
  });

  it('refuses a reset whose default another key now uses', async () => {
    const { getByRole, row, onPaletteHotkeyChange } = renderPage('macos', {
      pin: 'Alt+P',
      'keep-open': 'CmdOrCtrl+P',
    });
    await fireEvent.click(getByRole('button', { name: `Restore default for ${labels.pin}` }));
    expect(onPaletteHotkeyChange).not.toHaveBeenCalled();
    expect(within(row('pin')).getByRole('alert').textContent?.trim()).toBe(
      `⌘P is already used by “${labels['keep-open']}”.`,
    );
  });

  it('flags a stored value that a newer default collides with', () => {
    // Saved before ⌘⇧P kept the palette open: both rows say so, and nothing
    // is changed on the user's behalf.
    const { row, onPaletteHotkeyChange } = renderPage('macos', { pin: 'CmdOrCtrl+Shift+P' });
    expect(row('pin').querySelector('.error')?.textContent?.trim()).toBe(
      `⇧⌘P is already used by “${labels['keep-open']}”.`,
    );
    expect(row('keep-open').querySelector('.error')?.textContent?.trim()).toBe(
      `⇧⌘P is already used by “${labels.pin}”.`,
    );
    // A standing collision is a note, not a fresh alert.
    expect(within(row('pin')).queryByRole('alert')).toBeNull();
    expect(onPaletteHotkeyChange).not.toHaveBeenCalled();
  });

  it('refuses a palette key the global hotkey already takes', async () => {
    const { record, row, onPaletteHotkeyChange } = renderPage('macos');
    await record('pin', { key: 'v', code: 'KeyV', metaKey: true, shiftKey: true });
    expect(onPaletteHotkeyChange).not.toHaveBeenCalled();
    expect(within(row('pin')).getByRole('alert').textContent?.trim()).toBe(
      `⇧⌘V is already used by “${en.settings.capture.hotkey}”.`,
    );
  });

  it('adds no message under rows without a problem', () => {
    const { container } = renderPage('macos');
    expect(container.querySelector('.error')).toBeNull();
  });
});
