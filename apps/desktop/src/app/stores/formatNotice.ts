// A note from the format chord ("no other format", "formats could not be
// loaded") is about the row it was asked for, so it must not outlive that
// row: it clears when the cursor moves, when the palette is shown again, and
// on its own after a few seconds. Any other message that has replaced it in
// the meantime is left alone.

import { searchState } from './searchQuery.svelte';

const NOTICE_MS = 3000;

let shown: string | undefined;
let timer: ReturnType<typeof setTimeout> | undefined;

export const clearFormatNotice = (): void => {
  if (timer !== undefined) clearTimeout(timer);
  timer = undefined;
  if (shown !== undefined && searchState.errorMessage === shown) {
    searchState.errorMessage = undefined;
  }
  shown = undefined;
};

export const showFormatNotice = (message: string): void => {
  clearFormatNotice();
  shown = message;
  searchState.errorMessage = message;
  timer = setTimeout(clearFormatNotice, NOTICE_MS);
};
