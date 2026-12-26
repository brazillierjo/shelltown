// Project knowledge (issue #43): what the panel says about the protocol answer, with no DOM so it can be tested. File names and
// contents come from a repository that may not be approved, and items are typed by the person: untrusted text, shown with
// `textContent` or through the inert Markdown tree, never as HTML.
import type { KnowledgeFile, KnowledgeItem, KnowledgeSession, Requests } from '../../../shared/protocol/protocol.d.ts';
import type { Key } from '../core/i18n.ts';
import { byteLength } from '../core/util.ts';

/** The answer to `knowledge.get`. */
export type KnowledgeGetResult = Requests['knowledge.get']['result'];
export type FileScope = KnowledgeFile['scope'];
export type FileState = KnowledgeFile['state'];
export type Delivery = KnowledgeItem['delivery']['claude'];
export type SessionStatus = KnowledgeSession['status'];
export type Agent = 'claude' | 'codex';

const SCOPE_ORDER: readonly FileScope[] = ['user', 'project', 'nested', 'import'];

export const fileStateKey = (s: FileState): Key => `knowledge.state.${s}`;
export const fileHintKey = (s: FileState): Key => `knowledge.hint.${s}`;
export const scopeKey = (s: FileScope): Key => `knowledge.scope.${s}`;
export const deliveryKey = (d: Delivery): Key => `knowledge.delivery.${d}`;
export const statusKey = (s: SessionStatus): Key => `knowledge.session.${s}`;
export const statusHintKey = (s: SessionStatus): Key => `knowledge.session_hint.${s}`;

/** The files grouped by where they come from, in a fixed order, empty groups left out. */
export function groupFiles(files: readonly KnowledgeFile[]): { scope: FileScope; files: KnowledgeFile[] }[] {
  return SCOPE_ORDER.map((scope) => ({ scope, files: files.filter((f) => f.scope === scope) })).filter((g) => g.files.length > 0);
}

/** A file whose state the person may want to act on (waiting for approval, missing, not readable). */
export const needsAttention = (f: KnowledgeFile): boolean => f.state === 'needs_approval' || f.state === 'missing' || f.state === 'unreadable' || f.state === 'too_large';


export interface Draft { id: string | null; kind: KnowledgeItem['kind']; title: string; text: string; agents: KnowledgeItem['agents'] }
export type DraftProblem = 'title' | 'text' | 'size';

/** What is wrong with a draft before it is sent, or null. The engine checks again; this only saves a round trip. */
export function draftProblem(d: Draft, maxBytes: number): DraftProblem | null {
  if (d.title.trim() === '') return 'title';
  if (d.text.trim() === '') return 'text';
  return byteLength(d.text) > maxBytes ? 'size' : null;
}

export const emptyDraft = (): Draft => ({ id: null, kind: 'instructions', title: '', text: '', agents: 'both' });
export const draftOf = (i: KnowledgeItem): Draft => ({ id: i.id, kind: i.kind, title: i.title, text: i.text, agents: i.agents });

/** The request that saves a draft: a change sends only what a draft holds (all of it), a creation too. */
export function putParams(projectId: string, d: Draft): Record<string, unknown> {
  return { projectId, ...(d.id === null ? {} : { itemId: d.id }), kind: d.kind, title: d.title.trim(), text: d.text, agents: d.agents };
}

export interface Reach { current: number; older: number; none: number; notDriven: number }

/** Which conversations a change reaches, counted by what they hold now. */
export function reach(sessions: readonly KnowledgeSession[]): Reach {
  const r: Reach = { current: 0, older: 0, none: 0, notDriven: 0 };
  for (const s of sessions) {
    if (s.status === 'current') r.current += 1;
    else if (s.status === 'older') r.older += 1;
    else if (s.status === 'none' || s.status === 'opted_out') r.none += 1;
    else r.notDriven += 1;
  }
  return r;
}

/** Codex sessions receive the notes through the profile (the copy may be older); off, or changed elsewhere, they receive nothing. */
export const codexGets = (state: KnowledgeGetResult['codexProfile']['state'] | undefined): boolean => state === 'current' || state === 'older';

/** The line under the Codex switch: the copy Codex reads is older, or someone else changed the file (then Codex reads nothing). */
export function codexProfileWarning(state: KnowledgeGetResult['codexProfile']['state']): Key | null {
  if (state === 'older') return 'knowledge.codex_older';
  return state === 'changed' ? 'knowledge.codex_changed' : null;
}

/** Human size: bytes under 1 KiB, KiB above. */
export function size(bytes: number): string {
  return bytes < 1024 ? `${bytes} B` : `${(bytes / 1024).toFixed(bytes < 10 * 1024 ? 1 : 0)} KB`;
}
