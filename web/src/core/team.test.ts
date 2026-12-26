import { describe, expect, it, vi } from 'vitest';
import type { Subagent } from '../../../shared/protocol/protocol.d.ts';
import { assistantId, assistantTitle, parseAssistantId, teamOf } from './team.ts';
import { getLang, setLang, t, tn } from './i18n.ts';

const sub = (id: string, state: Subagent['state'], extra: Partial<Subagent> = {}): Subagent => ({
  id, type: 'general-purpose', description: null, state, background: false, startedAt: 1, endedAt: null, currentTool: null, appearanceSeed: 1, ...extra,
});

describe('an agent\'s team', () => {
  it('lists the running ones in protocol order', () => {
    const team = teamOf([1, 2, 3, 4, 5].map((n) => sub(`a${n}`, 'running')));
    expect(team.running.map((s) => s.id)).toEqual(['a1', 'a2', 'a3', 'a4', 'a5']);
    expect(team.total).toBe(5);
  });
  it('separates the running from the finished, most recent first', () => {
    const team = teamOf([sub('old', 'done', { endedAt: 10 }), sub('run', 'running'), sub('new', 'failed', { endedAt: 50 }), sub('mid', 'stopped', { endedAt: 30 })]);
    expect(team.running.map((s) => s.id)).toEqual(['run']);
    expect(team.recent.map((s) => s.id)).toEqual(['new', 'mid', 'old']);
  });
  it('without subagents: nothing to show', () => {
    expect(teamOf([]).total).toBe(0);
    expect(teamOf(undefined).running).toEqual([]);
  });
  it('a finished one is not running', () => {
    expect(teamOf([sub('d', 'done')]).running).toEqual([]);
  });
});

describe('assistant identifier', () => {
  it('round-trips, even if the subagent identifier contains ":"', () => {
    expect(parseAssistantId(assistantId('ses_1', 'agent:x'))).toEqual({ sessionId: 'ses_1', subagentId: 'agent:x' });
  });
  it('rejects what is not an assistant', () => {
    expect(parseAssistantId('ses_1')).toBeNull();
    expect(parseAssistantId('asst:ses_1')).toBeNull();
    expect(parseAssistantId('asst:ses_1:')).toBeNull();
  });
  it('summarises the type and the description, truncated', () => {
    expect(assistantTitle({ type: 'Explore', description: 'Chercher la configuration' })).toBe('Explore · Chercher la configuration');
    expect(assistantTitle({ type: null, description: 'x'.repeat(60) }, 10)).toBe(`${'x'.repeat(9)}…`);
    expect(assistantTitle({ type: 'Plan', description: null })).toBe('Plan');
  });
});

describe('vocabulary', () => {
  it('exists in French and English', () => {
    vi.stubGlobal('document', { documentElement: {} });
    const before = getLang();
    setLang('fr');
    expect(t('team.assistantOf').replace('{name}', 'Atlas')).toBe('Assistant de Atlas');
    expect(tn('team.lead', 2)).toBe('Chef d\'équipe · 2 assistants');
    setLang('en');
    expect(t('team.assistantOf').replace('{name}', 'Atlas')).toBe('Assistant to Atlas');
    expect(tn('team.lead', 2)).toBe('Team lead · 2 assistants');
    setLang(before);
    vi.unstubAllGlobals();
  });
});
