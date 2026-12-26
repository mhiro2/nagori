// How a multi-selection is joined for the combined copy / paste: the order the
// bodies go in and what separates them. Kept for the app's lifetime so a
// choice made once carries over to the next selection.

import { previewEntriesCombined } from '../lib/commands';
import { describeError } from '../lib/errors';
import { isTauri } from '../lib/tauri';
import type {
  CombineBlock,
  CombinedPreview,
  CombinePart,
  CombineSeparator,
  SearchResultDto,
} from '../lib/types';
import { settingsState } from './settings.svelte';

type CombineState = {
  separator: CombineSeparator;
  // Join from the bottom of the list up. The recent listing is newest first,
  // so this puts the rows in the order they were copied.
  reversed: boolean;
};

export const combineState = $state<CombineState>({ separator: 'newline', reversed: false });

export const COMBINE_SEPARATORS: readonly CombineSeparator[] = ['newline', 'blank_line', 'space'];

export const setCombineSeparator = (separator: CombineSeparator): void => {
  combineState.separator = separator;
};

export const toggleCombineOrder = (): void => {
  combineState.reversed = !combineState.reversed;
};

/// Whether the combined copy takes this row. The daemon hashes the body of
/// exactly those rows: text-like content that is safe to output by default.
type JoinRow = Pick<SearchResultDto, 'id' | 'contentHash'>;

const isCombinable = (row: Pick<JoinRow, 'contentHash'>): boolean => row.contentHash !== undefined;

/// What the combined copy of `rows` (in list order) is made of, in the order it
/// goes in. Rows the join never takes are left out here, and shown as such; the
/// daemon refuses the copy if any of the parts is not what the row showed.
export const combineParts = (rows: readonly JoinRow[]): CombinePart[] => {
  const parts = rows.flatMap(({ id, contentHash }) =>
    contentHash === undefined ? [] : [{ id, contentHash }],
  );
  return combineState.reversed ? parts.toReversed() : parts;
};

/// How a selection splits for the combined copy / paste: everything selected
/// (what a bulk delete acts on), the rows the join takes, and the rest.
export type CombineCounts = { selected: number; combinable: number; leftOut: number };

export const combineCounts = (
  rows: readonly Pick<SearchResultDto, 'contentHash'>[],
): CombineCounts => {
  const combinable = rows.filter(isCombinable).length;
  return { selected: rows.length, combinable, leftOut: rows.length - combinable };
};

// The daemon's preview of the join for the current selection, order and
// separator. `key` names the request it answers, so a slow response for an
// older selection never lands over a newer one.
type CombinedPreviewState = {
  key: string | undefined;
  preview: CombinedPreview | undefined;
  loading: boolean;
  errorMessage: string | undefined;
};

export const combinedPreviewState = $state<CombinedPreviewState>({
  key: undefined,
  preview: undefined,
  loading: false,
  errorMessage: undefined,
});

// The settings revision is part of the key: any settings change (the size
// limit, how secrets are handled) can change what the daemon would join or
// how it is redacted.
const previewKey = (parts: readonly CombinePart[]): string =>
  JSON.stringify([
    settingsState.settings?.revision,
    combineState.separator,
    parts.map((part) => [part.id, part.contentHash]),
  ]);

let previewTicket = 0;

/// Ask the daemon what joining `rows` (in list order) would produce, unless the
/// preview on hand (or on its way) already answers these bodies, order and
/// separator. One that failed is asked for again.
export const refreshCombinedPreview = async (rows: readonly JoinRow[]): Promise<void> => {
  const parts = combineParts(rows);
  const key = previewKey(parts);
  if (key === combinedPreviewState.key && combinedPreviewState.errorMessage === undefined) return;
  const ticket = ++previewTicket;
  combinedPreviewState.key = key;
  combinedPreviewState.errorMessage = undefined;
  combinedPreviewState.preview = undefined;
  if (parts.length === 0 || !isTauri()) {
    combinedPreviewState.loading = false;
    return;
  }
  combinedPreviewState.loading = true;
  try {
    const preview = await previewEntriesCombined(parts, combineState.separator);
    if (ticket === previewTicket) combinedPreviewState.preview = preview;
  } catch (err) {
    if (ticket === previewTicket) combinedPreviewState.errorMessage = describeError(err);
  } finally {
    if (ticket === previewTicket) combinedPreviewState.loading = false;
  }
};

/// The preview for `rows` in list order, once it has arrived.
export const combinedPreviewFor = (rows: readonly JoinRow[]): CombinedPreview | undefined =>
  combinedPreviewState.key === previewKey(combineParts(rows))
    ? combinedPreviewState.preview
    : undefined;

export const resetCombinedPreview = (): void => {
  previewTicket += 1;
  combinedPreviewState.key = undefined;
  combinedPreviewState.preview = undefined;
  combinedPreviewState.loading = false;
  combinedPreviewState.errorMessage = undefined;
};

/// Why the combined copy / paste cannot run for this selection: nothing in it
/// can be joined, or the join would exceed the entry limit (known once the
/// preview has arrived). The daemon refuses both as well; this lets the
/// palette say so in the user's language and disable the actions up front.
export const combineBlock = (
  counts: CombineCounts,
  preview: CombinedPreview | undefined,
): CombineBlock | undefined =>
  counts.combinable === 0 ? 'nothing' : preview?.overLimit === true ? 'tooLarge' : undefined;
