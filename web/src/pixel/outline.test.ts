// The ink outline of a character, on plain pixels: no canvas here, the real app shows the picture.
import { describe, expect, it } from 'vitest';
import { outlinePixels, rng } from './nyc.ts';

const INK = [26, 27, 38];
/** A pixel as the 32-bit value an ImageData buffer holds, whatever the machine's byte order. */
const packed = (r: number, g: number, b: number, a: number): number => new Uint32Array(new Uint8Array([r, g, b, a]).buffer)[0];
const outlined = (bytes: Uint8ClampedArray, w: number, h: number): Uint8ClampedArray => {
  const copy = bytes.slice();
  outlinePixels(new Uint32Array(copy.buffer), w, h, packed(INK[0], INK[1], INK[2], 255));
  return copy;
};

/** The rule, spelled out byte by byte: an empty pixel (no alpha) touching the drawing on a side becomes ink, nothing else changes. */
function reference(bytes: Uint8ClampedArray, w: number, h: number): Uint8ClampedArray {
  const out = bytes.slice(), on = (x: number, y: number): boolean => x >= 0 && x < w && y >= 0 && y < h && bytes[(y * w + x) * 4 + 3] > 0;
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
    if (on(x, y) || !(on(x - 1, y) || on(x + 1, y) || on(x, y - 1) || on(x, y + 1))) continue;
    out.set([...INK, 255], (y * w + x) * 4);
  }
  return out;
}

describe('the ink outline of a character', () => {
  it('inks the four sides of a lone pixel, not its corners, and leaves the pixel as it was', () => {
    const bytes = new Uint8ClampedArray(5 * 5 * 4);
    bytes.set([200, 100, 50, 255], (2 * 5 + 2) * 4);
    const out = outlined(bytes, 5, 5), at = (x: number, y: number): number[] => [...out.subarray((y * 5 + x) * 4, (y * 5 + x) * 4 + 4)];
    expect(at(2, 2)).toEqual([200, 100, 50, 255]);
    for (const [x, y] of [[1, 2], [3, 2], [2, 1], [2, 3]]) expect(at(x, y)).toEqual([...INK, 255]);
    for (const [x, y] of [[1, 1], [3, 3], [0, 2], [2, 0], [4, 4]]) expect(at(x, y)).toEqual([0, 0, 0, 0]);
  });
  it('is one pixel thick: the outline never counts as the drawing, even where the drawing is ink itself or translucent', () => {
    const bytes = new Uint8ClampedArray(7 * 1 * 4);
    bytes.set([...INK, 255], 0);
    bytes.set([9, 9, 9, 40], 6 * 4);
    const out = outlined(bytes, 7, 1), alpha = Array.from({ length: 7 }, (_, x) => out[x * 4 + 3]);
    expect(alpha).toEqual([255, 255, 0, 0, 0, 255, 40]);
  });
  it('gives the same picture as the rule applied byte by byte, on random drawings of every size', () => {
    const rand = rng(7);
    for (let n = 0; n < 300; n++) {
      const w = 1 + Math.floor(rand() * 40), h = 1 + Math.floor(rand() * 44), bytes = new Uint8ClampedArray(w * h * 4);
      const fill = rand();
      for (let i = 0; i < w * h; i++) {
        if (rand() > fill) continue;
        // Mostly opaque, as the characters are; some translucent (steam, a thought bubble); some painted in the ink itself.
        const a = rand() < 0.8 ? 255 : 1 + Math.floor(rand() * 254);
        bytes.set(rand() < 0.1 ? [...INK, a] : [Math.floor(rand() * 256), Math.floor(rand() * 256), Math.floor(rand() * 256), a], i * 4);
      }
      expect(outlined(bytes, w, h)).toEqual(reference(bytes, w, h));
    }
  });
});
