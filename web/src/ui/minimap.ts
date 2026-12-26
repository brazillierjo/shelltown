// The minimap in its corner: the floor's rooms, its agents as dots and the part of the floor in view; a press or a drag on it takes
// the view there. Apart from index.ts because it paints a canvas of its own, with its own geometry, at its own pace.
import { h } from '../core/dom.ts';
import { t } from '../core/i18n.ts';
import { token } from '../core/tokens.ts';
import { SELECTED } from '../pixel/paint-agents.ts';
import type { PixelWorld as World } from '../pixel/world.ts';

/** Minimap size in CSS pixels (the `ui.css` sheet has the same, `.minimap`); the toolbar reserves its width plus its margins. */
export const MINIMAP = { w: 224, h: 112 };

export function mountMinimap(d: { root: HTMLElement; world: World }): { draw(now: number): void } {
  const { root, world } = d;
  const mini = h('canvas', { class: 'minimap', attrs: { width: String(MINIMAP.w), height: String(MINIMAP.h) }, role: 'img', aria: { label: t('minimap') } });
  root.append(mini);
  const mctx = mini.getContext('2d');
  let miniClock = 0;
  const miniGeom = { sc: 1, ox: 0, oz: 0 };
  function drawMini(now: number): void {
    if (now - miniClock < 100) return;
    miniClock = now;
    // Only when the view shows part of the floor: with the whole office in view, the map would only repeat it.
    const v = world.viewRect();
    const on = world.floorChromeVisible() && world.layout !== null && !world.wholeFloorInView(v);
    mini.hidden = !on;
    if (!on || mctx === null) return;
    const fv = world.floorView();
    const W = mini.width, H = mini.height;
    const sc = Math.min((W - 12) / Math.max(fv.width, 8), (H - 12) / Math.max(fv.depth, 6));
    miniGeom.sc = sc; miniGeom.ox = (W - fv.width * sc) / 2 - fv.x0 * sc; miniGeom.oz = (H - fv.depth * sc) / 2;
    mctx.clearRect(0, 0, W, H);
    for (const r of fv.rooms) {
      mctx.fillStyle = token(r.wait > 0 ? '--wait' : r.kind === 'break' ? '--work' : '--accent');
      mctx.globalAlpha = r.wait > 0 ? 0.9 : 0.55;
      mctx.fillRect(Math.round(miniGeom.ox + r.x * sc) + 1, Math.round(miniGeom.oz + r.z * sc) + 1, Math.max(2, Math.round(r.w * sc) - 2), Math.max(2, Math.round(r.d * sc) - 2));
    }
    mctx.globalAlpha = 1;
    const sel = world.selectedId;
    for (const a of world.agentPositions()) {
      const x = Math.round(miniGeom.ox + a.x * sc), z = Math.round(miniGeom.oz + a.z * sc);
      // The open conversation's agent: a hollow square around its dot, a shape of its own beside the dots, in the orange of its
      // corners in the office and never the white of the view's frame (issue 136).
      if (a.id === sel) { mctx.strokeStyle = SELECTED; mctx.lineWidth = 1; mctx.strokeRect(x - 2.5, z - 2.5, 5, 5); }
      mctx.fillStyle = token(a.state === 'player' ? '--text-hi' : a.state === 'wait' ? '--wait' : a.state === 'type' || a.state === 'tool' ? '--surface' : '--text-3');
      mctx.fillRect(x - 1, z - 1, a.state === 'player' ? 3 : 2, a.state === 'player' ? 3 : 2);
    }
    mctx.strokeStyle = token('--text-hi'); mctx.lineWidth = 1;
    mctx.strokeRect(Math.round(miniGeom.ox + v.x0 * sc) + 0.5, Math.round(miniGeom.oz + v.z0 * sc) + 0.5, Math.round((v.x1 - v.x0) * sc), Math.round((v.z1 - v.z0) * sc));
  }
  const miniGo = (e: PointerEvent): void => { const r = mini.getBoundingClientRect(); world.rig.panTo((e.clientX - r.left - miniGeom.ox) / miniGeom.sc, (e.clientY - r.top - miniGeom.oz) / miniGeom.sc); };
  mini.addEventListener('pointerdown', (e) => { mini.setPointerCapture(e.pointerId); miniGo(e); });
  mini.addEventListener('pointermove', (e) => { if (mini.hasPointerCapture(e.pointerId)) miniGo(e); });
  return { draw: drawMini };
}
