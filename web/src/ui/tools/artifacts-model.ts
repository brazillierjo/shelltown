// The dock's artifacts, without DOM so it can be tested: the Claude artifacts the conversations published, newest first, each once,
// with the link the browser may load (the protocol's strict rule, checked again here).
import type { Deliverable } from '../../../../shared/protocol/protocol.d.ts';
import { isArtifactUrl } from '../../conversation/deliverables-model.ts';

export interface ArtifactRow { id: string; sessionId: string; sessionTitle: string | null; title: string | null; url: string | null; lastAt: number }

/** The link of an artifact the browser may open: only one that passes the protocol's strict rule (`isArtifactUrl`) and that the engine
 *  says can be opened (a demo's links are fictional). */
export function artifactLink(d: Pick<Deliverable, 'kind' | 'artifact' | 'openable'>): string | null {
  const url = d.kind === 'artifact' ? d.artifact?.url : undefined;
  return d.openable && url !== undefined && isArtifactUrl(url) ? url : null;
}

/** The artifacts among deliverables of any conversations, newest first, each once (the same link published again is one artifact). */
export function artifactRows(found: { sessionId: string; sessionTitle: string | null; deliverable: Deliverable }[]): ArtifactRow[] {
  const rows = new Map<string, ArtifactRow>();
  for (const { sessionId, sessionTitle, deliverable: d } of found) {
    if (d.kind !== 'artifact' || d.artifact === null || rows.has(d.id)) continue;
    rows.set(d.id, { id: d.id, sessionId, sessionTitle, title: d.artifact.title, url: artifactLink(d), lastAt: d.lastAt });
  }
  return [...rows.values()].sort((a, b) => b.lastAt - a.lastAt || a.id.localeCompare(b.id));
}
