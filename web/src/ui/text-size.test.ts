import { describe, expect, it } from 'vitest';
import { TEXT_SIZES } from '../core/prefs.ts';
import { stepSize } from './text-size.ts';

describe('text size steps', () => {
  it('goes one size up or down', () => {
    expect(stepSize(100, 1)).toBe(110);
    expect(stepSize(100, -1)).toBe(90);
  });
  it('stays within the sizes offered', () => {
    expect(stepSize(TEXT_SIZES[0], -1)).toBe(TEXT_SIZES[0]);
    expect(stepSize(TEXT_SIZES[TEXT_SIZES.length - 1], 1)).toBe(TEXT_SIZES[TEXT_SIZES.length - 1]);
  });
  it('starts from 100 % on a size it does not know', () => {
    expect(stepSize(115, 1)).toBe(110);
  });
});
