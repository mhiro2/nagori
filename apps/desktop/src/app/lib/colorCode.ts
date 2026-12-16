// A copied colour value the palette can show as a swatch. Only a lone
// six-digit hex code qualifies, so ordinary text that merely contains a `#`
// and a few hex digits (an issue number, a hash fragment) is never painted.
const HEX6 = /^#[0-9a-f]{6}$/i;

export const parseHexColor = (text: string): string | undefined => {
  const trimmed = text.trim();
  return HEX6.test(trimmed) ? trimmed.toUpperCase() : undefined;
};
