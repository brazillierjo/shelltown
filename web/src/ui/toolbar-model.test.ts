import { describe, expect, it } from 'vitest';
import type { Session } from '../core/client.ts';
import { GRACE_MS, compact, liveTools, prettyTool, visibleTools } from './toolbar-model.ts';

const ses = (id: string, toolId: string | null): Session => ({ id, currentTool: toolId === null ? null : { toolId } } as unknown as Session);

describe('liveTools', () => {
  it('groups sessions by tool in use', () => {
    const m = liveTools([ses('a', 'bash'), ses('b', 'bash'), ses('c', null), ses('d', 'read')]);
    expect([...m.keys()]).toEqual(['bash', 'read']);
    expect(m.get('bash')?.map((s) => s.id)).toEqual(['a', 'b']);
  });
});

describe('prettyTool', () => {
  it('strips the technical MCP prefixes and keeps the full name', () => {
    expect(prettyTool({ name: 'mcp__ccd_turn__update_plan', label: 'ccd_turn update_plan', mcpServer: 'ccd_turn' })).toEqual({ server: 'ccd turn', action: 'update plan', full: 'mcp__ccd_turn__update_plan' });
    expect(prettyTool({ name: 'mcp__claude-in-chrome__navigate', label: 'x', mcpServer: 'claude-in-chrome' }).server).toBe('claude in chrome');
    expect(prettyTool({ name: 'mcp__plugin_data_hex__run', label: 'x', mcpServer: 'plugin_data_hex' }).server).toBe('hex');
  });
  it('leaves built-in tools as they are', () => {
    expect(prettyTool({ name: 'Bash', label: 'Terminal', mcpServer: null })).toEqual({ server: null, action: 'Terminal', full: 'Bash' });
  });
});

describe('visibleTools', () => {
  const live = new Map([['a', [ses('1', 'a')]], ['c', [ses('2', 'c'), ses('3', 'c')]]]);
  it('only shows the tools in use and those that just finished', () => {
    const last = new Map([['b', 1000]]);
    expect(visibleTools(['a', 'b', 'c', 'd'], live, last, 1000 + GRACE_MS - 1, 9).shown).toEqual(['a', 'b', 'c']);
    expect(visibleTools(['a', 'b', 'c', 'd'], live, last, 1000 + GRACE_MS, 9).shown).toEqual(['a', 'c']);
  });
  it('keeps the most shared tools when space runs out, in order of arrival', () => {
    const r = visibleTools(['a', 'c'], live, new Map(), 0, 1);
    expect(r).toEqual({ shown: ['c'], hidden: 1 });
  });
  it('is calm with no tool', () => {
    expect(visibleTools(['a'], new Map(), new Map(), 0, 9)).toEqual({ shown: [], hidden: 0 });
  });
});

describe('compact', () => {
  it('says a count in a few characters: as it is under a thousand, one decimal under ten thousand, whole thousands above', () => {
    expect(compact(0)).toBe('0');
    expect(compact(999)).toBe('999');
    expect(compact(1000)).toBe('1k');
    expect(compact(1250)).toBe('1.3k');
    expect(compact(9999)).toBe('10k');
    expect(compact(10000)).toBe('10k');
    expect(compact(123456)).toBe('123k');
  });
});
