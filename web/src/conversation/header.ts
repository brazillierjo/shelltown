// Who and where, in the conversation panel's header: the portrait, the AI, the title (renamed in place), the role, the
// project and the branch, the task list and the handovers. Apart from index.ts because each part is read from the session or asked
// of the engine on its own, and the whole is repainted at every change of the session.
import type { AppEvents } from '../core/appcontext.ts';
import type { Bus } from '../core/bus.ts';
import type { HandoverLink, Session, SessionDetails } from '../../../shared/protocol/protocol.d.ts';
import type { Client } from '../core/client.ts';
import { aiIcon, aiLabel, aiOf, type Ai } from '../core/ai.ts';
import { clear, h } from '../core/dom.ts';
import { t } from '../core/i18n.ts';
import { lookToArray, roleOf } from '../sim/persona.ts';
import { openCount } from '../ui/feedback.ts';
import { linkLine } from '../ui/handover-model.ts';
import { pixelGlyph as glyph, type PixelGlyphName as GlyphName } from '../ui/pixel-glyphs.ts';
import { renamedTitle, renameFieldKey, startsRename } from './header-model.ts';
import { P } from './page-strings.ts';
import type { Portrait } from './portrait.ts';
import { clip, neutralize } from './safe.ts';

export interface HeaderDeps {
  client: Client;
  events: Bus<AppEvents>;
  portrait: Portrait | null;
  /** The open session, or null; the open session's record. */
  current(): string | null;
  session(): Session | undefined;
  /** Says a failed rename in the strip. */
  flash(text: string, tone?: 'bad'): void;
  /** Opens another conversation (a handover's link). */
  open(sessionId: string): void;
}

export interface Header {
  /** The portrait's box, for the head's left. */
  portraitBox: HTMLElement;
  /** The title line, the subtitle and the handovers, beside the portrait. */
  id: HTMLElement;
  /** The task list, which the subtitle's chip unfolds under the head. */
  todos: HTMLElement;
  /** The session changed: its name, portrait, role, project and branch; the handovers again when a reviewer finished answering. */
  paint(s: Session): void;
  /** Handover links of the open conversation. Titles are the other conversation's: set as text. */
  paintLinks(sessionId: string): Promise<void>;
  /** The agent's task list: a "2/5" chip that expands the list. */
  paintTodos(d: SessionDetails): void;
  /** Another conversation shows, or none: the task list and a rename in progress go with the one that was shown. */
  forget(): void;
  /** The title turns into its rename field (the "More" menu's Rename); Enter or Escape give the focus back to `back`. */
  rename(back: HTMLElement): void;
}

export function createHeader(d: HeaderDeps): Header {
  const { client, events, portrait } = d;
  const portraitBox = h('div', { class: 'cw-portrait', aria: { hidden: 'true' } });
  if (portrait !== null) portraitBox.append(portrait.canvas);
  // The title renames the session: a double-click, or Enter or F2 once Tab has brought the focus to it (a button to a screen reader,
  // "Rename" and its name); the "More" menu has the same Rename.
  const title = h('div', { class: 'cw-title', role: 'button', tabindex: 0, title: P('rename'), aria: { keyshortcuts: 'F2' } });
  title.addEventListener('dblclick', () => startRename(title));
  title.addEventListener('keydown', (e) => { if (startsRename(e)) { e.preventDefault(); startRename(title); } });
  // Role chosen for the agent ("Architect"…), next to the title.
  const roleBadge = h('span', { class: 'role-badge' });
  roleBadge.hidden = true;
  // Under the title, one discreet line: where the work is (project, branch) and the agent's task list. The state is said once, by the
  // status bar under a live terminal or by the placard's title.
  const chipAi = h('span', { class: 'chip-i' });
  const chipProject = h('span', { class: 'chip-i' });
  const chipBranch = h('span', { class: 'chip-i' });
  const chipTodos = h('button', { class: 'chip-i chip-todos', type: 'button', on: { click: () => { todoList.hidden = !todoList.hidden; } } });
  chipTodos.hidden = true;
  const subtitle = h('div', { class: 'cw-sub' }, chipAi, chipProject, chipBranch, chipTodos);
  const todoList = h('ul', { class: 'cw-todos' });
  todoList.hidden = true;
  // Handovers this conversation took part in (issue #42): one link to each conversation the work went to or came from.
  const linksBox = h('div', { class: 'cw-links' });
  linksBox.hidden = true;
  // The AI's pictogram next to the title, its name in a tooltip.
  const aiBox = h('span', { class: 'cw-ai' });
  let aiShown: Ai | null = null;
  const id = h('div', { class: 'cw-id' }, h('div', { class: 'cw-tline' }, aiBox, title, roleBadge), subtitle, linksBox);

  const nameOf = (s: Session): string => neutralize(s.title ?? t('card.untitled'));
  /** The open conversation continues another one: it has a feedback button, refreshed when it finishes a turn. */
  let feedbackWanted = false;
  let lastState: string | null = null;

  function paint(s: Session): void {
    const name = nameOf(s);
    title.textContent = name;
    title.setAttribute('aria-label', P('renameTitle', { title: name }));
    // A reviewer that just finished answering has new points to hand back.
    const open = d.current();
    if (feedbackWanted && s.state === 'idle' && lastState !== null && lastState !== 'idle' && open !== null) void paintLinks(open);
    lastState = s.state;
    // Always the agent's own portrait: its assistants are not spoken to (a click on one opens this conversation).
    portrait?.setSeed(s.appearanceSeed);
    portrait?.setLook?.(s.persona?.look != null ? lookToArray(s.persona.look) : null);
    const role = roleOf(s);
    roleBadge.hidden = role === null;
    roleBadge.textContent = role === null ? '' : neutralize(role);
    paintContext(s);
  }

  async function paintLinks(sessionId: string): Promise<void> {
    clear(linksBox);
    linksBox.hidden = true;
    let links: HandoverLink[] = [];
    try { links = (await client.request<{ links: HandoverLink[] }>('handover.links', { sessionId })).links; } catch { return; }
    if (d.current() !== sessionId) return;
    for (const l of links) {
      const b = h('button', { class: 'cw-hlink', type: 'button', title: linkLine(l, t), on: { click: () => d.open(l.sessionId) } }, aiIcon(l.agent), h('span', { text: neutralize(linkLine(l, t)) }));
      linksBox.append(b);
    }
    // A reviewer: a conversation whose first link with another is "continued from" it. The one that gets feedback back has links both
    // ways too, but its first link was the handover it made.
    feedbackWanted = links.some((l) => l.direction === 'from' && links.every((o) => o.sessionId !== l.sessionId || o.at >= l.at));
    if (feedbackWanted) {
      const label = h('span', { text: t('handback.open_none') });
      linksBox.append(h('button', { class: 'cw-link cw-feedback', type: 'button', title: t('handback.title'), aria: { haspopup: 'dialog' }, on: { click: () => events.emit('open-feedback', { sessionId }) } }, label));
      void openCount(client, sessionId).then((n) => { if (d.current() === sessionId && n !== null) label.textContent = n > 0 ? t('handback.open', { n }) : t('handback.open_none'); });
    }
    linksBox.hidden = links.length === 0 && !feedbackWanted;
  }

  /** The rename in progress, if any: dropped (`false`) or confirmed. */
  let renaming: ((commit: boolean) => void) | null = null;

  function paintTodos(details: SessionDetails): void {
    const todos = details.todos;
    chipTodos.hidden = todos.length === 0;
    clear(todoList);
    todoList.hidden = true;
    if (todos.length === 0) return;
    const done = todos.filter((x) => x.state === 'done').length;
    chipTodos.textContent = `${P('todos')} ${done}/${todos.length}`;
    chipTodos.title = P('todos');
    for (const x of todos) todoList.append(h('li', { class: `td ${x.state}`, text: neutralize(clip(x.text, 160)) }));
  }

  /** Rename the session: the title turns into a field; Enter confirms, Escape cancels, and both give the focus back to `back` (the
   *  title, or the "More" button the menu's row was under). The focus leaving the field confirms it where the focus went. */
  function startRename(back: HTMLElement): void {
    const sid = d.current();
    const s = sid === null ? undefined : d.session();
    if (sid === null || s === undefined || renaming !== null) return;
    // `data-own-escape`: the panel leaves Escape to this field (escape-model.ts), which cancels the rename with it.
    const input = h('input', { class: 'cw-rename', type: 'text', attrs: { maxlength: '120', 'aria-label': P('rename'), spellcheck: 'false', 'data-own-escape': '' } });
    input.value = s.title ?? '';
    title.hidden = true;
    title.after(input);
    input.focus();
    input.select();
    const finish = (commit: boolean, refocus = false): void => {
      if (renaming !== finish) return;
      renaming = null;
      const value = renamedTitle(input.value, s.title);
      input.remove();
      title.hidden = false;
      if (refocus) back.focus();
      if (commit && value !== null) void client.request('session.rename', { sessionId: sid, title: value }).catch(() => d.flash(P('renameFailed'), 'bad'));
    };
    input.addEventListener('keydown', (e) => {
      e.stopPropagation();
      const k = renameFieldKey(e);
      if (k === null) return;
      e.preventDefault();
      finish(k === 'save', true);
    });
    input.addEventListener('blur', () => finish(true));
    renaming = finish;
  }

  /** Where the work is: the CLI, the project and the branch, each value named on hover. The CLI is said in words, Claude Code as Codex
   *  (issue 146). */
  function paintContext(s: Session): void {
    const project = s.projectId !== null ? client.model.projects.get(s.projectId) : undefined;
    const set = (el: HTMLElement, label: string, value: string | null, g?: GlyphName): void => {
      el.hidden = value === null; clear(el);
      if (value === null) return;
      el.title = label;
      if (g !== undefined) el.append(glyph(g, 'gl mi'));
      el.append(h('span', { class: 'sr-only', text: `${P('labelPair', { label, value: '' }).trimEnd()} ` }), document.createTextNode(value));
    };
    const ai = aiOf(s);
    if (aiShown !== ai) { aiShown = ai; clear(aiBox); aiBox.append(aiIcon(ai)); }
    aiBox.title = aiLabel(ai);
    set(chipAi, P('ai'), aiLabel(ai));
    set(chipProject, P('project'), project !== undefined ? neutralize(project.name) : null);
    set(chipBranch, P('branch'), s.branch !== null ? neutralize(clip(s.branch, 40)) : null, 'branch');
  }

  function forget(): void {
    renaming?.(false);
    chipTodos.hidden = true;
    clear(todoList);
    todoList.hidden = true;
  }

  return { portraitBox, id, todos: todoList, paint, paintLinks, paintTodos, forget, rename: startRename };
}
