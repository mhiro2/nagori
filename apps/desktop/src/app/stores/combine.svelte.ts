// How a multi-selection is joined for the combined copy / paste: the order the
// bodies go in and what separates them. Kept for the app's lifetime so a
// choice made once carries over to the next selection.

import { previewEntriesCombined } from '../lib/commands';
import { describeError } from '../lib/errors';
import { isTauri } from '../lib/tauri';
import type {
  CombineBlock,
  CombinedPreview,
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

/// `ids` in list order, turned around when the join runs bottom-up.
export const orderForCombine = (ids: readonly string[]): string[] =>
  combineState.reversed ? ids.toReversed() : [...ids];

/// Whether the daemon joins this row: text-like content that is safe to
/// output by default. Mirrors `combinable_text` and
/// `is_text_safe_for_default_output`; the daemon stays the authority and skips
/// the rest, which the palette reports as left out.
export const isCombinable = (row: Pick<SearchResultDto, 'kind' | 'sensitivity'>): boolean =>
  (row.kind === 'text' || row.kind === 'url' || row.kind === 'code' || row.kind === 'richText') &&
  (row.sensitivity === 'Public' || row.sensitivity === 'Unknown');

/// How a selection splits for the combined copy / paste: everything selected
/// (what a bulk delete acts on), the rows the join takes, and the rest.
export type CombineCounts = { selected: number; combinable: number; leftOut: number };

export const combineCounts = (
  rows: readonly Pick<SearchResultDto, 'kind' | 'sensitivity'>[],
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
const previewKey = (ids: readonly string[]): string =>
  `${settingsState.settings?.revision ?? ''}\0${combineState.separator}\0${orderForCombine(ids).join('\0')}`;

let previewTicket = 0;

/// Ask the daemon what joining `ids` (in list order) would produce, unless
/// the preview on hand already answers this selection, order and separator.
/// `force` asks again for the same key — the list was refreshed, so a body may
/// have been edited — keeping the preview on hand until the answer arrives.
export const refreshCombinedPreview = async (
  ids: readonly string[],
  force = false,
): Promise<void> => {
  const key = previewKey(ids);
  if (key === combinedPreviewState.key && !force) return;
  const sameKey = key === combinedPreviewState.key;
  const ticket = ++previewTicket;
  combinedPreviewState.key = key;
  combinedPreviewState.errorMessage = undefined;
  if (!sameKey) combinedPreviewState.preview = undefined;
  if (ids.length === 0 || !isTauri()) {
    combinedPreviewState.preview = undefined;
    combinedPreviewState.loading = false;
    return;
  }
  combinedPreviewState.loading = true;
  try {
    const preview = await previewEntriesCombined(orderForCombine(ids), combineState.separator);
    if (ticket === previewTicket) combinedPreviewState.preview = preview;
  } catch (err) {
    if (ticket !== previewTicket) return;
    combinedPreviewState.preview = undefined;
    combinedPreviewState.errorMessage = describeError(err);
  } finally {
    if (ticket === previewTicket) combinedPreviewState.loading = false;
  }
};

/// The preview for `ids` in list order, once it has arrived (the previous
/// answer for the same key while a refresh of it is on its way).
export const combinedPreviewFor = (ids: readonly string[]): CombinedPreview | undefined =>
  combinedPreviewState.key === previewKey(ids) ? combinedPreviewState.preview : undefined;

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
