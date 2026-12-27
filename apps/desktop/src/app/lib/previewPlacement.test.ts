import { describe, expect, it } from 'vitest';

import {
  bridgeBetween,
  COMPACT_LIST_WIDTH,
  type Edges,
  type Placement,
  placePreview,
  PREVIEW_GAP,
  PREVIEW_MAX_WIDTH,
  type PlacementRequest,
  STAGE_INSETS,
} from './previewPlacement';

const WIDE: Edges = { left: 800, top: 200, right: 800, bottom: 200 };
const LIST_HEIGHT = 580;

const place = (over: Partial<PlacementRequest> = {}): ReturnType<typeof placePreview> =>
  placePreview({
    size: { width: 360, height: 200 },
    rowCenter: 300,
    listHeight: LIST_HEIGHT,
    room: WIDE,
    side: undefined,
    ...over,
  });

describe('placePreview', () => {
  it('sits right of the list, level with the middle of the row', () => {
    expect(place()).toEqual({
      side: 'right',
      left: COMPACT_LIST_WIDTH + PREVIEW_GAP,
      top: 200,
      width: 360,
      height: 200,
    });
  });

  it('moves down or up only as far as the ends ask', () => {
    // The first row: no higher than the list, where the window ends.
    expect(place({ rowCenter: 80 })?.top).toBe(0);
    // The last row may hang below the list, but not off the screen.
    expect(place({ rowCenter: 540 })?.top).toBe(440);
    expect(place({ rowCenter: 540, room: { ...WIDE, bottom: 20 } })?.top).toBe(392);
  });

  it('takes the left without room on the right, ending at the gap', () => {
    const placed = place({ room: { ...WIDE, right: 100 } });
    expect(placed?.side).toBe('left');
    expect((placed?.left ?? 0) + (placed?.width ?? 0)).toBe(-PREVIEW_GAP);
  });

  it.each([
    ['top left', { left: 10, top: 0, right: 900, bottom: 400 }, 40, 'right', 8],
    ['top right', { left: 900, top: 0, right: 10, bottom: 400 }, 40, 'left', 8],
    ['bottom left', { left: 10, top: 400, right: 900, bottom: 0 }, 560, 'right', 372],
    ['bottom right', { left: 900, top: 400, right: 10, bottom: 0 }, 560, 'left', 372],
  ])('stays on the screen in its %s corner', (_, room, rowCenter, side, top) => {
    const placed = place({ room, rowCenter });
    expect(placed?.side).toBe(side);
    expect(placed?.top).toBe(top);
  });

  it('narrows to the wider side while that still reads, then gives up', () => {
    expect(place({ room: { ...WIDE, left: 280, right: 320 } })).toMatchObject({
      side: 'right',
      width: 300,
    });
    expect(place({ room: { ...WIDE, left: 330, right: 320 } })).toMatchObject({
      side: 'left',
      width: 310,
    });
    expect(place({ room: { ...WIDE, left: 200, right: 200 } })).toBeUndefined();
    // A small preview needs no more than its own width.
    expect(
      place({ size: { width: 200, height: 100 }, room: { ...WIDE, left: 0, right: 225 } }),
    ).toMatchObject({ width: 200 });
  });

  it('keeps its side while it reads well there', () => {
    const room = { ...WIDE, left: 500, right: 800 };
    expect(place({ room, side: 'left', size: { width: 520, height: 200 } })).toMatchObject({
      side: 'left',
      width: 480,
    });
    // Moved until that side has gone: over to the other, and back again only
    // when that one goes too.
    const moved = place({ room: { ...WIDE, left: 100 }, side: 'left' });
    expect(moved?.side).toBe('right');
    expect(place({ side: moved?.side })?.side).toBe('right');
  });

  it('is cut to a screen shorter than itself', () => {
    const room = { left: 800, top: 10, right: 800, bottom: 10 };
    const placed = place({ size: { width: 360, height: 900 }, listHeight: 300, room });
    expect(placed).toMatchObject({ top: 0, height: 302 });
  });

  it('may be taller than a short list', () => {
    const placed = place({ size: { width: 360, height: 480 }, listHeight: 260, rowCenter: 80 });
    expect(placed).toMatchObject({ top: 0, height: 452 });
  });

  it('never leaves the window', () => {
    const boundless = { left: 9999, top: 9999, right: 9999, bottom: 9999 };
    const size = { width: 5000, height: 5000 };
    const right = place({ size, room: boundless });
    expect(right?.width).toBe(PREVIEW_MAX_WIDTH);
    const edge = (right?.left ?? 0) + (right?.width ?? 0) - COMPACT_LIST_WIDTH;
    expect(edge).toBeLessThan(STAGE_INSETS.right);
    expect((right?.top ?? 0) + (right?.height ?? 0)).toBeLessThan(
      LIST_HEIGHT + STAGE_INSETS.bottom,
    );
    const left = place({ size, room: { ...boundless, right: 0 } });
    expect(-(left?.left ?? 0)).toBeLessThan(STAGE_INSETS.left);
  });

  it('works for a list hanging over an edge of the screen', () => {
    // Dragged half off the right edge, and above the top.
    expect(place({ room: { ...WIDE, right: -240 } })?.side).toBe('left');
    expect(place({ room: { ...WIDE, top: -100 }, rowCenter: 40 })?.top).toBe(108);
  });
});

const at = (top: number, height: number, side: 'left' | 'right' = 'right'): Placement => ({
  side,
  left: side === 'right' ? 492 : -372,
  top,
  width: 360,
  height,
});

describe('bridgeBetween', () => {
  it('spans the gap where the two face each other', () => {
    expect(bridgeBetween(400, at(100, 200))).toEqual({
      left: 480,
      top: 100,
      width: 12,
      height: 200,
    });
    expect(bridgeBetween(400, at(300, 200, 'left'))).toEqual({
      left: -12,
      top: 300,
      width: 12,
      height: 100,
    });
  });

  it('is nothing when they do not', () => {
    expect(bridgeBetween(100, at(120, 200))).toBeUndefined();
  });
});
