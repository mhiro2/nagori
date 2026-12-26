import { describe, expect, it, vi } from 'vitest';

import { sampleEntryPreview } from '../test-helpers/fixtures';
import type { Size } from './previewPlacement';
import { combinedSizing, fitPicture, measureCard, resolveSize, sizingFor } from './previewSize';
import type { EntryPreviewDto } from './types';

const preview = (over: Partial<EntryPreviewDto> & { lineCount?: number }): EntryPreviewDto => {
  const base = sampleEntryPreview(over);
  return { ...base, metadata: { ...base.metadata, lineCount: over.lineCount ?? 1 } };
};
const text = (previewText: string, lineCount = 1): EntryPreviewDto =>
  preview({ previewText, body: { type: 'text', text: previewText }, lineCount });
const image = (width: number | null, height: number | null): EntryPreviewDto =>
  preview({ body: { type: 'image', mimeType: 'image/png', byteCount: 1, width, height } });

// Content that needs `area` square pixels, at most `line` wide.
const content =
  (line: number, area: number) =>
  (width: number | undefined, maxWidth: number): Size => {
    const used = width ?? Math.min(line, maxWidth);
    return { width: used, height: Math.ceil(area / Math.min(used, line)) };
  };
const TEXT = sizingFor(text('hello'));

describe('resolveSize', () => {
  it('keeps a short text small and rounds up to a step', () => {
    expect(resolveSize(TEXT, 560, undefined, content(130, 130 * 90))).toEqual({
      width: 240,
      height: 100,
    });
    expect(resolveSize(TEXT, 560, undefined, content(301, 301 * 121))).toMatchObject({
      width: 320,
      height: 140,
    });
  });

  it('widens a text that would get tall, and scrolls past its tallest', () => {
    const long = resolveSize(TEXT, 560, undefined, content(5000, 380 * 340));
    expect(long).toEqual({ width: 440, height: 300 });
    expect(resolveSize(TEXT, 560, undefined, content(5000, 440 * 9000)).height).toBe(480);
  });

  it('stays within the room it has', () => {
    const size = resolveSize(TEXT, 300, undefined, content(5000, 300 * 400));
    expect(size).toEqual({ width: 300, height: 400 });
    expect(resolveSize(TEXT, 200, undefined, content(100, 100 * 90)).width).toBe(200);
  });

  it('does not twitch between similar entries', () => {
    const current = { width: 320, height: 180 };
    // A little smaller: as it is. Much smaller, or larger: its own size.
    expect(resolveSize(TEXT, 560, current, content(290, 290 * 150))).toEqual(current);
    expect(resolveSize(TEXT, 560, current, content(100, 100 * 80))).toEqual({
      width: 240,
      height: 100,
    });
    expect(resolveSize(TEXT, 560, current, content(350, 350 * 230))).toEqual({
      width: 360,
      height: 240,
    });
    // Never kept wider than the kind allows.
    expect(resolveSize(TEXT, 560, { width: 400, height: 100 }, content(370, 1)).width).toBe(380);
  });

  it('does not lay out content certain to fill the card', () => {
    const probe = vi.fn();
    for (const [sizing, size] of [
      [sizingFor(text('a'.repeat(5000))), { width: 440, height: 480 }],
      [sizingFor(text('a', 200)), { width: 440, height: 480 }],
      [combinedSizing('a\n'.repeat(200)), { width: 440, height: 480 }],
    ] as const) {
      expect(resolveSize(sizing, 560, undefined, probe)).toEqual(size);
    }
    expect(probe).not.toHaveBeenCalled();
  });
});

describe('sizingFor', () => {
  it('gives each kind its own bounds', () => {
    const code = preview({ body: { type: 'code', text: 'x', language: 'rust' } });
    expect(sizingFor(code)).toMatchObject({ minWidth: 360, maxWidth: 560, maxHeight: 520 });
    const url = preview({ body: { type: 'url', url: 'https://example.com' } });
    expect(sizingFor(url)).toMatchObject({ minWidth: 280, maxWidth: 400 });
    const files = preview({ body: { type: 'fileList', entries: [], total: 0 } });
    expect(sizingFor(files)).toMatchObject({ minWidth: 280, maxWidth: 360 });
    expect(combinedSizing(undefined)).toMatchObject({ minWidth: 320, maxWidth: 440 });
    // Its dialog has to fit whatever the entry is.
    expect(sizingFor(url, true).minHeight).toBeGreaterThan(300);
  });

  it('knows a picture’s place before it is decoded', () => {
    expect(sizingFor(image(1920, 1080)).image).toEqual({ width: 496, height: 279 });
    expect(sizingFor(image(null, null)).image).toBeUndefined();
  });
});

describe('fitPicture', () => {
  it.each([
    ['wide', 4000, 1000, 496, 124],
    ['tall', 1000, 4000, 98, 390],
    ['square', 2000, 2000, 390, 390],
    ['small', 64, 48, 64, 48],
    ['a sliver', 20000, 10, 496, 1],
  ])('shows a %s picture whole and never enlarged', (_, width, height, w, h) => {
    expect(fitPicture({ width, height })).toEqual({ width: w, height: h });
  });
});

describe('measureCard', () => {
  it('leaves the card, and where it was scrolled to, as it found it', () => {
    const card = document.createElement('div');
    card.innerHTML = '<div class="body-wrap"></div>';
    card.style.cssText = 'width: 300px; height: 200px';
    const body = card.firstElementChild!;
    body.scrollTop = 40;
    const seen: string[] = [];
    vi.spyOn(card, 'getBoundingClientRect').mockImplementation(() => {
      seen.push(`${card.style.width}/${card.style.height}/${card.className}`);
      body.scrollTop = 0;
      return { width: 250.2, height: 130.4 } as DOMRect;
    });
    expect(measureCard(card, TEXT, 560, undefined)).toEqual({ width: 280, height: 140 });
    expect(seen).toEqual(['max-content/max-content/measuring', '280px/max-content/measuring']);
    expect(card.style.cssText).toBe('width: 300px; height: 200px;');
    expect(card.classList.contains('measuring')).toBe(false);
    expect(body.scrollTop).toBe(40);
  });
});
