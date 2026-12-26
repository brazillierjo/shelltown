import { describe, expect, it } from 'vitest';
import { deskDraw, deskOf, DESK_ITEMS, DESK_MAX, lookFor, lookFromArray, lookOf, lookToArray, roleOf, toggleDesk } from './persona.ts';

describe('persona', () => {
  it("the seed's look is stable and survives the round trip", () => {
    for (const seed of [0, 42, 3180226561, 4294967295]) {
      const a = lookOf(seed);
      expect(lookOf(seed)).toEqual(a);
      expect(lookToArray(lookFromArray(a))).toEqual(a);
    }
  });
  it("the chosen look wins over the seed", () => {
    const look = { skin: 2, hair: 5, style: 'bun', shirt: 6, pants: 1, accessory: 'glasses', tie: 3 } as const;
    expect(lookFor({ appearanceSeed: 7, persona: null })).toEqual(lookOf(7));
    expect(lookFor({ appearanceSeed: 7, persona: { role: null, look, desk: null } })).toEqual([2, 5, 'bun', 6, 1, 'glasses', 3]);
  });
  it('reads a damaged array without crashing', () => {
    expect(lookFromArray([99, -1, 'inconnu', 'x', 9, 'monocle', 12])).toEqual({ skin: 4, hair: 0, style: 'short', shirt: 0, pants: 2, accessory: 'none', tie: 6 });
  });
  it('three objects at most, no duplicates', () => {
    let d = toggleDesk([], 'plant');
    d = toggleDesk(d, 'mug'); d = toggleDesk(d, 'lamp');
    expect(toggleDesk(d, 'books')).toEqual(d);
    expect(d.length).toBe(DESK_MAX);
    expect(toggleDesk(d, 'mug')).toEqual(['plant', 'lamp']);
  });
  it('default role and desk', () => {
    expect(roleOf({ persona: null })).toBeNull();
    expect(deskOf({ appearanceSeed: 7, persona: null })).toEqual(deskDraw(7));
  });
  it('the same seed draws the same desk objects: one to three, all different, from the closed list', () => {
    for (const seed of [0, 1, 42, 3180226561, 4294967295]) {
      const d = deskDraw(seed);
      expect(deskDraw(seed)).toEqual(d);
      expect(d.length).toBeGreaterThanOrEqual(1);
      expect(d.length).toBeLessThanOrEqual(DESK_MAX);
      expect(new Set(d).size).toBe(d.length);
      for (const item of d) expect(DESK_ITEMS).toContain(item);
    }
  });
  it('two neighbours rarely draw the same desk', () => {
    let same = 0;
    const counts = new Set<number>();
    for (let seed = 1000; seed < 3000; seed++) {
      const a = deskDraw(seed), b = deskDraw(seed + 1);
      counts.add(a.length);
      if ([...a].sort().join() === [...b].sort().join()) same++;
    }
    expect(same / 2000).toBeLessThan(0.08);
    expect([...counts].sort()).toEqual([1, 2, 3]);
  });
  it('a choice wins over the draw, and an empty desk is a choice, not the draw', () => {
    const look = null, role = null;
    expect(deskOf({ appearanceSeed: 7, persona: { role, look, desk: ['books'] } })).toEqual(['books']);
    expect(deskOf({ appearanceSeed: 7, persona: { role, look, desk: [] } })).toEqual([]);
    expect(deskOf({ appearanceSeed: 7, persona: { role: 'Architect', look, desk: null } })).toEqual(deskDraw(7));
  });
});
