import { describe, expect, it } from 'vitest';
import type { Session } from '../../../shared/protocol/protocol.d.ts';
import { archivePlan, archiveRefusal } from './archive-model.ts';

const cap = (allowed: boolean, modes: string[] = []) => ({ allowed, modes, reason: allowed ? null : { code: 'x', text: 'x' } });
const session = (over: Record<string, unknown> = {}, canStop = cap(false)): Session => ({
  id: 's1', source: 'claude-spawned', stateSource: 'hook', archived: false, processAlive: null, capabilities: { canStop }, ...over,
}) as unknown as Session;

describe('archiving a conversation', () => {
  it('archives at once when no process runs', () => {
    expect(archivePlan(session())).toBe('archive');
    expect(archivePlan(session({ processAlive: false }))).toBe('archive');
  });
  it('stops a CLI it hosts first', () => {
    expect(archivePlan(session({ processAlive: true }, cap(true, ['interrupt', 'terminate'])))).toBe('stopFirst');
  });
  it('never stops a demo session: the engine plays it', () => {
    expect(archivePlan(session({ processAlive: true, stateSource: 'simulation' }, cap(true, ['simulated'])))).toBe('archive');
  });
  it('is not offered while another application holds the process, nor when already archived', () => {
    expect(archivePlan(session({ processAlive: true }, cap(false)))).toBeNull();
    expect(archivePlan(session({ processAlive: true }, cap(true, ['interrupt'])))).toBeNull();
    expect(archivePlan(session({ archived: true }))).toBeNull();
  });
  it('says why the engine refused', () => {
    expect(archiveRefusal('session_active', session())).toBe('archive.err_running');
    expect(archiveRefusal('session_active', session({ stateSource: 'simulation' }))).toBe('archive.err_demo');
    expect(archiveRefusal('not_found', session())).toBe('archive.err');
  });
});
