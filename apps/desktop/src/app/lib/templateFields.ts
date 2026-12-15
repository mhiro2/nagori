// Fill-in fields for named pins. A pinned snippet can mark the parts that
// change per use as `{{name}}`; the action inspector's "Fill in fields" asks
// for each distinct name once and substitutes every occurrence. Fields are
// only read when the user picks that action — a plain paste always uses the
// stored text verbatim, so braces in code or prompts are never interpreted
// behind the user's back.
//
// Deliberately minimal: no nesting, no defaults, no expressions, and no
// lookups (environment, clipboard, dates). Values are inserted literally and
// never re-scanned, so a value that itself contains `{{x}}` stays as typed.

// A field is `{{` + a name on one line without braces + `}}`. An unclosed
// `{{`, a name spanning lines (any line terminator), or a blank name is left
// as literal text.
const FIELD_PATTERN = /\{\{([^{}\n\r\u2028\u2029]*)\}\}/g;

// Longer "names" are almost certainly not meant as fields (a JSON blob, a
// sentence in a template language), so they stay literal too.
const MAX_FIELD_NAME_LENGTH = 64;

/// The most distinct fields one pin may ask for. A form with more would be
/// unusable anyway, and the cap keeps a pathological pin (tens of thousands of
/// `{{fN}}`) from freezing the palette with a giant form.
export const MAX_TEMPLATE_FIELDS = 32;

const fieldName = (raw: string): string | undefined => {
  const name = raw.trim();
  if (name === '' || name.length > MAX_FIELD_NAME_LENGTH) return undefined;
  return name;
};

/// The distinct field names in `text`, trimmed, in order of first appearance.
/// Stops once it has found more than [`MAX_TEMPLATE_FIELDS`], so a caller can
/// tell "too many" from the length without the scan collecting them all.
export const templateFieldNames = (text: string): string[] => {
  const names = new Set<string>();
  for (const match of text.matchAll(FIELD_PATTERN)) {
    const name = fieldName(match[1] ?? '');
    if (name === undefined) continue;
    names.add(name);
    if (names.size > MAX_TEMPLATE_FIELDS) break;
  }
  return [...names];
};

/// Substitute every field in `text` with its value. Fields without a value are
/// left as written. Values are inserted literally in a single pass.
export const fillTemplate = (text: string, values: ReadonlyMap<string, string>): string =>
  text.replace(FIELD_PATTERN, (match: string, raw: string) => {
    const name = fieldName(raw);
    return name === undefined ? match : (values.get(name) ?? match);
  });

const encoder = new TextEncoder();

/// Size of `text` in UTF-8 bytes, the unit of the entry size limit.
export const utf8ByteLength = (text: string): number => encoder.encode(text).length;

/// UTF-8 size `fillTemplate(text, values)` would produce, computed without
/// building the string, so an oversized fill is refused before a pin with
/// many fields multiplies a long value into an enormous allocation.
export const filledByteLength = (text: string, values: ReadonlyMap<string, string>): number => {
  const valueBytes = new Map<string, number>();
  let total = utf8ByteLength(text);
  for (const match of text.matchAll(FIELD_PATTERN)) {
    const name = fieldName(match[1] ?? '');
    const value = name === undefined ? undefined : values.get(name);
    if (name === undefined || value === undefined) continue;
    let bytes = valueBytes.get(name);
    if (bytes === undefined) {
      bytes = utf8ByteLength(value);
      valueBytes.set(name, bytes);
    }
    total += bytes - utf8ByteLength(match[0]);
  }
  return total;
};
