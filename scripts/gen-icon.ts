// Shelltown logo: the app icon (the tower in front of its district), its symbol and its logotype.
//   node scripts/gen-icon.ts [output folder]      (default: build/icon; scripts/build-app.sh passes $WORK/icon)
// Writes to the folder:
//   AppIcon.icns                           all sizes (iconutil), used by the app and the notch helper
//   AppIcon-planche.png                    presentation sheet: 16/32/128/512 px on light and dark backgrounds, Dock, logotypes
//   AppIcon-256.png                        quick check
//   Shelltown-symbole.svg, Shelltown-symbole-<16..1024>.png
//   Shelltown-logotype.svg/.png              for light backgrounds (ink text)
//   Shelltown-logotype-sombre.svg/.png       for dark backgrounds (paper text)
// The generated files are not versioned; assets/logotype*.svg is a copy of them, for the README.
//
// Everything is drawn by code (no imported image or font): the symbol in scripts/lib/logo.ts, with the
// scripts/lib/scene.ts engine. Each size of the set is rendered from the vector scene, never scaled down.
import { execFileSync } from 'node:child_process';
import { mkdirSync, rmSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { Pixels, alpha } from '../web/src/art/pixel.ts';
import { INK, PAPER, PLATE_SIZE, plate, symbol } from './lib/logo.ts';
import { encodePng } from './lib/png.ts';
import { type Shape, blit, drawText, neutralIcon, panel, rasterize, toHex, toSvg, wordPixel, xf } from './lib/scene.ts';

/** Horizontal logotype: symbol cropped to its plate (no shadow), then "Shelltown" in a hand-made pixel font. */
function lockup(dark: boolean): { shapes: Shape[]; w: number; h: number } {
  const P = 208;
  const sym = xf(plate(), P / PLATE_SIZE, 0, 0);
  const word = wordPixel(10, dark ? PAPER : INK);
  return { shapes: [...sym, ...xf(word.shapes, 1, P + 56, (P - word.h) / 2)], w: P + 56 + word.w, h: P };
}

// ───────────────────────────── Outputs ─────────────────────────────

const outDir = resolve(process.argv[2] ?? join(import.meta.dirname, '..', 'build', 'icon'));
mkdirSync(outDir, { recursive: true });
const cache = new Map<number, Pixels>();
const render = (size: number): Pixels => { let p = cache.get(size); if (!p) { p = rasterize(symbol(size >= 64), 1024, 1024, size, size); cache.set(size, p); } return p; };
const save = (name: string, p: Pixels): void => writeFileSync(join(outDir, name), encodePng(p));

// .icns: each size of the set is rendered from the scene (never scaled down from another).
const iconset = join(outDir, 'AppIcon.iconset');
rmSync(iconset, { recursive: true, force: true });
mkdirSync(iconset, { recursive: true });
const sizes: [string, number][] = [['16x16', 16], ['16x16@2x', 32], ['32x32', 32], ['32x32@2x', 64], ['128x128', 128], ['128x128@2x', 256], ['256x256', 256], ['256x256@2x', 512], ['512x512', 512], ['512x512@2x', 1024]];
for (const [name, size] of sizes) writeFileSync(join(iconset, `icon_${name}.png`), encodePng(render(size)));
execFileSync('/usr/bin/iconutil', ['-c', 'icns', iconset, '-o', join(outDir, 'AppIcon.icns')]);
save('AppIcon-256.png', render(256));

// Symbol and logotype, as SVG and PNG (transparent).
for (const s of [16, 32, 64, 128, 256, 512, 1024]) save(`Shelltown-symbole-${s}.png`, render(s));
writeFileSync(join(outDir, 'Shelltown-symbole.svg'), toSvg(symbol(), 1024, 1024, true));
for (const dark of [false, true]) {
  const l = lockup(dark), sfx = dark ? '-sombre' : '';
  writeFileSync(join(outDir, `Shelltown-logotype${sfx}.svg`), toSvg(l.shapes, l.w, l.h, true));
  save(`Shelltown-logotype${sfx}.png`, rasterize(l.shapes, l.w, l.h, 1600, Math.round((1600 * l.h) / l.w)));
}

// ───────────────────────────── Presentation sheet ─────────────────────────────

const COLW = 760, GAP = 40, PAD = 40;
const BW = PAD * 2 + COLW * 2 + GAP, BH = 1180;
const board = new Pixels(BW, BH);
panel(board, 0, 0, BW, BH, 0, '#e4e4ea');
drawText(board, 'SHELLTOWN - ICON AND LOGOTYPE', PAD, 24, 4, INK);
drawText(board, 'THE TOWER AND ITS DISTRICT: WHITE PLATE, BLACK TOWER, TWO GREYS ON A GRID, MACOS TEMPLATE', PAD, 62, 2, '#3d3a55');

const py = 110;
[false, true].forEach((dark, i) => {
  const x0 = PAD + i * (COLW + GAP), y0 = py;
  panel(board, x0, y0, COLW, 600, 20, dark ? '#1c1b22' : '#f6f5f9');
  const lc = dark ? '#a29fb8' : '#5c5876';
  drawText(board, dark ? 'DARK BACKGROUND' : 'LIGHT BACKGROUND', x0 + 24, y0 + 16, 2, lc);
  blit(board, render(512), x0 + 24, y0 + 40);
  drawText(board, '512', x0 + 74, y0 + 40 + 512 + 16, 2, lc);
  const rx = x0 + 24 + 512 + 36;
  blit(board, render(128), rx, y0 + 40); drawText(board, '128', rx, y0 + 40 + 134, 2, lc);
  blit(board, render(32), rx, y0 + 214); drawText(board, '32', rx, y0 + 214 + 38, 2, lc);
  blit(board, render(16), rx, y0 + 300); drawText(board, '16', rx, y0 + 300 + 22, 2, lc);
  drawText(board, 'ZOOM X6', rx, y0 + 372, 2, lc);
  const sm = render(16);
  for (let y = 0; y < 16; y++) for (let x = 0; x < 16; x++) {
    const c = sm.get(x, y); if (!alpha(c)) continue;
    blit(board, rasterize([{ t: 'rect', x: 0, y: 0, w: 1, h: 1, r: 0, f: toHex(c) + alpha(c).toString(16).padStart(2, '0') }], 1, 1, 6, 6, 1), rx + x * 6, y0 + 396 + y * 6);
  }
});

// Fake Dock: neutral icons without a brand, the Shelltown icon in the middle.
const dy = py + 600 + 16, DW = COLW * 2 + GAP;
panel(board, PAD, dy, DW, 220, 20, { x0: 0, y0: dy, x1: DW, y1: dy + 220, stops: [[0, '#3f5f9a'], [0.55, '#7d5fb0'], [1, '#d58a7a']] });
drawText(board, 'IN THE DOCK', PAD + 24, dy + 16, 2, '#ffffffdd');
const barW = 7 * 100 + 60, barX = PAD + (DW - barW) / 2;
panel(board, barX, dy + 80, barW, 114, 34, '#ffffff3c');
[0, 1, 2, 3, 4, 5, 6].forEach((kind, i) => {
  const scaled = rasterize(kind === 3 ? symbol() : neutralIcon(kind), 1024, 1024, 118, 118);
  blit(board, scaled, Math.round(barX + 30 + i * 100 - 11), dy + 80 + 114 / 2 - 59 - 3);
});
panel(board, Math.round(barX + 30 + 3 * 100 + 50 - 3), dy + 80 + 114 - 8, 6, 6, 3, '#ffffffd0');

// Logotypes.
const ly = dy + 220 + 16;
[false, true].forEach((dark, i) => {
  const bx = PAD + i * (COLW + GAP);
  panel(board, bx, ly, COLW, 150, 20, dark ? '#1c1b22' : '#f6f5f9');
  const l = lockup(dark), k = Math.min((COLW - 80) / l.w, 110 / l.h);
  blit(board, rasterize(l.shapes, l.w, l.h, Math.round(l.w * k), Math.round(l.h * k)), bx + Math.round((COLW - l.w * k) / 2), ly + Math.round((150 - l.h * k) / 2));
});
save('AppIcon-planche.png', board);

console.log(`icon: ${join(outDir, 'AppIcon.icns')}`);
