// The dock's iOS Simulator, without DOM so it can be tested: what the host's report becomes for the page (bounded text, never a path).
import { boundedText } from '../../conversation/safe.ts';

export interface SimDevice { udid: string; name: string; runtime: string; booted: boolean }
/** `available` false: `simctl` could not run (no Xcode). `busy`: a boot or a shutdown is under way. */
export interface SimState { available: boolean; devices: SimDevice[]; current: string | null; busy: boolean; failure: string | null }

const UDID = /^[0-9A-F]{8}-[0-9A-F]{4}-[0-9A-F]{4}-[0-9A-F]{4}-[0-9A-F]{12}$/;

/** The host's report (`{type: 'simulator', …}`), as the page keeps it; null for anything else. */
export function simulatorState(e: { readonly type: string; readonly [field: string]: unknown }): SimState | null {
  if (e.type !== 'simulator') return null;
  const devices: SimDevice[] = [];
  for (const d of Array.isArray(e.devices) ? e.devices.slice(0, 200) : []) {
    const o = d as Record<string, unknown>;
    if (typeof o.udid !== 'string' || !UDID.test(o.udid)) continue;
    devices.push({ udid: o.udid, name: boundedText(o.name, 80), runtime: boundedText(o.runtime, 40), booted: o.booted === true });
  }
  const current = typeof e.current === 'string' && devices.some((d) => d.udid === e.current) ? e.current : null;
  return { available: e.available === true, devices, current, busy: e.busy === true, failure: typeof e.failure === 'string' ? boundedText(e.failure, 40) : null };
}

/** One line for a device: its name, then its runtime. */
export const deviceLabel = (d: SimDevice): string => (d.runtime === '' ? d.name : `${d.name} · ${d.runtime}`);

/** The device the pane shows, if any. */
export const shownDevice = (s: SimState): SimDevice | null => s.devices.find((d) => d.udid === s.current) ?? null;

/** The shown device is on but its screen cannot be read (the host stopped reading it and tries again slowly). */
export const screenUnavailable = (s: SimState): boolean => s.failure === 'no_screen' && shownDevice(s)?.booted === true;
