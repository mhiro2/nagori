// Whether the pointer was moved by hand. Engines also dispatch a mousemove at
// the old screen position when content moves under a resting pointer: a list
// scrolled by a key, new results landing, the window appearing. Rows must not
// answer those.

let last: string | undefined;
let resting = false;
let judged: { event: MouseEvent; moved: boolean } | undefined;

/// Whether `event` is the pointer moving. The same event may be asked about by
/// everyone it passes; events nobody asks about are not known to have moved it.
export const movedByHand = (event: MouseEvent): boolean => {
  if (judged?.event === event) return judged.moved;
  const at = `${event.screenX},${event.screenY}`;
  const moved = !resting && at !== last;
  last = at;
  resting = false;
  judged = { event, moved };
  return moved;
};

/// The window was just shown: wherever the pointer is found next is where it
/// already was.
export const pointerAtRest = (): void => {
  resting = true;
};
