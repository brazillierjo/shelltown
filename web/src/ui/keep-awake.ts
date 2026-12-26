// The top bar's cup: the screen kept awake while the app is open, as `caffeinate -d` does, for a long task watched from afar. The
// native host holds a display-sleep assertion while it is on (no process is launched) and lets it go when it is turned off or the app
// quits. The choice is kept like the other preferences. Only in the app: a browser tab has no screen to keep awake.
import { h } from '../core/dom.ts';
import { inNativeHost, signalAwake } from '../core/host.ts';
import { t } from '../core/i18n.ts';
import { prefs } from '../core/prefs.ts';
import { glyph } from './glyphs.ts';

export interface KeepAwake {
  el: HTMLButtonElement;
  /** Applies the choice kept (after the preferences are read back from the engine). */
  apply(): void;
}

export function mountKeepAwake(): KeepAwake {
  const el = h('button', { class: 'tb-btn tb-awake', type: 'button', aria: { label: t('topbar.awake') }, on: { click: () => { prefs.setKeepAwake(!prefs.keepAwake()); apply(); } } }, glyph('awake'));
  el.hidden = !inNativeHost();
  function apply(): void {
    const on = prefs.keepAwake();
    signalAwake(on);
    el.setAttribute('aria-pressed', String(on));
    el.title = t(on ? 'topbar.awake_on' : 'topbar.awake_off');
  }
  apply();
  return { el, apply };
}
