import { cleanup, fireEvent, render } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../lib/commands', async () => {
  const { commandsMock } = await import('../test-helpers/moduleMocks');
  return commandsMock({
    clearHistory: vi.fn(async () => 3),
  });
});

import { clearHistory } from '../lib/commands';
import { overflowElement } from '../test-helpers/resize';
import ClearHistoryConfirmDialog from './ClearHistoryConfirmDialog.svelte';

const labels = {
  title: 'Clear history?',
  description: 'All unpinned items will be deleted.',
  pinnedKept: 'Pinned items are kept.',
  undoWarning: "You can't undo this.",
  cancel: 'Cancel',
  confirm: 'Clear history',
  failed: 'Could not clear the history.',
};

const setVisibility = (state: DocumentVisibilityState): void => {
  Object.defineProperty(document, 'visibilityState', { configurable: true, value: state });
  document.dispatchEvent(new Event('visibilitychange'));
};

const mount = () => {
  const onCleared = vi.fn();
  const onClose = vi.fn();
  const view = render(ClearHistoryConfirmDialog, { labels, onCleared, onClose });
  return { ...view, onCleared, onClose };
};

describe('ClearHistoryConfirmDialog', () => {
  beforeEach(() => {
    vi.mocked(clearHistory).mockResolvedValue(3);
  });

  afterEach(() => {
    cleanup();
  });

  it('clears and notifies the caller on confirm', async () => {
    const { getByTestId, onCleared, onClose } = mount();
    await userEvent.click(getByTestId('clear-history-confirm-clear'));
    expect(clearHistory).toHaveBeenCalledTimes(1);
    expect(onCleared).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('does not touch the history on cancel', async () => {
    const { getByTestId, onCleared, onClose } = mount();
    await userEvent.click(getByTestId('clear-history-confirm-cancel'));
    expect(clearHistory).not.toHaveBeenCalled();
    expect(onCleared).not.toHaveBeenCalled();
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  // The dialog names its consequences: what goes, what stays, and that it is
  // final. All three are part of the dialog's accessible description.
  it('describes what is deleted, what is kept and that it is final', () => {
    const { getByRole } = mount();
    const dialog = getByRole('dialog');
    const title = document.getElementById(dialog.getAttribute('aria-labelledby')!);
    const desc = document.getElementById(dialog.getAttribute('aria-describedby')!);
    expect(title?.textContent).toBe(labels.title);
    expect(desc?.textContent).toContain(labels.description);
    expect(desc?.textContent).toContain(labels.pinnedKept);
    expect(desc?.textContent).toContain(labels.undoWarning);
    expect(dialog.getAttribute('aria-modal')).toBe('true');
  });

  // Hiding the palette leaves the dialog mounted; it must not wait behind the
  // search box when the palette comes back, so hiding cancels it.
  describe('when the window is hidden', () => {
    afterEach(() => {
      setVisibility('visible');
    });

    it('cancels', () => {
      const { onClose } = mount();
      setVisibility('hidden');
      expect(onClose).toHaveBeenCalledTimes(1);
      expect(clearHistory).not.toHaveBeenCalled();
    });

    it('lets a clear already running finish', async () => {
      const pending = Promise.withResolvers<number>();
      vi.mocked(clearHistory).mockReturnValue(pending.promise);
      const { getByTestId, onCleared, onClose } = mount();
      await userEvent.click(getByTestId('clear-history-confirm-clear'));
      setVisibility('hidden');
      expect(onClose).not.toHaveBeenCalled();
      pending.resolve(3);
      await vi.waitFor(() => expect(onCleared).toHaveBeenCalledTimes(1));
      expect(onClose).toHaveBeenCalledTimes(1);
    });
  });

  it('offers no way to skip the confirmation next time', () => {
    const { queryByRole } = mount();
    expect(queryByRole('checkbox')).toBeNull();
  });

  // A failed clear must keep the dialog open with the reason on screen: closing
  // it would read as "cleared" while the history is still there.
  it('keeps the dialog open and surfaces the error when the clear fails', async () => {
    vi.mocked(clearHistory).mockRejectedValue(new Error('nope'));
    const { getByTestId, getByRole, onCleared, onClose } = mount();
    await userEvent.click(getByTestId('clear-history-confirm-clear'));
    expect(onCleared).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();
    expect(getByRole('alert').textContent).toBe('nope');
  });

  // A second press while the first clear is still running must not start
  // another one.
  it('runs the clear once however often the button is pressed', async () => {
    const pending = Promise.withResolvers<number>();
    vi.mocked(clearHistory).mockReturnValue(pending.promise);
    const { getByTestId, onCleared } = mount();
    const clear = getByTestId('clear-history-confirm-clear');
    await userEvent.click(clear);
    expect((clear as HTMLButtonElement).disabled).toBe(true);
    expect((getByTestId('clear-history-confirm-cancel') as HTMLButtonElement).disabled).toBe(true);
    await userEvent.click(clear);
    clear.click();
    expect(clearHistory).toHaveBeenCalledTimes(1);
    pending.resolve(3);
    await vi.waitFor(() => expect(onCleared).toHaveBeenCalledTimes(1));
  });

  // The palette resolves its shortcuts on a window keydown listener, so any key
  // that bubbles out of the dialog acts on the list behind it. Enter on the
  // focused Cancel button must cancel — not also paste the selected entry — and
  // chords like ⌘⌫ must not delete it.
  describe('keyboard containment', () => {
    const windowKeys: string[] = [];
    const onWindowKeydown = (e: KeyboardEvent): void => {
      windowKeys.push(e.key);
    };

    beforeEach(() => {
      windowKeys.length = 0;
      window.addEventListener('keydown', onWindowKeydown);
    });

    afterEach(() => {
      window.removeEventListener('keydown', onWindowKeydown);
    });

    // Focus starts on Cancel, so the reflexive Enter that opened the dialog
    // (or follows it) backs out instead of wiping the history.
    it('starts on Cancel so an immediate Enter does not clear', async () => {
      const { getByTestId, onClose } = mount();
      expect(document.activeElement).toBe(getByTestId('clear-history-confirm-cancel'));
      await userEvent.keyboard('{Enter}');
      expect(clearHistory).not.toHaveBeenCalled();
      expect(onClose).toHaveBeenCalledTimes(1);
      expect(windowKeys).toEqual([]);
    });

    it('does not clear on Enter while the dialog itself holds focus', async () => {
      const { getByTestId, onClose } = mount();
      getByTestId('clear-history-confirm').focus();
      await userEvent.keyboard('{Enter}');
      expect(clearHistory).not.toHaveBeenCalled();
      expect(onClose).not.toHaveBeenCalled();
      expect(windowKeys).toEqual([]);
    });

    it('clears on Enter once focus has moved to the clear button', async () => {
      const { onCleared } = mount();
      await userEvent.tab();
      await userEvent.keyboard('{Enter}');
      expect(clearHistory).toHaveBeenCalledTimes(1);
      await vi.waitFor(() => expect(onCleared).toHaveBeenCalledTimes(1));
    });

    it('cancels on Escape without the key reaching the window', async () => {
      const { onClose } = mount();
      await userEvent.keyboard('{Escape}');
      expect(onClose).toHaveBeenCalledTimes(1);
      expect(clearHistory).not.toHaveBeenCalled();
      expect(windowKeys).toEqual([]);
    });

    it('cancels on Enter over Cancel without the key reaching the window', async () => {
      const { getByTestId, onClose } = mount();
      getByTestId('clear-history-confirm-cancel').focus();
      await userEvent.keyboard('{Enter}');
      expect(onClose).toHaveBeenCalledTimes(1);
      expect(clearHistory).not.toHaveBeenCalled();
      expect(windowKeys).toEqual([]);
    });

    it('keeps palette chords inside the dialog', async () => {
      mount();
      await userEvent.keyboard('{Meta>}{Backspace}p{/Meta}');
      await userEvent.keyboard('{ArrowDown}');
      expect(windowKeys).toEqual([]);
    });

    it('wraps Tab and Shift+Tab around the dialog controls', async () => {
      const { getByTestId } = mount();
      const cancel = getByTestId('clear-history-confirm-cancel');
      const clear = getByTestId('clear-history-confirm-clear');
      expect(document.activeElement).toBe(cancel);
      await userEvent.tab();
      expect(document.activeElement).toBe(clear);
      await userEvent.tab();
      expect(document.activeElement).toBe(cancel);
      await userEvent.tab({ shift: true });
      expect(document.activeElement).toBe(clear);
    });

    // A focused button that disables itself drops focus to <body>, where keys
    // would slip past the dialog to the palette (and Escape to App.svelte's
    // hide-the-palette handler). Focus must stay on the dialog while the clear
    // runs.
    it('keeps focus and keys inside the dialog while the clear is in flight', async () => {
      vi.mocked(clearHistory).mockReturnValue(new Promise(() => undefined));
      const { getByTestId, onClose } = mount();
      const dialog = getByTestId('clear-history-confirm');
      await userEvent.click(getByTestId('clear-history-confirm-clear'));
      expect(document.activeElement).toBe(dialog);
      await userEvent.tab();
      expect(document.activeElement).toBe(dialog);
      await userEvent.keyboard('{Escape}{Enter}');
      expect(onClose).not.toHaveBeenCalled();
      expect(windowKeys).toEqual([]);
    });

    // After a failed clear the buttons come back; focus returns to Cancel
    // rather than staying parked on the dialog.
    it('puts focus back on Cancel after a failed clear', async () => {
      vi.mocked(clearHistory).mockRejectedValue(new Error('nope'));
      const { getByTestId, findByRole } = mount();
      await userEvent.click(getByTestId('clear-history-confirm-clear'));
      await findByRole('alert');
      expect(document.activeElement).toBe(getByTestId('clear-history-confirm-cancel'));
    });

    // Enter on Cancel closes the dialog on its first keydown; while the key is
    // still held its auto-repeat must not reach the palette and paste.
    it('swallows a held Enter after Cancel closes the dialog', async () => {
      const { getByTestId, onClose, unmount } = mount();
      const cancel = getByTestId('clear-history-confirm-cancel');
      await fireEvent.keyDown(cancel, { key: 'Enter' });
      cancel.click();
      expect(onClose).toHaveBeenCalled();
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
    });

    // The Enter that raised the dialog may still be held even when Cancel was
    // clicked before its first repeat; any repeat is swallowed, while a fresh
    // press goes through as usual.
    it('swallows Enter repeats after a click closes the dialog, but not a fresh press', async () => {
      const { getByTestId, unmount } = mount();
      await userEvent.click(getByTestId('clear-history-confirm-cancel'));
      unmount();
      const repeat = new KeyboardEvent('keydown', {
        key: 'Enter',
        repeat: true,
        bubbles: true,
        cancelable: true,
      });
      document.body.dispatchEvent(repeat);
      expect(windowKeys).toEqual([]);
      document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
      expect(windowKeys).toEqual(['Enter']);
    });

    // A held Escape cancels the dialog on its first keydown; its repeats must
    // not go on to hide the palette.
    it('swallows a held Escape after it cancels the dialog', async () => {
      const { onClose, unmount } = mount();
      await userEvent.keyboard('{Escape}');
      expect(onClose).toHaveBeenCalledTimes(1);
      unmount();
      document.body.dispatchEvent(
        new KeyboardEvent('keydown', { key: 'Escape', repeat: true, bubbles: true }),
      );
      expect(windowKeys).toEqual([]);
      document.body.dispatchEvent(new KeyboardEvent('keyup', { key: 'Escape', bubbles: true }));
      document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
      expect(windowKeys).toEqual(['Escape']);
    });

    // A press on the scrim keeps focus in the dialog, so Tab and Escape stay
    // with it instead of falling through from <body>.
    it('keeps focus in the dialog when the scrim is pressed', () => {
      const { getByTestId } = mount();
      const scrim = getByTestId('clear-history-confirm-overlay');
      const press = new MouseEvent('mousedown', { bubbles: true, cancelable: true });
      scrim.dispatchEvent(press);
      expect(press.defaultPrevented).toBe(true);
      const inside = new MouseEvent('mousedown', { bubbles: true, cancelable: true });
      getByTestId('clear-history-confirm').dispatchEvent(inside);
      expect(inside.defaultPrevented).toBe(false);
    });

    // In a short window the warning can scroll out of view; the keys reach it
    // from the initially focused Cancel without moving focus or cancelling.
    it('scrolls an overflowing body from Cancel without leaving it', async () => {
      const { getByTestId, onClose } = mount();
      const body = getByTestId('clear-history-confirm-body');
      overflowElement(body, 300, 120);
      await userEvent.keyboard('{ArrowDown}{End}');
      expect(body.scrollTop).toBe(180);
      expect(document.activeElement).toBe(getByTestId('clear-history-confirm-cancel'));
      expect(onClose).not.toHaveBeenCalled();
      expect(windowKeys).toEqual([]);
    });

    it('hands focus back to the previously focused element on close', async () => {
      const input = document.createElement('input');
      document.body.appendChild(input);
      input.focus();
      const { getByTestId, unmount } = mount();
      expect(document.activeElement).toBe(getByTestId('clear-history-confirm-cancel'));
      unmount();
      expect(document.activeElement).toBe(input);
      input.remove();
    });
  });
});
