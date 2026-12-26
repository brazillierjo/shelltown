import { describe, expect, it } from 'vitest';
import { CLAUDE_MODEL_IDS, claudeModelLabel, ownChoice } from './claude-models.ts';

describe('Claude Code models', () => {
  it('lists every version, not just the families (issue 114), Claude Code\'s own choice first', () => {
    expect(CLAUDE_MODEL_IDS[0]).toBe('');
    expect(CLAUDE_MODEL_IDS).toEqual(expect.arrayContaining(['opus', 'claude-opus-5-5', 'claude-sonnet-5-5', 'claude-haiku-4-5']));
    expect(new Set(CLAUDE_MODEL_IDS).size).toBe(CLAUDE_MODEL_IDS.length);
  });
  it('names a model for people, or as written when unknown', () => {
    expect(claudeModelLabel('opus[1m]')).toBe('Opus · 1M');
    expect(claudeModelLabel('claude-opus-9')).toBe('claude-opus-9');
  });
  it('names Claude Code\'s own choice after its settings, "default" only when they say nothing (issue 113)', () => {
    const from = (n: string): string => `${n} · settings`;
    expect(ownChoice('opus[1m]', claudeModelLabel, from, 'Default')).toBe('Opus · 1M · settings');
    expect(ownChoice(null, claudeModelLabel, from, 'Default')).toBe('Default');
  });
});
