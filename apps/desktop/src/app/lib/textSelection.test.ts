import { afterEach, describe, expect, it } from 'vitest';

import { clearTextSelectionIn, countCharacters, textSelectionIn } from './textSelection';

describe('countCharacters', () => {
  it.each([
    ['plain text', 'abc', 3],
    ['Japanese', '日本語', 3],
    ['a family emoji', '👨‍👩‍👧', 1],
    ['a flag and a skin tone', '🇯🇵👍🏽', 2],
    ['a combining accent', 'e\u0301', 1],
    ['a combining voiced mark', 'か\u3099', 1],
    ['line breaks', 'a\nb\r\nc', 5],
    ['nothing', '', 0],
  ])('counts %s', (_name, text, expected) => {
    expect(countCharacters(text)).toBe(expected);
  });
});

describe('textSelectionIn', () => {
  afterEach(() => {
    window.getSelection()?.removeAllRanges();
    document.body.replaceChildren();
  });

  it('reports and clears only a selection that reaches into the element', () => {
    document.body.innerHTML = '<p id="a">one</p><p id="b">two</p>';
    const [a, b] = [document.querySelector('#a'), document.querySelector('#b')];
    expect(textSelectionIn(a)).toBeUndefined();
    window.getSelection()?.selectAllChildren(a as Element);
    expect(textSelectionIn(a)?.toString()).toBe('one');
    expect(textSelectionIn(b)).toBeUndefined();
    clearTextSelectionIn(b);
    expect(textSelectionIn(a)).toBeDefined();
    clearTextSelectionIn(a);
    expect(textSelectionIn(a)).toBeUndefined();
  });
});
