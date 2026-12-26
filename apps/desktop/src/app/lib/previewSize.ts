// How large the compact layout's preview card is for what it shows.
//
// The content decides within the bounds of its kind (`sizingFor`), and what it
// needs is read off the card itself, laid out once out of sight
// (`measureCard`): wrapping, scripts, emoji and the header, notes and footer
// around the body all count without being estimated. All in CSS pixels.

import type { Size } from './previewPlacement';
import type { EntryPreviewDto } from './types';

export type Sizing = {
  minWidth: number;
  maxWidth: number;
  minHeight: number;
  maxHeight: number;
  /// A card taller than `above` at its widest is given this width instead.
  long?: { above: number; width: number };
  /// The content is certain to fill the largest card, and large enough that
  /// laying it out to find that out would be felt: it is not measured.
  full?: boolean;
  /// What the picture is drawn at, known before it is decoded.
  image?: Size;
};

const TEXT: Sizing = {
  minWidth: 240,
  maxWidth: 380,
  minHeight: 100,
  maxHeight: 480,
  long: { above: 300, width: 440 },
};
const CODE: Sizing = { minWidth: 360, maxWidth: 560, minHeight: 100, maxHeight: 520 };
const URL: Sizing = { minWidth: 280, maxWidth: 400, minHeight: 100, maxHeight: 480 };
const FILES: Sizing = { minWidth: 280, maxWidth: 360, minHeight: 100, maxHeight: 480 };
const COMBINED: Sizing = { minWidth: 320, maxWidth: 440, minHeight: 160, maxHeight: 480 };
const IMAGE: Sizing = { minWidth: 240, maxWidth: 520, minHeight: 160, maxHeight: 520 };
/// The open-URL dialog covers the card, so it has to fit in it.
const URL_CONFIRM: Sizing = { minWidth: 400, maxWidth: 400, minHeight: 320, maxHeight: 480 };

// Any text this long fills the largest card, whatever it is made of.
const FULL_CHARS = 4000;
const FULL_LINES = 80;
// The largest picture an `IMAGE` card has room for beside its header, footer
// and padding.
const PICTURE_MAX: Size = { width: 496, height: 390 };

const filling = (sizing: Sizing, text: string, lines: number): Sizing =>
  text.length > FULL_CHARS || lines > FULL_LINES ? { ...sizing, full: true } : sizing;

/// The picture whole, in its own proportions, never enlarged.
export const fitPicture = (picture: Size, bounds: Size = PICTURE_MAX): Size => {
  const scale = Math.min(1, bounds.width / picture.width, bounds.height / picture.height);
  return {
    width: Math.max(1, Math.round(picture.width * scale)),
    height: Math.max(1, Math.round(picture.height * scale)),
  };
};

export const combinedSizing = (text: string | undefined): Sizing =>
  text === undefined ? COMBINED : filling(COMBINED, text, text.split('\n', FULL_LINES + 1).length);

export const sizingFor = (preview: EntryPreviewDto | undefined, urlConfirm = false): Sizing => {
  if (urlConfirm) return URL_CONFIRM;
  const body = preview?.body;
  switch (body?.type) {
    case 'code':
      return filling(CODE, preview!.previewText, preview!.metadata.lineCount);
    case 'url':
      return URL;
    case 'fileList':
      return FILES;
    case 'image': {
      const { width, height } = body;
      return width && height ? { ...IMAGE, image: fitPicture({ width, height }) } : IMAGE;
    }
    default:
      return preview ? filling(TEXT, preview.previewText, preview.metadata.lineCount) : TEXT;
  }
};

// Sizes go up in steps, and a card stays as it is while its content still fits
// without leaving more than this much of it empty: looking through similar
// entries must not make it twitch.
const WIDTH_STEP = 40;
const HEIGHT_STEP = 20;
const SLACK = 40;

const stepped = (length: number, step: number, low: number, high: number): number =>
  Math.min(high, Math.max(low, Math.ceil(length / step) * step));
const steady = (next: number, current: number | undefined, high: number): number =>
  current !== undefined && current <= high && current >= next && current - next <= SLACK
    ? current
    : next;

/// Reads the card at a given width, or at the width its content asks for.
export type Probe = (width: number | undefined, maxWidth: number) => Size;

/// The size for the content behind `probe`, no wider than `available`.
export const resolveSize = (
  sizing: Sizing,
  available: number,
  current: Size | undefined,
  probe: Probe,
): Size => {
  const maxWidth = Math.min(sizing.maxWidth, available);
  const longWidth = Math.min(sizing.long?.width ?? maxWidth, available);
  if (sizing.full) return { width: longWidth, height: sizing.maxHeight };
  const minWidth = Math.min(sizing.minWidth, maxWidth);
  const natural = probe(undefined, maxWidth).width;
  let width = steady(stepped(natural, WIDTH_STEP, minWidth, maxWidth), current?.width, maxWidth);
  let needed = probe(width, width).height;
  if (sizing.long && needed > sizing.long.above && longWidth > width) {
    width = longWidth;
    needed = probe(width, width).height;
  }
  const height = stepped(needed, HEIGHT_STEP, sizing.minHeight, sizing.maxHeight);
  return { width, height: steady(height, current?.height, sizing.maxHeight) };
};

/// `resolveSize` for a card on the page. Its style is put back afterwards, all
/// within one turn, so no step of it is ever painted; a body scrolled or
/// marked in keeps its place.
export const measureCard = (
  card: HTMLElement,
  sizing: Sizing,
  available: number,
  current: Size | undefined,
): Size => {
  if (sizing.full) return resolveSize(sizing, available, current, () => ({ width: 0, height: 0 }));
  const { width, height, maxWidth } = card.style;
  const scrolled = [...card.querySelectorAll('.body-wrap, pre.body')].map(
    (element) => [element, element.scrollTop] as const,
  );
  card.classList.add('measuring');
  card.style.height = 'max-content';
  const size = resolveSize(sizing, available, current, (asked, widest) => {
    card.style.width = asked === undefined ? 'max-content' : `${asked}px`;
    card.style.maxWidth = `${widest}px`;
    const box = card.getBoundingClientRect();
    return { width: Math.ceil(box.width), height: Math.ceil(box.height) };
  });
  card.classList.remove('measuring');
  Object.assign(card.style, { width, height, maxWidth });
  for (const [element, top] of scrolled) element.scrollTop = top;
  return size;
};
