// The New session dialog's decisions, apart from the DOM (panels.ts): which folder stays chosen when the list changes, what an
// engine answer means for the Create button and its idempotency key, the words of a failure, and what an agent can do here.
import type { Ai } from '../core/ai.ts';
import type { Key } from '../core/i18n.ts';
import { noAnswer } from '../conversation/send.ts';

/** The folder the dialog shows after the list changed: what was chosen stays, while it is still listed; else the first one (or
 *  none). A folder that merely joins the list never replaces the person's choice. */
export function folderAfter(ids: readonly string[], current: string): string {
  if (ids.includes(current)) return current;
  return ids[0] ?? '';
}

/** The folder the person just picked on the notch ("Choose another folder…"), once the notch confirmed: the engine marks it chosen
 *  at that instant, which makes it the most recently active of the list, whether it joined the list or was already in it. */
export function pickedFolder(projects: readonly { id: string; lastActiveAt: number | null }[]): string | null {
  let best: { id: string; at: number } | null = null;
  for (const p of projects) if (p.lastActiveAt !== null && (best === null || p.lastActiveAt > best.at)) best = { id: p.id, at: p.lastActiveAt };
  return best?.id ?? null;
}

/** The dialog's starting point from the last choices (issue 132). Each part falls back on its own when what was remembered no longer
 *  exists: the Settings defaults stay the very first session's, and the fallback. `explicitFolder`: the dialog was opened from a
 *  project, which beats the memory. */
export interface Remembered { agent: Ai; folder: string | null; claude: { model: string | null; effort: string | null }; codex: { model: string | null; effort: string | null } }
export const NO_FOLDER = 'none';
export function remembered(last: { agent: string; project: string; claudeModel: string; claudeEffort: string; codexModel: string; codexEffort: string },
  agents: readonly Ai[], folders: readonly string[], explicitFolder: string | null, cli: { missing: (ai: Ai) => boolean }, claudeModels: readonly string[], claudeEfforts: readonly string[]): Remembered {
  const agent = agents.find((a) => a === last.agent && !cli.missing(a)) ?? agents[0] ?? 'claude';
  const folder = explicitFolder !== null ? explicitFolder : last.project === NO_FOLDER ? '' : folders.includes(last.project) ? last.project : null;
  return {
    agent, folder,
    claude: { model: last.claudeModel !== '' && claudeModels.includes(last.claudeModel) ? last.claudeModel : null, effort: last.claudeEffort !== '' && claudeEfforts.includes(last.claudeEffort) ? last.claudeEffort : null },
    codex: { model: last.codexModel || null, effort: last.codexEffort || null },
  };
}

/** What the engine knows of the two CLIs (`setup.get`) and whether Codex is switched on (Settings › Codex). */
export interface CliState { claude: { found: boolean } | null; codex: { found: boolean } | null; codexOn: boolean }

/** True when `ai` cannot start on this Mac (absent, or Codex switched off); false when it can or when nothing is known yet. The demo
 *  simulates both agents: never absent there. */
export function cliMissing(ai: Ai, s: CliState | null, demoActive: boolean): boolean {
  if (demoActive || s === null) return false;
  if (ai === 'codex' && !s.codexOn) return true;
  return s[ai]?.found === false;
}

/** The agents whose CLI keeps its own worktree (Codex); for the others (Claude Code) the dialog offers one. */
const OWN_WORKTREE: Record<Ai, boolean> = { claude: false, codex: true };
/** The worktree box: offered for Claude Code in an approved git repository. Codex keeps its own working copy, and says so. */
export function worktreeOffer(ai: Ai, kind: string, repoState: string): { ok: boolean; note: Key } {
  if (OWN_WORKTREE[ai]) return { ok: false, note: 'panel.worktree_codex' };
  const ok = kind === 'git' && repoState === 'approved';
  return { ok, note: ok ? 'panel.a_working_copy_dedicated_to' : 'panel.only_for_approved_git_repositories' };
}

/** The Create button's life in one dialog: one idempotency key for the dialog, kept while the outcome is unknown (a retry after no
 *  answer must not create a second session); a new one only once the engine said no, so that a fresh try is not its old refusal.
 *  `gesture`: the notch's approval Create waits for, and when it expires (`expiresAt`, ms). `created`: the session the confirmed
 *  approval started, once known, until it shows in the world. */
export interface CreateFlow { key: string; sending: boolean; gesture: string | null; expiresAt: number | null; created: string | null }
export const startFlow = (key: string): CreateFlow => ({ key, sending: false, gesture: null, expiresAt: null, created: null });
/** Create is pressed: nothing while a request or an approval on the notch is pending. */
export function canCreate(f: CreateFlow): boolean { return !f.sending && f.gesture === null; }
/** The engine asked for the notch's confirmation: Create waits for it, the key is kept. */
export function awaitGesture(f: CreateFlow, g: { id: string; expiresAt?: number | null }): CreateFlow {
  return { ...f, sending: false, gesture: g.id, expiresAt: g.expiresAt ?? null, created: null };
}
/** The request failed with `code`: a new key once the engine refused, the same one after no answer. */
export function afterFailure(f: CreateFlow, code: string, fresh: () => string): CreateFlow {
  return startFlow(noAnswer(code) ? f.key : fresh());
}

/** What a `gesture.updated` event means for an approval the dialog waits for (`gesture`: its id; Create's, or a folder's pick). `refused`: cancelled on the notch, or it expired;
 *  `failed`: it could not be carried out (the session did not start, even once confirmed), with the engine's reason when it gives
 *  one; `confirmed`: the session started, its id when the event names it. Null: not ours, or still pending. */
export type GestureOutcome = { kind: 'refused' } | { kind: 'failed'; reason: string | null } | { kind: 'confirmed'; sessionId: string | null };
export function gestureOutcome(gesture: string | null, ev: { name: string; data: Record<string, unknown> }): GestureOutcome | null {
  if (gesture === null || ev.name !== 'gesture.updated') return null;
  const g = ev.data.gesture as { id?: unknown; state?: unknown; sessionId?: unknown; reason?: { text?: unknown } } | undefined;
  if (g?.id !== gesture) return null;
  if (g.state === 'confirmed') return { kind: 'confirmed', sessionId: typeof g.sessionId === 'string' ? g.sessionId : null };
  if (g.state === 'failed') return { kind: 'failed', reason: typeof g.reason?.text === 'string' && g.reason.text !== '' ? g.reason.text : null };
  return g.state === 'cancelled' || g.state === 'expired' ? { kind: 'refused' } : null;
}
/** The session the dialog waits for has appeared: the very one the confirmed approval created, never another one of the folder. */
export function isAwaited(f: CreateFlow, s: { id: string }): boolean {
  return f.created !== null && s.id === f.created;
}
/** The notch's answer may never reach the page: the link dropped and a fresh snapshot came (missed events are not replayed), or the
 *  approval's expiry passed. Once the approval is no longer pending (`stillPending`), or expired, Create is free again with the
 *  same key: pressed again, the engine gives back the session the notch confirmed, never a second one, or asks the notch anew.
 *  Null: nothing changes. */
export function missedAnswer(f: CreateFlow, stillPending: boolean, now: number): CreateFlow | null {
  if (f.gesture === null || f.created !== null) return null;
  if (stillPending && (f.expiresAt === null || now < f.expiresAt)) return null;
  return startFlow(f.key);
}

/** Words for a failed request of the dialog. `reason`: the engine's own text for its refusal, always preferred to a generic sentence.
 *  `agent`: the CLI that was asked for (a meeting runs Claude Code). */
export type Failure = { text: string } | { key: Key; params?: Record<string, string | number> };
export function failureOf(code: string, reason: string | null, method: string, agent: Ai | null): Failure {
  if (noAnswer(code)) return { key: 'panel.engine_no_answer' };
  if (reason !== null) return { text: reason };
  if (code === 'not_available' || code === 'adapter_unavailable' || code === 'method_not_found') {
    if (method === 'project.add') return { key: 'panel.this_engine_cannot_add_a' };
    return { key: 'panel.cli_unavailable', params: { cli: agent === 'codex' ? 'Codex' : 'Claude Code' } };
  }
  if (code === 'rate_limited') return { key: 'panel.rate_limit_reached_try_again' };
  if (method === 'meeting.create' && code === 'capability_denied') return { key: 'meeting.err_busy' };
  if (method === 'meeting.create' && code === 'not_found') return { key: 'meeting.err_folder' };
  if (method === 'meeting.create' && code === 'too_large') return { key: 'meeting.err_subject_long' };
  if (code === 'permission_denied' || code === 'forbidden') return { key: 'panel.this_action_is_not_allowed' };
  return { key: 'panel.refused_by_the_engine', params: { code } };
}
