// Who an Escape belongs to, apart from the views so the rules can be tested without a page. One press, one layer: the focused
// terminal or text field first, then the innermost layer of what shows.

/** Where the focus was when Escape was pressed. */
export interface EscapeTarget {
  /** Inside a terminal (a conversation's, the dock's shell, a pane of the wall): Escape belongs to the program running there. */
  inTerminal: boolean;
  /** An input, a text area or an editable element. */
  textField: boolean;
  /** Inside the conversation panel. */
  inPanel: boolean;
  /** The field handles Escape itself (the title's rename field: Escape cancels the rename). */
  ownsEscape: boolean;
}

/** Does the conversation panel's Escape (one layer of the panel, else the scene's top layer, else the panel) leave this key alone?
 *  A terminal keeps it wherever it is; a text field outside the panel (the dock browser's address, a dialog's field) handles it
 *  itself; inside the panel, a field passes it on (the panel's search, the persona's role close their layer) unless it owns it. */
export function escapeLeftToTarget(t: EscapeTarget): boolean {
  if (t.inTerminal) return true;
  if (!t.textField) return false;
  return !t.inPanel || t.ownsEscape;
}

/** Does the terminals' wall close on this Escape, read on the window on the way up (focus outside the wall: the page, a button that
 *  opened it)? Not with Shift (it leaves a terminal), not when a layer above used it, not when a text field has the keys. A terminal
 *  never gets here: its view stops every key it handles (terminal-view.ts). */
export function wallClosesOn(e: { shiftKey: boolean; defaultPrevented: boolean }, t: Pick<EscapeTarget, 'textField'>): boolean {
  return !e.shiftKey && !e.defaultPrevented && !t.textField;
}

/** What Escape does in the review panel (isolated frame), one level up at a time. */
export type ReviewEscape = 'deliverable' | 'selection' | 'file' | 'close';

/** `deliverableBack`: the deliverables' own step up (the file shown, then the list), true when it took one. */
export function reviewEscape(s: { tab: 'files' | 'checks' | 'pulls' | 'deliverables'; selected: boolean; fileOpen: boolean; deliverableBack(): boolean }): ReviewEscape {
  if (s.tab === 'deliverables') return s.deliverableBack() ? 'deliverable' : 'close';
  if (s.tab !== 'files') return 'close';
  if (s.selected) return 'selection';
  if (s.fileOpen) return 'file';
  return 'close';
}

/** Does the frame's own Escape listener tell the page (which closes the panel)? Not in the review: its view steps up one level at a
 *  time and tells the page only at the top. */
export const frameSendsEscape = (mode: 'journal' | 'review' | null): boolean => mode !== 'review';
