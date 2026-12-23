// Selection helpers operating on `searchState.selectedIndex`. Selection
// lives alongside `searchState.results` so it stays in lock-step with the
// list (a new query resets the cursor to 0, a same-query refresh keeps it on
// the selected entry); these helpers keep that mutation in one place.

import type { SearchResultDto } from '../lib/types';
import { clearFormatNotice } from './formatNotice';
import { canLoadMoreResults, loadMoreResults } from './searchPages.svelte';
import {
  expandPinnedSection,
  releaseCursorToTop,
  searchState,
  showAllPins,
  visiblePinnedCount,
} from './searchQuery.svelte';

const moveCursor = (index: number): void => {
  releaseCursorToTop();
  clearFormatNotice();
  searchState.selectedIndex = index;
};

export const selectNext = (): void => {
  if (searchState.results.length === 0) return;
  const next = searchState.selectedIndex + 1;
  if (next === searchState.results.length && canLoadMoreResults()) {
    // Not the end of the list yet: wait for the next rows instead of wrapping
    // around to the top.
    void loadMoreResults();
    return;
  }
  moveCursor(next % searchState.results.length);
};

// Moving up from the newest history row unfolds the pin section above it and
// lands on the last pin, so the pins sit one keystroke away without taking
// rows from the history when the palette opens. An open section that shows
// only its first pins lists the rest on the same keystroke, so every pin is
// reachable from the keyboard.
export const selectPrev = (): void => {
  if (searchState.selectedIndex === 0 && expandPinnedSection(true)) {
    moveCursor(searchState.selectedIndex - 1);
    return;
  }
  if (
    searchState.pinnedExpanded &&
    !searchState.pinnedShowAll &&
    searchState.selectedIndex === visiblePinnedCount() &&
    showAllPins()
  ) {
    moveCursor(searchState.selectedIndex - 1);
    return;
  }
  if (searchState.results.length === 0) return;
  const last = searchState.results.length - 1;
  moveCursor(searchState.selectedIndex === 0 ? last : searchState.selectedIndex - 1);
};

export const selectFirst = (): void => {
  moveCursor(0);
};

export const selectLast = (): void => {
  if (searchState.results.length === 0) return;
  moveCursor(searchState.results.length - 1);
};

export const selectByIndex = (index: number): void => {
  if (index < 0 || index >= searchState.results.length) return;
  moveCursor(index);
};

export const currentSelection = (): SearchResultDto | undefined =>
  searchState.results[searchState.selectedIndex];
