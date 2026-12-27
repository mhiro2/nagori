// Moves follow one another, so they are awaited one at a time.
// oxlint-disable no-await-in-loop

// The compact layout's preview from the outside: real stores, real timing,
// only the backend replaced.

import { cleanup, fireEvent, render } from '@testing-library/svelte';
import { tick } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../lib/tauri', async () => {
  const { tauriMock } = await import('../test-helpers/moduleMocks');
  return tauriMock();
});
vi.mock('../lib/commands', async () => {
  const { commandsMock } = await import('../test-helpers/moduleMocks');
  return commandsMock();
});

import {
  closePalette,
  getCapabilities,
  getEntryPreview,
  getPermissions,
  getSettings,
  paletteRoom,
  pasteEntryFromPalette,
  previewEntriesCombined,
  searchClipboard,
} from '../lib/commands';
import {
  FOLLOW_MS,
  HOVER_OPEN_MS,
  KEY_OPEN_MS,
  LEAVE_MS,
  SCROLL_QUIET_MS,
} from '../lib/previewIntent';
import { subscribe, TAURI_EVENTS } from '../lib/tauri';
import type { AppSettings, EntryPreviewDto, SearchResultDto } from '../lib/types';
import { clearMultiSelect } from '../stores/searchMultiSelect.svelte';
import { clearPreviewCache } from '../stores/searchPreview.svelte';
import { searchState } from '../stores/searchQuery.svelte';
import { settingsState } from '../stores/settings.svelte';
import { sampleEntryPreview, sampleSearchResult } from '../test-helpers/fixtures';
import Palette from './Palette.svelte';

const IDS = ['a', 'b', 'c', 'd', 'e'];
let rows: SearchResultDto[] = [];
const handlers = new Map<string, (payload: never) => void>();
const emit = (event: string, payload?: unknown): void => handlers.get(event)?.(payload as never);

// Lets time pass, and what it set off land and render.
const pass = async (ms: number): Promise<void> => {
  await vi.advanceTimersByTimeAsync(ms);
  await tick();
};
const card = (): HTMLElement | null =>
  document.querySelector<HTMLElement>('.floating-card:not(.unplaced)');
const shows = (): string | undefined =>
  card()?.querySelector('.body')?.textContent?.trim() ?? undefined;
const option = (id: string): HTMLElement =>
  document.querySelector<HTMLElement>(`#result-option-${id}`)!;
const highlighted = (): string | undefined => rows[searchState.selectedIndex]?.id;

let at = 0;
const moveOver = async (target: Element, init: MouseEventInit = {}): Promise<void> => {
  at += 1;
  await fireEvent.mouseMove(target, { screenX: at, screenY: at, ...init });
};
const press = (key: string, init: KeyboardEventInit = {}): Promise<boolean> =>
  fireEvent.keyDown(document.querySelector('[role="combobox"]')!, { key, ...init });
const chord = (): Promise<boolean> => press('e', { metaKey: true });
const openByHover = async (id: string): Promise<void> => {
  await moveOver(option(id));
  await pass(HOVER_OPEN_MS);
};
const respond = (): void => {
  vi.mocked(searchClipboard).mockResolvedValue({
    results: rows,
    totalCandidates: rows.length,
    searchElapsedMs: 1,
    summaryElapsedMs: 0,
    totalElapsedMs: 1,
  });
};
// The daemon found a secret in the row and masked it.
const hideSecret = (id: string): void => {
  const masked = sampleSearchResult({ id, preview: '[REDACTED]', sensitivity: 'Secret' });
  rows = rows.map((row) => (row.id === id ? masked : row));
  searchState.results = rows;
};
const body = (id: string): EntryPreviewDto =>
  sampleEntryPreview({ id, previewText: `body ${id}`, body: { type: 'text', text: `body ${id}` } });

const show = async (): Promise<void> => {
  window.dispatchEvent(new Event('focus'));
  await pass(20);
};

describe('compact layout preview', () => {
  beforeEach(async () => {
    vi.useFakeTimers();
    vi.clearAllMocks();
    // The chords and clicks below are a Mac's, whatever the tests run on.
    vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue('Macintosh');
    handlers.clear();
    vi.mocked(subscribe).mockImplementation((event, handler) => {
      handlers.set(event, handler);
      return () => handlers.delete(event);
    });
    rows = IDS.map((id) => sampleSearchResult({ id, preview: `row ${id}` }));
    respond();
    vi.mocked(getEntryPreview).mockImplementation(async (id) => body(id));
    vi.mocked(getPermissions).mockResolvedValue([]);
    vi.mocked(getCapabilities).mockRejectedValue(new Error('unknown'));
    vi.mocked(previewEntriesCombined).mockResolvedValue({
      text: 'joined',
      truncated: false,
      included: 2,
      overLimit: false,
    });
    vi.mocked(getSettings).mockResolvedValue({
      paletteRowCount: 8,
      paletteLayout: 'compact',
      paletteHotkeys: {},
    } as unknown as AppSettings);
    clearPreviewCache();
    clearMultiSelect();
    render(Palette);
    await pass(20);
    await show();
    // Read before the settings said which layout it is.
    clearPreviewCache();
    vi.mocked(getEntryPreview).mockClear();
    // The first place the pointer is found at is not a move.
    await moveOver(option('a'));
  });
  afterEach(async () => {
    window.getSelection()?.removeAllRanges();
    cleanup();
    settingsState.settings = undefined;
    // Every timer and listener went with the palette.
    expect([...handlers.keys()]).toEqual([]);
    vi.useRealTimers();
  });

  it('opens with the list alone, and stays so under a pointer that has not moved', async () => {
    expect(document.querySelectorAll('[role="option"]')).toHaveLength(5);
    const still = { screenX: at, screenY: at };
    await fireEvent.mouseMove(option('c'), still);
    await pass(3000);
    expect(card()).toBeNull();
    expect(getEntryPreview).not.toHaveBeenCalled();
    expect(paletteRoom).not.toHaveBeenCalled();
  });

  it('shows the row the pointer rests on, and reads no other', async () => {
    for (const id of ['b', 'c', 'd']) {
      await moveOver(option(id));
      await pass(40);
    }
    expect(highlighted()).toBe('d');
    await pass(HOVER_OPEN_MS);
    expect(shows()).toContain('body d');
    expect(vi.mocked(getEntryPreview).mock.calls.map(([id]) => id)).toEqual(['d']);
    expect(paletteRoom).toHaveBeenCalledOnce();
  });

  it('shows the row the arrow keys stop at', async () => {
    for (let n = 0; n < 3; n += 1) {
      await press('ArrowDown');
      await pass(30);
    }
    expect(card()).toBeNull();
    await pass(KEY_OPEN_MS);
    expect(shows()).toContain('body d');
    expect(getEntryPreview).toHaveBeenCalledOnce();
    // The pointer still lies on another row; the list scrolls under it.
    await fireEvent.mouseMove(option('b'), { screenX: at, screenY: at });
    await pass(1000);
    expect(shows()).toContain('body d');
  });

  it('closes a little after the pointer left for what is behind the window', async () => {
    await openByHover('b');
    emit(TAURI_EVENTS.palettePointer, false);
    await pass(LEAVE_MS - 10);
    expect(card()).toBeTruthy();
    await moveOver(card()!);
    await pass(2000);
    expect(shows()).toContain('body b');
    emit(TAURI_EVENTS.palettePointer, false);
    await pass(LEAVE_MS);
    expect(card()).toBeNull();
  });

  it('pastes what is on show after other rows were crossed on the way to it', async () => {
    await openByHover('b');
    await moveOver(option('c'));
    expect(highlighted()).toBe('c');
    await moveOver(card()!);
    await pass(FOLLOW_MS);
    expect(shows()).toContain('body b');
    expect(highlighted()).toBe('b');
  });

  it('does not count a preview that opened by itself as a step of Escape', async () => {
    await openByHover('b');
    await press('Escape');
    expect(closePalette).toHaveBeenCalledOnce();

    vi.mocked(closePalette).mockClear();
    await show();
    expect(card()).toBeNull();
    await chord();
    await pass(20);
    expect(card()).toBeTruthy();
    await press('Escape');
    await pass(20);
    expect(card()).toBeNull();
    expect(closePalette).not.toHaveBeenCalled();
  });

  it('opens and closes at once by hand, and does not come back on the same row', async () => {
    await openByHover('b');
    await chord();
    await pass(0);
    expect(card()).toBeNull();
    await moveOver(option('b'));
    await pass(1000);
    expect(card()).toBeNull();
    await openByHover('c');
    expect(shows()).toContain('body c');
  });

  it('keeps one opened by hand when the pointer leaves', async () => {
    await chord();
    await pass(20);
    expect(shows()).toContain('body a');
    emit(TAURI_EVENTS.palettePointer, false);
    await pass(5000);
    await press('ArrowDown');
    await pass(KEY_OPEN_MS);
    expect(shows()).toContain('body b');
  });

  it('keeps marked text until it was copied, whatever the pointer does', async () => {
    await openByHover('b');
    await fireEvent.mouseDown(card()!.querySelector('.body')!);
    emit(TAURI_EVENTS.palettePointer, false);
    await pass(2000);
    window.getSelection()?.selectAllChildren(card()!.querySelector('.body')!);
    document.dispatchEvent(new Event('selectionchange'));
    await fireEvent.mouseUp(document.body);
    await pass(2000);
    await moveOver(option('d'));
    await pass(2000);
    expect(shows()).toContain('body b');
    expect(highlighted()).toBe('b');
    expect(window.getSelection()?.toString()).toContain('body b');

    window.dispatchEvent(new Event('copy'));
    await openByHover('d');
    expect(shows()).toContain('body d');
  });

  it('goes on to the row a key chose while the pointer lies on it', async () => {
    await openByHover('b');
    await moveOver(card()!);
    await press('ArrowDown');
    await moveOver(card()!);
    expect(highlighted()).toBe('c');
    await pass(KEY_OPEN_MS);
    expect(shows()).toContain('body c');
  });

  it('keeps the list out of reach while it asks about an address', async () => {
    vi.mocked(getEntryPreview).mockImplementation(async (id) =>
      sampleEntryPreview({
        id,
        kind: 'url',
        previewText: 'https://example.com/',
        body: { type: 'url', url: 'https://example.com/', domain: 'example.com', scheme: 'https' },
      }),
    );
    await openByHover('b');
    await fireEvent.click(card()!.querySelector('[data-testid="preview-url-open-button"]')!);
    await pass(0);
    expect(document.querySelector<HTMLElement>('.palette')!.inert).toBe(true);
    emit(TAURI_EVENTS.palettePointer, false);
    await pass(2000);
    expect(card()).toBeTruthy();
  });

  it('waits out a scroll, and goes with its row', async () => {
    const list = document.querySelector('.result-list')!;
    vi.spyOn(list, 'getBoundingClientRect').mockReturnValue({ top: -1, bottom: 400 } as DOMRect);
    let under = option('c');
    document.elementFromPoint = () => under;
    await moveOver(option('c'));
    for (let n = 0; n < 5; n += 1) {
      await pass(n === 0 ? HOVER_OPEN_MS - 1 : 100);
      await fireEvent.scroll(list);
    }
    expect(card()).toBeNull();
    await pass(SCROLL_QUIET_MS + HOVER_OPEN_MS);
    expect(shows()).toContain('body c');
    // The next row chosen is scrolled away from under the pointer.
    await moveOver(option('d'));
    await fireEvent.scroll(list);
    under = option('e');
    await pass(1000);
    expect(card()).toBeNull();
    // The one shown is scrolled out of the list.
    await openByHover('b');
    expect(shows()).toContain('body b');
    vi.spyOn(option('b'), 'getBoundingClientRect').mockReturnValue({
      top: -200,
      bottom: -160,
      height: 40,
    } as DOMRect);
    await fireEvent.scroll(list);
    await pass(SCROLL_QUIET_MS);
    expect(card()).toBeNull();
  });

  it('opens nothing for typing, nor for the results it brings', async () => {
    await openByHover('b');
    const input = document.querySelector('[role="combobox"]')!;
    rows = [sampleSearchResult({ id: 'x', preview: 'row x' })];
    respond();
    await fireEvent.input(input, { target: { value: 'x' } });
    expect(card()).toBeNull();
    await pass(1000);
    expect(option('x')).toBeTruthy();
    await fireEvent.mouseMove(option('x'), { screenX: at, screenY: at });
    await pass(1000);
    expect(card()).toBeNull();
  });

  it('drops an answer that comes after the pointer moved on', async () => {
    const late: (() => void)[] = [];
    vi.mocked(getEntryPreview).mockImplementation(
      (id) => new Promise((resolve) => late.push(() => resolve(body(id)))),
    );
    await openByHover('b');
    // Nothing is shown at a size it would not keep.
    expect(card()).toBeNull();
    await moveOver(option('c'));
    await pass(FOLLOW_MS);
    late[1]?.();
    await pass(0);
    expect(shows()).toContain('body c');
    late[0]?.();
    await pass(1000);
    expect(shows()).toContain('body c');
  });

  it('goes when its row is deleted, or hidden for a secret found in it', async () => {
    await openByHover('b');
    hideSecret('b');
    await pass(0);
    expect(card()).toBeNull();
    await openByHover('c');
    expect(card()).toBeTruthy();
    searchState.results = rows.filter((row) => row.id !== 'c');
    await pass(0);
    expect(card()).toBeNull();
  });

  it('never shows a withheld row by itself, only on request', async () => {
    hideSecret('c');
    await tick();
    await openByHover('c');
    await pass(2000);
    expect(card()).toBeNull();
    expect(getEntryPreview).not.toHaveBeenCalled();
    await chord();
    await pass(20);
    expect(card()).toBeTruthy();
  });

  it('does not open a join for a masked selection alone', async () => {
    hideSecret('b');
    await tick();
    await fireEvent.click(option('b'), { metaKey: true, detail: 1 });
    await pass(HOVER_OPEN_MS);
    expect(card()).toBeNull();
    expect(getEntryPreview).not.toHaveBeenCalled();
    await fireEvent.click(option('c'), { detail: 1 });
    await pass(0);
    expect(card()?.textContent).toContain('joined');
  });

  it('acts on the entry shown when a control of the preview is clicked', async () => {
    await openByHover('b');
    await moveOver(card()!);
    await press('ArrowDown');
    expect(highlighted()).toBe('c');
    await fireEvent.click(card()!.querySelector('[data-testid="preview-edit"]')!);
    expect(highlighted()).toBe('b');
    await pass(KEY_OPEN_MS);
    expect(highlighted()).toBe('b');
  });

  it('opens nothing for a row crossed on the way to the search box', async () => {
    await moveOver(option('b'));
    await pass(HOVER_OPEN_MS / 2);
    await moveOver(document.querySelector('[role="combobox"]')!);
    await pass(HOVER_OPEN_MS * 2);
    expect(card()).toBeNull();
    expect(getEntryPreview).not.toHaveBeenCalled();
    expect(paletteRoom).not.toHaveBeenCalled();
  });

  it('forgets a row the pointer was crossing when the palette was hidden', async () => {
    await openByHover('b');
    vi.spyOn(card()!, 'getBoundingClientRect').mockReturnValue(new DOMRect(500, 0, 300, 400));
    await moveOver(option('b'), { clientX: 100, clientY: 100 });
    await moveOver(option('c'), { clientX: 140, clientY: 110 });
    expect(highlighted()).toBe('b');
    window.dispatchEvent(new Event('blur'));
    await show();
    await pass(500);
    expect(highlighted()).toBe('a');
    expect(card()).toBeNull();
  });

  it('does not bring back a join closed over the list', async () => {
    vi.mocked(paletteRoom).mockResolvedValueOnce({ left: 0, top: 100, right: 0, bottom: 100 });
    await fireEvent.click(option('b'), { metaKey: true, detail: 1 });
    await pass(20);
    vi.mocked(paletteRoom).mockResolvedValueOnce({ left: 0, top: 100, right: 0, bottom: 100 });
    await chord();
    await pass(20);
    expect(document.querySelector('.result-list')).toBeNull();
    await chord();
    await pass(20);
    expect(document.querySelector('.result-list')).toBeTruthy();
    emit(TAURI_EVENTS.paletteMoved);
    await pass(200);
    expect(card()).toBeNull();
  });

  it('opens the join once the palette was moved to where there is room', async () => {
    vi.mocked(paletteRoom).mockResolvedValueOnce({ left: 0, top: 100, right: 0, bottom: 100 });
    await fireEvent.click(option('b'), { metaKey: true, detail: 1 });
    await pass(20);
    expect(card()).toBeNull();
    await fireEvent.click(option('c'), { detail: 1 });
    await pass(20);
    expect(paletteRoom).toHaveBeenCalledOnce();
    emit(TAURI_EVENTS.paletteMoved);
    await pass(200);
    expect(card()?.textContent).toContain('joined');
    expect(paletteRoom).toHaveBeenCalledTimes(2);
  });

  it('reads no single body while a pane opened by hand shows the join', async () => {
    await chord();
    await pass(20);
    vi.mocked(getEntryPreview).mockClear();
    await fireEvent.click(option('b'), { metaKey: true, detail: 1 });
    await openByHover('c');
    await press('ArrowDown');
    await pass(KEY_OPEN_MS);
    expect(card()?.textContent).toContain('joined');
    expect(getEntryPreview).not.toHaveBeenCalled();
    // Without the selection it is the highlighted row's again.
    await press('Escape');
    await pass(20);
    expect(shows()).toContain('body d');
    expect(getEntryPreview).toHaveBeenCalledOnce();
  });

  it('keeps the join visible while picking rows without loading hovered bodies', async () => {
    await openByHover('b');
    await fireEvent.click(option('b'), { metaKey: true, detail: 1 });
    await pass(0);
    expect(card()?.textContent).toContain('joined');
    await openByHover('c');
    expect(card()?.textContent).toContain('joined');
    await moveOver(card()!);
    expect(highlighted()).toBe('c');
    expect(getEntryPreview).toHaveBeenCalledOnce();
    // Taking the last one out leaves the pointer on a row.
    await openByHover('b');
    await fireEvent.click(option('b'), { detail: 1 });
    await fireEvent.click(option('b'), { detail: 2 });
    await moveOver(option('b'));
    await pass(1000);
    expect(card()).toBeNull();
    expect(pasteEntryFromPalette).not.toHaveBeenCalled();
    await openByHover('c');
    expect(shows()).toContain('body c');
  });

  it('turns one opened by hand into the joined text and back', async () => {
    await chord();
    await pass(20);
    await fireEvent.click(option('a'), { metaKey: true, detail: 1 });
    await pass(200);
    expect(card()?.textContent).toContain('joined');
    await press('Escape');
    await pass(20);
    expect(shows()).toContain('body a');
  });

  it('gives way to the actions', async () => {
    await openByHover('b');
    await press('k', { metaKey: true });
    await pass(20);
    expect(card()).toBeNull();
    await moveOver(option('c'));
    await pass(1000);
    expect(card()).toBeNull();
    expect(highlighted()).toBe('b');
  });

  it('opens by itself only where there is room, and over the list when asked', async () => {
    vi.mocked(paletteRoom).mockResolvedValue({ left: 10, top: 300, right: 10, bottom: 300 });
    await openByHover('b');
    await openByHover('c');
    expect(card()).toBeNull();
    expect(document.querySelector('.palette .preview-pane')).toBeNull();
    expect(paletteRoom).toHaveBeenCalledOnce();
    await chord();
    await pass(20);
    expect(document.querySelector('.palette .preview-pane')?.textContent).toContain('body c');
  });

  it('forgets everything when the palette is hidden', async () => {
    await openByHover('b');
    await moveOver(option('c'));
    window.dispatchEvent(new Event('blur'));
    await pass(2000);
    expect(card()).toBeNull();
    vi.mocked(getEntryPreview).mockClear();
    await show();
    await pass(2000);
    expect(card()).toBeNull();
    expect(getEntryPreview).not.toHaveBeenCalled();
  });
});
