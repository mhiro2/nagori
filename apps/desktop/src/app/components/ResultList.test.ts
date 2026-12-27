import { cleanup, fireEvent, render, within } from '@testing-library/svelte';
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';

import { ROW_HEIGHT_PX } from '../lib/listWindow';
import type { SearchResultDto } from '../lib/types';
import { sampleSearchResult } from '../test-helpers/fixtures';
import ResultList from './ResultList.svelte';

beforeAll(() => {
  // jsdom does not implement Element.scrollIntoView; the list runs it inside
  // a $effect to keep the active row visible during keyboard navigation.
  Element.prototype.scrollIntoView = function () {};
});

const sample = (overrides: Partial<SearchResultDto> = {}): SearchResultDto =>
  sampleSearchResult({ id: 'id-1', preview: 'value', rankReasons: [], ...overrides });

const rows = (count: number): SearchResultDto[] =>
  Array.from({ length: count }, (_, i) => sample({ id: `id-${i}`, preview: `row ${i}` }));

// 1-based list positions of the rows in the DOM.
const positions = (container: HTMLElement): number[] =>
  [...container.querySelectorAll('[role="option"]')].map((row) =>
    Number(row.getAttribute('aria-posinset')),
  );
const scrollTo = async (container: HTMLElement, row: number): Promise<void> => {
  const list = container.querySelector('.result-list') as HTMLElement;
  list.scrollTop = row * ROW_HEIGHT_PX;
  await fireEvent.scroll(list);
};

afterEach(cleanup);

describe('ResultList', () => {
  it('renders the empty hint when items is empty', () => {
    const { getByRole, queryAllByRole } = render(ResultList, {
      props: {
        items: [],
        selectedIndex: 0,
        onSelect: () => {},
        onConfirm: () => {},
        emptyMessage: 'Nothing to see',
      },
    });

    const list = getByRole('listbox');
    expect(within(list).getByText('Nothing to see')).toBeTruthy();
    expect(queryAllByRole('option')).toHaveLength(0);
  });

  it('renders an option per item with the matching preview', () => {
    const items = [
      sample({ id: 'a', preview: 'alpha' }),
      sample({ id: 'b', preview: 'bravo' }),
      sample({ id: 'c', preview: 'charlie' }),
    ];

    const { getAllByRole, getByText } = render(ResultList, {
      props: { items, selectedIndex: 1, onSelect: () => {}, onConfirm: () => {} },
    });

    const options = getAllByRole('option');
    expect(options).toHaveLength(3);
    expect(getByText('alpha')).toBeTruthy();
    expect(getByText('bravo')).toBeTruthy();
    expect(getByText('charlie')).toBeTruthy();
  });

  it('marks the selectedIndex item with the .selected class', () => {
    const items = [sample({ id: 'a' }), sample({ id: 'b' }), sample({ id: 'c' })];

    const { getAllByRole } = render(ResultList, {
      props: { items, selectedIndex: 2, onSelect: () => {}, onConfirm: () => {} },
    });

    const options = getAllByRole('option');
    expect(options[0]?.classList.contains('selected')).toBe(false);
    expect(options[1]?.classList.contains('selected')).toBe(false);
    expect(options[2]?.classList.contains('selected')).toBe(true);
  });

  it('forwards locked to every row for reference-mode styling', () => {
    const items = [sample({ id: 'a' }), sample({ id: 'b' })];
    const { container } = render(ResultList, {
      props: { items, selectedIndex: 0, locked: true, onSelect: () => {}, onConfirm: () => {} },
    });
    expect(container.querySelectorAll('.result-row.locked')).toHaveLength(2);
  });

  it('keeps the cursor and the multi-selection on separate attributes', () => {
    const items = [sample({ id: 'a' }), sample({ id: 'b' }), sample({ id: 'c' })];
    const { getByRole, getAllByRole } = render(ResultList, {
      props: {
        items,
        selectedIndex: 1,
        multiSelected: new Set(['c']),
        listboxId: 'results',
        onSelect: () => {},
        onConfirm: () => {},
      },
    });
    const listbox = getByRole('listbox', { name: 'Clipboard history' });
    expect(listbox.id).toBe('results');
    expect(listbox.getAttribute('aria-multiselectable')).toBe('true');
    const options = getAllByRole('option');
    // `aria-selected` reports the multi-selection only; the highlighted row is
    // the single tab stop (roving tabindex) and the combobox's active
    // descendant, so a screen reader never hears the cursor as "selected".
    expect(options.map((o) => o.getAttribute('aria-selected'))).toEqual(['false', 'false', 'true']);
    expect(options.map((o) => o.getAttribute('tabindex'))).toEqual(['-1', '0', '-1']);
    expect(options[1]?.id).toBe('result-option-b');
  });

  it('keeps the selected row in view when scrolled back to the top', () => {
    // A reopen selects the newest history row below the pins; jumping to the
    // top must not leave that row out of sight in a short list.
    const items = [sample({ id: 'p1', pinned: true }), sample({ id: 'h1' }), sample({ id: 'h2' })];
    const spy = vi.spyOn(Element.prototype, 'scrollIntoView');
    const { component, container } = render(ResultList, {
      props: { items, selectedIndex: 1, onSelect: () => {}, onConfirm: () => {} },
    });
    spy.mockClear();
    component.scrollToTop();
    const rowEls = container.querySelectorAll('.result-item');
    expect(spy).toHaveBeenCalledTimes(1);
    expect(spy.mock.contexts[0]).toBe(rowEls[1]);
    spy.mockRestore();
  });

  it('auto-scrolls for navigation, new queries, and a moved selection on refresh', async () => {
    const itemsA = [sample({ id: 'a' }), sample({ id: 'b' }), sample({ id: 'c' })];
    const spy = vi.spyOn(Element.prototype, 'scrollIntoView');
    const { rerender, container } = render(ResultList, {
      props: {
        items: itemsA,
        selectedIndex: 0,
        appliedQuery: 'q',
        onSelect: () => {},
        onConfirm: () => {},
      },
    });
    // Initial mount reads as a new query (undefined -> 'q'); ignore that run.
    spy.mockClear();

    // Navigation: same array reference, the cursor moved -> keep it visible.
    await rerender({
      items: itemsA,
      selectedIndex: 2,
      appliedQuery: 'q',
      onSelect: () => {},
      onConfirm: () => {},
    });
    expect(spy).toHaveBeenCalled();
    spy.mockClear();

    // Same-query refresh (pin/delete/clipboard) that keeps the cursor on the
    // same row: the array is replaced but nothing moved -> leave the scroll
    // position.
    await rerender({
      items: [sample({ id: 'a' }), sample({ id: 'b' }), sample({ id: 'c' })],
      selectedIndex: 2,
      appliedQuery: 'q',
      onSelect: () => {},
      onConfirm: () => {},
    });
    expect(spy).not.toHaveBeenCalled();
    spy.mockClear();

    // Same-query refresh where a new capture pushed the selected entry down a
    // row -> keep the entry the next Enter acts on in view.
    await rerender({
      items: [sample({ id: 'n' }), sample({ id: 'a' }), sample({ id: 'b' }), sample({ id: 'c' })],
      selectedIndex: 3,
      appliedQuery: 'q',
      onSelect: () => {},
      onConfirm: () => {},
    });
    expect(spy).toHaveBeenCalled();
    spy.mockClear();

    // New query: jump to the top of the fresh result set. The first row
    // scrolls the list all the way up (past any section header above it).
    const list = container.querySelector<HTMLElement>('.result-list');
    if (list) list.scrollTop = 40;
    await rerender({
      items: [sample({ id: 'x' })],
      selectedIndex: 0,
      appliedQuery: 'qq',
      onSelect: () => {},
      onConfirm: () => {},
    });
    expect(list?.scrollTop).toBe(0);
    spy.mockRestore();
  });

  it('keeps navigation and hover selection correct far down a long list', async () => {
    const items = Array.from({ length: 200 }, (_, i) =>
      sample({ id: `id-${i}`, preview: `row ${i}` }),
    );
    const spy = vi.spyOn(Element.prototype, 'scrollIntoView');
    const onSelect = vi.fn();
    const { rerender, container } = render(ResultList, {
      props: { items, selectedIndex: 0, appliedQuery: 'q', onSelect, onConfirm: () => {} },
    });
    spy.mockClear();

    // Arrow far down the list: same array, cursor moved -> scroll into view.
    await rerender({ items, selectedIndex: 150, appliedQuery: 'q', onSelect, onConfirm: () => {} });
    expect(spy).toHaveBeenCalled();
    expect(container.querySelector('.result-item.selected')?.textContent).toContain('row 150');

    // Hovering a row there still drives selection through onSelect.
    await scrollTo(container, 170);
    const hovered = document.getElementById('result-option-id-180') as Element;
    await fireEvent.mouseMove(hovered, { screenX: 10, screenY: 20 });
    expect(onSelect).toHaveBeenCalledWith(180);
    spy.mockRestore();
  });

  it('offers to load more rows when the page filled up', async () => {
    const items = rows(50);
    const onLoadMore = vi.fn();
    const { getByRole, getByText } = render(ResultList, {
      props: {
        items,
        selectedIndex: 0,
        onSelect: () => {},
        onConfirm: () => {},
        canLoadMore: true,
        onLoadMore,
      },
    });
    expect(getByText('Showing the top 50 entries.')).toBeTruthy();
    // A list the user has not moved through costs no further page.
    expect(onLoadMore).not.toHaveBeenCalled();
    // The footer sits outside the listbox so the listbox only owns options.
    const button = getByRole('button', { name: 'Show more' });
    expect(within(getByRole('listbox')).queryByRole('button', { name: 'Show more' })).toBeNull();
    await fireEvent.click(button);
    expect(onLoadMore).toHaveBeenCalledTimes(1);
  });

  it('offers a full-history search below a quick-search list', async () => {
    const onSearchFullHistory = vi.fn();
    const props = {
      items: [sample({ id: 'a' })],
      selectedIndex: 0,
      onSelect: () => {},
      onConfirm: () => {},
      onSearchFullHistory,
    };
    const { getByRole, getByText, queryByRole, rerender } = render(ResultList, {
      props: { ...props, canSearchFullHistory: true },
    });
    expect(getByText('Not in this list?')).toBeTruthy();
    const button = getByRole('button', { name: 'Search all history' });
    expect(
      within(getByRole('listbox')).queryByRole('button', { name: 'Search all history' }),
    ).toBeNull();
    await fireEvent.click(button);
    expect(onSearchFullHistory).toHaveBeenCalledTimes(1);

    await rerender({ ...props, canSearchFullHistory: false });
    expect(queryByRole('button', { name: 'Search all history' })).toBeNull();
  });

  it('suggests narrowing the search once the cap is reached', () => {
    const { getByText, queryByRole } = render(ResultList, {
      props: {
        items: [sample({ id: 'a' })],
        selectedIndex: 0,
        onSelect: () => {},
        onConfirm: () => {},
        limitReached: true,
      },
    });
    expect(getByText(/Refine the search or use filters/)).toBeTruthy();
    expect(queryByRole('button', { name: 'Show more' })).toBeNull();
  });

  it('hides the footer while every match fits on the page', () => {
    const { queryByText } = render(ResultList, {
      props: {
        items: [sample({ id: 'a' })],
        selectedIndex: 0,
        onSelect: () => {},
        onConfirm: () => {},
      },
    });
    expect(queryByText(/Showing the top/)).toBeNull();
  });

  it('moves focus to the first new row when the last page removes Show more', async () => {
    const base = { selectedIndex: 0, onSelect: () => {}, onConfirm: () => {} };
    const { getByRole, getAllByRole, rerender } = render(ResultList, {
      props: { ...base, items: rows(2), canLoadMore: true, onLoadMore: () => {} },
    });
    const button = getByRole('button', { name: 'Show more' });
    button.focus();
    await fireEvent.click(button);
    await rerender({ ...base, items: rows(3), canLoadMore: false, limitReached: false });
    expect(document.activeElement).toBe(getAllByRole('option')[2]);
  });

  it('announces the page count through a live region', () => {
    const { getByRole } = render(ResultList, {
      props: {
        items: [sample({ id: 'a' })],
        selectedIndex: 0,
        onSelect: () => {},
        onConfirm: () => {},
        canLoadMore: true,
      },
    });
    expect(getByRole('status').textContent).toContain('Showing the top 1 entries.');
  });

  it('focuses a new row even when the re-rank inserts it above the old end', async () => {
    const base = { selectedIndex: 0, onSelect: () => {}, onConfirm: () => {} };
    const before = [sample({ id: 'a' }), sample({ id: 'b' })];
    const { getByRole, getAllByRole, rerender } = render(ResultList, {
      props: { ...base, items: before, canLoadMore: true, onLoadMore: () => {} },
    });
    const button = getByRole('button', { name: 'Show more' });
    button.focus();
    await fireEvent.click(button);
    const after = [
      sample({ id: 'a' }),
      sample({ id: 'new', preview: 'fresh' }),
      sample({ id: 'b' }),
    ];
    await rerender({ ...base, items: after, canLoadMore: false, paged: true });
    expect(document.activeElement).toBe(getAllByRole('option')[1]);
  });

  it('announces the final count when the last page comes back short', () => {
    const { getByRole, queryByRole } = render(ResultList, {
      props: {
        items: [sample({ id: 'a' }), sample({ id: 'b' })],
        selectedIndex: 0,
        onSelect: () => {},
        onConfirm: () => {},
        paged: true,
      },
    });
    expect(getByRole('status').textContent).toContain('Showing all 2 entries.');
    expect(queryByRole('button', { name: 'Show more' })).toBeNull();
  });
});

describe('ResultList hover selection', () => {
  it('ignores a drag that crosses the list with the button held', async () => {
    const onSelect = vi.fn();
    const { getAllByRole } = render(ResultList, {
      props: {
        items: [sample({ id: 'a' }), sample({ id: 'b' })],
        selectedIndex: 0,
        onSelect,
        onConfirm: () => {},
      },
    });
    const second = getAllByRole('option')[1] as Element;
    await fireEvent.mouseMove(second, { screenX: 100, screenY: 200, buttons: 1 });
    expect(onSelect).not.toHaveBeenCalled();
    // Released over the row: the next move is a hover again.
    await fireEvent.mouseMove(second, { screenX: 101, screenY: 200 });
    expect(onSelect).toHaveBeenCalledWith(1);
  });

  it('ignores pointer events that arrive without the pointer moving', async () => {
    const items = [sample({ id: 'a' }), sample({ id: 'b' }), sample({ id: 'c' })];
    const onSelect = vi.fn();
    const { getAllByRole, rerender } = render(ResultList, {
      props: { items, selectedIndex: 0, onSelect, onConfirm: () => {} },
    });
    const options = getAllByRole('option');
    await fireEvent.mouseMove(options[1] as Element, { screenX: 100, screenY: 200 });
    expect(onSelect).toHaveBeenLastCalledWith(1);
    await rerender({ items, selectedIndex: 1, onSelect, onConfirm: () => {} });

    // The keyboard moves the selection on and the list scrolls under the
    // resting pointer: the engine's synthetic move at the same position must
    // not pull the selection back to the row now under the cursor.
    await rerender({ items, selectedIndex: 2, onSelect, onConfirm: () => {} });
    onSelect.mockClear();
    await fireEvent.mouseMove(options[0] as Element, { screenX: 100, screenY: 200 });
    expect(onSelect).not.toHaveBeenCalled();

    // A real move selects again.
    await fireEvent.mouseMove(options[0] as Element, { screenX: 100, screenY: 230 });
    expect(onSelect).toHaveBeenCalledWith(0);
  });
});

describe('ResultList pin section', () => {
  it('shows a pin section header only when the listing has pins', () => {
    const { queryByTestId, unmount } = render(ResultList, {
      props: {
        items: [sample({ id: 'h1' })],
        selectedIndex: 0,
        onSelect: () => {},
        onConfirm: () => {},
      },
    });
    expect(queryByTestId('pinned-section-toggle')).toBeNull();
    unmount();

    const onTogglePinned = vi.fn();
    const { getByTestId } = render(ResultList, {
      props: {
        items: [sample({ id: 'h1' })],
        selectedIndex: 0,
        onSelect: () => {},
        onConfirm: () => {},
        pinnedCount: 3,
        onTogglePinned,
      },
    });
    const toggle = getByTestId('pinned-section-toggle');
    expect(toggle.getAttribute('aria-expanded')).toBe('false');
    expect(toggle.textContent).toContain('3');
    void fireEvent.click(toggle);
    expect(onTogglePinned).toHaveBeenCalledOnce();
  });

  it('separates the open pin section from the history and counts only the history page', () => {
    const items = [
      sample({ id: 'p1', pinned: true }),
      sample({ id: 'p2', pinned: true }),
      ...rows(50),
    ];
    const { getByTestId, getAllByRole, container } = render(ResultList, {
      props: {
        items,
        selectedIndex: 0,
        onSelect: () => {},
        onConfirm: () => {},
        pinnedCount: 2,
        pinnedExpanded: true,
        pinnedShown: 2,
        canLoadMore: true,
      },
    });
    expect(getByTestId('pinned-section-toggle').getAttribute('aria-expanded')).toBe('true');
    expect(getAllByRole('option')).toHaveLength(52);
    // The heading sits right before the first history row.
    const heading = getByTestId('history-section-heading');
    expect(heading.nextElementSibling?.querySelector('[role="option"]')?.id ?? '').not.toBe('');
    const options = container.querySelectorAll('.result-item');
    expect(
      heading.compareDocumentPosition(options[1] as Node) & Node.DOCUMENT_POSITION_PRECEDING,
    ).toBeTruthy();
    expect(
      heading.compareDocumentPosition(options[2] as Node) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
    expect(container.querySelector('.limit-notice')?.textContent).toContain('50');
  });

  it('offers the pins past the first few from the pin header', async () => {
    const onShowAllPins = vi.fn();
    const items = [
      sample({ id: 'p1', pinned: true }),
      sample({ id: 'p2', pinned: true }),
      sample({ id: 'p3', pinned: true }),
      ...rows(2),
    ];
    const { getByTestId } = render(ResultList, {
      props: {
        items,
        selectedIndex: 3,
        onSelect: () => {},
        onConfirm: () => {},
        pinnedCount: 7,
        pinnedExpanded: true,
        pinnedShown: 3,
        onShowAllPins,
      },
    });
    const showAll = getByTestId('pinned-show-all');
    expect(showAll.textContent).toBe('Show all (4 more)');
    // A real control beside the header, outside the listbox and its hidden
    // history heading.
    expect(showAll.closest('[aria-hidden="true"]')).toBeNull();
    expect(showAll.closest('[role="listbox"]')).toBeNull();
    expect(getByTestId('pinned-section-toggle').parentElement).toBe(showAll.parentElement);
    await fireEvent.click(showAll);
    expect(onShowAllPins).toHaveBeenCalledOnce();
  });
  it('hands focus to the highlighted row when the focused header goes away', async () => {
    const props = {
      items: [sample({ id: 'h1' }), sample({ id: 'h2' })],
      selectedIndex: 1,
      onSelect: () => {},
      onConfirm: () => {},
      pinnedCount: 1,
    };
    const { getByTestId, rerender, container } = render(ResultList, { props });
    getByTestId('pinned-section-toggle').focus();
    await rerender({ ...props, pinnedCount: 0 });
    expect(document.activeElement).toBe(container.querySelectorAll('.result-item')[1]);
  });
  it('points to search once the open section holds the most pins listed', () => {
    const props = {
      items: [sample({ id: 'p1', pinned: true }), sample({ id: 'h1' })],
      selectedIndex: 0,
      onSelect: () => {},
      onConfirm: () => {},
      pinnedCount: 1,
      pinnedExpanded: true,
    };
    const { queryByTestId, getByTestId, unmount } = render(ResultList, { props });
    expect(queryByTestId('pinned-section-capped')).toBeNull();
    unmount();
    render(ResultList, { props: { ...props, pinnedCapped: true } });
    const note = getByTestId('pinned-section-capped');
    expect(getByTestId('pinned-section-toggle').getAttribute('aria-describedby')).toBe(note.id);
  });
  it('explains instead of folding while selected pins hold the section open', () => {
    const { getByTestId } = render(ResultList, {
      props: {
        items: [sample({ id: 'p1', pinned: true }), sample({ id: 'h1' })],
        selectedIndex: 0,
        onSelect: () => {},
        onConfirm: () => {},
        pinnedCount: 1,
        pinnedExpanded: true,
        pinnedHeld: true,
      },
    });
    const toggle = getByTestId('pinned-section-toggle');
    expect(toggle.getAttribute('aria-disabled')).toBe('true');
    expect(toggle.getAttribute('title')).toContain('Clear the selection');
    const describedBy = toggle.getAttribute('aria-describedby') ?? '';
    expect(document.getElementById(describedBy)?.textContent).toContain('Clear the selection');
  });

  it('asks for more rows near the end, by scrolling or with the cursor', async () => {
    const onLoadMore = vi.fn();
    const base = { onSelect: () => {}, onConfirm: () => {}, canLoadMore: true, onLoadMore };
    const { container, rerender } = render(ResultList, {
      props: { ...base, items: rows(100), selectedIndex: 0 },
    });
    await scrollTo(container, 50);
    expect(onLoadMore).not.toHaveBeenCalled();
    await scrollTo(container, 90);
    expect(onLoadMore).toHaveBeenCalledTimes(1);

    await scrollTo(container, 0);
    await rerender({ ...base, items: rows(100), selectedIndex: 95 });
    expect(onLoadMore).toHaveBeenCalledTimes(2);

    // After a failure only the button asks again.
    await rerender({ ...base, items: rows(100), selectedIndex: 96, loadFailed: true });
    expect(onLoadMore).toHaveBeenCalledTimes(2);
    expect(container.textContent).toContain("More entries couldn't be loaded.");
  });

  it('does not read on for a new query because the previous list was scrolled', async () => {
    const onLoadMore = vi.fn();
    const base = { onSelect: () => {}, onConfirm: () => {}, selectedIndex: 0, onLoadMore };
    const { container, rerender } = render(ResultList, {
      props: { ...base, items: rows(200), appliedQuery: 'one' },
    });
    await scrollTo(container, 190);
    await rerender({ ...base, items: rows(50), appliedQuery: 'two', canLoadMore: true });
    expect(onLoadMore).not.toHaveBeenCalled();
  });

  it('reports the rows close to view', async () => {
    const onVisibleRows = vi.fn();
    const { container } = render(ResultList, {
      props: {
        items: rows(1000),
        selectedIndex: 0,
        onSelect: () => {},
        onConfirm: () => {},
        onVisibleRows,
      },
    });
    await scrollTo(container, 500);
    const [first, end] = onVisibleRows.mock.lastCall as [number, number];
    expect(first).toBeLessThan(500);
    expect(end).toBeGreaterThan(500);
  });

  describe('with thousands of rows', () => {
    const base = { onSelect: () => {}, onConfirm: () => {} };
    it('keeps only the rows near the viewport in the DOM', async () => {
      const { container } = render(ResultList, {
        props: { ...base, items: rows(5000), selectedIndex: 0 },
      });
      expect(positions(container).length).toBeLessThan(100);

      await scrollTo(container, 3000);
      const shown = positions(container);
      expect(shown.length).toBeLessThan(100);
      expect(shown).toContain(3001);
      // The selected row stays, so `aria-activedescendant` still resolves.
      expect(shown[0]).toBe(1);
    });

    it('holds the space of the rows it leaves out', async () => {
      const { container } = render(ResultList, {
        props: { ...base, items: rows(5000), selectedIndex: 4000, pinnedCount: 0 },
      });
      await scrollTo(container, 2000);
      const gaps = [...container.querySelectorAll<HTMLElement>('.result-row')].map(
        (row) => Number.parseFloat(row.style.marginTop) || 0,
      );
      const tail = Number.parseFloat(
        (container.querySelector('.result-options') as HTMLElement).style.paddingBottom,
      );
      const total = gaps.reduce((sum, gap) => sum + gap + ROW_HEIGHT_PX, tail);
      expect(total).toBe(5000 * ROW_HEIGHT_PX);
    });

    it('tells assistive technology how long the list is', () => {
      const { getAllByRole } = render(ResultList, {
        props: { ...base, items: rows(5000), selectedIndex: 0 },
      });
      expect(getAllByRole('option')[4]!.getAttribute('aria-setsize')).toBe('5000');
    });

    it('moves focus along when the focused row leaves the DOM', async () => {
      const items = rows(5000);
      const { container, rerender } = render(ResultList, {
        props: { ...base, items, selectedIndex: 0 },
      });
      document.getElementById('result-option-id-0')!.focus();
      await scrollTo(container, 3000);
      await rerender({ ...base, items, selectedIndex: 1500 });
      expect(document.getElementById('result-option-id-0')).toBeNull();
      expect(document.activeElement?.id).toBe('result-option-id-1500');
    });

    it('keeps the heading below the pins wherever the list is scrolled to', async () => {
      const { container, getByTestId } = render(ResultList, {
        props: {
          ...base,
          items: rows(5000),
          selectedIndex: 3,
          pinnedCount: 3,
          pinnedShown: 3,
          pinnedExpanded: true,
        },
      });
      await scrollTo(container, 3000);
      expect(getByTestId('history-section-heading').style.marginTop).toBe('120px');
      expect(positions(container)[0]).toBe(4);
    });
  });
});
