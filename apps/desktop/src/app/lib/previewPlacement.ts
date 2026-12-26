// Where the compact layout's preview card goes.
//
// The window is a clear stage around the list (`STAGE_INSETS`; the backend's
// `palette_stage` explains why), so a preview is placed by arithmetic alone:
// the list keeps its place and nothing is resized. Everything here is in CSS
// pixels from the list's top-left corner.

export type PaneSide = 'left' | 'right';
export type Size = { width: number; height: number };
/// Lengths outward from the list's four edges.
export type Edges = { left: number; top: number; right: number; bottom: number };
export type Box = Size & { left: number; top: number };
export type Placement = Box & { side: PaneSide };

/// The list alone matches the window's minimum width (`tauri.conf.json`).
export const COMPACT_LIST_WIDTH = 480;
/// Clear space between the list and the preview.
export const PREVIEW_GAP = 12;
/// The widest a preview gets, and the narrowest that still reads.
export const PREVIEW_MAX_WIDTH = 560;
export const PREVIEW_MIN_WIDTH = 240;
const PREVIEW_MIN_HEIGHT = 96;
// Kept free around a card for its shadow, and between it and the screen's edge.
const SHADOW = 24;
const SCREEN_MARGIN = 8;

/// The same on both sides, so the preview can switch sides without the window
/// moving. Above the list only its shadow fits: the stage must not reach into
/// the menu bar, where macOS would push the window back down.
export const STAGE_INSETS: Edges = {
  left: PREVIEW_GAP + PREVIEW_MAX_WIDTH + SHADOW,
  top: 12,
  right: PREVIEW_GAP + PREVIEW_MAX_WIDTH + SHADOW,
  bottom: 260,
};
export const NO_INSETS: Edges = { left: 0, top: 0, right: 0, bottom: 0 };

// A preview stays on its side while it is this readable there, even where the
// other side would show it at full width.
const KEEP_SIDE_WIDTH = 360;

export type PlacementRequest = {
  size: Size;
  /// The middle of the row the preview belongs to.
  rowCenter: number;
  listHeight: number;
  /// Screen left around the list; negative where the list hangs over an edge.
  room: Edges;
  /// The side it is on already, if it is showing.
  side: PaneSide | undefined;
};

const widthOn = (side: PaneSide, room: Edges): number =>
  Math.min(room[side] - SCREEN_MARGIN, STAGE_INSETS[side] - SHADOW) - PREVIEW_GAP;

/// The widest a preview can be on whichever side has more room.
export const widestPreview = (room: Edges): number =>
  Math.floor(Math.max(widthOn('left', room), widthOn('right', room)));

const chooseSide = (width: number, room: Edges, current: PaneSide | undefined): PaneSide => {
  const right = widthOn('right', room);
  const left = widthOn('left', room);
  if (current !== undefined) {
    const here = current === 'right' ? right : left;
    if (here >= Math.min(width, KEEP_SIDE_WIDTH)) return current;
  }
  if (right >= width) return 'right';
  if (left >= width) return 'left';
  return left > right ? 'left' : 'right';
};

const clamp = (value: number, low: number, high: number): number =>
  Math.max(low, Math.min(value, high));

/// Beside the row, on the right unless only the left has the room, narrowed to
/// what the side offers and moved up or down only as far as the screen asks.
/// `undefined` when neither side can show anything readable.
export const placePreview = ({
  size,
  rowCenter,
  listHeight,
  room,
  side: current,
}: PlacementRequest): Placement | undefined => {
  const side = chooseSide(size.width, room, current);
  const width = Math.floor(Math.min(size.width, widthOn(side, room)));
  const highest = Math.max(0, SCREEN_MARGIN - room.top);
  const lowest = listHeight + Math.min(STAGE_INSETS.bottom - SHADOW, room.bottom - SCREEN_MARGIN);
  const height = Math.floor(Math.min(size.height, lowest - highest));
  if (width < Math.min(size.width, PREVIEW_MIN_WIDTH)) return undefined;
  if (height < Math.min(size.height, PREVIEW_MIN_HEIGHT)) return undefined;
  return {
    side,
    left: side === 'right' ? COMPACT_LIST_WIDTH + PREVIEW_GAP : -PREVIEW_GAP - width,
    top: Math.round(clamp(rowCenter - height / 2, highest, lowest - height)),
    width,
    height,
  };
};

/// The clear strip between the list and a preview, as tall as the two face
/// each other: the pointer crossing it is still on the palette.
export const bridgeBetween = (listHeight: number, preview: Placement): Box | undefined => {
  const top = Math.max(0, preview.top);
  const bottom = Math.min(listHeight, preview.top + preview.height);
  if (bottom <= top) return undefined;
  return {
    left: preview.side === 'right' ? COMPACT_LIST_WIDTH : -PREVIEW_GAP,
    top,
    width: PREVIEW_GAP,
    height: bottom - top,
  };
};
