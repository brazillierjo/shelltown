// Review of a session, pure part: the rows of a file's combined change, the selection of lines, and the message that asks the
// agent for a targeted fix. Shared by the isolated frame (display) and the page (which builds the message from ITS copy of the
// data: the frame only says which lines and what comment, it never supplies the excerpt).
import type { ChangedFile, CheckRun, ReviewHunk } from '../../../shared/protocol/protocol.d.ts';
import { diffRows } from './diff.ts';

export const MAX_COMMENT_CHARS = 4000;
export const MAX_EXCERPT_LINES = 40;
const MAX_EXCERPT_CHARS = 4000;

export interface ReviewRow {
  /** `edit`: header of one tool call's piece; the others are lines. */
  kind: 'edit' | 'add' | 'del' | 'ctx';
  /** Index of the hunk in `file.hunks`. */
  hunk: number;
  /** Index among the lines of the hunk (selectable rows); -1 for the header. */
  index: number;
  oldNo: number | null;
  newNo: number | null;
  /** The line without its prefix, neutralised by `diffRows`. */
  text: string;
}

/** Rows of every piece of a file, in the order of the calls. Only lines are selectable. */
export function fileRows(file: Pick<ChangedFile, 'hunks'>): ReviewRow[] {
  const out: ReviewRow[] = [];
  file.hunks.forEach((h, hunk) => {
    out.push({ kind: 'edit', hunk, index: -1, oldNo: null, newNo: null, text: '' });
    diffRows({ hunks: [h] }).slice(1).forEach((r, index) => {
      out.push({ kind: r.kind === 'hunk' ? 'ctx' : r.kind, hunk, index, oldNo: r.oldNo, newNo: r.newNo, text: r.text });
    });
  });
  return out;
}

export interface LineSelection { hunk: number; from: number; to: number }

/** A selection normalised and kept inside the hunk, or null when it points at nothing. */
export function clampSelection(file: Pick<ChangedFile, 'hunks'>, sel: LineSelection): LineSelection | null {
  const h = file.hunks[sel.hunk];
  if (h === undefined || h.lines.length === 0) return null;
  const a = Math.max(0, Math.min(sel.from, sel.to)), b = Math.min(h.lines.length - 1, Math.max(sel.from, sel.to));
  return a > b ? null : { hunk: sel.hunk, from: a, to: b };
}

export interface Excerpt {
  /** Prefixed lines (space, `+`, `-`), as in the diff. */
  lines: string[];
  /** Lines of the file after the change (context and added lines), when the piece has file positions. */
  range: { from: number; to: number; side: 'after' | 'before' } | null;
  /** The excerpt was cut to the bounds. */
  cut: boolean;
}

/** The lines selected, from the data (never from the frame), and where they are in the file when that is known. */
export function excerptOf(file: Pick<ChangedFile, 'hunks'>, sel: LineSelection): Excerpt | null {
  const s = clampSelection(file, sel);
  if (s === null) return null;
  const hunk: ReviewHunk = file.hunks[s.hunk];
  const rows = fileRows({ hunks: [hunk] }).filter((r) => r.index >= s.from && r.index <= s.to);
  let lines = rows.map((r) => `${r.kind === 'add' ? '+' : r.kind === 'del' ? '-' : ' '}${r.text}`);
  let cut = false;
  if (lines.length > MAX_EXCERPT_LINES) { lines = lines.slice(0, MAX_EXCERPT_LINES); cut = true; }
  let chars = 0;
  const kept: string[] = [];
  for (const l of lines) {
    if (chars + l.length > MAX_EXCERPT_CHARS) { cut = true; break; }
    kept.push(l); chars += l.length + 1;
  }
  let range: Excerpt['range'] = null;
  if (hunk.positioned) {
    const after = rows.map((r) => r.newNo).filter((n): n is number => n !== null);
    const before = rows.map((r) => r.oldNo).filter((n): n is number => n !== null);
    if (after.length > 0) range = { from: Math.min(...after), to: Math.max(...after), side: 'after' };
    else if (before.length > 0) range = { from: Math.min(...before), to: Math.max(...before), side: 'before' };
  }
  return { lines: kept, range, cut };
}

/** A fence longer than any run of backticks inside: the excerpt cannot close it and write instructions outside it. */
export function fence(text: string): string {
  let longest = 2;
  for (const m of text.matchAll(/`+/g)) longest = Math.max(longest, m[0].length);
  return '`'.repeat(longest + 1);
}

export interface FixRequest { file: ChangedFile; selection: LineSelection; comment: string }

/** The comment, trimmed and bounded; null when there is nothing to send. */
export function cleanComment(raw: string): string | null {
  const t = raw.replace(/\r\n?/g, '\n').trim();
  return t === '' ? null : t.slice(0, MAX_COMMENT_CHARS);
}

/**
 * The message that asks the agent for a targeted fix: relative path, line range, excerpt, comment. English: it is for the model.
 * The path is the one the engine gave (relative); an edit without file positions says so instead of inventing line numbers.
 */
export function buildFixMessage(req: FixRequest): string | null {
  const comment = cleanComment(req.comment);
  const ex = excerptOf(req.file, req.selection);
  if (comment === null || ex === null) return null;
  const hunk = req.file.hunks[req.selection.hunk];
  const where = ex.range !== null
    ? `lines ${ex.range.from}${ex.range.to !== ex.range.from ? `-${ex.range.to}` : ''} (${ex.range.side === 'after' ? 'in the file after the change' : 'before the change, these lines were removed'})`
    : `edit ${hunk.edit} of this file (the line numbers of this edit are not known)`;
  const outside = req.file.path.scope === 'project' ? '' : ' (outside the project)';
  const body = ex.lines.join('\n');
  const f = fence(body);
  return [
    `Review comment on \`${req.file.path.display.replaceAll('`', "'")}\`${outside}, ${where}.`,
    '',
    `${f}diff`,
    body + (ex.cut ? '\n… (excerpt cut)' : ''),
    f,
    '',
    `My comment: ${comment}`,
    '',
    'Please make a targeted fix for this comment only, then tell me what you changed.',
  ].join('\n');
}

export interface FrameSend { path: string; hunk: number; from: number; to: number; comment: string }

/**
 * What the frame asked to send, checked against the page's own data: the file must still exist, the lines must be in it, the
 * comment must say something. A frame that lies about the excerpt cannot: it never supplies one.
 */
export function prepareFix(files: readonly ChangedFile[], m: FrameSend): string | null {
  if (typeof m.path !== 'string' || typeof m.comment !== 'string' || ![m.hunk, m.from, m.to].every((n) => Number.isInteger(n))) return null;
  const file = files.find((f) => f.path.display === m.path);
  if (file === undefined) return null;
  const selection = clampSelection(file, { hunk: m.hunk, from: m.from, to: m.to });
  return selection === null ? null : buildFixMessage({ file, selection, comment: m.comment });
}

// ---- Checks ----------------------------------------------------------------------------------------------------------

export interface CheckTotals { passed: number; failed: number; other: number }

export function checkTotals(checks: readonly CheckRun[]): CheckTotals {
  const t: CheckTotals = { passed: 0, failed: 0, other: 0 };
  for (const c of checks) {
    if (c.outcome === 'passed') t.passed++;
    else if (c.outcome === 'failed') t.failed++;
    else t.other++;
  }
  return t;
}

/** Totals of a whole review, for the header. */
export function changeTotals(files: readonly ChangedFile[]): { added: number; removed: number } {
  let added = 0, removed = 0;
  for (const f of files) { added += f.added; removed += f.removed; }
  return { added, removed };
}

export type LineKey = 'ArrowDown' | 'ArrowUp' | 'Home' | 'End';
interface LinePos { hunk: number; index: number }

/** Where the keyboard goes in the lines of a file: the next line for Up/Down/Home/End, null when the move is refused (Shift
 *  would leave the piece of the selection's start, or there is no line). From no line, the first line. */
export function nextLine(file: Pick<ChangedFile, 'hunks'>, cursor: LinePos | null, key: LineKey, extend: boolean, anchor: LinePos | null): LinePos | null {
  const lines = fileRows(file).filter((r) => r.kind !== 'edit');
  if (lines.length === 0) return null;
  const at = cursor === null ? -1 : lines.findIndex((r) => r.hunk === cursor.hunk && r.index === cursor.index);
  const next = key === 'Home' ? 0 : key === 'End' ? lines.length - 1 : at < 0 ? 0 : key === 'ArrowDown' ? Math.min(lines.length - 1, at + 1) : Math.max(0, at - 1);
  const target = lines[next];
  if (extend && anchor !== null && target.hunk !== anchor.hunk) return null;
  return { hunk: target.hunk, index: target.index };
}
