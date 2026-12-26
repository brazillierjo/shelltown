// The sidebar's list, without DOM so it can be tested: who waits for the person, pinned on top (the longest wait first), then every
// conversation room by room: the project rooms by name, then the Hot desks and the meeting's room (the dashboard's
// groups). A conversation keeps its place while its state changes (newest first), so a row never moves under the pointer; one
// waiting leaves its room for the pinned section until the wait ends. A counter pressed keeps its state's rows only.
import type { WorldModel } from '../core/client.ts';
import { groupRows, projectRows, type AgentRow, type Tone } from './dashboard-model.ts';

/** `unread`: it finished a turn since the person last looked at it. `waitSince`: when its wait began, for one waiting. */
export interface SideRow extends AgentRow { roomName: string; unread: boolean; waitSince: number | null }
interface SideGroup { roomId: string; kind: string; name: string; rows: SideRow[] }
export interface SideList { waiting: SideRow[]; groups: SideGroup[] }

type Model = Pick<WorldModel, 'rooms' | 'sessions' | 'projects'>;

export function sidebarList(model: Model, tone: Tone | null, unread: ReadonlySet<string>): SideList {
  const started = (id: string): number => model.sessions.get(id)?.startedAt ?? 0;
  const rooms = [
    ...projectRows(model).map((r) => ({ roomId: r.roomId, kind: 'project', name: r.name, agents: r.agents }))
      .sort((a, b) => a.name.localeCompare(b.name) || a.roomId.localeCompare(b.roomId)),
    ...groupRows(model),
  ];
  const waiting: SideRow[] = [];
  const groups: SideGroup[] = [];
  for (const g of rooms) {
    const rows: SideRow[] = [];
    for (const a of g.agents) {
      const waitSince = a.tone === 'wait' ? (model.sessions.get(a.id)?.waiting?.since ?? a.since) : null;
      const row: SideRow = { ...a, roomName: g.name, unread: unread.has(a.id), waitSince };
      if (a.tone === 'wait') { if (tone === null || tone === 'wait') waiting.push(row); }
      else if (tone === null || a.tone === tone) rows.push(row);
    }
    rows.sort((a, b) => started(b.id) - started(a.id) || a.id.localeCompare(b.id));
    if (rows.length > 0) groups.push({ roomId: g.roomId, kind: g.kind, name: g.name, rows });
  }
  waiting.sort((a, b) => (a.waitSince ?? 0) - (b.waitSince ?? 0) || a.id.localeCompare(b.id));
  return { waiting, groups };
}
