import { describe, expect, it } from 'vitest';
import type { Meeting } from '../../../shared/protocol/protocol.d.ts';
import { agentsParam, currentMeeting, nameOf, progress, rows, speaking, turnsParam } from './meeting-model.ts';

const meeting = (over: Partial<Meeting> = {}): Meeting => ({
  id: 'mtg_a', subject: 'Sujet', projectId: null, roomId: 'rom_reunion',
  participants: [{ sessionId: 'ses_1', name: 'Architecte' }, { sessionId: 'ses_2', name: 'Relecteur' }],
  state: 'running', reason: null, turnsUsed: 3, maxTurns: 12, speaker: 'ses_2', addressee: 'ses_1', summarizing: false,
  exchanges: [{ from: 'ses_1', to: 'ses_2', excerpt: 'Je propose A.', at: 1 }, { from: 'ses_2', to: null, excerpt: 'Résumé.', at: 2 }],
  summary: null, createdAt: 10, endedAt: null, ...over,
});

describe('meeting', () => {
  it('resolves the participants names and leaves an unknown one empty', () => {
    const m = meeting();
    expect(nameOf(m, 'ses_1')).toBe('Architecte');
    expect(nameOf(m, 'ses_x')).toBe('');
    expect(nameOf(m, null)).toBe('');
  });
  it('exchanges carry who speaks and to whom, and the summary goes to no one', () => {
    expect(rows(meeting())).toEqual([
      { from: 'Architecte', to: 'Relecteur', excerpt: 'Je propose A.', at: 1 },
      { from: 'Relecteur', to: null, excerpt: 'Résumé.', at: 2 },
    ]);
  });
  it("the speaker only exists while the meeting runs", () => {
    expect(speaking(meeting())).toEqual({ sessionId: 'ses_2', speaker: 'Relecteur', addressee: 'Architecte', summarizing: false });
    expect(speaking(meeting({ state: 'done', speaker: null, addressee: null }))).toBeNull();
    expect(speaking(meeting({ speaker: null }))).toBeNull();
    expect(speaking(meeting({ summarizing: true, addressee: null }))?.addressee).toBeNull();
  });
  it('the meeting shown is the running one, otherwise the most recent', () => {
    const old = meeting({ id: 'mtg_old', state: 'done', createdAt: 99 });
    const live = meeting({ id: 'mtg_live', createdAt: 5 });
    expect(currentMeeting([old, live])?.id).toBe('mtg_live');
    expect(currentMeeting([old, meeting({ id: 'mtg_new', state: 'stopped', createdAt: 120 })])?.id).toBe('mtg_new');
    expect(currentMeeting([])).toBeNull();
  });
  it('the gauge stays between 0 and 1', () => {
    expect(progress(meeting())).toBeCloseTo(0.25);
    expect(progress(meeting({ turnsUsed: 30 }))).toBe(1);
  });
  it('the form sends one role per agent, clamped, empty if nothing is entered', () => {
    expect(agentsParam([{ role: '  Architecte ', agent: 'claude' }, { role: '', agent: 'codex' }, { role: 'x'.repeat(100), agent: 'claude' }]))
      .toEqual([{ role: 'Architecte', agent: 'claude' }, { agent: 'codex' }, { role: 'x'.repeat(60), agent: 'claude' }]);
  });
  it('the entered cap is clamped between 1 and 24, 12 if it is not a number', () => {
    expect(turnsParam('8')).toBe(8);
    expect(turnsParam('30')).toBe(24);
    expect(turnsParam('0')).toBe(1);
    expect(turnsParam('-3')).toBe(1);
    for (const bad of ['abc', '', '  ']) expect(turnsParam(bad), bad).toBe(12);
    expect(turnsParam('7.9')).toBe(7);
  });
});
