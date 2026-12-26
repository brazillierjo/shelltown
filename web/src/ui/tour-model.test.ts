import { describe, expect, it } from 'vitest';
import { LANGS } from '../core/catalog.ts';
import type { Key } from '../core/i18n.ts';
import { uiTables } from '../locales/ui.ts';
import type { DemoStatus } from '../../../shared/protocol/protocol.d.ts';
import { Client } from '../core/client.ts';
import type { Transport } from '../core/transport.ts';
import { LOCATE_MS, TOUR_STEPS, agentBox, endWithDemo, firstInView, frameAround, locateDue, placeBeside, placeCaption, stepAfter, tourSteps, type TourZone } from './tour-model.ts';

const view = { w: 1200, h: 800 };

describe('the steps of the tour', () => {
  it('one per zone, short, and the banner last', () => {
    const zones = TOUR_STEPS.map((s) => s.zone);
    expect(new Set(zones).size).toBe(zones.length);
    expect(zones.length).toBeLessThanOrEqual(14);
    expect(zones.at(-1)).toBe('demo');
  });
  it('a zone that is not on screen has no step; the last step is always there', () => {
    const here = new Set<TourZone>(['office', 'sidebar', 'dashboard']);
    expect(tourSteps((z) => here.has(z)).map((s) => s.zone)).toEqual(['office', 'sidebar', 'dashboard', 'demo']);
    expect(tourSteps(() => false).map((s) => s.zone)).toEqual(['demo']);
    expect(tourSteps(() => true)).toEqual([...TOUR_STEPS]);
  });
  it('the terminals\' font, in a conversation the tour opens, comes with the agent framed before it', () => {
    expect(tourSteps((z) => z === 'agent').map((s) => s.zone)).toEqual(['agent', 'termfont', 'demo']);
    expect(tourSteps((z) => z === 'termfont').map((s) => s.zone)).toEqual(['demo']);
  });
  it('every step says its zone in the eight languages, in one short line, never a wall of text', () => {
    const lines: Key[] = TOUR_STEPS.map((s) => s.text);
    const words: Key[] = [...TOUR_STEPS.map((s) => s.name), 'tour.label', 'tour.count', 'tour.back', 'tour.done', 'tour.replay', 'demo.leave'];
    for (const lang of LANGS) {
      const table = uiTables[lang] ?? {};
      for (const k of [...lines, ...words]) expect(table[k], `${lang}:${k}`).toBeTruthy();
      for (const k of lines) expect([...(table[k] ?? '')].length, `${lang}:${k}`).toBeLessThanOrEqual(150);
      for (const k of words) expect([...(table[k] ?? '')].length, `${lang}:${k}`).toBeLessThanOrEqual(30);
    }
  });
  it('the assistants\' step says where they are hidden, in the words of Settings', () => {
    for (const lang of LANGS) {
      const table = uiTables[lang] ?? {};
      expect(table['tour.assistant.t'], lang).toContain(table['set.assistants']);
      expect(table['tour.assistant.t'], lang).toContain(table['set.office']);
    }
  });
});

describe('moving through the tour', () => {
  it('Next goes on and ends after the last step; Back stops at the first', () => {
    expect(stepAfter(0, 3, 'next')).toBe(1);
    expect(stepAfter(2, 3, 'next')).toBeNull();
    expect(stepAfter(2, 3, 'back')).toBe(1);
    expect(stepAfter(0, 3, 'back')).toBe(0);
  });
});

describe('framing a zone', () => {
  it('pads the zone in whole pixels', () => {
    expect(frameAround({ x: 100.4, y: 50.6, w: 40, h: 20 }, view, 6, 4)).toEqual({ x: 94, y: 45, w: 52, h: 32 });
  });
  it('keeps the frame inside the window, a zone along its edge included', () => {
    expect(frameAround({ x: 1170, y: 0, w: 40, h: 30 }, view, 6, 4)).toEqual({ x: 1164, y: 4, w: 32, h: 32 });
    expect(frameAround({ x: -50, y: -50, w: 2000, h: 2000 }, view, 6, 4)).toEqual({ x: 4, y: 4, w: 1192, h: 792 });
  });
  it('an agent\'s box stands on its feet; an assistant\'s is smaller', () => {
    expect(agentBox({ x: 100, y: 200, scale: 2 }, false)).toEqual({ x: 84, y: 144, w: 32, h: 60 });
    const sub = agentBox({ x: 100, y: 200, scale: 2 }, true);
    expect(sub.h).toBeCloseTo(45);
    expect(sub.y + sub.h).toBeCloseTo(203);
  });
  it('frames an agent that can be seen, not one at the edge of the window', () => {
    const pts = [{ id: 'a', x: 5, y: 300 }, { id: 'b', x: 600, y: 400 }];
    expect(firstInView(pts, view, 40)?.id).toBe('b');
    expect(firstInView([{ x: 600, y: 790 }], view, 40)).toBeNull();
  });
});

describe('placing the caption', () => {
  const box = { w: 300, h: 100 };
  it('under the frame, centred on it', () => {
    expect(placeCaption({ x: 400, y: 100, w: 200, h: 50 }, box, view, 12, 16)).toEqual({ x: 350, y: 162 });
  });
  it('above it when the bottom of the window is too close', () => {
    expect(placeCaption({ x: 400, y: 600, w: 200, h: 120 }, box, view, 12, 16)).toEqual({ x: 350, y: 488 });
  });
  it('beside a tall zone at the window\'s side', () => {
    expect(placeCaption({ x: 1120, y: 60, w: 60, h: 700 }, box, view, 12, 16)).toEqual({ x: 808, y: 360 });
    expect(placeCaption({ x: 20, y: 60, w: 60, h: 700 }, box, view, 12, 16)).toEqual({ x: 92, y: 360 });
  });
  it('over the bottom of a zone as large as the window, never outside it', () => {
    expect(placeCaption({ x: 4, y: 4, w: 1192, h: 792 }, box, view, 12, 16)).toEqual({ x: 450, y: 684 });
    const p = placeCaption({ x: 1150, y: 10, w: 40, h: 30 }, box, view, 12, 16);
    expect(p.x + box.w).toBeLessThanOrEqual(view.w - 16);
    expect(p.y).toBe(52);
  });
  it('beside the frame only: none for a zone as large as the window (a walking agent\'s room the caption cannot stand clear of)', () => {
    expect(placeBeside({ x: 400, y: 100, w: 200, h: 50 }, box, view, 12, 16)).toEqual({ x: 350, y: 162 });
    expect(placeBeside({ x: 4, y: 4, w: 1192, h: 792 }, box, view, 12, 16)).toBeNull();
  });
  it('a window narrower than the caption keeps its left edge in view', () => {
    expect(placeCaption({ x: 10, y: 10, w: 20, h: 20 }, box, { w: 200, h: 800 }, 12, 16).x).toBe(16);
  });
});

describe('the tour lives with the demo', () => {
  const demo = (active: boolean): DemoStatus => ({ active, scenario: 'tour', seed: 1, speed: 1 } as DemoStatus);
  it('ends as soon as the demo stops, however it stops, and only then', () => {
    const client = new Client({ onStatus: () => () => {}, onLines: () => () => {}, onHostEvent: () => () => {} } as unknown as Transport, 'en');
    let ended = 0;
    client.model.demo = demo(true);
    endWithDemo(client, () => ended++);
    client.bus.emit('demo', demo(true));
    client.bus.emit('snapshot', client.model);
    expect(ended).toBe(0);
    // Settings' switch (or the banner): the engine says the demo stopped.
    client.model.demo = demo(false);
    client.bus.emit('demo', client.model.demo);
    expect(ended).toBe(1);
    // An engine restarted or reconnected without the demo: its snapshot has none.
    client.model.demo = null;
    client.bus.emit('snapshot', client.model);
    expect(ended).toBe(2);
  });
});

describe('the frame looks for its zone', () => {
  it('at a new step, at every frame while the camera moves, else a few times a second', () => {
    expect(locateDue(1000, 990, false, false)).toBe(true);
    expect(locateDue(1000, 990, true, true)).toBe(true);
    expect(locateDue(1000, 990, true, false)).toBe(false);
    expect(locateDue(1000 + LOCATE_MS, 1000, true, false)).toBe(true);
    expect(LOCATE_MS).toBeGreaterThanOrEqual(100);
  });
});
