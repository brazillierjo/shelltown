import { describe, expect, it } from 'vitest';
import { analyzeBranches, branchStyle, isWriter } from './branches.ts';

type R = Parameters<typeof analyzeBranches>[0] extends Iterable<infer T> ? T : never;
const tool = (icon: string): R['currentTool'] => ({ toolId: 't', name: 'x', label: 'x', icon, mcpServer: null, startedAt: 1, summary: null, toolUseId: null, subagentId: null }) as R['currentTool'];
const row = (id: string, o: Partial<R> = {}): R => ({ id, projectId: 'p', roomId: 'r', branch: 'main', worktree: null, archived: false, state: 'idle', currentTool: null, ...o });

describe('branches', () => {
  it('colour and shape are stable per name', () => {
    expect(branchStyle('feat/a')).toEqual(branchStyle('feat/a'));
    const set = new Set(['main', 'feat/a', 'feat/b', 'fix/c', 'dev', 'release', 'x', 'y'].map((n) => branchStyle(n).color));
    expect(set.size).toBeGreaterThan(3);
  });
  it('only work, writing and command count as writing', () => {
    expect(isWriter(row('a', { state: 'working' }))).toBe(true);
    expect(isWriter(row('a', { state: 'tool', currentTool: tool('terminal') }))).toBe(true);
    expect(isWriter(row('a', { state: 'tool', currentTool: tool('file-edit') }))).toBe(true);
    expect(isWriter(row('a', { state: 'tool', currentTool: tool('file-read') }))).toBe(false);
    expect(isWriter(row('a', { state: 'idle' }))).toBe(false);
    expect(isWriter(row('a', { state: 'working', archived: true }))).toBe(false);
  });
  it('groups by project and branch, ignores sessions without a branch', () => {
    const m = analyzeBranches([row('a'), row('b'), row('c', { branch: 'dev' }), row('d', { projectId: 'q' }), row('e', { branch: null })]);
    expect(m.byId.get('a')?.group).toEqual(['a', 'b']);
    expect(m.byId.get('d')?.group).toEqual(['d']);
    expect(m.byId.has('e')).toBe(false);
    expect(m.groups.length).toBe(1);
  });
  it('alerts when two agents of the same worktree write', () => {
    const m = analyzeBranches([row('a', { state: 'working' }), row('b', { state: 'tool', currentTool: tool('file-write') }), row('c')]);
    expect(m.byId.get('a')?.conflict).toBe(true);
    expect(m.byId.get('b')?.conflict).toBe(true);
    expect(m.byId.get('c')?.conflict).toBe(false);
    expect(m.conflicts).toBe(1);
  });
  it('no alert for a single writer, nor for two distinct worktrees', () => {
    expect(analyzeBranches([row('a', { state: 'working' }), row('b', { state: 'idle' })]).conflicts).toBe(0);
    expect(analyzeBranches([row('a', { state: 'working', worktree: 'w1' }), row('b', { state: 'working', worktree: 'w2' })]).conflicts).toBe(0);
  });
});
