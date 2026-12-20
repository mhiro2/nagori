import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../lib/tauri', async () => (await import('../test-helpers/moduleMocks')).tauriMock());
vi.mock('../lib/commands', async () =>
  (await import('../test-helpers/moduleMocks')).commandsMock(),
);

import { currentPaletteSession, setPaletteKeptOpen } from '../lib/commands';
import { isTauri } from '../lib/tauri';
import {
  keepOpenState,
  releaseKeepOpen,
  returnedToKeptShowing,
  setKeepOpen,
  toggleKeepOpen,
} from './paletteKeepOpen.svelte';
import { resetPaletteSessionForTest, takeReopenMode } from './paletteSession.svelte';

// Show the palette as showing 7 and wait until its number is learned.
const show = async (): Promise<void> => {
  takeReopenMode();
  await vi.waitFor(() => expect(currentPaletteSession).toHaveBeenCalled());
  await Promise.resolve();
  await Promise.resolve();
};

beforeEach(async () => {
  vi.mocked(isTauri).mockReturnValue(true);
  vi.mocked(currentPaletteSession).mockResolvedValue(7);
  vi.mocked(setPaletteKeptOpen).mockImplementation(async (_session, kept) => kept);
  await show();
});

afterEach(() => {
  releaseKeepOpen();
  resetPaletteSessionForTest();
});

describe('keeping the palette open', () => {
  it('asks the backend to keep the showing on screen open', async () => {
    await setKeepOpen(true);
    expect(setPaletteKeptOpen).toHaveBeenCalledWith(7, true);
    expect(keepOpenState.kept).toBe(true);
    await toggleKeepOpen();
    expect(setPaletteKeptOpen).toHaveBeenLastCalledWith(7, false);
    expect(keepOpenState.kept).toBe(false);
  });

  it('shows the toggle at once and settles on the backend answer', async () => {
    // The showing ended before the request landed: the backend says no.
    vi.mocked(setPaletteKeptOpen).mockResolvedValue(false);
    const pending = setKeepOpen(true);
    expect(keepOpenState.kept).toBe(true);
    await pending;
    expect(keepOpenState.kept).toBe(false);
  });

  it('treats a failed request as not kept', async () => {
    vi.mocked(setPaletteKeptOpen).mockRejectedValue(new Error('ipc'));
    await setKeepOpen(true);
    expect(keepOpenState.kept).toBe(false);
  });

  it('does not let a late answer undo a release', async () => {
    const answers: ((kept: boolean) => void)[] = [];
    vi.mocked(setPaletteKeptOpen).mockImplementation(
      () =>
        new Promise<boolean>((resolve) => {
          answers.push(resolve);
        }),
    );
    const pending = setKeepOpen(true);
    releaseKeepOpen();
    answers[0]?.(true);
    await pending;
    expect(keepOpenState.kept).toBe(false);
  });

  it('toggles locally outside the Tauri runtime', async () => {
    vi.mocked(isTauri).mockReturnValue(false);
    await toggleKeepOpen();
    expect(keepOpenState.kept).toBe(true);
    expect(setPaletteKeptOpen).not.toHaveBeenCalled();
  });

  it('tells a return to the kept showing from a new showing', async () => {
    await setKeepOpen(true);
    expect(await returnedToKeptShowing()).toBe(true);
    expect(keepOpenState.kept).toBe(true);
    // Closed meanwhile (the shortcut, the tray) and shown again: the keep is
    // let go.
    vi.mocked(currentPaletteSession).mockResolvedValue(8);
    expect(await returnedToKeptShowing()).toBe(false);
    expect(keepOpenState.kept).toBe(false);
  });

  it('is still the same showing when the keep is let go while asking', async () => {
    await setKeepOpen(true);
    const asking = returnedToKeptShowing();
    await setKeepOpen(false);
    expect(await asking).toBe(true);
    expect(keepOpenState.kept).toBe(false);
  });
});
