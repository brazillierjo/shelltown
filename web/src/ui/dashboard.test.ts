import { describe, expect, it } from 'vitest';
import type { Room, Session, WorldModel } from '../core/client.ts';
import { groupRows, projectRows, sessionsByRoom, shownSignature, toneOf } from './dashboard-model.ts';

const room = (id: string, name: string, kind = 'project'): Room => ({ id, floorId: 'f1', projectId: `p-${id}`, kind, name } as unknown as Room);
const ses = (id: string, roomId: string, state: string, o: Record<string, unknown> = {}): Session =>
  ({ id, roomId, state, waiting: null, archived: false, cost: null, branch: null, lastSignalAt: null, stateSince: 1000, title: id, subagents: [], ...o } as unknown as Session);
const model = (rooms: Room[], sessions: Session[]): Pick<WorldModel, 'rooms' | 'sessions' | 'projects'> => ({
  rooms: new Map(rooms.map((r) => [r.id, r])), sessions: new Map(sessions.map((s) => [s.id, s])),
  projects: new Map(rooms.map((r) => [r.projectId as string, { id: r.projectId, hint: `…/${r.name}`, lastActiveAt: 500, kind: r.name === 'delta' ? 'virtual' : 'git' } as never])),
});

describe('projectRows', () => {
  const ask = { waiting: { kind: 'permission' } };
  const m = model(
    [room('a', 'alpha'), room('b', 'beta'), room('c', 'commun', 'hotdesks'), room('d', 'delta')],
    [ses('1', 'a', 'working', { branch: 'main', cost: { usd: 0.5 }, lastSignalAt: 9000, subagents: [{ state: 'running' }, { state: 'done' }, { state: 'running' }] }), ses('2', 'a', 'tool', { branch: 'main', cost: { usd: 0.25 } }), ses('3', 'a', 'idle', { branch: 'feat/x' }),
      ses('4', 'b', 'waiting_permission', ask), ses('5', 'b', 'done', { branch: 'old' }), ses('6', 'b', 'working', { archived: true }), ses('7', 'c', 'working')],
  );
  const rows = projectRows(m);

  it('keeps only the project rooms, those with something waiting first', () => {
    expect(rows.map((r) => r.name)).toEqual(['beta', 'alpha', 'delta']);
  });
  it('counts like the counters at the top of the screen, without the archived ones', () => {
    const a = rows.find((r) => r.name === 'alpha')!, b = rows.find((r) => r.name === 'beta')!;
    expect([a.working, a.paused, a.waiting, a.other]).toEqual([2, 1, 0, 0]);
    expect([b.working, b.paused, b.waiting, b.other]).toEqual([0, 0, 1, 1]);
  });
  it('sums the known costs, and says "unknown" (null) when none is known', () => {
    expect(rows.find((r) => r.name === 'alpha')).toMatchObject({ costUsd: 0.75, costKnown: 2 });
    expect(rows.find((r) => r.name === 'beta')?.costUsd).toBeNull();
  });
  it('lists the branches of running agents, not those of finished ones', () => {
    expect(rows.find((r) => r.name === 'alpha')?.branches).toEqual([{ name: 'main', count: 2 }, { name: 'feat/x', count: 1 }]);
    expect(rows.find((r) => r.name === 'beta')?.branches).toEqual([]);
  });
  it('counts the assistants each agent has at work, not those that are over', () => {
    expect(rows.find((r) => r.name === 'alpha')?.agents.map((a) => [a.id, a.assistants])).toEqual([['1', 2], ['2', 0], ['3', 0]]);
  });
  it('takes the latest activity of the agents or the project, and keeps an empty room', () => {
    expect(rows.find((r) => r.name === 'alpha')?.lastActiveAt).toBe(9000);
    expect(rows.find((r) => r.name === 'delta')).toMatchObject({ lastActiveAt: 500, working: 0, agents: [] });
  });
  it('only offers to start a task in a project that has a folder', () => {
    expect(rows.map((r) => [r.name, r.canLaunch])).toEqual([['beta', true], ['alpha', true], ['delta', false]]);
  });
  it('orders the agents of a room: waiting, working, paused, rest', () => {
    expect(rows.find((r) => r.name === 'beta')?.agents.map((x) => x.id)).toEqual(['4', '5']);
    expect(rows.find((r) => r.name === 'alpha')?.agents.map((x) => x.id)).toEqual(['1', '2', '3']);
  });
  it('tells which counter each agent counts in, the one a counter lights in the panel', () => {
    expect(rows.flatMap((r) => r.agents.map((a) => [a.id, a.tone]))).toEqual([['4', 'wait'], ['5', null], ['1', 'work'], ['2', 'work'], ['3', 'rest']]);
    // Waiting is the counter's rule: a state that waits, with what it waits for; neither working nor at rest.
    expect(toneOf({ state: 'waiting_answer', waiting: null })).toBeNull();
    expect(toneOf({ state: 'idle', waiting: { kind: 'permission' } } as unknown as Session)).toBe('rest');
  });
});

describe('groupRows', () => {
  const m = model(
    [room('a', 'alpha'), room('d', 'Hot desks', 'hotdesks'), room('p', 'Break room', 'break'), room('t', 'Meeting room', 'meeting'), room('e', 'Empty', 'hotdesks')],
    [ses('1', 'a', 'working'), ses('2', 'd', 'idle', { stateSince: 3000 }), ses('3', 'd', 'waiting_permission', { waiting: { kind: 'permission' } }), ses('4', 'd', 'working'), ses('5', 'd', 'working', { archived: true }),
      ses('6', 'd', 'working'), ses('7', 't', 'tool')],
  );
  const groups = groupRows(m);

  it('lists the conversations no project card lists, one group per room that holds some, the hot desks first', () => {
    expect(groups.map((g) => [g.name, g.kind])).toEqual([['Hot desks', 'hotdesks'], ['Meeting room', 'meeting']]);
    // Every conversation on the floor is in the dashboard once: in a project card or in a group.
    const listed = [...projectRows(m).flatMap((r) => r.agents), ...groups.flatMap((g) => g.agents)].map((a) => a.id).sort();
    expect(listed).toEqual(['1', '2', '3', '4', '6', '7']);
  });
  it('orders a group like a card: waiting, working, at rest; never an archived one', () => {
    expect(groups[0].agents.map((a) => [a.id, a.tone])).toEqual([['3', 'wait'], ['4', 'work'], ['6', 'work'], ['2', 'rest']]);
  });
});

describe('shownSignature', () => {
  // The panel's words: a moment by its minute, a cost by its cents.
  const words = { ago: (at: number | null): string => (at === null ? 'never' : `${Math.floor(at / 60000)} min`), money: (usd: number): string => usd.toFixed(2) };
  const rooms = [room('a', 'alpha'), room('d', 'Hot desks', 'hotdesks')];
  const sign = (sessions: Session[], unfolded: string[] = []): string => {
    const m = model(rooms, sessions), byRoom = sessionsByRoom(m);
    return shownSignature(projectRows(m, byRoom), groupRows(m, byRoom), new Set(unfolded), words);
  };
  const base = (o: Record<string, unknown> = {}, lounge: Record<string, unknown> = {}): Session[] =>
    [ses('1', 'a', 'working', { cost: { usd: 1.25 }, lastSignalAt: 120_000, stateSince: 60_000, ...o }), ses('2', 'd', 'idle', { stateSince: 60_000, ...lounge })];

  it('does not move with what every event moves but nothing shows: a moment within its minute, a cost within its cent', () => {
    const was = sign(base(), ['a']);
    expect(sign(base({ lastSignalAt: 150_000 }), ['a'])).toBe(was);
    expect(sign(base({ stateSince: 90_000 }, { stateSince: 119_999 }), ['a'])).toBe(was);
    expect(sign(base({ cost: { usd: 1.2512 } }), ['a'])).toBe(was);
  });
  it('moves with what shows: the words of a moment or a cost, a state, a title, a branch, an assistant', () => {
    const was = sign(base(), ['a']);
    for (const o of [{ lastSignalAt: 180_000 }, { stateSince: 120_000 }, { cost: { usd: 1.26 } }, { cost: null }, { title: 'other' }, { branch: 'main' }, { subagents: [{ state: 'running' }] }])
      expect(sign(base(o), ['a'])).not.toBe(was);
    expect(sign([ses('1', 'a', 'idle', { cost: { usd: 1.25 }, lastSignalAt: 120_000, stateSince: 60_000 }), base()[1]], ['a'])).not.toBe(was);
    expect(sign(base({}, { stateSince: 120_000 }), ['a'])).not.toBe(was);
  });
  it('reads the agents of a card only when it is unfolded; a group always lists its own', () => {
    expect(sign(base({ title: 'other', stateSince: 120_000 }))).toBe(sign(base()));
    expect(sign(base(), ['a'])).not.toBe(sign(base()));
    expect(sign(base({}, { title: 'other' }))).not.toBe(sign(base()));
  });
  it('moves when a conversation comes or goes, and with the order of the rows', () => {
    expect(sign([...base(), ses('3', 'a', 'working')])).not.toBe(sign(base()));
    const two = [ses('1', 'd', 'working', { stateSince: 5 }), ses('2', 'd', 'working', { stateSince: 1 })];
    const swapped = [ses('1', 'd', 'working', { stateSince: 1 }), ses('2', 'd', 'working', { stateSince: 5 })];
    expect(sign(swapped)).not.toBe(sign(two));
  });
  it('shares one reading of the sessions between the cards and the groups', () => {
    const m = model(rooms, base()), byRoom = sessionsByRoom(m);
    expect(projectRows(m, byRoom)).toEqual(projectRows(m));
    expect(groupRows(m, byRoom)).toEqual(groupRows(m));
  });
});
