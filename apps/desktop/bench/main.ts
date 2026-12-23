// Times the real palette against a synthetic history. Every sample starts at
// the input event and ends once the list and layout reflect it, so it covers
// the palette's own work: search store, component updates, style and layout.
// Backend latency and compositing are not included.

import { calls, emit, installBridge, prependRow, setRowCount } from './bridge';

declare global {
  interface Window {
    webkit?: { messageHandlers?: { bench?: { postMessage: (line: string) => void } } };
  }
}

const params = new URLSearchParams(location.search);
const SIZES = (params.get('sizes') ?? '50,200,1000,5000,10000').split(',').map(Number);
const SAMPLES = Number(params.get('samples') ?? '30');

const report = (line: string): void => {
  console.log(line);
  window.webkit?.messageHandlers?.bench?.postMessage(line);
};

const percentile = (sorted: number[], p: number): number =>
  sorted[Math.round((p / 100) * (sorted.length - 1))] ?? Number.NaN;

const cell = (value: number): string => value.toFixed(1).padStart(8);

const summary = (samples: number[]): string => {
  const sorted = samples.toSorted((a, b) => a - b);
  return `p50=${cell(percentile(sorted, 50))}ms  p95=${cell(percentile(sorted, 95))}ms`;
};

const nextTask = (): Promise<void> =>
  new Promise((resolve) => {
    const channel = new MessageChannel();
    channel.port1.addEventListener('message', () => resolve(), { once: true });
    channel.port1.start();
    channel.port2.postMessage(null);
  });

const settle = (ms: number): Promise<void> =>
  new Promise((resolve) => {
    setTimeout(resolve, ms);
  });

const until = async (what: string, done: () => boolean): Promise<void> => {
  const deadline = performance.now() + 5000;
  while (!done()) {
    if (performance.now() > deadline) throw new Error(`timed out waiting for ${what}`);
    // oxlint-disable-next-line no-await-in-loop
    await nextTask();
  }
};

const layout = (): void => {
  document.querySelector('.result-list')?.getBoundingClientRect();
};

const timed = async (what: string, act: () => void, done: () => boolean): Promise<number> => {
  const start = performance.now();
  act();
  await until(what, done);
  layout();
  return performance.now() - start;
};

const activeId = (): string | null =>
  document.querySelector('[role="combobox"]')?.getAttribute('aria-activedescendant') ?? null;

const press = (key: string): void => {
  (document.activeElement ?? document.body).dispatchEvent(
    new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }),
  );
};

const type = (text: string): void => {
  const input = document.querySelector<HTMLInputElement>('[role="combobox"]');
  if (input === null) throw new Error('search box missing');
  input.focus();
  input.value = text;
  input.dispatchEvent(new InputEvent('input', { bubbles: true }));
};

const repeat = async (sample: (round: number) => Promise<number>, pause = 0): Promise<number[]> => {
  const samples: number[] = [];
  for (let round = 0; round < SAMPLES; round += 1) {
    // Samples are sequential by design: each one times the settled palette.
    // oxlint-disable-next-line no-await-in-loop
    samples.push(await sample(round));
    // oxlint-disable-next-line no-await-in-loop
    await settle(pause);
  }
  return samples;
};

// The row's option id, as `ResultItem.svelte` builds it.
const hasRow = (id: string): boolean => document.getElementById(`result-option-${id}`) !== null;

// Each query answers with rows of its own, so a sample ends only when that
// query's list is the one on screen. Counted across sizes, so no list or
// preview is ever served from what an earlier size left cached.
let serial = 0;

// Rows of the palette's first page (`RESULT_PAGE_SIZE`).
const PAGE = 50;

const listLength = (): number =>
  Number(document.querySelector('[role="option"]')?.getAttribute('aria-setsize') ?? 0);

// Scroll to the end until every row is listed, timing each page.
const loadAll = async (count: number): Promise<number[]> => {
  const samples: number[] = [];
  while (listLength() < count) {
    const before = listLength();
    const list = document.querySelector<HTMLElement>('.result-list');
    if (list === null) throw new Error('list missing');
    // oxlint-disable-next-line no-await-in-loop
    const sample = await timed(
      'next page',
      () => {
        list.scrollTop = list.scrollHeight;
      },
      () => listLength() > before,
    );
    samples.push(sample);
  }
  return samples;
};

const benchSize = async (count: number): Promise<void> => {
  const search = (): Promise<number> => {
    serial += 1;
    const prefix = `q${serial}`;
    setRowCount(count, prefix);
    return timed(
      'search results',
      () => type(prefix),
      () => hasRow(`${prefix}-0`),
    );
  };
  // Past the search throttle, so every sample is a leading-edge search.
  const typing = await repeat(search, 60);
  report(`rows=${String(count).padStart(5)}  type-to-list      ${summary(typing)}`);
  if (count > PAGE) {
    report(`rows=${String(count).padStart(5)}  next-page         ${summary(await loadAll(count))}`);
  }

  const step = await repeat(() => {
    const before = activeId();
    return timed(
      'cursor move',
      () => press('ArrowDown'),
      () => activeId() !== before,
    );
  });
  report(`rows=${String(count).padStart(5)}  arrow-step        ${summary(step)}`);

  const preview = await repeat(() => {
    const before = activeId();
    return timed(
      'preview',
      () => press('ArrowDown'),
      () => {
        const active = activeId();
        if (active === null || active === before) return false;
        const text = document.querySelector('.preview-pane')?.textContent ?? '';
        return text.includes(`本文 ${active.slice(active.indexOf(`q${serial}-`))}\n`);
      },
    );
  }, 40);
  report(`rows=${String(count).padStart(5)}  arrow-to-preview  ${summary(preview)}`);

  // Far jumps: over once a row, not the space left for one, is on screen.
  const scroll = await repeat((round) => {
    const list = document.querySelector<HTMLElement>('.result-list');
    if (list === null) throw new Error('list missing');
    const box = list.getBoundingClientRect();
    return timed(
      'scrolled rows',
      () => {
        list.scrollTop = ((round * 7919) % count) * 40;
      },
      () =>
        document
          .elementFromPoint(box.left + box.width / 2, box.top + box.height / 2)
          ?.closest('.result-row') != null,
    );
  }, 10);
  report(`rows=${String(count).padStart(5)}  scroll-jump       ${summary(scroll)}`);

  // The recent listing at the same length, from the top, where captures land.
  type('');
  await until('recent listing', () => listLength() === Math.min(count, PAGE));
  await loadAll(count);
  document.querySelector('.result-list')?.scrollTo(0, 0);
  await settle(50);
  const refresh = await repeat((round) => {
    const id = `capture-${count}-${round}`;
    prependRow(id);
    return timed(
      'background refresh',
      () => emit('nagori://clipboard_changed', { entryId: id }),
      () => hasRow(id),
    );
  }, 10);
  report(`rows=${String(count).padStart(5)}  capture-refresh   ${summary(refresh)}`);
  report(
    `rows=${String(count).padStart(5)}  dom-nodes=${document.querySelectorAll('.result-list *').length}  searches=${calls.search}  previews=${calls.preview}`,
  );
};

// Only the benchmark drives the page: a window switch or a pointer resting over
// it would reopen the palette or move the cursor in the middle of a sample.
const ignoreRealInput = (): void => {
  for (const name of ['focus', 'blur', 'mousemove', 'mouseover', 'mouseenter', 'wheel']) {
    window.addEventListener(
      name,
      (event) => {
        if (event.isTrusted && (event.target === window || event instanceof MouseEvent)) {
          event.stopImmediatePropagation();
        }
      },
      true,
    );
  }
};

const main = async (): Promise<void> => {
  ignoreRealInput();
  setRowCount(50);
  installBridge();
  const boot = performance.now();
  await import('../src/main');
  await until('first list', () => document.querySelectorAll('.result-item').length > 0);
  layout();
  report(`startup           ${(performance.now() - boot).toFixed(1)}ms`);
  window.dispatchEvent(new Event('focus'));
  await settle(300);
  for (const size of SIZES) {
    // oxlint-disable-next-line no-await-in-loop
    await benchSize(size);
  }
};

void main()
  .then(() => report('done'))
  .catch((err: unknown) => report(`failed: ${err instanceof Error ? err.message : String(err)}`));
