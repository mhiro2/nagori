import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import {
  createPreviewIntent,
  FOLLOW_MS,
  HOVER_OPEN_MS,
  type IntentRow,
  KEY_OPEN_MS,
  LEAVE_MS,
  type PreviewIntentState,
  SCROLL_QUIET_MS,
} from './previewIntent';

const row = (id: string, quiet = false): IntentRow => ({ id, quiet });
const [a, b, c, secret] = [row('a'), row('b'), row('c'), row('secret', true)] as const;

const setup = () => {
  const seen: string[] = [];
  let state: PreviewIntentState = { mode: 'closed', target: undefined };
  const intent = createPreviewIntent((next) => {
    state = next;
    seen.push(`${next.mode}:${next.target ?? ''}`);
  });
  return {
    intent,
    seen,
    now: () => `${state.mode}:${state.target ?? ''}`,
    // As the palette does it: the row is highlighted, then reported.
    hover: (next: IntentRow) => {
      intent.pointerOnRow(next);
      intent.highlighted(next);
    },
    key: (next: IntentRow) => {
      intent.keyOnRow(next);
      intent.highlighted(next);
    },
  };
};
const wait = (ms: number): void => void vi.advanceTimersByTime(ms);
const openByHover = (s: ReturnType<typeof setup>, on: IntentRow = a): void => {
  s.hover(on);
  wait(HOVER_OPEN_MS);
};

describe('previewIntent', () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it('stays closed until something is chosen', () => {
    const s = setup();
    s.intent.highlighted(a);
    wait(5000);
    expect(s.now()).toBe('closed:');
  });

  it('opens once the pointer has rested on a row, not before', () => {
    const s = setup();
    s.hover(a);
    wait(HOVER_OPEN_MS - 1);
    expect(s.now()).toBe('closed:');
    wait(1);
    expect(s.now()).toBe('automatic:a');
  });

  it('counts the rest from arriving on the row, however the pointer moves on it', () => {
    const s = setup();
    s.hover(a);
    wait(HOVER_OPEN_MS - 50);
    s.hover(a);
    wait(50);
    expect(s.now()).toBe('automatic:a');
  });

  it('shows only the last of many rows crossed', () => {
    const s = setup();
    for (let n = 0; n < 100; n += 1) {
      s.hover(row(`r${n}`));
      wait(20);
    }
    wait(HOVER_OPEN_MS);
    expect(s.seen).toEqual(['automatic:r99']);
    s.intent.close();
    s.seen.length = 0;
    for (let n = 0; n < 100; n += 1) {
      s.key(row(`k${n}`));
      wait(30);
    }
    wait(KEY_OPEN_MS);
    expect(s.seen).toEqual(['automatic:k99']);
  });

  it('follows to another row sooner than it opens', () => {
    const s = setup();
    openByHover(s);
    s.hover(b);
    wait(FOLLOW_MS - 1);
    expect(s.now()).toBe('automatic:a');
    wait(1);
    expect(s.now()).toBe('automatic:b');
  });

  it('lets the later of key and pointer decide', () => {
    const s = setup();
    s.hover(a);
    wait(HOVER_OPEN_MS - 1);
    s.key(b);
    wait(KEY_OPEN_MS);
    expect(s.now()).toBe('automatic:b');
    wait(1000);
    expect(s.now()).toBe('automatic:b');
  });

  it('forgets a row left again for the one already shown', () => {
    const s = setup();
    openByHover(s);
    s.hover(b);
    s.hover(a);
    wait(1000);
    expect(s.seen).toEqual(['automatic:a']);
  });

  it('waits for the list to stop scrolling', () => {
    const s = setup();
    s.hover(a);
    for (let n = 0; n < 10; n += 1) {
      wait(HOVER_OPEN_MS - 1);
      s.intent.scrolling();
    }
    expect(s.now()).toBe('closed:');
    s.hover(b);
    wait(SCROLL_QUIET_MS + HOVER_OPEN_MS - 1);
    expect(s.now()).toBe('closed:');
    wait(1);
    expect(s.now()).toBe('automatic:b');
  });

  it('does not open for what typing or a refresh puts under the highlight', () => {
    const s = setup();
    s.hover(a);
    s.intent.dropAutomatic();
    s.intent.highlighted(b);
    wait(1000);
    expect(s.now()).toBe('closed:');
    // Replaced or deleted while waiting.
    s.hover(c);
    s.intent.highlighted(b);
    wait(1000);
    expect(s.now()).toBe('closed:');
  });

  it('closes when its row goes, but follows the highlight if opened by hand', () => {
    const s = setup();
    openByHover(s);
    s.intent.highlighted(b);
    expect(s.now()).toBe('closed:');
    s.intent.toggle(b);
    s.intent.highlighted(c);
    expect(s.now()).toBe('manual:c');
    s.intent.highlighted(undefined);
    expect(s.now()).toBe('manual:');
  });

  it('goes a little after the pointer leaves, unless it comes back', () => {
    const s = setup();
    openByHover(s);
    s.intent.pointerAway();
    wait(LEAVE_MS - 1);
    s.intent.pointerOnPreview();
    wait(1000);
    expect(s.now()).toBe('automatic:a');
    s.intent.pointerAway();
    wait(LEAVE_MS / 2);
    // Moving about outside does not put it off.
    s.intent.pointerAway();
    wait(LEAVE_MS / 2);
    expect(s.now()).toBe('closed:');
  });

  it('opens nothing for a row the pointer left the palette from', () => {
    const s = setup();
    s.hover(a);
    s.intent.pointerAway();
    wait(1000);
    expect(s.now()).toBe('closed:');
  });

  it('keeps its row when others were crossed on the way to it', () => {
    const s = setup();
    openByHover(s);
    s.hover(b);
    s.intent.pointerOnPreview();
    wait(1000);
    expect(s.now()).toBe('automatic:a');
  });

  it('lets a key choose another row under a pointer lying on the preview', () => {
    const s = setup();
    openByHover(s);
    s.key(b);
    expect(s.intent.pointerOnPreview()).toBe(false);
    wait(KEY_OPEN_MS);
    expect(s.now()).toBe('automatic:b');
    expect(s.intent.pointerOnPreview()).toBe(true);
  });

  it('closes on another row than the highlighted one, wherever the pointer went', () => {
    const s = setup();
    openByHover(s);
    s.hover(b);
    s.intent.scrolling();
    s.intent.scrolled(() => false);
    s.intent.pointerOnPalette(true);
    wait(LEAVE_MS);
    expect(s.now()).toBe('closed:');
  });

  it('forgets a row that was scrolled from under the pointer', () => {
    const s = setup();
    s.hover(a);
    s.intent.scrolling();
    wait(SCROLL_QUIET_MS);
    s.intent.scrolled((id) => id === 'b');
    wait(1000);
    expect(s.now()).toBe('closed:');
    // A preview does not stay on while another row is highlighted.
    openByHover(s, b);
    s.hover(c);
    s.intent.scrolling();
    s.intent.scrolled(() => false);
    wait(LEAVE_MS);
    expect(s.now()).toBe('closed:');
    s.intent.toggle(c);
    s.hover(a);
    s.intent.pointerAway();
    expect(s.now()).toBe('manual:a');
  });

  describe('by hand', () => {
    it('opens and closes at once', () => {
      const s = setup();
      s.intent.toggle(a);
      expect(s.now()).toBe('manual:a');
      s.intent.toggle(a);
      expect(s.now()).toBe('closed:');
    });

    it('closes one that opened by itself', () => {
      const s = setup();
      openByHover(s);
      s.intent.toggle(a);
      expect(s.now()).toBe('closed:');
    });

    it('does not come back over the row it was closed on, but does by way of another', () => {
      const s = setup();
      openByHover(s);
      s.intent.toggle(a);
      s.hover(a);
      wait(1000);
      expect(s.now()).toBe('closed:');
      s.hover(b);
      s.hover(a);
      wait(HOVER_OPEN_MS);
      expect(s.now()).toBe('automatic:a');
    });

    it('stays when the pointer leaves and follows the highlight', () => {
      const s = setup();
      s.intent.highlighted(a);
      s.intent.toggle(a);
      s.intent.pointerAway();
      wait(5000);
      s.intent.dropAutomatic();
      expect(s.now()).toBe('manual:a');
      s.hover(b);
      wait(FOLLOW_MS);
      expect(s.now()).toBe('manual:b');
    });
  });

  it('starts over when the palette is shown again', () => {
    const s = setup();
    s.hover(a);
    s.intent.reset();
    wait(1000);
    s.intent.toggle(a);
    s.intent.reset();
    expect(s.now()).toBe('closed:');
    // Closed by hand in the last showing means nothing in this one.
    openByHover(s);
    expect(s.now()).toBe('automatic:a');
    expect(vi.getTimerCount()).toBe(0);
  });

  it('gives way to a menu, a dialog or a selection, and does not follow it', () => {
    const s = setup();
    openByHover(s);
    s.intent.setBusy(true);
    expect(s.now()).toBe('closed:');
    s.hover(b);
    wait(1000);
    expect(s.now()).toBe('closed:');
    s.intent.setBusy(false);
    s.hover(b);
    wait(1000);
    expect(s.now()).toBe('closed:');
    openByHover(s, c);
    expect(s.now()).toBe('automatic:c');
  });

  it('lets one opened by hand stay through a selection', () => {
    const s = setup();
    s.intent.highlighted(a);
    s.intent.toggle(a);
    s.intent.setBusy(true);
    s.intent.setBusy(false);
    expect(s.now()).toBe('manual:a');
  });

  it('stays while it is in use, and goes afterwards if the pointer left', () => {
    const s = setup();
    openByHover(s);
    s.intent.pointerAway();
    s.intent.setHeld(true);
    wait(5000);
    expect(s.now()).toBe('automatic:a');
    s.intent.setHeld(false);
    wait(LEAVE_MS);
    expect(s.now()).toBe('closed:');
  });

  it('never opens by itself on a row whose text is withheld', () => {
    const s = setup();
    openByHover(s, secret);
    expect(s.now()).toBe('closed:');
    s.key(secret);
    wait(1000);
    expect(s.now()).toBe('closed:');
    // Nor goes on to it.
    openByHover(s, a);
    s.hover(secret);
    wait(FOLLOW_MS);
    expect(s.now()).toBe('closed:');
    s.intent.toggle(secret);
    expect(s.now()).toBe('manual:secret');
  });

  it('goes when its row turns out to hold a secret, or never opens', () => {
    const s = setup();
    openByHover(s);
    s.intent.highlighted(row('a', true));
    expect(s.now()).toBe('closed:');
    s.hover(b);
    s.intent.highlighted(row('b', true));
    wait(1000);
    expect(s.now()).toBe('closed:');
    // Also when it was about to follow from another.
    openByHover(s, c);
    s.hover(a);
    s.intent.highlighted(row('a', true));
    wait(1000);
    expect(s.now()).toBe('closed:');
  });

  it('opens none by itself without room for one', () => {
    const s = setup();
    openByHover(s);
    s.intent.withhold(true);
    openByHover(s, b);
    expect(s.now()).toBe('closed:');
    s.intent.withhold(false);
    openByHover(s, c);
    expect(s.now()).toBe('automatic:c');
  });
});
