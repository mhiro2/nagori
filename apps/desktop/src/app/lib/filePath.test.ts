import { describe, expect, it } from 'vitest';

import { categoryForExtension } from './filePath';

describe('categoryForExtension', () => {
  it('maps a known extension to its colour category', () => {
    // The backend hands the preview the lowercased extension; this only maps it
    // to a dot colour, so the inputs are bare extensions, not paths.
    expect(categoryForExtension('png')).toBe('image');
    expect(categoryForExtension('rs')).toBe('code');
    expect(categoryForExtension('zip')).toBe('archive');
    expect(categoryForExtension('pdf')).toBe('document');
  });

  it('falls back to unknown for an unrecognised or missing extension', () => {
    expect(categoryForExtension('safetensors')).toBe('unknown');
    expect(categoryForExtension(undefined)).toBe('unknown');
    expect(categoryForExtension(null)).toBe('unknown');
  });
});
