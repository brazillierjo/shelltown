// The scaffold the project panels share (capabilities, project knowledge): the button that opens them, their place in the
// tools' panel (side-panel.ts) with a "read again" button, the project selector, the stale-answer ticket, and a reload when the demo
// starts or stops. What a panel shows is its own: it gives `load` and fills `body`.
import type { Client } from '../core/client.ts';
import { clear, h } from '../core/dom.ts';
import { t, type Key } from '../core/i18n.ts';
import { selectableProjects } from './capabilities-model.ts';
import { panelProject } from './project-panel-model.ts';
import { glyph, type GlyphName } from './glyphs.ts';
import type { SidePanel, SideTool } from './side-panel.ts';

export interface ProjectPanelOptions {
  side: SidePanel;
  client: Client;
  /** Its class in the tools' panel (`cappop`, `knpop`), for its own styles. */
  cls: string;
  icon: GlyphName;
  words: { open: Key; title: Key; close: Key; refresh: Key; scope: Key; reading: Key };
  /** Label of a first "no project" choice (the person's own configuration). Absent: a project is required. */
  ownOption?: Key;
  /** Elements between the selector and the body (notes, search, filters). */
  between?: HTMLElement[];
  /** Clears what the panel keeps for one opening. */
  reset(): void;
  /** Asks the engine for what the panel shows, for `projectId` and `sessionId`. Call `panel.begin()` first and `panel.current(n)` after the answer. */
  load(): void;
  /** The person chose another project in the selector. Default: reset, then load. */
  onProject?(): void;
  /** The panel closed: let go of what it holds. */
  onClose?(): void;
}

export interface ProjectPanel {
  button: HTMLButtonElement;
  body: HTMLElement;
  projectId: string | null;
  sessionId: string | null;
  isOpen(): boolean;
  /** Opens for the project and session already set on the panel. */
  show(from: HTMLElement | null): void;
  close(refocus?: boolean): void;
  /** A new request starts: returns its ticket and makes the earlier ones stale. */
  begin(): number;
  /** The answer to ticket `n` is still wanted (the panel is open and nothing newer started). */
  current(n: number): boolean;
  /** Fills the selector again (projects come and go, the demo has its own) and keeps the chosen project when it is still there. */
  fillProjects(): void;
}

export function mountProjectPanel(o: ProjectPanelOptions): ProjectPanel {
  const { side, client, words } = o;
  let ticket = 0;

  const button = h('button', { class: 'btn icon', type: 'button', aria: { label: t(words.open), expanded: 'false' }, title: t(words.open), on: { click: () => (side.showing(tool) ? api.close() : fromButton()) } }, glyph(o.icon));
  const refreshBtn = h('button', { class: 'cw-ibtn', type: 'button', aria: { label: t(words.refresh) }, title: t(words.refresh), on: { click: () => o.load() } }, glyph('clock'));
  const select = h('select', { class: 'capscope', aria: { label: t(words.scope) }, on: { change: () => { api.projectId = select.value === '' ? null : select.value; (o.onProject ?? (() => { o.reset(); o.load(); }))(); } } });
  const body = h('div', { class: 'capbody', attrs: { 'aria-live': 'polite' } });
  // Leaving the tools' panel (closed, or another tool took its place): what this opening held goes.
  const tool: SideTool = {
    cls: o.cls, top: [select, ...(o.between ?? [])], body, actions: [refreshBtn], closeLabel: t(words.close),
    onClose(): void {
      ticket += 1;
      button.setAttribute('aria-expanded', 'false');
      clear(body);
      o.onClose?.();
    },
  };

  // From its own button a panel shows the person's own configuration (capabilities) or the project chosen last (knowledge).
  function fromButton(): void {
    api.sessionId = null;
    if (o.ownOption !== undefined) api.projectId = null;
    api.show(button);
  }

  const api: ProjectPanel = {
    button, body, projectId: null, sessionId: null,
    isOpen: () => side.showing(tool),
    begin: () => ++ticket,
    current: (n) => n === ticket && side.showing(tool),
    fillProjects(): void {
      clear(select);
      if (o.ownOption !== undefined) { const own = h('option', { text: t(o.ownOption) }); own.value = ''; select.append(own); }
      const ids: string[] = [];
      for (const p of selectableProjects(client.model.projects.values(), client.model.demo?.active === true)) { const opt = h('option', { text: p.name }); opt.value = p.id; select.append(opt); ids.push(p.id); }
      api.projectId = panelProject({ own: o.ownOption !== undefined, sessionId: api.sessionId, projectId: api.projectId, options: ids });
      // A conversation without a project (a discussion): the selector says so instead of showing another project.
      if (o.ownOption === undefined && api.projectId === null && api.sessionId !== null) { const none = h('option', { text: t('project.none') }); none.value = ''; none.disabled = true; select.prepend(none); }
      select.value = api.projectId ?? '';
    },
    show(from): void {
      side.show(tool, t(words.title), o.icon, from ?? button);
      o.reset();
      api.fillProjects();
      button.setAttribute('aria-expanded', 'true');
      clear(body);
      body.append(h('p', { class: 'memnote', text: t(words.reading) }));
      o.load();
    },
    close(refocus = true): void {
      if (side.showing(tool)) side.close(refocus);
    },
  };
  // The demo started or stopped under the panel: another world, read again. A snapshot is not a reason (it also arrives on every
  // reconnection): the refresh button is.
  client.bus.on('demo', () => { if (side.showing(tool)) { o.reset(); api.fillProjects(); o.load(); } });
  return api;
}
