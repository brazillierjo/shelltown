// The iOS Simulator of the tools' dock: pick a simulator, boot or shut it down, and see its screen, which the native host reads with
// `simctl` and draws in a view of its own over the dock's body (native/Host/SimulatorPane.swift). `simctl` cannot tap or type: the person
// does that in the app that drives simulators (Xcode's Simulator, else DeviceHub), opened from here. The same for an app Claude Code or
// Codex builds. In a browser tab (development) there is no native view: the body says so.
import type { Client } from '../../core/client.ts';
import { clear, h } from '../../core/dom.ts';
import { t } from '../../core/i18n.ts';
import { inNativeHost, signalSimulator } from '../../core/host.ts';
import { tbButton } from '../tb-button.ts';
import type { DockTool, ToolDock } from '../tooldock.ts';
import { trackNativePane } from './native-pane.ts';
import { deviceLabel, screenUnavailable, shownDevice, simulatorState, type SimState } from './simulator-model.ts';

export function createSimulator(d: { client: Client; root: HTMLElement; dock: () => ToolDock }): { tool: DockTool } {
  const native = inNativeHost();
  let state: SimState = { available: native, devices: [], current: null, busy: false, failure: null };
  let shown = false;
  let asked = false;
  const pick = h('select', { class: 'tt-project sim-pick', aria: { label: t('sim.device') } });
  pick.addEventListener('change', () => signalSimulator('select', pick.value === '' ? null : pick.value));
  const power = h('button', { class: 'btn small sim-power', type: 'button', on: { click: () => toggle() } });
  const refresh = tbButton(t('sim.refresh'), 'reload', () => signalSimulator('refresh'));
  const openApp = tbButton(t('sim.open_app'), 'external', () => signalSimulator('open-app'));
  const message = h('p', { class: 'br-empty' });
  const surface = h('div', { class: 'br-view sim-view' }, message);
  const hint = h('p', { class: 'sim-hint', text: t('sim.hint') });
  const body = h('div', { class: 'br sim' }, surface, hint);
  const { report } = trackNativePane({ kind: 'simulator', surface, root: d.root, dock: d.dock, wanted: () => shown && shownDevice(state)?.booted === true });

  function toggle(): void {
    const dev = shownDevice(state);
    if (dev === null || state.busy) return;
    signalSimulator(dev.booted ? 'shutdown' : 'boot', dev.udid);
  }

  function paint(): void {
    clear(pick);
    for (const dev of state.devices) pick.append(h('option', { attrs: { value: dev.udid }, text: `${dev.booted ? '● ' : ''}${deviceLabel(dev)}` }));
    pick.value = state.current ?? '';
    pick.disabled = state.devices.length === 0;
    const dev = shownDevice(state);
    power.hidden = dev === null;
    power.disabled = state.busy;
    power.textContent = state.busy ? t('sim.wait') : dev?.booted === true ? t('sim.shutdown') : t('sim.boot');
    refresh.disabled = !native;
    openApp.disabled = !native || !state.available;
    let text: string;
    if (!native) text = t('sim.tab_only');
    else if (!state.available) text = t('sim.no_xcode');
    else if (state.failure === 'boot_failed') text = t('sim.boot_failed');
    else if (state.failure === 'shutdown_failed') text = t('sim.shutdown_failed');
    else if (state.failure === 'no_app') text = t('sim.no_app');
    else if (state.devices.length === 0) text = t('sim.none');
    else if (state.busy) text = t('sim.wait');
    else if (dev !== null && !dev.booted) text = t('sim.off');
    else text = '';
    message.textContent = text;
    message.hidden = text === '';
    // The screen could not be read (the host keeps trying, slowly): said under the native view, which still covers the body.
    hint.textContent = screenUnavailable(state) ? t('sim.no_screen') : t('sim.hint');
    report();
  }
  paint();
  d.client.bus.on('host', (e) => {
    const next = simulatorState(e);
    if (next === null) return;
    state = next;
    paint();
  });

  const tool: DockTool = {
    id: 'simulator', name: t('sim.name'), tip: t('dock.tip.simulator'), glyph: 'phone',
    head: [pick, power, refresh, openApp],
    body,
    shown: (on) => {
      shown = on;
      // The list is read the first time the tool shows (the host also reads it again when its view appears).
      if (on && native && !asked) { asked = true; signalSimulator('refresh'); }
      report();
    },
  };
  return { tool };
}
