import { describe, expect, it } from 'vitest';
import { EVENTS } from '../sim/events.ts';
import { DIRECTIONS, nightDirection } from './directions.ts';
import * as N from './nyc.ts';
import {
  DECOR, drawFireworks, drawSkyLive, drawSwag, drawSwagBulbs, drawWindowBulbs, drawWindowDecor, NO_SEASON, paintSnow, paintVignette,
  PIECES, seasonOf, skyLive, SNOW_LAYERS, swagLit, VIGNETTE, type Piece, type SeasonalTheme, type Swag,
} from './seasonal.ts';

type Rect = { x: number; y: number; w: number; h: number; colour: string };

/** Intentionally narrow mock: integer rectangles in palette colours only; any other Canvas API use throws. */
function canvasMock(): { c: CanvasRenderingContext2D; rects: Rect[] } {
  const rects: Rect[] = [];
  const context = {
    fillStyle: '',
    fillRect(x: number, y: number, w: number, h: number) {
      expect([x, y, w, h].every(Number.isInteger)).toBe(true);
      expect(w).toBeGreaterThan(0); expect(h).toBeGreaterThan(0);
      expect(this.fillStyle).toMatch(/^#[0-9a-f]{6}$/i);
      rects.push({ x, y, w, h, colour: this.fillStyle });
    },
  };
  return { c: context as unknown as CanvasRenderingContext2D, rects };
}
const pixels = (rects: readonly Rect[]): Set<string> => new Set(rects.flatMap((r) => Array.from({ length: r.w * r.h }, (_, i) => `${r.x + (i % r.w)},${r.y + Math.floor(i / r.w)}`)));
const themes: SeasonalTheme[] = [...Object.values(DIRECTIONS), nightDirection()];
const SWAGS: Swag[] = ['garland', 'lights', 'hearts', 'bunting', 'pastel', 'streamers', 'leaves', 'lanterns'];

describe('seasonal pieces', () => {
  it('every piece stays within its declared size, in every ambience and phase, and its lights touch only its own pixels', () => {
    for (const [id, piece] of Object.entries(PIECES)) for (const T of themes) for (const t of [-3, 0, 0.8, 1.7, 2.6, 100_000]) {
      const { c, rects } = canvasMock();
      piece.draw(c, T, 8, 12, t);
      expect(rects.length, id).toBeGreaterThan(0);
      for (const r of rects) {
        expect(r.x, id).toBeGreaterThanOrEqual(8); expect(r.y, id).toBeGreaterThanOrEqual(12);
        expect(r.x + r.w, id).toBeLessThanOrEqual(8 + piece.w); expect(r.y + r.h, id).toBeLessThanOrEqual(12 + piece.h);
      }
      const frame = (piece as Piece).frame;
      if (frame === undefined) continue;
      const lit = canvasMock();
      frame(lit.c, T, 8, 12, t);
      const own = pixels(rects);
      for (const r of lit.rects) expect(own.has(`${r.x},${r.y}`), id).toBe(true);
      // Four phases at most: the cached pictures of a blinking tree stay four.
      expect(new Set([0, 1, 2, 3, 4, 5, 6, 7].map((k) => { const m = canvasMock(); frame(m.c, T, 0, 0, k / 1.2 + 0.01); return JSON.stringify(m.rects); })).size, id).toBeLessThanOrEqual(4);
    }
  });

  it('a carved pumpkin glows at night; the art leaves the ambience untouched', () => {
    const day = canvasMock(), night = canvasMock(), T = themes[0], before = JSON.stringify(T);
    PIECES.pumpkin.draw(day.c, T, 0, 0, 0);
    PIECES.pumpkin.draw(night.c, nightDirection(), 0, 0, 0);
    expect(day.rects).not.toEqual(night.rects);
    for (const piece of Object.values(PIECES)) piece.draw(day.c, T, 0, 0, 1);
    expect(JSON.stringify(T)).toBe(before);
  });
});

describe('what each event puts where', () => {
  it('every event of the calendar has its decor, and every piece is used', () => {
    expect(Object.keys(DECOR).sort()).toEqual(EVENTS.map((e) => e.id).sort());
    const used = Object.values(DECOR).flatMap((d) => ['lobby' in d ? [d.lobby] : [], 'lounge' in d ? [d.lounge] : [], 'room' in d ? d.room : [], 'sill' in d ? d.sill : []].flat());
    expect([...new Set(used)].sort()).toEqual(Object.keys(PIECES).sort());
  });

  it('each place takes the first active event offering it; the sky takes them all', () => {
    expect(NO_SEASON).toMatchObject({ key: '', lobby: null, lounge: null, room: [], swag: null, sill: [], snow: false, fireworks: false, bats: false });
    const eve = seasonOf(['new-year', 'snow']);
    expect(eve.lobby).toBe(PIECES['balloons-gold']); expect(eve.swag).toBe('streamers');
    expect(eve.snow).toBe(true); expect(eve.fireworks).toBe(true);
    const feb = seasonOf(['lunar-new-year', 'valentine', 'snow']);
    expect(feb.lobby).toBe(PIECES.mandarin); expect(feb.swag).toBe('lanterns'); expect(feb.key).toBe('lunar-new-year,valentine,snow');
    const snow = seasonOf(['snow']);
    expect(snow.lobby).toBeNull(); expect(snow.swag).toBeNull(); expect(snow.snow).toBe(true);
    expect(seasonOf(['christmas', 'snow']).room).toEqual([PIECES['tree-s'], PIECES.presents]);
  });

  it('a swag hangs within its pane under the head, and only lights blink', () => {
    for (const kind of SWAGS) for (const T of themes) {
      const { c, rects } = canvasMock();
      drawSwag(c, T, kind, 40, 93, 7, 1);
      expect(rects.length, kind).toBeGreaterThan(0);
      for (const r of rects) {
        expect(r.x, kind).toBeGreaterThanOrEqual(39); expect(r.x + r.w, kind).toBeLessThanOrEqual(95);
        expect(r.y, kind).toBeGreaterThanOrEqual(6); expect(r.y + r.h, kind).toBeLessThanOrEqual(30);
      }
      const lit = canvasMock();
      drawSwagBulbs(lit.c, T, kind, 40, 93, 7, 2);
      expect(lit.rects.length > 0, kind).toBe(swagLit(kind));
      const own = pixels(rects);
      for (const r of lit.rects) expect(own.has(`${r.x},${r.y}`), kind).toBe(true);
    }
  });

  it('things on the sill stand on it, every other pane, never left of the lobby', () => {
    const bays = [8, 66, 124, 182, 240, 298, 356];
    const { c, rects } = canvasMock();
    drawWindowDecor(c, themes[0], seasonOf(['halloween']), bays, 130, 0);
    const sill = rects.filter((r) => r.y > 40);
    expect(sill.length).toBeGreaterThan(0);
    expect(Math.max(...sill.map((r) => r.y + r.h))).toBe(81);
    expect(Math.min(...sill.map((r) => r.x))).toBeGreaterThanOrEqual(130);
    // Panes 2 and 4 (from 0): panes 0 is left of the lobby's edge, the odd ones stay clear.
    expect(new Set(sill.map((r) => Math.floor(r.x / 58)))).toEqual(new Set([2, 4]));
    const bulbs = canvasMock();
    drawWindowBulbs(bulbs.c, themes[0], seasonOf(['valentine']), bays, 1);
    expect(bulbs.rects).toEqual([]);
  });
});

describe('the sky', () => {
  it('fireworks are deterministic and clipped to their rectangle, with bounded work', () => {
    for (const t of [-5, 0, 1.25, 8.5, 100_000]) {
      const first = canvasMock(), second = canvasMock();
      drawFireworks(first.c, themes[0], 10.25, 20.25, t, 7, 5);
      drawFireworks(second.c, themes[0], 10.25, 20.25, t, 7, 5);
      expect(first.rects).toEqual(second.rects);
      expect(first.rects.length).toBeLessThanOrEqual(144);
      for (const r of first.rects) {
        expect(r.x).toBeGreaterThanOrEqual(10); expect(r.x + r.w).toBeLessThanOrEqual(17);
        expect(r.y).toBeGreaterThanOrEqual(20); expect(r.y + r.h).toBeLessThanOrEqual(25);
      }
    }
  });

  it('fireworks and bats show at dusk and at night only; snow always', () => {
    const party = seasonOf(['new-year']), spooky = seasonOf(['halloween']);
    for (const s of [party, spooky]) {
      const day = canvasMock(), night = canvasMock();
      drawSkyLive(day.c, DIRECTIONS['1a'], s, 8, 400, 1.4);
      drawSkyLive(night.c, nightDirection(), s, 8, 400, 1.4);
      expect(day.rects).toEqual([]); expect(night.rects.length).toBeGreaterThan(0);
      expect(skyLive(DIRECTIONS['1a'], s)).toBe(false); expect(skyLive(DIRECTIONS['1c'], s)).toBe(true);
    }
    expect(skyLive(DIRECTIONS['1b'], seasonOf(['snow']))).toBe(true);
    expect(skyLive(nightDirection(), seasonOf(['christmas']))).toBe(false);
  });

  it('each snow layer stays within its rectangle, the same every time, sparser far away', () => {
    const counts = SNOW_LAYERS.map((_, layer) => {
      const a = canvasMock(), b = canvasMock();
      paintSnow(a.c, themes[0], 0, 0, 200, 74, layer); paintSnow(b.c, themes[0], 0, 0, 200, 74, layer);
      expect(a.rects).toEqual(b.rects);
      for (const r of a.rects) { expect(r.x).toBeGreaterThanOrEqual(-1); expect(r.x + r.w).toBeLessThanOrEqual(202); expect(r.y + r.h).toBeLessThanOrEqual(76); }
      return a.rects.length;
    });
    expect(counts[0]).toBeGreaterThan(counts[2] / 5);
  });
});

describe('the vignette of Settings', () => {
  it('draws every event on its own canvas and gives the world its geometry back', () => {
    const before = [N.WX0, N.WX1, N.OX];
    for (const e of EVENTS) {
      let fills = 0;
      const image = { data: new Uint8ClampedArray(VIGNETTE.w * VIGNETTE.h * 4) };
      const c = {
        canvas: { width: VIGNETTE.w, height: VIGNETTE.h }, fillStyle: '', globalAlpha: 1,
        fillRect() { fills++; }, getImageData: () => image, putImageData() { fills++; },
        save() {}, restore() {}, beginPath() {}, rect() {}, clip() {},
      } as unknown as CanvasRenderingContext2D;
      paintVignette(c, e.id);
      expect(fills, e.id).toBeGreaterThan(200);
      expect([N.WX0, N.WX1, N.OX]).toEqual(before);
    }
  });
});
