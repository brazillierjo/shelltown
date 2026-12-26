// Feedback handed back (issue #42, decision 0028): what the panel decides, with no DOM so it can be tested. The engine finds the points
// in the reviewer's last reply and in the comments the person left on lines of a change, keeps what became of each, and builds the
// message that carries the chosen ones back; the page lets the person choose, read the exact text, and send it.
import type { Requests } from '../../../shared/protocol/protocol.d.ts';
import type { Key } from '../core/i18n.ts';

export type Feedback = Requests['handover.feedback']['result'];
export type Item = Feedback['items'][number];

/** The points still to deal with: the ones nobody handed back or settled. */
export const openItems = (items: readonly Item[]): Item[] => items.filter((i) => i.state === 'open');

/** What is chosen when the panel opens: every open point. */
export const defaultSelection = (items: readonly Item[]): Set<string> => new Set(openItems(items).map((i) => i.id));

/** The ids chosen, in the order of the list, among those that still exist (a new reading may have dropped some). */
export const chosenIds = (items: readonly Item[], selection: ReadonlySet<string>): string[] => items.filter((i) => selection.has(i.id)).map((i) => i.id);

/** Where a comment was left: `src/cache.ts:3-5`. Null for a point of the reply. */
export function placeOf(i: Pick<Item, 'file' | 'lines'>): string | null {
  if (i.file === null) return null;
  const [a, b] = i.lines ?? [];
  if (a === undefined) return i.file;
  return b === undefined || b === a ? `${i.file}:${a}` : `${i.file}:${a}-${b}`;
}

/** What the button does. `send`: the conversation the work came from can take the message. `new`: it cannot (or there is none known): the same text starts a new conversation. */
export function handBackMode(f: Pick<Feedback, 'target'>): 'send' | 'new' {
  return f.target !== null && f.target.canTakeMessage ? 'send' : 'new';
}

/** The `handover.handBack` request. The text is the one the person read (and may have edited). */
export function handBackParams(d: { sessionId: string; ids: readonly string[]; text: string; key: string }): Record<string, unknown> {
  return { sessionId: d.sessionId, clientMessageId: d.key, itemIds: [...d.ids], text: d.text };
}

/** The sentence for a refusal of the hand back. */
export function backErrorKey(code: string, reason: string | null): Key {
  if (reason === 'handover.no_target') return 'handback.err_no_target';
  switch (code) {
    // The conversation cannot take a message now (it is open elsewhere, or cannot be resumed): a new one can.
    case 'capability_denied': return 'handback.err_no_target';
    case 'two_writers': return 'handback.err_busy';
    case 'too_large': return 'handover.err_size';
    case 'not_found': return 'handover.err_gone';
    case 'bad_request': return 'handback.err_empty';
    default: return 'handback.err_generic';
  }
}
