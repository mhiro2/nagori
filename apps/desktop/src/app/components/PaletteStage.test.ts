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

const text = (label: string) => createRawSnippet(() => ({ render: () => `<p>${label}</p>` }));
const props = {
  staged: true,
  listHeight: 580,
  open: true,
  rowCenter: () => 300,
  anchorKey: 'a',
  size: { width: 360, height: 200 },
  onNoRoom: vi.fn(),
  children: text('list'),
  preview: text('preview'),
};
const settled = async (): Promise<void> => {
  await new Promise((resolve) => setTimeout(resolve, 0));
  await tick();
};
const card = (): HTMLElement | null => document.querySelector('[data-testid="floating-preview"]');

describe('PaletteStage', () => {
  beforeEach(() => vi.clearAllMocks());
  afterEach(cleanup);

  it('stays on a narrow screen that does not say where the window is', async () => {
    vi.mocked(paletteRoom).mockResolvedValue(null);
    vi.spyOn(window, 'innerWidth', 'get').mockReturnValue(1672);
    vi.spyOn(window.screen, 'availWidth', 'get').mockReturnValue(1366);
    render(PaletteStage, { ...props, size: { width: 560, height: 200 } });
    await settled();
    // (1366 - 480) / 2 is left on each side, the gap included.
    expect(Number.parseInt(card()?.style.width ?? '', 10)).toBeLessThanOrEqual(431);
    vi.mocked(paletteRoom).mockReset();
    vi.restoreAllMocks();
  });

  it('follows the row and the size without asking about the screen again', async () => {
    const { rerender } = render(PaletteStage, props);
    await settled();
    expect(card()?.style.top).toBe('212px');
    await rerender({ ...props, anchorKey: 'b', rowCenter: () => 340 });
    expect(card()?.style.top).toBe('252px');
    await rerender({ ...props, anchorKey: 'b', size: { width: 300, height: 100 } });
    expect(card()?.style.width).toBe('300px');
    expect(paletteRoom).toHaveBeenCalledOnce();
  });

  it('asks again each time it opens', async () => {
    const { rerender } = render(PaletteStage, props);
    await settled();
    await rerender({ ...props, open: false });
    expect(card()).toBeNull();
    await rerender(props);
    await settled();
    expect(card()).toBeTruthy();
    expect(paletteRoom).toHaveBeenCalledTimes(2);
  });

  it('gives the whole window back to the other layouts', async () => {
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
