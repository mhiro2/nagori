// Whether the palette showing on screen is kept open (see
// `paletteKeepOpen.svelte`). Kept apart from the actions that change it so the
// palette session store can read it without importing them back.

export const keepOpenState = $state<{ kept: boolean }>({ kept: false });
