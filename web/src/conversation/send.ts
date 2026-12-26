// Sending a message to a session: a single path, shared by every surface that sends (the quick message from the hover card or ⌘K, review requests, an image dropped on a terminal).
// The rules are the engine's: capability `canReply`, continuing a session started elsewhere (`takeover`, decision 0025). There is
// no cross-session mailbox any more (decision 0030). Nothing more here than what the engine says.
import type { Delivery, Session } from '../../../shared/protocol/protocol.d.ts';
import type { Client } from '../core/client.ts';
import { reasonCode, reasonText } from '../core/util.ts';
import { neutralize } from './safe.ts';
import { P } from './page-strings.ts';

export interface SendResult {
  /** Initial follow-up returned by the engine; null if it gave none. */
  delivery: Delivery | null;
  /** Engine warnings to show. */
  notes: string[];
}

/**
 * How a message reaches the session, from its `canReply` modes:
 * - `direct`: Shelltown drives it, in the CLI's own terminal or by stream (or simulates it); the message is the person's own.
 * - `takeover`: started in Claude Desktop or a terminal and nothing has a process on it: sending continues it in Shelltown first, then
 *   sends the message as the person ("Continue in Shelltown and send").
 * - `none`: nothing can be sent (for example, still open in another application: close it there, then continue in Shelltown).
 */
export type ReplyKind = 'direct' | 'takeover' | 'none';
export function replyKind(s: Session): ReplyKind {
  const c = s.capabilities.canReply;
  if (!c.allowed) return 'none';
  if (c.modes.includes('takeover')) return 'takeover';
  return 'direct';
}

/** The session was started elsewhere: a message does not go out as a plain send, the person continues it in Shelltown first. */
export const needsChoice = (k: ReplyKind): boolean => k === 'takeover';

/** A message on its way, or failed: the idempotency key it travels with. */
interface Attempt { key: string; inFlight: boolean }

/**
 * Idempotency keys of `session.send`, one table for every surface (quick message, review requests, images). A send that fails
 * (link cut, timeout, refusal) may have been delivered all the same, so the retry of the *same* message (same session, same text,
 * same attachments) carries the *same* key, wherever it is retried from, and the engine does not deliver it twice. Success forgets
 * the entry. Another text or other attachments: another key. The same words sent again while the first is still on their way are
 * a second message, not a retry.
 */
const attempts = new Map<string, Attempt>();
const MAX_ATTEMPTS = 64;
let counter = 0;
/** A fresh idempotency key, `prefix` first (one counter for every kind of request). */
const newKey = (prefix: string): string => `${prefix}-${Date.now().toString(36)}-${++counter}`;

const attemptId = (sessionId: string, text: string, attachments: readonly string[]): string => JSON.stringify([sessionId, text, attachments]);

function begin(id: string): string {
  const known = attempts.get(id);
  if (known !== undefined && !known.inFlight) { known.inFlight = true; return known.key; }
  const key = newKey('sm');
  attempts.delete(id);
  attempts.set(id, { key, inFlight: true });
  if (attempts.size > MAX_ATTEMPTS) attempts.delete(attempts.keys().next().value as string);
  return key;
}

/** Goes through `session.send`. Throws if the send fails: the caller gives the text back to the user, and a retry reuses the key. */
export async function sendMessage(client: Client, session: Session, text: string, attachments: string[]): Promise<SendResult> {
  const id = attemptId(session.id, text, attachments);
  const clientMessageId = begin(id);
  let r: { delivery?: Delivery; warnings?: { code: string; text: string }[] };
  try {
    r = await client.request('session.send', { sessionId: session.id, clientMessageId, text, attachments });
  } catch (e) {
    const entry = attempts.get(id);
    if (entry?.key === clientMessageId) entry.inFlight = false; // kept: the retry carries the same key
    throw e;
  }
  if (attempts.get(id)?.key === clientMessageId) attempts.delete(id);
  const delivery = r?.delivery ?? null;
  const notes = (r?.warnings ?? []).map((w) => neutralize(w.text));
  return { delivery, notes };
}

/** The text after a failed send: the message comes back in front of what was typed in the meantime, nothing is lost. */
export function restoreAfterFailure(typedSince: string, failedText: string): string {
  if (typedSince.trim() === '') return failedText;
  if (typedSince.includes(failedText)) return typedSince;
  return `${failedText}\n${typedSince}`;
}

/** The client's own failures, before any answer of the engine (core/client.ts): no answer in time, the link was down when the
 *  request left (`link cut`), or it went down while the request waited for its answer (`link lost`). */
const CLIENT_FAILURES: Record<string, string> = { 'timed out': 'timeout', 'link cut': 'link_cut', 'link lost': 'link_cut' };

/** The error code of a request that failed (the client throws the engine's error as JSON). `timeout` and `link_cut`: the engine never
 *  answered, so nothing says the request was refused (or even received). */
export const errorCode = (e: unknown): string => {
  const message = (e as Error | null)?.message;
  if (typeof message === 'string' && Object.hasOwn(CLIENT_FAILURES, message)) return CLIENT_FAILURES[message];
  try { return (JSON.parse(message ?? '') as { code?: string }).code ?? 'error'; } catch { return 'error'; }
};

/** The engine did not answer (a timeout, or the link was down): the request may be tried again. */
export const noAnswer = (code: string): boolean => code === 'timeout' || code === 'link_cut';

/** The application the conversation was started in, said in a few words. */
export function startedIn(s: Session): string {
  switch (s.provider.app) {
    case 'claude_desktop': return P('startedDesktop');
    case 'terminal': return P('startedTerminal');
    case 'vscode': return P('startedVscode');
    default: return P('startedElsewhere');
  }
}

/**
 * Resume, and "Continue in Shelltown": the person's gesture in the main page (a placard's button, the archive's Recall). The engine
 * resumes the same conversation in Shelltown's own terminal (`claude --resume`, `codex resume`), bringing it back from the archive if
 * needed, or refuses while another application still has a process on it. Throws the engine's error: `resumeError` says it.
 */
export async function resumeSession(client: Client, session: Session): Promise<void> {
  try {
    await client.request('session.resume', { sessionId: session.id, idempotencyKey: newKey('rs') });
  } catch (e) {
    // A second click, or a second window, after Shelltown has already taken the session over: the engine answers `two_writers`
    // because Shelltown itself now drives it. That is the outcome that was asked for, not a refusal.
    if (errorCode(e) === 'two_writers' && client.model?.sessions.get(session.id)?.source === 'claude-spawned') return;
    throw e;
  }
}

/** The engine refused to take a Codex thread written to in the last moments (`cap.resume.codex_elsewhere`): it may be tried again
 *  once the thread has been quiet. */
export const codexBusy = (e: unknown): boolean => errorCode(e) === 'two_writers' && reasonCode(e) === 'cap.resume.codex_elsewhere';
/** How many times, and how long after, a refused "Continue" is tried again: the engine's quiet window (30 s) and a second. */
export const CODEX_RETRIES = 3;
export const CODEX_QUIET_RETRY_MS = 31_000;

/** Words for a refused or failed resume; `takeover` when it was "Continue in Shelltown". A Codex thread names Codex's own places. The
 *  engine's own reason (the folder is gone or did not answer, the CLI cannot be used) is preferred to a generic sentence. */
export function resumeError(e: unknown, takeover = true): string {
  const code = errorCode(e);
  if (code === 'two_writers') return P(reasonCode(e) === 'cap.resume.codex_elsewhere' ? 'continueTwoWritersCodex' : 'continueTwoWriters');
  const reason = reasonText(e);
  if (reason !== null) return reason;
  return code === 'adapter_unavailable' ? P('continueUnchecked') : P(takeover ? 'continueFailed' : 'resumeFailed');
}
