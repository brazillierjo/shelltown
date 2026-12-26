// The lock screen's pure parts: the clock's own digits, the pictures, the hour and the date as the Mac says them, the unit, and when
// the weather shows; and the weather the host reports, read strictly.
import { describe, expect, it } from 'vitest';
import { DIGIT_ROWS, PICTURES, clockText, clockTexels, dateText, tempText, weatherPicture, weatherShown } from './lock-model.ts';
import { CityWeather, DEMO_READING, readingOf, type Condition } from './weather.ts';

const CONDITIONS: Condition[] = ['clear', 'partly', 'cloudy', 'fog', 'rain', 'sleet', 'snow', 'thunder'];

describe('the clock', () => {
  it('draws every digit and the colon on its own grid, one texel apart', () => {
    const one = clockTexels('8'), colon = clockTexels(':');
    expect(one.width).toBe(5);
    expect(colon.width).toBe(1);
    expect(clockTexels('12:45').width).toBe(5 + 1 + 5 + 1 + 1 + 1 + 5 + 1 + 5);
    for (const [, y] of clockTexels('0123456789').cells) expect(y).toBeLessThan(DIGIT_ROWS);
  });
  it('says the hour in 24 hours, or in 12 with its period in the interface language', () => {
    const d = new Date(2026, 10, 21, 14, 5);
    expect(clockText(d, true, 'en')).toEqual({ time: '14:05', period: null });
    expect(clockText(d, false, 'en')).toEqual({ time: '2:05', period: 'PM' });
    expect(clockText(new Date(2026, 10, 21, 0, 7), false, 'en').time).toBe('12:07');
    expect(clockText(d, false, 'ja').period).toBe('午後');
  });
  it('says the date in the interface language', () => {
    const d = new Date(2026, 10, 21, 9, 0);
    expect(dateText(d, 'en')).toContain('November');
    expect(dateText(d, 'fr')).toContain('novembre');
  });
});

describe('the pictures', () => {
  it('are 11 texels wide, row after row, in the colours the lock knows', () => {
    const all = [...Object.values(PICTURES), ...CONDITIONS.flatMap((c) => [weatherPicture(c, false), weatherPicture(c, true)])];
    for (const art of all) for (const row of art) { expect(row).toHaveLength(11); expect(row).toMatch(/^[.XWGBVYD]+$/); }
  });
  it('shows the moon at night when the sky is clear', () => {
    expect(weatherPicture('clear', true)).not.toEqual(weatherPicture('clear', false));
    expect(weatherPicture('rain', true)).toEqual(weatherPicture('rain', false));
  });
});

describe('the weather', () => {
  const on = { type: 'weather', state: 'on', city: 'Lyon', condition: 'rain', night: false, tempC: 7, at: 1000 };
  it('reads only a well-formed reading of the closed list', () => {
    expect(readingOf(on)).toEqual({ city: 'Lyon', condition: 'rain', night: false, tempC: 7, at: 1000 });
    for (const bad of [{ ...on, state: 'off' }, { ...on, state: 'error' }, { ...on, condition: 'hail' }, { ...on, tempC: 7.5 }, { ...on, tempC: 99 }, { ...on, city: '' }, { ...on, night: 'no' }, { ...on, type: 'clock' }]) expect(readingOf(bad)).toBeNull();
  });
  it('shows a fresh reading or the demo one, never a stale one', () => {
    const r = readingOf(on);
    expect(weatherShown(r, 1000 + 3600_000)).toBe(true);
    expect(weatherShown(r, 1000 + 4 * 3600_000)).toBe(false);
    expect(weatherShown(DEMO_READING, Date.now())).toBe(true);
    expect(weatherShown(null, 0)).toBe(false);
  });
  it('moves at the animation tick only while something falls and motion is not reduced', () => {
    const w = new CityWeather();
    w.set(readingOf(on));
    expect(w.falls).toBe(true);
    expect(w.frameKey(0, false)).not.toBe(w.frameKey(0.2, false));
    expect(w.frameKey(0, true)).toBe(w.frameKey(5, true));
    w.set(readingOf({ ...on, condition: 'cloudy' }));
    expect(w.falls).toBe(false);
    expect(w.frameKey(0, false)).toBe(w.frameKey(9, false));
  });
  it('writes the temperature in the person unit', () => {
    expect(tempText(-2, true)).toBe('-2°');
    expect(tempText(20, false)).toBe('68°');
  });
});
