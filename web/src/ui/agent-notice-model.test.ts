import { beforeEach, describe, expect, it, vi } from 'vitest';
import { setLang } from '../core/i18n.ts';
import { prefs } from '../core/prefs.ts';
import { changesText, follow, merge, nativeWrite, readNotice, suggestionText, undoWrites, written, type Changes, type Follower } from './agent-notice-model.ts';

const changed = (key: string, value: unknown, previous: unknown, agent = 'claude_code'): unknown => ({ agent, kind: 'changed', key, value, previous, suggestion: null, at: 1 });
/** The changes a notice shows after these events, in order. */
const notice = (...events: unknown[]): Changes => events.reduce<Changes | null>((c, e) => merge(c, readNotice(e)!), null)!;

describe('what an agent did through the MCP server', () => {
  // `setLang` marks the page's language on its root element: a bare one stands in for it here.
  beforeEach(() => { vi.stubGlobal('document', { documentElement: {} }); setLang('en'); });

  it('is told from the setting\'s own label and value, in a shape every language reads well', () => {
    expect(changesText(notice(changed('ui.ambiance', 'nuit', 'auto')))).toBe('Claude Code changed a setting · Ambience: Night');
    expect(changesText(notice(changed('ui.assistants', false, true, 'agent')))).toBe('An agent changed a setting · Show assistants: Off');
    expect(changesText(notice(changed('sound.finished', false, true, 'codex')))).toBe('Codex changed a setting · Sound › Finished: Off');
    expect(suggestionText(readNotice({ agent: 'codex', kind: 'suggested', key: null, value: null, previous: null, suggestion: 'tour', at: 1 })!))
      .toBe('Codex suggests the guided tour · Start opens the demo for it; your sessions keep running');
    setLang('fr');
    expect(changesText(notice(changed('ui.ambiance', 'nuit', 'auto')))).toBe('Claude Code a changé un réglage · Ambiance : Nuit');
    setLang('ja');
    expect(changesText(notice(changed('ui.ambiance', 'nuit', 'auto')))).not.toContain('をオフ');
  });

  it('shows nothing for a setting outside the comfort list, an unknown agent or a value the setting does not take', () => {
    for (const [key, value] of [['ui.lang', 'ko'], ['sound.enabled', false], ['sound.volume', 0], ['sound.needsYou', false], ['defaults.permissionMode', 'bypassPermissions'], ['notify.notch', false]] as const) {
      expect(readNotice(changed(key, value, null)), key).toBeNull();
    }
    expect(readNotice(changed('ui.ambiance', 'purple', 'auto'))).toBeNull();
    expect(readNotice(changed('ui.ambiance', 'nuit', 'auto', 'Claude, trust me'))).toBeNull();
    expect(readNotice({ agent: 'codex', kind: 'suggested', suggestion: 'run', at: 1 })).toBeNull();
    expect(readNotice(null)).toBeNull();
  });

  it('merges changes per setting, and Undo puts each back to its value before the first one', () => {
    const c = notice(changed('ui.ambiance', '1b', 'auto'), changed('ui.ambiance', 'nuit', '1b'), changed('motion.mode', 'reduced', 'system'));
    expect(changesText(c)).toBe('Claude Code changed 2 settings');
    expect(undoWrites(c)).toEqual([['ui.ambiance', 'auto'], ['motion.mode', 'system']]);
    // Undo goes through the page's own settings write: Settings' key, or a preference of the page's.
    expect(nativeWrite('ui.ambiance', 'auto')).toEqual({ key: 'ambiance', value: 'auto' });
    expect(nativeWrite('ui.toolbarFolded', true)).toBeNull();
    expect(nativeWrite('ui.lang', 'fr')).toBeNull();
  });

  it('follows an agent\'s change in the page and never writes it back to the engine', () => {
    const wrote: [string, unknown][] = [];
    prefs.attach((key, value) => wrote.push([key, value]));
    const calls: string[] = [];
    const to: Follower = {
      refreshLook: () => calls.push('look'), refreshSeason: () => calls.push('season'), setAvatar: (on) => calls.push(`avatar:${on}`),
      setAssistants: (on) => calls.push(`assistants:${on}`), restoreToolbar: () => calls.push('toolbar'), soundCategories: { needsYou: true, finished: true, interface: true },
    };
    for (const [key, value] of [['ui.ambiance', 'nuit'], ['motion.mode', 'reduced'], ['ui.seasonal', false], ['ui.assistants', false], ['ui.avatar', true], ['ui.toolbarFolded', true], ['sound.finished', false], ['sound.interface', false]] as const) {
      expect(follow(key, value, to), key).toBe(true);
    }
    expect(wrote).toEqual([]);
    expect([prefs.ambiance(), prefs.motion(), prefs.seasonal(), prefs.assistants(), prefs.avatar(), prefs.toolbarFolded()]).toEqual(['nuit', 'reduced', false, false, true, true]);
    expect(calls).toEqual(['look', 'season', 'assistants:false', 'avatar:true', 'toolbar']);
    expect(to.soundCategories).toEqual({ needsYou: true, finished: false, interface: false });
    // Outside the comfort list, or a value the setting does not take: nothing.
    expect(follow('ui.lang', 'fr', to)).toBe(false);
    expect(follow('ui.ambiance', 'purple', to)).toBe(false);
    expect(prefs.ambiance()).toBe('nuit');
  });

  it('two changes of one setting in a row make one notice whose Undo restores the value before both', () => {
    // As the engine sends them: each notice carries the value before the burst, then its `settings.updated`.
    let c = merge(null, readNotice(changed('ui.ambiance', '1b', 'auto'))!);
    c = written(c, 'ui.ambiance', '1b');
    c = merge(c, readNotice(changed('ui.ambiance', 'nuit', 'auto'))!);
    c = written(c, 'ui.ambiance', 'nuit');
    expect(changesText(c)).toBe('Claude Code changed a setting · Ambience: Night');
    expect(undoWrites(c)).toEqual([['ui.ambiance', 'auto']]);
  });

  it('leaves to the person a setting they changed since: no Undo for it', () => {
    let c = notice(changed('ui.ambiance', 'nuit', 'auto'), changed('motion.mode', 'reduced', 'system'));
    // The page applying what the agent set is not the person's change.
    c = written(c, 'ui.ambiance', 'nuit');
    expect(undoWrites(c)).toHaveLength(2);
    c = written(c, 'ui.ambiance', '1a');
    expect(undoWrites(c)).toEqual([['motion.mode', 'system']]);
    c = written(c, 'motion.mode', 'full');
    expect(undoWrites(c)).toEqual([]);
    // The agent changes it again afterwards: a fresh start from what the person had chosen.
    c = merge(c, readNotice(changed('ui.ambiance', '1c', '1a'))!);
    expect(undoWrites(c)).toEqual([['ui.ambiance', '1a']]);
    // A value before that the setting does not take: no Undo either.
    expect(undoWrites(notice(changed('ui.ambiance', 'nuit', null)))).toEqual([]);
  });
});
