// Deliverables of a session, pure part: which preview a version gets, the table of a CSV, what can be opened, and the message that
// asks the agent for a change. Shared by the isolated frame (display) and the page (which builds the message from ITS copy of the
// data: the frame only says which deliverable, which version and what comment, it never supplies the path or the text).
import type { Deliverable, DeliverableVersion } from '../../../shared/protocol/protocol.d.ts';
import { cleanComment, fence } from './review-model.ts';
import { neutralize } from './safe.ts';

/** Rows, columns and characters per cell a CSV preview keeps. */
export const CSV_LIMITS = { rows: 200, cols: 30, cell: 300 } as const;

export const baseName = (p: string): string => p.slice(p.lastIndexOf('/') + 1);
export const dirName = (p: string): string => { const i = p.lastIndexOf('/'); return i < 0 ? '' : p.slice(0, i + 1); };

export const latest = (d: Pick<Deliverable, 'versions'>): DeliverableVersion => d.versions[d.versions.length - 1];

/** The only links an artifact may have (the engine's rule, checked again here): `https://claude.ai/artifact/<id>` or
 *  `https://claude.ai/code/artifact/<id>`, `<id>` 8 to 64 characters of `[A-Za-z0-9_-]`. */
export const isArtifactUrl = (url: string): boolean => /^https:\/\/claude\.ai\/(?:code\/)?artifact\/[A-Za-z0-9_-]{8,64}$/.test(url);

/** What a deliverable is called: the relative path of a file, the title of a Claude artifact (`untitled` when it gave none).
 *  Text from a transcript: the caller shows it as text. */
export const displayName = (d: Pick<Deliverable, 'path' | 'artifact'>, untitled: string): string =>
  d.path?.display ?? d.artifact?.title ?? untitled;

export interface CsvTable { rows: string[][]; rowsCut: boolean; colsCut: boolean }

/** A CSV as rows of cells (quotes, doubled quotes, line breaks inside quotes), bounded. Nothing is interpreted: cells are text. */
export function parseCsv(text: string, limits: { rows: number; cols: number; cell: number } = CSV_LIMITS): CsvTable {
  const eol = text.search(/\r?\n/);
  const head = eol < 0 ? text : text.slice(0, eol);
  const count = (c: string): number => head.split(c).length - 1;
  const delim = [';', '\t', ','].reduce((best, c) => (count(c) > count(best) ? c : best), ',');
  const rows: string[][] = [];
  let row: string[] = [], cell = '', quoted = false, rowsCut = false, colsCut = false;
  const endCell = (): void => {
    if (row.length < limits.cols) row.push(cell.length > limits.cell ? `${cell.slice(0, limits.cell)}…` : cell); else colsCut = true;
    cell = '';
  };
  const endRow = (): boolean => {
    endCell();
    if (row.length > 1 || row[0] !== '') rows.push(row);
    row = [];
    return rows.length >= limits.rows;
  };
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (quoted) {
      if (c === '"') { if (text[i + 1] === '"') { cell += '"'; i++; } else quoted = false; } else cell += c;
    } else if (c === '"' && cell === '') quoted = true;
    else if (c === delim) endCell();
    else if (c === '\n' || c === '\r') {
      if (c === '\r' && text[i + 1] === '\n') i++;
      if (endRow()) { rowsCut = text.slice(i + 1).trim() !== ''; return { rows, rowsCut, colsCut }; }
    } else cell += c;
  }
  if (cell !== '' || row.length > 0) endRow();
  return { rows, rowsCut, colsCut };
}

type PreviewMode = 'markdown' | 'text' | 'table' | 'source' | 'none';
export interface Preview {
  /** How the content is shown; `none` when there is nothing to show. */
  mode: PreviewMode;
  /** Why nothing is shown, when `mode` is `none`. */
  why: 'binary' | 'edit' | 'unknown' | 'budget' | null;
  /** The text is a cut of the version. */
  cut: boolean;
}

/** What the frame may show of a version: the text is in the engine's answer (full or cut), or it is not. */
export function previewOf(d: Pick<Deliverable, 'preview'>, v: Pick<DeliverableVersion, 'how' | 'content' | 'text'>): Preview {
  if (d.preview === 'none') return { mode: 'none', why: 'binary', cut: false };
  if (v.text !== null && (v.content === 'full' || v.content === 'cut')) return { mode: d.preview, why: null, cut: v.content === 'cut' };
  if (v.how === 'edit') return { mode: 'none', why: 'edit', cut: false };
  return { mode: 'none', why: v.content === 'budget' ? 'budget' : 'unknown', cut: false };
}

export interface OpenRights {
  /** "Show in Finder": the file is in the project folder on this Mac. */
  reveal: boolean;
  /** "Open": same, and a format that does not run code when opened; for an artifact, in the browser. */
  open: boolean;
  /** Why not, for the words next to the buttons. */
  why: 'outside' | 'unsafe' | 'link' | null;
}

/** What the buttons may offer. The engine decides again (and re-reads the transcript): this only says what to show. */
export function openRights(d: Pick<Deliverable, 'openable' | 'kind' | 'format'>): OpenRights {
  // An artifact has no file: it opens in the browser, from the link the engine finds again.
  if (d.kind === 'artifact') return { reveal: false, open: d.openable, why: d.openable ? null : 'link' };
  if (!d.openable) return { reveal: false, open: false, why: 'outside' };
  const unsafe = d.kind === 'web' || d.format === 'svg';
  return { reveal: true, open: !unsafe, why: unsafe ? 'unsafe' : null };
}

// ---- The message that asks the agent for a change --------------------------------------------------------------------

const oneLine = (s: string, n: number): string => neutralize(s).replace(/\s+/g, ' ').trim().slice(0, n);

/**
 * The request, in English (it is for the model): the relative path, the version (its rank, and whether it is the latest), when it
 * was written, the first line of that version when the transcript has it (a way to recognise it), then the person's words.
 * The path and the first line are text from a transcript: the path loses its backticks, the line sits in a fence that nothing
 * inside it can close.
 */
export function buildAskMessage(d: Deliverable, n: number, comment: string): string | null {
  const text = cleanComment(comment);
  const v = d.versions.find((x) => x.n === n);
  if (text === null || v === undefined) return null;
  const last = latest(d);
  // `n` counts the versions kept; older ones left out (`versionsOmitted`) come before the first.
  const rank = (x: DeliverableVersion): number => x.n + d.versionsOmitted;
  const when = new Date(v.at).toISOString().slice(0, 16).replace('T', ' ');
  const which = v.n === last.n
    ? `version ${rank(v)} of ${rank(last)}, the latest`
    : `version ${rank(v)} of ${rank(last)}, an OLDER version (the latest is version ${rank(last)}); apply the change to the latest unless I say otherwise`;
  const first = v.text === null ? null : oneLine(v.text.split('\n').find((l) => l.trim() !== '') ?? '', 120);
  const quoted = (s: string): string => `\`${s.replaceAll('`', "'")}\``;
  if (d.artifact !== null) {
    // The link passed the engine's strict check, and is checked again before it goes into a message; the title is one line.
    if (!isArtifactUrl(d.artifact.url)) return null;
    const title = d.artifact.title === null ? '' : ` ${quoted(oneLine(d.artifact.title, 200))}`;
    return [
      `Change request on the Claude artifact${title} at ${d.artifact.url}, ${which}, published in this conversation at ${when} UTC.`,
      '', `My request: ${text}`, '', 'Please update the artifact accordingly (publish a new version to the same link) and tell me what you changed.',
    ].join('\n');
  }
  const outside = d.path?.scope === 'project' ? '' : ' (outside the project)';
  const lines = [`Change request on the deliverable ${quoted(d.path?.display ?? '')}${outside}, ${which}, written in this conversation at ${when} UTC.`];
  if (first !== null && first !== '') {
    const f = fence(first);
    lines.push('', 'The first line of that version, to recognise it:', f, first, f);
  }
  lines.push('', `My request: ${text}`, '', 'Please update the file accordingly (write the new version to the same path) and tell me what you changed.');
  return lines.join('\n');
}

export interface FrameAsk { id: string; version: number; comment: string }

/** What the frame asked to send, checked against the page's own data. A frame that lies cannot choose the path or the text. */
export function prepareAsk(items: readonly Deliverable[], m: FrameAsk): string | null {
  if (typeof m.id !== 'string' || typeof m.comment !== 'string' || !Number.isInteger(m.version)) return null;
  const d = items.find((x) => x.id === m.id);
  return d === undefined ? null : buildAskMessage(d, m.version, m.comment);
}

/** The engine's own words for a refusal (`reason.text`, already in the language of the app), when a request error carries them. */
export function errorReason(e: unknown): string | null {
  try {
    const parsed = JSON.parse(e instanceof Error ? e.message : String(e)) as { reason?: { text?: unknown } | null };
    const text = parsed.reason?.text;
    return typeof text === 'string' && text !== '' ? neutralize(text).slice(0, 300) : null;
  } catch { return null; }
}

// ---- Comparing two versions ------------------------------------------------------------------------------------------

export type DiffRow = { kind: 'ctx' | 'add' | 'del'; text: string } | { kind: 'gap'; lines: number };

/** Lines compared at most: the table of a longest common subsequence grows as their product. */
export const DIFF_MAX_CELLS = 4_000_000;
const CONTEXT = 3;

/** The lines that changed from `a` to `b`, with 3 lines of context; long unchanged runs become a `gap`. Null when the two
 *  texts are too long to compare here (`DIFF_MAX_CELLS`). The texts are hostile: they are only split and compared. */
export function lineDiff(a: string, b: string): DiffRow[] | null {
  const x = a.split('\n'), y = b.split('\n');
  // The common start and end need no table.
  let head = 0;
  while (head < x.length && head < y.length && x[head] === y[head]) head++;
  let tail = 0;
  while (tail < x.length - head && tail < y.length - head && x[x.length - 1 - tail] === y[y.length - 1 - tail]) tail++;
  const xs = x.slice(head, x.length - tail), ys = y.slice(head, y.length - tail);
  if ((xs.length + 1) * (ys.length + 1) > DIFF_MAX_CELLS) return null;
  const w = ys.length + 1;
  const len = new Uint32Array((xs.length + 1) * w);
  for (let i = xs.length - 1; i >= 0; i--) {
    for (let j = ys.length - 1; j >= 0; j--) {
      len[i * w + j] = xs[i] === ys[j] ? len[(i + 1) * w + j + 1] + 1 : Math.max(len[(i + 1) * w + j], len[i * w + j + 1]);
    }
  }
  const all: { kind: 'ctx' | 'add' | 'del'; text: string }[] = x.slice(0, head).map((text) => ({ kind: 'ctx' as const, text }));
  let i = 0, j = 0;
  while (i < xs.length || j < ys.length) {
    if (i < xs.length && j < ys.length && xs[i] === ys[j]) { all.push({ kind: 'ctx', text: xs[i] }); i++; j++; }
    else if (j < ys.length && (i === xs.length || len[i * w + j + 1] >= len[(i + 1) * w + j])) { all.push({ kind: 'add', text: ys[j] }); j++; }
    else { all.push({ kind: 'del', text: xs[i] }); i++; }
  }
  for (const text of x.slice(x.length - tail)) all.push({ kind: 'ctx', text });
  // Keep the context near a change; count the rest.
  const near = all.map(() => false);
  all.forEach((r, k) => { if (r.kind !== 'ctx') for (let d = -CONTEXT; d <= CONTEXT; d++) if (all[k + d] !== undefined) near[k + d] = true; });
  const out: DiffRow[] = [];
  let skipped = 0;
  all.forEach((r, k) => {
    if (near[k]) { if (skipped > 0) { out.push({ kind: 'gap', lines: skipped }); skipped = 0; } out.push(r); }
    else skipped++;
  });
  if (skipped > 0) out.push({ kind: 'gap', lines: skipped });
  return out;
}

/** The version a version can be compared with: the one just before, when both texts are whole. */
export function comparable(d: Pick<Deliverable, 'versions'>, v: DeliverableVersion): DeliverableVersion | null {
  const prev = d.versions.filter((x) => x.n < v.n).at(-1);
  const whole = (x: DeliverableVersion | undefined): x is DeliverableVersion => x !== undefined && x.content === 'full' && x.text !== null;
  return whole(prev) && whole(v) ? prev : null;
}
