import { describe, expect, it } from 'vitest';
import { codexPair, codexPreset, isPermissive, startMode } from './modes-model.ts';

describe('the mode a new conversation starts in', () => {
  it('names Codex\'s presets from their approval and sandbox, any other pair custom', () => {
    expect(codexPreset('on-request', 'read-only')).toBe('read-only');
    expect(codexPreset('on-request', 'workspace-write')).toBe('workspace');
    expect(codexPreset('never', 'danger-full-access')).toBe('full-access');
    expect(codexPreset('never', 'workspace-write')).toBe('custom');
    expect(codexPreset(undefined, undefined)).toBe('custom');
    expect(codexPair('full-access')).toEqual({ approval: 'never', sandbox: 'danger-full-access' });
  });
  it('calls permissive what the notch must confirm', () => {
    expect(['manual', 'plan'].map((m) => isPermissive('claude', m))).toEqual([false, false]);
    expect(['acceptEdits', 'auto', 'bypassPermissions'].map((m) => isPermissive('claude', m))).toEqual([true, true, true]);
    expect(['read-only', 'workspace', 'full-access'].map((m) => isPermissive('codex', m))).toEqual([false, false, true]);
  });
  it('preselects the default, except a permissive one in a repository not approved yet, and says so', () => {
    expect(startMode('claude', 'bypassPermissions', 'approved')).toEqual({ mode: 'bypassPermissions', held: false });
    expect(startMode('claude', 'bypassPermissions', 'not_applicable')).toEqual({ mode: 'bypassPermissions', held: false });
    expect(startMode('claude', 'bypassPermissions', 'unreviewed')).toEqual({ mode: 'manual', held: true });
    expect(startMode('claude', 'plan', 'changed')).toEqual({ mode: 'plan', held: false });
    expect(startMode('codex', 'full-access', 'changed')).toEqual({ mode: 'workspace', held: true });
    expect(startMode('codex', 'custom', 'approved')).toEqual({ mode: 'workspace', held: false });
    expect(startMode('claude', 'auto', null)).toEqual({ mode: 'auto', held: false });
  });
  it('keeps Claude Code\'s Auto default in a repository not approved yet, and only that one', () => {
    expect(startMode('claude', 'auto', 'unreviewed')).toEqual({ mode: 'auto', held: false });
    expect(startMode('claude', 'auto', 'changed')).toEqual({ mode: 'auto', held: false });
    expect(startMode('claude', 'acceptEdits', 'unreviewed')).toEqual({ mode: 'manual', held: true });
  });
});
