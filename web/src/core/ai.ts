// Which AI runs an agent: Claude Code or Codex. Two original pictograms, different in shape and colour,
// always accompanied by the name as text. Never a brand logo (brief, "Legal constraints").
import type { Agent, Session } from '../../../shared/protocol/protocol.d.ts';

/** An AI whose own CLI Shelltown runs: the protocol's `Agent`. A new one joins the protocol first; the page then fails to compile until
 *  it has its name, its pictogram and its place in every table keyed by agent. */
export type Ai = Agent;

/** The agents Shelltown can start, in the order it offers them: every place that lets the person choose an agent reads this list. */
export const AGENTS: readonly Ai[] = ['claude', 'codex'];

/** In the demo, an experimental session simulates Codex, the only experimental source. */
export function aiOf(s: Pick<Session, 'source' | 'provider' | 'experimental'>): Ai {
  return s.provider.kind === 'codex' || s.source === 'codex' || (s.source === 'demo' && s.experimental) ? 'codex' : 'claude';
}

/** A mode in which the CLI acts without asking (Claude Code's bypass, Codex's Full access): flagged in the status bar and on the
 *  agent's badge in the office (issue 143). Codex's preset when it has one. */
export function asksNothing(s: Pick<Session, 'permissionMode' | 'codexMode'>): boolean {
  const mode = s.codexMode ?? s.permissionMode;
  return mode === 'bypassPermissions' || mode === 'full-access';
}

/** "Claude Code" or "Codex". */
export function aiLabel(ai: Ai): string {
  return ai === 'codex' ? 'Codex' : 'Claude Code';
}

const SVG = 'http://www.w3.org/2000/svg';

/** Claude Code: amber cross. Codex: turquoise square marked with a prompt. 12 × 12, crisp at 1x and 2x. */
export function aiIcon(ai: Ai): SVGSVGElement {
  const svg = document.createElementNS(SVG, 'svg');
  svg.setAttribute('viewBox', '0 0 12 12');
  svg.setAttribute('width', '12');
  svg.setAttribute('height', '12');
  svg.setAttribute('class', `ai-icon ai-${ai}`);
  svg.setAttribute('aria-hidden', 'true');
  const path = (d: string, attrs: Record<string, string>): void => {
    const p = document.createElementNS(SVG, 'path');
    p.setAttribute('d', d);
    for (const [k, v] of Object.entries(attrs)) p.setAttribute(k, v);
    svg.append(p);
  };
  // The colours come from the stylesheet (--ai-claude, --ai-codex in web/src/styles/tokens.css), not from the code.
  if (ai === 'codex') {
    path('M2.5 1h7A1.5 1.5 0 0 1 11 2.5v7A1.5 1.5 0 0 1 9.5 11h-7A1.5 1.5 0 0 1 1 9.5v-7A1.5 1.5 0 0 1 2.5 1z', { class: 'ai-fill' });
    path('M3.5 4l2.25 2-2.25 2M6.5 8.5H9', { class: 'ai-ink' });
  } else {
    path('M4.75 1h2.5v3.75H11v2.5H7.25V11h-2.5V7.25H1v-2.5h3.75z', { class: 'ai-fill' });
  }
  return svg;
}
