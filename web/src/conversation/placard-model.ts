// What the conversation window shows when the session has no terminal here: one placard, one action. Pure, tested.
// The engine's capabilities decide; this module only names the case and the one gesture it offers.
import type { PermissionSummary, Session } from '../../../shared/protocol/protocol.d.ts';

export type PlacardKind = 'stopped' | 'takeover' | 'elsewhere' | 'archived' | 'meeting' | 'other';
/** The one primary gesture. `resume`: `session.resume`; `continue`: "Continue in Shelltown" (same verb, a session started elsewhere);
 *  `takeHere`: "Continue here now", which closes it in the application that still holds it (confirmed first). */
export type PlacardAction = 'resume' | 'continue' | 'takeHere';

export interface PlacardModel {
  kind: PlacardKind;
  action: PlacardAction | null;
  /** The engine's own reason, raw (the view neutralises it), when it says more than the placard's sentence. */
  reason: string | null;
}

/** The session has a process in one of the engine's terminals: the window shows the terminal itself, not a placard. */
export const hasTerminal = (s: Session): boolean => s.terminal.hosted === true && s.terminal.screen != null;

/**
 * The request of this session the notch is showing, if any. The engine leaves `waiting.permissionId` empty (a hosted Claude Code
 * shows its own dialog at the same time, so `screen` is `dialog` too): the request is found among the open permissions.
 */
export function notchRequestOf(sessionId: string, permissions: Iterable<PermissionSummary>): string | null {
  for (const p of permissions) if (p.sessionId === sessionId && p.state === 'pending') return p.id;
  return null;
}

/** `inMeeting`: the session sits in the meeting room (a participant of a meeting, with a process only while the meeting runs). */
export function placardFor(s: Session, inMeeting = false): PlacardModel {
  const resume = s.capabilities.canResume;
  const reply = s.capabilities.canReply;
  const code = resume.reason?.code ?? null;
  const reason = resume.reason?.text ?? null;
  const action = resume.allowed ? 'resume' : null;
  if (s.archived || code === 'cap.resume.unarchive') return { kind: 'archived', action, reason };
  // Started in Claude Desktop or a terminal and closed there: Shelltown continues it in its own terminal (decision 0025).
  if (resume.modes.includes('takeover') || reply.modes.includes('takeover')) return { kind: 'takeover', action: 'continue', reason };
  // Still open elsewhere: it continues here by itself once that application lets it go (`continuesWhenFree`), or at once if the person
  // asks Shelltown to close it there.
  if (code === 'cap.resume.elsewhere' || reply.reason?.code === 'cap.reply.elsewhere') return { kind: 'elsewhere', action: 'takeHere', reason };
  return { kind: inMeeting ? 'meeting' : s.terminal.hosted === true ? 'stopped' : 'other', action, reason };
}

/** The conversation shown was open in another application and is free now: it continues here by itself, the person was looking at
 *  it. `before`: what the placard said last for this session (null: nothing yet, or something else was shown). */
export const continuesWhenFree = (before: PlacardKind | null, now: PlacardModel): boolean =>
  before === 'elsewhere' && (now.kind === 'takeover' || (now.kind === 'stopped' && now.action === 'resume'));
