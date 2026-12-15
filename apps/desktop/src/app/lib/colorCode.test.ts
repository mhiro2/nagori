import { describe, expect, it } from 'vitest';

import { parseHexColor } from './colorCode';

describe('parseHexColor', () => {
  it('accepts a lone six-digit hex code, normalised to upper case', () => {
    expect(parseHexColor('#91b4df')).toBe('#91B4DF');
    expect(parseHexColor('  #91B4DF\n')).toBe('#91B4DF');
  });

  it.each(['#fff', '#91B4DF80', '91B4DF', '#91B4DG', 'color: #91B4DF', '#91B4DF #000000', ''])(
    'rejects %j',
    (text) => {
      expect(parseHexColor(text)).toBeUndefined();
    },
  );
});
