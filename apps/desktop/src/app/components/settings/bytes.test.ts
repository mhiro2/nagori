import { describe, expect, it } from 'vitest';

import { bytesToMib, MIB, mibToBytes } from './bytes';

describe('MiB size fields', () => {
  it('shows stored byte counts in MiB', () => {
    expect(bytesToMib(16 * MIB)).toBe(16);
    expect(bytesToMib(MIB / 2)).toBe(0.5);
    expect(bytesToMib(1_500_000)).toBe(1.43);
  });

  it('stores entered MiB as whole bytes', () => {
    expect(mibToBytes(16)).toBe(16_777_216);
    expect(mibToBytes(0.5)).toBe(524_288);
    expect(mibToBytes(1.43)).toBe(Math.round(1.43 * MIB));
  });
});
