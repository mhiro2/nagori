import { describe, expect, it } from 'vitest';

import { ROW_HEIGHT_PX, rowSlots, rowWindow } from './listWindow';

const VIEWPORT = 12 * ROW_HEIGHT_PX;

describe('rowWindow', () => {
  it('covers the viewport wherever the list is scrolled to', () => {
    const count = 5000;
    for (let top = 0; top <= (count - 12) * ROW_HEIGHT_PX; top += 1370) {
      const { first, end } = rowWindow(top, VIEWPORT, count);
      expect(first).toBeLessThanOrEqual(Math.floor(top / ROW_HEIGHT_PX));
      expect(end).toBeGreaterThanOrEqual(Math.ceil((top + VIEWPORT) / ROW_HEIGHT_PX));
      expect(end - first).toBeLessThan(100);
    }
  });

  it('renders a short list whole', () => {
    expect(rowWindow(0, VIEWPORT, 50)).toEqual({ first: 0, end: 50 });
  });

  it('stays put while scrolling within a step', () => {
    const at = rowWindow(4000, VIEWPORT, 1000);
    expect(rowWindow(4000 + ROW_HEIGHT_PX, VIEWPORT, 1000)).toEqual(at);
  });

  it('shows the last rows when the list shrinks below the scroll offset', () => {
    const { first, end } = rowWindow(4000 * ROW_HEIGHT_PX, VIEWPORT, 80);
    expect(end).toBe(80);
    expect(first).toBeLessThan(80 - 12);
  });
});

describe('rowSlots', () => {
  it('accounts for every row left out', () => {
    const { slots, tail } = rowSlots({ first: 100, end: 103 }, 1000, [3, 101, 500, -1, 1000]);
    expect(slots).toEqual([
      { index: 3, gap: 3 },
      { index: 100, gap: 96 },
      { index: 101, gap: 0 },
      { index: 102, gap: 0 },
      { index: 500, gap: 397 },
    ]);
    expect(tail).toBe(499);
    const total = slots.reduce((sum, slot) => sum + slot.gap + 1, tail);
    expect(total).toBe(1000);
  });

  it('has nothing to render for an empty list', () => {
    expect(rowSlots({ first: 0, end: 0 }, 0, [0])).toEqual({ slots: [], tail: 0 });
  });
});
