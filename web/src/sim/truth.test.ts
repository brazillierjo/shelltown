import { describe, expect, it } from 'vitest';
import { idleDelayMs, intentOf } from './truth.ts';

const base = { state: 'working', stateSince: 0, currentTool: null, waiting: null, archived: false, appearanceSeed: 5 } as const;
type In = Parameters<typeof intentOf>[0];
const s = (o: Partial<In>): In => ({ ...base, ...o });
const tool = { toolId: 't', name: 'Bash', label: 'Terminal', icon: 'terminal', mcpServer: null, startedAt: 1, summary: null, toolUseId: null, subagentId: null } as const;

describe('truth rule', () => {
  it('types when the model works', () => expect(intentOf(s({}), 1000).kind).toBe('type'));
  it('shows the tool and its family', () => {
    const i = intentOf(s({ state: 'tool', currentTool: tool }), 1000);
    expect(i.kind === 'tool' && i.family).toBe('command');
  });
  it('waiting overrides everything, even an active tool', () => {
    const i = intentOf(s({ state: 'tool', currentTool: tool, waiting: { kind: 'permission', permissionId: 'p', questionId: null, since: 5, queued: 0 } }), 1000);
    expect(i.kind).toBe('wait');
  });
  it('also waits without a waiting object if the state says so', () => expect(intentOf(s({ state: 'waiting_answer' }), 0).kind).toBe('wait'));
  it('stays at its desk before 45 s of inactivity', () => expect(intentOf(s({ state: 'idle', stateSince: 0 }), 44000).kind).toBe('sit'));
  it('goes on break after its delay', () => expect(intentOf(s({ state: 'idle', stateSince: 0 }), idleDelayMs(5) + 1).kind).toBe('pause'));
  it('the delay is between 45 and 90 s', () => {
    for (let k = 0; k < 50; k++) { const d = idleDelayMs(k * 7919); expect(d).toBeGreaterThanOrEqual(45000); expect(d).toBeLessThan(90000); }
  });
  it('celebrates then sits back down', () => {
    expect(intentOf(s({ state: 'done', stateSince: 1000 }), 1500).kind).toBe('celebrate');
    expect(intentOf(s({ state: 'done', stateSince: 1000 }), 6000).kind).toBe('sit');
  });
  it('error: scratches its head', () => expect(intentOf(s({ state: 'error' }), 0).kind).toBe('error'));
  it('archived or stopped: tidies up and leaves', () => {
    expect(intentOf(s({ state: 'stopped' }), 0).kind).toBe('leave');
    expect(intentOf(s({ archived: true }), 0).kind).toBe('leave');
  });
  it('never invents activity: unknown stays unknown', () => expect(intentOf(s({ state: 'unknown' }), 999999).kind).toBe('unknown'));
});
