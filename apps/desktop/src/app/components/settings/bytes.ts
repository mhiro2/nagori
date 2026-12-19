// The total-storage limit is stored in bytes but entered in MiB, so a value
// such as 16777216 reads as 16. Fractions are kept to two decimals for display
// and rounded to a whole byte on the way back.
export const MIB = 1024 * 1024;

export const bytesToMib = (bytes: number): number => Math.round((bytes / MIB) * 100) / 100;

export const mibToBytes = (mib: number): number => Math.round(mib * MIB);
