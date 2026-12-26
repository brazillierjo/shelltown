import { describe, expect, it } from 'vitest';
import type { Room, Session, WorldModel } from '../core/client.ts';
import { sidebarList } from './sidebar-model.ts';

const room = (id: string, name: string, kind = 'project'): Room => ({ id, floorId: 'f1', projectId: kind === 'project' ? `p-${id}` : null, kind, name } as unknown as Room);
const ses = (id: string, roomId: string, state: string, o: Record<string, unknown> = {}): Session =>
  ({ id, roomId, state, waiting: null, archived: false, cost: null, branch: null, lastSignalAt: null, stateSince: 1000, startedAt: 100, title: id, subagents: [], ...o } as unknown as Session);
const model = (rooms: Room[], sessions: Session[]): Pick<WorldModel, 'rooms' | 'sessions' | 'projects'> => ({
  rooms: new Map(rooms.map((r) => [r.id, r])), sessions: new Map(sessions.map((s) => [s.id, s])),
  projects: new Map(rooms.filter((r) => r.projectId !== null).map((r) => [r.projectId as string, { id: r.projectId, hint: null, lastActiveAt: 0, kind: 'git' } as never])),
});
const ids = (rows: { id: string }[]): string[] => rows.map((r) => r.id);

describe('sidebarList', () => {
  const m = model(
    [room('z', 'zeta'), room('a', 'alpha'), room('d', 'Hot desks', 'hotdesks'), room('e', 'empty')],
    [
      ses('1', 'a', 'working', { startedAt: 300 }),
      ses('2', 'a', 'idle', { startedAt: 500 }),
      ses('3', 'a', 'waiting_permission', { waiting: { kind: 'permission', since: 900 } }),
      ses('4', 'z', 'waiting_answer', { waiting: { kind: 'question', since: 400 } }),
      ses('5', 'z', 'error'),
      ses('6', 'd', 'working'),
      ses('7', 'a', 'working', { archived: true }),
    ],
  );

  it('pins those waiting on top, the longest wait first, out of their rooms', () => {
    const l = sidebarList(m, null, new Set());
    expect(ids(l.waiting)).toEqual(['4', '3']);
    expect(l.waiting.map((r) => [r.roomName, r.waitSince])).toEqual([['zeta', 400], ['alpha', 900]]);
    expect(l.groups.flatMap((g) => ids(g.rows))).not.toContain('3');
  });
  it('lists the project rooms by name, then the other rooms; never an empty room or an archived conversation', () => {
    const l = sidebarList(m, null, new Set());
    expect(l.groups.map((g) => [g.name, g.kind])).toEqual([['alpha', 'project'], ['zeta', 'project'], ['Hot desks', 'hotdesks']]);
    expect(l.groups.flatMap((g) => ids(g.rows))).not.toContain('7');
  });
  it('keeps a room\'s conversations in a stable order, the newest first, whatever their state', () => {
    expect(ids(sidebarList(m, null, new Set()).groups[0].rows)).toEqual(['2', '1']);
  });
  it('keeps a conversation in no counter (done, error) only while no counter is pressed', () => {
    expect(ids(sidebarList(m, null, new Set()).groups[1].rows)).toEqual(['5']);
    expect(sidebarList(m, 'rest', new Set()).groups.map((g) => g.name)).toEqual(['alpha']);
  });
  it('a counter pressed keeps its own state only', () => {
    expect(sidebarList(m, 'work', new Set()).groups.map((g) => [g.name, ids(g.rows)])).toEqual([['alpha', ['1']], ['Hot desks', ['6']]]);
    expect(sidebarList(m, 'work', new Set()).waiting).toEqual([]);
    const wait = sidebarList(m, 'wait', new Set());
    expect([ids(wait.waiting), wait.groups]).toEqual([['4', '3'], []]);
  });
  it('marks the conversations that finished a turn since the person looked', () => {
    const l = sidebarList(m, null, new Set(['2']));
    expect(l.groups[0].rows.map((r) => [r.id, r.unread])).toEqual([['2', true], ['1', false]]);
  });
});
