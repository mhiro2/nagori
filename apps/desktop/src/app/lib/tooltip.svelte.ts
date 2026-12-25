import type { Attachment } from 'svelte/attachments';

// A label for an icon-only control, shown sooner than the webview's own
// `title` tooltip (which waits about a second and cannot be tuned). One
// element serves every control: it is placed under the control, or above it
// when there is no room below, and kept inside the window. It repeats the
// control's accessible name, so it is hidden from assistive technology.
//
// Once a tooltip has shown, moving straight to a neighbouring control shows
// its label at once, so scanning a row of icons is not a series of waits.

export const TOOLTIP_DELAY_MS = 350;
export const TOOLTIP_WARM_MS = 600;
const GAP_PX = 6;
const EDGE_PX = 4;

let tipEl: HTMLDivElement | undefined;
// The control whose label is shown, and the one whose label is waiting on the
// delay. Only that control's own leave or unmount cancels the wait.
let owner: HTMLElement | undefined;
let pendingOwner: HTMLElement | undefined;
let showTimer: ReturnType<typeof setTimeout> | undefined;
let hiddenAt = Number.NEGATIVE_INFINITY;

const cancelPending = (): void => {
  clearTimeout(showTimer);
  showTimer = undefined;
  pendingOwner = undefined;
};

const hide = (): void => {
  cancelPending();
  if (owner === undefined) return;
  owner = undefined;
  hiddenAt = Date.now();
  if (tipEl) tipEl.hidden = true;
};

// The label is placed once, so anything that moves its control or takes the
// window away (scrolling the list, hiding the palette) takes the label too.
const hideOnWindowChange = (): void => hide();

const element = (): HTMLDivElement => {
  if (!tipEl || !tipEl.isConnected) {
    tipEl = document.createElement('div');
    tipEl.className = 'nagori-tooltip';
    tipEl.setAttribute('aria-hidden', 'true');
    tipEl.hidden = true;
    document.body.append(tipEl);
  }
  return tipEl;
};

// Focus moved by Tab shows the label; focus a script hands back (closing a
// menu, removing a chip) does not, or every dismissal would flash one.
let tabbing = false;
const noteKey = (event: KeyboardEvent): void => {
  tabbing = event.key === 'Tab';
};
const notePointer = (): void => {
  tabbing = false;
};

let listening = false;
const listen = (): void => {
  if (listening) return;
  listening = true;
  window.addEventListener('blur', hideOnWindowChange);
  window.addEventListener('scroll', hideOnWindowChange, true);
  document.addEventListener('visibilitychange', hideOnWindowChange);
  window.addEventListener('keydown', noteKey, true);
  window.addEventListener('pointerdown', notePointer, true);
};

const place = (anchor: HTMLElement, tip: HTMLDivElement): void => {
  const rect = anchor.getBoundingClientRect();
  // Measure at the origin: left where the previous label was, a box near the
  // right edge would shrink to the room it had there.
  tip.style.left = '0px';
  tip.style.top = '0px';
  const width = tip.offsetWidth;
  const height = tip.offsetHeight;
  let top = rect.bottom + GAP_PX;
  if (top + height > window.innerHeight - EDGE_PX) top = rect.top - GAP_PX - height;
  const centred = rect.left + rect.width / 2 - width / 2;
  const left = Math.max(EDGE_PX, Math.min(centred, window.innerWidth - width - EDGE_PX));
  tip.style.left = `${Math.round(left)}px`;
  tip.style.top = `${Math.round(Math.max(EDGE_PX, top))}px`;
};

const show = (anchor: HTMLElement, text: string): void => {
  cancelPending();
  const tip = element();
  owner = anchor;
  tip.textContent = text;
  tip.hidden = false;
  place(anchor, tip);
};

// Takes a getter, not the label: an attachment given a new argument is torn
// down and attached again, which would hide a shown label and drop a pending
// one each time the text changed. The label is only read inside the handlers
// and the nested effect, so the attachment itself never depends on it.
export const tooltip =
  (label: () => string | undefined): Attachment<HTMLElement> =>
  (node) => {
    listen();

    const enter = (): void => {
      const text = label();
      if (!text) return;
      if (owner !== undefined || Date.now() - hiddenAt < TOOLTIP_WARM_MS) {
        show(node, text);
        return;
      }
      cancelPending();
      pendingOwner = node;
      showTimer = setTimeout(() => {
        showTimer = undefined;
        pendingOwner = undefined;
        // The label as it is now: it may have changed during the wait.
        const current = label();
        if (node.isConnected && current) show(node, current);
      }, TOOLTIP_DELAY_MS);
    };
    const leave = (): void => {
      if (owner === node) hide();
      else if (pendingOwner === node) cancelPending();
    };
    // A keyboard user reaching the control sees its label too.
    const focus = (): void => {
      if (tabbing) enter();
    };

    node.addEventListener('pointerenter', enter);
    node.addEventListener('pointerleave', leave);
    // Pressing the control acts on it; the label has done its job.
    node.addEventListener('pointerdown', leave);
    node.addEventListener('focus', focus);
    node.addEventListener('blur', leave);

    $effect(() => {
      const next = label();
      if (owner !== node) return;
      if (next) show(node, next);
      else hide();
    });

    return () => {
      leave();
      node.removeEventListener('pointerenter', enter);
      node.removeEventListener('pointerleave', leave);
      node.removeEventListener('pointerdown', leave);
      node.removeEventListener('focus', focus);
      node.removeEventListener('blur', leave);
    };
  };

export const resetTooltipForTest = (): void => {
  hide();
  hiddenAt = Number.NEGATIVE_INFINITY;
  tipEl?.remove();
  tipEl = undefined;
  tabbing = false;
  listening = false;
  window.removeEventListener('blur', hideOnWindowChange);
  window.removeEventListener('scroll', hideOnWindowChange, true);
  document.removeEventListener('visibilitychange', hideOnWindowChange);
  window.removeEventListener('keydown', noteKey, true);
  window.removeEventListener('pointerdown', notePointer, true);
};
