// What the status strip says of the open conversation: a permission waiting on the notch, the engine's warnings, the messages
// Shelltown still holds, the notices. Apart from index.ts because each reaches the page its own way (the session, a request, an
// event) and the outbox keeps a state of its own.
import type { OutboxItem, Session, SessionNotice } from '../../../shared/protocol/protocol.d.ts';
import type { Client } from '../core/client.ts';
import { outboxLines } from './outbox.ts';
import { P } from './page-strings.ts';
import { notchRequestOf } from './placard-model.ts';
import { neutralize } from './safe.ts';
import type { Strip, StripLine } from './strip.ts';

/** A notice fades after this long; on opening, only the notices of the last few minutes are shown. */
const NOTICE_TTL_MS = 8000, NOTICE_RECENT_MS = 5 * 60_000;

export interface StripFeedDeps {
  client: Client;
  strip: Strip;
  /** The open session, or null. */
  current(): string | null;
  /** Opens another conversation: a handover's notice links to it. */
  open(sessionId: string): void;
}

export interface StripFeed {
  /** Lines the session itself carries: a permission waiting on the notch, the engine's warnings. */
  paint(s: Session): void;
  /** What Shelltown still holds for the session (`session.outbox`). */
  loadOutbox(sessionId: string): Promise<void>;
  /** `outbox.updated` for the open session. */
  outboxUpdated(items: OutboxItem[]): void;
  /** Another conversation: its outbox goes with it. */
  reset(): void;
  /** A notice: one short line that fades (a warning stays until it is closed); a handover keeps its link. */
  notice(n: SessionNotice): void;
  /** On opening: what Shelltown did around this conversation lately, the last few minutes only (the older ones are in the export). */
  recent(notices: readonly SessionNotice[]): void;
}

export function createStripFeed(d: StripFeedDeps): StripFeed {
  const { client, strip } = d;

  async function openSurface(permissionId: string | null): Promise<void> {
    try {
      const r = await client.request<{ opened: boolean; reason: { text: string } | null }>('permission.openSurface', permissionId === null ? {} : { permissionId });
      if (!r.opened) strip.flash(neutralize(r.reason?.text ?? P('surfaceFailed')), 'bad');
    } catch { strip.flash(P('surfaceFailed'), 'bad'); }
  }
  function paintStrip(s: Session): void {
    const lines: StripLine[] = [];
    // A permission that reached the notch is an open request of this session; a question of the CLI itself (a trust question, a
    // Codex approval) has none: it is answered in the terminal, and the status bar says so.
    const atDialog = s.terminal.hosted === true && s.terminal.screen === 'dialog';
    const w = s.waiting;
    const onNotch = w?.kind === 'permission' ? w.permissionId ?? notchRequestOf(s.id, client.model.permissions.values()) : null;
    if (w?.kind === 'permission' && !(atDialog && onNotch === null)) {
      lines.push({ key: `perm-${onNotch ?? ''}`, tone: 'act', text: P('stripPermission'), actions: [{ label: P('show'), run: () => void openSurface(onNotch) }] });
    }
    for (const x of s.warnings) lines.push({ key: `warn-${x.code}-${x.text}`, tone: 'warn', text: neutralize(x.text), dismiss: true });
    strip.set('session', lines);
  }

  /** What Shelltown still holds for the open session (`session.outbox`, then `outbox.updated`). */
  let outbox: OutboxItem[] = [];
  /** The queued messages are listed one by one. */
  let outboxOpen = false;
  /** `outbox.updated` events received: a `session.outbox` answer older than the last event is not shown. */
  let outboxEvents = 0;
  function paintOutbox(): void {
    strip.set('outbox', outboxLines(outbox, outboxOpen, {
      retry: (messageId, force) => void retrySend(messageId, force),
      discard: (messageId) => void discardSend(messageId),
      toggle: () => { outboxOpen = !outboxOpen; paintOutbox(); },
    }));
  }
  async function loadOutbox(id: string): Promise<void> {
    const seen = outboxEvents;
    try {
      const r = await client.request<{ items: OutboxItem[] }>('session.outbox', { sessionId: id });
      if (d.current() === id && seen === outboxEvents) { outbox = r.items; paintOutbox(); }
    } catch { /* an engine without the outbox: nothing to show */ }
  }
  async function retrySend(messageId: string, force: boolean): Promise<void> {
    const id = d.current();
    if (id === null) return;
    try {
      const r = await client.request<{ delivery: string; warnings: { text: string }[] }>('session.retrySend', force ? { sessionId: id, messageId, force: true } : { sessionId: id, messageId });
      const said = r.delivery === 'queued' ? P('deliveryQueued') : r.delivery === 'unconfirmed' ? P('deliveryUnconfirmed') : P('sentAgain');
      strip.flash([said, ...r.warnings.map((w) => neutralize(w.text))].join(' '));
    } catch { strip.flash(P('sendFailed'), 'bad'); }
  }
  async function discardSend(messageId: string): Promise<void> {
    const id = d.current();
    if (id === null) return;
    try { await client.request('session.discardSend', { sessionId: id, messageId }); } catch { strip.flash(P('discardFailed'), 'bad'); }
  }
  function showNotice(n: SessionNotice): void {
    const link = n.link;
    strip.add('notice', {
      key: `n-${n.id}`, tone: n.level === 'warning' ? 'warn' : 'info', text: neutralize(n.label.text), dismiss: true,
      ttl: n.level === 'warning' ? undefined : NOTICE_TTL_MS,
      actions: link === undefined ? undefined : [{ label: P('openOther'), run: () => d.open(link.sessionId), quiet: true }],
    });
  }

  return {
    paint: paintStrip,
    loadOutbox,
    outboxUpdated(items) { outboxEvents++; outbox = items; paintOutbox(); },
    reset() { outbox = []; outboxOpen = false; },
    notice: showNotice,
    recent(notices) { for (const n of notices.filter((x) => Date.now() - x.at < NOTICE_RECENT_MS).slice(-2)) showNotice(n); },
  };
}
