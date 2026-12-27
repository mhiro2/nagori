// One kind of thing being counted: how many, and its wording with `{n}` in the
// place of the number. `many` is for counts other than one, in the languages
// that tell them apart.
type Counted = readonly [count: number, one: string, many?: string];

/// "1 image, 2 masked items": the kinds that occur, each with its count.
export const joinCounts = (locale: string, separator: string, counts: readonly Counted[]): string =>
  counts
    .filter(([count]) => count > 0)
    .map(([count, one, many = one]) =>
      (count === 1 ? one : many).replace('{n}', count.toLocaleString(locale)),
    )
    .join(separator);
