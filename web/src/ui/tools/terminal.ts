// The terminal of the tools' dock: the person's own shell, started by the engine in a project's folder (the project of the conversation
// shown, else the one picked), for a command that has nothing to do with the agent: a build, git, a server. The same view as a
// conversation's terminal (conversation/terminal-view.ts), so the same rules: the engine's cleaned bytes only, keys only from real
// events, and every write within a second of an input the native host saw. Started on the person's gesture only, never on its own;
// closed with its tab or when the shell exits. Not in the demo: a real prompt shows real names.
import type { Client } from '../../core/client.ts';
import { clear, h } from '../../core/dom.ts';
import { t } from '../../core/i18n.ts';
import { offeredProjects, reasonText } from '../../core/util.ts';
import { createTerminalView, type TerminalView } from '../../conversation/terminal-view.ts';
import { glyph } from '../glyphs.ts';
import { tbButton } from '../tb-button.ts';
import type { DockTool } from '../tooldock.ts';

interface Shell { id: string; projectId: string; name: string }

export function createTerminal(d: { client: Client; setTyping(on: boolean): void; shownProject(): string | null }): { tool: DockTool } {
  const { client } = d;
  const view: TerminalView = createTerminalView({
    client, setTyping: (on) => d.setTyping(on), leave: () => (document.activeElement as HTMLElement | null)?.blur(),
    notice: (text) => say(text), files: () => say(t('terminal.no_files')),
  });
  // A view starts hidden (the conversation shows its own when a process runs): here the screen around it shows it or not.
  view.el.hidden = false;
  const tabs = h('div', { class: 'tt-tabs', role: 'tablist', aria: { label: t('terminal.name') } });
  const project = h('select', { class: 'tt-project', aria: { label: t('terminal.project') } });
  const add = tbButton(t('terminal.new'), 'plus', () => void start());
  const note = h('p', { class: 'tt-note', role: 'status' });
  note.hidden = true;
  const empty = h('div', { class: 'tt-empty' }, h('p', { text: t('terminal.empty') }), h('button', { class: 'btn primary', type: 'button', on: { click: () => void start() } }, glyph('terminal'), h('span', { text: t('terminal.start') })));
  const screen = h('div', { class: 'tt-screen' }, view.el);
  const body = h('div', { class: 'tt' }, tabs, note, empty, screen);
  screen.hidden = true;
  const shells: Shell[] = [];
  let current: string | null = null;
  let shown = false;
  /** A shell is being started: another click (a double click, New and the empty screen's button) starts no second one. */
  let starting = false;

  function say(text: string | null): void { note.hidden = text === null; note.textContent = text ?? ''; }

  /** The projects a shell can start in: the person's own, as New session offers them (a folder that still exists, outside temporary
   *  places), the latest used first; the shown conversation's project, else the one picked before, else the latest. */
  function paintProjects(): void {
    const want = d.shownProject() ?? project.value;
    clear(project);
    for (const p of offeredProjects(client.model.projects.values())) project.append(h('option', { attrs: { value: p.id }, text: p.name }));
    if (want !== null && [...project.options].some((o) => o.value === want)) project.value = want;
    project.disabled = project.options.length === 0;
    add.disabled = project.disabled;
  }

  function paintTabs(): void {
    clear(tabs);
    for (const s of shells) {
      const on = s.id === current;
      const tab = h('button', { class: `tt-tab${on ? ' on' : ''}`, type: 'button', role: 'tab', aria: { selected: String(on) }, on: { click: () => void show(s.id) } }, h('span', { text: s.name }));
      const close = h('button', { class: 'tt-x', type: 'button', title: t('terminal.close'), aria: { label: `${t('terminal.close')} · ${s.name}` }, on: { click: (e: MouseEvent) => { e.stopPropagation(); void stop(s.id); } } }, glyph('close'));
      tabs.append(h('div', { class: 'tt-t' }, tab, close));
    }
    tabs.hidden = shells.length === 0;
    empty.hidden = shells.length > 0;
    screen.hidden = shells.length === 0;
  }

  async function start(): Promise<void> {
    // The demo's projects have no folder, and a real prompt would show real names: no shell there.
    if (client.model.demo?.active === true) { say(t('terminal.demo')); return; }
    if (starting) return;
    paintProjects();
    const projectId = project.value;
    if (projectId === '') { say(t('terminal.no_project')); return; }
    say(null);
    starting = true;
    try {
      const r = await client.request<{ shellId: string }>('shell.open', { projectId });
      const name = client.model.projects.get(projectId)?.name ?? t('terminal.name');
      shells.push({ id: r.shellId, projectId, name: shells.some((s) => s.name === name) ? `${name} ${shells.filter((s) => s.projectId === projectId).length + 1}` : name });
      await show(r.shellId);
    } catch (e) {
      say(reasonText(e) ?? t('terminal.failed'));
    } finally {
      starting = false;
    }
  }

  async function show(id: string): Promise<void> {
    current = id;
    paintTabs();
    if (!shown) return;
    await view.open(id, false, 'shell');
    view.focus();
  }

  async function stop(id: string): Promise<void> {
    const i = shells.findIndex((s) => s.id === id);
    if (i < 0) return;
    shells.splice(i, 1);
    if (current === id) { view.close(); current = shells[Math.max(0, i - 1)]?.id ?? null; }
    paintTabs();
    void client.request('shell.close', { shellId: id }).catch(() => undefined);
    if (current !== null && shown) await show(current);
  }

  // The screen's frames (the view keeps those of its own subscription); a shell that ended (it exited, or the engine stopped it)
  // leaves its tab.
  client.bus.on('stream', ({ type, data }) => {
    const payload = (data as { data?: Record<string, unknown> }).data;
    if (payload === undefined) return;
    if (type === 'terminal.frame') { view.frame(payload); return; }
    if (type !== 'shell.closed') return;
    const id = payload.shellId;
    if (typeof id === 'string' && shells.some((s) => s.id === id)) void stop(id);
  });

  // Connected again: the engine ended this connection's shells with it. Their tabs go; the dock offers to start one again.
  client.bus.on('snapshot', () => {
    if (shells.length === 0) return;
    shells.length = 0;
    current = null;
    view.close();
    paintTabs();
  });

  const tool: DockTool = {
    id: 'terminal', name: t('terminal.name'), tip: t('dock.tip.terminal'), glyph: 'terminal', head: [project, add], body, floats: true, hold: (on) => view.hold(on),
    shown: (on) => {
      shown = on;
      if (!on) { view.close(); return; }
      paintProjects();
      if (current !== null) void show(current);
    },
  };
  return { tool };
}
