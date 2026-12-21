import { beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../lib/tauri', async () => (await import('../test-helpers/moduleMocks')).tauriMock());

vi.mock('../lib/commands', async () =>
  (await import('../test-helpers/moduleMocks')).commandsMock(),
);

import { getEntryPreview, getEntryPreviewFull } from '../lib/commands';
import { isTauri } from '../lib/tauri';
import type { EntryPreviewDto } from '../lib/types';
import {
  clearPreviewCache,
  expandPreview,
  hydratePreview,
  previewState,
  reloadPreview,
  resetPreview,
  retryPreview,
} from './searchPreview.svelte';

const preview = (id: string, truncated = false): EntryPreviewDto => ({
  id,
  kind: 'text',
  title: 'T',
  previewText: 'p',
  body: { type: 'text', text: 'p' },
  metadata: {
    byteCount: 1,
    charCount: 1,
    lineCount: 1,
    truncated,
    sensitive: false,
    fullContentAvailable: true,
  },
});

beforeEach(() => {
  vi.mocked(isTauri).mockReturnValue(true);
  resetPreview();
  previewState.entryId = undefined;
  previewState.query = undefined;
  previewState.sensitivity = undefined;
  previewState.preview = undefined;
  previewState.loading = false;
  previewState.loadingVisible = false;
  previewState.errorMessage = undefined;
  previewState.expandedLoading = false;
  previewState.expandedErrorMessage = undefined;
});

describe('hydratePreview', () => {
  it('clears state and skips IPC for an undefined entry id', async () => {
    await hydratePreview(undefined);
    expect(getEntryPreview).not.toHaveBeenCalled();
    expect(previewState.entryId).toBeUndefined();
    expect(previewState.loading).toBe(false);
  });

  it('skips IPC outside the Tauri runtime even with a real id', async () => {
    vi.mocked(isTauri).mockReturnValue(false);
    await hydratePreview('e1');
    expect(getEntryPreview).not.toHaveBeenCalled();
    expect(previewState.entryId).toBe('e1');
  });

  it('hydrates preview state on a successful fetch', async () => {
    vi.mocked(getEntryPreview).mockResolvedValue(preview('e1'));
    await hydratePreview('e1');
    expect(getEntryPreview).toHaveBeenCalledWith('e1', undefined);
    expect(previewState.preview?.id).toBe('e1');
    expect(previewState.loading).toBe(false);
  });

  it('records an error when the IPC rejects', async () => {
    vi.mocked(getEntryPreview).mockRejectedValue(new Error('boom'));
    await hydratePreview('e2');
    expect(previewState.errorMessage).toBe('boom');
    expect(previewState.loading).toBe(false);
  });

  it('short-circuits when the same id is requested while a preview is in hand', async () => {
    vi.mocked(getEntryPreview).mockResolvedValue(preview('e3'));
    await hydratePreview('e3');
    vi.mocked(getEntryPreview).mockClear();
    await hydratePreview('e3');
    expect(getEntryPreview).not.toHaveBeenCalled();
  });

  it('refetches when only the query changes so the elided-match hint stays current', async () => {
    vi.mocked(getEntryPreview).mockResolvedValue(preview('e4', true));
    await hydratePreview('e4', 'foo');
    expect(getEntryPreview).toHaveBeenCalledWith('e4', 'foo');
    vi.mocked(getEntryPreview).mockClear();
    await hydratePreview('e4', 'bar');
    expect(getEntryPreview).toHaveBeenCalledWith('e4', 'bar');
    expect(previewState.query).toBe('bar');
  });

  it('keeps an untruncated body across query-only changes without refetching', async () => {
    vi.mocked(getEntryPreview).mockResolvedValue(preview('e4b'));
    await hydratePreview('e4b', 'foo');
    vi.mocked(getEntryPreview).mockClear();
    await hydratePreview('e4b', 'bar');
    expect(getEntryPreview).not.toHaveBeenCalled();
    expect(previewState.query).toBe('bar');
    expect(previewState.preview?.id).toBe('e4b');
  });

  it('never shows the loading message when the fetch resolves before the delay', async () => {
    vi.mocked(getEntryPreview).mockResolvedValue(preview('e5'));
    await hydratePreview('e5');
    expect(previewState.loadingVisible).toBe(false);
  });

  it('surfaces the loading message once a fetch outlives the delay', async () => {
    vi.useFakeTimers();
    try {
      let resolveFetch!: (value: EntryPreviewDto) => void;
      vi.mocked(getEntryPreview).mockReturnValue(
        new Promise<EntryPreviewDto>((resolve) => {
          resolveFetch = resolve;
        }),
      );
      const hydrating = hydratePreview('e6');
      expect(previewState.loadingVisible).toBe(false);
      await vi.advanceTimersByTimeAsync(200);
      expect(previewState.loadingVisible).toBe(true);
      resolveFetch(preview('e6'));
      await hydrating;
      expect(previewState.loadingVisible).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });

  it('does not carry a visible loading message from a slow entry into a fast one', async () => {
    vi.useFakeTimers();
    try {
      let resolveSlow!: (value: EntryPreviewDto) => void;
      vi.mocked(getEntryPreview).mockReturnValueOnce(
        new Promise<EntryPreviewDto>((resolve) => {
          resolveSlow = resolve;
        }),
      );
      const slow = hydratePreview('e7');
      await vi.advanceTimersByTimeAsync(200);
      expect(previewState.loadingVisible).toBe(true);

      // Switch to a new entry that resolves well under the delay.
      vi.mocked(getEntryPreview).mockResolvedValueOnce(preview('e8'));
      const fast = hydratePreview('e8');
      expect(previewState.loadingVisible).toBe(false);
      await vi.advanceTimersByTimeAsync(50);
      await fast;
      expect(previewState.loadingVisible).toBe(false);

      // Drain the abandoned slow fetch so it doesn't leak across tests.
      resolveSlow(preview('e7'));
      await slow;
    } finally {
      vi.useRealTimers();
    }
  });
});

describe('retryPreview', () => {
  it('re-fetches a failed preview for the same entry and query', async () => {
    vi.mocked(getEntryPreview).mockRejectedValueOnce(new Error('busy'));
    await hydratePreview('retry-1', 'q');
    expect(previewState.errorMessage).toBeDefined();
    // A plain re-hydrate keeps the settled error...
    await hydratePreview('retry-1', 'q');
    expect(vi.mocked(getEntryPreview)).toHaveBeenCalledTimes(1);
    // ...while an explicit retry asks again.
    vi.mocked(getEntryPreview).mockResolvedValueOnce(preview('retry-1'));
    await retryPreview();
    expect(vi.mocked(getEntryPreview)).toHaveBeenLastCalledWith('retry-1', 'q');
    expect(previewState.errorMessage).toBeUndefined();
    expect(previewState.preview?.id).toBe('retry-1');
  });

  it('retries a failed query-only refetch even though the old body is still shown', async () => {
    vi.mocked(getEntryPreview).mockResolvedValueOnce(preview('retry-2', true));
    await hydratePreview('retry-2', 'a');
    vi.mocked(getEntryPreview).mockRejectedValueOnce(new Error('busy'));
    await hydratePreview('retry-2', 'ab');
    expect(previewState.preview?.id).toBe('retry-2');
    expect(previewState.errorMessage).toBeDefined();
    vi.mocked(getEntryPreview).mockResolvedValueOnce(preview('retry-2'));
    const calls = vi.mocked(getEntryPreview).mock.calls.length;
    await retryPreview();
    expect(vi.mocked(getEntryPreview).mock.calls.length).toBe(calls + 1);
    expect(vi.mocked(getEntryPreview)).toHaveBeenLastCalledWith('retry-2', 'ab');
    expect(previewState.errorMessage).toBeUndefined();
  });
});

const deferred = <T>(): {
  promise: Promise<T>;
  resolve: (v: T) => void;
  reject: (e: unknown) => void;
} => {
  let resolve!: (v: T) => void;
  let reject!: (e: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
};

const fullBody = (id: string, text: string): EntryPreviewDto => ({
  ...preview(id),
  previewText: text,
  body: { type: 'text', text },
});

// Show a truncated standard preview for `id`, the only state that offers
// the expanded body.
const showTruncated = (id: string): void => {
  previewState.entryId = id;
  previewState.preview = preview(id, true);
};

describe('expandPreview', () => {
  it('replaces the truncated body with the full one', async () => {
    showTruncated('e1');
    const full = fullBody('e1', 'the whole thing');
    vi.mocked(getEntryPreviewFull).mockResolvedValue(full);

    const pending = expandPreview('e1');
    expect(previewState.expandedLoading).toBe(true);
    await pending;

    expect(getEntryPreviewFull).toHaveBeenCalledWith('e1');
    // The whole DTO is adopted: body and the now-untruncated metadata, not
    // just the summary line.
    expect(previewState.preview).toEqual(full);
    expect(previewState.preview?.body).toEqual({ type: 'text', text: 'the whole thing' });
    expect(previewState.preview?.metadata.truncated).toBe(false);
    expect(previewState.expandedLoading).toBe(false);
    expect(previewState.expandedErrorMessage).toBeUndefined();
  });

  it('keeps the standard body and reports the failure separately', async () => {
    showTruncated('e1');
    vi.mocked(getEntryPreviewFull).mockRejectedValue(new Error('body too large'));

    await expandPreview('e1');

    expect(previewState.preview?.metadata.truncated).toBe(true);
    expect(previewState.expandedErrorMessage).toBe('body too large');
    expect(previewState.errorMessage).toBeUndefined();
    expect(previewState.expandedLoading).toBe(false);
  });

  it('drops a full body that arrives after the selection moved on', async () => {
    showTruncated('e1');
    const full = deferred<EntryPreviewDto>();
    vi.mocked(getEntryPreviewFull).mockReturnValueOnce(full.promise);

    const pending = expandPreview('e1');
    showTruncated('e2');
    full.resolve(fullBody('e1', 'stale body'));
    await pending;

    expect(previewState.preview?.id).toBe('e2');
    expect(previewState.preview?.previewText).toBe('p');
  });

  it('drops a failure that arrives after the selection moved on', async () => {
    showTruncated('e1');
    const full = deferred<EntryPreviewDto>();
    vi.mocked(getEntryPreviewFull).mockReturnValueOnce(full.promise);

    const pending = expandPreview('e1');
    showTruncated('e2');
    full.reject(new Error('late failure'));
    await pending;

    expect(previewState.expandedErrorMessage).toBeUndefined();
  });

  it('applies only the latest of two overlapping expansions', async () => {
    showTruncated('e1');
    const first = deferred<EntryPreviewDto>();
    const second = deferred<EntryPreviewDto>();
    vi.mocked(getEntryPreviewFull)
      .mockReturnValueOnce(first.promise)
      .mockReturnValueOnce(second.promise);

    const a = expandPreview('e1');
    const b = expandPreview('e1');
    second.resolve(fullBody('e1', 'latest'));
    await b;
    first.resolve(fullBody('e1', 'older'));
    await a;

    expect(previewState.preview?.previewText).toBe('latest');
    expect(previewState.expandedLoading).toBe(false);
  });

  it.each([
    ['outside the Tauri runtime', () => vi.mocked(isTauri).mockReturnValue(false)],
    ['for an entry that is no longer selected', () => (previewState.entryId = 'other')],
    [
      'when the standard body is already complete',
      () => (previewState.preview = preview('e1', false)),
    ],
  ])('skips the fetch %s', async (_label, arrange) => {
    showTruncated('e1');
    arrange();
    await expandPreview('e1');
    expect(getEntryPreviewFull).not.toHaveBeenCalled();
    expect(previewState.expandedLoading).toBe(false);
  });
});

describe('reloadPreview', () => {
  it('re-reads the settled preview of the entry on screen only', async () => {
    vi.mocked(getEntryPreview).mockResolvedValue(preview('a'));
    await hydratePreview('a', 'q');
    expect(getEntryPreview).toHaveBeenCalledTimes(1);

    const edited = { ...preview('a'), previewText: 'edited' };
    vi.mocked(getEntryPreview).mockResolvedValue(edited);
    await reloadPreview('b');
    expect(getEntryPreview).toHaveBeenCalledTimes(1);
    await reloadPreview('a');
    expect(getEntryPreview).toHaveBeenCalledTimes(2);
    expect(getEntryPreview).toHaveBeenLastCalledWith('a', 'q');
    expect(previewState.preview?.previewText).toBe('edited');
  });
});

describe('answers read before the cache was cleared', () => {
  it('stops showing the old body of an edited entry while the new one loads', async () => {
    vi.mocked(getEntryPreview).mockResolvedValueOnce({ ...preview('a'), previewText: 'old' });
    await hydratePreview('a');
    const edited = deferred<EntryPreviewDto>();
    vi.mocked(getEntryPreview).mockReturnValueOnce(edited.promise);
    const reloading = reloadPreview('a');
    expect(previewState.preview).toBeUndefined();
    edited.resolve({ ...preview('a'), previewText: 'new' });
    await reloading;
    expect(previewState.preview?.previewText).toBe('new');
  });

  it('re-reads the row on screen after a settings change and ignores the old answer', async () => {
    // Truncated, so the next keystroke reads it again.
    vi.mocked(getEntryPreview).mockResolvedValueOnce({ ...preview('a', true), previewText: 'old' });
    await hydratePreview('a', 'q');
    const before = deferred<EntryPreviewDto>();
    const after = deferred<EntryPreviewDto>();
    vi.mocked(getEntryPreview)
      .mockReturnValueOnce(before.promise)
      .mockReturnValueOnce(after.promise);
    // A fetch for the row is on its way when the settings change.
    const loading = hydratePreview('a', 'qq');
    clearPreviewCache();
    // The body read under the old settings is not left on screen.
    expect(previewState.preview).toBeUndefined();
    expect(getEntryPreview).toHaveBeenCalledTimes(3);
    after.resolve({ ...preview('a'), previewText: 'new' });
    await vi.waitFor(() => expect(previewState.preview?.previewText).toBe('new'));
    // The answer from before the change lands last and changes nothing.
    before.resolve({ ...preview('a'), previewText: 'old' });
    await loading;
    expect(previewState.preview?.previewText).toBe('new');
    expect(previewState.loading).toBe(false);
  });

  it('asks again for the row on screen when another row was edited meanwhile', async () => {
    const first = deferred<EntryPreviewDto>();
    vi.mocked(getEntryPreview)
      .mockReturnValueOnce(first.promise)
      .mockResolvedValueOnce({ ...preview('a'), previewText: 'fresh' });
    const loading = hydratePreview('a');
    // Only another row's cache is dropped, but the epoch moves on.
    await reloadPreview('b');
    first.resolve({ ...preview('a'), previewText: 'stale epoch' });
    await loading;
    expect(getEntryPreview).toHaveBeenCalledTimes(2);
    expect(previewState.preview?.previewText).toBe('fresh');
    expect(previewState.loading).toBe(false);
  });

  it('shows the error of a fetch read after the change, not one from before', async () => {
    const first = deferred<EntryPreviewDto>();
    vi.mocked(getEntryPreview)
      .mockReturnValueOnce(first.promise)
      .mockResolvedValueOnce(preview('a'));
    const loading = hydratePreview('a');
    await reloadPreview('b');
    first.reject(new Error('read under the old settings'));
    await loading;
    expect(previewState.errorMessage).toBeUndefined();
    expect(previewState.preview?.id).toBe('a');
  });

  it('drops a full body read before the same entry was edited', async () => {
    vi.mocked(getEntryPreview).mockResolvedValueOnce(preview('e1', true));
    await hydratePreview('e1');
    const full = deferred<EntryPreviewDto>();
    vi.mocked(getEntryPreviewFull).mockReturnValueOnce(full.promise);
    const expanding = expandPreview('e1');
    vi.mocked(getEntryPreview).mockResolvedValueOnce({
      ...preview('e1', true),
      previewText: 'edited',
    });
    await reloadPreview('e1');
    full.resolve(fullBody('e1', 'before the edit'));
    await expanding;
    expect(previewState.preview?.previewText).toBe('edited');
    expect(previewState.expandedLoading).toBe(false);
  });

  it('drops a full body read before a settings change', async () => {
    vi.mocked(getEntryPreview).mockResolvedValue(preview('e1', true));
    await hydratePreview('e1');
    const full = deferred<EntryPreviewDto>();
    vi.mocked(getEntryPreviewFull).mockReturnValueOnce(full.promise);
    const expanding = expandPreview('e1');
    clearPreviewCache();
    full.resolve(fullBody('e1', 'under the old settings'));
    await expanding;
    await vi.waitFor(() => expect(previewState.loading).toBe(false));
    expect(previewState.preview?.metadata.truncated).toBe(true);
    expect(previewState.expandedLoading).toBe(false);
  });
});

describe('following the selection', () => {
  it('shows a row visited before at once, without asking again', async () => {
    vi.mocked(getEntryPreview).mockImplementation(async (id) => preview(id));
    await hydratePreview('c1', 'q');
    await hydratePreview('c2', 'q');
    expect(getEntryPreview).toHaveBeenCalledTimes(2);
    const back = hydratePreview('c1', 'q');
    // Synchronously: no loading state, the cached body is already there.
    expect(previewState.entryId).toBe('c1');
    expect(previewState.preview?.id).toBe('c1');
    expect(previewState.loading).toBe(false);
    await back;
    expect(getEntryPreview).toHaveBeenCalledTimes(2);
  });

  it('keeps at most two fetches in flight and then fetches only the newest row', async () => {
    const pending = new Map<string, ReturnType<typeof deferred<EntryPreviewDto>>>();
    vi.mocked(getEntryPreview).mockImplementation((id) => {
      const d = deferred<EntryPreviewDto>();
      pending.set(id, d);
      return d.promise;
    });
    // A held arrow key passes five rows before the first answer lands.
    const calls = ['h1', 'h2', 'h3', 'h4', 'h5'].map((id) => hydratePreview(id));
    expect(getEntryPreview).toHaveBeenCalledTimes(2);
    expect(previewState.entryId).toBe('h5');
    pending.get('h1')?.resolve(preview('h1'));
    await vi.waitFor(() => expect(getEntryPreview).toHaveBeenCalledTimes(3));
    expect(getEntryPreview).toHaveBeenLastCalledWith('h5', undefined);
    // An answer for a row passed by never replaces the selected row's.
    expect(previewState.preview).toBeUndefined();
    pending.get('h2')?.resolve(preview('h2'));
    pending.get('h5')?.resolve(preview('h5'));
    await Promise.all(calls);
    expect(previewState.preview?.id).toBe('h5');
    expect(previewState.loading).toBe(false);
    // The rows passed on the way were never asked for.
    expect(getEntryPreview).not.toHaveBeenCalledWith('h3', undefined);
    expect(getEntryPreview).not.toHaveBeenCalledWith('h4', undefined);
  });

  it('does not reuse a body cached under another sensitivity', async () => {
    vi.mocked(getEntryPreview).mockImplementation(async (id) => preview(id));
    await hydratePreview('s1', undefined, { sensitivity: 'Public' });
    await hydratePreview('s2');
    await hydratePreview('s1', undefined, { sensitivity: 'Secret' });
    expect(getEntryPreview).toHaveBeenCalledTimes(3);
  });

  it('drops the shown body at once when the row turns secret', async () => {
    vi.mocked(getEntryPreview).mockResolvedValueOnce(preview('m1'));
    await hydratePreview('m1', undefined, { sensitivity: 'Public' });
    const masked = deferred<EntryPreviewDto>();
    vi.mocked(getEntryPreview).mockReturnValueOnce(masked.promise);
    const loading = hydratePreview('m1', undefined, { force: true, sensitivity: 'Secret' });
    expect(previewState.sensitivity).toBe('Secret');
    expect(previewState.preview).toBeUndefined();
    masked.resolve({ ...preview('m1'), previewText: 'masked' });
    await loading;
    expect(previewState.preview?.previewText).toBe('masked');
  });

  it('drops a cached body once its entry is edited, even off screen', async () => {
    vi.mocked(getEntryPreview).mockImplementation(async (id) => preview(id));
    await hydratePreview('r1');
    await hydratePreview('r2');
    await reloadPreview('r1');
    await hydratePreview('r1');
    expect(getEntryPreview).toHaveBeenCalledTimes(3);
  });

  it('keeps a fetch started before an edit out of the cache', async () => {
    const first = deferred<EntryPreviewDto>();
    vi.mocked(getEntryPreview).mockReturnValueOnce(first.promise);
    const loading = hydratePreview('x1');
    vi.mocked(getEntryPreview).mockResolvedValueOnce({ ...preview('x1'), previewText: 'edited' });
    await reloadPreview('x1');
    first.resolve({ ...preview('x1'), previewText: 'old' });
    await loading;
    expect(previewState.preview?.previewText).toBe('edited');
    await hydratePreview('x2');
    await hydratePreview('x1');
    expect(previewState.preview?.previewText).toBe('edited');
  });

  it('forgets every body when the palette closes, including one still on its way', async () => {
    vi.mocked(getEntryPreview).mockImplementation(async (id) => preview(id));
    await hydratePreview('z1');
    const late = deferred<EntryPreviewDto>();
    vi.mocked(getEntryPreview).mockReturnValueOnce(late.promise);
    const loading = hydratePreview('z2');
    resetPreview();
    expect(previewState.entryId).toBeUndefined();
    expect(previewState.preview).toBeUndefined();
    expect(previewState.loading).toBe(false);
    late.resolve(preview('z2'));
    await loading;
    expect(previewState.preview).toBeUndefined();
    // Nothing was kept: both rows are fetched again.
    await hydratePreview('z1');
    await hydratePreview('z2');
    expect(getEntryPreview).toHaveBeenCalledTimes(4);
  });
});
