// Over the agents, in the page: their bubbles ("!", tool, error, uncertainty) and the "Talk" prompt beside the avatar. The world says
// each frame where they are (`world.bubbles`, `world.talkPrompt`); apart from index.ts because placing them is a game of its own.
import { h } from '../core/dom.ts';
import { t } from '../core/i18n.ts';
import type { PixelWorld as World } from '../pixel/world.ts';
import { drawIcon, iconCanvas } from './icons.ts';

/** Bubbles: "!", tool, error, uncertainty. A pool of 12 elements, never one element per agent; a click goes to the agent. */
export function mountBubbles(d: { root: HTMLElement; world: World }): { update(): void } {
  const { root, world } = d;
  const bubbleEls: { el: HTMLButtonElement; ico: HTMLCanvasElement; label: HTMLElement; mark: HTMLElement }[] = [];
  for (let i = 0; i < 14; i++) {
    const ico = iconCanvas('generic', 'ico');
    const label = h('span', { class: 'bl' });
    const mark = h('span', { class: 'bm' });
    const el = h('button', { class: 'bubble', type: 'button', tabindex: -1 }, mark, ico, label);
    el.hidden = true;
    bubbleEls.push({ el, ico, label, mark });
    root.append(el);
  }
  let zlevel = 1;
  let overview = false;
  function updateBubbles(): void {
    const s = world.rig.s;
    // Overview (< 1.05): no bubble is placed on the rooms.
    if (!overview && s < 1.05 * 0.94) overview = true; else if (overview && s > 1.05 * 1.06) overview = false;
    // ± 8 % hysteresis on the 1.9 and 4.5 thresholds.
    if (zlevel === 1 && s > 1.9 * 1.08) zlevel = 2; else if (zlevel === 2 && s < 1.9 * 0.92) zlevel = 1; else if (zlevel === 2 && s > 4.5 * 1.08) zlevel = 3; else if (zlevel === 3 && s < 4.5 * 0.92) zlevel = 2;
    const cap = zlevel === 1 ? 40 : zlevel === 2 ? 12 : 8;
    // While a conversation is open only its agent's bubble shows, at every zoom (issue 136); the others would crowd the panel's agent.
    const sel = world.selectedId;
    const list = sel !== null ? world.bubbles.filter((b) => b.id === sel) : [...world.bubbles].sort((a, b) => b.priority - a.priority);
    const placed: { x: number; y: number; w: number }[] = [];
    let shown = 0;
    const visible = sel !== null || !overview;
    const plaques = visible ? world.plaqueRects() : [];
    for (let i = 0; i < bubbleEls.length; i++) {
      const b = bubbleEls[i];
      const d = visible ? list[i] : undefined;
      if (d === undefined) { if (!b.el.hidden) b.el.hidden = true; continue; }
      const strong = d.kind === 'wait' || d.kind === 'error' || d.kind === 'unknown';
      const compact = zlevel === 1 || (zlevel === 2 && !strong && shown >= 6) || shown >= cap;
      if (compact && !strong && !d.selected) { if (!b.el.hidden) b.el.hidden = true; continue; }
      shown++;
      const full = zlevel === 3 && !strong && d.label !== '';
      const w = full ? 92 : 30;
      let y = d.y;
      for (let k = 0; k < 2; k++) if (placed.some((p) => Math.abs(p.x - d.x) < (p.w + w) / 2 + 2 && Math.abs(p.y - y) < 26)) y -= 28;
      if (!strong && placed.some((p) => Math.abs(p.x - d.x) < (p.w + w) / 2 + 2 && Math.abs(p.y - y) < 26)) { if (!b.el.hidden) b.el.hidden = true; shown--; continue; }
      // A bubble never hides a room name: it slides to the edge of the plate, on the side closest to the agent.
      let bx = d.x;
      const hit = plaques.find((q) => bx - w / 2 < q.x + q.w && bx + w / 2 > q.x && y - 24 < q.y + q.h && y + 2 > q.y);
      if (hit !== undefined) bx = d.x < hit.x + hit.w / 2 ? hit.x - 3 - w / 2 : hit.x + hit.w + 3 + w / 2;
      placed.push({ x: bx, y, w });
      if (b.el.hidden) { b.el.hidden = false; b.el.classList.remove('in'); void b.el.offsetWidth; b.el.classList.add('in'); }
      b.el.className = `bubble in k-${d.kind}${full ? ' full' : ''}${d.selected ? ' sel' : ''}`;
      b.mark.textContent = d.kind === 'wait' ? '!' : d.kind === 'unknown' ? '?' : '';
      b.ico.hidden = d.kind === 'wait' || d.kind === 'unknown';
      if (!b.ico.hidden) drawIcon(b.ico, d.icon);
      b.label.textContent = full ? d.label : '';
      b.el.style.transform = `translate(${(bx - w / 2).toFixed(0)}px, ${(y - 24).toFixed(0)}px)`;
      b.el.dataset.id = d.id;
      b.el.setAttribute('aria-label', d.kind === 'wait' ? t('state.waiting_permission') : d.label || t(d.kind === 'error' ? 'state.error' : d.kind === 'unknown' ? 'state.unknown' : 'toolbar.label'));
      b.el.tabIndex = d.kind === 'wait' || d.terminal ? 0 : -1;
    }
  }
  root.addEventListener('click', (e) => {
    const el = (e.target as HTMLElement).closest<HTMLElement>('.bubble');
    if (el === null || el.dataset.id === undefined) return;
    world.walkToAgent(el.dataset.id, true);
  });
  return { update: updateBubbles };
}

/** The "Talk" prompt (E) over the agent beside the avatar, close enough in. */
export function mountTalk(d: { root: HTMLElement; world: World }): { update(): void } {
  const { root, world } = d;
  const talk = h('button', { class: 'talk', type: 'button', aria: { keyshortcuts: 'E' }, on: { click: () => { if (world.talkPrompt) world.openConversation(world.talkPrompt.id); } } }, h('span', { text: t('card.talk') }), h('kbd', { text: 'E' }));
  talk.hidden = true;
  root.append(talk);
  function updateTalk(): void {
    const p = world.talkPrompt;
    if (p === null || world.selectedId !== null || world.rig.s < 1.2) { if (!talk.hidden) { talk.hidden = true; talk.classList.remove('in'); } return; }
    if (talk.hidden) { talk.hidden = false; void talk.offsetWidth; talk.classList.add('in'); }
    talk.style.transform = `translate(${(p.x - 34).toFixed(0)}px, ${(p.y - 4).toFixed(0)}px)`;
  }
  return { update: updateTalk };
}
