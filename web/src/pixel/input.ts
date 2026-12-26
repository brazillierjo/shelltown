// The person's hands on the scene: a press, a drag, a click on an agent, on the cat or on the void, the wheel and the trackpad's pinch,
// and the keys (the avatar's, the zoom's, Tab and the arrows to choose an agent, Escape). Apart from world.ts because the inputs only
// drive the world through its public face, plus the few inner things they reach (`InputReach`).
import { pressConsumed } from '../core/press.ts';
import { parseAssistantId } from '../core/team.ts';
import * as N from './nyc.ts';
import type { PixelPlan } from './plan.ts';
import type { PixelWorld } from './world.ts';
import { ZoomGesture, wheelZoom } from './zoom.ts';

const ARROWS: Record<string, 'left' | 'right' | 'up' | 'down'> = { ArrowLeft: 'left', ArrowRight: 'right', ArrowUp: 'up', ArrowDown: 'down' };

/** What the inputs reach of the world besides its public face. */
export interface InputReach {
  /** The cat is under this point of the window (CSS px). */
  catAt(clientX: number, clientY: number): boolean;
  /** A point of the window (CSS px) on the floor (internal pixels). */
  toFloor(x: number, y: number): { px: number; py: number };
  plan(): PixelPlan | null;
  /** The avatar and the cat, where they stand. */
  player(): { ux: number; uy: number } | null;
  cat(): { ux: number; uy: number } | null;
  /** The avatar's direction keys held now. */
  keys: Set<string>;
}

/** Binds the canvas's pointer, wheel and gesture events, and the window's keys, to the world `w`. */
export function bindInput(c: HTMLCanvasElement, w: PixelWorld, r: InputReach): void {
  /** `dismissed`: the press closed something laid over the office (`core/press.ts`), which is all it does. */
  let drag: { x: number; y: number; moved: boolean; cx: number; cz: number; dismissed: boolean } | null = null;
  let lastClick = { id: '', at: 0 };
  const zoomGesture = new ZoomGesture();
  let webkitGesture = false, gestureScale = 1;
  c.addEventListener('pointerdown', (e) => { if (e.button !== 0) return; drag = { x: e.clientX, y: e.clientY, moved: false, cx: w.rig.cx.to, cz: w.rig.cz.to, dismissed: pressConsumed(e) }; c.setPointerCapture(e.pointerId); });
  c.addEventListener('pointermove', (e) => {
    if (drag !== null) {
      const dx = e.clientX - drag.x, dy = e.clientY - drag.y;
      if (!drag.moved && Math.hypot(dx, dy) > 5) drag.moved = true;
      // Held and moved, anywhere in the office: the view follows the hand, like a game map.
      if (drag.moved && !w.rig.inCity) { w.rig.framing = 'free'; c.style.cursor = 'grabbing'; const s = w.rig.s; w.rig.cx.to = drag.cx - dx / (s * N.U); w.rig.cz.to = drag.cz - dy / (s * N.D); w.rig.clampTarget(); w.rig.cx.snap(); w.rig.cz.snap(); }
      return;
    }
    // Out in Manhattan, the whole picture is the way back to the office.
    if (w.rig.inCity) { c.style.cursor = 'pointer'; return; }
    w.hoveredId = w.agentAt(e.clientX, e.clientY);
    w.hoveredRoom = w.hoveredId === null ? w.roomAtPoint(e.clientX, e.clientY) : null;
    c.style.cursor = w.hoveredId !== null || r.catAt(e.clientX, e.clientY) ? 'pointer' : 'grab';
  });
  c.addEventListener('pointerleave', () => { w.hoveredId = null; w.hoveredRoom = null; });
  c.addEventListener('pointerup', (e) => {
    const d = drag; drag = null;
    if (d === null) return;
    if (d.moved) { c.style.cursor = w.rig.inCity ? 'pointer' : 'grab'; return; }
    // In Manhattan a click anywhere goes back to the office, at its fit.
    if (w.rig.inCity) { w.enterOffice(); return; }
    const id = w.agentAt(e.clientX, e.clientY);
    const now = performance.now();
    if (id !== null) {
      // An assistant is not spoken to (it has no terminal of its own): the click opens its agent's conversation, right away,
      // without the avatar walking, and the conversation says which assistant it was.
      const asst = parseAssistantId(id);
      if (asst !== null) { w.walkToAgent(asst.sessionId, true, asst.subagentId); return; }
      // A conversation is open: the panel shows the agent clicked, at once; its own agent brings a folded panel back.
      if (w.selectedId !== null) { w.walkToAgent(id, true); return; }
      const dbl = lastClick.id === id && now - lastClick.at < 350;
      lastClick = { id, at: now };
      w.walkToAgent(id, dbl);
      return;
    }
    if (!d.dismissed && r.catAt(e.clientX, e.clientY)) { w.petCat(); return; }
    // A click in the void: the panels beside the office get out of the way (a folded conversation's tab brings it back).
    if (!d.dismissed) w.events.emit('void-click', {});
    if (w.selectedId !== null) return;
    const q = r.toFloor(e.clientX, e.clientY), ox = w.rig.geom.ox;
    const pt = { x: (q.px - ox) / N.U, z: (q.py - N.FY) / N.D };
    const plan = r.plan();
    if (plan !== null && pt.z > 0 && pt.z < plan.depth && pt.x > plan.x0 && pt.x < plan.width) w.walkTo(pt);
  });
  c.addEventListener('wheel', (e) => {
    e.preventDefault();
    if (webkitGesture) return;
    if (wheelZoom(e)) {
      const coarse = !e.ctrlKey && !e.metaKey;
      const factor = zoomGesture.feed(e.deltaY * (e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? w.rig.height : 1), performance.now(), coarse);
      if (factor !== null) w.rig.zoomBy(factor, { x: e.clientX, y: e.clientY });
      return;
    }
    if (w.rig.inCity) return;
    const s = w.rig.s; w.rig.framing = 'free';
    w.rig.cx.to += e.deltaX / (s * N.U); w.rig.cz.to += e.deltaY / (s * N.D); w.rig.clampTarget(); w.rig.cx.snap(); w.rig.cz.snap();
  }, { passive: false });
  // WKWebView reports native trackpad pinches as GestureEvents rather than control-wheel.
  c.addEventListener('gesturestart', (e) => { e.preventDefault(); webkitGesture = true; gestureScale = 1; zoomGesture.reset(); }, { passive: false });
  c.addEventListener('gesturechange', (e) => {
    e.preventDefault();
    const g = e as Event & { scale: number; clientX: number; clientY: number };
    if (!Number.isFinite(g.scale) || g.scale <= 0) return;
    const factor = zoomGesture.feed(-Math.log(g.scale / gestureScale) * 200, performance.now());
    gestureScale = g.scale;
    // The pinch keeps the point between the fingers where it is, like the wheel.
    if (factor !== null) w.rig.zoomBy(factor, { x: g.clientX, y: g.clientY });
  }, { passive: false });
  c.addEventListener('gestureend', (e) => { e.preventDefault(); webkitGesture = false; zoomGesture.reset(); }, { passive: false });
  c.tabIndex = 0;
  c.addEventListener('focus', () => { if (w.selectedId === null && w.focusedId === null && c.matches(':focus-visible')) w.stepFocus(1); });
  c.addEventListener('blur', () => { if (w.selectedId === null) w.focusedId = null; });
  c.addEventListener('pointerdown', () => { w.focusedId = null; }, true);
  const map: Record<string, string> = { ArrowLeft: 'left', ArrowRight: 'right', ArrowUp: 'up', ArrowDown: 'down', a: 'left', d: 'right', w: 'up', s: 'down', q: 'left', z: 'up', A: 'left', D: 'right', W: 'up', S: 'down' };
  window.addEventListener('keydown', (e) => {
    if (w.typing || e.metaKey || e.ctrlKey || e.altKey) return;
    const tgt = e.target as HTMLElement | null;
    if (tgt !== null && (tgt.tagName === 'INPUT' || tgt.tagName === 'TEXTAREA' || tgt.tagName === 'SELECT' || tgt.isContentEditable)) return;
    // Escape closes the top layer, then the conversation (decision 0013), then leaves Manhattan for the office.
    if (e.key === 'Escape') { if (w.closeOverlay?.() === true) { e.stopImmediatePropagation(); return; } if (w.selectedId !== null) w.closeConversation(); else w.enterOffice(); return; }
    if (e.key === '+' || e.key === '=') { w.zoomBy(2); return; }
    if (e.key === '-') { w.zoomBy(0.5); return; }
    if (e.key === '0') { w.fill(); return; }
    if (w.rig.inCity) {
      if (e.key === 'Enter' && (tgt === c || tgt === document.body)) { e.preventDefault(); w.enterOffice(); return; }
      return;
    }
    // Choose an agent with the keyboard. Tab is only captured on the floor itself and lets it leave at both ends: the bar stays reachable.
    if (w.selectedId === null) {
      const onWorld = tgt === c;
      if (e.key === 'Tab' && onWorld && !e.altKey) { if (w.stepFocus(e.shiftKey ? -1 : 1)) e.preventDefault(); else w.focusedId = null; return; }
      if (e.key === 'Enter' && w.focusedId !== null && (onWorld || tgt === document.body)) { e.preventDefault(); w.walkToAgent(w.focusedId, true); return; }
      const dir = r.player() === null && (onWorld || tgt === document.body) ? ARROWS[e.key] : undefined;
      if (dir !== undefined) { e.preventDefault(); w.moveFocus(dir); return; }
    }
    // E or Space talks to the agent beside the avatar, only from the floor itself: on a focused button of the HUD, Space presses it.
    const act = (e.key === 'e' || e.key === 'E' || e.key === ' ') && w.selectedId === null && (tgt === c || tgt === document.body);
    if (act && w.talkPrompt !== null) { e.preventDefault(); w.openConversation(w.talkPrompt.id); return; }
    // The same key with the avatar beside the cat and no agent to talk to: a pat (#82, P12).
    const cat = r.cat(), me = r.player();
    if (act && cat !== null && me !== null && Math.hypot(cat.ux - me.ux, cat.uy - me.uy) < 1.5) { e.preventDefault(); w.petCat(); return; }
    const k = map[e.key];
    if (k !== undefined && w.selectedId === null) { r.keys.add(k); e.preventDefault(); }
  });
  window.addEventListener('keyup', (e) => { const k = map[e.key]; if (k !== undefined) r.keys.delete(k); });
  window.addEventListener('blur', () => r.keys.clear());
}
