// Which project a project panel shows (project-panel.ts), apart from the DOM.

/** The project shown: what was chosen when the panel offers the person's own configuration (`own`, null). Opened from a
 *  conversation: its project while it is listed, else none (a discussion, a project not offered here), never another project's.
 *  Else the one chosen while it is still listed, or the first. */
export function panelProject(o: { own: boolean; sessionId: string | null; projectId: string | null; options: readonly string[] }): string | null {
  if (o.own) return o.projectId;
  const listed = o.projectId !== null && o.options.includes(o.projectId);
  if (o.sessionId !== null) return listed ? o.projectId : null;
  return listed ? o.projectId : o.options[0] ?? null;
}

/** The project of the conversation a panel was opened from: its own, or none (a discussion, or a conversation not known here). */
export function projectOfSession(sessionId: string | null, chosen: string | null, sessionProject: string | null | undefined): string | null {
  return sessionId === null ? chosen : (sessionProject ?? null);
}
