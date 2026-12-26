import { describe, expect, it } from 'vitest';
import { SoundPolicy } from './policy.ts';

describe('respectful sound policy', () => {
  it('drops a hundred finishes rather than queuing a hundred cues', () => {
    const policy = new SoundPolicy();
    const count = Array.from({ length: 100 }, (_, i) => policy.allow(i % 2 ? 'failure' : 'success', i, true, false)).filter(Boolean).length;
    expect(count).toBe(1);
    expect(policy.allow('failure', 4999, true, false)).toBe(false);
    expect(policy.allow('success', 5000, true, false)).toBe(true);
  });
  it('stays silent for the selected conversation, and outside the foreground except requests', () => {
    const policy = new SoundPolicy();
    expect(policy.allow('success', 0, true, true)).toBe(false);
    expect(policy.allow('failure', 0, false, false)).toBe(false);
    expect(policy.allow('interface', 0, false, false)).toBe(false);
    expect(policy.allow('request', 0, true, true)).toBe(false);
    expect(policy.allow('request', 0, false, false)).toBe(true);
    expect(policy.allow('request', 4999, false, false)).toBe(false);
  });
  it('shares a global gap across categories; discarded cues do not consume it', () => {
    const policy = new SoundPolicy();
    expect(policy.allow('request', 0, true, false)).toBe(true);
    expect(policy.allow('success', 1499, true, false)).toBe(false);
    expect(policy.allow('success', 1500, true, false)).toBe(true);
  });
  it('lets interface feedback answer a gesture: it neither waits for another cue nor holds one back', () => {
    const policy = new SoundPolicy();
    expect(policy.allow('success', 0, true, false)).toBe(true);
    expect(policy.allow('open', 100, true, false)).toBe(true);
    expect(policy.allow('close', 300, true, false)).toBe(false);
    expect(policy.allow('close', 500, true, false)).toBe(true);
    expect(policy.allow('request', 600, true, false)).toBe(true);
    expect(policy.allow('failure', 5000, true, false)).toBe(true);
  });
  it('never drops a request because of another category: only its own gap applies', () => {
    const policy = new SoundPolicy();
    expect(policy.allow('success', 0, true, false)).toBe(true);
    expect(policy.allow('request', 100, true, false)).toBe(true);
    expect(policy.allow('request', 4000, true, false)).toBe(false);
    expect(policy.allow('request', 5100, true, false)).toBe(true);
  });
  it('explicit previews bypass attention and gaps without spending the event budget', () => {
    const policy = new SoundPolicy();
    expect(policy.allow('success', 0, false, true, true)).toBe(true);
    expect(policy.allow('success', 0, true, false)).toBe(true);
  });
});
