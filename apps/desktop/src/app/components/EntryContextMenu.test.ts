import { cleanup, fireEvent, render } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { tick } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

// Spy on the action wrappers so the tests assert the menu's wiring, not the
// downstream copy/paste/delete IPC.
vi.mock('../stores/searchActions', () => ({
  copyEntryById: vi.fn(),
  pasteEntryById: vi.fn(),
  openPasteFormatPickerFor: vi.fn(),
  deleteEntryById: vi.fn(),
  togglePinEntry: vi.fn(),
  copyEntriesByIds: vi.fn(),
  pasteEntriesByIds: vi.fn(),
  combineBlockedMessage: vi.fn(() => undefined),
  deleteEntriesByIds: vi.fn(),
}));

import {
  closeEntryContextMenu,
  entryContextMenuState,
  openEntryContextMenu,
} from '../stores/entryContextMenu.svelte';
import {
  combineBlockedMessage,
  copyEntriesByIds,
  copyEntryById,
  pasteEntriesByIds,
  deleteEntriesByIds,
  deleteEntryById,
  openPasteFormatPickerFor,
  pasteEntryById,
  togglePinEntry,
} from '../stores/searchActions';
import {
  clearMultiSelect,
  multiSelectState,
  toggleMultiSelect,
} from '../stores/searchMultiSelect.svelte';
import { searchState } from '../stores/searchQuery.svelte';
import { settingsState } from '../stores/settings.svelte';
import { sampleSearchResult } from '../test-helpers/fixtures';
import EntryContextMenu from './EntryContextMenu.svelte';

afterEach(() => {
  cleanup();
  closeEntryContextMenu();
  clearMultiSelect();
});

beforeEach(() => {
  settingsState.settings = undefined;
});

describe('EntryContextMenu (single target)', () => {
  beforeEach(() => {
    openEntryContextMenu({
      x: 20,
      y: 30,
      targetIds: ['r1'],
      primaryPinned: false,
      offersFormatChoice: true,
    });
  });

  it('renders the full per-entry surface, each row with its glyph', () => {
    const { getByTestId } = render(EntryContextMenu, { props: { onOpenActions: vi.fn() } });
    for (const key of ['paste', 'copy', 'pasteAs', 'pin', 'addToSelection', 'actions', 'delete']) {
      const row = getByTestId(`context-menu-${key}`);
      expect(row.querySelector('svg')).not.toBeNull();
      expect(row.getAttribute('aria-describedby')).toBeNull();
    }
    // Only the destructive row is set apart as dangerous.
    expect(getByTestId('context-menu-delete').classList.contains('danger')).toBe(true);
    expect(getByTestId('context-menu-copy').classList.contains('danger')).toBe(false);
  });

  it('updates copy labels when auto-paste is turned off while the menu is open', async () => {
    const user = userEvent.setup();
    const { getByRole, queryByRole } = render(EntryContextMenu, {
      props: { onOpenActions: vi.fn() },
    });
    expect(getByRole('menuitem', { name: 'Paste' })).toBeTruthy();
    expect(getByRole('menuitem', { name: 'Paste as…' })).toBeTruthy();
    settingsState.settings = { autoPasteEnabled: false } as NonNullable<
      typeof settingsState.settings
    >;
    await tick();
    expect(queryByRole('menuitem', { name: 'Paste' })).toBeNull();
    expect(queryByRole('menuitem', { name: 'Paste as…' })).toBeNull();
    expect(getByRole('menuitem', { name: 'Copy as…' })).toBeTruthy();
    expect(getByRole('menuitem', { name: 'Copy' })).toBeTruthy();
    await user.click(getByRole('menuitem', { name: 'Copy and return' }));
    expect(pasteEntryById).toHaveBeenCalledWith('r1');
    expect(copyEntryById).not.toHaveBeenCalled();
  });

  it('opens the same format picker from Copy as when auto-paste is off', async () => {
    const user = userEvent.setup();
    settingsState.settings = { autoPasteEnabled: false } as NonNullable<
      typeof settingsState.settings
    >;
    const { getByRole } = render(EntryContextMenu, { props: { onOpenActions: vi.fn() } });
    await user.click(getByRole('menuitem', { name: 'Copy as…' }));
    expect(openPasteFormatPickerFor).toHaveBeenCalledWith('r1');
    expect(pasteEntryById).not.toHaveBeenCalled();
  });

  it('focuses the first item on open so the keyboard owns the menu', () => {
    const { getByTestId } = render(EntryContextMenu, { props: { onOpenActions: vi.fn() } });
    expect(document.activeElement).toBe(getByTestId('context-menu-paste'));
  });

  it('steps through the items with Ctrl+N / Ctrl+P', async () => {
    const user = userEvent.setup();
    const windowKeys: string[] = [];
    const spy = (event: KeyboardEvent): void => {
      windowKeys.push(event.key);
    };
    window.addEventListener('keydown', spy);
    try {
      const { getByTestId } = render(EntryContextMenu, { props: { onOpenActions: vi.fn() } });
      await user.keyboard('{Control>}n{/Control}');
      const second = document.activeElement;
      expect(second).not.toBe(getByTestId('context-menu-paste'));
      await user.keyboard('{ArrowUp}{ArrowDown}');
      expect(document.activeElement).toBe(second);
      await user.keyboard('{Control>}p{/Control}');
      expect(document.activeElement).toBe(getByTestId('context-menu-paste'));
      expect(windowKeys).toEqual([]);
    } finally {
      window.removeEventListener('keydown', spy);
    }
  });

  it('steps with the cursor keys set in Settings', async () => {
    settingsState.settings = {
      paletteHotkeys: { 'select-next': 'Alt+J', 'select-previous': 'Alt+K' },
    } as unknown as NonNullable<typeof settingsState.settings>;
    const user = userEvent.setup();
    const { getByTestId } = render(EntryContextMenu, { props: { onOpenActions: vi.fn() } });
    await user.keyboard('{Control>}n{/Control}');
    expect(document.activeElement).toBe(getByTestId('context-menu-paste'));
    await user.keyboard('{Alt>}j{/Alt}');
    expect(document.activeElement).not.toBe(getByTestId('context-menu-paste'));
    await user.keyboard('{Alt>}k{/Alt}');
    expect(document.activeElement).toBe(getByTestId('context-menu-paste'));
  });

  it.each([true, false])('copy retains its action with auto-paste=%s', async (autoPasteEnabled) => {
    const user = userEvent.setup();
    settingsState.settings = { autoPasteEnabled } as NonNullable<typeof settingsState.settings>;
    const { getByTestId } = render(EntryContextMenu, { props: { onOpenActions: vi.fn() } });
    await user.click(getByTestId('context-menu-copy'));
    expect(copyEntryById).toHaveBeenCalledWith('r1');
    expect(pasteEntryById).not.toHaveBeenCalled();
    expect(entryContextMenuState.open).toBe(false);
  });

  it('paste dispatches pasteEntryById with the captured id', async () => {
    const user = userEvent.setup();
    const { getByTestId } = render(EntryContextMenu, { props: { onOpenActions: vi.fn() } });
    await user.click(getByTestId('context-menu-paste'));
    expect(pasteEntryById).toHaveBeenCalledWith('r1');
  });

  it('paste-as opens the format picker for the captured id', async () => {
    const user = userEvent.setup();
    const { getByTestId } = render(EntryContextMenu, { props: { onOpenActions: vi.fn() } });
    await user.click(getByTestId('context-menu-pasteAs'));
    expect(openPasteFormatPickerFor).toHaveBeenCalledWith('r1');
  });

  it('delete dispatches deleteEntryById with the captured id', async () => {
    const user = userEvent.setup();
    const { getByTestId } = render(EntryContextMenu, { props: { onOpenActions: vi.fn() } });
    await user.click(getByTestId('context-menu-delete'));
    expect(deleteEntryById).toHaveBeenCalledWith('r1');
  });

  it('the actions row hands the captured id back to the parent', async () => {
    const user = userEvent.setup();
    const onOpenActions = vi.fn();
    const { getByTestId } = render(EntryContextMenu, { props: { onOpenActions } });
    await user.click(getByTestId('context-menu-actions'));
    expect(onOpenActions).toHaveBeenCalledWith('r1');
    expect(entryContextMenuState.open).toBe(false);
  });

  it('adds the captured row to the multi-selection', async () => {
    searchState.results = [sampleSearchResult({ id: 'r1' })];
    const user = userEvent.setup();
    const { getByTestId } = render(EntryContextMenu, { props: { onOpenActions: vi.fn() } });
    await user.click(getByTestId('context-menu-addToSelection'));
    expect([...multiSelectState.selected]).toEqual(['r1']);
  });

  it('offers to leave the selection when the row is the whole selection', async () => {
    searchState.results = [sampleSearchResult({ id: 'r1' })];
    toggleMultiSelect('r1');
    const user = userEvent.setup();
    const { getByTestId, queryByTestId } = render(EntryContextMenu, {
      props: { onOpenActions: vi.fn() },
    });
    expect(queryByTestId('context-menu-addToSelection')).toBeNull();
    await user.click(getByTestId('context-menu-removeFromSelection'));
    expect(multiSelectState.selected.size).toBe(0);
  });

  it('does not select a row that left the list while the menu was open', async () => {
    searchState.results = [];
    const user = userEvent.setup();
    const { getByTestId } = render(EntryContextMenu, { props: { onOpenActions: vi.fn() } });
    await user.click(getByTestId('context-menu-addToSelection'));
    expect(multiSelectState.selected.size).toBe(0);
  });

  it('pin toggles from the captured pinned state', async () => {
    const user = userEvent.setup();
    const { getByTestId } = render(EntryContextMenu, { props: { onOpenActions: vi.fn() } });
    await user.click(getByTestId('context-menu-pin'));
    expect(togglePinEntry).toHaveBeenCalledWith({ id: 'r1', pinned: false });
  });

  // Enter runs a row and closes the menu on its first keydown; while the key
  // is still held its auto-repeat must not reach the palette and paste.
  it('swallows a held Enter after a row closes the menu', async () => {
    const windowKeys: string[] = [];
    const spy = (event: KeyboardEvent): void => {
      windowKeys.push(event.key);
    };
    window.addEventListener('keydown', spy);
    try {
      const { getByTestId, unmount } = render(EntryContextMenu, {
        props: { onOpenActions: vi.fn() },
      });
      await fireEvent.keyDown(getByTestId('context-menu-pin'), { key: 'Enter' });
      unmount();
      const repeat = new KeyboardEvent('keydown', {
        key: 'Enter',
        repeat: true,
        bubbles: true,
        cancelable: true,
      });
      document.body.dispatchEvent(repeat);
      expect(repeat.defaultPrevented).toBe(true);
      expect(windowKeys).toEqual([]);
      document.body.dispatchEvent(new KeyboardEvent('keyup', { key: 'Enter', bubbles: true }));
      document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
      expect(windowKeys).toEqual(['Enter']);
      // A held Escape that closed the menu does not go on to hide the palette.
      document.body.dispatchEvent(
        new KeyboardEvent('keydown', { key: 'Escape', repeat: true, bubbles: true }),
      );
      expect(windowKeys).toEqual(['Enter']);
    } finally {
      window.removeEventListener('keydown', spy);
    }
  });

  it('Escape closes the menu without hiding the palette', async () => {
    const user = userEvent.setup();
    render(EntryContextMenu, { props: { onOpenActions: vi.fn() } });
    await user.keyboard('{Escape}');
    expect(entryContextMenuState.open).toBe(false);
  });
});

describe('EntryContextMenu (already-pinned single target)', () => {
  it('labels the pin row Unpin', () => {
    openEntryContextMenu({
      x: 0,
      y: 0,
      targetIds: ['r1'],
      primaryPinned: true,
      offersFormatChoice: false,
    });
    const { getByTestId } = render(EntryContextMenu, { props: { onOpenActions: vi.fn() } });
    expect(getByTestId('context-menu-pin').textContent?.trim()).toBe('Unpin');
  });
});

describe('EntryContextMenu (single target without a format choice)', () => {
  beforeEach(() => {
    openEntryContextMenu({
      x: 0,
      y: 0,
      targetIds: ['r1'],
      primaryPinned: false,
      offersFormatChoice: false,
    });
  });

  it('omits the paste-as row when the entry has only one pasteable format', () => {
    const { getByTestId, queryByTestId } = render(EntryContextMenu, {
      props: { onOpenActions: vi.fn() },
    });
    // The rest of the single-target surface still renders…
    expect(getByTestId('context-menu-paste')).toBeTruthy();
    expect(getByTestId('context-menu-copy')).toBeTruthy();
    expect(getByTestId('context-menu-actions')).toBeTruthy();
    expect(getByTestId('context-menu-delete')).toBeTruthy();
    // …but paste-as is hidden since it would have no real choice to offer.
    expect(queryByTestId('context-menu-pasteAs')).toBeNull();
  });
});

describe('EntryContextMenu (multi target)', () => {
  beforeEach(() => {
    openEntryContextMenu({
      x: 0,
      y: 0,
      targetIds: ['a', 'b', 'c'],
      primaryPinned: false,
      offersFormatChoice: false,
    });
  });

  it('reduces to the combined paste / copy, clearing and bulk delete', () => {
    const { getByTestId, queryByTestId } = render(EntryContextMenu, {
      props: { onOpenActions: vi.fn() },
    });
    expect(getByTestId('context-menu-paste')).toBeTruthy();
    expect(getByTestId('context-menu-copy')).toBeTruthy();
    expect(getByTestId('context-menu-delete')).toBeTruthy();
    // Per-entry rows make no sense for a multi-selection.
    expect(queryByTestId('context-menu-pasteAs')).toBeNull();
    expect(queryByTestId('context-menu-pin')).toBeNull();
    expect(queryByTestId('context-menu-actions')).toBeNull();
  });

  it('offers leaving the multi-selection', async () => {
    toggleMultiSelect('a');
    const user = userEvent.setup();
    const { getByTestId } = render(EntryContextMenu, { props: { onOpenActions: vi.fn() } });
    await user.click(getByTestId('context-menu-clearSelection'));
    expect(multiSelectState.selected.size).toBe(0);
  });

  it('counts the join for paste / copy and the whole selection for delete', () => {
    searchState.results = [
      sampleSearchResult({ id: 'a' }),
      sampleSearchResult({ id: 'b' }),
      sampleSearchResult({ id: 'c', kind: 'image' }),
    ];
    const { getByTestId } = render(EntryContextMenu, { props: { onOpenActions: vi.fn() } });
    expect(getByTestId('context-menu-paste').textContent).toContain('Paste 2 items');
    expect(getByTestId('context-menu-copy').textContent).toContain('Copy 2 items');
    expect(getByTestId('context-menu-delete').textContent).toContain('(3)');
    searchState.results = [];
  });

  it('disables the combined rows with the reason when nothing can be joined', () => {
    vi.mocked(combineBlockedMessage).mockReturnValueOnce('Nothing to join');
    const { getByTestId } = render(EntryContextMenu, { props: { onOpenActions: vi.fn() } });
    const paste = getByTestId('context-menu-paste') as HTMLButtonElement;
    expect(paste.disabled).toBe(true);
    expect(paste.title).toBe('Nothing to join');
    // The reason is on the row itself, not only in the tooltip, and is its
    // description rather than part of its name.
    const reason = document.getElementById(paste.getAttribute('aria-describedby')!);
    expect(reason?.textContent).toBe('Nothing to join');
    expect(paste.contains(reason)).toBe(true);
    const name = document.getElementById(paste.getAttribute('aria-labelledby')!);
    expect(name?.textContent).not.toContain('Nothing to join');
    expect((getByTestId('context-menu-copy') as HTMLButtonElement).disabled).toBe(true);
    expect((getByTestId('context-menu-delete') as HTMLButtonElement).disabled).toBe(false);
    // Focus skips the disabled rows and lands on the first runnable one.
    expect(document.activeElement).toBe(getByTestId('context-menu-clearSelection'));
  });

  it('paste routes to the combined paste with the captured ids', async () => {
    const user = userEvent.setup();
    const { getByTestId } = render(EntryContextMenu, { props: { onOpenActions: vi.fn() } });
    await user.click(getByTestId('context-menu-paste'));
    expect(pasteEntriesByIds).toHaveBeenCalledWith(['a', 'b', 'c']);
  });

  it('copy routes to the combined-copy bulk action with the captured ids', async () => {
    const user = userEvent.setup();
    const { getByTestId } = render(EntryContextMenu, { props: { onOpenActions: vi.fn() } });
    await user.click(getByTestId('context-menu-copy'));
    expect(copyEntriesByIds).toHaveBeenCalledWith(['a', 'b', 'c']);
  });

  it('delete routes to the bulk delete action with the captured ids', async () => {
    const user = userEvent.setup();
    const { getByTestId } = render(EntryContextMenu, { props: { onOpenActions: vi.fn() } });
    await user.click(getByTestId('context-menu-delete'));
    expect(deleteEntriesByIds).toHaveBeenCalledWith(['a', 'b', 'c']);
  });
});
