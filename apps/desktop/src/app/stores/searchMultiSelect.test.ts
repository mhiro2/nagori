import { beforeEach, describe, expect, it } from 'vitest';

import {
  clearMultiSelect,
  endKeyboardRange,
  extendMultiSelect,
  isMultiSelected,
  MAX_MULTI_SELECTION,
  multiSelectState,
  rangeSelectMulti,
  reconcileMultiSelect,
  selectAllMulti,
  toggleMultiSelect,
} from './searchMultiSelect.svelte';

beforeEach(() => {
  clearMultiSelect();
});

describe('toggleMultiSelect', () => {
  it('adds and then removes an id, leaving the set empty', () => {
    toggleMultiSelect('a');
    expect(isMultiSelected('a')).toBe(true);
    toggleMultiSelect('a');
    expect(isMultiSelected('a')).toBe(false);
    expect(multiSelectState.selected.size).toBe(0);
  });

  it('updates the anchor to the most recently toggled-on id', () => {
    toggleMultiSelect('a');
    toggleMultiSelect('b');
    expect(multiSelectState.anchor).toBe('b');
    // Toggling `b` off clears the anchor it points at.
    toggleMultiSelect('b');
    expect(multiSelectState.anchor).toBeUndefined();
  });
});

describe('a change noted for a selection', () => {
  it('goes with the last row taken out by hand', () => {
    toggleMultiSelect('a');
    toggleMultiSelect('b');
    multiSelectState.changed = true;
    toggleMultiSelect('a');
    expect(multiSelectState.changed).toBe(true);
    toggleMultiSelect('b');
    expect(multiSelectState.changed).toBe(false);
  });
});

describe('rangeSelectMulti', () => {
  it('extends the set from the anchor to the target inclusive, in list order', () => {
    toggleMultiSelect('a'); // anchor = a
    rangeSelectMulti(['a', 'b', 'c', 'd'], 'c');
    expect(isMultiSelected('a')).toBe(true);
    expect(isMultiSelected('b')).toBe(true);
    expect(isMultiSelected('c')).toBe(true);
    expect(isMultiSelected('d')).toBe(false);
  });

  it('falls back to a single toggle when no anchor is set yet', () => {
    rangeSelectMulti(['a', 'b', 'c'], 'b');
    expect(isMultiSelected('b')).toBe(true);
    expect(isMultiSelected('a')).toBe(false);
  });
});

describe('selectAllMulti', () => {
  it('replaces the set with the full list and parks the anchor on the last id', () => {
    toggleMultiSelect('x');
    selectAllMulti(['a', 'b', 'c']);
    expect(multiSelectState.selected.size).toBe(3);
    expect(isMultiSelected('x')).toBe(false);
    expect(multiSelectState.anchor).toBe('c');
  });
});

describe('reconcileMultiSelect', () => {
  it('drops ids that no longer appear in the result list', () => {
    toggleMultiSelect('a');
    toggleMultiSelect('b');
    reconcileMultiSelect(['a']);
    expect(isMultiSelected('a')).toBe(true);
    expect(isMultiSelected('b')).toBe(false);
  });

  it('clears the anchor when the anchor id is no longer visible', () => {
    toggleMultiSelect('a');
    toggleMultiSelect('b'); // anchor = b
    reconcileMultiSelect(['a']);
    expect(multiSelectState.anchor).toBeUndefined();
  });

  it('is a no-op when every selected id is still visible', () => {
    toggleMultiSelect('a');
    toggleMultiSelect('b');
    const before = multiSelectState.selected;
    reconcileMultiSelect(['a', 'b', 'c']);
    expect(multiSelectState.selected).toBe(before);
  });
});

describe('extendMultiSelect', () => {
  const ids = ['a', 'b', 'c', 'd'];
  const selectedIds = (): string[] => ids.filter((id) => isMultiSelected(id));

  it('grows from the cursor and shrinks back when reversed', () => {
    let head = extendMultiSelect(ids, 'b', 1);
    expect(head).toBe('c');
    head = extendMultiSelect(ids, head ?? '', 1);
    expect(head).toBe('d');
    expect(selectedIds()).toEqual(['b', 'c', 'd']);
    head = extendMultiSelect(ids, head ?? '', -1);
    expect(head).toBe('c');
    expect(selectedIds()).toEqual(['b', 'c']);
  });

  it('keeps rows selected before the range started', () => {
    toggleMultiSelect('a');
    let head = extendMultiSelect(ids, 'b', 1);
    head = extendMultiSelect(ids, head ?? '', 1);
    head = extendMultiSelect(ids, head ?? '', -1);
    expect(selectedIds()).toEqual(['a', 'b', 'c']);
  });

  it('keeps a pre-selected row inside the range after shrinking past it', () => {
    toggleMultiSelect('c');
    const head = extendMultiSelect(ids, 'b', 1);
    extendMultiSelect(ids, head ?? '', -1);
    expect(selectedIds()).toEqual(['b', 'c']);
  });

  it('crosses over the anchor when reversed past it', () => {
    let head = extendMultiSelect(ids, 'c', 1);
    head = extendMultiSelect(ids, head ?? '', -1);
    head = extendMultiSelect(ids, head ?? '', -1);
    expect(head).toBe('b');
    expect(selectedIds()).toEqual(['b', 'c']);
  });

  it('stops at the list edges instead of wrapping', () => {
    expect(extendMultiSelect(ids, 'd', 1)).toBe('d');
    expect(selectedIds()).toEqual(['d']);
    clearMultiSelect();
    expect(extendMultiSelect(ids, 'a', -1)).toBe('a');
    expect(selectedIds()).toEqual(['a']);
  });

  it('starts a new range when the cursor moved away from the moving end', () => {
    extendMultiSelect(ids, 'a', 1); // a, b — head b
    // Plain navigation put the cursor on d; the next press anchors there.
    const head = extendMultiSelect(ids, 'd', -1);
    expect(head).toBe('c');
    expect(selectedIds()).toEqual(['a', 'b', 'c', 'd']);
    extendMultiSelect(ids, 'c', 1);
    // Shrinking the new range keeps the earlier one as its baseline.
    expect(selectedIds()).toEqual(['a', 'b', 'd']);
  });

  it('ends the range when a new result set arrives, never pulling new rows in', () => {
    const head = extendMultiSelect(ids, 'b', 1); // b, c — head c
    // A capture lands between b and c.
    const refreshed = ['a', 'b', 'new', 'c', 'd'];
    reconcileMultiSelect(refreshed);
    // Without the reset, shrinking would keep b..new; a fresh range from c
    // going down adds d and leaves `new` out.
    extendMultiSelect(refreshed, head ?? '', 1);
    expect(refreshed.filter((id) => isMultiSelected(id))).toEqual(['b', 'c', 'd']);
  });

  it('never starts a range from an auto-repeated keystroke', () => {
    const head = extendMultiSelect(ids, 'b', 1, true);
    expect(head).toBeUndefined();
    expect(multiSelectState.selected.size).toBe(0);
    // A held key keeps extending a live range…
    const next = extendMultiSelect(ids, extendMultiSelect(ids, 'b', 1) ?? '', 1, true);
    expect(next).toBe('d');
    // …but stops once a refresh ended it.
    reconcileMultiSelect(['x', ...ids]);
    expect(extendMultiSelect(['x', ...ids], 'd', -1, true)).toBeUndefined();
    expect(isMultiSelected('x')).toBe(false);
  });

  it('starts afresh once the range was ended explicitly', () => {
    const head = extendMultiSelect(ids, 'b', 1); // b, c — head c
    endKeyboardRange();
    extendMultiSelect(ids, head ?? '', -1);
    // A new range from c upwards keeps b and c instead of shrinking to b.
    expect(selectedIds()).toEqual(['b', 'c']);
  });

  it('ignores a cursor that is not in the list', () => {
    expect(extendMultiSelect(ids, 'zz', 1)).toBeUndefined();
    expect(multiSelectState.selected.size).toBe(0);
  });

  it('parks the shift-click anchor on the range anchor', () => {
    extendMultiSelect(ids, 'b', 1);
    expect(multiSelectState.anchor).toBe('b');
  });
});

const ids = (count: number): string[] => Array.from({ length: count }, (_, i) => `id-${i}`);

describe('selection limit', () => {
  it('selects only the first rows when all are more than the limit', () => {
    const all = ids(MAX_MULTI_SELECTION + 5);
    selectAllMulti(all);
    expect(multiSelectState.selected.size).toBe(MAX_MULTI_SELECTION);
    expect(isMultiSelected('id-0')).toBe(true);
    expect(isMultiSelected(`id-${MAX_MULTI_SELECTION}`)).toBe(false);
    expect(multiSelectState.limitReached).toBe(true);
  });

  it('refuses a toggle past the limit and clears the note once a row is taken out', () => {
    selectAllMulti(ids(MAX_MULTI_SELECTION));
    expect(multiSelectState.limitReached).toBe(false);
    toggleMultiSelect('extra');
    expect(isMultiSelected('extra')).toBe(false);
    expect(multiSelectState.limitReached).toBe(true);
    toggleMultiSelect('id-0');
    expect(multiSelectState.limitReached).toBe(false);
    expect(multiSelectState.selected.size).toBe(MAX_MULTI_SELECTION - 1);
  });

  it('fills a shift-click range from its anchor up to the limit', () => {
    const all = ids(MAX_MULTI_SELECTION + 10);
    toggleMultiSelect('id-0');
    rangeSelectMulti(all, `id-${MAX_MULTI_SELECTION + 9}`);
    expect(multiSelectState.selected.size).toBe(MAX_MULTI_SELECTION);
    expect(isMultiSelected(`id-${MAX_MULTI_SELECTION - 1}`)).toBe(true);
    expect(isMultiSelected(`id-${MAX_MULTI_SELECTION}`)).toBe(false);
    expect(multiSelectState.limitReached).toBe(true);
  });

  it('stops a keyboard range at the limit and keeps its head', () => {
    const all = ids(MAX_MULTI_SELECTION + 2);
    let head = 'id-0';
    for (let i = 0; i < MAX_MULTI_SELECTION - 1; i += 1) {
      head = extendMultiSelect(all, head, 1) ?? head;
    }
    expect(multiSelectState.selected.size).toBe(MAX_MULTI_SELECTION);
    expect(extendMultiSelect(all, head, 1)).toBeUndefined();
    expect(multiSelectState.limitReached).toBe(true);
    expect(multiSelectState.selected.size).toBe(MAX_MULTI_SELECTION);
    // Shrinking back is always allowed.
    expect(extendMultiSelect(all, head, -1)).toBe(`id-${MAX_MULTI_SELECTION - 2}`);
    expect(multiSelectState.limitReached).toBe(false);
  });

  it('clears the note with the selection', () => {
    selectAllMulti(ids(MAX_MULTI_SELECTION + 1));
    clearMultiSelect();
    expect(multiSelectState.limitReached).toBe(false);
  });
});
