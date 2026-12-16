// Extension classification for captured file rows. The backend hands the
// preview its paths already split and home-folded, with each entry's lowercased
// extension, so the only work left on the renderer is mapping that extension to
// a colour-dot category.

export type FileCategory = 'image' | 'code' | 'archive' | 'document' | 'unknown';

// Map filename extensions to a small set of categories so a row can sport a
// colour-coded dot without pulling in icon fonts.
const EXT_CATEGORY: Record<string, FileCategory> = {
  png: 'image',
  jpg: 'image',
  jpeg: 'image',
  gif: 'image',
  webp: 'image',
  svg: 'image',
  bmp: 'image',
  ico: 'image',
  heic: 'image',
  tiff: 'image',
  tif: 'image',
  avif: 'image',
  ts: 'code',
  tsx: 'code',
  js: 'code',
  jsx: 'code',
  mjs: 'code',
  cjs: 'code',
  rs: 'code',
  go: 'code',
  py: 'code',
  rb: 'code',
  java: 'code',
  kt: 'code',
  swift: 'code',
  c: 'code',
  cpp: 'code',
  cc: 'code',
  h: 'code',
  hpp: 'code',
  cs: 'code',
  php: 'code',
  sh: 'code',
  bash: 'code',
  zsh: 'code',
  sql: 'code',
  json: 'code',
  xml: 'code',
  yaml: 'code',
  yml: 'code',
  toml: 'code',
  html: 'code',
  htm: 'code',
  css: 'code',
  scss: 'code',
  sass: 'code',
  less: 'code',
  vue: 'code',
  svelte: 'code',
  md: 'code',
  rst: 'code',
  zip: 'archive',
  tar: 'archive',
  gz: 'archive',
  tgz: 'archive',
  bz2: 'archive',
  xz: 'archive',
  '7z': 'archive',
  rar: 'archive',
  dmg: 'archive',
  iso: 'archive',
  pdf: 'document',
  doc: 'document',
  docx: 'document',
  xls: 'document',
  xlsx: 'document',
  ppt: 'document',
  pptx: 'document',
  txt: 'document',
  rtf: 'document',
  odt: 'document',
  ods: 'document',
  odp: 'document',
  csv: 'document',
  tsv: 'document',
};

// Colour category for an already-extracted extension (the backend hands the
// preview the lowercased `extension` directly), or `unknown` when the extension
// is absent or unrecognised. Deliberately knows nothing about directories: the
// preview squares the dot off for a folder by reading the row's trailing
// separator, so any folder treatment is left to the caller.
export const categoryForExtension = (ext: string | null | undefined): FileCategory =>
  ext != null ? (EXT_CATEGORY[ext] ?? 'unknown') : 'unknown';
