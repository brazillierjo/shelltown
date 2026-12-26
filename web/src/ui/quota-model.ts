// Quotas: what the panel says about the protocol state, without DOM, so it can be tested. Nothing is ever guessed: a missing
// percentage stays missing, a provider without data is "unknown".
import type { QuotaProvider, QuotaWindow } from '../../../shared/protocol/protocol.d.ts';
import type { Key } from '../core/i18n.ts';

/** The button sign: nothing, a window near the limit, or a limit reached. */
export type QuotaBadge = 'none' | 'near' | 'limit';

export function worstBadge(providers: readonly QuotaProvider[]): QuotaBadge {
  let badge: QuotaBadge = 'none';
  for (const p of providers) {
    if (p.availability !== 'known') continue;
    if (p.state === 'limit_reached') return 'limit';
    if (p.state === 'near_limit') badge = 'near';
  }
  return badge;
}

const WINDOW_KEY: Record<string, Key> = {
  five_hour: 'quota.window.five_hour', seven_day: 'quota.window.seven_day', seven_day_opus: 'quota.window.seven_day_opus', seven_day_sonnet: 'quota.window.seven_day_sonnet',
};

/** The name of a window: by its duration when the source gives it (Codex: `primary` lasts 5 h), otherwise by its identifier; `null` if unknown. */
export function windowKey(w: Pick<QuotaWindow, 'id' | 'durationMinutes'>): Key | null {
  if (WINDOW_KEY[w.id] !== undefined) return WINDOW_KEY[w.id];
  if (w.durationMinutes === 300) return 'quota.window.five_hour';
  if (w.durationMinutes === 10080) return 'quota.window.seven_day';
  return null;
}

/** The parts of a duration until the reset: days and hours beyond 48 h, otherwise hours and minutes. */
export function untilParts(ms: number): { days: number; hours: number; minutes: number } {
  const total = Math.max(0, Math.floor(ms / 60000));
  if (total >= 48 * 60) return { days: Math.floor(total / 1440), hours: Math.floor((total % 1440) / 60), minutes: 0 };
  return { days: 0, hours: Math.floor(total / 60), minutes: total % 60 };
}

/** The share to draw in the bar, clamped to 0–100; `null` when the percentage is unknown. */
export const barPercent = (w: Pick<QuotaWindow, 'percentUsed'>): number | null => (w.percentUsed === null ? null : Math.max(0, Math.min(100, w.percentUsed)));
