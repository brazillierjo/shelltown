// Feedback handed back (issue #42, decision 0028): the panel of a conversation that continues another one (a reviewer, say Codex looking
// at Claude's change). It shows the points the reviewer left (its last reply, and the comments the person wrote on lines of a change),
// which are still open, lets the person choose them and read the exact message, and hands them back in one click to the conversation the
// work came from, as the person's own message.
// Everything from the conversation is set with `textContent` / a textarea value: nothing here is HTML.
import type { Client, Session } from '../core/client.ts';
import { aiLabel, aiOf } from '../core/ai.ts';
import { errorCode } from '../conversation/send.ts';
import { clear, h, redraw } from '../core/dom.ts';
import { t, type Key } from '../core/i18n.ts';
import { byteLength, reasonCode, uid } from '../core/util.ts';
import { MAX_NOTE_BYTES, contentNote } from './handover-model.ts';
import { backErrorKey, chosenIds, defaultSelection, handBackMode, handBackParams, openItems, placeOf, type Feedback, type Item } from './feedback-model.ts';

export interface FeedbackDeps {
  client: Client;
  session: Session;
  /** The message went to this conversation. */
  done(id: string): void;
  /** The conversation to hand back to cannot take a message: start a new one with this text as the next step. */
  startNew(text: string): void;
  close(): void;
}

const STATE_KEY: Record<Item['state'], Key> = { open: 'handback.state.open', sent: 'handback.state.sent', resolved: 'handback.state.resolved' };

export function buildFeedback(d: FeedbackDeps): HTMLElement {
  const { client, session } = d;
  const body = h('div', { class: 'mdl-body hand' });
  let data: Feedback | null = null;
  let selection = new Set<string>();
  let edited: string | null = null;
  let sending = false;
  /** The conversation to hand back to refused the message: the same text starts a new conversation instead. */
  let refused = false;
  let seq = 0;
  let timer = 0;
  // One key for this panel: pressing the button again after a cut link does not send the message twice.
  const key = uid();
  const reviewer = aiOf(session);

  const list = h('ul', { class: 'fb-list' });
  const message = h('textarea', { class: 'hand-note', aria: { label: t('handback.message') }, attrs: { rows: '12', spellcheck: 'false' } });
  const count = h('span', { class: 'kncount' });
  const status = h('p', { class: 'status', role: 'status' });
  const info = h('p', { class: 'memnote' });
  const submit = h('button', { class: 'btn primary', type: 'button' });
  const cancel = h('button', { class: 'btn ghost', type: 'button', text: t('panel.close'), on: { click: () => d.close() } });

  const target = (): { agent: string; title: string } | null => (data?.target == null ? null : { agent: aiLabel(data.target.agent), title: data.target.title ?? t('card.untitled') });
  const mode = (): 'send' | 'new' => (data === null || refused ? 'new' : handBackMode(data));

  const refresh = (): void => {
    const f = data;
    const ids = f === null ? [] : chosenIds(f.items, selection);
    const tg = target();
    submit.textContent = mode() === 'send' && tg !== null ? t('handback.send', { agent: tg.agent }) : t('handback.new', { agent: aiLabel(f?.target?.agent ?? (reviewer === 'codex' ? 'claude' : 'codex')) });
    count.textContent = t('knowledge.bytes', { n: byteLength(message.value).toLocaleString(), max: MAX_NOTE_BYTES.toLocaleString() });
    count.classList.toggle('over', byteLength(message.value) > MAX_NOTE_BYTES);
    submit.disabled = sending || f === null || ids.length === 0 || message.value.trim() === '' || byteLength(message.value) > MAX_NOTE_BYTES;
  };

  /** The exact message for the chosen points, asked of the engine that builds it (the page never writes one of its own). */
  async function rebuildMessage(): Promise<void> {
    if (data === null) return;
    const mine = ++seq;
    const ids = chosenIds(data.items, selection);
    try {
      const r = await client.request<Feedback>('handover.feedback', { sessionId: session.id, itemIds: ids });
      if (mine !== seq || !body.isConnected) return;
      if (edited === null) message.value = r.message;
    } catch { /* the previous text stays */ }
    refresh();
  }

  function drawList(): void {
    redraw(list, () => {
      const f = data;
      if (f === null) return;
      if (f.items.length === 0) { list.append(h('li', { class: 'fb-none', text: t('handback.none') })); return; }
      for (const i of f.items) {
        const box = h('input', { type: 'checkbox' });
        box.checked = selection.has(i.id);
        box.disabled = edited !== null;
        box.addEventListener('change', () => {
          if (box.checked) selection.add(i.id); else selection.delete(i.id);
          window.clearTimeout(timer);
          timer = window.setTimeout(() => { void rebuildMessage(); }, 150);
          refresh();
        });
        const place = placeOf(i);
        const text = h('span', { class: 'fb-text' }, ...(place === null ? [] : [h('span', { class: 'fb-place', text: t('handback.comment_on', { place }) }), ' ']), i.text);
        const state = h('span', { class: `fb-state ${i.state}`, text: t(STATE_KEY[i.state]) });
        const toggle = h('button', { class: 'btn small ghost', type: 'button', text: i.state === 'resolved' ? t('handback.reopen') : t('handback.settle'), on: { click: () => { void mark(i); } } });
        list.append(h('li', { class: `fb-item ${i.state}` }, h('label', { class: 'hand-sec' }, box, text), state, toggle));
      }
    });
  }

  /** The person settles a point themselves, or reopens it: Shelltown never does. */
  async function mark(i: Item): Promise<void> {
    const settle = i.state !== 'resolved';
    try {
      await client.request('handover.feedbackMark', { sessionId: session.id, itemIds: [i.id], state: settle ? 'resolved' : 'open' });
      if (settle) selection.delete(i.id); else selection.add(i.id);
      await load(false);
    } catch (e: unknown) { status.className = 'status warn'; status.textContent = t(backErrorKey(errorCode(e), reasonCode(e))); }
  }

  async function load(first: boolean): Promise<void> {
    try {
      data = await client.request<Feedback>('handover.feedback', { sessionId: session.id });
    } catch (e: unknown) {
      clear(body);
      body.append(h('p', { class: 'memnote warn', text: t(backErrorKey(errorCode(e), reasonCode(e))) }), h('div', { class: 'hand-actions' }, cancel));
      return;
    }
    if (!body.isConnected) return;
    const f = data;
    if (first) selection = defaultSelection(f.items);
    else selection = new Set(chosenIds(f.items, selection));
    drawList();
    const tg = target();
    info.textContent = tg === null ? t('handback.no_target') : t('handback.intro', { agent: aiLabel(f.reviewerAgent), target: `${tg.agent} · ${tg.title}` });
    const c = contentNote(f.content);
    status.className = 'status'; status.textContent = c === null ? '' : t(c);
    // The engine's message already covers every open point: the default choice needs no second request.
    const isDefault = chosenIds(f.items, selection).join() === openItems(f.items).map((i) => i.id).join();
    if (isDefault && edited === null) { message.value = f.message; refresh(); } else await rebuildMessage();
  }

  // The choices rebuild the message: they are paused while the person's own edits are in it, until they ask to rebuild.
  const rebuild = h('button', { class: 'btn small', type: 'button', text: t('handover.rebuild'), on: { click: () => { edited = null; rebuild.hidden = true; drawList(); void rebuildMessage(); } } });
  rebuild.hidden = true;
  message.addEventListener('input', () => { if (edited === null) { rebuild.hidden = false; edited = message.value; drawList(); } else edited = message.value; refresh(); });
  submit.addEventListener('click', () => {
    const f = data;
    if (f === null || sending) return;
    const ids = chosenIds(f.items, selection);
    if (ids.length === 0) { status.className = 'status warn'; status.textContent = t('handback.select_one'); return; }
    // Nowhere to send it: the same text starts a new conversation (the handover dialog, with this as its next step).
    if (mode() === 'new') { d.startNew(message.value); return; }
    sending = true; refresh();
    status.className = 'status'; status.textContent = t('handback.sending');
    void (async () => {
      try {
        const r = await client.request<{ sessionId: string }>('handover.handBack', handBackParams({ sessionId: session.id, ids, text: message.value, key }), 30000);
        d.done(r.sessionId);
      } catch (e: unknown) {
        const code = errorCode(e);
        const reason = reasonCode(e);
        status.className = 'status warn'; status.textContent = t(backErrorKey(code, reason));
        // The conversation cannot take a message (any more): the way out is a new conversation with the same text.
        if (code === 'capability_denied' || code === 'two_writers') refused = true;
      } finally { sending = false; if (body.isConnected) refresh(); }
    })();
  });

  body.append(
    // The dialog's title already names it: under it, who left the points and where they go, then the points and the message.
    info, list,
    h('label', { class: 'fld' }, h('span', { class: 'fl', text: t('handback.message') }), message),
    h('div', { class: 'hand-foot' }, count), rebuild, status, h('div', { class: 'hand-actions' }, cancel, submit),
  );
  info.textContent = t('handover.preparing');
  refresh();
  void load(true);
  return body;
}

/** The open points of a conversation, for the badge next to its link: a count, or null when it cannot be read. */
export async function openCount(client: Client, sessionId: string): Promise<number | null> {
  try { return openItems((await client.request<Feedback>('handover.feedback', { sessionId })).items).length; } catch { return null; }
}
