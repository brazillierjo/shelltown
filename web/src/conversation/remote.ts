// Remote Control of the conversation shown, on its status bar: whether its Claude Code runs with Remote Control (followed and
// continued from claude.ai/code and the Claude app), and a click that turns it on or off for this conversation alone. The CLI takes
// it only when it starts, and Shelltown never types `/remote-control`: the engine relaunches the same conversation in place, at rest
// only (`session.remoteControl`), and says why when it cannot. Codex has none: the button says so rather than doing nothing.
import type { Session } from '../../../shared/protocol/protocol.d.ts';
import { aiOf } from '../core/ai.ts';
import type { Client } from '../core/client.ts';
import { h } from '../core/dom.ts';
import { reasonText } from '../core/util.ts';
import { glyph } from '../ui/glyphs.ts';
import { P } from './page-strings.ts';

export interface RemoteButton {
  button: HTMLButtonElement;
  paint(s: Session): void;
}

export function createRemoteButton(d: { client: Client; notice(text: string, tone?: 'bad'): void }): RemoteButton {
  const button = h('button', { class: 'sb-tool sb-remote', type: 'button', on: { click: () => void toggle() } }, glyph('remote'));
  let shown: Session | null = null;
  /** The conversation whose relaunch is asked and not answered yet: no second one for it. */
  let pending: string | null = null;

  function paint(s: Session): void {
    shown = s;
    const codex = aiOf(s) === 'codex';
    // Nothing to turn on: no CLI of Shelltown's own runs it (an observed session, a placard, the demo).
    button.hidden = !codex && s.remoteControl === null;
    const label = codex ? P('remoteCodex') : P(s.remoteControl === true ? 'remoteOn' : 'remoteOff');
    button.title = label;
    button.setAttribute('aria-label', label);
    if (codex) button.removeAttribute('aria-pressed'); else button.setAttribute('aria-pressed', String(s.remoteControl === true));
    button.disabled = codex || pending === s.id;
  }

  async function toggle(): Promise<void> {
    const s = shown;
    if (s === null || pending !== null || s.remoteControl === null) return;
    pending = s.id;
    button.disabled = true;
    d.notice(P('remoteRestart'));
    try {
      const r = await d.client.request<{ session: Session }>('session.remoteControl', { sessionId: s.id, on: s.remoteControl !== true }, 60000);
      if (shown?.id === r.session.id) shown = r.session;
    } catch (e) {
      d.notice(reasonText(e) ?? P('remoteFailed'), 'bad');
    } finally {
      pending = null;
      if (shown !== null) paint(shown);
    }
  }

  return { button, paint };
}
