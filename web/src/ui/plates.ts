// The rooms' painted plates, made live: over each project room's plate, a button opens the project in the tools' panel; over a special
// room's, a card says what the room holds. Apart from index.ts because they follow the plates the world paints, frame after frame.
import { h } from '../core/dom.ts';
import { t, tn } from '../core/i18n.ts';
import { stageLeft, stageWidth } from '../core/stage.ts';
import { specialRoomHint } from '../pixel/capacity.ts';
import type { PixelWorld as World } from '../pixel/world.ts';

/** `showRoom`: what a plate's button opens (dashboard.ts); `from` gets the focus back. */
export function mountPlates(d: { root: HTMLElement; world: World; showRoom(roomId: string, from: HTMLElement): void }): { update(): void } {
  const { root, world } = d;
  // Over each project room's plate, a button opens the project in the tools' panel (its agents, its deliverables). Pointed at (or with
  // Option held), the plate wears a brass ring, its name and how many agents it has; a special room's, its name and what it holds.
  const plateEls = new Map<string, { el: HTMLElement; key: string }>();
  function updatePlates(): void {
    const seen = new Set<string>();
    if (world.floorChromeVisible()) {
      const rooms = new Map(world.floorView().rooms.map((r) => [r.id, r]));
      for (const q of world.plaqueRects()) {
        const r = rooms.get(q.roomId);
        if (r === undefined) continue;
        if (q.x + q.w < stageLeft() || q.y + q.h < 0 || q.x > stageWidth() || q.y > window.innerHeight) continue;
        seen.add(r.id);
        const hint = specialRoomHint(r.kind);
        let e = plateEls.get(r.id);
        if (e === undefined) {
          const id = r.id;
          // A project's plate is a button; the special rooms' plates only say what the room holds.
          const el: HTMLElement = hint === null
            ? h('button', { class: 'plate hotspot', type: 'button', on: { click: () => d.showRoom(id, el) } })
            : h('div', { class: 'plate hotspot hint', role: 'img' });
          root.append(el);
          e = { el, key: '' };
          plateEls.set(r.id, e);
        }
        const label = hint !== null ? `${r.name} · ${hint}` : [tn('room.agents', r.sessions, { name: r.name }), r.wait > 0 ? `${r.wait} ${t('counter.waiting')}` : ''].filter((x) => x !== '').join(' · ');
        const key = `${Math.round(q.x)}|${Math.round(q.y)}|${Math.round(q.w)}|${Math.round(q.h)}|${label}`;
        if (e.key !== key) {
          e.key = key;
          e.el.style.left = `${Math.round(q.x)}px`; e.el.style.top = `${Math.round(q.y)}px`;
          e.el.style.width = `${Math.max(14, Math.round(q.w))}px`; e.el.style.height = `${Math.max(10, Math.round(q.h))}px`;
          e.el.setAttribute('aria-label', label); e.el.dataset.label = label;
        }
      }
    }
    for (const [id, e] of plateEls) if (e.el.hidden === seen.has(id)) e.el.hidden = !seen.has(id);
  }
  return { update: updatePlates };
}
