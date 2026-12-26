import { describe, expect, it } from 'vitest';
import { byteLength, reasonCode, uid } from './util.ts';

describe('shared helpers', () => {
  it('count bytes as the engine does', () => { expect(byteLength('é')).toBe(2); expect(byteLength('日本')).toBe(6); });
  it('read the reason of an engine refusal, or nothing', () => {
    expect(reasonCode(new Error(JSON.stringify({ reason: { code: 'gesture.repo_trust' } })))).toBe('gesture.repo_trust');
    expect(reasonCode(new Error('not json'))).toBeNull();
  });
  it('make a different key each time', () => { expect(uid()).not.toBe(uid()); });
});
