// Idle: adaptive pacing of the render loop, without touching the rendering itself.
//
// The world asks for a frame through requestAnimationFrame. This module wraps requestAnimationFrame for the world's callbacks only
// (those registered during `world.start()`), and delays them when nothing is happening:
//   - an input (mouse, keyboard, wheel, touch) or an important event (permission request, new agent, room,
//     conversation opening or closing, floor change) restores full pace at once, even in the middle
//     of a delay: the pending callback is fired right away;
//   - with nothing of the sort for 4 s, the pace drops in steps depending on whether the window is active and whether a conversation
//     is open;
//   - page hidden: `main.ts` already stops the loop.
// The page's other callbacks (chat layout, interface springs) are never delayed.
import type { Client } from './client.ts';
import type { AppEvents } from './appcontext.ts';
import type { Bus } from './bus.ts';

export interface GovernorOptions {
  /** A conversation is open. */
  conversation: () => boolean;
  /** "Reduce animations": idle arrives sooner. */
  reduced: () => boolean;
  /** The view is a still picture (the city at rest): nothing moves until an input or an event. */
  still?: () => boolean;
  /** Nobody walks in the office: only its animation tick (8 a second) changes the picture. */
  calm?: () => boolean;
}

/** With no activity for less than this delay (ms), full pace. */
const GRACE_MS = 4000;

/** Interval between two world callbacks, in ms, depending on the time spent without activity. */
export function intervalFor(idleMs: number, focused: boolean, conversation: boolean, still = false, calm = false): number {
  if (idleMs < GRACE_MS) return 0;
  // A still picture (the city at rest) only redraws its live overlay: four times a second is enough.
  if (still) return 250;
  // Agents move, so we keep it lively. Active window: 30 fps, 20 after 1 min, 12 after 5 min. Inactive: 8, then 4.
  // Conversation open: the scene is dimmed behind it, 15 fps is enough.
  if (!focused) return idleMs < 120_000 ? 125 : 250;
  // Nobody walks: more frames than the animation tick draw the same pixel-art picture again (#88: each one costs the page, the GPU
  // process and the host).
  if (calm) return 125;
  if (conversation) return 66;
  return idleMs < 60_000 ? 33 : idleMs < 300_000 ? 50 : 83;
}

export interface Governor {
  /** To be called around `world.start()`: the callbacks requested during the call are the world's. */
  adopt(start: () => void): void;
  /** Restores full pace right away (input: 4 s of grace). */
  wake(): void;
  /** Off: the world runs as before (comparison measurements). */
  enabled: boolean;
  /** Last interval applied (ms), for measurements. */
  readonly interval: number;
  /** World callbacks delayed then fired, for measurements. */
  readonly stats: { delayed: number; immediate: number; wakes: number };
}

export function installGovernor(opts: GovernorOptions, client: Client, events: Bus<AppEvents>): Governor {
  const nativeRaf = window.requestAnimationFrame.bind(window);
  const nativeCaf = window.cancelAnimationFrame.bind(window);
  const loops = new Set<FrameRequestCallback>();
  let adopting = false;
  let lastActivity = performance.now();
  let nextVirtual = -1;
  const pending = new Map<number, { cb: FrameRequestCallback; timer: number; raf: number }>();
  const stats = { delayed: 0, immediate: 0, wakes: 0 };
  let interval = 0;
  let enabled = true;

  const focused = (): boolean => document.hasFocus();
  const compute = (): number => {
    const idle = performance.now() - lastActivity, isFocused = focused();
    // Calm counts only after the grace period of a real input, reduced motion included (a drag stays at full pace).
    const calm = idle >= GRACE_MS && isFocused && opts.calm?.() === true;
    return intervalFor(opts.reduced() ? Math.max(idle, GRACE_MS) : idle, isFocused, opts.conversation(), opts.still?.() === true, calm);
  };

  const fire = (id: number): void => {
    const p = pending.get(id);
    if (p === undefined) return;
    p.timer = 0;
    p.raf = nativeRaf((t) => { pending.delete(id); p.cb(t); });
  };

  window.requestAnimationFrame = (cb: FrameRequestCallback): number => {
    if (adopting) loops.add(cb);
    if (!loops.has(cb)) return nativeRaf(cb);
    interval = enabled ? compute() : 0;
    if (interval === 0) { stats.immediate++; return nativeRaf(cb); }
    stats.delayed++;
    const id = nextVirtual--;
    pending.set(id, { cb, timer: window.setTimeout(() => fire(id), interval), raf: 0 });
    return id;
  };
  window.cancelAnimationFrame = (id: number): void => {
    const p = pending.get(id);
    if (p === undefined) { nativeCaf(id); return; }
    window.clearTimeout(p.timer);
    if (p.raf !== 0) nativeCaf(p.raf);
    pending.delete(id);
  };

  const resume = (): void => {
    interval = 0;
    for (const [id, p] of pending) {
      if (p.timer !== 0) { window.clearTimeout(p.timer); p.timer = 0; stats.wakes++; fire(id); }
    }
  };
  /** User input: 4 s of full pace. */
  const wake = (): void => { lastActivity = performance.now(); resume(); };
  /** Engine event (an agent arrives, a request is waiting): a short wake-up, 1.5 s, so as not to stay awake under a continuous stream. */
  const nudge = (): void => { lastActivity = Math.max(lastActivity, performance.now() - (GRACE_MS - 1500)); resume(); };

  for (const ev of ['pointermove', 'pointerdown', 'pointerup', 'keydown', 'wheel', 'touchstart', 'focus', 'resize']) {
    window.addEventListener(ev, wake, { passive: true, capture: true });
  }
  document.addEventListener('visibilitychange', wake);
  for (const name of ['open-conversation', 'close-conversation', 'session-focus'] as const) events.on(name, wake);
  // What changes on screen without a gesture: an agent arrives, a room moves, someone is waiting for an answer.
  client.bus.on('session:added', nudge);
  client.bus.on('room:changed', nudge);
  client.bus.on('snapshot', nudge);
  client.bus.on('session:updated', ({ session, previous }) => {
    if (session.state !== previous.state && session.state.startsWith('waiting')) nudge();
  });

  return {
    adopt(start) { adopting = true; try { start(); } finally { adopting = false; } },
    wake,
    get enabled() { return enabled; },
    set enabled(v: boolean) { enabled = v; if (!v) resume(); },
    get interval() { return interval; },
    stats,
  };
}
