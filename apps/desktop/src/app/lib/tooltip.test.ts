import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { TOOLTIP_DELAY_MS, TOOLTIP_WARM_MS, resetTooltipForTest, tooltip } from './tooltip';

const button = (): HTMLButtonElement => {
  const node = document.createElement('button');
  document.body.append(node);
  return node;
};
const tip = (): HTMLElement | null => document.querySelector('.nagori-tooltip');
const visibleText = (): string | undefined => {
  const el = tip();
  return el && !el.hidden ? (el.textContent ?? '') : undefined;
};

beforeEach(() => {
  vi.useFakeTimers();
});
afterEach(() => {
  resetTooltipForTest();
  document.body.replaceChildren();
  vi.useRealTimers();
});

describe('tooltip', () => {
  it('shows the label after a short hover and hides it on leave', () => {
    const node = button();
    tooltip(node, 'Copy');
    node.dispatchEvent(new Event('pointerenter'));
    vi.advanceTimersByTime(TOOLTIP_DELAY_MS - 1);
    expect(visibleText()).toBeUndefined();
    vi.advanceTimersByTime(1);
    expect(visibleText()).toBe('Copy');
    expect(tip()?.getAttribute('aria-hidden')).toBe('true');
    node.dispatchEvent(new Event('pointerleave'));
    expect(visibleText()).toBeUndefined();
  });

  it('never shows for a pointer that left before the delay', () => {
    const node = button();
    tooltip(node, 'Copy');
    node.dispatchEvent(new Event('pointerenter'));
    node.dispatchEvent(new Event('pointerleave'));
    vi.advanceTimersByTime(TOOLTIP_DELAY_MS * 2);
    expect(visibleText()).toBeUndefined();
  });

  it('shows a neighbour at once right after a label was shown', () => {
    const first = button();
    const second = button();
    tooltip(first, 'Copy');
    tooltip(second, 'Expand');
    first.dispatchEvent(new Event('pointerenter'));
    vi.advanceTimersByTime(TOOLTIP_DELAY_MS);
    first.dispatchEvent(new Event('pointerleave'));
    second.dispatchEvent(new Event('pointerenter'));
    expect(visibleText()).toBe('Expand');
    second.dispatchEvent(new Event('pointerleave'));
    vi.advanceTimersByTime(TOOLTIP_WARM_MS);
    first.dispatchEvent(new Event('pointerenter'));
    expect(visibleText()).toBeUndefined();
  });

  it('follows a label change while shown and hides when pressed', () => {
    const node = button();
    const action = tooltip(node, 'Copy');
    node.dispatchEvent(new Event('pointerenter'));
    vi.advanceTimersByTime(TOOLTIP_DELAY_MS);
    action?.update?.('Copied');
    expect(visibleText()).toBe('Copied');
    node.dispatchEvent(new Event('pointerdown'));
    expect(visibleText()).toBeUndefined();
  });

  it('shows the label it has when the wait ends', () => {
    const node = button();
    const action = tooltip(node, 'Copied');
    node.dispatchEvent(new Event('pointerenter'));
    action?.update?.('Copy');
    vi.advanceTimersByTime(TOOLTIP_DELAY_MS);
    expect(visibleText()).toBe('Copy');
  });

  it('keeps a pending label when an unrelated control goes away', () => {
    const waiting = button();
    const other = button();
    tooltip(waiting, 'Settings');
    const otherAction = tooltip(other, 'Pin');
    waiting.dispatchEvent(new Event('pointerenter'));
    otherAction?.destroy?.();
    vi.advanceTimersByTime(TOOLTIP_DELAY_MS);
    expect(visibleText()).toBe('Settings');
  });

  it('hides when the window loses focus or scrolls', () => {
    const node = button();
    tooltip(node, 'Copy');
    node.dispatchEvent(new Event('pointerenter'));
    vi.advanceTimersByTime(TOOLTIP_DELAY_MS);
    window.dispatchEvent(new Event('blur'));
    expect(visibleText()).toBeUndefined();
    vi.advanceTimersByTime(TOOLTIP_WARM_MS);
    node.dispatchEvent(new Event('pointerenter'));
    vi.advanceTimersByTime(TOOLTIP_DELAY_MS);
    document.body.dispatchEvent(new Event('scroll'));
    expect(visibleText()).toBeUndefined();
  });

  it('shows for focus reached with Tab, not for focus a script moves', () => {
    const node = button();
    tooltip(node, 'Settings');
    node.focus();
    vi.advanceTimersByTime(TOOLTIP_DELAY_MS);
    expect(visibleText()).toBeUndefined();
    node.blur();
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab' }));
    node.focus();
    vi.advanceTimersByTime(TOOLTIP_DELAY_MS);
    expect(visibleText()).toBe('Settings');
    node.blur();
    expect(visibleText()).toBeUndefined();
  });

  it('hides when its control goes away', () => {
    const node = button();
    const action = tooltip(node, 'Copy');
    node.dispatchEvent(new Event('pointerenter'));
    vi.advanceTimersByTime(TOOLTIP_DELAY_MS);
    action?.destroy?.();
    expect(visibleText()).toBeUndefined();
  });
});
