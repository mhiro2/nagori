// Which rows of a long list to keep in the DOM.
//
// Every palette row has the same height, so the rows near the viewport follow
// from the scroll offset alone and the rest can be plain space. Rendering all
// of them costs seconds once a few thousand are loaded.

/// Height of one palette row, in CSS pixels.
export const ROW_HEIGHT_PX = 40;

// Rows kept past either edge of the viewport. Wide enough that a fast scroll
// rarely outruns it, and that the headings around the rows, which the offset
// arithmetic ignores, never matter.
const OVERSCAN_ROWS = 24;

// The window moves this many rows at a time, so scrolling by a row or two
// renders nothing.
const WINDOW_STEP = 8;

export type RowWindow = { first: number; end: number };

export const rowWindow = (scrollTop: number, viewportHeight: number, count: number): RowWindow => {
  const size = Math.ceil(viewportHeight / ROW_HEIGHT_PX) + 2 * OVERSCAN_ROWS;
  const wanted = Math.floor(scrollTop / ROW_HEIGHT_PX) - OVERSCAN_ROWS;
  // A list that just got shorter keeps its last rows until the browser has
  // clamped the scroll offset.
  const first = Math.max(0, Math.min(wanted, count - size));
  const stepped = first - (first % WINDOW_STEP);
  return { first: stepped, end: Math.min(count, stepped + size + WINDOW_STEP) };
};

export type RowSlot = {
  index: number;
  /// Rows left out between the previous slot and this one.
  gap: number;
};

/// The rows to render, in order: those of `window` plus the `kept` ones, which
/// must exist wherever the list is scrolled to. `tail` counts the rows left out
/// after the last slot.
export const rowSlots = (
  { first, end }: RowWindow,
  count: number,
  kept: readonly number[],
): { slots: RowSlot[]; tail: number } => {
  const outside = kept.filter((i) => i >= 0 && i < count && (i < first || i >= end));
  const indices = new Set(outside);
  for (let i = first; i < end; i += 1) indices.add(i);
  let next = 0;
  const slots = [...indices]
    .toSorted((a, b) => a - b)
    .map((index) => {
      const gap = index - next;
      next = index + 1;
      return { index, gap };
    });
  return { slots, tail: count - next };
};
