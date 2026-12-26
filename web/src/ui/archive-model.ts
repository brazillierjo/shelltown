// Archiving a conversation from the page (`session.archive`): what it takes, and what a refusal means in words.
// The engine refuses to archive a session whose process is alive (`session_active`): a CLI the engine hosts is stopped first
// (`session.stop`, terminate), after one confirmation; one held by another application cannot be archived from here until it ends.
import type { Session } from '../../../shared/protocol/protocol.d.ts';
import type { Key } from '../core/i18n.ts';

/** `archive`: at once. `stopFirst`: its CLI runs here, stop it first (confirmed). `null`: not offered. */
export type ArchivePlan = 'archive' | 'stopFirst' | null;

/** A demo session: the engine plays it, no CLI runs, nothing is stopped. */
const simulated = (s: Session): boolean => s.stateSource === 'simulation';

export function archivePlan(s: Session): ArchivePlan {
  if (s.archived) return null;
  if (s.processAlive !== true || simulated(s)) return 'archive';
  const stop = s.capabilities.canStop;
  return stop.allowed && stop.modes.includes('terminate') ? 'stopFirst' : null;
}

/** The line that says why a conversation was not archived. */
export function archiveRefusal(code: string, s: Session | undefined): Key {
  if (code !== 'session_active') return 'archive.err';
  return s !== undefined && simulated(s) ? 'archive.err_demo' : 'archive.err_running';
}
