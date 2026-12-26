// Moving from a row to its preview crosses other rows whenever the preview is
// not straight across. Such a path is told apart from a move to another row by
// where it points, so the rows crossed keep out of it while a move up or down
// the list answers at once.

type Point = { x: number; y: number };
type Target = { left: number; top: number; right: number; bottom: number };

// Lets a path that would just miss a corner through.
const MARGIN = 16;

/// Whether `at` lies between `from` and the near side of `target`: inside the
/// triangle from where the pointer left to that side's two corners.
export const headsFor = (from: Point, at: Point, target: Target): boolean => {
  const near = target.left > from.x ? target.left : target.right;
  const span = near - from.x;
  const made = at.x - from.x;
  // Not moved towards it, or already level with it.
  if (span === 0 || made / span <= 0 || made / span > 1) return false;
  const reach = made / span;
  const top = from.y + (target.top - MARGIN - from.y) * reach;
  const bottom = from.y + (target.bottom + MARGIN - from.y) * reach;
  return at.y >= top && at.y <= bottom;
};

/// A row crossed on such a path is taken all the same once the pointer rests
/// on it this long.
export const PATH_REST_MS = 120;

export type HoverPath = {
  /// The pointer moved over a row. `take` runs now, or once the pointer has
  /// come to rest when it is on its way to `target`.
  over: (at: Point, target: Target | undefined, onItsRow: boolean, take: () => void) => void;
  /// The pointer got there, or went elsewhere.
  end: () => void;
};

export const createHoverPath = (): HoverPath => {
  // Where the pointer last was on the row the target belongs to.
  let from: Point | undefined;
  let resting: ReturnType<typeof setTimeout> | undefined;
  const end = (): void => {
    clearTimeout(resting);
    resting = undefined;
  };
  return {
    over: (at, target, onItsRow, take) => {
      end();
      if (!onItsRow && target && from && headsFor(from, at, target)) {
        resting = setTimeout(() => {
          resting = undefined;
          from = at;
          take();
        }, PATH_REST_MS);
        return;
      }
      from = at;
      take();
    },
    end,
  };
};
