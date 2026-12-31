#!/usr/bin/env node
// Render every bundled icon from the SVG sources in `assets/brand`. macOS only:
// the `.icns` is packed by `iconutil`.
//
//   node scripts/build-icons.mjs
//
// The PNGs must stay 8-bit RGBA with a transparent surround: Tauri rejects any
// other colour type at compile time, and an indexed PNG inside the `.icns`
// loses the Dock's rounded mask. So never run a lossy optimiser over them.
import { execFileSync } from 'node:child_process';
import {
  copyFileSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const repoRoot = join(dirname(fileURLToPath(import.meta.url)), '..');
const desktop = join(repoRoot, 'apps/desktop');
const icons = join(desktop, 'src-tauri/icons');
const brand = join(repoRoot, 'assets/brand');
const work = mkdtempSync(join(tmpdir(), 'nagori-icons-'));

// Replace exactly one match, so an edit to the SVG cannot silently turn a
// variant back into the original.
function replaceOnce(text, pattern, replacement) {
  if (text.match(new RegExp(pattern, 'g'))?.length !== 1) {
    throw new Error(`expected exactly one ${pattern} in the SVG source`);
  }
  return text.replace(pattern, replacement);
}

// Render `svg` at each size and return a map from size to PNG path.
function render(name, svg, sizes) {
  const out = join(work, name);
  mkdirSync(out);
  const source = join(work, `${name}.svg`);
  writeFileSync(source, svg);
  const flags = sizes.flatMap((size) => ['-p', String(size)]);
  execFileSync('pnpm', ['exec', 'tauri', 'icon', source, '-o', out, ...flags], {
    cwd: desktop,
    stdio: ['ignore', 'ignore', 'inherit'],
  });
  return new Map(sizes.map((size) => [size, join(out, `${size}x${size}.png`)]));
}

// An ICO file is a directory of images; PNG entries are stored as they are.
function packIco(paths) {
  const images = paths.map(([size, path]) => [size, readFileSync(path)]);
  const header = Buffer.alloc(6 + 16 * images.length);
  header.writeUInt16LE(1, 2);
  header.writeUInt16LE(images.length, 4);
  let offset = header.length;
  images.forEach(([size, data], index) => {
    const entry = 6 + 16 * index;
    header.writeUInt8(size % 256, entry); // 0 stands for 256
    header.writeUInt8(size % 256, entry + 1);
    header.writeUInt16LE(1, entry + 4);
    header.writeUInt16LE(32, entry + 6);
    header.writeUInt32LE(data.length, entry + 8);
    header.writeUInt32LE(offset, entry + 12);
    offset += data.length;
  });
  return Buffer.concat([header, ...images.map(([, data]) => data)]);
}

try {
  const app = readFileSync(join(brand, 'app-icon.svg'), 'utf8');

  // macOS expects the tile to leave a margin inside the canvas. The 16px and
  // 32px images are left out on purpose: macOS (seen on 27) draws those on a
  // grey plate whatever their shape, but scales the 64px one down cleanly.
  const mac = render('mac', app, [64, 128, 256, 512, 1024]);
  const iconset = join(work, 'icon.iconset');
  mkdirSync(iconset);
  copyFileSync(mac.get(64), join(iconset, 'icon_32x32@2x.png'));
  for (const size of [128, 256, 512]) {
    copyFileSync(mac.get(size), join(iconset, `icon_${size}x${size}.png`));
    copyFileSync(mac.get(size * 2), join(iconset, `icon_${size}x${size}@2x.png`));
  }
  const icns = join(work, 'icon.icns');
  execFileSync('iconutil', ['-c', 'icns', iconset, '-o', icns]);

  // Windows and Linux draw the canvas edge to edge, where that margin would
  // make the icon look smaller than its neighbours.
  const tight = replaceOnce(app, /viewBox="0 0 1024 1024"/, 'viewBox="92 92 840 840"');
  // The ring around the hole is thinner than a pixel at 32px and below, where
  // it only blurs the hole, so those sizes go without it.
  const plain = replaceOnce(tight, /<circle id="ring"[^>]*\/>/, '');
  const wide = new Map([
    ...render('wide-small', plain, [16, 24, 32]),
    ...render('wide', tight, [48, 64, 128, 256, 512]),
  ]);
  // Tauri uses the first entry as the window icon, so 32px leads.
  const ico = join(work, 'icon.ico');
  writeFileSync(ico, packIco([32, 16, 24, 48, 64, 256].map((size) => [size, wide.get(size)])));

  // 4x the 18pt menu-bar slot, so 1x and 2x both scale by a whole number.
  const tray = render('tray', readFileSync(join(brand, 'tray.svg'), 'utf8'), [72]);

  // Only now touch the repository, so a failed render leaves no mixed set.
  for (const [from, to] of [
    [icns, join(icons, 'icon.icns')],
    [ico, join(icons, 'icon.ico')],
    [wide.get(32), join(icons, '32x32.png')],
    [wide.get(64), join(icons, '64x64.png')],
    [wide.get(128), join(icons, '128x128.png')],
    [wide.get(256), join(icons, '128x128@2x.png')],
    [wide.get(512), join(icons, 'icon.png')],
    [tray.get(72), join(icons, 'tray.png')],
    [mac.get(1024), join(repoRoot, 'assets/app-icon.png')],
  ]) {
    copyFileSync(from, to);
  }
} finally {
  rmSync(work, { recursive: true, force: true });
}
