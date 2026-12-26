// The seasonal events' local civil calendar (DESIGN.md, "Seasonal events"), independent of Settings, the floor plan and the clock.
type MonthDay = readonly [month: number, day: number];
type CalendarRule =
  | { readonly kind: 'range'; readonly first: MonthDay; readonly last: MonthDay }
  | { readonly kind: 'easter' | 'lunar-new-year'; readonly radius: number }
  | { readonly kind: 'thanksgiving' };

interface CalendarEvent {
  readonly id: string;
  /** Its name in the interface's catalogue. */
  readonly nameKey: string;
  /** Higher priorities come first; ties keep catalog order. Weather stays independent. */
  readonly priority: number;
  readonly when: CalendarRule;
}

/** Add an entry here, its decorations in pixel/seasonal.ts and its name in the eight catalogues. */
export const EVENTS = [
  { id: 'christmas', nameKey: 'seasonal.christmas', priority: 80,
    when: { kind: 'range', first: [12, 1], last: [12, 26] } },
  { id: 'new-year', nameKey: 'seasonal.newYear', priority: 100,
    when: { kind: 'range', first: [12, 31], last: [1, 1] } },
  { id: 'lunar-new-year', nameKey: 'seasonal.lunarNewYear', priority: 90,
    when: { kind: 'lunar-new-year', radius: 2 } },
  { id: 'valentine', nameKey: 'seasonal.valentine', priority: 40,
    when: { kind: 'range', first: [2, 14], last: [2, 14] } },
  { id: 'easter', nameKey: 'seasonal.easter', priority: 30,
    when: { kind: 'easter', radius: 3 } },
  { id: 'independence-day', nameKey: 'seasonal.independenceDay', priority: 70,
    when: { kind: 'range', first: [7, 4], last: [7, 4] } },
  { id: 'halloween', nameKey: 'seasonal.halloween', priority: 60,
    when: { kind: 'range', first: [10, 24], last: [10, 31] } },
  { id: 'thanksgiving', nameKey: 'seasonal.thanksgiving', priority: 50,
    when: { kind: 'thanksgiving' } },
  { id: 'snow', nameKey: 'seasonal.snow', priority: 0,
    when: { kind: 'range', first: [12, 1], last: [2, 29] } },
] as const satisfies readonly CalendarEvent[];

export type EventId = typeof EVENTS[number]['id'];

/** Every event is on until the person unticks it (an event added later too). */
export const DEFAULT_ENABLED_EVENTS: readonly EventId[] = EVENTS.map((event) => event.id);

/** The events the person wants: none with the master switch off, otherwise all but those unticked. */
export function enabledEvents(on: boolean, off: readonly string[]): Set<string> {
  return new Set(on ? DEFAULT_ENABLED_EVENTS.filter((id) => !off.includes(id)) : []);
}

let forced: Date | null = null;
/** Test build: the date the decorations follow instead of today (`window.__shelltown.world.eventsDate`); null: today. */
export function forceEventsDate(date: Date | null): void { forced = date === null || Number.isNaN(date.getTime()) ? null : new Date(date); }
/** Today, for the calendar. The forced date exists in the test build only: the final build always reads the clock. */
export const eventsToday = (): Date => (__SHELLTOWN_TEST__ && forced !== null ? new Date(forced) : new Date());

// First day of the first lunar month, from the Hong Kong Observatory's Gregorian–lunar tables:
// https://www.hko.gov.hk/en/gts/time/conversion.htm (yearly T2026e.txt … T2035e.txt).
// Deliberately no guessed fallback outside this range; extend the table before 2036.
const LUNAR_NEW_YEAR: Readonly<Record<number, MonthDay>> = {
  2026: [2, 17], 2027: [2, 6], 2028: [1, 26], 2029: [2, 13], 2030: [2, 3],
  2031: [1, 23], 2032: [2, 11], 2033: [1, 31], 2034: [2, 19], 2035: [2, 8],
};

/** Gregorian Easter Sunday, Meeus/Jones/Butcher computus. Months are one-based. */
function easterSunday(year: number): MonthDay {
  const a = year % 19, b = Math.floor(year / 100), c = year % 100;
  const d = Math.floor(b / 4), e = b % 4, f = Math.floor((b + 8) / 25);
  const g = Math.floor((b - f + 1) / 3), h = (19 * a + b - d - g + 15) % 30;
  const i = Math.floor(c / 4), k = c % 4, l = (32 + 2 * e + 2 * i - h - k) % 7;
  const m = Math.floor((a + 11 * h + 22 * l) / 451), n = h + l - 7 * m + 114;
  return [Math.floor(n / 31), n % 31 + 1];
}

const monthDay = ([month, day]: MonthDay): number => month * 100 + day;

/** The fourth Thursday of November (Thursday = 4; the fourth occurrence is 21 days after the first). */
const thanksgivingDay = (year: number): number => 1 + (4 - new Date(year, 10, 1).getDay() + 7) % 7 + 21;

/** Inclusive local dates, midnight to midnight. Unknown enabled ids are ignored; inputs are untouched. */
export function activeEvents(date: Date, enabled: ReadonlySet<string>): EventId[] {
  if (!Number.isFinite(date.getTime())) return [];
  return EVENTS.filter((event) => enabled.has(event.id) && covers(event.when, date))
    .sort((a, b) => b.priority - a.priority)
    .map((event) => event.id);
}

/** The first and last local days of an event's window that starts in `year`; null where the calendar does not know it. */
function windowOf(rule: CalendarRule, year: number): [Date, Date] | null {
  if (rule.kind === 'range') {
    const [m1, d1] = rule.last, endYear = monthDay(rule.first) > monthDay(rule.last) ? year + 1 : year;
    return [new Date(year, rule.first[0] - 1, rule.first[1]), new Date(endYear, m1 - 1, Math.min(d1, new Date(endYear, m1, 0).getDate()))];
  }
  if (rule.kind === 'thanksgiving') { const d = thanksgivingDay(year); return [new Date(year, 10, d), new Date(year, 10, d + 1)]; }
  const anchor = rule.kind === 'easter' ? easterSunday(year) : LUNAR_NEW_YEAR[year];
  if (anchor === undefined) return null;
  return [new Date(year, anchor[0] - 1, anchor[1] - rule.radius), new Date(year, anchor[0] - 1, anchor[1] + rule.radius)];
}
/** The window holding the local day of `date`, or the next one: null when the calendar knows none. Local midnights compared as
 *  dates, so a 23- or 25-hour day changes nothing. */
function windowFrom(rule: CalendarRule, date: Date): [Date, Date] | null {
  const day = new Date(date.getFullYear(), date.getMonth(), date.getDate());
  for (let year = day.getFullYear() - 1; year <= day.getFullYear() + 1; year++) {
    const w = windowOf(rule, year);
    if (w !== null && w[1] >= day) return w;
  }
  return null;
}
const covers = (rule: CalendarRule, date: Date): boolean => {
  const w = windowFrom(rule, date);
  return w !== null && w[0] <= date;
};
/** What Settings shows beside an event: the window holding `date`, or the next one. */
export function nextWindow(id: EventId, date: Date): [Date, Date] | null {
  const rule = EVENTS.find((event) => event.id === id)?.when;
  return rule === undefined ? null : windowFrom(rule, date);
}
