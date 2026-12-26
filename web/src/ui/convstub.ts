// Stands in for the conversation window in a build that has none (src/conversation/index.ts absent): a small sheet, so that "open"
// means something. Apart from index.ts because it only exists for that case.
import type { AppEvents } from '../core/appcontext.ts';
import type { Bus } from '../core/bus.ts';
import type { Client } from '../core/client.ts';
import { clear, h } from '../core/dom.ts';
import { t } from '../core/i18n.ts';
import type { PixelWorld as World } from '../pixel/world.ts';
import { STATE_KEY } from './legend-model.ts';

export function mountConvStub(d: { root: HTMLElement; world: World; client: Client; events: Bus<AppEvents> }): void {
  const { root, world, client, events } = d;
  const dock = h('div', { class: 'convstub', role: 'dialog' });
  dock.hidden = true;
  root.append(dock);
  const hasConversation = Object.keys(import.meta.glob('../conversation/index.ts')).length > 0;
  events.on('open-conversation', ({ sessionId }) => {
    if (hasConversation) return;
    const s = client.model.sessions.get(sessionId);
    clear(dock);
    dock.append(h('div', { class: 'ph', text: s?.title ?? t('card.untitled') }), h('div', { class: 'meta', text: s ? t(STATE_KEY[s.state] ?? 'state.unknown') : '' }),
      h('button', { class: 'btn small', type: 'button', text: 'Esc', on: { click: () => world.closeConversation() } }));
    dock.hidden = false;
  });
  events.on('close-conversation', () => { dock.hidden = true; });
}
