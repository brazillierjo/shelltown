// ⌘K search: jumps straight to an agent, a room or a floor, without ever walking. Enter: go there. Shift + Enter: open.
import type { AppEvents } from '../core/appcontext.ts';
import type { Bus } from '../core/bus.ts';
import type { Client, Session } from '../core/client.ts';
import { clear, h } from '../core/dom.ts';
import { t } from '../core/i18n.ts';
import { glyph, type GlyphName } from './glyphs.ts';
import type { PixelWorld as World } from '../pixel/world.ts';
import { replyNote, whyNotReply } from './quick.ts';
import { neutralize } from '../conversation/safe.ts';

interface Hit { kind: GlyphName; label: string; sub: string; run: (open: boolean) => void; write?: { why: string | null; note: string; run: () => void } }

export function mountSearch(d: { root: HTMLElement; world: World; client: Client; events: Bus<AppEvents>; goTo: (s: Session, reveal?: boolean) => void; write: (s: Session) => void }): { open(): void; close(): void; isOpen(): boolean; toggle(): void } {
  const { root, world, client, goTo, write } = d;
  const input = h('input', { class: 'sin', type: 'text', attrs: { placeholder: t('search.placeholder'), 'aria-label': t('search.open'), autocomplete: 'off', spellcheck: 'false', role: 'combobox', 'aria-controls': 'mt-sres', 'aria-expanded': 'true', 'aria-autocomplete': 'list' } });
  const list = h('div', { class: 'sres', role: 'listbox', attrs: { id: 'mt-sres' }, aria: { label: t('search.open') } });
  // At the foot of the palette, the only key that is not self-evident: arrows, Enter and Escape do what one expects.
  const keys = h('div', { class: 'skeys', aria: { hidden: 'true' } }, h('span', {}, h('kbd', { text: '⇧↵' }), t('search.open_the_conversation')), h('span', {}, h('kbd', { text: '⇥' }), t('search.write_to_the_agent')));
  const box = h('div', { class: 'search', role: 'dialog', aria: { modal: 'true', label: t('search.open') } }, h('div', { class: 'sbar' }, glyph('search'), input), list, keys);
  const scrim = h('div', { class: 'scrim' }, box);
  scrim.hidden = true;
  root.append(scrim);
  let hits: Hit[] = [];
  let sel = 0;

  function compute(q: string): void {
    const m = client.model, needle = q.trim().toLowerCase();
    const out: Hit[] = [];
    const ok = (s: string): boolean => needle === '' || s.toLowerCase().includes(needle);
    for (const r of m.rooms.values()) if (ok(r.name)) out.push({ kind: 'door', label: r.name, sub: '', run: () => world.frameRoom(r.id) });
    for (const s of m.sessions.values()) {
      const room = m.rooms.get(s.roomId)?.name ?? '';
      if (ok(s.title ?? '') || ok(room) || ok(s.branch ?? '')) out.push({ kind: 'person', label: s.title ?? t('card.untitled'), sub: `${room}${s.branch ? ` · ${s.branch}` : ''}`, run: (open) => { goTo(s, !open); if (open) setTimeout(() => { world.walkToAgent(s.id, true); world.focusAgent(s.id); }, 400); }, write: { why: whyNotReply(s), note: replyNote(s)?.label ?? '', run: () => write(s) } });
    }
    hits = out.slice(0, 40);
    sel = 0;
    render();
    // The words of the conversations, from the engine's index: a hit opens its session (there is no chat to jump into).
    const n = ++seq;
    window.clearTimeout(timer);
    if (needle.length >= 3) timer = window.setTimeout(() => void messages(q.trim(), n), 200);
  }
  let seq = 0, timer = 0;
  async function messages(q: string, n: number): Promise<void> {
    let r: { hits: { snippet: { text: string }[]; sessionId: string | null }[] };
    try { r = await client.request('search', { query: q, kinds: ['message'], limit: 6 }); } catch { return; }
    if (n !== seq || scrim.hidden) return;
    const local = hits.length;
    for (const x of r.hits) {
      const s = x.sessionId === null ? undefined : client.model.sessions.get(x.sessionId);
      if (s === undefined) continue;
      const words = neutralize(x.snippet.map((p) => p.text).join('')).replace(/\s+/g, ' ').trim();
      hits.push({ kind: 'message', label: words.length > 90 ? `${words.slice(0, 89)}…` : words, sub: s.title ?? t('card.untitled'), run: () => { goTo(s, false); setTimeout(() => { world.walkToAgent(s.id, true); world.focusAgent(s.id); }, 400); } });
    }
    if (hits.length > local) render();
  }
  function render(): void {
    clear(list);
    if (hits.length === 0) list.append(h('div', { class: 'empty', text: t('search.empty') }));
    hits.forEach((x, i) => {
      list.append(h('button', { class: `sr${i === sel ? ' on' : ''}`, type: 'button', role: 'option', attrs: { id: `mt-sr-${i}` }, aria: { selected: String(i === sel) }, on: { click: () => choose(i, false), mousemove: () => { if (sel !== i) { sel = i; render(); } } } },
        h('span', { class: 'si' }, glyph(x.kind)), h('span', { class: 'a', text: x.label }), h('span', { class: 'b', text: x.sub })));
      // "Write to …": under the chosen agent, a row opens the quick message without opening the conversation (Tab, or a click).
      if (i === sel && x.write !== undefined) {
        const w = x.write;
        list.append(h('button', { class: `sr sw${w.why !== null ? ' dim' : ''}`, type: 'button', tabindex: -1, attrs: w.why !== null ? { 'aria-disabled': 'true' } : {}, on: { click: () => writeTo(i) } },
          h('span', { class: 'si' }, glyph('message')), h('span', { class: 'a', text: `${t('search.write_to')} ${x.label}` }),
          h('span', { class: 'b' }, w.why ?? (w.note !== '' ? `${w.note} · ` : ''), w.why === null ? h('kbd', { text: '⇥' }) : null)));
      }
    });
    if (hits.length > 0) input.setAttribute('aria-activedescendant', `mt-sr-${sel}`); else input.removeAttribute('aria-activedescendant');
    list.querySelector('.sr.on')?.scrollIntoView({ block: 'nearest' });
  }
  function writeTo(i: number): void { const w = hits[i]?.write; if (w === undefined || w.why !== null) return; close(); w.run(); }
  function choose(i: number, open: boolean): void { const x = hits[i]; if (x === undefined) return; close(); x.run(open); }
  function open(): void { scrim.hidden = false; world.typing = true; input.value = ''; compute(''); input.focus(); }
  function close(): void { scrim.hidden = true; world.typing = false; input.blur(); }
  input.addEventListener('input', () => compute(input.value));
  input.addEventListener('keydown', (e) => {
    if (e.key === 'ArrowDown') { e.preventDefault(); sel = Math.min(hits.length - 1, sel + 1); render(); }
    else if (e.key === 'ArrowUp') { e.preventDefault(); sel = Math.max(0, sel - 1); render(); }
    else if (e.key === 'Enter') { e.preventDefault(); choose(sel, e.shiftKey); }
    else if (e.key === 'Tab' && hits[sel]?.write !== undefined) { e.preventDefault(); writeTo(sel); }
    else if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); close(); }
  });
  scrim.addEventListener('pointerdown', (e) => { if (e.target === scrim) close(); });
  return { open, close, isOpen: () => !scrim.hidden, toggle: () => (scrim.hidden ? open() : close()) };
}
