// Messages between the main page and the isolated frame (raw log, changes, deliverables, pull requests). The frame receives data and
// renders DOM; it decides nothing.
import type { ChangedFile, CheckRun, Deliverable, JournalEntry, PullRequestLink } from '../../../shared/protocol/protocol.d.ts';
import type { PrView } from './pr-model.ts';
import type { ChatLang } from './strings.ts';

export type ToFrame =
  | { type: 'init'; mode: 'journal' | 'review'; lang: ChatLang }
  /** `fresh`: another session's log (entry ids are numbers within a session), not the same one read again after a gap. */
  | { type: 'journal-reset'; entries: JournalEntry[]; dropped: number; fresh?: boolean }
  | { type: 'journal-entry'; entry: JournalEntry }
  | { type: 'review-reset'; files: ChangedFile[]; checks: CheckRun[]; filesOmitted: number; checksOmitted: number; partial: boolean; loading: boolean; error: string | null; send: { allowed: boolean; reason: string | null } }
  | { type: 'review-sent'; ok: boolean; note: string | null }
  | { type: 'review-tab'; tab: 'files' | 'checks' | 'pulls' | 'deliverables' }
  | { type: 'pr-reset'; links: PullRequestLink[]; loading: boolean; error: string | null; canRevoke: boolean; send: { allowed: boolean; reason: string | null } }
  | { type: 'pr-state'; key: string; view: PrView }
  | { type: 'pr-opened'; ok: boolean; note: string | null }
  | { type: 'pr-allowed'; note: string | null }
  | { type: 'pr-sent'; ok: boolean; note: string | null }
  | { type: 'dv-reset'; items: Deliverable[]; omitted: number; partial: boolean; loading: boolean; error: string | null; select: string | null; send: { allowed: boolean; reason: string | null } }
  | { type: 'dv-sent'; ok: boolean; note: string | null }
  | { type: 'dv-opened'; ok: boolean; note: string | null }
  | { type: 'dv-image'; id: string; n: number; blob: Blob | null; note: string | null }

export type FromFrame =
  | { type: 'panel-frame-ready' }
  | { type: 'copy'; text: string }
  | { type: 'escape' }
  | { type: 'journal-gap' }
  | { type: 'review-send'; path: string; hunk: number; from: number; to: number; comment: string }
  | { type: 'review-back' }
  | { type: 'review-tabbed'; tab: 'files' | 'checks' | 'pulls' | 'deliverables' }
  | { type: 'pr-open'; owner: string; repo: string; number?: number; branch?: string }
  | { type: 'pr-status'; owner: string; repo: string; number: number }
  | { type: 'pr-allow' }
  | { type: 'pr-revoke' }
  | { type: 'pr-ask'; owner: string; repo: string; number: number; id: string; words: string }
  | { type: 'dv-ask'; id: string; version: number; comment: string }
  | { type: 'dv-open'; id: string; action: 'open' | 'reveal' }
  | { type: 'dv-image'; id: string; n: number }
