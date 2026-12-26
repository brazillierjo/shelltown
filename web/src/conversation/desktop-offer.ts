// Shelltown's Claude Code conversations in the Claude app's own list (issue 103) need the person's consent, given on the notch; only
// Settings › Claude Code offered it, so it was never found. The strip of a Claude Code conversation of a project Shelltown started
// offers it once, when the Claude app is on this Mac (the engine offers to open such a conversation there; a discussion it never
// offers) and the listing is off. Either answer is kept; Settings › Claude Code keeps the switch.
import type { Session } from '../../../shared/protocol/protocol.d.ts';
import type { Client } from '../core/client.ts';
import { prefs } from '../core/prefs.ts';
import { P } from './page-strings.ts';
import type { Strip } from './strip.ts';

const KEY = 'desktop-offer';

export function createDesktopOffer(d: { client: Client; strip: Strip }): { check(s: Session): void } {
  const { client, strip } = d;
  /** Conversations already looked at, and whether this launch has settled it (the listing on, or no Claude app here). */
  const asked = new Set<string>();
  let settled = false;

  async function offer(s: Session): Promise<void> {
    const [settings, open] = await Promise.all([
      client.request<{ engine: Record<string, unknown> }>('settings.get', {}),
      client.request<{ options: { target: string }[] }>('session.openOptions', { sessionId: s.id }),
    ]);
    if (settings.engine['claude.listInDesktop'] === true || !open.options.some((o) => o.target === 'desktop')) { settled = true; return; }
    if (prefs.desktopOffered()) return;
    const answered = (): void => { prefs.setDesktopOffered(); strip.remove(KEY); };
    strip.add('notice', {
      key: KEY, tone: 'info', text: P('desktopOffer'),
      actions: [
        // The notch asks for the consent, naming the folder written to; nothing is written before it is confirmed there.
        // Kept as answered only once the listing is on: a cancel on the notch leaves the offer for another conversation.
        { label: P('desktopOfferYes'), run: () => { strip.remove(KEY); void client.request('claude.desktopListing', { on: true }, 30000).catch(() => undefined); } },
        { label: P('desktopOfferNo'), quiet: true, run: answered },
      ],
    });
  }

  return {
    check(s) {
      if (settled || asked.has(s.id) || prefs.desktopOffered() || client.model.demo?.active === true) return;
      if (s.source !== 'claude-spawned') return;
      asked.add(s.id);
      void offer(s).catch(() => undefined);
    },
  };
}
