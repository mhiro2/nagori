// Preview hydration for the currently-selected entry. Kept in its own
// store so the preview pane can re-render independently of search-result
// churn, and so the in-flight ticket logic stays scoped to preview fetches.

import { getEntryPreview, getEntryPreviewFull } from '../lib/commands';
import { describeError } from '../lib/errors';
import { isTauri } from '../lib/tauri';
import type { EntryPreviewDto } from '../lib/types';

type PreviewState = {
  entryId: string | undefined;
  // Remembering the query lets us re-hydrate when only the search string
  // changes: `elidedContainsMatch` is computed per-query on the backend, so
  // sticking with the previous result would leave a stale "match in middle"
  // hint (or miss a real one) after the user keeps typing.
  query: string | undefined;
  // The row's sensitivity the preview was asked for. A row that turns secret
  // (or blocked) under the same id drops its body at once, never showing the
  // unmasked one while the masked one loads.
  sensitivity: string | undefined;
  preview: EntryPreviewDto | undefined;
  loading: boolean;
  // Delayed mirror of `loading`: only flips true once a fetch outlives
  // `LOADING_VISIBLE_DELAY_MS`. The pane binds to this so quick (often
  // cache-warm) previews never paint the "Loading preview…" message,
  // killing the per-row flicker during arrow navigation. `loading` stays
  // the source of truth for dedup so the delay never confuses re-entry.
  loadingVisible: boolean;
  errorMessage: string | undefined;
  // True while the expanded body is being fetched via `getEntryPreviewFull`.
  // Separate from `loading` so the caller can render a partial overlay
  // (e.g. spinner on the expand button) without dropping the existing
  // standard-cap body.
  expandedLoading: boolean;
  expandedErrorMessage: string | undefined;
};

export const previewState = $state<PreviewState>({
  entryId: undefined,
  query: undefined,
  sensitivity: undefined,
  preview: undefined,
  loading: false,
  loadingVisible: false,
  errorMessage: undefined,
  expandedLoading: false,
  expandedErrorMessage: undefined,
});

let expandedInflight = 0;
let loadingDelayTimer: ReturnType<typeof setTimeout> | undefined;

// How long a fetch must run before its loading message is allowed to show.
// Tuned to outlast the common fast path so navigation stays flicker-free
// while genuinely heavy bodies still surface a spinner.
const LOADING_VISIBLE_DELAY_MS = 150;

const clearLoadingDelay = (): void => {
  if (loadingDelayTimer !== undefined) {
    clearTimeout(loadingDelayTimer);
    loadingDelayTimer = undefined;
  }
};

// Fetches in flight at once. Holding an arrow key asks for a preview per row
// faster than the backend answers; with this bound the oldest requests run
// and only the newest waiting one follows them, so the pane keeps up with the
// backend's pace instead of queueing a fetch per row passed. Two, not one, so
// one slow body (a large image) does not hold up the next row's preview.
const MAX_INFLIGHT = 2;
// Recently fetched previews, newest last. Revisiting a row — scrolling back,
// or the same rows under the next keystroke — shows its body at once.
const CACHE_LIMIT = 32;

type Job = {
  entryId: string;
  query: string | undefined;
  sensitivity: string | undefined;
  // `cacheEpoch` when the job was made: an answer from before the cache was
  // cleared (an edit, a settings change) is neither kept nor shown.
  epoch: number;
  // Callers of `hydratePreview` waiting for this job to land or be replaced.
  settle: Array<() => void>;
};

const cache = new Map<string, EntryPreviewDto>();
let cacheEpoch = 0;
let inflight = 0;
// The newest selection still to be fetched; a newer one replaces it.
let waiting: Job | undefined;
// The job whose answer the pane shows. Every other answer only fills the
// cache, so an older fetch landing late never rolls the pane back.
let current: Job | undefined;

// A body shown in full is the same for any query (the query only marks an
// elided match), so it is cached under the entry alone; a truncated one under
// the query that produced it. The sensitivity is part of both: a row that
// turned secret must never show a body cached before it was masked.
const fullKey = (id: string, sensitivity: string | undefined): string =>
  `${id}\0${sensitivity ?? ''}`;
const queryKey = (job: Job): string =>
  `${fullKey(job.entryId, job.sensitivity)}\0${job.query ?? ''}`;

const cached = (job: Job): EntryPreviewDto | undefined =>
  cache.get(fullKey(job.entryId, job.sensitivity)) ?? cache.get(queryKey(job));

const remember = (job: Job, preview: EntryPreviewDto): void => {
  if (job.epoch !== cacheEpoch) return;
  const key = preview.metadata.truncated ? queryKey(job) : fullKey(job.entryId, job.sensitivity);
  cache.delete(key);
  cache.set(key, preview);
  while (cache.size > CACHE_LIMIT) {
    const oldest = cache.keys().next().value;
    if (oldest === undefined) break;
    cache.delete(oldest);
  }
};

const forget = (entryId: string): void => {
  cacheEpoch += 1;
  // Deleting the entry being visited is safe while iterating a Map.
  for (const key of cache.keys()) {
    if (key.startsWith(`${entryId}\0`)) cache.delete(key);
  }
};

// Forget every cached body and every answer still on its way, the full body
// included.
const forgetAll = (): void => {
  cacheEpoch += 1;
  cache.clear();
  expandedInflight += 1;
};

/// Drop every cached preview: settings that change how bodies are shown (or
/// masked) were saved, or the history was cleared. Fetches still on their
/// way are not kept or shown either, and the row on screen is read again
/// rather than left showing a body read under the old settings.
export const clearPreviewCache = (): void => {
  forgetAll();
  const { entryId, query, sensitivity } = previewState;
  if (entryId === undefined) return;
  previewState.preview = undefined;
  void hydratePreview(entryId, query, { force: true, sensitivity });
};

/// The palette closed: forget every body it fetched — cached, on screen or
/// still on its way — so none stays in memory while it is hidden. The next
/// showing fetches afresh.
export const resetPreview = (): void => {
  forgetAll();
  const replaced = waiting;
  waiting = undefined;
  current = undefined;
  if (replaced) settle(replaced);
  settleLoading();
  previewState.entryId = undefined;
  previewState.query = undefined;
  previewState.sensitivity = undefined;
  previewState.preview = undefined;
  previewState.errorMessage = undefined;
  previewState.expandedLoading = false;
  previewState.expandedErrorMessage = undefined;
};

const settle = (job: Job): void => {
  const waiters = job.settle;
  job.settle = [];
  for (const resolve of waiters) resolve();
};

const settleLoading = (): void => {
  clearLoadingDelay();
  previewState.loading = false;
  previewState.loadingVisible = false;
};

const startLoading = (): void => {
  previewState.loading = true;
  // Reset the visible flag, not just the pending timer: a prior slow fetch
  // may have already flipped it true, and leaving it set would let this new
  // entry paint the message instantly instead of waiting out the delay.
  previewState.loadingVisible = false;
  clearLoadingDelay();
  const job = current;
  loadingDelayTimer = setTimeout(() => {
    loadingDelayTimer = undefined;
    if (previewState.loading && current === job) previewState.loadingVisible = true;
  }, LOADING_VISIBLE_DELAY_MS);
};

const show = (job: Job, preview: EntryPreviewDto): void => {
  if (current !== job) return;
  current = undefined;
  previewState.preview = preview;
  settleLoading();
};

// The answer for `job`, the row on screen, was read before the cache was
// cleared (its body was edited, or settings changed how it is shown): ask
// again under the current epoch instead of showing it, or leaving the row
// loading for an answer that never comes. Whoever waited on `job` waits on
// the new fetch.
const refetch = (job: Job): void => {
  const again: Job = { ...job, epoch: cacheEpoch, settle: job.settle };
  job.settle = [];
  current = again;
  waiting = again;
};

// `inflight` was counted up by `pump` before this started.
const run = async (job: Job): Promise<void> => {
  try {
    const preview = await getEntryPreview(job.entryId, job.query);
    if (job.epoch !== cacheEpoch) {
      if (current === job) refetch(job);
      return;
    }
    // Kept even when the user moved on: it never reaches the pane then, but
    // it is the right body should they come back to that row.
    remember(job, preview);
    show(job, preview);
  } catch (err) {
    if (current !== job) return;
    if (job.epoch !== cacheEpoch) {
      refetch(job);
      return;
    }
    current = undefined;
    previewState.errorMessage = describeError(err);
    settleLoading();
  } finally {
    inflight -= 1;
    settle(job);
    pump();
  }
};

// Start the waiting job when a fetch slot is free. Only one job ever waits,
// so this starts at most one.
const pump = (): void => {
  const job = waiting;
  if (job === undefined || inflight >= MAX_INFLIGHT) return;
  waiting = undefined;
  // An answer for this row may have landed while it waited.
  const hit = cached(job);
  if (hit) {
    show(job, hit);
    settle(job);
    return;
  }
  inflight += 1;
  void run(job);
};

/// Show the preview of `entryId` for `query`: at once from the cache, or by
/// fetching it. Fetches are bounded (see `MAX_INFLIGHT`), so calling this on
/// every selection change — even at key-repeat speed — is safe; an answer for
/// a row the user has left never replaces the one on screen. Resolves once
/// the fetches it started or joined have landed.
export const hydratePreview = async (
  entryId: string | undefined,
  query?: string,
  // `force` fetches even when this entry + query already settled (an explicit
  // retry, an edited body); `sensitivity` keys the cache (see `fullKey`).
  { force = false, sensitivity }: { force?: boolean; sensitivity?: string | undefined } = {},
): Promise<void> => {
  // The same row as shown: same entry, and not re-classified since.
  const sameEntry = previewState.entryId === entryId && previewState.sensitivity === sensitivity;
  const sameQuery = previewState.query === query;
  if (
    !force &&
    sameEntry &&
    sameQuery &&
    (previewState.preview || previewState.loading || previewState.errorMessage)
  ) {
    return;
  }
  // The query only feeds `elidedContainsMatch`, which is undefined for a body
  // shown in full. A settled, untruncated preview of the same entry is already
  // final for any query, so a keystroke must not re-read the entry.
  if (
    !force &&
    sameEntry &&
    !previewState.loading &&
    previewState.errorMessage === undefined &&
    previewState.preview?.metadata.truncated === false
  ) {
    previewState.query = query;
    return;
  }
  previewState.entryId = entryId;
  previewState.query = query;
  previewState.sensitivity = sensitivity;
  previewState.errorMessage = undefined;
  previewState.expandedErrorMessage = undefined;
  previewState.expandedLoading = false;
  // Keep the existing preview body visible while we refetch on a query-only
  // change so the user doesn't get a flash of "loading…". A switch to a new
  // entry, or a re-classified one, drops the old body, and any full body
  // still on its way for it.
  if (!sameEntry) {
    previewState.preview = undefined;
    expandedInflight += 1;
  }
  const replaced = waiting;
  waiting = undefined;
  current = undefined;
  if (replaced) settle(replaced);
  if (!entryId || !isTauri()) {
    settleLoading();
    return;
  }
  const job: Job = { entryId, query, sensitivity, epoch: 0, settle: [] };
  if (force) forget(entryId);
  job.epoch = cacheEpoch;
  const hit = force ? undefined : cached(job);
  if (hit) {
    previewState.preview = hit;
    settleLoading();
    return;
  }
  current = job;
  startLoading();
  waiting = job;
  const done = new Promise<void>((resolve) => job.settle.push(resolve));
  pump();
  await done;
};

/// Re-fetch the preview whose fetch failed. `hydratePreview` keeps a settled
/// error for the same entry + query (so arrow-key churn doesn't hammer a
/// failing backend); this clears it and asks again.
export const retryPreview = async (): Promise<void> => {
  if (previewState.errorMessage === undefined || previewState.loading) return;
  previewState.errorMessage = undefined;
  // A failed query-only refetch leaves the previous body on screen, which the
  // same-entry + same-query guard would treat as settled; force past it.
  await hydratePreview(previewState.entryId, previewState.query, {
    force: true,
    sensitivity: previewState.sensitivity,
  });
};

/// Re-read the preview of an entry whose body just changed (an edit replaced
/// it), when it is the one on screen. The settled-state guard would otherwise
/// keep showing the old body for the same entry + query.
export const reloadPreview = async (entryId: string): Promise<void> => {
  // A body cached for another row view of this entry is stale too.
  forget(entryId);
  if (previewState.entryId !== entryId) return;
  // A full body still on its way was read before the edit, and the body on
  // screen is the old one: drop it rather than keep showing it while the new
  // one loads, as Enter pastes the saved body.
  expandedInflight += 1;
  previewState.preview = undefined;
  await hydratePreview(entryId, previewState.query, {
    force: true,
    sensitivity: previewState.sensitivity,
  });
};

/// Replace the current standard-cap preview with the expanded 1 MiB body.
/// No-op when the entry id no longer matches the active selection, when
/// the backend is unavailable, or when the body was not truncated in the
/// first place — calling here on an already-full body would round-trip
/// for nothing. Errors are routed to `expandedErrorMessage` so the
/// standard preview stays visible.
export const expandPreview = async (entryId: string): Promise<void> => {
  if (!isTauri() || previewState.entryId !== entryId) return;
  if (previewState.preview && !previewState.preview.metadata.truncated) return;
  const ticket = ++expandedInflight;
  previewState.expandedLoading = true;
  previewState.expandedErrorMessage = undefined;
  try {
    const full = await getEntryPreviewFull(entryId);
    if (ticket !== expandedInflight || previewState.entryId !== entryId) return;
    previewState.preview = full;
  } catch (err) {
    if (ticket !== expandedInflight || previewState.entryId !== entryId) return;
    previewState.expandedErrorMessage = describeError(err);
  } finally {
    if (ticket === expandedInflight && previewState.entryId === entryId) {
      previewState.expandedLoading = false;
    }
  }
};
