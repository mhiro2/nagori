import { cleanup, fireEvent, render, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { tick } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { FileEntry } from '../lib/types';
import {
  sampleEntryPreview as samplePreview,
  sampleSearchResult as sampleItem,
} from '../test-helpers/fixtures';
import PreviewPane from './PreviewPane.svelte';

// A backend-shaped file row: the preview no longer parses paths, so tests feed
// it the already-split, home-folded decomposition the Rust builder produces.
const fileEntry = (overrides: Partial<FileEntry> & { name: string }): FileEntry => ({
  parentDisplay: '',
  kind: 'unknown',
  ...overrides,
});

afterEach(cleanup);

// The preview with an edit handler, as the palette renders it.
const renderPane = (item = sampleItem(), onEdit = vi.fn()) =>
  render(PreviewPane, {
    props: { item, preview: undefined, loading: false, errorMessage: undefined, onEdit },
  });

const marked = (): string => window.getSelection()?.toString() ?? '';

// Marks "line" of the first line, as a pointer drag would.
const mark = (container: HTMLElement): void => {
  const walker = document.createTreeWalker(
    container.querySelector('.body-wrap') as Element,
    NodeFilter.SHOW_TEXT,
  );
  let node = walker.nextNode();
  while (node && !node.textContent?.includes('first line')) node = walker.nextNode();
  const start = node?.textContent?.indexOf('line') ?? -1;
  window.getSelection()?.setBaseAndExtent(node as Node, start, node as Node, start + 4);
  expect(marked()).toBe('line');
};

describe('PreviewPane text selection', () => {
  const text = 'first line\nsecond line';
  const body = (previewText = text) =>
    samplePreview({ previewText, body: { type: 'text', text: previewText } });
  const props = () => ({
    item: sampleItem({ preview: text }),
    preview: body(),
    loading: false,
    errorMessage: undefined,
  });

  it('keeps the marked text when the row and preview are read again unchanged', async () => {
    const { container, rerender } = render(PreviewPane, { props: props() });
    mark(container);
    // What a new arrival does to the entry on screen: fresh objects, same body.
    await rerender(props());
    await rerender({
      ...props(),
      item: sampleItem({ preview: text, createdAt: '2026-01-02T00:00:00Z' }),
    });
    expect(marked()).toBe('line');
  });

  it.each([
    ['another entry with the same text', { item: sampleItem({ id: 'other', preview: text }) }],
    ['the entry masked', { item: sampleItem({ preview: text, sensitivity: 'Secret' }) }],
    ['a changed body', { preview: body('edited line\nsecond line') }],
  ] as const)('drops the marked text for %s', async (_name, change) => {
    const { container, rerender } = render(PreviewPane, { props: props() });
    mark(container);
    await rerender({ ...props(), ...change });
    expect(marked()).toBe('');
  });
});

describe('PreviewPane selection count', () => {
  it('counts the marked text, not the trimmed entry, and only while some is marked', async () => {
    const text = '👨‍👩‍👧 first line';
    const { container, findByTestId, queryByTestId } = render(PreviewPane, {
      props: {
        item: sampleItem({ preview: text }),
        preview: samplePreview({
          previewText: text,
          body: { type: 'text', text },
          metadata: { truncated: true, charCount: 90_000 },
        }),
        loading: false,
        errorMessage: undefined,
      },
    });
    expect(queryByTestId('preview-selection-count')).toBeNull();
    window.getSelection()?.selectAllChildren(container.querySelector('.body') as Element);
    expect((await findByTestId('preview-selection-count')).textContent?.trim()).toBe(
      '12 characters selected',
    );
    window.getSelection()?.removeAllRanges();
    await waitFor(() => expect(queryByTestId('preview-selection-count')).toBeNull());
  });
});

describe('PreviewPane', () => {
  beforeEach(() => {
    vi.stubGlobal('navigator', { userAgent: 'jsdom' });
  });

  it('renders the empty hint when no item is selected', () => {
    const { container } = render(PreviewPane, {
      props: {
        item: undefined,
        preview: undefined,
        loading: false,
        errorMessage: undefined,
      },
    });
    expect(container.querySelector('.empty')).toBeTruthy();
  });

  it('marks a short palette so the pane tightens and drops its footer details', async () => {
    const empty = { item: undefined, preview: undefined, loading: false, errorMessage: undefined };
    const { container, rerender } = render(PreviewPane, { props: empty });
    expect(container.querySelector('.preview-pane.tight')).toBeNull();
    await rerender({ ...empty, tight: true });
    expect(container.querySelector('.preview-pane.tight')).toBeTruthy();
  });

  it('renders the loading state when loading and no preview yet', () => {
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem(),
        preview: undefined,
        loading: true,
        errorMessage: undefined,
      },
    });
    expect(container.querySelector('.state')).toBeTruthy();
  });

  it('surfaces an error state', () => {
    const { getByText } = render(PreviewPane, {
      props: {
        item: sampleItem(),
        preview: undefined,
        loading: false,
        errorMessage: 'preview unavailable',
      },
    });
    expect(getByText('preview unavailable')).toBeTruthy();
  });

  it('renders the preview body for plain text', () => {
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem(),
        preview: samplePreview(),
        loading: false,
        errorMessage: undefined,
      },
    });
    expect(container.querySelector('pre.body')?.textContent).toContain('preview body');
  });

  it('shows a head summary chip with line count and byte count for text bodies', () => {
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem(),
        preview: samplePreview({
          previewText: 'a\nb\nc',
          body: { type: 'text', text: 'a\nb\nc' },
          metadata: {
            byteCount: 2048,
            charCount: 5,
            lineCount: 3,
            truncated: false,
            sensitive: false,
            fullContentAvailable: true,
          },
        }),
        loading: false,
        errorMessage: undefined,
      },
    });
    const summary = container.querySelector('[data-testid="preview-summary"]')?.textContent ?? '';
    expect(summary).toMatch(/3/);
    expect(summary).toMatch(/KB|kB/i);
  });

  // The size summary lives in Details, so nothing above the body changes when
  // the debounced preview fetch lands.
  it('keeps the size in Details and puts no summary line above the body', () => {
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem(),
        preview: undefined,
        loading: false,
        errorMessage: undefined,
      },
    });
    expect(container.querySelector('p.summary')).toBeNull();
    const details = container.querySelector('[data-testid="preview-details"]');
    expect(details?.hasAttribute('hidden')).toBe(true);
    expect(details?.textContent).toMatch(/size/i);
  });

  it('opens Details from the button at the end of the provenance row', async () => {
    const { getByRole, getByTestId } = render(PreviewPane, {
      props: {
        item: sampleItem(),
        preview: samplePreview(),
        loading: false,
        errorMessage: undefined,
      },
    });
    const toggle = getByRole('button', { name: 'Details' });
    expect(toggle.closest('[data-testid="preview-provenance"]')).toBeTruthy();
    expect(toggle.getAttribute('aria-expanded')).toBe('false');
    await fireEvent.click(toggle);
    expect(toggle.getAttribute('aria-expanded')).toBe('true');
    expect(getByTestId('preview-details').hasAttribute('hidden')).toBe(false);
  });

  it('renders highlighted code via tokenize for code body type', () => {
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem({ kind: 'code' }),
        preview: samplePreview({
          previewText: 'let x = 1',
          body: { type: 'code', text: 'let x = 1', language: 'typescript' },
          metadata: {
            byteCount: 9,
            charCount: 9,
            lineCount: 1,
            truncated: false,
            sensitive: false,
            fullContentAvailable: true,
            language: 'typescript',
          },
        }),
        loading: false,
        errorMessage: undefined,
      },
    });
    // Code body produces inner spans for keyword/punct tokens.
    expect(container.querySelector('pre.body.code .kw')).toBeTruthy();
  });

  it('renders the URL kind with separate host and path rows, no code highlight', () => {
    // URL kind got its own layout (host on top, scheme+path below) so the
    // user can scan the destination at a glance and tell a punycode lookalike
    // host from a legitimate one before pressing Enter.
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem({ kind: 'url', sensitivity: 'Public' }),
        preview: samplePreview({
          kind: 'url',
          previewText: 'https://example.com/foo?bar=1',
          body: {
            type: 'url',
            url: 'https://example.com/foo?bar=1',
            domain: 'example.com',
            scheme: 'https',
            hostDisplay: 'example.com',
            pathAndQuery: '/foo?bar=1',
          },
          metadata: {
            byteCount: 29,
            charCount: 29,
            lineCount: 1,
            truncated: false,
            sensitive: false,
            fullContentAvailable: true,
            domain: 'example.com',
          },
        }),
        loading: false,
        errorMessage: undefined,
      },
    });
    expect(container.querySelector('[data-testid="preview-url-body"]')).toBeTruthy();
    expect(container.querySelector('[data-testid="preview-url-host"]')?.textContent).toContain(
      'example.com',
    );
    expect(container.querySelector('[data-testid="preview-url-path"]')?.textContent).toContain(
      '/foo?bar=1',
    );
    // The URL body must never reuse the code highlighter — the new layout
    // owns the visual treatment so we don't want the gutter / kw spans.
    expect(container.querySelector('pre.body.code')).toBeNull();
    // The punycode badge must stay hidden when the host already matches
    // the displayed Unicode form.
    expect(container.querySelector('[data-testid="preview-url-punycode-badge"]')).toBeNull();
  });

  it('shows the punycode badge when the host has an IDN ASCII mismatch', () => {
    // Phishing resistance: when the backend reports a different `hostPunycode`
    // than the Unicode `hostDisplay`, the renderer surfaces a status badge so
    // the user can spot homograph-style attacks before opening.
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem({ kind: 'url', sensitivity: 'Public' }),
        preview: samplePreview({
          kind: 'url',
          previewText: 'https://bücher.example/foo',
          body: {
            type: 'url',
            url: 'https://bücher.example/foo',
            domain: 'bücher.example',
            scheme: 'https',
            hostDisplay: 'bücher.example',
            hostPunycode: 'xn--bcher-kva.example',
            pathAndQuery: '/foo',
          },
          metadata: {
            byteCount: 30,
            charCount: 27,
            lineCount: 1,
            truncated: false,
            sensitive: false,
            fullContentAvailable: true,
            domain: 'bücher.example',
          },
        }),
        loading: false,
        errorMessage: undefined,
      },
    });
    const badge = container.querySelector('[data-testid="preview-url-punycode-badge"]');
    expect(badge).toBeTruthy();
    // The badge's title carries the raw ASCII form so the user can
    // cross-check it against an external source without leaving the pane.
    expect(badge?.getAttribute('title')).toContain('xn--bcher-kva.example');
  });

  it('does not trigger an external open when Enter fires from the Cancel button', async () => {
    // Regression: the confirm dialog's overlay-level keydown handler used
    // to treat any Enter inside the dialog as confirmation, which would
    // open the URL even when the keyboard user had tabbed to Cancel. The
    // overlay now only fires `performOpenUrl()` when the dialog scaffold
    // itself owns focus; native button activation wins on the Cancel and
    // Open buttons.
    const invoke = vi.fn().mockResolvedValue(undefined);
    vi.stubGlobal('__TAURI_INTERNALS__', { invoke });
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem({ kind: 'url', sensitivity: 'Public' }),
        preview: samplePreview({
          kind: 'url',
          previewText: 'https://example.com/',
          body: {
            type: 'url',
            url: 'https://example.com/',
            scheme: 'https',
            hostDisplay: 'example.com',
            pathAndQuery: '/',
          },
          metadata: {
            byteCount: 20,
            charCount: 20,
            lineCount: 1,
            truncated: false,
            sensitive: false,
            fullContentAvailable: true,
          },
        }),
        loading: false,
        errorMessage: undefined,
        expanded: true,
      },
    });
    // Open the confirm dialog by clicking the trigger button; the
    // window-level Enter listener short-circuits while the dialog is
    // already open, so we have a clean baseline.
    const trigger = container.querySelector<HTMLButtonElement>(
      '[data-testid="preview-url-open-button"]',
    );
    expect(trigger).not.toBeNull();
    trigger!.click();
    await Promise.resolve();
    const cancel = container.querySelector<HTMLButtonElement>(
      '[data-testid="preview-url-confirm-cancel"]',
    );
    expect(cancel).not.toBeNull();
    cancel!.focus();
    cancel!.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }),
    );
    await Promise.resolve();
    expect(invoke).not.toHaveBeenCalledWith('open_url_external', expect.anything());
  });

  it('leaves modified Enter to the palette in an expanded URL preview', async () => {
    // The window-level Enter listener owns *plain* Enter (open URL) but must
    // ignore modified Enter — ⌘Enter (copy) and ⌘⇧Enter (paste-as-plain)
    // belong to the palette. Otherwise a single ⌘Enter would both copy and
    // pop the open-URL dialog.
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem({ kind: 'url', sensitivity: 'Public' }),
        preview: samplePreview({
          kind: 'url',
          previewText: 'https://example.com/',
          body: {
            type: 'url',
            url: 'https://example.com/',
            scheme: 'https',
            hostDisplay: 'example.com',
            pathAndQuery: '/',
          },
          metadata: {
            byteCount: 20,
            charCount: 20,
            lineCount: 1,
            truncated: false,
            sensitive: false,
            fullContentAvailable: true,
          },
        }),
        loading: false,
        errorMessage: undefined,
        expanded: true,
      },
    });
    window.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'Enter', metaKey: true, bubbles: true }),
    );
    await Promise.resolve();
    // No confirm dialog: the modified Enter fell through to the palette.
    expect(container.querySelector('[data-testid="preview-url-confirm"]')).toBeNull();

    // A plain Enter still opens the confirm dialog.
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    await Promise.resolve();
    expect(container.querySelector('[data-testid="preview-url-confirm"]')).not.toBeNull();
  });

  it('activates the focused copy button instead of opening the expanded URL', async () => {
    const user = userEvent.setup();
    const onCopy = vi.fn(async () => true);
    const { getByTestId, queryByTestId } = render(PreviewPane, {
      props: {
        item: sampleItem({ kind: 'url', sensitivity: 'Public' }),
        preview: samplePreview({
          kind: 'url',
          body: {
            type: 'url',
            url: 'https://example.com/',
            scheme: 'https',
            hostDisplay: 'example.com',
            pathAndQuery: '/',
          },
        }),
        loading: false,
        errorMessage: undefined,
        expanded: true,
        onCopy,
      },
    });
    getByTestId('preview-copy').focus();
    await user.keyboard('{Enter}');
    expect(onCopy).toHaveBeenCalledTimes(1);
    expect(queryByTestId('preview-url-confirm')).toBeNull();
  });

  it('hides the open trigger and Enter hint for non-Public URL entries', () => {
    // Sensitivity gate must trip before any external-open affordance ships:
    // a Private URL shouldn't even let the user reach the confirm modal,
    // because the backend would reject the invoke and the user would just
    // see a forbidden toast.
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem({ kind: 'url', sensitivity: 'Private' }),
        preview: samplePreview({
          kind: 'url',
          previewText: 'https://example.com/',
          body: {
            type: 'url',
            url: 'https://example.com/',
            scheme: 'https',
            hostDisplay: 'example.com',
            pathAndQuery: '/',
          },
          metadata: {
            byteCount: 20,
            charCount: 20,
            lineCount: 1,
            truncated: false,
            sensitive: true,
            fullContentAvailable: false,
          },
        }),
        loading: false,
        errorMessage: undefined,
        expanded: true,
      },
    });
    expect(container.querySelector('[data-testid="preview-url-open-button"]')).toBeNull();
    expect(container.querySelector('[data-testid="preview-url-open-hint"]')).toBeNull();
  });

  it('wraps each code line and marks the line-number gutter aria-hidden', () => {
    const source = 'fn main() {\n    return 1;\n}\n';
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem({ kind: 'code' }),
        preview: samplePreview({
          previewText: source,
          body: { type: 'code', text: source, language: 'rust' },
          metadata: {
            byteCount: source.length,
            charCount: source.length,
            lineCount: 3,
            truncated: false,
            sensitive: false,
            fullContentAvailable: true,
            language: 'rust',
          },
        }),
        loading: false,
        errorMessage: undefined,
      },
    });
    const pre = container.querySelector('pre.body.code.with-lines');
    expect(pre).toBeTruthy();
    const lines = pre?.querySelectorAll('span.line');
    expect(lines?.length).toBeGreaterThanOrEqual(3);
    // Every gutter element must carry aria-hidden so screen readers read
    // the source itself rather than the line-number column.
    const gutters = pre?.querySelectorAll('span.lineno');
    expect(gutters?.length).toBe(lines?.length);
    gutters?.forEach((g) => {
      expect(g.getAttribute('aria-hidden')).toBe('true');
    });
  });

  it('renders the file list rows with a dimmed sub-directory and emphasised basename', () => {
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem({ kind: 'fileList' }),
        preview: samplePreview({
          previewText: '',
          body: {
            type: 'fileList',
            entries: [
              fileEntry({ name: 'a.txt', parentDisplay: '/tmp/proj', extension: 'txt' }),
              fileEntry({ name: 'b.txt', parentDisplay: '/tmp/other', extension: 'txt' }),
            ],
            total: 2,
            commonParentDisplay: '/tmp',
          },
        }),
        loading: false,
        errorMessage: undefined,
      },
    });
    const items = Array.from(container.querySelectorAll('ul.files > li'));
    expect(items).toHaveLength(2);
    // Title discloses the row's location on hover; the basename-first
    // accessible name carries the filename for screen readers.
    expect(items[0]?.getAttribute('title')).toBe('/tmp/proj');
    // The basename is emphasised via <strong>; the part of the parent below
    // the hoisted common prefix lives in a dimmed span.
    expect(items[0]?.querySelector('strong.base')?.textContent).toBe('a.txt');
    // The common parent `/tmp` is hoisted, leaving `proj/` as the dim dir.
    expect(items[0]?.querySelector('span.dim')?.textContent).toBe('proj/');
  });

  it('hoists the common directory prefix into a single header above the list', () => {
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem({ kind: 'fileList' }),
        preview: samplePreview({
          previewText: '',
          body: {
            type: 'fileList',
            entries: [
              fileEntry({ name: 'a.txt', parentDisplay: '/Users/me/proj', extension: 'txt' }),
              fileEntry({ name: 'b.txt', parentDisplay: '/Users/me/proj', extension: 'txt' }),
            ],
            total: 2,
            commonParentDisplay: '/Users/me/proj',
          },
        }),
        loading: false,
        errorMessage: undefined,
      },
    });
    const header = container.querySelector('[data-testid="preview-files-common-parent"]');
    expect(header?.textContent).toContain('/Users/me/proj');
    // Title preserves the prefix so hover-discloses the path even if CSS
    // ellipsis truncates the visible header.
    expect(header?.getAttribute('title')).toBe('/Users/me/proj');
    const items = Array.from(container.querySelectorAll('ul.files > li'));
    // With the common parent hoisted, each row collapses to the basename
    // only — no dir segment remains.
    expect(items[0]?.querySelector('span.dim')).toBeNull();
    expect(items[0]?.querySelector('strong.base')?.textContent).toBe('a.txt');
  });

  it('renders a single file as a basename heading with a separate Location row', () => {
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem({ kind: 'fileList' }),
        preview: samplePreview({
          previewText: '',
          body: {
            type: 'fileList',
            entries: [
              fileEntry({
                name: 'only.txt',
                parentDisplay: '~/tmp',
                parentRaw: '/Users/me/tmp',
                extension: 'txt',
              }),
            ],
            total: 1,
          },
        }),
        loading: false,
        errorMessage: undefined,
      },
    });
    // No common-parent header and no list — the single-file card takes over.
    expect(container.querySelector('[data-testid="preview-files-common-parent"]')).toBeNull();
    expect(container.querySelector('ul.files')).toBeNull();
    // Basename is the heading; the parent directory drops to a Location row
    // showing the home-folded display path.
    const card = container.querySelector('[data-testid="preview-files-single"]');
    expect(card?.querySelector('strong.single-base')?.textContent).toBe('only.txt');
    const location = container.querySelector('[data-testid="preview-files-location"]');
    expect(location?.textContent?.trim()).toBe('~/tmp');
    // The un-folded absolute parent stays available on hover via `title`.
    expect(location?.getAttribute('title')).toBe('/Users/me/tmp');
  });

  it('omits the Location row for a single file with no parent directory', () => {
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem({ kind: 'fileList' }),
        preview: samplePreview({
          previewText: '',
          body: {
            type: 'fileList',
            entries: [fileEntry({ name: 'bare.txt', parentDisplay: '', extension: 'txt' })],
            total: 1,
          },
        }),
        loading: false,
        errorMessage: undefined,
      },
    });
    const card = container.querySelector('[data-testid="preview-files-single"]');
    expect(card?.querySelector('strong.single-base')?.textContent).toBe('bare.txt');
    expect(container.querySelector('[data-testid="preview-files-location"]')).toBeNull();
  });

  it('keeps the filesystem root intact in the single-file Location', () => {
    // A file at the POSIX root shows `/` (not collapse to empty) and a Windows
    // drive root shows `C:\` (not the drive-relative `C:`). With no home fold
    // applied, the raw parent equals the display so `title` falls back to it.
    for (const root of ['/', 'C:\\'] as const) {
      const { container, unmount } = render(PreviewPane, {
        props: {
          item: sampleItem({ kind: 'fileList' }),
          preview: samplePreview({
            previewText: '',
            body: {
              type: 'fileList',
              entries: [fileEntry({ name: 'a.txt', parentDisplay: root, extension: 'txt' })],
              total: 1,
            },
          }),
          loading: false,
          errorMessage: undefined,
        },
      });
      const location = container.querySelector('[data-testid="preview-files-location"]');
      expect(location?.textContent?.trim()).toBe(root);
      expect(location?.getAttribute('title')).toBe(root);
      unmount();
    }
  });

  it('shows an accompanying-image thumbnail when the file clip kept an image', () => {
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem({
          kind: 'fileList',
          // A file copy that also placed an image render on the clipboard:
          // the file URL is primary, the image rides along as an alternative.
          representationSummary: [
            { mimeType: 'text/uri-list', role: 'primary', byteCount: 20 },
            { mimeType: 'image/png', role: 'alternative', byteCount: 4096 },
          ],
        }),
        preview: samplePreview({
          previewText: '',
          body: {
            type: 'fileList',
            entries: [fileEntry({ name: 'deck.pptx', parentDisplay: '~/Documents' })],
            total: 1,
          },
        }),
        loading: false,
        errorMessage: undefined,
      },
    });
    const thumb = container.querySelector('[data-testid="preview-files-thumb"]');
    expect(thumb).toBeTruthy();
    // Requests the shared thumbnail endpoint for this entry id.
    expect(thumb?.getAttribute('src')).toContain('thumb/entry-id');
    // Carries a non-empty accessible name rather than relying on a title.
    expect(thumb?.getAttribute('alt')).toBeTruthy();
  });

  it('omits the thumbnail when the file clip carried no image', () => {
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem({
          kind: 'fileList',
          representationSummary: [{ mimeType: 'text/uri-list', role: 'primary', byteCount: 20 }],
        }),
        preview: samplePreview({
          previewText: '',
          body: {
            type: 'fileList',
            entries: [fileEntry({ name: 'notes.txt', parentDisplay: '~/Documents' })],
            total: 1,
          },
        }),
        loading: false,
        errorMessage: undefined,
      },
    });
    expect(container.querySelector('[data-testid="preview-files-thumb"]')).toBeNull();
  });

  it('labels multi-file rows with a basename-first accessible name', () => {
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem({ kind: 'fileList' }),
        preview: samplePreview({
          previewText: '',
          body: {
            type: 'fileList',
            entries: [
              fileEntry({ name: 'a.txt', parentDisplay: '/tmp/proj', extension: 'txt' }),
              fileEntry({ name: 'b.txt', parentDisplay: '/tmp/other', extension: 'txt' }),
            ],
            total: 2,
            commonParentDisplay: '/tmp',
          },
        }),
        loading: false,
        errorMessage: undefined,
      },
    });
    const items = Array.from(container.querySelectorAll('ul.files > li'));
    // aria-label is basename-first and names the full parent, independent of
    // the common-parent prefix stripped from the visible row.
    expect(items[0]?.getAttribute('aria-label')).toBe('a.txt, in /tmp/proj');
  });

  it('keeps the root in a multi-file row aria-label', () => {
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem({ kind: 'fileList' }),
        preview: samplePreview({
          previewText: '',
          body: {
            type: 'fileList',
            entries: [
              fileEntry({ name: 'a.txt', parentDisplay: '/', extension: 'txt' }),
              fileEntry({ name: 'b.txt', parentDisplay: '/', extension: 'txt' }),
            ],
            total: 2,
          },
        }),
        loading: false,
        errorMessage: undefined,
      },
    });
    const items = Array.from(container.querySelectorAll('ul.files > li'));
    expect(items[0]?.getAttribute('aria-label')).toBe('a.txt, in /');
  });

  it('omits the common-parent header when there is no shared prefix to hoist', () => {
    // `/` alone is too noisy to surface, so the backend sends no common parent;
    // the rows keep their own dir tokens.
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem({ kind: 'fileList' }),
        preview: samplePreview({
          previewText: '',
          body: {
            type: 'fileList',
            entries: [
              fileEntry({ name: 'a.txt', parentDisplay: '/', extension: 'txt' }),
              fileEntry({ name: 'b.txt', parentDisplay: '/', extension: 'txt' }),
            ],
            total: 2,
          },
        }),
        loading: false,
        errorMessage: undefined,
      },
    });
    expect(container.querySelector('[data-testid="preview-files-common-parent"]')).toBeNull();
    // Each row still shows its own root token as the dim dir.
    const items = Array.from(container.querySelectorAll('ul.files > li'));
    expect(items[0]?.querySelector('span.dim')?.textContent).toBe('/');
  });

  it('strips the common prefix on a mixed-separator path at the boundary', () => {
    // A path can mix `/` and `\` (e.g. a drive root with forward slashes
    // below). The dim strip must look at the separator right after the shared
    // prefix, not guess one for the whole string, or the row would repeat the
    // header it already sits under.
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem({ kind: 'fileList' }),
        preview: samplePreview({
          previewText: '',
          body: {
            type: 'fileList',
            entries: [
              fileEntry({ name: 'a.txt', parentDisplay: 'C:\\Users/me/proj', extension: 'txt' }),
              fileEntry({ name: 'b.txt', parentDisplay: 'C:\\Users/me/docs', extension: 'txt' }),
            ],
            total: 2,
            commonParentDisplay: 'C:\\Users/me',
          },
        }),
        loading: false,
        errorMessage: undefined,
      },
    });
    const items = Array.from(container.querySelectorAll('ul.files > li'));
    expect(items[0]?.querySelector('span.dim')?.textContent).toBe('proj/');
    expect(items[0]?.querySelector('strong.base')?.textContent).toBe('a.txt');
  });

  it('renders a directory row from its trailing-separator name with the folder dot', () => {
    // A directory entry (`build/`) sitting alongside a file inside it
    // (`build/file.txt`) shares the `/proj` header; the directory row reads as
    // `build/` and squares its dot off, while the sibling shows `build/` dimmed.
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem({ kind: 'fileList' }),
        preview: samplePreview({
          previewText: '',
          body: {
            type: 'fileList',
            entries: [
              fileEntry({ name: 'build/', parentDisplay: '/proj' }),
              fileEntry({ name: 'file.txt', parentDisplay: '/proj/build', extension: 'txt' }),
            ],
            total: 2,
            commonParentDisplay: '/proj',
          },
        }),
        loading: false,
        errorMessage: undefined,
      },
    });
    const header = container.querySelector('[data-testid="preview-files-common-parent"]');
    expect(header?.textContent).toContain('/proj');
    const items = Array.from(container.querySelectorAll('ul.files > li'));
    expect(items[0]?.querySelector('strong.base')?.textContent).toBe('build/');
    expect(items[0]?.classList.contains('kind-directory')).toBe(true);
    expect(items[1]?.querySelector('span.dim')?.textContent).toBe('build/');
    expect(items[1]?.querySelector('strong.base')?.textContent).toBe('file.txt');
  });

  it('maps the backend extension to a colour-dot category per row', () => {
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem({ kind: 'fileList' }),
        preview: samplePreview({
          previewText: '',
          body: {
            type: 'fileList',
            entries: [
              fileEntry({ name: 'photo.PNG', parentDisplay: '/proj', extension: 'png' }),
              fileEntry({ name: 'main.rs', parentDisplay: '/proj', extension: 'rs' }),
              fileEntry({ name: 'release.zip', parentDisplay: '/proj', extension: 'zip' }),
              fileEntry({ name: 'spec.pdf', parentDisplay: '/proj', extension: 'pdf' }),
              fileEntry({ name: 'Makefile', parentDisplay: '/proj' }),
              fileEntry({ name: 'build/', parentDisplay: '/proj' }),
            ],
            total: 6,
            commonParentDisplay: '/proj',
          },
        }),
        loading: false,
        errorMessage: undefined,
      },
    });
    const items = Array.from(container.querySelectorAll('ul.files > li'));
    expect(items[0]?.classList.contains('kind-image')).toBe(true);
    expect(items[1]?.classList.contains('kind-code')).toBe(true);
    expect(items[2]?.classList.contains('kind-archive')).toBe(true);
    expect(items[3]?.classList.contains('kind-document')).toBe(true);
    expect(items[4]?.classList.contains('kind-unknown')).toBe(true);
    expect(items[5]?.classList.contains('kind-directory')).toBe(true);
    // The dot itself carries the category class so CSS can colour it
    // without the row's class hook needing global selectors.
    expect(items[0]?.querySelector('.ext-dot.image')).toBeTruthy();
    expect(items[5]?.querySelector('.ext-dot.directory')).toBeTruthy();
    // The colour dot must not be announced as content; aria-hidden keeps
    // screen readers focused on the path itself.
    expect(items[0]?.querySelector('.ext-dot')?.getAttribute('aria-hidden')).toBe('true');
  });

  it('renders a "more files" hint when the file list exceeds the wire cap', () => {
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem({ kind: 'fileList' }),
        preview: samplePreview({
          previewText: '',
          body: {
            type: 'fileList',
            entries: Array.from({ length: 50 }, (_, i) =>
              fileEntry({ name: `file-${i}.txt`, parentDisplay: '/tmp', extension: 'txt' }),
            ),
            total: 218,
            commonParentDisplay: '/tmp',
          },
        }),
        loading: false,
        errorMessage: undefined,
      },
    });
    const lis = Array.from(container.querySelectorAll('ul.files > li'));
    expect(lis).toHaveLength(51);
    expect(lis[lis.length - 1]?.classList.contains('more')).toBe(true);
    // The summary chip surfaces the shown/total ratio for the kind.
    const summary = container.querySelector('[data-testid="preview-summary"]')?.textContent ?? '';
    expect(summary).toContain('50');
    expect(summary).toContain('218');
  });

  it('lists the recognized text under an image and opens it on a match', () => {
    const preview = samplePreview({
      previewText: '',
      body: {
        type: 'image',
        byteCount: 100,
        recognizedLines: [
          { text: 'Terminal', x: 0, y: 0, width: 0.3, height: 0.1 },
          { text: 'error: connection refused', x: 0, y: 0.5, width: 0.6, height: 0.1 },
        ],
      },
    });
    const props = {
      item: sampleItem({ kind: 'image' }),
      preview,
      loading: false,
      errorMessage: undefined,
    };
    const { getByTestId, rerender, queryByTestId } = render(PreviewPane, {
      props: { ...props, query: 'refused' },
    });
    const section = getByTestId('preview-image-text') as HTMLDetailsElement;
    expect(section.open).toBe(true);
    expect(section.querySelector('pre')?.textContent).toBe('Terminal\nerror: connection refused');
    expect(section.querySelector('mark')?.textContent).toBe('refused');
    void rerender({ ...props, query: 'nothing' });
    expect((getByTestId('preview-image-text') as HTMLDetailsElement).open).toBe(false);

    void rerender({
      ...props,
      preview: samplePreview({ previewText: '', body: { type: 'image', byteCount: 100 } }),
    });
    expect(queryByTestId('preview-image-text')).toBeNull();
  });

  it('renders an <img> with the platform-default thumbnail URL by default', () => {
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem({ kind: 'image' }),
        preview: samplePreview({
          previewText: '',
          body: { type: 'image', byteCount: 100 },
        }),
        loading: false,
        errorMessage: undefined,
      },
    });
    const img = container.querySelector('img.image');
    // Inline preview points at the daemon's 512px thumbnail; switching
    // to the original would re-introduce the 5 MB-per-row hit that
    // motivated the entry_thumbnails table.
    expect(img?.getAttribute('src')).toMatch(/nagori-image:\/\/localhost\/thumb\/entry-id$/);
    // Lazy load + async decode keep the image off the initial render's
    // critical path. The alt is a fixed, body-free description.
    expect(img?.getAttribute('loading')).toBe('lazy');
    expect(img?.getAttribute('decoding')).toBe('async');
    expect(img?.getAttribute('alt')).toBeTruthy();
    expect(img?.getAttribute('alt')).not.toBe('');
  });

  it('streams the original payload when the preview pane is expanded', () => {
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem({ kind: 'image' }),
        preview: samplePreview({
          previewText: '',
          body: { type: 'image', byteCount: 100 },
        }),
        loading: false,
        errorMessage: undefined,
        expanded: true,
      },
    });
    const img = container.querySelector('img.image');
    // Expanded mode is the click-to-zoom path and shows the full
    // resolution image, so it must skip the thumb cache entirely.
    expect(img?.getAttribute('src')).toMatch(/nagori-image:\/\/localhost\/entry-id$/);
  });

  it('retries the thumbnail after a 503-style error before giving up', async () => {
    vi.useFakeTimers();
    try {
      const { container } = render(PreviewPane, {
        props: {
          item: sampleItem({ kind: 'image' }),
          preview: samplePreview({
            previewText: '',
            body: { type: 'image', byteCount: 100 },
          }),
          loading: false,
          errorMessage: undefined,
        },
      });
      const initial = container.querySelector('img.image')!;
      expect(initial.getAttribute('src')).toMatch(/\/thumb\/entry-id$/);

      // First error: the scheme handler returned 503 + Retry-After: 1
      // because the generator just kicked. Wait the 1s, then re-fetch
      // the same path with a cache-buster so the webview refetches.
      initial.dispatchEvent(new Event('error'));
      await vi.advanceTimersByTimeAsync(1000);
      const retried = container.querySelector('img.image')!;
      expect(retried).not.toBeNull();
      expect(retried.getAttribute('src')).toMatch(/\/thumb\/entry-id\?v=1$/);

      // Second error: fall back to streaming the original payload so
      // the row still renders something rather than the placeholder.
      retried.dispatchEvent(new Event('error'));
      await Promise.resolve();
      const fallback = container.querySelector('img.image')!;
      expect(fallback.getAttribute('src')).toMatch(/nagori-image:\/\/localhost\/entry-id\?v=2$/);

      // Third error: original payload also failed. Now show the
      // unavailable state.
      fallback.dispatchEvent(new Event('error'));
      await Promise.resolve();
      expect(container.querySelector('img.image')).toBeNull();
      expect(container.querySelector('.state')?.textContent ?? '').toMatch(
        /unavailable|not available/i,
      );
    } finally {
      vi.useRealTimers();
    }
  });

  it('uses a body-free alt text on the <img> regardless of previewText', () => {
    const leak = 'SECRET-API-KEY-DO-NOT-LEAK';
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem({ kind: 'image' }),
        preview: samplePreview({
          previewText: leak,
          body: { type: 'image', byteCount: 100 },
        }),
        loading: false,
        errorMessage: undefined,
      },
    });
    const alt = container.querySelector('img.image')?.getAttribute('alt') ?? '';
    expect(alt).not.toContain(leak);
  });

  it('pins the <img> intrinsic size when width/height are known to avoid layout shift', () => {
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem({ kind: 'image' }),
        preview: samplePreview({
          previewText: '',
          body: {
            type: 'image',
            byteCount: 1234567,
            mimeType: 'image/png',
            width: 1920,
            height: 1080,
          },
        }),
        loading: false,
        errorMessage: undefined,
      },
    });
    const img = container.querySelector('img.image');
    expect(img?.getAttribute('width')).toBe('1920');
    expect(img?.getAttribute('height')).toBe('1080');
    // Skeleton stays in place until the onload handler flips the frame.
    expect(container.querySelector('.image-frame.loaded')).toBeNull();
    // The summary chip surfaces dimensions and MIME upper-cased.
    const summary = container.querySelector('[data-testid="preview-summary"]')?.textContent ?? '';
    expect(summary).toContain('1920×1080');
    expect(summary).toContain('PNG');
  });

  it('uses the http://nagori-image.localhost URL on Windows', () => {
    vi.stubGlobal('navigator', {
      userAgent: 'Mozilla/5.0 (Windows NT 10.0; Win64; x64)',
    });
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem({ kind: 'image' }),
        preview: samplePreview({
          previewText: '',
          body: { type: 'image', byteCount: 100 },
        }),
        loading: false,
        errorMessage: undefined,
      },
    });
    expect(container.querySelector('img.image')?.getAttribute('src')).toMatch(
      /^http:\/\/nagori-image\.localhost\//,
    );
  });

  it('renders the truncated note when metadata flags it', () => {
    const { getByText } = render(PreviewPane, {
      props: {
        item: sampleItem(),
        preview: samplePreview({
          metadata: {
            byteCount: 1,
            charCount: 1,
            lineCount: 1,
            truncated: true,
            sensitive: false,
            fullContentAvailable: false,
          },
        }),
        loading: false,
        errorMessage: undefined,
      },
    });
    // Truncation label comes from the i18n dictionary; we only assert the
    // class hook that renders it.
    expect(getByText(/truncat/i)).toBeTruthy();
  });

  it('renders the head+tail truncation note with elided byte count', () => {
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem(),
        preview: samplePreview({
          metadata: {
            byteCount: 2_500_000,
            charCount: 2_500_000,
            lineCount: 4_200,
            truncated: true,
            sensitive: false,
            fullContentAvailable: true,
            truncation: { kind: 'headAndTail', elidedBytes: 2_500_000 - 128 * 1024 },
          },
        }),
        loading: false,
        errorMessage: undefined,
      },
    });
    const note =
      container.querySelector('[data-testid="preview-truncation"] .note')?.textContent ?? '';
    // The headAndTail formatter mentions "first and last" + an elided byte count.
    expect(note).toMatch(/first and last/i);
    expect(note).toMatch(/MB|kB|KB/);
  });

  it('surfaces the elided-match warning when the query lives in the omitted middle', () => {
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem(),
        preview: samplePreview({
          metadata: {
            byteCount: 2_500_000,
            charCount: 2_500_000,
            lineCount: 4_200,
            truncated: true,
            sensitive: false,
            fullContentAvailable: true,
            truncation: { kind: 'headAndTail', elidedBytes: 2_300_000 },
            elidedContainsMatch: true,
          },
        }),
        loading: false,
        errorMessage: undefined,
      },
    });
    expect(container.querySelector('[data-testid="preview-elided-match"]')).toBeTruthy();
  });

  it('does not render the elided-match warning when no match in the middle', () => {
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem(),
        preview: samplePreview({
          metadata: {
            byteCount: 2_500_000,
            charCount: 2_500_000,
            lineCount: 4_200,
            truncated: true,
            sensitive: false,
            fullContentAvailable: true,
            truncation: { kind: 'headAndTail', elidedBytes: 2_300_000 },
          },
        }),
        loading: false,
        errorMessage: undefined,
      },
    });
    expect(container.querySelector('[data-testid="preview-elided-match"]')).toBeNull();
  });

  it('offers the full body straight from the truncation notice in either view', async () => {
    const truncated = {
      byteCount: 2_500_000,
      charCount: 2_500_000,
      lineCount: 4_200,
      truncated: true,
      sensitive: false,
      fullContentAvailable: true,
      truncation: { kind: 'headAndTail' as const, elidedBytes: 2_300_000 },
    };
    const clickExpand = async (expanded: boolean): Promise<void> => {
      const onExpandBody = vi.fn();
      const { getByTestId } = render(PreviewPane, {
        props: {
          item: sampleItem(),
          preview: samplePreview({ metadata: truncated }),
          loading: false,
          errorMessage: undefined,
          expanded,
          onExpandBody,
        },
      });
      await fireEvent.click(getByTestId('preview-expand-button'));
      expect(onExpandBody).toHaveBeenCalledOnce();
      cleanup();
    };
    // The side pane no longer hides the button: the palette opens the
    // full-width view when it is used from there.
    await clickExpand(false);
    await clickExpand(true);
  });

  it('offers a retry after the preview fetch fails', async () => {
    const onRetry = vi.fn();
    const { getByRole } = render(PreviewPane, {
      props: {
        item: sampleItem(),
        preview: undefined,
        loading: false,
        errorMessage: 'preview unavailable',
        onRetry,
      },
    });
    expect(getByRole('alert').textContent).toContain('preview unavailable');
    await fireEvent.click(getByRole('button', { name: 'Try again' }));
    expect(onRetry).toHaveBeenCalledOnce();
  });

  it('steps between search matches in a long body and marks the current one', async () => {
    const scroll = vi.spyOn(Element.prototype, 'scrollIntoView').mockImplementation(() => {});
    const text = ['alpha needle', 'beta', 'gamma needle', 'delta needle'].join('\n');
    const { getByRole, getByTestId, container } = render(PreviewPane, {
      props: {
        item: sampleItem(),
        preview: samplePreview({ previewText: text }),
        loading: false,
        errorMessage: undefined,
        query: 'needle',
      },
    });
    expect(getByTestId('preview-match-position').textContent).toBe('3 matches');
    await fireEvent.click(getByRole('button', { name: 'Next match' }));
    expect(getByTestId('preview-match-position').textContent).toBe('1 / 3');
    expect(container.querySelector('mark.current')?.getAttribute('data-match')).toBe('0');
    await fireEvent.click(getByRole('button', { name: 'Previous match' }));
    // Wraps from the first match to the last.
    expect(getByTestId('preview-match-position').textContent).toBe('3 / 3');
    expect(container.querySelector('mark.current')?.getAttribute('data-match')).toBe('2');
    expect(scroll).toHaveBeenCalled();
    scroll.mockRestore();
  });

  it('scrolls the body to a first match below the fold, but not one already in view', async () => {
    // Lay the first match out 900px down in a long body and at the top of a
    // short one; jsdom has no layout of its own.
    const rect = vi
      .spyOn(HTMLElement.prototype, 'getBoundingClientRect')
      .mockImplementation(function (this: HTMLElement) {
        const wrap = this.closest<HTMLElement>('.body-wrap');
        const long = (wrap?.textContent?.length ?? 0) > 200;
        const top = this.dataset.match === '0' && long ? 900 - (wrap?.scrollTop ?? 0) : 0;
        return {
          top,
          bottom: top,
          left: 0,
          right: 0,
          width: 0,
          height: 0,
          x: 0,
          y: top,
        } as DOMRect;
      });
    const height = vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(300);
    const props = { item: sampleItem(), loading: false, errorMessage: undefined, query: 'needle' };
    const { container, rerender } = render(PreviewPane, {
      props: { ...props, preview: samplePreview({ previewText: 'needle near the top' }) },
    });
    await tick();
    const wrap = container.querySelector<HTMLElement>('.body-wrap');
    expect(wrap?.scrollTop).toBe(0);

    const deep = `${'line\n'.repeat(60)}needle`;
    await rerender({ ...props, preview: samplePreview({ previewText: deep }) });
    await vi.waitFor(() => expect(wrap?.scrollTop).toBe(800));

    // A slow refetch of the same body shows the loading state, which drops the
    // body's scroll; the body coming back reveals the match again.
    await rerender({ ...props, loading: true, preview: samplePreview({ previewText: deep }) });
    await rerender({ ...props, loading: false, preview: samplePreview({ previewText: deep }) });
    const back = container.querySelector<HTMLElement>('.body-wrap');
    await vi.waitFor(() => expect(back?.scrollTop).toBe(800));
    rect.mockRestore();
    height.mockRestore();
  });

  it('skips the match stepper for a short body with a single match', () => {
    const { queryByTestId } = render(PreviewPane, {
      props: {
        item: sampleItem(),
        preview: samplePreview({ previewText: 'one needle' }),
        loading: false,
        errorMessage: undefined,
        query: 'needle',
      },
    });
    expect(queryByTestId('preview-match-position')).toBeNull();
  });

  it('hides the expand button when fullContentAvailable is false (Sensitive / non-Public)', () => {
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem({ sensitivity: 'Secret' }),
        preview: samplePreview({
          metadata: {
            byteCount: 2_500_000,
            charCount: 2_500_000,
            lineCount: 4_200,
            truncated: true,
            sensitive: true,
            fullContentAvailable: false,
            truncation: { kind: 'headAndTail', elidedBytes: 2_300_000 },
          },
        }),
        loading: false,
        errorMessage: undefined,
        expanded: true,
      },
    });
    expect(container.querySelector('[data-testid="preview-expand-button"]')).toBeNull();
  });

  it('hides the expand button for non-text bodies even when truncated', () => {
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem({ kind: 'image' }),
        preview: samplePreview({
          previewText: '',
          body: { type: 'image', byteCount: 100 },
          metadata: {
            byteCount: 100,
            charCount: 0,
            lineCount: 0,
            truncated: true,
            sensitive: false,
            fullContentAvailable: true,
            truncation: { kind: 'headAndTail', elidedBytes: 64 },
          },
        }),
        loading: false,
        errorMessage: undefined,
        expanded: true,
      },
    });
    expect(container.querySelector('[data-testid="preview-expand-button"]')).toBeNull();
  });

  it('disables the expand button while expansion is in flight', () => {
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem(),
        preview: samplePreview({
          metadata: {
            byteCount: 2_500_000,
            charCount: 2_500_000,
            lineCount: 4_200,
            truncated: true,
            sensitive: false,
            fullContentAvailable: true,
            truncation: { kind: 'headAndTail', elidedBytes: 2_300_000 },
          },
        }),
        loading: false,
        errorMessage: undefined,
        expanded: true,
        expandedLoading: true,
      },
    });
    const btn = container.querySelector<HTMLButtonElement>('[data-testid="preview-expand-button"]');
    expect(btn).toBeTruthy();
    expect(btn?.disabled).toBe(true);
  });

  it('invokes onExpandBody with the entry id when the expand button is clicked', async () => {
    const onExpandBody = vi.fn();
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem(),
        preview: samplePreview({
          metadata: {
            byteCount: 2_500_000,
            charCount: 2_500_000,
            lineCount: 4_200,
            truncated: true,
            sensitive: false,
            fullContentAvailable: true,
            truncation: { kind: 'headAndTail', elidedBytes: 2_300_000 },
          },
        }),
        loading: false,
        errorMessage: undefined,
        expanded: true,
        onExpandBody,
      },
    });
    const btn = container.querySelector<HTMLButtonElement>('[data-testid="preview-expand-button"]');
    btn?.click();
    await Promise.resolve();
    expect(onExpandBody).toHaveBeenCalledWith('entry-id');
  });

  it('renders the expanded error message when expansion failed', () => {
    const { getByRole } = render(PreviewPane, {
      props: {
        item: sampleItem(),
        preview: samplePreview({
          metadata: {
            byteCount: 2_500_000,
            charCount: 2_500_000,
            lineCount: 4_200,
            truncated: true,
            sensitive: false,
            fullContentAvailable: true,
            truncation: { kind: 'headAndTail', elidedBytes: 2_300_000 },
          },
        }),
        loading: false,
        errorMessage: undefined,
        expanded: true,
        expandedErrorMessage: 'expansion blocked',
      },
    });
    expect(getByRole('alert').textContent).toMatch(/expansion blocked/);
  });

  it('lists the source app and rank reasons in the footer when available', () => {
    const { getByText, container } = render(PreviewPane, {
      props: {
        item: sampleItem({ sourceAppName: 'Safari', rankReasons: ['ExactMatch', 'Recent'] }),
        preview: samplePreview(),
        loading: false,
        errorMessage: undefined,
      },
    });
    expect(getByText('Safari')).toBeTruthy();
    // Reasons are rendered as localised labels, not raw enum variant names.
    const foot = container.querySelector('.foot')?.textContent ?? '';
    expect(foot).toMatch(/Exact, Recent/);
    expect(foot).not.toMatch(/ExactMatch/);
    // The strongest match reason rests outside Details, since compact result
    // rows no longer carry their reason chip.
    expect(
      container.querySelector('.foot .primary [data-testid="preview-match"]')?.textContent,
    ).toBe('Exact');
  });

  it('omits the match row for the recent listing', () => {
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem({ rankReasons: ['Recent'] }),
        preview: samplePreview(),
        loading: false,
        errorMessage: undefined,
      },
    });
    expect(container.querySelector('[data-testid="preview-match"]')).toBeNull();
  });

  it('folds the technical fields into a Details disclosure, keeping the source outside it', () => {
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem({ id: 'abc-123', sourceAppName: 'Safari' }),
        preview: samplePreview(),
        loading: false,
        errorMessage: undefined,
      },
    });
    const details = container.querySelector('[data-testid="preview-details"]');
    expect(details).toBeTruthy();
    // id / sensitivity / size / rank are diagnostics — they live inside the
    // collapsed disclosure, not in the resting footer.
    const detailsText = details?.textContent ?? '';
    expect(detailsText).toContain('abc-123');
    expect(detailsText).toMatch(/sensitivity/i);
    expect(detailsText).toMatch(/rank/i);
    // The source app rests at the bottom of the footer, outside the disclosure.
    const source = container.querySelector('[data-testid="preview-provenance"]');
    expect(source?.textContent).toContain('Safari');
    expect(details?.querySelector('dl')?.textContent).not.toContain('Safari');
  });

  it('lists the additional clipboard data as user-facing categories, excluding the primary kind', () => {
    // A file list that also carried an image render and a plain-text fallback:
    // the resting footer surfaces "Image, Text" (the extras), never the raw MIME
    // list and never echoing the primary's own "Files" category.
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem({
          kind: 'fileList',
          representationSummary: [
            { mimeType: 'text/uri-list', role: 'primary', byteCount: 40 },
            { mimeType: 'image/png', role: 'alternative', byteCount: 2000 },
            { mimeType: 'text/plain', role: 'plainFallback', byteCount: 20 },
          ],
        }),
        preview: samplePreview(),
        loading: false,
        errorMessage: undefined,
      },
    });
    // Surfaced at rest in the primary footer row, not buried in the collapsed
    // diagnostics disclosure.
    const primary = container.querySelector('.foot dl.primary')?.textContent ?? '';
    expect(primary).toContain('Additional clipboard data');
    expect(primary).toMatch(/Image, Text/);
    const details = container.querySelector('[data-testid="preview-details"]')?.textContent ?? '';
    expect(details).not.toMatch(/Additional clipboard data/);
    // No raw MIME labels leak through.
    expect(primary).not.toMatch(/PNG|Plain|uri-list/);
  });

  it('omits the additional-data row when nothing rides beyond the primary kind', () => {
    const { container } = render(PreviewPane, {
      props: {
        item: sampleItem({
          // Primary plus a same-category alternative: no new category to show.
          representationSummary: [
            { mimeType: 'text/plain', role: 'primary', byteCount: 5 },
            { mimeType: 'text/html', role: 'alternative', byteCount: 20 },
          ],
        }),
        preview: samplePreview(),
        loading: false,
        errorMessage: undefined,
      },
    });
    expect(container.querySelector('.foot')?.textContent).not.toMatch(/Additional clipboard data/);
  });

  it('explains the privacy outcome of a sensitive entry under the header', () => {
    const { getByTestId, unmount } = render(PreviewPane, {
      props: {
        item: sampleItem({ sensitivity: 'Private' }),
        preview: samplePreview(),
        loading: false,
        errorMessage: undefined,
      },
    });
    expect(getByTestId('preview-privacy').textContent).toBe(
      'Treated as private: the preview is masked and images get no thumbnail.',
    );
    unmount();
    const { queryByTestId } = render(PreviewPane, {
      props: {
        item: sampleItem({ sensitivity: 'Public' }),
        preview: samplePreview(),
        loading: false,
        errorMessage: undefined,
      },
    });
    expect(queryByTestId('preview-privacy')).toBeNull();
  });

  it('shows a resting sensitivity badge only for Secret/Blocked entries', () => {
    // Secret/Blocked get a warning chip at rest (matching the palette row);
    // every other value stays badge-less — including Private, which the palette
    // also leaves un-chipped — so the badge's absence never doubles as a
    // "Public" claim. The full value still lives in Details for every entry.
    const labels = { Secret: 'Masked', Blocked: 'Hidden' } as const;
    for (const sensitivity of ['Secret', 'Blocked'] as const) {
      const { container, unmount } = render(PreviewPane, {
        props: {
          item: sampleItem({ sensitivity }),
          preview: samplePreview(),
          loading: false,
          errorMessage: undefined,
        },
      });
      const badge = container.querySelector('[data-testid="preview-sensitivity"]');
      // The chip names the consequence, not the classifier's raw value.
      expect(badge?.textContent).toBe(labels[sensitivity]);
      expect(badge?.getAttribute('title')).toBeTruthy();
      // Still recorded in the collapsed diagnostics regardless of the badge.
      expect(container.querySelector('[data-testid="preview-details"]')?.textContent).toContain(
        sensitivity,
      );
      unmount();
    }
    for (const sensitivity of ['Public', 'Unknown', 'Private'] as const) {
      const { container, unmount } = render(PreviewPane, {
        props: {
          item: sampleItem({ sensitivity }),
          preview: samplePreview(),
          loading: false,
          errorMessage: undefined,
        },
      });
      expect(container.querySelector('[data-testid="preview-sensitivity"]')).toBeNull();
      unmount();
    }
  });

  it('names the language of a code body in its header', () => {
    const { getByTestId } = render(PreviewPane, {
      props: {
        item: sampleItem({ kind: 'code', language: 'rust' }),
        preview: samplePreview({
          kind: 'code',
          body: { type: 'code', text: 'fn main() {}', language: 'rust' },
        }),
        loading: false,
        errorMessage: undefined,
      },
    });
    expect(getByTestId('preview-kind').textContent).toBe('Rust');
  });

  it('shows a lone hex colour as a swatch with its value', () => {
    const { getByTestId } = render(PreviewPane, {
      props: {
        item: sampleItem({ kind: 'text', preview: '#91b4df', sensitivity: 'Public' }),
        preview: samplePreview({ previewText: '#91b4df', body: { type: 'text', text: '#91b4df' } }),
        loading: false,
        errorMessage: undefined,
      },
    });
    expect(getByTestId('preview-swatch').style.backgroundColor).toBe('rgb(145, 180, 223)');
  });

  it('confirms a copy on the button and offers none for a blocked entry', async () => {
    const onCopy = vi.fn(async () => true);
    const { findByRole, getByRole, queryByTestId, rerender } = render(PreviewPane, {
      props: {
        item: sampleItem({ sensitivity: 'Public' }),
        preview: samplePreview(),
        loading: false,
        errorMessage: undefined,
        onCopy,
      },
    });
    await fireEvent.click(getByRole('button', { name: 'Copy' }));
    expect(onCopy).toHaveBeenCalledExactlyOnceWith(sampleItem({ sensitivity: 'Public' }).id);
    // The palette stays open, so the button itself says the copy landed.
    expect(await findByRole('button', { name: 'Copied' })).toBeTruthy();
    await rerender({
      item: sampleItem({ sensitivity: 'Blocked' }),
      preview: samplePreview(),
      loading: false,
      errorMessage: undefined,
      onCopy,
    });
    expect(queryByTestId('preview-copy')).toBeNull();
  });

  it('leaves the copy button as it was when the copy fails', async () => {
    const onCopy = vi.fn(async () => false);
    const { getByRole, queryByRole } = render(PreviewPane, {
      props: {
        item: sampleItem({ sensitivity: 'Public' }),
        preview: samplePreview(),
        loading: false,
        errorMessage: undefined,
        onCopy,
      },
    });
    await fireEvent.click(getByRole('button', { name: 'Copy' }));
    await tick();
    expect(queryByRole('button', { name: 'Copied' })).toBeNull();
  });

  it('names a text body by its localized kind when the preview carries no title', () => {
    const { getByTestId } = render(PreviewPane, {
      props: {
        item: sampleItem({ kind: 'text' }),
        preview: samplePreview({ title: null }),
        loading: false,
        errorMessage: undefined,
      },
    });
    expect(getByTestId('preview-kind').textContent).toBe('Text');
  });

  it('shows no match stepper over a swatch', () => {
    const { queryByTestId, getByTestId } = render(PreviewPane, {
      props: {
        item: sampleItem({ kind: 'text', preview: '#111111', sensitivity: 'Public' }),
        preview: samplePreview({ previewText: '#111111', body: { type: 'text', text: '#111111' } }),
        loading: false,
        errorMessage: undefined,
        query: '1',
      },
    });
    expect(getByTestId('preview-swatch')).toBeTruthy();
    expect(queryByTestId('preview-match-position')).toBeNull();
  });

  describe('edit button', () => {
    it('opens text and code straight into the editor', async () => {
      const onEdit = vi.fn();
      const { getByTestId } = renderPane(sampleItem({ kind: 'code' }), onEdit);
      const button = getByTestId('preview-edit');
      expect(button.getAttribute('aria-label')).toBe('Edit text');
      await fireEvent.click(button);
      expect(onEdit).toHaveBeenCalledWith('entry-edit');
    });

    it('offers filling in a named pin with fields instead', async () => {
      const onEdit = vi.fn();
      const { getByTestId } = renderPane(
        sampleItem({ pinned: true, label: 'Greeting', preview: 'Hi {{name}}' }),
        onEdit,
      );
      await fireEvent.click(getByTestId('preview-edit'));
      expect(onEdit).toHaveBeenCalledWith('entry-fill-template');
    });

    it.each([
      ['a secret', sampleItem({ sensitivity: 'Secret' })],
      ['a blocked entry', sampleItem({ sensitivity: 'Blocked' })],
      ['an image', sampleItem({ kind: 'image' })],
      ['a URL', sampleItem({ kind: 'url' })],
    ])('is not offered for %s', (_label, item) => {
      const { queryByTestId } = renderPane(item);
      expect(queryByTestId('preview-edit')).toBeNull();
    });

    it('is not offered without a handler (rows multi-selected)', () => {
      const { queryByTestId } = render(PreviewPane, {
        props: { item: sampleItem(), preview: undefined, loading: false, errorMessage: undefined },
      });
      expect(queryByTestId('preview-edit')).toBeNull();
    });
  });
});
