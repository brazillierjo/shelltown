import { describe, expect, it } from 'vitest';
import { quickOutcome, ticket } from './ticket-model.ts';

describe('ticket', () => {
  it('draws only the last answer asked for: two quick clicks list the archive once', () => {
    const reads = ticket();
    const first = reads.take();
    const second = reads.take();
    expect(reads.current(first)).toBe(false);
    expect(reads.current(second)).toBe(true);
  });
});

describe('quickOutcome', () => {
  it('writes the outcome in the plate of the agent it was sent to only', () => {
    expect(quickOutcome('a', 'a', false)).toBe('here');
    expect(quickOutcome('a', 'b', false)).toBe('dropped');
    expect(quickOutcome('a', null, false)).toBe('dropped');
  });
  it('keeps a failed word for its own agent, never in another agent\'s box', () => {
    expect(quickOutcome('a', 'b', true)).toBe('kept');
    expect(quickOutcome('a', 'a', true)).toBe('here');
  });
});
