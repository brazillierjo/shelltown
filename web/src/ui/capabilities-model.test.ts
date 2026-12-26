import fs from 'node:fs';
import { describe, expect, it } from 'vitest';
import type { CapabilityItem } from '../../../shared/protocol/protocol.d.ts';
import type { CapabilitiesGetResult } from './capabilities-model.ts';
import { countByState, filterItems, groupByKind, liveKey, needsAttention, orderedProviders, repoHeldBack, selectableProjects, statusText, statusTone } from './capabilities-model.ts';

const item = (over: Partial<CapabilityItem>): CapabilityItem => ({
  id: 'cap_1', provider: 'claude', kind: 'skill', name: 'ads', description: 'Run paid campaigns', scope: 'user', from: '.claude/skills/ads', state: 'available',
  status: null, transport: null, target: null, envNames: [], headerNames: [], ...over,
});

describe('filter and group', () => {
  const items = [
    item({ id: 'a', name: 'ads' }),
    item({ id: 'b', name: 'tracker', kind: 'mcp_server', state: 'needs_approval', from: '.mcp.json', target: 'https://tracker.example.com', description: null }),
    item({ id: 'c', name: 'standup', kind: 'command', state: 'loaded' }),
    item({ id: 'd', name: 'tools', kind: 'plugin', state: 'disabled' }),
  ];
  it('filters by state and by every search word, in name, description, origin and target', () => {
    expect(filterItems(items, 'all', '').length).toBe(4);
    expect(filterItems(items, 'needs_approval', '').map((i) => i.id)).toEqual(['b']);
    expect(filterItems(items, 'all', 'tracker.example').map((i) => i.id)).toEqual(['b']);
    expect(filterItems(items, 'all', 'paid campaigns').map((i) => i.id)).toEqual(['a', 'c', 'd']);
    expect(filterItems(items, 'all', 'paid  nothing')).toEqual([]);
    expect(filterItems(items, 'loaded', '.mcp.json')).toEqual([]);
  });
  it('groups skills, commands, connectors, plugins, in that order, without empty groups', () => {
    expect(groupByKind(items).map((g) => g.kind)).toEqual(['skill', 'command', 'mcp_server', 'plugin']);
    expect(groupByKind([items[0]]).map((g) => g.kind)).toEqual(['skill']);
    expect(groupByKind([])).toEqual([]);
  });
  it('counts per state and puts Claude before Codex', () => {
    expect(countByState(items)).toEqual({ loaded: 1, available: 1, not_loaded: 0, disabled: 1, needs_approval: 1 });
    expect(orderedProviders([{ provider: 'codex', status: 'ok', skipped: 0 }, { provider: 'claude', status: 'ok', skipped: 0 }]).map((p) => p.provider)).toEqual(['claude', 'codex']);
  });
});

describe('what the answer says', () => {
  it('names where the list comes from', () => {
    expect(liveKey({ known: true, reason: null })).toBe('capabilities.live.known');
    expect(liveKey({ known: false, reason: 'not_driven' })).toBe('capabilities.live.not_driven');
    expect(liveKey({ known: false, reason: 'unsupported' })).toBe('capabilities.live.unsupported');
    expect(liveKey({ known: false, reason: null })).toBe('capabilities.live.known');
  });
  it('translates known statuses and shows unknown ones as they came', () => {
    const tr = (k: string): string => `<${k}>`;
    expect(statusText('needs-auth', tr)).toBe('<capabilities.status.needs_auth>');
    expect(statusText('weird-state', tr)).toBe('weird-state');
    expect(statusTone('connected')).toBe('ok');
    expect(statusTone('failed')).toBe('warn');
    expect(statusTone('weird-state')).toBe('plain');
    expect(needsAttention(item({ state: 'loaded', status: 'failed' }))).toBe(true);
    expect(needsAttention(item({ state: 'loaded', status: 'connected' }))).toBe(false);
    expect(needsAttention(item({ state: 'available', status: null }))).toBe(false);
  });
  it('says when the repository is held back, and lists only projects with a folder', () => {
    const base = { projectId: null, sessionId: null, live: { known: false, reason: null }, providers: [], items: [], truncated: false, otherCommands: 0 };
    const repo = (state: string) => ({ ...base, repoState: { state, hooks: 0, mcpServers: 0, envKeys: 0, permissionRules: 0, reviewedAt: null } }) as unknown as CapabilitiesGetResult;
    expect(repoHeldBack(repo('unreviewed'))).toBe(true);
    expect(repoHeldBack(repo('changed'))).toBe(true);
    expect(repoHeldBack(repo('approved'))).toBe(false);
    expect(repoHeldBack({ ...base, repoState: null })).toBe(false);
    expect(selectableProjects([{ id: 'b', name: 'Zed', kind: 'git', listed: true }, { id: 'a', name: 'Atlas', kind: 'folder', listed: true }, { id: 'v', name: 'Cloud', kind: 'virtual' }], false).map((p) => p.id)).toEqual(['a', 'b']);
    // A folder that is not the person's (a temporary one, gone, all its conversations hidden) is not offered.
    expect(selectableProjects([{ id: 't', name: 'bench', kind: 'folder' }, { id: 'a', name: 'Atlas', kind: 'git', listed: true }], false).map((p) => p.id)).toEqual(['a']);
    // The demo's projects have no folder: they are listed while it runs, or the selector would be blank.
    expect(selectableProjects([{ id: 'v', name: 'Cloud', kind: 'virtual' }, { id: 'a', name: 'Atlas', kind: 'git', listed: true }], true).map((p) => p.id)).toEqual(['a', 'v']);
  });
});

describe('untrusted text', () => {
  it('the panel never uses an HTML sink: names and descriptions come from files', () => {
    for (const file of ['capabilities.ts', 'capabilities-model.ts']) {
      const src = fs.readFileSync(new URL(`./${file}`, import.meta.url), 'utf8');
      expect(src, file).not.toMatch(/innerHTML|outerHTML|insertAdjacentHTML|document\.write|DOMParser|createContextualFragment|\.srcdoc|href\s*[:=]|setAttribute\(\s*['"](href|src)['"]/);
    }
  });
});
