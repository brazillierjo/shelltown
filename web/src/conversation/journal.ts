// Raw journal of a session, page side: the header button, the panel over the conversation, the engine subscription.
// The content (tools, messages) lives in the isolated panel frame; the page only relays.
import type { JournalEntry } from '../../../shared/protocol/protocol.d.ts';
import type { ConversationContext } from '../core/appcontext.ts';
import { h } from '../core/dom.ts';
import type { FromFrame, ToFrame } from './frame-protocol.ts';
import { P } from './page-strings.ts';

interface JournalFrame { iframe: HTMLIFrameElement; post(m: ToFrame): void; onReady(): void }

export interface JournalDeps {
  client: ConversationContext['client'];
  makeFrame(mode: 'journal', title: string): JournalFrame;
  notice(text: string): void;
  /** The panel opens or closes: the page updates its button. */
  changed(open: boolean): void;
}

export interface Journal {
  panel: HTMLElement;
  frame: JournalFrame;
  isOpen(): boolean;
  toggle(sessionId: string | null): void;
  close(): void;
  /** A message from the journal frame. */
  fromFrame(m: FromFrame): void;
  /** A line received from the engine (`journal.entry` stream). */
  stream(payload: Record<string, unknown>): void;
}

export function createJournal(deps: JournalDeps): Journal {
  const frame = deps.makeFrame('journal', P('journal'));
  const panel = h('div', { class: 'cw-journal', role: 'region', aria: { label: P('journal') } }, frame.iframe);
  panel.hidden = true;
  let session: string | null = null;
  let token = 0;

  async function load(id: string): Promise<void> {
    const mine = ++token;
    try {
      const r = await deps.client.request<{ entries: JournalEntry[]; dropped: number }>('journal.subscribe', { sessionId: id });
      if (mine !== token || session !== id) return;
      frame.post({ type: 'journal-reset', entries: r.entries, dropped: r.dropped });
    } catch {
      if (mine === token) { deps.notice(P('journalFailed')); close(); }
    }
  }

  function close(): void {
    if (session === null) return;
    const id = session;
    session = null;
    token++;
    void deps.client.request('journal.unsubscribe', { sessionId: id }).catch(() => undefined);
    panel.hidden = true;
    deps.changed(false);
  }

  return {
    panel,
    frame,
    isOpen: () => session !== null,
    toggle(id) {
      if (session !== null) { close(); return; }
      if (id === null) return;
      session = id;
      panel.hidden = false;
      deps.changed(true);
      frame.post({ type: 'journal-reset', entries: [], dropped: 0, fresh: true });
      void load(id);
    },
    close,
    fromFrame(m) {
      if (m.type === 'escape') close();
      else if (m.type === 'copy' && typeof m.text === 'string') void navigator.clipboard?.writeText(m.text.slice(0, 1_000_000)).catch(() => undefined);
      else if (m.type === 'journal-gap' && session !== null) void load(session);
    },
    stream(payload) {
      if (session === null || payload.sessionId !== session) return;
      frame.post({ type: 'journal-entry', entry: payload.entry as JournalEntry });
    },
  };
}
