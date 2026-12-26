// The demo's banner, in the top bar: what it is, and the way out, always in reach. Apart from index.ts because leaving the demo is a
// request of its own, which the guided tour uses too.
import type { Client } from '../core/client.ts';
import { h } from '../core/dom.ts';
import { t } from '../core/i18n.ts';

export interface DemoBanner {
  el: HTMLElement;
  /** Leaves the demo: back to the real sessions. */
  leave(): Promise<void>;
  /** Shown while the demo runs. */
  update(): void;
}

/** `stopTour`: leaving the demo ends its tour first. */
export function mountDemoBanner(d: { client: Client; stopTour(): void }): DemoBanner {
  const { client } = d;
  const leaveBtn = h('button', { class: 'bn-b', type: 'button', text: t('demo.leave'), on: { click: () => void leaveDemo() } });
  const label = h('span', { class: 'bn-t', text: t('demo.banner') });
  const banner = h('div', { class: 'banner', role: 'group', aria: { label: t('demo.banner') } }, label, leaveBtn);
  async function leaveDemo(): Promise<void> {
    d.stopTour();
    leaveBtn.disabled = true;
    // Refused, or no engine to ask: nothing changed, the banner stays and says so in its own line (until the next try).
    try { await client.request('demo.stop', {}); label.textContent = t('demo.banner'); label.removeAttribute('role'); } catch {
      label.textContent = t('demo.leave_failed'); label.setAttribute('role', 'alert');
    } finally { leaveBtn.disabled = false; }
  }
  return {
    el: banner,
    leave: leaveDemo,
    update() {
      banner.hidden = client.model.demo?.active !== true;
      if (banner.hidden) { label.textContent = t('demo.banner'); label.removeAttribute('role'); }
    },
  };
}
