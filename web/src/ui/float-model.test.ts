import { describe, expect, it } from 'vitest';
import { fitRect, moveRect, parseRect, rectText, resizeRect } from './float-model.ts';

const room = { left: 0, top: 38, right: 1200, bottom: 800 };
const min = { w: 320, h: 200 };

describe('a floating window', () => {
  it('stays whole inside the room, no smaller than its minimum', () => {
    expect(fitRect({ x: 1000, y: 700, w: 600, h: 400 }, room, min)).toEqual({ x: 600, y: 400, w: 600, h: 400 });
    expect(fitRect({ x: -50, y: 0, w: 100, h: 50 }, room, min)).toEqual({ x: 0, y: 38, w: 320, h: 200 });
    // A room smaller than the minimum: the window takes the room.
    expect(fitRect({ x: 0, y: 0, w: 600, h: 400 }, { left: 0, top: 38, right: 300, bottom: 200 }, min)).toEqual({ x: 0, y: 38, w: 300, h: 162 });
  });

  it('moves by its head and stops at the room\'s edges', () => {
    const start = { x: 100, y: 100, w: 400, h: 300 };
    expect(moveRect(start, 50, 20, room, min)).toEqual({ x: 150, y: 120, w: 400, h: 300 });
    expect(moveRect(start, -500, -500, room, min)).toEqual({ x: 0, y: 38, w: 400, h: 300 });
    expect(moveRect(start, 5000, 5000, room, min)).toEqual({ x: 800, y: 500, w: 400, h: 300 });
  });

  it('resizes from an edge or a corner, the opposite side still', () => {
    const start = { x: 100, y: 100, w: 400, h: 300 };
    expect(resizeRect(start, 'se', 40, 30, room, min)).toEqual({ x: 100, y: 100, w: 440, h: 330 });
    expect(resizeRect(start, 'w', -40, 0, room, min)).toEqual({ x: 60, y: 100, w: 440, h: 300 });
    expect(resizeRect(start, 'n', 0, 250, room, min)).toEqual({ x: 100, y: 200, w: 400, h: 200 });
    expect(resizeRect(start, 'nw', -500, -500, room, min)).toEqual({ x: 0, y: 38, w: 500, h: 362 });
    expect(resizeRect(start, 'e', -300, 0, room, min)).toEqual({ x: 100, y: 100, w: 320, h: 300 });
  });

  it('is kept and read back as text', () => {
    expect(rectText({ x: 10.4, y: 20, w: 300, h: 200.6 })).toBe('10,20,300,201');
    expect(parseRect('10,20,300,201')).toEqual({ x: 10, y: 20, w: 300, h: 201 });
    for (const bad of [null, '', '1,2,3', '1,2,3,4,5', '-1,2,3,4', '1,2,0,4', 'a,b,c,d', '1, 2,3,4']) expect(parseRect(bad)).toBeNull();
  });
});
