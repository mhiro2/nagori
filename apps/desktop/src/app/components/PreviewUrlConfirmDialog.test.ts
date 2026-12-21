import { cleanup, render } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../lib/commands', async () => {
  const { commandsMock } = await import('../test-helpers/moduleMocks');
  return commandsMock({ openUrlExternal: vi.fn(async () => undefined) });
});

import { openUrlExternal } from '../lib/commands';
import { overflowElement } from '../test-helpers/resize';
import PreviewUrlConfirmDialog from './PreviewUrlConfirmDialog.svelte';

const labels = {
  title: 'Open link?',
  description: 'The link opens in your default browser.',
  hostLabel: 'Site',
  cancel: 'Cancel',
  confirm: 'Open',
  openFailed: 'Could not open the link.',
};

const mount = (
  body: { type: 'url'; url: string; domain?: string | null; hostDisplay?: string | null } = {
    type: 'url',
    url: 'https://example.com/',
    hostDisplay: 'example.com',
  },
) => {
  const onClose = vi.fn();
  const view = render(PreviewUrlConfirmDialog, { entryId: 'entry-1', body, labels, onClose });
  return { ...view, onClose };
};

describe('PreviewUrlConfirmDialog', () => {
  beforeEach(() => {
    vi.mocked(openUrlExternal).mockReset().mockResolvedValue(undefined);
  });

  afterEach(() => {
    cleanup();
  });

  // The host stands on its own line, part of the accessible description, and
  // shows only the safe display form: never the path or query of the URL.
  it('shows the display host on its own, without the rest of the URL', () => {
    const { getByTestId, getByRole } = mount({
      type: 'url',
      url: 'https://xn--r8jz45g.example/path?token=secret',
      domain: 'xn--r8jz45g.example',
      hostDisplay: '例え.example',
    });
    expect(getByTestId('preview-url-confirm-host').textContent).toBe('例え.example');
    const dialog = getByRole('dialog');
    const desc = document.getElementById(dialog.getAttribute('aria-describedby')!);
    expect(desc?.textContent).toContain('例え.example');
    expect(desc?.textContent).toContain(labels.description);
    expect(dialog.textContent).not.toContain('token=secret');
  });

  it('falls back to the domain when there is no display host', () => {
    const { getByTestId } = mount({
      type: 'url',
      url: 'https://example.org/a?b=c',
      domain: 'example.org',
    });
    expect(getByTestId('preview-url-confirm-host').textContent).toBe('example.org');
  });

  // Enter raised the dialog ("Enter to open"), so Enter on it opens the link.
  it('opens the link on Enter from the initial focus', async () => {
    const { getByTestId, onClose } = mount();
    expect(document.activeElement).toBe(getByTestId('preview-url-confirm'));
    await userEvent.keyboard('{Enter}');
    expect(openUrlExternal).toHaveBeenCalledWith('entry-1', 'https://example.com/');
    await vi.waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));
  });

  // The Enter that opened the dialog may still be held as it appears; its
  // auto-repeat must not confirm, while a fresh press after letting go does.
  it('ignores an auto-repeated Enter and opens on a fresh press', async () => {
    const { getByTestId, onClose } = mount();
    const dialog = getByTestId('preview-url-confirm');
    const repeat = new KeyboardEvent('keydown', {
      key: 'Enter',
      repeat: true,
      bubbles: true,
      cancelable: true,
    });
    dialog.dispatchEvent(repeat);
    expect(repeat.defaultPrevented).toBe(true);
    expect(openUrlExternal).not.toHaveBeenCalled();
    dialog.dispatchEvent(new KeyboardEvent('keyup', { key: 'Enter', bubbles: true }));
    await userEvent.keyboard('{Enter}');
    expect(openUrlExternal).toHaveBeenCalledTimes(1);
    await vi.waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));
  });

  // A held Enter must not activate a focused button through the browser's own
  // handling either: the repeat's default action is cancelled.
  it('keeps a repeated Enter from activating a focused button', () => {
    const { getByTestId } = mount();
    const open = getByTestId('preview-url-confirm-open');
    open.focus();
    const repeat = new KeyboardEvent('keydown', {
      key: 'Enter',
      repeat: true,
      bubbles: true,
      cancelable: true,
    });
    open.dispatchEvent(repeat);
    expect(repeat.defaultPrevented).toBe(true);
    expect(openUrlExternal).not.toHaveBeenCalled();
  });

  describe('a body taller than the room it gets', () => {
    it('scrolls with the keyboard from the initial focus, to the end of the host', async () => {
      const { getByTestId, onClose } = mount();
      const body = getByTestId('preview-url-confirm-body');
      overflowElement(body, 400, 150);
      const dialog = getByTestId('preview-url-confirm');
      expect(document.activeElement).toBe(dialog);
      await userEvent.keyboard('{ArrowDown}');
      expect(body.scrollTop).toBe(40);
      await userEvent.keyboard('{PageDown}');
      expect(body.scrollTop).toBe(150);
      await userEvent.keyboard('{End}');
      expect(body.scrollTop).toBe(250);
      await userEvent.keyboard('{Home}');
      expect(body.scrollTop).toBe(0);
      // Focus and Enter-to-open are untouched by the scrolling.
      expect(document.activeElement).toBe(dialog);
      expect(onClose).not.toHaveBeenCalled();
      await userEvent.keyboard('{Enter}');
      expect(openUrlExternal).toHaveBeenCalledTimes(1);
    });

    it('scrolls from a focused button as well', async () => {
      const { getByTestId } = mount();
      const body = getByTestId('preview-url-confirm-body');
      overflowElement(body, 400, 150);
      getByTestId('preview-url-confirm-cancel').focus();
      await userEvent.keyboard('{End}');
      expect(body.scrollTop).toBe(250);
      expect(document.activeElement).toBe(getByTestId('preview-url-confirm-cancel'));
    });

    it('becomes a Tab stop only while it scrolls', async () => {
      const { getByTestId } = mount();
      const body = getByTestId('preview-url-confirm-body');
      const cancel = getByTestId('preview-url-confirm-cancel');
      const open = getByTestId('preview-url-confirm-open');
      expect(body.hasAttribute('tabindex')).toBe(false);
      overflowElement(body, 400, 150);
      await vi.waitFor(() => expect(body.getAttribute('tabindex')).toBe('0'));
      expect(body.getAttribute('role')).toBe('region');
      await userEvent.tab();
      expect(document.activeElement).toBe(body);
      await userEvent.tab();
      expect(document.activeElement).toBe(cancel);
      await userEvent.tab();
      expect(document.activeElement).toBe(open);
      await userEvent.tab();
      expect(document.activeElement).toBe(body);
      // Once it fits again it leaves the Tab order.
      overflowElement(body, 150, 150);
      await vi.waitFor(() => expect(body.hasAttribute('tabindex')).toBe(false));
    });

    it('leaves the arrow keys alone when the body fits', async () => {
      const { getByTestId } = mount();
      const body = getByTestId('preview-url-confirm-body');
      overflowElement(body, 150, 150);
      const arrow = new KeyboardEvent('keydown', {
        key: 'ArrowDown',
        bubbles: true,
        cancelable: true,
      });
      getByTestId('preview-url-confirm').dispatchEvent(arrow);
      expect(arrow.defaultPrevented).toBe(false);
      expect(body.scrollTop).toBe(0);
    });
  });

  it('opens the link once however often it is confirmed', async () => {
    vi.mocked(openUrlExternal).mockReturnValue(new Promise(() => undefined));
    const { getByTestId } = mount();
    await userEvent.click(getByTestId('preview-url-confirm-open'));
    await userEvent.keyboard('{Enter}');
    getByTestId('preview-url-confirm-open').click();
    expect(openUrlExternal).toHaveBeenCalledTimes(1);
    expect(document.activeElement).toBe(getByTestId('preview-url-confirm'));
  });

  it('keeps the dialog open with the reason when the link cannot be opened', async () => {
    vi.mocked(openUrlExternal).mockRejectedValue({ code: 'tauri.unknown', message: 'raw' });
    const { getByTestId, findByRole, onClose } = mount();
    await userEvent.click(getByTestId('preview-url-confirm-open'));
    expect((await findByRole('alert')).textContent).toBe(labels.openFailed);
    expect(onClose).not.toHaveBeenCalled();
  });

  it('hands focus back to the previously focused element on close', () => {
    const input = document.createElement('input');
    document.body.appendChild(input);
    input.focus();
    const { unmount } = mount();
    expect(document.activeElement).not.toBe(input);
    unmount();
    expect(document.activeElement).toBe(input);
    input.remove();
  });
});

// The palette resolves its shortcuts on a window keydown listener, so a key
// that bubbles out of the dialog would act on the entry behind it.
describe('PreviewUrlConfirmDialog keyboard containment', () => {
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
    cleanup();
  });

  it('cancels on Enter over Cancel without the key reaching the window', async () => {
    const { getByTestId, onClose } = mount();
    getByTestId('preview-url-confirm-cancel').focus();
    await userEvent.keyboard('{Enter}');
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(openUrlExternal).not.toHaveBeenCalled();
    expect(windowKeys).toEqual([]);
  });

  it('keeps palette chords and Escape inside the dialog', async () => {
    const { onClose } = mount();
    await userEvent.keyboard('{Meta>}{Backspace}p{/Meta}');
    expect(windowKeys).toEqual([]);
    await userEvent.keyboard('{Escape}');
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(windowKeys).toEqual([]);
  });

  it('wraps Tab around the dialog buttons', async () => {
    const { getByTestId } = mount();
    const cancel = getByTestId('preview-url-confirm-cancel');
    const open = getByTestId('preview-url-confirm-open');
    open.focus();
    await userEvent.tab();
    expect(document.activeElement).toBe(cancel);
    await userEvent.tab({ shift: true });
    expect(document.activeElement).toBe(open);
  });
});
