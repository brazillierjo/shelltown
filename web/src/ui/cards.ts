// The card of an agent, on hover or on approach: who it is, what it does, its branch and its team, and Write and Archive; an
// assistant's card says whose it is. Apart from index.ts because it holds its own little state (whose card shows, which buttons).
import type { Subagent } from '../../../shared/protocol/protocol.d.ts';
import type { Client, Session } from '../core/client.ts';
import { aiIcon, aiLabel, aiOf } from '../core/ai.ts';
import { clear, h } from '../core/dom.ts';
import { duration, getLang, t, tn, type Key } from '../core/i18n.ts';
import { clampX } from '../core/stage.ts';
import { MAX_RECENT_SHOWN, assistantTitle, parseAssistantId, teamOf } from '../core/team.ts';
import type { PixelWorld as World } from '../pixel/world.ts';
import { archivePlan } from './archive-model.ts';
import { glyph, type GlyphName } from './glyphs.ts';
import { STATE_KEY } from './legend-model.ts';
import { whyNotReply } from './quick.ts';

export interface CardsDeps {
  root: HTMLElement;
  world: World;
  client: Client;
  /** Write: the quick message to this session (quick.ts). */
  write(sessionId: string): void;
  /** The quick message is open: no card meanwhile. */
  writing(): boolean;
  /** Archive, with Undo for a few seconds (archive.ts). */
  archive(sessionId: string): void;
}

export function mountCards(d: CardsDeps): { update(): void } {
  const { root, world, client } = d;
  const card = h('div', { class: 'card', role: 'tooltip' });
  card.hidden = true;
  root.append(card);
  let cardId: string | null = null;
  /** The session whose card shows its buttons (Write, Archive). */
  let cardFor: string | null = null;
  // The card keeps its agent while the pointer reaches the button, otherwise it would vanish with the hover.
  let cardOver = false;
  let lastHover: { id: string; at: number } | null = null;
  const hideCard = (): void => { card.hidden = true; card.classList.remove('in'); cardId = null; cardOver = false; };
  const cardBtn = (cls: string, g: GlyphName, label: string, act: (id: string) => void): HTMLButtonElement => h('button', { class: cls, type: 'button', on: {
    click: () => { if (cardFor !== null) { const sid = cardFor; hideCard(); act(sid); } }, pointerenter: () => { cardOver = true; }, pointerleave: () => { cardOver = false; },
  } }, glyph(g), h('span', { text: label }));
  const qBtn = cardBtn('qbtn', 'message', t('ui.write'), (sid) => d.write(sid));
  // Archive, next to Write: the agent leaves the floor, with Undo for a few seconds.
  const aBtn = cardBtn('qbtn quiet', 'archive', t('archive.do'), (sid) => d.archive(sid));
  /** Card of an assistant: whose assistant it is, its type, what it does, the current tool. */
  function fillAssistantCard(owner: Session, sub: Subagent): void {
    clear(card);
    const name = (owner.title ?? t('card.untitled'));
    card.append(h('div', { class: 'ct', text: t('team.assistantOf').replace('{name}', () => name) }));
    card.append(h('div', { class: `cs st-${sub.state === 'running' ? 'working' : 'idle'}`, text: [t(`team.state.${sub.state}` as Key), sub.background ? t('team.background') : null].filter(Boolean).join(' · ') }));
    const row = (k: Key, v: string | null): void => { card.append(h('div', { class: 'cr' }, h('span', { class: 'k', text: t(k) }), h('span', { class: 'v', text: v ?? t('card.none') }))); };
    row('team.type', sub.type);
    if (sub.state === 'running') row('team.tool', sub.currentTool);
    row('card.since', duration(Date.now() - sub.startedAt));
    card.append(h('div', { class: 'cdesc', text: sub.description !== null && sub.description !== '' ? sub.description : t('team.noDescription') }));
    cardFor = null;
  }
  /** Row of the team list: a dot (brass if the assistant is still working), its type and its description. */
  const teamLine = (sub: Subagent): HTMLElement => h('div', { class: `tm${sub.state === 'running' ? ' on' : ''}`, title: sub.description ?? '' }, h('i'),
    h('span', { text: assistantTitle(sub, 36) || t('team.noDescription') }), sub.background ? h('em', { text: t('team.background') }) : null);
  /** Team block of an agent's card: "Team lead · N assistants", those running, then the recently finished ones apart. */
  function teamBlock(s: Session): void {
    const team = teamOf(s.subagents);
    if (team.total === 0) return;
    const box = h('div', { class: 'team' }, h('div', { class: 'tl', text: tn('team.lead', team.total) }));
    for (const sub of team.running.slice(0, 4)) box.append(teamLine(sub));
    const rest = team.running.length - 4;
    if (rest > 0) box.append(h('div', { class: 'tm more', text: tn('team.more', rest) }));
    if (team.recent.length > 0) {
      box.append(h('div', { class: 'ts', text: t('team.recent') }));
      for (const sub of team.recent.slice(0, MAX_RECENT_SHOWN)) box.append(teamLine(sub));
    }
    card.append(box);
  }
  /** `s`: the session of `id`, or the session an assistant works for. */
  function fillCard(s: Session, id: string): void {
    const asst = parseAssistantId(id);
    const sub = asst === null ? undefined : s.subagents.find((x) => x.id === asst.subagentId);
    if (sub !== undefined) { fillAssistantCard(s, sub); return; }
    clear(card);
    const ai = aiOf(s);
    const ct = h('div', { class: 'ct', text: s.title ?? t('card.untitled') });
    if (ai !== null) { ct.prepend(aiIcon(ai)); ct.title = aiLabel(ai); }
    card.append(ct);
    if (s.persona?.role != null) card.append(h('div', { class: 'role-badge', text: s.persona.role }));
    const cs = h('div', { class: `cs st-${s.state}`, text: t(STATE_KEY[s.state] ?? 'state.unknown') });
    if (ai !== null) cs.append(h('span', { class: 'cai', text: ` · ${aiLabel(ai)}${s.experimental === true ? ` · ${t('experimental')}` : ''}` }));
    card.append(cs);
    // A message Shelltown could not deliver is said on the card too: the conversation window is not always open.
    const undelivered = s.outbox?.failed ?? 0;
    if (undelivered > 0) card.append(h('div', { class: 'bwarn', text: t('card.undelivered', { n: undelivered }) }));
    const row = (k: Key, v: string | null): void => { card.append(h('div', { class: 'cr' }, h('span', { class: 'k', text: t(k) }), h('span', { class: 'v', text: v ?? t('card.none') }))); };
    const bi = world.branchOf(s.id);
    if (bi === undefined) row('card.branch', s.branch ?? null);
    else {
      // Pennant in the branch colour, then the agents sharing it, then the alert for two writing at once.
      const sw = h('span', { class: `bsw${bi.style.swallow ? ' sw' : ''}` });
      sw.style.setProperty('--b', bi.style.color);
      // The agents sharing it are said on the same line ("feat/search · 2 agents"), the full name in the tooltip.
      // A long branch name is cut, never the count.
      const shared = bi.group.length > 1 ? h('span', { class: 'bn', text: `· ${t('card.branchAgents', { n: bi.group.length })}` }) : null;
      card.append(h('div', { class: 'cr' }, h('span', { class: 'k', text: t('card.branch') }), h('span', { class: 'v bv', title: bi.worktree !== null ? `${bi.branch} · ${bi.worktree}` : bi.branch }, sw, h('span', { class: 'bname', text: bi.branch }), shared)));
      if (bi.conflict) card.append(h('div', { class: 'bwarn', text: t('card.branchConflict') }));
    }
    // What it is doing, when that says more than its title.
    const doing = s.activity ?? s.currentTool?.label ?? null;
    if (doing !== null && doing !== '' && doing !== s.title) row('card.task', doing);
    row('card.since', duration(Date.now() - s.startedAt));
    teamBlock(s);
    // Write without opening the conversation: the button if the session receives messages, otherwise the reason, stated plainly.
    // Archive when the engine can take it (a CLI that runs here is stopped first, once confirmed).
    cardFor = s.id;
    const why = whyNotReply(s);
    if (why !== null) card.append(h('div', { class: 'qwhy', text: why }));
    const acts = h('div', { class: 'cacts' });
    if (why === null) acts.append(qBtn);
    if (archivePlan(s) !== null) acts.append(aBtn);
    if (acts.childElementCount > 0) card.append(acts);
  }
  function updateCard(): void {
    const now = performance.now();
    const live = world.hoveredId ?? world.focusedId ?? (world.rig.s > 1.6 ? world.talkPrompt?.id : undefined) ?? null;
    if (live !== null) lastHover = { id: live, at: now };
    const id = live ?? (lastHover !== null && (cardOver || now - lastHover.at < 700) ? lastHover.id : null);
    if (d.writing()) { if (!card.hidden) { card.classList.remove('in'); card.hidden = true; cardId = null; } return; }
    if (id === null || world.selectedId !== null) { if (!card.hidden) { card.classList.remove('in'); card.hidden = true; cardId = null; } return; }
    const info = world.screenOfAgent(id);
    const sess = client.model.sessions.get(parseAssistantId(id)?.sessionId ?? id);
    // A session that just left has nothing to show.
    if (info === undefined || sess === undefined) { card.hidden = true; return; }
    const bk = world.branchOf(id);
    const teamSig = sess.subagents.map((x) => `${x.id}:${x.state}:${x.currentTool ?? ''}:${x.description ?? ''}`).join(',');
    const key = `${id}|${teamSig}|${sess.capabilities.canReply.allowed}|${sess.state}|${bk?.branch}|${bk?.group.length}|${bk?.conflict}|${sess.activity}|${sess.currentTool?.label}|${sess.outbox?.failed ?? 0}|${archivePlan(sess)}|${getLang()}`;
    if (cardId !== key) {
      cardId = key;
      fillCard(sess, id);
    }
    if (card.hidden) { card.hidden = false; void card.offsetWidth; card.classList.add('in'); }
    const w = card.offsetWidth || 220;
    const x = clampX(info.x + 26 * Math.max(1, info.scale * 0.6), w, 12);
    const y = Math.max(12, info.y - 64 * info.scale);
    card.style.transform = `translate(${x.toFixed(0)}px, ${y.toFixed(0)}px)`;
  }
  return { update: updateCard };
}
