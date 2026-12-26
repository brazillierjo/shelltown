import { describe, expect, it } from 'vitest';
import { execFileSync } from 'node:child_process';
import { activeEvents, DEFAULT_ENABLED_EVENTS, enabledEvents, EVENTS, eventsToday, forceEventsDate, nextWindow, type EventId } from './events.ts';

const enabled = new Set<string>(DEFAULT_ENABLED_EVENTS);
const local = (y: number, m: number, d: number, h = 0, min = 0, s = 0, ms = 0): Date => new Date(y, m - 1, d, h, min, s, ms);

function window(id: EventId, first: Date, last: Date): void {
  const only = new Set([id]);
  expect(activeEvents(new Date(first.getTime() - 1), only)).toEqual([]);
  expect(activeEvents(first, only)).toEqual([id]);
  expect(activeEvents(local(last.getFullYear(), last.getMonth() + 1, last.getDate(), 23, 59, 59, 999), only)).toEqual([id]);
  expect(activeEvents(local(last.getFullYear(), last.getMonth() + 1, last.getDate() + 1), only)).toEqual([]);
}

describe('local seasonal calendar', () => {
  it('has unique stable ids, English names/keys and defaults including independent snow', () => {
    expect(new Set(EVENTS.map((event) => event.id)).size).toBe(9);
    expect(new Set(EVENTS.map((event) => event.nameKey)).size).toBe(9);
    expect(DEFAULT_ENABLED_EVENTS).toContain('snow');
    for (const event of EVENTS) expect(event.nameKey).toMatch(/^seasonal\.[A-Za-z]+$/);
  });

  it.each([
    ['christmas', 12, 1, 12, 26], ['valentine', 2, 14, 2, 14],
    ['independence-day', 7, 4, 7, 4], ['halloween', 10, 24, 10, 31],
  ] as const)('%s includes the first and last day, switching at local midnight', (id, m0, d0, m1, d1) => {
    window(id, local(2026, m0, d0), local(2026, m1, d1));
  });

  it('wraps New Year across years, including a leap year', () => {
    for (const year of [2026, 2027, 2028, 2035]) window('new-year', local(year, 12, 31), local(year + 1, 1, 1));
  });

  it('snow covers the whole winter, including leap day, independently of Christmas', () => {
    window('snow', local(2026, 12, 1), local(2027, 2, 28));
    window('snow', local(2027, 12, 1), local(2028, 2, 29));
    expect(activeEvents(local(2026, 12, 25), new Set(['snow']))).toEqual(['snow']);
    expect(activeEvents(local(2026, 12, 25), new Set(['christmas']))).toEqual(['christmas']);
  });

  it.each([
    [2026, 4, 5], [2027, 3, 28], [2028, 4, 16], [2029, 4, 1], [2030, 4, 21],
    [2031, 4, 13], [2032, 3, 28], [2033, 4, 17], [2034, 4, 9], [2035, 3, 25],
    [2000, 4, 23], [2038, 4, 25], [2100, 3, 28],
  ])('Easter %i is centred on %i/%i with three days either side', (y, m, d) => {
    window('easter', local(y, m, d - 3), local(y, m, d + 3));
    expect(local(y, m, d).getDay()).toBe(0);
  });

  it.each([
    [2026, 2, 17], [2027, 2, 6], [2028, 1, 26], [2029, 2, 13], [2030, 2, 3],
    [2031, 1, 23], [2032, 2, 11], [2033, 1, 31], [2034, 2, 19], [2035, 2, 8],
  ])('Lunar New Year %i is centred on %i/%i, also across month boundaries', (y, m, d) => {
    window('lunar-new-year', local(y, m, d - 2), local(y, m, d + 2));
  });

  it('does not guess lunar dates outside the supported table', () => {
    for (const y of [2025, 2036]) for (const m of [1, 2]) for (let d = 1; d <= 28; d++) {
      expect(activeEvents(local(y, m, d), new Set(['lunar-new-year']))).toEqual([]);
    }
  });

  it.each([[2026, 26], [2027, 25], [2028, 23], [2029, 22], [2030, 28], [2031, 27], [2032, 25], [2033, 24], [2034, 23], [2035, 22]])(
    'Thanksgiving %i includes the fourth Thursday (%i November) and Friday only', (y, d) => {
      expect(local(y, 11, d).getDay()).toBe(4);
      window('thanksgiving', local(y, 11, d), local(y, 11, d + 1));
      expect(activeEvents(local(y, 11, d - 7), new Set(['thanksgiving']))).toEqual([]);
    },
  );

  it('returns overlaps in descending priority, independent of Set insertion order', () => {
    const reversed = new Set([...enabled].reverse());
    expect(activeEvents(local(2029, 2, 14), reversed)).toEqual(['lunar-new-year', 'valentine', 'snow']);
    expect(activeEvents(local(2026, 12, 25), enabled)).toEqual(['christmas', 'snow']);
    expect(activeEvents(local(2026, 12, 31), enabled)).toEqual(['new-year', 'snow']);
    expect(activeEvents(local(2027, 1, 1), enabled)).toEqual(['new-year', 'snow']);
  });

  it('does not use defaults for disabled events or mutate the Date, Set or catalog', () => {
    const date = local(2029, 2, 14), before = date.getTime(), catalog = JSON.stringify(EVENTS);
    const selection = new Set(['valentine', 'unknown-event']);
    expect(activeEvents(date, selection)).toEqual(['valentine']);
    expect(activeEvents(date, new Set())).toEqual([]);
    expect(activeEvents(new Date(NaN), enabled)).toEqual([]);
    expect(date.getTime()).toBe(before);
    expect([...selection]).toEqual(['valentine', 'unknown-event']);
    expect(JSON.stringify(EVENTS)).toBe(catalog);
  });

  it('uses the local date in western/eastern time zones and stays inclusive through DST', () => {
    // Separate processes keep timezone changes away from concurrent tests and the developer's environment.
    const moduleUrl = new URL('./events.ts', import.meta.url).href;
    const script = `
      import { activeEvents, DEFAULT_ENABLED_EVENTS } from ${JSON.stringify(moduleUrl)};
      const enabled = new Set(DEFAULT_ENABLED_EVENTS);
      console.log(JSON.stringify([
        activeEvents(new Date('2029-02-14T01:00:00Z'), enabled),
        activeEvents(new Date('2027-01-01T23:30:00Z'), enabled),
        activeEvents(new Date('2026-12-26T23:30:00Z'), enabled),
        ...[25, 26, 27, 28, 29, 30, 31].map(day => activeEvents(new Date(2027, 2, day, 23, 59, 59, 999), new Set(['easter']))),
        activeEvents(new Date(2027, 3, 1), new Set(['easter'])),
      ]));
    `;
    for (const TZ of ['America/Los_Angeles', 'America/New_York', 'Europe/Paris', 'Asia/Tokyo']) {
      const west = TZ.startsWith('America/');
      const result: unknown = JSON.parse(execFileSync(process.execPath, ['--input-type=module', '-e', script], {
        env: { ...process.env, TZ }, encoding: 'utf8',
      }));
      expect(result, TZ).toEqual([
        west ? ['lunar-new-year', 'snow'] : ['lunar-new-year', 'valentine', 'snow'],
        west ? ['new-year', 'snow'] : ['snow'],
        west ? ['christmas', 'snow'] : ['snow'],
        ...Array.from({ length: 7 }, () => ['easter']), [],
      ]);
    }
  });

  it('the master switch and the unticked events give the enabled set; an event added later is on', () => {
    expect([...enabledEvents(false, [])]).toEqual([]);
    expect(enabledEvents(true, []).size).toBe(9);
    const some = enabledEvents(true, ['halloween', 'snow', 'not-an-event']);
    expect(some.has('halloween')).toBe(false); expect(some.has('snow')).toBe(false); expect(some.has('christmas')).toBe(true);
  });

  it('Settings shows the window holding today, or the next one, as local dates', () => {
    const day = (d: Date | null): string => (d === null ? '' : `${d.getFullYear()}-${d.getMonth() + 1}-${d.getDate()}`);
    const span = (id: EventId, y: number, m: number, d: number): string => { const w = nextWindow(id, local(y, m, d, 15)); return w === null ? 'none' : `${day(w[0])}..${day(w[1])}`; };
    expect(span('christmas', 2026, 11, 12)).toBe('2026-12-1..2026-12-26');
    expect(span('christmas', 2026, 12, 26)).toBe('2026-12-1..2026-12-26');
    expect(span('christmas', 2026, 12, 27)).toBe('2027-12-1..2027-12-26');
    expect(span('new-year', 2027, 1, 1)).toBe('2026-12-31..2027-1-1');
    expect(span('snow', 2027, 1, 10)).toBe('2026-12-1..2027-2-28');
    expect(span('snow', 2027, 3, 1)).toBe('2027-12-1..2028-2-29');
    expect(span('easter', 2026, 11, 12)).toBe('2027-3-25..2027-3-31');
    expect(span('thanksgiving', 2026, 11, 12)).toBe('2026-11-26..2026-11-27');
    expect(span('lunar-new-year', 2026, 11, 12)).toBe('2027-2-4..2027-2-8');
    expect(span('lunar-new-year', 2035, 3, 1)).toBe('none');
  });

  it('a test can force the date the decorations follow, and give it back to the clock', () => {
    forceEventsDate(local(2026, 12, 20));
    expect(activeEvents(eventsToday(), enabled)).toEqual(['christmas', 'snow']);
    forceEventsDate(new Date(NaN));
    expect(Math.abs(eventsToday().getTime() - Date.now())).toBeLessThan(5000);
    forceEventsDate(null);
  });
});
