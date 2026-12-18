// Entry-size ceilings, fixed by the backend rather than set by the user.

// Mirrors `nagori_core::limits::MAX_ENTRY_SIZE_BYTES` (768 KiB): a text entry
// has to fit the IPC frame after JSON escaping, so the backend refuses more.
export const MAX_TEXT_ENTRY_SIZE_BYTES = 768 * 1024;
