import { describe, expect, it } from 'vitest';
import type { QuotaProvider } from '../../../shared/protocol/protocol.d.ts';
import { t } from '../core/i18n.ts';
import { barPercent, untilParts, windowKey, worstBadge } from './quota-model.ts';

const prov = (over: Partial<QuotaProvider>): QuotaProvider => ({ provider: 'claude', availability: 'known', state: 'normal', windows: [], updatedAt: 1, source: 'statusline', ...over });

describe('quotas: button sign', () => {
  it('nothing without data, even if the state says otherwise', () => {
    expect(worstBadge([])).toBe('none');
    expect(worstBadge([prov({ availability: 'unknown', state: 'unknown' }), prov({ provider: 'codex', availability: 'not_installed', state: 'unknown' })])).toBe('none');
    expect(worstBadge([prov({ state: 'normal' })])).toBe('none');
  });
  it('near the limit, then limit reached, the worst of the two providers', () => {
    expect(worstBadge([prov({ state: 'near_limit' }), prov({ provider: 'codex', state: 'normal' })])).toBe('near');
    expect(worstBadge([prov({ state: 'near_limit' }), prov({ provider: 'codex', state: 'limit_reached' })])).toBe('limit');
  });
});

describe('quotas: names and durations', () => {
  it('names a window by its identifier, then by its duration, otherwise not at all', () => {
    expect(windowKey({ id: 'five_hour', durationMinutes: 300 })).toBe('quota.window.five_hour');
    expect(windowKey({ id: 'primary', durationMinutes: 300 })).toBe('quota.window.five_hour');
    expect(windowKey({ id: 'secondary', durationMinutes: 10080 })).toBe('quota.window.seven_day');
    expect(windowKey({ id: 'seven_day_opus', durationMinutes: 10080 })).toBe('quota.window.seven_day_opus');
    expect(windowKey({ id: 'mystere', durationMinutes: null })).toBeNull();
  });
  it('splits the duration before the reset', () => {
    expect(untilParts(134 * 60000)).toEqual({ days: 0, hours: 2, minutes: 14 });
    expect(untilParts(47 * 60000)).toEqual({ days: 0, hours: 0, minutes: 47 });
    expect(untilParts(3 * 86400000 + 4 * 3600000)).toEqual({ days: 3, hours: 4, minutes: 0 });
    expect(untilParts(-5000)).toEqual({ days: 0, hours: 0, minutes: 0 });
  });
  it('an unknown percentage stays unknown, an out-of-range percentage is clamped into the bar', () => {
    expect(barPercent({ percentUsed: null })).toBeNull();
    expect(barPercent({ percentUsed: 35 })).toBe(35);
    expect(barPercent({ percentUsed: 130 })).toBe(100);
  });
  it('the panel texts exist', () => {
    for (const k of ['quota.title', 'quota.state.near_limit', 'quota.state.limit_reached', 'quota.state.unknown', 'quota.percentUnknown', 'quota.unknown.claude', 'quota.unknown.codex', 'quota.absent'] as const) expect(t(k), k).toBeTruthy();
  });
});
