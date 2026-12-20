import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../lib/tauri', async () => (await import('../test-helpers/moduleMocks')).tauriMock());
vi.mock('../lib/commands', async () =>
  (await import('../test-helpers/moduleMocks')).commandsMock(),
);

import { currentPaletteSession } from '../lib/commands';
import { isTauri } from '../lib/tauri';
import { keepOpenState } from './paletteKeepOpenState.svelte';
import {
  currentShowing,
  dismissPaletteSession,
  endPaletteSession,
  isPaletteSessionCurrent,
  noteActionEndedAfterHide,
  paletteSessionToken,
  resetPaletteSessionForTest,
  runSessionEndingAction,
  takeReopenMode,
} from './paletteSession.svelte';

// The backend numbers each showing; the tests open them in order.
let nextSession = 0;

beforeEach(() => {
  vi.mocked(isTauri).mockReturnValue(true);
  nextSession = 0;
  vi.mocked(currentPaletteSession).mockImplementation(async () => {
    nextSession += 1;
    return nextSession;
  });
});

afterEach(() => {
  resetPaletteSessionForTest();
});

// Show the palette and wait until it knows the showing's number.
const show = async (): Promise<ReturnType<typeof takeReopenMode>> => {
  const mode = takeReopenMode();
  await currentShowing();
  return mode;
};

describe('palette session', () => {
  it('resumes after a dismissal and starts fresh after an action', async () => {
    expect(await show()).toBe('resume');
    await runSessionEndingAction(async () => undefined);
    expect(await show()).toBe('fresh');
    // Consumed: the reopen after that one resumes again.
    expect(await show()).toBe('resume');
  });

  it('resumes after an action that left a palette kept open up', async () => {
    expect(await show()).toBe('resume');
    keepOpenState.kept = true;
    try {
      await runSessionEndingAction(async () => undefined);
    } finally {
      keepOpenState.kept = false;
    }
    // Escape then closed it: the search comes back.
    expect(await show()).toBe('resume');
  });

  it('resumes after a kept paste fails and Escape dismisses the palette', async () => {
    await show();
    keepOpenState.kept = true;
    await expect(
      runSessionEndingAction(async () => {
        // The palette stayed up, yet the backend still raises its notice.
        noteActionEndedAfterHide(1);
        throw new Error('manual paste');
      }),
    ).rejects.toThrow('manual paste');
    keepOpenState.kept = false;
    dismissPaletteSession();
    expect(await show()).toBe('resume');
  });

  it('goes by the keep the action started under, not a later release', async () => {
    await show();
    keepOpenState.kept = true;
    try {
      await runSessionEndingAction(async () => {
        // Let go while the paste is under way; the notice arrives after.
        keepOpenState.kept = false;
        noteActionEndedAfterHide(1);
      });
    } finally {
      keepOpenState.kept = false;
    }
    dismissPaletteSession();
    expect(await show()).toBe('resume');
  });

  it('still starts fresh after a paste kept-open did not start', async () => {
    await show();
    await runSessionEndingAction(async () => {
      // Kept open only after the paste was sent: it hides the palette.
      keepOpenState.kept = true;
    });
    keepOpenState.kept = false;
    expect(await show()).toBe('fresh');
  });

  it('learns the number of each showing', async () => {
    await show();
    expect(await currentShowing()).toBe(1);
    await show();
    expect(await currentShowing()).toBe(2);
  });

  it('keeps resuming when the action fails without the backend reporting a hide', async () => {
    await show();
    await expect(
      runSessionEndingAction(async () => {
        throw new Error('copy failed');
      }),
    ).rejects.toThrow('copy failed');
    expect(await show()).toBe('resume');
  });

  it('starts fresh when this showing’s paste fails after the palette hid', async () => {
    await show();
    await expect(
      runSessionEndingAction(async () => {
        // The `paste_failed` event lands before the command's rejection.
        noteActionEndedAfterHide(1);
        throw new Error('auto-paste failed');
      }),
    ).rejects.toThrow('auto-paste failed');
    expect(await show()).toBe('fresh');
  });

  it('ignores a paste failure that no palette action is waiting on', async () => {
    await show();
    noteActionEndedAfterHide(1);
    // A hotkey re-paste with the palette closed names no showing.
    noteActionEndedAfterHide(undefined);
    expect(await show()).toBe('resume');
  });

  it('invalidates a session token once the palette is dismissed', () => {
    const first = paletteSessionToken();
    expect(isPaletteSessionCurrent(first)).toBe(true);
    endPaletteSession();
    expect(isPaletteSessionCurrent(first)).toBe(false);
    // The next showing hands out a token of its own, which stays current
    // until that showing is dismissed too.
    const second = paletteSessionToken();
    expect(second).not.toBe(first);
    expect(isPaletteSessionCurrent(second)).toBe(true);
  });

  it('starts fresh when reopened while a paste is still finishing', async () => {
    await show();
    const paste = Promise.withResolvers<undefined>();
    const sent = vi.fn(() => paste.promise);
    const running = runSessionEndingAction(sent);
    await vi.waitFor(() => expect(sent).toHaveBeenCalledWith(1));
    // Reopened during the paste delay: the copy already landed.
    expect(await show()).toBe('fresh');
    paste.resolve(undefined);
    await running;
    // The late result belonged to the earlier showing: dismissing this one
    // without acting resumes it next time.
    expect(await show()).toBe('resume');
  });

  it('resumes after Escape abandoned an action that had not copied yet', async () => {
    await show();
    const waiting = Promise.withResolvers<undefined>();
    const sent = vi.fn(() => waiting.promise);
    const running = runSessionEndingAction(sent);
    await vi.waitFor(() => expect(sent).toHaveBeenCalled());
    dismissPaletteSession();
    expect(await show()).toBe('resume');
    // The backend then drops it as cancelled; that decides nothing either.
    waiting.reject({ code: 'cancelled', message: 'cancelled', recoverable: true });
    await expect(running).rejects.toMatchObject({ code: 'cancelled' });
    expect(await show()).toBe('resume');
  });

  it('never sends an action whose showing was replaced while its number was learned', async () => {
    const learning = Promise.withResolvers<number | null>();
    vi.mocked(currentPaletteSession).mockReturnValueOnce(learning.promise);
    takeReopenMode();
    const sent = vi.fn(async () => undefined);
    const running = runSessionEndingAction(sent);
    // Closed and opened for another app before the first number arrived.
    takeReopenMode();
    learning.resolve(1);
    await expect(running).rejects.toMatchObject({ code: 'cancelled' });
    expect(sent).not.toHaveBeenCalled();
  });

  it('hands the action the number of the showing it started in', async () => {
    await show();
    const seen = await runSessionEndingAction(async (session) => session);
    expect(seen).toBe(1);
  });

  it('keeps an earlier showing’s paste failure from deciding a later reopen', async () => {
    await show();
    const earlier = Promise.withResolvers<undefined>();
    const sentEarlier = vi.fn(() => earlier.promise);
    const running = runSessionEndingAction(sentEarlier);
    await vi.waitFor(() => expect(sentEarlier).toHaveBeenCalled());
    expect(await show()).toBe('fresh');
    // This showing starts a paste of its own that is still waiting…
    const own = Promise.withResolvers<undefined>();
    const ownRunning = runSessionEndingAction(() => own.promise);
    // …when the earlier showing's paste reports its failure.
    noteActionEndedAfterHide(1);
    earlier.reject(new Error('auto-paste failed'));
    // Reported as cancelled: it belongs to a showing that is gone.
    await expect(running).rejects.toMatchObject({ code: 'cancelled' });
    // This showing's own paste then fails before the hide; it was not acted on.
    own.reject(new Error('copy failed'));
    await expect(ownRunning).rejects.toThrow('copy failed');
    expect(await show()).toBe('resume');
  });
});
