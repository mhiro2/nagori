import { describe, expect, it } from 'vitest';

import {
  MAX_TEMPLATE_FIELDS,
  filledByteLength,
  fillTemplate,
  templateFieldNames,
  utf8ByteLength,
} from './templateFields';

describe('templateFieldNames', () => {
  it('lists distinct trimmed names in order of first appearance', () => {
    const text = '{{対象}} のレビューをお願いします。希望日は {{ 期限 }} です。{{対象}} の PR へ。';
    expect(templateFieldNames(text)).toEqual(['対象', '期限']);
  });

  it('leaves unclosed, blank, multi-line and overlong braces alone', () => {
    expect(templateFieldNames('{{open and {{ }} and {{a\nb}}')).toEqual([]);
    expect(templateFieldNames('{{a\rb}} {{a\u2028b}} {{a\u2029b}}')).toEqual([]);
    expect(templateFieldNames(`{{${'x'.repeat(65)}}}`)).toEqual([]);
    expect(templateFieldNames('{"a": {"b": 1}}')).toEqual([]);
  });

  it('stops collecting once there are more fields than a form may ask for', () => {
    const text = Array.from({ length: 1000 }, (_, index) => `{{f${index}}}`).join(' ');
    expect(templateFieldNames(text)).toHaveLength(MAX_TEMPLATE_FIELDS + 1);
  });

  it('returns nothing for text without fields', () => {
    expect(templateFieldNames('plain text')).toEqual([]);
  });
});

describe('fillTemplate', () => {
  it('fills every occurrence of a field with the same value', () => {
    const text = '{{対象}} のレビュー。期限は {{期限}}。{{ 対象 }} にコメント。';
    const values = new Map([
      ['対象', 'nagori#12'],
      ['期限', '金曜'],
    ]);
    expect(fillTemplate(text, values)).toBe(
      'nagori#12 のレビュー。期限は 金曜。nagori#12 にコメント。',
    );
  });

  it('keeps line breaks in values and never expands fields inside values', () => {
    const values = new Map([
      ['a', 'line1\nline2 {{b}}'],
      ['b', 'B'],
    ]);
    expect(fillTemplate('[{{a}}]', values)).toBe('[line1\nline2 {{b}}]');
  });

  it('inserts values literally, ignoring replacement patterns', () => {
    expect(fillTemplate('{{a}}', new Map([['a', "$& $1 $'"]]))).toBe("$& $1 $'");
  });

  it('leaves fields without a value and non-field braces as written', () => {
    expect(fillTemplate('{{a}} {{b}} {{ }} {{open', new Map([['a', 'A']]))).toBe(
      'A {{b}} {{ }} {{open',
    );
  });
});

describe('filledByteLength', () => {
  it('matches the size of the filled text without building it', () => {
    const text = '{{対象}} と {{ 対象 }} と {{other}} と {{ }}';
    const values = new Map([['対象', 'αβγ']]);
    expect(filledByteLength(text, values)).toBe(utf8ByteLength(fillTemplate(text, values)));
  });
});

describe('utf8ByteLength', () => {
  it('counts UTF-8 bytes', () => {
    expect(utf8ByteLength('abc')).toBe(3);
    expect(utf8ByteLength('対象')).toBe(6);
  });
});
