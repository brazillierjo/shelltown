// Git branches of the floor: stable colour per branch, groups of agents on the same branch, alert when two agents write to it.
// Pure and tested by branches.test.ts. The engine never runs `git`: the branch and the worktree come from the protocol.
import type { Session } from '../core/client.ts';
import { familyOf } from './truth.ts';
import { hashString } from '../art/pixel.ts';
import { RAMPS } from '../pixel/palette.ts';

/** Eight pennant hues, steps of the master palette readable under every lighting: four midtones and four pale ends, never a state's own
 *  step (a pennant is a category) and none near the conflict vermilion it blinks to. The shape (point or swallowtail) doubles the colour. */
export const BRANCH_COLORS: readonly string[] = [RAMPS.stone[3], RAMPS.brass[3], RAMPS.jade[3], RAMPS.steel[3], RAMPS.brick[5], RAMPS.jade[5], RAMPS.steel[6], RAMPS.stone[5]];

/** FNV-1a hash: same name, same value, from one session and one launch to the next. */

export interface BranchStyle { color: string; swallow: boolean }
export function branchStyle(name: string): BranchStyle {
  const h = hashString(name);
  return { color: BRANCH_COLORS[h % BRANCH_COLORS.length], swallow: ((h >>> 8) & 1) === 1 };
}

/** Is it writing to the repository? It is working, or its active tool writes or runs a command. */
export function isWriter(s: Pick<Session, 'state' | 'currentTool' | 'archived'>): boolean {
  if (s.archived) return false;
  if (s.state === 'working') return true;
  return s.state === 'tool' && (s.currentTool === null || ['write', 'command'].includes(familyOf(s.currentTool.icon)));
}

export interface BranchInfo {
  branch: string;
  worktree: string | null;
  style: BranchStyle;
  /** Agents on the same branch in the same project, in identifier order (itself included). */
  group: string[];
  /** At least two agents of the same worktree are writing to this branch right now. */
  conflict: boolean;
}

export interface BranchMap {
  byId: Map<string, BranchInfo>;
  /** Groups of two or more agents, to draw the links. */
  groups: { key: string; branch: string; ids: string[]; conflict: boolean }[];
  conflicts: number;
}

type Row = Pick<Session, 'id' | 'projectId' | 'roomId' | 'branch' | 'worktree' | 'archived' | 'state' | 'currentTool'>;

/** Groups by project then by branch. Two worktrees of the same branch end up in the group, but only agents of the same worktree step on each other. */
export function analyzeBranches(sessions: Iterable<Row>): BranchMap {
  const buckets = new Map<string, Row[]>();
  for (const s of sessions) {
    if (s.archived || s.branch === null || s.branch === '') continue;
    const key = `${s.projectId ?? s.roomId}\u0000${s.branch}`;
    const b = buckets.get(key);
    if (b === undefined) buckets.set(key, [s]); else b.push(s);
  }
  const out: BranchMap = { byId: new Map(), groups: [], conflicts: 0 };
  for (const [key, rows] of buckets) {
    rows.sort((a, b) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0));
    const writers = new Map<string, number>();
    for (const r of rows) if (isWriter(r)) writers.set(r.worktree ?? '', (writers.get(r.worktree ?? '') ?? 0) + 1);
    const ids = rows.map((r) => r.id);
    const style = branchStyle(rows[0].branch as string);
    let any = false;
    for (const r of rows) {
      const conflict = isWriter(r) && (writers.get(r.worktree ?? '') ?? 0) >= 2;
      if (conflict) any = true;
      out.byId.set(r.id, { branch: r.branch as string, worktree: r.worktree, style, group: ids, conflict });
    }
    if (rows.length >= 2) out.groups.push({ key, branch: rows[0].branch as string, ids, conflict: any });
    if (any) out.conflicts++;
  }
  return out;
}
