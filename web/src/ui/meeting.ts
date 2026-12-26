// Meeting room (issue #5, decision 0015): a button in the system group, a panel (topic, turns, "who → who" exchanges,
// summary of decisions, Stop) and the speaker's bubble above their character. Everything comes from the engine (`meeting.*`): the page
// invents no exchange. The texts are the engine's (already neutralised); they enter through `textContent`, never as HTML.
import type { Client, Meeting } from '../core/client.ts';
import { clear, h } from '../core/dom.ts';
import { t } from '../core/i18n.ts';
import type { PixelWorld as World } from '../pixel/world.ts';
import { glyph } from './glyphs.ts';
import { currentMeeting, progress, rows, speaking } from './meeting-model.ts';
import { clampX } from '../core/stage.ts';

export interface MeetingUi { button: HTMLButtonElement; open(): void; close(): void; toggle(): void; isOpen(): boolean; frame(): void }

export function mountMeeting(d: { root: HTMLElement; client: Client; world: World; beforeOpen(): void; blocked(): boolean }): MeetingUi {
  const { root, client, world } = d;
  let shown: Meeting | null = null;
  let isOpen = false;
  /** The last meeting the panel opened by itself to show: a single automatic opening per meeting. */
  let announced: string | null = null;
  /** The meeting whose Stop failed: the warning belongs to it, never to the next meeting. */
  let stopFailed: string | null = null;

  const button = h('button', { class: 'btn icon meeting', type: 'button', aria: { label: t('meeting.open'), haspopup: 'dialog', expanded: 'false' }, title: t('meeting.open'), on: { click: () => toggle() } }, glyph('users'));
  button.hidden = true;
  const panel = h('aside', { class: 'popup meetpop', role: 'dialog', aria: { label: t('meeting.title') }, attrs: { tabindex: '-1' } });
  panel.hidden = true;
  const bubble = h('button', { class: 'speak', type: 'button', tabindex: -1, on: { click: () => open() } });
  bubble.hidden = true;
  root.append(panel, bubble);

  function render(): void {
    const m = shown;
    if (m === null) return;
    const log = panel.querySelector<HTMLElement>('.mt-log');
    const stick = log === null || log.scrollHeight - log.scrollTop - log.clientHeight < 24;
    // The panel is rebuilt on every exchange: the button that had focus gets it back.
    const focused = panel.contains(document.activeElement) ? (document.activeElement as HTMLElement).dataset.k : undefined;
    clear(panel);
    const closeBtn = h('button', { class: 'btn icon ghost', type: 'button', aria: { label: t('panel.close') }, title: t('panel.close'), attrs: { 'data-k': 'close' }, on: { click: () => close() } }, glyph('close'));
    panel.append(h('div', { class: 'ph' }, glyph('users'), h('b', { text: t('meeting.title') }), h('span', { class: `mt-chip s-${m.state}`, text: t(`meeting.state.${m.state}`) }), h('span', { class: 'qspace' }), closeBtn));
    panel.append(h('p', { class: 'mt-subject', text: m.subject }));
    const turns = t('meeting.turns', { used: m.turnsUsed, max: m.maxTurns });
    const fill = h('i');
    fill.style.width = `${Math.round(progress(m) * 100)}%`;
    const bar = h('div', { class: 'mt-bar', role: 'progressbar', aria: { label: turns, valuemin: '0', valuemax: String(m.maxTurns), valuenow: String(m.turnsUsed) } }, fill);
    panel.append(h('div', { class: 'mt-turns' }, h('span', { text: turns })), bar);
    panel.append(h('div', { class: 'mt-who' }, ...m.participants.map((p) => h('span', { class: `mt-chipn${m.state === 'running' && p.sessionId === m.speaker ? ' on' : ''}`, text: p.name }))));
    const ul = h('ul', { class: 'mt-log', aria: { live: 'polite', label: t('meeting.log') } });
    const list = rows(m);
    if (list.length === 0 && m.state === 'running') ul.append(h('li', { class: 'mt-empty', text: t('meeting.empty') }));
    for (const r of list) {
      ul.append(h('li', {}, h('div', { class: 'mt-line' }, h('b', { text: r.from }), r.to === null ? h('span', { class: 'mt-sum-tag', text: t('meeting.summary_tag') }) : h('span', { text: ` → ${r.to}` })), h('div', { class: 'mt-ex', text: r.excerpt })));
    }
    if (m.summarizing) ul.append(h('li', { class: 'mt-empty', text: t('meeting.summarizing') }));
    panel.append(ul);
    if (m.state !== 'running') {
      if (m.reason !== null) panel.append(h('p', { class: 'mt-reason', text: m.reason.text }));
      if (m.summary !== null) panel.append(h('div', { class: 'mt-sum' }, h('div', { class: 'sub', text: t('meeting.decisions') }), h('div', { class: 'mt-sumtext', text: m.summary })));
      else if (m.state === 'done') panel.append(h('p', { class: 'mt-reason', text: t('meeting.no_summary') }));
    } else {
      const stop = h('button', { class: 'btn', type: 'button', text: t('meeting.stop'), attrs: { 'data-k': 'stop' }, on: { click: () => {
        stop.disabled = true;
        stopFailed = null;
        client.request('meeting.stop', { meetingId: m.id }).catch(() => { stopFailed = m.id; render(); });
      } } });
      panel.append(h('div', { class: 'actions' }, stop));
      if (stopFailed === m.id) panel.append(h('p', { class: 'mt-reason warn', role: 'status', text: t('meeting.stop_failed') }));
    }
    if (focused !== undefined) panel.querySelector<HTMLElement>(`[data-k="${focused}"]`)?.focus();
    const fresh = panel.querySelector<HTMLElement>('.mt-log');
    if (fresh !== null && stick) fresh.scrollTop = fresh.scrollHeight;
  }

  /** `focus`: only when the person asked for it; an automatic opening steals focus from no one. */
  function open(focus = true): void {
    if (isOpen || shown === null) return;
    d.beforeOpen();
    isOpen = true;
    place();
    panel.hidden = false;
    button.setAttribute('aria-expanded', 'true');
    button.classList.add('on');
    render();
    if (focus) panel.querySelector<HTMLElement>('.btn.ghost')?.focus();
  }
  function close(refocus = true): void {
    if (!isOpen) return;
    isOpen = false;
    panel.hidden = true;
    button.setAttribute('aria-expanded', 'false');
    button.classList.remove('on');
    if (refocus) button.focus();
  }
  const toggle = (): void => (isOpen ? close() : open());
  function place(): void {
    const r = button.getBoundingClientRect();
    panel.style.top = `${Math.round(r.bottom + 8)}px`;
  }
  window.addEventListener('resize', () => { if (isOpen) place(); });

  function refresh(): void {
    shown = currentMeeting(client.model.meetings.values());
    button.hidden = shown === null;
    if (shown === null) { close(false); bubble.hidden = true; announced = null; return; }
    // A meeting that starts shows its panel once; the person closes it, it does not come back on every exchange.
    // Without covering anything: another panel already open keeps its place, and the person opens this one with its button.
    if (shown.state === 'running' && announced !== shown.id) { announced = shown.id; if (!d.blocked()) open(false); }
    if (isOpen) render();
  }
  client.bus.on('meetings', refresh);
  client.bus.on('snapshot', refresh);
  refresh();

  let bubbleKey = '';
  /** Bubble width, measured only when its text changes (not on every frame). */
  let bubbleW = 0;
  /** Called on every frame: places the speaker's bubble above their character, with the name of the addressee. */
  function frame(): void {
    const m = shown;
    const s = m === null ? null : speaking(m);
    const at = s === null ? undefined : world.screenOfAgent(s.sessionId);
    const blocked = d.blocked();
    if (isOpen) panel.classList.toggle('behind', blocked);
    if (s === null || at === undefined || world.selectedId !== null || blocked) { if (!bubble.hidden) bubble.hidden = true; return; }
    const key = `${s.speaker}|${s.addressee ?? ''}|${s.summarizing}`;
    if (key !== bubbleKey) {
      bubbleKey = key;
      clear(bubble);
      const to = s.summarizing ? null : s.addressee;
      const solo = to === null;
      if (to === null) bubble.append(h('span', { class: 'sp-who', text: t('meeting.writes_summary', { name: s.speaker }) }));
      else bubble.append(h('span', { class: 'sp-who', text: s.speaker }), h('span', { class: 'sp-arrow', text: '→' }), h('span', { class: 'sp-to', text: to }));
      bubble.setAttribute('aria-label', solo ? t('meeting.writes_summary', { name: s.speaker }) : t('meeting.speaks', { from: s.speaker, to: to ?? '' }));
      bubbleW = 0;
    }
    if (bubble.hidden) bubble.hidden = false;
    if (bubbleW === 0) bubbleW = bubble.offsetWidth || 120;
    const w = bubbleW;
    const x = clampX(at.x - w / 2, w, 8);
    // Above the head (31 world px seated, like the tool bubbles), and above any tool bubble.
    const y = Math.max(60, at.y - 31 * at.scale - 58);
    bubble.style.transform = `translate(${x.toFixed(0)}px, ${y.toFixed(0)}px)`;
  }

  return { button, open, close: () => close(false), toggle, isOpen: () => isOpen, frame };
}
