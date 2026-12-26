// Diff: the lines of a DiffBlock, with line numbers (the changes panel draws them).
import type { DiffBlock } from '../../../shared/protocol/protocol.d.ts';
import { neutralize } from './safe.ts';

export interface DiffRow { kind: 'hunk' | 'add' | 'del' | 'ctx'; oldNo: number | null; newNo: number | null; text: string }

/** Flat lines of a diff, numbers computed from the hunk headers. */
export function diffRows(d: Pick<DiffBlock, 'hunks'>): DiffRow[] {
  const rows: DiffRow[] = [];
  for (const h of d.hunks) {
    rows.push({ kind: 'hunk', oldNo: null, newNo: null, text: `@@ -${h.oldStart},${h.oldLines} +${h.newStart},${h.newLines} @@` });
    let o = h.oldStart, n = h.newStart;
    for (const raw of h.lines) {
      const c = raw[0], text = neutralize(raw.slice(1));
      if (c === '+') rows.push({ kind: 'add', oldNo: null, newNo: n++, text });
      else if (c === '-') rows.push({ kind: 'del', oldNo: o++, newNo: null, text });
      else rows.push({ kind: 'ctx', oldNo: o++, newNo: n++, text: c === ' ' ? text : neutralize(raw) });
    }
  }
  return rows;
}
