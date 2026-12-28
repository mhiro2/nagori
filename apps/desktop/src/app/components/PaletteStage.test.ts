import { cleanup, render } from '@testing-library/svelte';
import { createRawSnippet, tick } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../lib/tauri', async () => {
  const { tauriMock } = await import('../test-helpers/moduleMocks');
  return tauriMock();
});
vi.mock('../lib/commands', async () => {
  const { commandsMock } = await import('../test-helpers/moduleMocks');
  return commandsMock();
});

import { paletteRoom, setPaletteRegions } from '../lib/commands';
import PaletteStage from './PaletteStage.svelte';

const sizing = { minWidth: 240, maxWidth: 400, minHeight: 100, maxHeight: 400 };
const text = (label: string) => createRawSnippet(() => ({ render: () => `<p>${label}</p>` }));
const props = {
  staged: true,
  listHeight: 580,
  open: true,
  rowCenter: () => 300,
  anchorKey: 'a',
  content: 'a' as unknown,
  sizing,
  onNoRoom: vi.fn(),
  onMoved: vi.fn(),
  children: text('list'),
  preview: text('preview'),
};
const settled = async (): Promise<void> => {
  await new Promise((resolve) => setTimeout(resolve, 0));
  await tick();
};
const card = (): HTMLElement | null => document.querySelector('[data-testid="floating-preview"]');

describe('PaletteStage', () => {
  // What the card's content asks for, and how often it was asked.
  let asked = { width: 360, height: 200 };
  let probes = 0;
  beforeEach(() => {
    vi.clearAllMocks();
    asked = { width: 360, height: 200 };
    probes = 0;
    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(() => {
      probes += 1;
      return { ...asked } as DOMRect;
    });
  });
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it('stays on a narrow screen that does not say where the window is', async () => {
    vi.mocked(paletteRoom).mockResolvedValue(null);
    vi.spyOn(window, 'innerWidth', 'get').mockReturnValue(1672);
    vi.spyOn(window.screen, 'availWidth', 'get').mockReturnValue(1366);
    asked = { width: 560, height: 200 };
    render(PaletteStage, { ...props, sizing: { ...sizing, maxWidth: 560 } });
    await settled();
    // (1366 - 480) / 2 is left on each side, the gap included.
    expect(Number.parseInt(card()?.style.width ?? '', 10)).toBeLessThanOrEqual(431);
    vi.mocked(paletteRoom).mockReset();
  });

  it('follows the row without asking about the screen, or measuring, again', async () => {
    const { rerender } = render(PaletteStage, props);
    await settled();
    expect(card()?.style.top).toBe('212px');
    const measured = probes;
    await rerender({ ...props, anchorKey: 'b', rowCenter: () => 340 });
    expect(card()?.style.top).toBe('252px');
    expect(probes).toBe(measured);
    expect(paletteRoom).toHaveBeenCalledOnce();
  });

  it('stays unseen until its body lands, then keeps its size until the next one does', async () => {
    const { rerender } = render(PaletteStage, { ...props, content: undefined });
    await settled();
    expect(card()?.classList.contains('unplaced')).toBe(true);
    expect(card()?.inert).toBe(true);
    expect(setPaletteRegions).toHaveBeenLastCalledWith([expect.objectContaining({ width: 480 })]);
    await rerender(props);
    expect(card()?.classList.contains('unplaced')).toBe(false);
    expect(card()?.style.width).toBe('360px');

    asked = { width: 250, height: 110 };
    await rerender({ ...props, anchorKey: 'b', content: undefined });
    expect(card()?.style.width).toBe('360px');
    await rerender({ ...props, anchorKey: 'b', content: 'b' });
    expect(card()?.style.width).toBe('280px');
  });

  it('measures again when something in it was opened', async () => {
    render(PaletteStage, props);
    await settled();
    asked = { width: 360, height: 300 };
    card()?.click();
    await settled();
    expect(card()?.style.height).toBe('300px');
  });

  it('wraps sooner on a side with less room than the other', async () => {
    const room = { left: 800, top: 300, right: 800, bottom: 300 };
    vi.mocked(paletteRoom).mockResolvedValueOnce({ ...room, right: 440 });
    asked = { width: 400, height: 200 };
    const { rerender } = render(PaletteStage, props);
    await settled();
    expect(card()?.dataset['side']).toBe('right');
    // Asked for more than the right has: stays there, narrower and taller.
    asked = { width: 520, height: 300 };
    await rerender({ ...props, content: 'b', sizing: { ...sizing, maxWidth: 560 } });
    expect(card()?.dataset['side']).toBe('right');
    expect(card()?.style.width).toBe('420px');
  });

  it('asks again each time it opens', async () => {
    const { rerender } = render(PaletteStage, props);
    await settled();
    await rerender({ ...props, open: false });
    expect(card()).toBeNull();
    await rerender(props);
    await settled();
    expect(card()?.classList.contains('unplaced')).toBe(false);
    expect(paletteRoom).toHaveBeenCalledTimes(2);
  });

  it('gives the whole window back to the standard layout', async () => {
    const { rerender } = render(PaletteStage, props);
    await settled();
    const root = document.documentElement;
    expect(root.style.getPropertyValue('--stage-right')).toBe('596px');
    await rerender({ ...props, staged: false });
    expect(card()).toBeNull();
    expect(setPaletteRegions).toHaveBeenLastCalledWith([]);
    expect(root.style.getPropertyValue('--stage-right')).toBe('');
  });

  it('says nothing to the backend in a window that was never a stage', async () => {
    render(PaletteStage, { ...props, staged: false });
    window.dispatchEvent(new Event('focus'));
    await settled();
    expect(setPaletteRegions).not.toHaveBeenCalled();
    expect(paletteRoom).not.toHaveBeenCalled();
  });
});
