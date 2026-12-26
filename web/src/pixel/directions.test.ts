// The ambience of the moment: the hour picks it, unless the settings force one; the world gets a copy it may write into.
import { describe, expect, it } from 'vitest';
import { DIRECTIONS, directionFor } from './directions.ts';

describe('the ambience of the moment', () => {
  it('follows the hour: morning from 6, afternoon from noon, golden hour from 5:30 pm, night from 9 pm', () => {
    const at = (hour: number): string => directionFor(hour, 'auto').key;
    expect([at(6), at(11.99), at(12), at(17.49), at(17.5), at(20.99), at(21), at(0), at(5.99)]).toEqual(['1b', '1b', '1a', '1a', '1c', '1c', 'nuit', 'nuit', 'nuit']);
  });
  it('keeps the one chosen in the settings, whatever the hour', () => {
    expect(directionFor(23, '1a').key).toBe('1a');
    expect(directionFor(8, '1c').key).toBe('1c');
    expect(directionFor(14, 'nuit')).toMatchObject({ key: 'nuit', T: { night: true, sunDisk: null } });
  });
  it('hands out a copy: writing into it leaves the ambiences as they are', () => {
    const d = directionFor(14, 'auto');
    expect(d.T).toEqual(DIRECTIONS['1a']);
    d.T.light.push('written by the world');
    expect(DIRECTIONS['1a'].light).not.toContain('written by the world');
  });
});
