import { afterEach, describe, expect, it, vi } from 'vitest';
import { dismiss, EASE, EASE_PANEL, rise, slide } from './slide.ts';

interface FakeAnimation { playState: string; onfinish: (() => void) | null; cancel(): void }

/** An element that records what it is asked to play; `finish` ends the last animation, `moving` stands for a move under way (what
 *  `getAnimations` returns, `at` its place in the computed style). */
function fake(at: Record<string, string> = {}) {
  const played: { frames: Keyframe[]; ms: number; easing: string; anim: FakeAnimation }[] = [];
  let moving: FakeAnimation[] = [];
  const el = {
    getAnimations: () => moving,
    animate(frames: Keyframe[], o: KeyframeAnimationOptions) {
      const anim: FakeAnimation = { playState: 'running', onfinish: null, cancel() { this.playState = 'idle'; } };
      played.push({ frames, ms: Number(o.duration), easing: String(o.easing), anim });
      return anim;
    },
  } as unknown as HTMLElement;
  vi.stubGlobal('getComputedStyle', () => ({ getPropertyValue: (k: string) => at[k] ?? '' }));
  return { el, played, finish: () => played.at(-1)?.anim.onfinish?.(), move: (a: FakeAnimation[]) => { moving = a; } };
}

afterEach(() => { vi.unstubAllGlobals(); });

describe('slide', () => {
  it('slides in from its edge on the panels\' curve, then drops the animation', () => {
    const f = fake();
    slide(f.el, 'right', () => false).in();
    const [p] = f.played;
    expect(p.frames).toEqual([{ opacity: 1, transform: 'translateX(100%)' }, { opacity: 1, transform: 'none' }]);
    expect([p.ms, p.easing]).toEqual([300, EASE_PANEL]);
    f.finish();
    expect(p.anim.playState).toBe('idle');
  });
  it('leaves faster for its own edge, then hands over', () => {
    const f = fake();
    let gone = false;
    slide(f.el, 'left', () => false).out(() => { gone = true; });
    expect(f.played[0].frames[1]).toEqual({ opacity: 1, transform: 'translateX(-100%)' });
    expect(f.played[0].ms).toBe(220);
    expect(gone).toBe(false);
    f.finish();
    expect(gone).toBe(true);
    expect(f.played[0].anim.playState).toBe('idle');
  });
  it('turned back halfway, leaves from where it is', () => {
    const f = fake({ opacity: '1', transform: 'matrix(1, 0, 0, 1, 300, 0)' });
    const fx = slide(f.el, 'right', () => false);
    fx.in();
    const first = f.played[0].anim;
    f.move([first]);
    fx.out(() => undefined);
    expect(first.playState).toBe('idle');
    expect(f.played[1].frames[0]).toEqual({ opacity: '1', transform: 'matrix(1, 0, 0, 1, 300, 0)' });
  });
  it('fades in place with reduced motion', () => {
    const f = fake();
    const fx = slide(f.el, 'right', () => true);
    fx.in(); fx.out(() => undefined);
    for (const { frames: ks } of f.played) for (const k of ks) expect(k.transform).toBe('none');
    expect(f.played.map((p) => [p.ms, p.frames.map((k) => k.opacity)])).toEqual([[240, [0, 1]], [180, [1, 0]]]);
  });
});

describe('rise', () => {
  it('fades in and out with a small rise', () => {
    const f = fake();
    const fx = rise(f.el, () => false);
    fx.in();
    expect(f.played[0].frames).toEqual([{ opacity: 0, translate: '0 4px' }, { opacity: 1, translate: '0 0' }]);
    expect(f.played[0].easing).toBe(EASE);
    let gone = false;
    fx.out(() => { gone = true; });
    expect(f.played[1].frames[1]).toEqual({ opacity: 0, translate: '0 4px' });
    expect(gone).toBe(false);
    f.finish();
    expect(gone).toBe(true);
  });
  it('keeps the fade alone with reduced motion: nothing moves', () => {
    const f = fake();
    const fx = rise(f.el, () => true);
    fx.in(); fx.out(() => undefined);
    for (const { frames: ks } of f.played) for (const k of ks) expect(k.translate).toBe('0 0');
    expect(f.played.map((p) => p.frames.map((k) => k.opacity))).toEqual([[0, 1], [1, 0]]);
  });
});

describe('dismiss', () => {
  /** A plate in the page: `exits` stands for the transitions its stylesheet starts once hidden. */
  function plate(exits: Promise<unknown>[]) {
    let removed = false;
    const el = { hidden: false, inert: false, getAnimations: () => exits.map((finished) => ({ finished })), remove: () => { removed = true; }, contains: () => false } as unknown as HTMLElement;
    return { el, removed: () => removed };
  }
  it('hides it at once, out of reach, and removes it once its exit has played', async () => {
    let end = (): void => undefined;
    const p = plate([new Promise<void>((r) => { end = r; })]);
    dismiss(p.el);
    expect([p.el.hidden, p.el.inert, p.removed()]).toEqual([true, true, false]);
    end();
    await Promise.resolve(); await Promise.resolve();
    expect(p.removed()).toBe(true);
  });
  it('removes it at once when nothing plays (reduced motion)', () => {
    const p = plate([]);
    dismiss(p.el);
    expect(p.removed()).toBe(true);
  });
  it('gives the focus back to what opened it, not to <body>', () => {
    const body = {};
    const inside = {};
    vi.stubGlobal('document', { body, activeElement: inside });
    const p = plate([]);
    (p.el as unknown as { contains: (n: unknown) => boolean }).contains = (n) => n === inside;
    let focused = 0;
    const opener = { isConnected: true, focus: () => { focused++; } } as unknown as HTMLElement;
    dismiss(p.el, opener);
    expect(focused).toBe(1);
    // The focus already went elsewhere on purpose (another field): it stays there.
    vi.stubGlobal('document', { body, activeElement: {} });
    dismiss(plate([]).el, opener);
    expect(focused).toBe(1);
    // The opener left the page: nothing to go back to.
    vi.stubGlobal('document', { body, activeElement: body });
    dismiss(plate([]).el, { isConnected: false, focus: () => { focused++; } } as unknown as HTMLElement);
    expect(focused).toBe(1);
  });
});
