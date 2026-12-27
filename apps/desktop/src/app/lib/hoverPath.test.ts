import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { createHoverPath, headsFor, PATH_REST_MS } from './hoverPath';

const RIGHT = { left: 500, top: 100, right: 800, bottom: 400 };
const LEFT = { left: -400, top: 100, right: -20, bottom: 400 };

describe('headsFor', () => {
  it.each([
    ['straight across', { x: 300, y: 250 }, true],
    ['down to its lower corner', { x: 350, y: 320 }, true],
    ['up to its upper corner', { x: 350, y: 180 }, true],
    ['straight down the list', { x: 201, y: 290 }, false],
    ['away from it', { x: 150, y: 250 }, false],
    ['far below it', { x: 300, y: 390 }, false],
  ])('%s', (_, at, expected) => {
    expect(headsFor({ x: 200, y: 250 }, at, RIGHT)).toBe(expected);
  });

  it('works the same towards the left', () => {
    expect(headsFor({ x: 200, y: 250 }, { x: 100, y: 300 }, LEFT)).toBe(true);
    expect(headsFor({ x: 200, y: 250 }, { x: 300, y: 300 }, LEFT)).toBe(false);
  });
});

describe('createHoverPath', () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it('takes a row at once unless it is crossed on the way', () => {
    const path = createHoverPath();
    const take = vi.fn();
    path.over({ x: 200, y: 250 }, undefined, false, take);
    path.over({ x: 200, y: 250 }, RIGHT, true, take);
    path.over({ x: 200, y: 290 }, RIGHT, false, take);
    expect(take).toHaveBeenCalledTimes(3);
  });

  it('takes a row crossed on the way only once the pointer rests on it', () => {
    const path = createHoverPath();
    const [own, crossed, last] = [vi.fn(), vi.fn(), vi.fn()];
    path.over({ x: 200, y: 250 }, RIGHT, true, own);
    // Slowly, too: every move starts the rest again.
    for (let x = 240; x < 440; x += 20) {
      path.over({ x, y: 250 + (x - 200) / 4 }, RIGHT, false, crossed);
      vi.advanceTimersByTime(PATH_REST_MS - 1);
    }
    path.end();
    vi.advanceTimersByTime(1000);
    expect(crossed).not.toHaveBeenCalled();
    path.over({ x: 300, y: 290 }, RIGHT, false, last);
    vi.advanceTimersByTime(PATH_REST_MS);
    expect(last).toHaveBeenCalledOnce();
    expect(vi.getTimerCount()).toBe(0);
  });
});
