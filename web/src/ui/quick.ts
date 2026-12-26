// Quick message: say a word to an agent without opening its conversation. Opened from the hover card or the ⌘K search.
// Sending goes through `sendMessage` (conversation/send.ts), the same path as the chat field: same rules (canReply, continuing a session
// started elsewhere). No new window: a small plate near the agent, Escape closes it.
import { consumePress } from '../core/press.ts';
import type { Delivery } from '../../../shared/protocol/protocol.d.ts';
import type { Client, Session } from '../core/client.ts';
import { clear, h } from '../core/dom.ts';
import { getLang, t } from '../core/i18n.ts';
import { aiIcon, aiLabel, aiOf } from '../core/ai.ts';
import { replyKind, restoreAfterFailure, sendMessage } from '../conversation/send.ts';
import { neutralize } from '../conversation/safe.ts';
import { P } from '../conversation/page-strings.ts';
import { glyph, type GlyphName } from './glyphs.ts';
import type { PixelWorld as World } from '../pixel/world.ts';
import { clampX, stageLeft, stageWidth } from '../core/stage.ts';
import { quickOutcome } from './ticket-model.ts';


/** What the session allows, in a word: the same vocabulary as the chat chips. */
export interface ReplyNote { icon: GlyphName; label: string; detail: string; tone: 'calm' }
export function replyNote(s: Session): ReplyNote | null {
  const c = s.capabilities.canReply;
  if (!c.allowed) return null;
  // Started in Claude Desktop or a terminal and closed there: the word continues the conversation in Shelltown, as the person.
  if (replyKind(s) === 'takeover') return { icon: 'info', label: P('continueSend'), detail: P('continueHint'), tone: 'calm' };
  return null;
}

/** Why one cannot write, or null if one can. */
export function whyNotReply(s: Session): string | null {
  const c = s.capabilities.canReply;
  if (c.allowed) return null;
  return c.reason !== null ? neutralize(c.reason.text) : P('cannotReply');
}

/** The discreet feedback after sending: sent, waiting for the agent, submitted. */
export function feedback(delivery: Delivery | null): { label: string; tone: 'ok' | 'bad'; detail: string } {
  switch (delivery) {
    case 'queued': return { label: t('quick.queued'), tone: 'ok', detail: t('quick.the_session_reads_it_when') };
    case 'unconfirmed': return { label: t('quick.sent_unconfirmed'), tone: 'ok', detail: t('quick.submitted_no_evidence') };
    case 'failed': return { label: t('quick.not_delivered'), tone: 'bad', detail: '' };
    default: return { label: t('quick.sent'), tone: 'ok', detail: '' };
  }
}

export interface Quick { open(sessionId: string): void; close(): boolean; isOpen(): boolean; update(): void }

export function mountQuick(d: { root: HTMLElement; world: World; client: Client }): Quick {
  const { root, world, client } = d;
  let sid: string | null = null;
  let busy = false;
  let closeTimer = 0;
  let shownKey = '';

  const title = h('div', { class: 'qt' });
  const note = h('span', { class: 'qn' });
  const text = h('textarea', { class: 'qi', attrs: { rows: '2', spellcheck: 'true', autocomplete: 'off', 'aria-label': t('quick.quick_message') } });
  const status = h('span', { class: 'qs', role: 'status' });
  const send = h('button', { class: 'qsend', type: 'button', title: P('hint'), aria: { label: P('send'), keyshortcuts: 'Enter' }, on: { click: () => void submit() } }, glyph('arrow-up'));
  const el = h('div', { class: 'qm', role: 'dialog', aria: { label: t('quick.quick_message') } }, title, text, h('div', { class: 'qf' }, note, status, send));
  el.hidden = true;
  root.append(el);

  const session = (): Session | undefined => (sid === null ? undefined : client.model.sessions.get(sid));
  const ready = (): void => { send.classList.toggle('ready', text.value.trim() !== '' && !text.disabled); };

  function paint(s: Session): void {
    const why = whyNotReply(s);
    const n = replyNote(s);
    clear(title);
    const ai = aiOf(s);
    const ic = h('span', { class: 'qai', title: aiLabel(ai) }, aiIcon(ai));
    title.append(ic, h('span', { class: 'qw', text: `${t('search.write_to')} ` }), h('b', { text: s.title ?? t('quick.untitled_session') }));
    text.disabled = why !== null;
    text.placeholder = why ?? t('quick.a_word_for_the_agent');
    send.disabled = why !== null;
    el.classList.toggle('locked', why !== null);
    clear(note);
    if (n !== null) { note.className = `qn ${n.tone}`; note.title = n.detail; note.append(glyph(n.icon), h('span', { text: n.label })); }
    else { note.className = 'qn'; note.title = ''; }
    ready();
  }

  function say(label: string, tone: 'ok' | 'bad' | '', detail = ''): void {
    status.textContent = label; status.title = detail;
    status.className = `qs ${tone}`.trim();
  }

  /** A word that failed while the plate showed another agent: it waits for its own agent's plate (ticket-model.ts). */
  const unsent = new Map<string, string>();
  async function submit(): Promise<void> {
    const s = session();
    if (s === undefined || busy || whyNotReply(s) !== null) return;
    const body = text.value.trim();
    if (body === '') return;
    // The outcome belongs to this agent's plate, whichever the plate shows when it arrives.
    const to = s.id;
    busy = true;
    window.clearTimeout(closeTimer);
    const prev = text.value;
    text.value = ''; ready();
    let failed = false;
    let r: Awaited<ReturnType<typeof sendMessage>> | null = null;
    try { r = await sendMessage(client, s, body, []); } catch { failed = true; }
    const where = quickOutcome(to, sid, failed);
    if (where === 'kept') unsent.set(to, restoreAfterFailure(unsent.get(to) ?? '', prev));
    if (where !== 'here') return;
    busy = false;
    if (r !== null) {
      const f = feedback(r.delivery);
      say([f.label, ...r.notes].join(' · '), f.tone, f.detail);
      // The word is gone: the plate withdraws by itself, unless one starts writing again.
      closeTimer = window.setTimeout(() => { if (text.value === '') close(); }, 2200);
    } else {
      text.value = restoreAfterFailure(text.value, prev);
      say(P('sendFailed'), 'bad');
      ready();
    }
  }

  function place(): void {
    const info = sid !== null ? world.screenOfAgent(sid) : undefined;
    const w = el.offsetWidth || 300, hgt = el.offsetHeight || 110;
    let x: number, y: number;
    if (info !== undefined) {
      x = clampX(info.x + 26 * Math.max(1, info.scale * 0.6), w, 12);
      y = Math.min(window.innerHeight - hgt - 12, Math.max(12, info.y - 64 * info.scale));
    } else { x = (stageLeft() + stageWidth() - w) / 2; y = window.innerHeight - hgt - 96; }
    el.style.transform = `translate(${x.toFixed(0)}px, ${y.toFixed(0)}px)`;
  }

  function open(id: string): void {
    const s = client.model.sessions.get(id);
    if (s === undefined) return;
    window.clearTimeout(closeTimer);
    sid = id; shownKey = ''; busy = false;
    // A word for this agent that failed while another plate was shown comes back here, with the failure said.
    const back = unsent.get(id);
    unsent.delete(id);
    text.value = back ?? ''; say(back === undefined ? '' : P('sendFailed'), back === undefined ? '' : 'bad');
    el.hidden = false;
    paint(s); place();
    el.classList.remove('in'); void el.offsetWidth; el.classList.add('in');
    world.typing = true;
    if (!text.disabled) text.focus({ preventScroll: true });
  }
  function close(): boolean {
    if (el.hidden) return false;
    window.clearTimeout(closeTimer);
    el.hidden = true; el.classList.remove('in');
    sid = null; text.value = ''; text.blur();
    world.typing = false;
    return true;
  }
  /** On every frame: the plate follows the agent, updates if the session changes, and withdraws if the conversation opens. */
  function update(): void {
    if (el.hidden) return;
    const s = session();
    if (s === undefined || world.selectedId !== null) { close(); return; }
    const key = `${s.title}|${s.capabilities.canReply.allowed}|${s.capabilities.canReply.modes.join()}|${s.permissionMode}|${getLang()}`;
    if (key !== shownKey) { shownKey = key; paint(s); }
    place();
  }

  text.addEventListener('input', () => { ready(); if (status.textContent !== '') say('', ''); window.clearTimeout(closeTimer); });
  text.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); close(); return; }
    e.stopPropagation(); // neither the avatar nor the scene shortcuts see these keys
    if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) { e.preventDefault(); void submit(); }
  });
  text.addEventListener('keyup', (e) => e.stopPropagation());
  // A click outside the plate closes it, like a menu.
  window.addEventListener('pointerdown', (e) => { if (!el.hidden && !el.contains(e.target as Node) && !(e.target as Element | null)?.closest?.('.qbtn')) { consumePress(e); close(); } }, true);
  return { open, close, isOpen: () => !el.hidden, update };
}
