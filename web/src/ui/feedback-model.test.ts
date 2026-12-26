import { describe, expect, it } from 'vitest';
import { backErrorKey, chosenIds, defaultSelection, handBackMode, handBackParams, openItems, placeOf, type Feedback, type Item } from './feedback-model.ts';

const item = (id: string, state: Item['state'], over: Partial<Item> = {}): Item => ({ id, text: `point ${id}`, origin: 'reply', file: null, lines: null, state, ...over });
const items = [item('a', 'open'), item('b', 'sent'), item('c', 'open'), item('d', 'resolved')];

describe('feedback model', () => {
  it('lists the open points', () => {
    expect(openItems(items).map((i) => i.id)).toEqual(['a', 'c']);
  });

  it('chooses every open point first, and keeps only the choices that still exist, in the order of the list', () => {
    expect([...defaultSelection(items)]).toEqual(['a', 'c']);
    expect(chosenIds(items, new Set(['c', 'a', 'gone', 'b']))).toEqual(['a', 'b', 'c']);
    expect(chosenIds(items, new Set())).toEqual([]);
  });

  it('says where a comment was left, and nothing for a point of the reply', () => {
    expect(placeOf(item('x', 'open'))).toBeNull();
    expect(placeOf(item('x', 'open', { file: 'src/a.ts', lines: [3, 5] }))).toBe('src/a.ts:3-5');
    expect(placeOf(item('x', 'open', { file: 'src/a.ts', lines: [7, 7] }))).toBe('src/a.ts:7');
    expect(placeOf(item('x', 'open', { file: 'src/a.ts', lines: null }))).toBe('src/a.ts');
  });

  it('hands back only when the conversation the work came from can take a message', () => {
    const f = (canTakeMessage: boolean | null): Pick<Feedback, 'target'> => ({ target: canTakeMessage === null ? null : { sessionId: 's', agent: 'claude', title: null, canTakeMessage } });
    expect(handBackMode(f(true))).toBe('send');
    expect(handBackMode(f(false))).toBe('new');
    expect(handBackMode(f(null))).toBe('new');
  });

  it('sends the reviewed text with the chosen ids and one key', () => {
    expect(handBackParams({ sessionId: 'ses_r', ids: ['a', 'c'], text: 'the exact text', key: 'k-0001' })).toEqual({ sessionId: 'ses_r', clientMessageId: 'k-0001', itemIds: ['a', 'c'], text: 'the exact text' });
  });

  it('maps each refusal to a sentence, the reason first', () => {
    expect(backErrorKey('capability_denied', 'handover.no_target')).toBe('handback.err_no_target');
    expect(backErrorKey('capability_denied', 'cap.reply.elsewhere')).toBe('handback.err_no_target');
    expect(backErrorKey('two_writers', null)).toBe('handback.err_busy');
    expect(backErrorKey('too_large', null)).toBe('handover.err_size');
    expect(backErrorKey('not_found', null)).toBe('handover.err_gone');
    expect(backErrorKey('bad_request', null)).toBe('handback.err_empty');
    expect(backErrorKey('whatever', null)).toBe('handback.err_generic');
  });
});
