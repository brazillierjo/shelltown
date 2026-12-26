import { describe, expect, it } from 'vitest';
import { deviceLabel, screenUnavailable, shownDevice, simulatorState } from './simulator-model.ts';

const A = '2917A0E2-BDC7-4175-A005-021F5D832871';
const B = 'AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE';

describe('simulator', () => {
  it('reads the host report, and nothing else', () => {
    const s = simulatorState({ type: 'simulator', available: true, busy: false, failure: null, current: A, devices: [
      { udid: A, name: 'iPhone 18 Pro‮', runtime: 'iOS 27.2', booted: true },
      { udid: 'booted', name: 'x', runtime: 'y', booted: true },
      { udid: B, name: 'iPad', runtime: 'iOS 27.2', booted: false, dataPath: '/Users/me/Library' },
    ] });
    expect(s?.devices.map((d) => d.name)).toEqual(['iPhone 18 Pro', 'iPad']);
    expect(JSON.stringify(s)).not.toContain('/Users/');
    expect(s?.current).toBe(A);
    expect(simulatorState({ type: 'browser' })).toBeNull();
  });
  it('forgets a current device it does not list', () => {
    expect(simulatorState({ type: 'simulator', available: true, devices: [], current: A })?.current).toBeNull();
  });
  it('names a device and finds the one shown', () => {
    const s = simulatorState({ type: 'simulator', available: true, devices: [{ udid: A, name: 'iPhone', runtime: 'iOS 27.2', booted: true }], current: A })!;
    expect(deviceLabel(s.devices[0])).toBe('iPhone · iOS 27.2');
    expect(shownDevice(s)?.udid).toBe(A);
  });
  it('says when the screen of a device that is on cannot be read', () => {
    const on = { udid: A, name: 'iPhone', runtime: 'iOS 27.2', booted: true };
    expect(screenUnavailable(simulatorState({ type: 'simulator', available: true, devices: [on], current: A, failure: 'no_screen' })!)).toBe(true);
    expect(screenUnavailable(simulatorState({ type: 'simulator', available: true, devices: [on], current: A, failure: null })!)).toBe(false);
    expect(screenUnavailable(simulatorState({ type: 'simulator', available: true, devices: [{ ...on, booted: false }], current: A, failure: 'no_screen' })!)).toBe(false);
  });
});
