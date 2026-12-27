// Ties the page to `previewIntent`: what the pointer does over the list, the
// preview and the clear space around them, and when the preview is in use.

import { searchState } from '../stores/searchQuery.svelte';
import { selectByIndex } from '../stores/searchSelection';
import { createHoverPath } from './hoverPath';
import { movedByHand } from './pointerMotion';
import {
  createPreviewIntent,
  type IntentRow,
  type PreviewIntent,
  type PreviewIntentState,
  SCROLL_QUIET_MS,
} from './previewIntent';
import { subscribe, TAURI_EVENTS } from './tauri';
import { textSelectionIn } from './textSelection';
import type { SearchResultDto } from './types';

const PREVIEW = '.floating-card';
const LIST = '.result-list';

/// Rows whose text is withheld are only looked at on request.
export const intentRow = (row: SearchResultDto | undefined): IntentRow | undefined =>
  row && { id: row.id, quiet: row.sensitivity !== 'Public' && row.sensitivity !== 'Unknown' };

const indexOf = (id: string | undefined): number =>
  searchState.results.findIndex((row) => row.id === id);

const cardOf = (event: Event): Element | null =>
  event.target instanceof Element ? event.target.closest(PREVIEW) : null;

type Options = {
  /// Runs `change`, which may take away the control that has the focus.
  apply: (change: () => void, before: PreviewIntentState['mode']) => void;
  /// The list's element for row `id`, if it has one now.
  rowElement: (id: string) => Element | null;
};

export type FloatingPreview = {
  readonly mode: PreviewIntentState['mode'];
  readonly target: string | undefined;
  /// Changes once the list has come to rest after scrolling.
  readonly scrolls: number;
  intent: PreviewIntent;
  /// The palette was shown or hidden: as if nothing had happened yet.
  reset: () => void;
  /// The pointer moved over a row; `take` highlights it, unless the pointer is
  /// only crossing it on the way to the preview.
  hover: (row: SearchResultDto, event: MouseEvent, take: () => void) => void;
  /// The preview's own dialog is up.
  setAsking: (asking: boolean) => void;
  /// Follow the pointer, scrolling and text marking in `root`.
  listen: (root: HTMLElement) => () => void;
};

export const createFloatingPreview = ({ apply, rowElement }: Options): FloatingPreview => {
  let state = $state.raw<PreviewIntentState>({ mode: 'closed', target: undefined });
  let scrolls = $state(0);
  const intent = createPreviewIntent((next) => apply(() => (state = next), state.mode));
  const path = createHoverPath();

  // What keeps the preview as it is. Text marked in it does until it was
  // copied or let go.
  let marked = false;
  let pressed = false;
  let asking = false;
  const updateHeld = (): void => intent.setHeld(marked || pressed || asking);

  const onDown = (event: MouseEvent): void => {
    if (!cardOf(event)) return;
    pressed = true;
    updateHeld();
  };
  const highlightShown = (): void => {
    if (
      state.target !== undefined &&
      searchState.results[searchState.selectedIndex]?.id !== state.target
    )
      selectByIndex(indexOf(state.target));
  };
  // What a control in the preview does is meant for the entry shown there, even
  // while a key moves the highlight on.
  const onClick = (event: MouseEvent): void => {
    if (cardOf(event) && intent.pointerOnPreview(true)) highlightShown();
  };
  const onUp = (): void => {
    pressed = false;
    updateHeld();
  };
  const setMarked = (next: boolean): void => {
    if (marked === next) return;
    marked = next;
    updateHeld();
  };
  const onCopy = (): void => setMarked(false);
  const away = (): void => {
    path.end();
    intent.pointerAway();
  };
  // A key takes over from the pointer.
  const onKey = (): void => path.end();

  const reset = (): void => {
    path.end();
    marked = false;
    pressed = false;
    intent.reset();
  };

  const hover: FloatingPreview['hover'] = (row, event, take) => {
    // Moving the highlight would swap away the text marked in the preview.
    if (intent.isHeld()) return;
    const card =
      state.mode === 'closed'
        ? undefined
        : document.querySelector(`${PREVIEW}:not(.unplaced)`)?.getBoundingClientRect();
    path.over({ x: event.clientX, y: event.clientY }, card, row.id === state.target, () => {
      // The list may have changed while the pointer rested.
      if (indexOf(row.id) === -1) return;
      take();
      const current = intentRow(searchState.results[indexOf(row.id)]);
      if (current) intent.pointerOnRow(current);
    });
  };

  const listen = (root: HTMLElement): (() => void) => {
    let pointer = { x: 0, y: 0 };
    const isUnderPointer = (id: string): boolean =>
      document
        .elementFromPoint(pointer.x, pointer.y)
        ?.closest('.result-row')
        ?.contains(rowElement(id)) === true;
    const inView = (id: string): boolean => {
      const row = rowElement(id)?.getBoundingClientRect();
      const list = root.querySelector(LIST)?.getBoundingClientRect();
      return (
        row !== undefined && list !== undefined && row.bottom > list.top && row.top < list.bottom
      );
    };
    const onMove = (event: MouseEvent): void => {
      if (!movedByHand(event) || !(event.target instanceof Element)) return;
      pointer = { x: event.clientX, y: event.clientY };
      if (cardOf(event)) {
        path.end();
        // A row crossed on the way is highlighted; Enter must paste what the
        // user is looking at.
        if (intent.pointerOnPreview() && event.buttons === 0) highlightShown();
      } else if (event.target.closest('.palette, .bridge')) {
        // Rows report themselves.
        if (!event.target.closest('.result-row')) path.end();
        intent.pointerOnPalette(!event.target.closest('.result-row, .bridge'));
      } else away();
    };
    const onSelectionChange = (): void =>
      setMarked(textSelectionIn(root.querySelector(PREVIEW)) !== undefined);
    let settling: ReturnType<typeof setTimeout> | undefined;
    const onScroll = (event: Event): void => {
      if (!(event.target instanceof Element) || !event.target.matches(LIST)) return;
      path.end();
      intent.scrolling();
      clearTimeout(settling);
      settling = setTimeout(() => {
        intent.scrolled(isUnderPointer);
        const gone = state.target !== undefined && !inView(state.target);
        if (gone && state.mode === 'automatic' && !intent.isHeld()) intent.close();
        scrolls += 1;
      }, SCROLL_QUIET_MS);
    };
    const page = document.documentElement;
    window.addEventListener('mousemove', onMove, true);
    window.addEventListener('mousedown', onDown, true);
    window.addEventListener('mouseup', onUp, true);
    window.addEventListener('click', onClick, true);
    window.addEventListener('keydown', onKey, true);
    window.addEventListener('copy', onCopy);
    page.addEventListener('mouseleave', away);
    root.addEventListener('scroll', onScroll, true);
    document.addEventListener('selectionchange', onSelectionChange);
    // Over the clear part of the window the page hears nothing.
    const off = subscribe<boolean>(TAURI_EVENTS.palettePointer, (over) => {
      if (!over) away();
    });
    return () => {
      window.removeEventListener('mousemove', onMove, true);
      window.removeEventListener('mousedown', onDown, true);
      window.removeEventListener('mouseup', onUp, true);
      window.removeEventListener('click', onClick, true);
      window.removeEventListener('keydown', onKey, true);
      window.removeEventListener('copy', onCopy);
      page.removeEventListener('mouseleave', away);
      root.removeEventListener('scroll', onScroll, true);
      document.removeEventListener('selectionchange', onSelectionChange);
      off();
      clearTimeout(settling);
      reset();
    };
  };

  return {
    get mode() {
      return state.mode;
    },
    get target() {
      return state.target;
    },
    get scrolls() {
      return scrolls;
    },
    intent,
    reset,
    hover,
    setAsking: (next) => {
      asking = next;
      updateHeld();
    },
    listen,
  };
};
