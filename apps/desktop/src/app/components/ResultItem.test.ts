import { cleanup, fireEvent, render } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';

import type { SearchResultDto } from '../lib/types';
import { sampleSearchResult } from '../test-helpers/fixtures';
import ResultItem from './ResultItem.svelte';
import ResultList from './ResultList.svelte';

const sample = (overrides: Partial<SearchResultDto> = {}): SearchResultDto =>
  sampleSearchResult({ id: 'id-1', preview: 'value', rankReasons: [], ...overrides });

afterEach(cleanup);

// The glyph the leading column falls back to when there is no picture.
const iconOf = (container: HTMLElement): string | null | undefined =>
  container.querySelector('[data-testid="row-kind-icon"]')?.getAttribute('data-icon');

describe('ResultItem', () => {
  it('leads a named row with its name and marks a name match', () => {
    const { getByTestId, container } = render(ResultItem, {
      props: {
        item: sample({ label: 'PR review request', preview: 'Could you review #123?' }),
        index: 0,
        selected: false,
        query: 'review',
        onSelect: vi.fn(),
        onConfirm: vi.fn(),
      },
    });
    const label = getByTestId('entry-label');
    expect(label.textContent).toBe('PR review request');
    expect(label.querySelector('mark')?.textContent).toBe('review');
    expect(container.querySelector('.preview')?.textContent).toBe('Could you review #123?');
  });

  it('shows the matched passage of the recognized text in an image row', () => {
    const props = {
      index: 0,
      selected: false,
      query: 'refused',
      onSelect: vi.fn(),
      onConfirm: vi.fn(),
    };
    const { getByTestId, queryByTestId, rerender } = render(ResultItem, {
      props: {
        ...props,
        item: sample({
          kind: 'image',
          imageWidth: 800,
          imageHeight: 600,
          preview: '…error: connection refused',
        }),
      },
    });
    const excerpt = getByTestId('image-text-excerpt');
    expect(excerpt.textContent).toBe('…error: connection refused');
    expect(excerpt.querySelector('mark')?.textContent).toBe('refused');
    void rerender({
      ...props,
      item: sample({ kind: 'image', imageWidth: 800, imageHeight: 600, preview: '' }),
    });
    expect(queryByTestId('image-text-excerpt')).toBeNull();
  });

  it('shows no name slot for an unnamed row', () => {
    const { queryByTestId } = render(ResultItem, {
      props: { item: sample(), index: 0, selected: false, onSelect: vi.fn(), onConfirm: vi.fn() },
    });
    expect(queryByTestId('entry-label')).toBeNull();
  });

  it('selects the row when keyboard focus enters it', () => {
    const onSelect = vi.fn();
    const { getByRole } = render(ResultItem, {
      props: { item: sample(), index: 3, selected: false, onSelect, onConfirm: vi.fn() },
    });
    getByRole('option').focus();
    expect(onSelect).toHaveBeenCalledWith(3);
  });

  it('moves list focus with the selection without focusing the old row again', async () => {
    const items = [sample({ id: 'a' }), sample({ id: 'b' })];
    const onSelect = vi.fn();
    const props = { items, selectedIndex: 0, onSelect, onConfirm: vi.fn() };
    const { getAllByRole, rerender } = render(ResultList, { props });
    const rows = getAllByRole('option');
    rows[0]!.focus();
    onSelect.mockClear();
    await rerender({ ...props, selectedIndex: 1 });
    expect(document.activeElement).toBe(rows[1]);
    expect(onSelect).toHaveBeenCalledExactlyOnceWith(1);
  });

  it('keeps selection changes from stealing focus outside the results', async () => {
    const onConfirm = vi.fn();
    const onSelect = vi.fn();
    const props = { item: sample(), index: 0, selected: false, onSelect, onConfirm };
    const { rerender } = render(ResultItem, { props });
    const before = document.activeElement;
    await rerender({ ...props, selected: true });
    expect(document.activeElement).toBe(before);
    expect(onSelect).not.toHaveBeenCalled();
  });

  it('disables result and pin activation while actions own the list', () => {
    const { getByRole, container } = render(ResultItem, {
      props: {
        item: sample(),
        index: 0,
        selected: true,
        locked: true,
        onSelect: vi.fn(),
        onConfirm: vi.fn(),
      },
    });
    expect((getByRole('option') as HTMLButtonElement).disabled).toBe(true);
    expect((container.querySelector('.pin-toggle') as HTMLButtonElement).disabled).toBe(true);
    expect((container.querySelector('.multi-toggle') as HTMLButtonElement).disabled).toBe(true);
    getByRole('option').focus();
    expect(document.activeElement).not.toBe(getByRole('option'));
  });

  it('forwards onConfirm with the row index when clicked', async () => {
    const onConfirm = vi.fn();
    const { getByRole } = render(ResultItem, {
      props: {
        item: sample({ id: 'a', preview: 'first' }),
        index: 7,
        selected: false,
        onSelect: () => {},
        onConfirm,
      },
    });
    await fireEvent.click(getByRole('option'));
    expect(onConfirm).toHaveBeenCalledTimes(1);
    expect(onConfirm.mock.calls[0]?.[0]).toBe(7);
    // Modifier-aware multi-select uses the second argument; just verify
    // the click forwards a MouseEvent so Palette can read metaKey/shiftKey.
    expect(onConfirm.mock.calls[0]?.[1]).toBeInstanceOf(MouseEvent);
  });

  it('calls onSelect on mouse-enter so the row tracks the cursor', async () => {
    const onSelect = vi.fn();
    const { getByRole } = render(ResultItem, {
      props: {
        item: sample({ id: 'a' }),
        index: 3,
        selected: false,
        onSelect,
        onConfirm: () => {},
      },
    });
    await fireEvent.mouseMove(getByRole('option'));
    expect(onSelect).toHaveBeenCalledWith(3);
  });

  it('also selects the row when the cursor enters the pin column', async () => {
    // The pin button is a sibling of the row button, so without its own
    // mouse-move handler, hovering the pin column would not select the row — leaving
    // the pin reveal keyed off a different (or no) selected row.
    const onSelect = vi.fn();
    const { container } = render(ResultItem, {
      props: {
        item: sample({ id: 'a' }),
        index: 6,
        selected: false,
        onSelect,
        onConfirm: () => {},
      },
    });
    const toggle = container.querySelector('.pin-toggle');
    expect(toggle).toBeTruthy();
    await fireEvent.mouseMove(toggle as Element);
    expect(onSelect).toHaveBeenCalledWith(6);
  });

  it('renders a domain + path split for url-kind entries', () => {
    const { getByText, container } = render(ResultItem, {
      props: {
        item: sample({
          kind: 'url',
          preview: 'https://example.com/foo/bar?q=1',
        }),
        index: 0,
        selected: false,
        onSelect: () => {},
        onConfirm: () => {},
      },
    });
    expect(getByText('example.com')).toBeTruthy();
    // Path + query are concatenated into a single span.
    expect(container.querySelector('.preview.url .path')?.textContent).toBe('/foo/bar?q=1');
  });

  it('falls back to the plain preview when the url is unparseable', () => {
    const { container } = render(ResultItem, {
      props: {
        item: sample({ kind: 'url', preview: 'not-a-url' }),
        index: 0,
        selected: false,
        onSelect: () => {},
        onConfirm: () => {},
      },
    });
    expect(container.querySelector('.preview.url')).toBeNull();
    expect(container.querySelector('.preview')?.textContent).toContain('not-a-url');
  });

  it('emits a code-language badge when the body looks like JSON', () => {
    const { getByText } = render(ResultItem, {
      props: {
        item: sample({ kind: 'code', preview: '{"hello": "world"}' }),
        index: 0,
        selected: false,
        onSelect: () => {},
        onConfirm: () => {},
      },
    });
    expect(getByText('JSON')).toBeTruthy();
  });

  it('prefers the backend-detected language for the code badge', () => {
    // When the daemon ships a canonical `language`, the badge uses it rather
    // than re-sniffing the preview text (here the preview would not sniff SQL).
    const { getByText } = render(ResultItem, {
      props: {
        item: sample({ kind: 'code', preview: 'value', language: 'sql' }),
        index: 0,
        selected: false,
        onSelect: () => {},
        onConfirm: () => {},
      },
    });
    expect(getByText('SQL')).toBeTruthy();
  });

  it('keeps a service name off the row, leaving the host and path', () => {
    const { container } = render(ResultItem, {
      props: {
        item: sample({ kind: 'url', preview: 'https://www.youtube.com/watch?v=abc' }),
        index: 0,
        selected: false,
        onSelect: () => {},
        onConfirm: () => {},
      },
    });
    expect(container.querySelector('[data-testid="url-brand"]')).toBeNull();
    expect(container.querySelector('.preview.url')?.textContent).toBe(
      'www.youtube.com/watch?v=abc',
    );
    expect(
      container.querySelector('[data-testid="row-kind-icon"]')?.getAttribute('data-icon'),
    ).toBe('link');
  });

  it('keeps a code row to its first line with text', () => {
    const { container } = render(ResultItem, {
      props: {
        item: sample({ kind: 'code', language: 'rust', preview: '\nfn main() {\n    run();\n}' }),
        index: 0,
        selected: false,
        compact: true,
        onSelect: () => {},
        onConfirm: () => {},
      },
    });
    expect(container.querySelector('.preview.code code')?.textContent).toBe('fn main() {');
    // The preview pane names the language, so the compact row leaves it out.
    expect(container.querySelector('.lang-badge')).toBeNull();
  });

  it('paints a swatch for a lone hex colour, but not for a masked row', () => {
    const { getByTestId, unmount } = render(ResultItem, {
      props: {
        item: sample({ preview: '#91b4df' }),
        index: 0,
        selected: false,
        onSelect: () => {},
        onConfirm: () => {},
      },
    });
    expect(getByTestId('row-swatch').style.backgroundColor).toBe('rgb(145, 180, 223)');
    unmount();
    const { container } = render(ResultItem, {
      props: {
        item: sample({ preview: '#91b4df', sensitivity: 'Secret' }),
        index: 0,
        selected: false,
        onSelect: () => {},
        onConfirm: () => {},
      },
    });
    expect(container.querySelector('[data-testid="row-swatch"]')).toBeNull();
  });

  it('marks a pinned row once, with its pin toggle after the time', () => {
    const { getByTestId, container } = render(ResultItem, {
      props: {
        item: sample({ pinned: true, label: 'Release steps' }),
        index: 0,
        selected: false,
        onSelect: () => {},
        onConfirm: () => {},
      },
    });
    const mark = getByTestId('row-pinned');
    expect(mark.classList.contains('pin-toggle')).toBe(true);
    expect(mark.getAttribute('aria-pressed')).toBe('true');
    expect(container.querySelectorAll('[data-testid="row-pinned"]')).toHaveLength(1);
    // The pin follows the time column at the end of the row.
    const time = container.querySelector('.time') as Node;
    expect(time.compareDocumentPosition(mark) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it('shows dimensions, size, and a screenshot badge for image rows', () => {
    const { getByTestId, getByText } = render(ResultItem, {
      props: {
        item: sample({
          kind: 'image',
          preview: '',
          imageWidth: 1920,
          imageHeight: 1080,
          sourceAppName: 'CleanShot X',
          representationSummary: [{ mimeType: 'image/png', role: 'primary', byteCount: 2_400_000 }],
        }),
        index: 0,
        selected: false,
        onSelect: () => {},
        onConfirm: () => {},
      },
    });
    expect(getByTestId('image-dims').textContent).toBe('1920×1080');
    expect(getByText('2.3 MB')).toBeTruthy();
    // Screenshot badge uses the localized label (English default in tests).
    expect(getByText('Screenshot')).toBeTruthy();
  });

  it('never shows a raw representation badge on the row, even with multiple formats', () => {
    // The row no longer dumps the MIME list ("HTML + Plain" / "PNG + Plain");
    // the kind badge already names the primary, and the extra formats fold into
    // the preview pane's Details as user-facing categories.
    for (const kind of ['text', 'image', 'fileList'] as const) {
      const { container, unmount } = render(ResultItem, {
        props: {
          item: sample({
            kind,
            representationSummary: [
              { mimeType: 'text/html', role: 'primary', byteCount: 40 },
              { mimeType: 'image/png', role: 'alternative', byteCount: 2000 },
              { mimeType: 'text/plain', role: 'plainFallback', byteCount: 20 },
            ],
          }),
          index: 0,
          selected: false,
          onSelect: () => {},
          onConfirm: () => {},
        },
      });
      expect(container.querySelector('.rep-badge')).toBeNull();
      unmount();
    }
  });

  it('degrades gracefully for image rows without dimensions', () => {
    const { container } = render(ResultItem, {
      props: {
        item: sample({
          kind: 'image',
          preview: '',
          sourceAppName: 'Safari',
          representationSummary: [{ mimeType: 'image/png', role: 'primary', byteCount: 512 }],
        }),
        index: 0,
        selected: false,
        onSelect: () => {},
        onConfirm: () => {},
      },
    });
    // No dimensions probed, not a screenshot source — only the size shows.
    expect(container.querySelector('[data-testid="image-dims"]')).toBeNull();
    expect(container.textContent).toContain('512 B');
  });

  it('annotates Secret sensitivity in the meta strip with its consequence', () => {
    const { getByText } = render(ResultItem, {
      props: {
        item: sample({ sensitivity: 'Secret' }),
        index: 0,
        selected: false,
        onSelect: () => {},
        onConfirm: () => {},
      },
    });
    expect(getByText('Masked').getAttribute('title')).toBe(
      'Contains a secret: the preview masks it, and deleting the item erases it right away.',
    );
  });

  it('shows the strongest match reason as a chip for query-driven rows', () => {
    const { container } = render(ResultItem, {
      props: {
        item: sample({ rankReasons: ['SubstringMatch', 'PrefixMatch', 'ExactMatch'] }),
        index: 0,
        selected: false,
        onSelect: () => {},
        onConfirm: () => {},
      },
    });
    const chip = container.querySelector('.rank-chip');
    expect(chip?.textContent?.trim()).toBe('Exact');
    expect(chip?.getAttribute('data-reason')).toBe('ExactMatch');
  });

  it('omits the reason chip for recent-listing rows (boost-only reasons)', () => {
    const { container } = render(ResultItem, {
      props: {
        item: sample({ rankReasons: ['Recent'] }),
        index: 0,
        selected: false,
        onSelect: () => {},
        onConfirm: () => {},
      },
    });
    expect(container.querySelector('.rank-chip')).toBeNull();
  });

  it('marks the pin toggle active and pressed for pinned entries', () => {
    const { container } = render(ResultItem, {
      props: {
        item: sample({ pinned: true }),
        index: 0,
        selected: false,
        onSelect: () => {},
        onConfirm: () => {},
      },
    });
    const toggle = container.querySelector('.pin-toggle');
    expect(toggle?.classList.contains('active')).toBe(true);
    expect(toggle?.getAttribute('aria-pressed')).toBe('true');
  });

  it('forwards onTogglePin with the row index without confirming the row', async () => {
    const onTogglePin = vi.fn();
    const onConfirm = vi.fn();
    const { container } = render(ResultItem, {
      props: {
        item: sample(),
        index: 4,
        selected: true,
        onSelect: () => {},
        onConfirm,
        onTogglePin,
      },
    });
    const toggle = container.querySelector('.pin-toggle');
    expect(toggle).toBeTruthy();
    await fireEvent.click(toggle as Element);
    expect(onTogglePin).toHaveBeenCalledWith(4);
    // The pin button is a sibling of the row button, so toggling pin must not
    // also fire the row's paste/confirm path.
    expect(onConfirm).not.toHaveBeenCalled();
  });

  it('applies the .locked class for reference mode', () => {
    // The action inspector is open: the row carries `locked` so the recede/lift
    // styling applies. Whether hover actually re-selects is the palette's call,
    // not the row's — see the `onSelect` test below.
    const { getByRole } = render(ResultItem, {
      props: {
        item: sample(),
        index: 0,
        selected: true,
        locked: true,
        onSelect: () => {},
        onConfirm: () => {},
      },
    });
    expect(getByRole('option').closest('.result-row')?.classList.contains('locked')).toBe(true);
  });

  it('still forwards onSelect on mouse-enter while locked (the palette owns the gate)', async () => {
    const onSelect = vi.fn();
    const { getByRole } = render(ResultItem, {
      props: {
        item: sample(),
        index: 2,
        selected: false,
        locked: true,
        onSelect,
        onConfirm: () => {},
      },
    });
    await fireEvent.mouseMove(getByRole('option'));
    expect(onSelect).toHaveBeenCalledWith(2);
  });

  it('marks the query match inside the row preview', () => {
    const { container } = render(ResultItem, {
      props: {
        item: sample({ preview: 'the needle in the haystack' }),
        index: 0,
        selected: false,
        query: 'needle',
        onSelect: () => {},
        onConfirm: () => {},
      },
    });
    const marks = container.querySelectorAll('.preview mark.match');
    expect(marks).toHaveLength(1);
    expect(marks[0]?.textContent).toBe('needle');
  });

  it('highlights the host and path of a url row', () => {
    const { container } = render(ResultItem, {
      props: {
        item: sample({ kind: 'url', preview: 'https://example.com/docs/needle' }),
        index: 0,
        selected: false,
        query: 'example needle',
        onSelect: () => {},
        onConfirm: () => {},
      },
    });
    expect(container.querySelector('.preview.url .domain mark.match')?.textContent).toBe('example');
    expect(container.querySelector('.preview.url .path mark.match')?.textContent).toBe('needle');
  });

  it('renders no marks when there is no query', () => {
    const { container } = render(ResultItem, {
      props: {
        item: sample({ preview: 'plain recent row' }),
        index: 0,
        selected: false,
        onSelect: () => {},
        onConfirm: () => {},
      },
    });
    expect(container.querySelector('mark.match')).toBeNull();
  });

  it('applies the .selected class when selected is true', () => {
    const { getByRole } = render(ResultItem, {
      props: {
        item: sample(),
        index: 0,
        selected: true,
        onSelect: () => {},
        onConfirm: () => {},
      },
    });
    expect(getByRole('option').classList.contains('selected')).toBe(true);
  });

  it('renders a single file basename-first with a file icon and location', () => {
    const { container } = render(ResultItem, {
      props: {
        item: sample({
          kind: 'fileList',
          preview: '/Users/example/Acme/Reports/quarterly-report.pptx',
          fileSummary: {
            total: 1,
            representativeNames: ['quarterly-report.pptx'],
            commonParentDisplay: 'Acme/Reports',
          },
        }),
        index: 0,
        selected: false,
        onSelect: () => {},
        onConfirm: () => {},
      },
    });
    expect(iconOf(container)).toBe('file');
    expect(container.querySelector('.preview.file .names')?.textContent).toBe(
      'quarterly-report.pptx',
    );
    expect(container.querySelector('.preview.file .context')?.textContent).toBe('Acme/Reports');
  });

  it('omits the location when the file has no folder to show', () => {
    const { container } = render(ResultItem, {
      props: {
        item: sample({
          kind: 'fileList',
          preview: '/tmp/archive.weirdext',
          fileSummary: { total: 1, representativeNames: ['archive.weirdext'] },
        }),
        index: 0,
        selected: false,
        onSelect: () => {},
        onConfirm: () => {},
      },
    });
    expect(iconOf(container)).toBe('file');
    expect(container.querySelector('.preview.file .context')).toBeNull();
  });

  it('summarizes multiple files with a stacked icon, +N, and a common parent', () => {
    const { container } = render(ResultItem, {
      props: {
        item: sample({
          kind: 'fileList',
          preview: '/Users/example/Acme/Reports/quarterly-report.pptx',
          fileSummary: {
            total: 3,
            representativeNames: ['quarterly-report.pptx', 'budget.xlsx'],
            commonParentDisplay: 'Acme/Reports',
          },
        }),
        index: 0,
        selected: false,
        onSelect: () => {},
        onConfirm: () => {},
      },
    });
    expect(iconOf(container)).toBe('files');
    const names = container.querySelector('.preview.file .names')?.textContent ?? '';
    expect(names).toContain('quarterly-report.pptx');
    expect(names).toContain('budget.xlsx');
    expect(container.querySelector('.preview.file .more')?.textContent).toBe('+1');
    expect(container.querySelector('.preview.file .context')?.textContent).toBe('Acme/Reports');
  });

  it('shows a location count when the files span multiple folders', () => {
    const { container } = render(ResultItem, {
      props: {
        item: sample({
          kind: 'fileList',
          fileSummary: {
            total: 4,
            representativeNames: ['a.txt', 'b.txt'],
            locationCount: 3,
          },
        }),
        index: 0,
        selected: false,
        onSelect: () => {},
        onConfirm: () => {},
      },
    });
    expect(iconOf(container)).toBe('files');
    expect(container.querySelector('.preview.file .context.locations')?.textContent).toBe(
      '3 locations',
    );
  });

  it('gives file rows a basename-first accessible name', () => {
    const { getByRole } = render(ResultItem, {
      props: {
        item: sample({
          kind: 'fileList',
          fileSummary: {
            total: 3,
            representativeNames: ['quarterly-report.pptx', 'budget.xlsx'],
            commonParentDisplay: 'Acme/Reports',
          },
        }),
        index: 0,
        selected: false,
        onSelect: () => {},
        onConfirm: () => {},
      },
    });
    expect(getByRole('option').getAttribute('aria-label')).toBe(
      '3 files: quarterly-report.pptx, budget.xlsx +1, in Acme/Reports',
    );
  });

  it('highlights the query inside the file basename and location', () => {
    const { container } = render(ResultItem, {
      props: {
        item: sample({
          kind: 'fileList',
          fileSummary: {
            total: 1,
            representativeNames: ['quarterly-report.pptx'],
            commonParentDisplay: 'Acme/Reports',
          },
        }),
        index: 0,
        selected: false,
        query: 'report acme',
        onSelect: () => {},
        onConfirm: () => {},
      },
    });
    expect(container.querySelector('.preview.file .names mark.match')?.textContent).toBe('report');
    const contextMarks = [...container.querySelectorAll('.preview.file .context mark.match')].map(
      (mark) => mark.textContent,
    );
    expect(contextMarks).toContain('Acme');
  });

  it('falls back to the plain preview for a file row without a summary', () => {
    // Sensitive / un-hydrated file lists carry no summary; the row must render
    // the (already redacted) preview rather than the basename-first layout.
    const { container } = render(ResultItem, {
      props: {
        item: sample({ kind: 'fileList', preview: '/tmp/a.txt\n/tmp/b.txt' }),
        index: 0,
        selected: false,
        onSelect: () => {},
        onConfirm: () => {},
      },
    });
    expect(container.querySelector('.preview.file')).toBeNull();
    expect(container.querySelector('.preview')?.textContent).toContain('/tmp/a.txt');
  });

  it('forwards onContextMenu with the row index on a right-click', async () => {
    const onContextMenu = vi.fn();
    const { getByRole } = render(ResultItem, {
      props: {
        item: sample(),
        index: 5,
        selected: false,
        onSelect: () => {},
        onConfirm: () => {},
        onContextMenu,
      },
    });
    await fireEvent.contextMenu(getByRole('option'));
    expect(onContextMenu).toHaveBeenCalledTimes(1);
    expect(onContextMenu.mock.calls[0]?.[0]).toBe(5);
    expect(onContextMenu.mock.calls[0]?.[1]).toBeInstanceOf(MouseEvent);
  });

  it('also forwards onContextMenu from the pin column so the whole row is covered', async () => {
    // The handler sits on the row wrapper, so a right-click anywhere on the row
    // — including the trailing pin column (its own sibling button) — bubbles up
    // and forwards the index.
    const onContextMenu = vi.fn();
    const { container } = render(ResultItem, {
      props: {
        item: sample(),
        index: 6,
        selected: true,
        onSelect: () => {},
        onConfirm: () => {},
        onContextMenu,
      },
    });
    const toggle = container.querySelector('.pin-toggle');
    expect(toggle).toBeTruthy();
    await fireEvent.contextMenu(toggle as Element);
    expect(onContextMenu).toHaveBeenCalledWith(6, expect.any(MouseEvent));
  });
});

describe('ResultItem layout', () => {
  const props = { index: 0, selected: false, onSelect: vi.fn(), onConfirm: vi.fn() };

  it('leaves the source app and match reason to the preview pane in compact rows', async () => {
    const item = sample({ sourceAppName: 'Safari', rankReasons: ['ExactMatch'] });
    const { container, rerender } = render(ResultItem, { props: { ...props, item } });
    expect(container.querySelector('.source')?.textContent).toBe('Safari');
    expect(container.querySelector('.rank-chip')).toBeTruthy();

    await rerender({ ...props, item, compact: true });
    expect(container.querySelector('.source')).toBeNull();
    expect(container.querySelector('.rank-chip')).toBeNull();
    // The age stays on the row: it is how a recent copy is picked out.
    expect(container.querySelector('.time')).toBeTruthy();
  });

  it('keeps the privacy marker on compact rows', () => {
    const { container } = render(ResultItem, {
      props: { ...props, item: sample({ sensitivity: 'Secret' }), compact: true },
    });
    expect(container.querySelector('.sens')?.textContent).toBe('Masked');
  });

  it('reserves the checkbox column only while a multi-selection exists', async () => {
    const item = sample();
    const { container, rerender } = render(ResultItem, { props: { ...props, item } });
    expect(container.querySelector('.result-row.multi')).toBeNull();
    await rerender({ ...props, item, multiActive: true, marked: true });
    expect(container.querySelector('.result-row.multi')).toBeTruthy();
    expect(container.querySelector('.multi-toggle.on')).toBeTruthy();
  });

  it('shows where a selected row goes in the joined text, or that it does not', async () => {
    const item = sample();
    const selection = { ...props, item, multiActive: true, marked: true };
    const { getByTestId, getByRole, rerender } = render(ResultItem, {
      props: { ...selection, joinPosition: 2, rangeStart: true },
    });
    const box = getByTestId('row-multi-toggle');
    const row = getByRole('option');
    expect(box.textContent?.trim()).toBe('2');
    expect(box.classList).toContain('range-start');
    const described = (): string | null | undefined =>
      document.querySelector(`[id="${row.getAttribute('aria-describedby')}"]`)?.textContent;
    expect(described()).toBe('Number 2 in the joined text, Range starts here');
    await rerender({ ...selection, joinPosition: undefined, rangeStart: false });
    expect(box.textContent?.trim()).toBe('–');
    expect(box.classList).toContain('left-out');
    expect(described()).toBe('Not in the joined text');
  });

  it('toggles the row into the multi-selection from its checkbox without pasting', async () => {
    const onToggleMulti = vi.fn();
    const onConfirm = vi.fn();
    const { getByTestId } = render(ResultItem, {
      props: { ...props, item: sample(), onToggleMulti, onConfirm },
    });
    const box = getByTestId('row-multi-toggle');
    expect(box.getAttribute('aria-pressed')).toBe('false');
    await fireEvent.click(box);
    expect(onToggleMulti).toHaveBeenCalledWith(props.index);
    expect(onConfirm).not.toHaveBeenCalled();
  });

  it('shows a thumbnail for public image rows and the kind icon otherwise', () => {
    const image = sample({ id: 'img-1', kind: 'image', sensitivity: 'Public' });
    const { getByTestId, unmount } = render(ResultItem, { props: { ...props, item: image } });
    const thumb = getByTestId('result-thumb') as HTMLImageElement;
    expect(thumb.src).toContain('thumb/img-1');
    // Decorative: the row's own text names the entry.
    expect(thumb.getAttribute('alt')).toBe('');
    unmount();

    const { container } = render(ResultItem, {
      props: { ...props, item: { ...image, sensitivity: 'Private' } },
    });
    expect(container.querySelector('[data-testid="result-thumb"]')).toBeNull();
    expect(iconOf(container)).toBe('image');
  });

  it('keeps the kind icon in the slot until the thumbnail has loaded', async () => {
    const image = sample({ id: 'img-3', kind: 'image', sensitivity: 'Public' });
    const { container, getByTestId } = render(ResultItem, { props: { ...props, item: image } });
    const thumb = getByTestId('result-thumb');
    expect(thumb.classList.contains('loaded')).toBe(false);
    expect(iconOf(container)).toBe('image');
    await fireEvent.load(thumb);
    expect(thumb.classList.contains('loaded')).toBe(true);
    expect(container.querySelector('[data-testid="row-kind-icon"]')).toBeNull();
  });

  it('falls back to the kind icon when the thumbnail cannot be loaded', async () => {
    vi.useFakeTimers();
    try {
      const image = sample({ id: 'img-2', kind: 'image', sensitivity: 'Public' });
      const { container } = render(ResultItem, { props: { ...props, item: image } });
      // Two 503 retries, then the final failure drops the image.
      const failOnce = async (): Promise<void> => {
        const thumb = container.querySelector('[data-testid="result-thumb"]');
        expect(thumb).toBeTruthy();
        await fireEvent.error(thumb!);
        await vi.advanceTimersByTimeAsync(1000);
      };
      await failOnce();
      await failOnce();
      await failOnce();
      expect(container.querySelector('[data-testid="result-thumb"]')).toBeNull();
      expect(iconOf(container)).toBe('image');
    } finally {
      vi.useRealTimers();
    }
  });
});
