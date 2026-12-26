// Unsaved edits of an instruction file (CLAUDE.md, AGENTS.md) in the project knowledge panel (managed.ts): they outlive the panel's
// redraws (a row expanded, a preview, the Codex profile switch), until they are written or undone.

/** What was typed, and the version of the file it was typed over (the engine refuses a change made over another version). */
export interface InstructionDraft { text: string; digest: string }

/** The drafts and the editor's place, per project and file, for as long as the app runs. */
export class InstructionDrafts {
  private readonly drafts = new Map<string, InstructionDraft>();
  /** The file chosen in each project's editor, and whether it was opened. */
  private readonly editors = new Map<string, { target: string; open: boolean }>();

  /** The text to show over the file just read: the draft while it differs from the file, else the file (a draft the file now
   *  matches, written through the notch or typed back, is over). `digest`: the version to propose the change over. */
  shown(key: string, read: InstructionDraft): InstructionDraft & { draft: boolean } {
    const d = this.drafts.get(key);
    if (d === undefined || d.text === read.text) { this.drafts.delete(key); return { ...read, draft: false }; }
    return { ...d, draft: true };
  }
  /** The person typed: a draft over `digest`, or none once the text is the file's again. */
  edit(key: string, text: string, read: InstructionDraft): void {
    if (text === read.text) this.drafts.delete(key);
    else this.drafts.set(key, { text, digest: this.drafts.get(key)?.digest ?? read.digest });
  }
  /** The editor's place in a project: the file chosen, and whether it opens again by itself on a redraw, which it does only while
   *  that file has a draft (an editor merely looked at stays closed, and reads nothing). */
  editor(projectId: string): { target: string; open: boolean } | undefined {
    const e = this.editors.get(projectId);
    return e === undefined ? undefined : { target: e.target, open: e.open && this.drafts.has(draftKey(e.target, projectId)) };
  }
  place(projectId: string, target: string, open: boolean): void { this.editors.set(projectId, { target, open }); }
  /** The panel closed: no editor opens by itself at its next opening (the drafts stay, and come back when their file opens). */
  closeEditors(): void { this.editors.clear(); }
}

/** The key of a file's draft: a project's own file per project, the person's own file once. */
export const draftKey = (target: string, projectId: string): string => (target.includes('_project_') ? `${target}:${projectId}` : target);
