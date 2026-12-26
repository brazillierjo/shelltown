import { describe, expect, it } from 'vitest';
import { CAT_VISIT_MS, LONG_TOOL_MS, WEAR_FIRST_MUG_MS, catVisitOf, leansBack, mugsFor, wearStep, type Wear } from './office-life.ts';
import { IDLE_BREAK_MIN_MS, type Intent } from './truth.ts';

const H = 3_600_000;
const type: Intent = { kind: 'type' };
const tool = (since: number): Intent => ({ kind: 'tool', family: 'command', icon: 'terminal', label: 'Terminal', since });

describe('the cat knows who needs you (P11)', () => {
  it('visits nobody before a few minutes of waiting', () => {
    expect(catVisitOf([{ id: 'a', since: 0 }], CAT_VISIT_MS - 1)).toBeNull();
    expect(catVisitOf([], 10 * CAT_VISIT_MS)).toBeNull();
  });
  it('visits the one that has waited longest', () => {
    expect(catVisitOf([{ id: 'a', since: 0 }], CAT_VISIT_MS)).toBe('a');
    expect(catVisitOf([{ id: 'b', since: 5000 }, { id: 'a', since: 9000 }, { id: 'c', since: 1000 }], 10 * CAT_VISIT_MS)).toBe('c');
  });
  it('ignores a recent wait beside a long one, and breaks ties by id', () => {
    expect(catVisitOf([{ id: 'new', since: CAT_VISIT_MS }, { id: 'old', since: 0 }], CAT_VISIT_MS + 1)).toBe('old');
    expect(catVisitOf([{ id: 'z', since: 0 }, { id: 'k', since: 0 }], CAT_VISIT_MS)).toBe('k');
  });
});

describe('long commands: lean back and watch (P2)', () => {
  it('only for a tool running long enough, from the tool\'s own start', () => {
    expect(leansBack(tool(1000), 1000 + LONG_TOOL_MS - 1)).toBe(false);
    expect(leansBack(tool(1000), 1000 + LONG_TOOL_MS)).toBe(true);
    expect(leansBack(type, 10 * LONG_TOOL_MS)).toBe(false);
    expect(leansBack({ kind: 'wait', since: 0 }, 10 * LONG_TOOL_MS)).toBe(false);
  });
});

describe('the wear of a long session (P5)', () => {
  const fresh = (): Wear => ({ ms: 0, at: null });
  it('first look: the current work state\'s own time, nothing for another state', () => {
    const w = fresh(); wearStep(w, type, 0, 3 * H); expect(w).toEqual({ ms: 3 * H, at: 3 * H });
    const v = fresh(); wearStep(v, { kind: 'sit' }, 0, 3 * H); expect(v.ms).toBe(0);
  });
  it('counts work between looks, not waits or a turn just ended', () => {
    const w = fresh();
    wearStep(w, type, 0, 0);
    wearStep(w, type, 0, 1000);
    expect(w.ms).toBe(1000);
    wearStep(w, { kind: 'wait', since: 1000 }, 1000, 5000);
    wearStep(w, { kind: 'sit' }, 5000, 9000);
    expect(w.ms).toBe(1000);
    wearStep(w, tool(9500), 9500, 10_000);
    expect(w.ms).toBe(1500);
  });
  it('a break clears it, and so does leaving', () => {
    const w: Wear = { ms: 5 * H, at: 0 };
    wearStep(w, { kind: 'pause' }, 0, 1000); expect(w.ms).toBe(0);
    const v: Wear = { ms: 5 * H, at: 0 };
    wearStep(v, { kind: 'leave' }, 0, 1000); expect(v.ms).toBe(0);
  });
  it('unseen for a while: the same state all along counts; a changed state may hide a break', () => {
    const same: Wear = { ms: H, at: 1000 };
    wearStep(same, type, 0, 1000 + H); expect(same.ms).toBe(2 * H);
    const changed: Wear = { ms: H, at: 1000 };
    wearStep(changed, type, 1000 + H - 60_000, 1000 + H); expect(changed.ms).toBe(60_000);
    // A change seen within less than the shortest break keeps what was counted.
    const quick: Wear = { ms: H, at: 1000 };
    wearStep(quick, tool(1500), 1500, 1000 + IDLE_BREAK_MIN_MS - 1); expect(quick.ms).toBe(H + IDLE_BREAK_MIN_MS - 1 - 500);
  });
  it('mugs: none before two hours, one an hour after, three at most', () => {
    expect(mugsFor(0)).toBe(0);
    expect(mugsFor(WEAR_FIRST_MUG_MS - 1)).toBe(0);
    expect(mugsFor(WEAR_FIRST_MUG_MS)).toBe(1);
    expect(mugsFor(3 * H)).toBe(2);
    expect(mugsFor(4 * H)).toBe(3);
    expect(mugsFor(40 * H)).toBe(3);
  });
});
