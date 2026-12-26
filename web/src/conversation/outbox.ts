// The outbox in the status strip: what Shelltown still holds for a session, now that no chat shows it (OutboxItem). A message
// waiting for an idle prompt, one pasted whose delivery is not confirmed yet, one that failed. The text is content (it can carry an
// agent's words relayed by a meeting): one plain line, neutralised, never markup. Pure: the window gives the gestures.
import type { OutboxItem } from '../../../shared/protocol/protocol.d.ts';
import { P } from './page-strings.ts';
import { neutralize } from './safe.ts';
import type { StripLine } from './strip.ts';

export interface OutboxGestures {
  /** Sends it again; `force`: the person chose to, although it may already have been delivered. */
  retry(messageId: string, force: boolean): void;
  discard(messageId: string): void;
  /** Shows or hides the queued messages one by one. */
  toggle(): void;
}

/** One line of a message: its first words, whitespace folded; the whole text (2,000 characters at most) on hover. */
const preview = (it: OutboxItem): { text: string; detail: string } => {
  const whole = neutralize(it.text).replace(/\s+/g, ' ').trim();
  const text = whole === '' && it.attachments > 0 ? P('outImages', { n: String(it.attachments) }) : whole;
  return { text: text.length > 90 ? `${text.slice(0, 89)}…` : text, detail: it.truncated ? `${whole}…` : whole };
};

export function outboxLines(items: readonly OutboxItem[], expanded: boolean, g: OutboxGestures): StripLine[] {
  const lines: StripLine[] = [];
  const queued = items.filter((it) => it.state === 'queued');
  const discard = (it: OutboxItem): { label: string; run(): void; quiet: true } => ({ label: P('discard'), run: () => g.discard(it.messageId), quiet: true });
  // Waiting for an idle prompt: one line with its words, or a count that opens the list.
  if (queued.length === 1) {
    const p = preview(queued[0]);
    lines.push({ key: `q-${queued[0].messageId}`, tone: 'info', text: `${P('outQueued')} · ${p.text}`, detail: p.detail, actions: [discard(queued[0])] });
  } else if (queued.length > 1) {
    lines.push({ key: 'q-all', tone: 'info', text: P('queuedLabel', { n: String(queued.length) }), detail: P('queuedTip'), actions: [{ label: P(expanded ? 'hideList' : 'seeList'), run: () => g.toggle(), quiet: true }] });
    if (expanded) for (const it of queued) { const p = preview(it); lines.push({ key: `q-${it.messageId}`, tone: 'info', text: p.text, detail: p.detail, actions: [discard(it)] }); }
  }
  for (const it of items) {
    const p = preview(it);
    if (it.state === 'unconfirmed') lines.push({ key: `u-${it.messageId}`, tone: 'info', text: `${P('outPasted')} · ${p.text}`, detail: p.detail });
    else if (it.state === 'failed' && it.maybeDelivered) {
      // Pasted, never confirmed: it may already be in the CLI. Sending it again is the person's explicit choice.
      lines.push({ key: `m-${it.messageId}`, tone: 'bad', text: `${P('outMaybe')} · ${p.text}`, detail: p.detail, actions: [{ label: P('sendAnyway'), run: () => g.retry(it.messageId, true) }, discard(it)] });
    } else if (it.state === 'failed') {
      lines.push({ key: `f-${it.messageId}`, tone: 'bad', text: `${P('outFailed')} · ${p.text}`, detail: p.detail, actions: [{ label: P('sendAgain'), run: () => g.retry(it.messageId, false) }, discard(it)] });
    }
  }
  return lines;
}
