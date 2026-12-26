import { describe, expect, it } from 'vitest';
import type { Session } from '../../../shared/protocol/protocol.d.ts';
import { Glance } from './glance-model.ts';

type S = Pick<Session, 'id' | 'state' | 'stateSince' | 'waiting' | 'archived'>;
const at = (id: string, state: Session['state'], stateSince: number, waiting: Session['waiting'] = null): S => ({ id, state, stateSince, waiting, archived: false });
const wait = (since: number): Session['waiting'] => ({ kind: 'permission', permissionId: null, questionId: null, since, queued: 0 });
const map = (...l: S[]): Map<string, S> => new Map(l.map((s) => [s.id, s]));

describe('at a glance', () => {
  it('lists who waits, the longest wait first', () => {
    const g = new Glance();
    const a = at('a', 'waiting_permission', 20, wait(20)), b = at('b', 'waiting_answer', 10, wait(10));
    expect(g.rows(map(a, b, at('c', 'working', 5)))).toEqual([{ id: 'b', kind: 'wait', since: 10 }, { id: 'a', kind: 'wait', since: 20 }]);
    // A counter pressed: only its state's rows.
    expect(g.rows(map(a, b, at('c', 'working', 5)), 'wait')).toHaveLength(2);
    expect(g.rows(map(a, b, at('c', 'working', 5)), 'work')).toEqual([]);
    expect(g.rows(map(a, b, at('c', 'working', 5)), 'rest')).toEqual([]);
  });
  it('lists a turn that ends while the page watches, until the conversation is opened', () => {
    const g = new Glance();
    g.learn(at('a', 'working', 1), null);
    g.learn(at('a', 'idle', 50), null);
    expect(g.rows(map(at('a', 'idle', 50)))).toEqual([{ id: 'a', kind: 'done', since: 50 }]);
    g.seen('a');
    expect(g.rows(map(at('a', 'idle', 50)))).toEqual([]);
  });
  it('never lists an agent found at rest, nor one whose conversation is on screen', () => {
    const g = new Glance();
    g.learn(at('a', 'idle', 1), null);
    g.learn(at('b', 'working', 1), 'b');
    g.learn(at('b', 'idle', 9), 'b');
    expect(g.rows(map(at('a', 'idle', 1), at('b', 'idle', 9)))).toEqual([]);
  });
  it('drops a finished agent that starts again, or is archived', () => {
    const g = new Glance();
    g.learn(at('a', 'tool', 1), null);
    g.learn(at('a', 'break', 5), null);
    g.learn(at('a', 'working', 8), null);
    expect(g.rows(map(at('a', 'working', 8)))).toEqual([]);
    g.learn(at('b', 'waiting_answer', 1, wait(1)), null);
    g.learn(at('b', 'done', 3), null);
    g.learn({ ...at('b', 'done', 3), archived: true }, null);
    expect(g.rows(map(at('b', 'done', 3)))).toEqual([]);
  });
  it('the latest finished first, after those waiting', () => {
    const g = new Glance();
    for (const [id, end] of [['a', 10], ['b', 30]] as const) { g.learn(at(id, 'working', 0), null); g.learn(at(id, 'idle', end), null); }
    const rows = g.rows(map(at('a', 'idle', 10), at('b', 'idle', 30), at('c', 'waiting_permission', 40, wait(40))));
    expect(rows.map((r) => `${r.kind}:${r.id}`)).toEqual(['wait:c', 'done:b', 'done:a']);
  });
});
