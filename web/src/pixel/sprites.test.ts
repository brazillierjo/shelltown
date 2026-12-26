// What a drawing may be cached as (#87): only plain rectangles are recorded, and only opaque whole-pixel ones go into a picture.
import { describe, expect, it } from 'vitest';
import { RectRecorder, opaqueOp, replayOps } from './sprites.ts';

describe('the rectangle recorder', () => {
  it('records each plain rectangle with its colour and alpha, as a real context draws it', () => {
    const r = new RectRecorder();
    r.fillStyle = '#123456'; r.fillRect(1, 2, 3, 4);
    r.globalAlpha = 0.5; r.fillStyle = '#abc'; r.fillRect(5, 6, 1, 1);
    expect(r.ops).toEqual(['#123456', 1, 1, 2, 3, 4, '#abc', 0.5, 5, 6, 1, 1]);
  });
  it('turns a negative size the other way and skips an empty one', () => {
    const r = new RectRecorder();
    r.fillStyle = '#000'; r.fillRect(10, 10, -4, -2); r.fillRect(0, 0, 0, 5); r.fillRect(0, 0, 5, 0);
    expect(r.ops).toEqual(['#000', 1, 6, 8, 4, 2]);
  });
  it('refuses what is not a plain rectangle: a gradient, a path, a property it does not know', () => {
    const r = new RectRecorder();
    r.fillStyle = {};
    expect(() => r.fillRect(0, 0, 1, 1)).toThrow(TypeError);
    expect(() => (r as unknown as { beginPath(): void }).beginPath()).toThrow();
    expect(() => { (r as unknown as Record<string, unknown>).lineWidth = 2; }).toThrow();
  });
  it('starts again empty', () => {
    const r = new RectRecorder();
    r.fillStyle = '#fff'; r.globalAlpha = 0.3; r.fillRect(0, 0, 1, 1);
    r.reset();
    expect([r.ops.length, r.fillStyle, r.globalAlpha]).toEqual([0, '', 1]);
  });
});

describe('an opaque rectangle', () => {
  it('is a hex colour at full alpha on whole pixels', () => {
    expect(opaqueOp(['#a1b2c3', 1, 0, 0, 2, 2], 0)).toBe(true);
    expect(opaqueOp(['#ABC', 1, -3, 4, 1, 1], 0)).toBe(true);
    expect(opaqueOp(['#000', 1, 0, 0, 1, 1, '#fff', 1, 2, 2, 1, 1], 6)).toBe(true);
  });
  it('is not when translucent, off the pixel grid or written another way', () => {
    expect(opaqueOp(['#000', 0.5, 0, 0, 1, 1], 0)).toBe(false);
    expect(opaqueOp(['#000', 1, 0.5, 0, 1, 1], 0)).toBe(false);
    expect(opaqueOp(['#000', 1, 0, 0, 1.5, 1], 0)).toBe(false);
    expect(opaqueOp(['rgba(0,0,0,1)', 1, 0, 0, 1, 1], 0)).toBe(false);
    expect(opaqueOp(['#00000080', 1, 0, 0, 1, 1], 0)).toBe(false);
  });
});

describe('replaying the rectangles', () => {
  it('draws the ops asked for, in order, then leaves the alpha at 1', () => {
    const calls: unknown[][] = [];
    const c = { fillStyle: '', globalAlpha: 1, fillRect: (...a: number[]) => calls.push([c.fillStyle, c.globalAlpha, ...a]) };
    const ops = ['#111', 1, 0, 0, 1, 1, '#222', 0.4, 1, 1, 2, 2, '#333', 1, 3, 3, 1, 1];
    replayOps(c as unknown as CanvasRenderingContext2D, ops, 6, 18);
    expect(calls).toEqual([['#222', 0.4, 1, 1, 2, 2], ['#333', 1, 3, 3, 1, 1]]);
    expect(c.globalAlpha).toBe(1);
  });
  it('touches nothing for an empty span', () => {
    const c = { fillStyle: '#keep', globalAlpha: 0.2, fillRect: () => { throw new Error('drawn'); } };
    replayOps(c as unknown as CanvasRenderingContext2D, ['#111', 1, 0, 0, 1, 1], 0, 0);
    expect([c.fillStyle, c.globalAlpha]).toEqual(['#keep', 0.2]);
  });
});
