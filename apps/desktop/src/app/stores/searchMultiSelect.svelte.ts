// Svelte 5 runes don't observe `Set.add`/`delete`, so every mutation
// re-assigns `selected` to a fresh `Set` to keep `$derived` views in
// lock-step without pulling in `svelte/reactivity`.

// Mirrors `nagori_core::MAX_COMBINED_COPY_ENTRIES`: the backend refuses a
// bulk copy of more entries, so the selection stops growing here instead of
// letting the user build one that can only fail.
export const MAX_MULTI_SELECTION = 100;

type MultiSelectState = {
  selected: Set<string>;
  // Anchor for shift-click range selection — the most recently
  // toggled-on id.
  anchor: string | undefined;
  // The last attempt to grow the selection stopped at `MAX_MULTI_SELECTION`,
  // so the footer can say why rows were left out.
  limitReached: boolean;
  // A selected row the combined copy / paste would take was deleted, masked or
  // edited since the user last saw the selection acted on. The next combined
  // copy / paste stops and says so (see `takeSelectionChanged`) instead of
  // running on something else than was picked.
  changed: boolean;
};

export const multiSelectState = $state<MultiSelectState>({
  selected: new Set(),
  anchor: undefined,
  limitReached: false,
  changed: false,
});

// Add `ids` in order until the selection is full. Returns the grown set and
// whether some of them were left out.
const fillUpTo = (base: ReadonlySet<string>, ids: Iterable<string>): [Set<string>, boolean] => {
  const next = new Set(base);
  for (const id of ids) {
    if (next.has(id)) continue;
    if (next.size >= MAX_MULTI_SELECTION) return [next, true];
    next.add(id);
  }
  return [next, false];
};

// An in-progress keyboard range (Shift+↑/↓). Ids, not row indices, so the
// range keeps meaning the same entries while it lasts. `baseline` is the
// selection that existed before the range started: it always survives, so
// shrinking the range back never drops a row the user picked individually.
// Plain module state (not `$state`) — nothing renders from it directly.
type KeyboardRange = {
  anchor: string;
  head: string;
  baseline: ReadonlySet<string>;
};

let keyboardRange: KeyboardRange | undefined;

// Every selection change made by something other than the range itself ends
// the range, so the next Shift+↑/↓ starts a fresh one from the cursor. The
// palette also ends it when the cursor moves by plain navigation.
export const endKeyboardRange = (): void => {
  keyboardRange = undefined;
};

export const isMultiSelected = (id: string): boolean => multiSelectState.selected.has(id);

export const multiSelectSize = (): number => multiSelectState.selected.size;

// Picking rows once none is selected starts a new selection, which nothing
// that happened to the last one concerns.
const startIfEmpty = (): void => {
  if (multiSelectState.selected.size === 0) multiSelectState.changed = false;
};

export const toggleMultiSelect = (id: string): void => {
  endKeyboardRange();
  startIfEmpty();
  const next = new Set(multiSelectState.selected);
  if (next.has(id)) {
    next.delete(id);
    if (multiSelectState.anchor === id) {
      multiSelectState.anchor = undefined;
    }
  } else if (next.size >= MAX_MULTI_SELECTION) {
    multiSelectState.limitReached = true;
    return;
  } else {
    next.add(id);
    multiSelectState.anchor = id;
  }
  multiSelectState.selected = next;
  multiSelectState.limitReached = false;
  // Taking the last row out lets the selection go, as clearing it does.
  if (next.size === 0) multiSelectState.changed = false;
};

// Select every listed row, top first, up to `MAX_MULTI_SELECTION`.
export const selectAllMulti = (ids: readonly string[]): void => {
  endKeyboardRange();
  startIfEmpty();
  const capped = ids.slice(0, MAX_MULTI_SELECTION);
  const limitReached = ids.length > capped.length;
  if (multiSelectState.limitReached !== limitReached) multiSelectState.limitReached = limitReached;
  const current = multiSelectState.selected;
  const allCovered = current.size === capped.length && capped.every((id) => current.has(id));
  const lastId = capped.at(-1);
  if (allCovered) {
    if (multiSelectState.anchor !== lastId) multiSelectState.anchor = lastId;
    return;
  }
  multiSelectState.selected = new Set(capped);
  multiSelectState.anchor = lastId;
};

export const clearMultiSelect = (): void => {
  endKeyboardRange();
  if (multiSelectState.limitReached) multiSelectState.limitReached = false;
  if (multiSelectState.changed) multiSelectState.changed = false;
  if (multiSelectState.selected.size === 0 && multiSelectState.anchor === undefined) return;
  multiSelectState.selected = new Set();
  multiSelectState.anchor = undefined;
};

// Falls back to a single-id toggle when no anchor exists yet so the
// first shift-click after a reset still does something visible.
export const rangeSelectMulti = (orderedIds: readonly string[], targetId: string): void => {
  endKeyboardRange();
  const targetIdx = orderedIds.indexOf(targetId);
  if (targetIdx < 0) return;
  const anchorId = multiSelectState.anchor;
  if (anchorId === undefined) {
    toggleMultiSelect(targetId);
    return;
  }
  const anchorIdx = orderedIds.indexOf(anchorId);
  if (anchorIdx < 0) {
    toggleMultiSelect(targetId);
    return;
  }
  // Fill from the anchor towards the clicked row, so a range cut short by the
  // limit keeps the rows next to the anchor.
  const step = anchorIdx <= targetIdx ? 1 : -1;
  const span: string[] = [];
  for (let i = anchorIdx; i !== targetIdx + step; i += step) {
    const id = orderedIds[i];
    if (id !== undefined) span.push(id);
  }
  const [next, limitReached] = fillUpTo(multiSelectState.selected, span);
  multiSelectState.selected = next;
  multiSelectState.limitReached = limitReached;
};

// Move the keyboard range's moving end one row (`step` 1 = down, -1 = up)
// from the cursor and return the id the cursor should land on. The first press
// anchors the range at the cursor row; pressing back towards the anchor
// shrinks it again. The range only continues while the cursor still sits on
// its moving end — navigating away with a plain arrow and pressing Shift
// again starts a new range there, keeping what was selected so far. At the
// top or bottom of the list the end stays put (no wrap-around, unlike plain
// navigation), so the press only makes sure the edge row is selected.
// An auto-repeated keystroke only continues a live range and never starts
// one: when a refresh ends the range while the key is held, the repeats stop
// rather than silently anchoring a new range that would sweep in the rows
// that just arrived.
export const extendMultiSelect = (
  orderedIds: readonly string[],
  cursorId: string,
  step: 1 | -1,
  repeat = false,
): string | undefined => {
  const cursorIdx = orderedIds.indexOf(cursorId);
  if (cursorIdx < 0) return undefined;
  const continuing =
    keyboardRange !== undefined &&
    keyboardRange.head === cursorId &&
    orderedIds.includes(keyboardRange.anchor);
  if (!continuing && repeat) return undefined;
  startIfEmpty();
  const range =
    continuing && keyboardRange !== undefined
      ? keyboardRange
      : { anchor: cursorId, head: cursorId, baseline: new Set(multiSelectState.selected) };
  const head = orderedIds[cursorIdx + step] ?? cursorId;
  const anchorIdx = orderedIds.indexOf(range.anchor);
  const headIdx = orderedIds.indexOf(head);
  const [start, end] = anchorIdx <= headIdx ? [anchorIdx, headIdx] : [headIdx, anchorIdx];
  const [next, limitReached] = fillUpTo(range.baseline, orderedIds.slice(start, end + 1));
  // A step that would take the selection past the limit is refused, leaving
  // the cursor and the range where they were.
  multiSelectState.limitReached = limitReached;
  if (limitReached) return undefined;
  multiSelectState.selected = next;
  // A following Shift-click extends from the same anchor.
  multiSelectState.anchor = range.anchor;
  keyboardRange = { ...range, head };
  return head;
};

type JoinedRow = { id: string; contentHash?: string };

// Compare the selected rows of the list on screen (`before`) with the ones
// about to replace them, by the body the combined copy would take from each.
// A row it never took has no body to compare, so losing it changes nothing.
// `searchedAnew` marks a list for another query or filter: a row missing there
// was filtered out by the user, not deleted.
export const noteSelectionChanges = (
  before: readonly JoinedRow[],
  after: readonly JoinedRow[],
  searchedAnew: boolean,
): void => {
  if (multiSelectState.selected.size === 0) {
    // The user moved on from a selection that is gone altogether.
    if (searchedAnew) multiSelectState.changed = false;
    return;
  }
  const now = new Map(after.map((row) => [row.id, row]));
  const differs = before.some((row) => {
    if (!multiSelectState.selected.has(row.id)) return false;
    const current = now.get(row.id);
    if (!current && searchedAnew) return false;
    return current?.contentHash !== row.contentHash;
  });
  if (differs) multiSelectState.changed = true;
};

// Whether the selection changed under the user since this was last asked. The
// caller tells them, so the answer is given once.
export const takeSelectionChanged = (): boolean => {
  const { changed } = multiSelectState;
  if (changed) multiSelectState.changed = false;
  return changed;
};

// Drop ids that no longer appear in the result list so the status-bar
// count doesn't lie about phantom selections the user can't see. A new
// result set also ends any keyboard range: rows may have been inserted
// inside it, and continuing would silently pull those new entries in.
export const reconcileMultiSelect = (visibleIds: readonly string[]): void => {
  endKeyboardRange();
  if (multiSelectState.selected.size === 0) return;
  const visible = new Set(visibleIds);
  const next = new Set<string>();
  for (const id of multiSelectState.selected) {
    if (visible.has(id)) next.add(id);
  }
  if (next.size === multiSelectState.selected.size) return;
  multiSelectState.selected = next;
  multiSelectState.limitReached = false;
  if (multiSelectState.anchor !== undefined && !next.has(multiSelectState.anchor)) {
    multiSelectState.anchor = undefined;
  }
};
