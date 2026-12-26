// What an agent did through Shelltown's MCP server, in a short notice over the office (issue #90). The engine applied and saved a
// change of a comfort setting: the page follows it (world, sounds, tools bar) and never writes it back, since every write to the
// engine is the person's own choice. Changes that follow one another make one notice, whose Undo puts each setting back to its
// value before the agent's first change (the same write as Settings, the person's), except one the person changed since. A
// suggestion offers a button that starts the guided tour or the demo: nothing starts by itself. A screen reader hears each notice
// through a live region that stays in the page; the notice waits while the pointer or the keyboard focus is on it. The texts come
// from agent-notice-model.ts.
import type { Client } from '../core/client.ts';
import { clear, h } from '../core/dom.ts';
import { t } from '../core/i18n.ts';
import { prefs } from '../core/prefs.ts';
import { settingsApi } from './settings-native.ts';
import { changesText, follow, merge, nativeWrite, readNotice, suggestionText, undoWrites, written, type AgentNotice, type Changes, type Follower } from './agent-notice-model.ts';

/** How long a notice stays, unless the pointer or the focus rests on it. */
const SHOWN_MS = 10000;

export interface AgentNoticeDeps { root: HTMLElement; client: Client; follower: Follower; tryDemo(always: boolean): void }

export function mountAgentNotice(d: AgentNoticeDeps): void {
  const bar = h('div', { class: 'undo agentnote' });
  bar.hidden = true;
  // Always in the page, visually hidden: a live region inserted with its text is not announced.
  const live = h('div', { class: 'sr-only', role: 'status', aria: { live: 'polite' } });
  d.root.append(bar, live);
  let changes: Changes | null = null;
  let suggestion: AgentNotice | null = null;
  let timer = 0;
  const hide = (): void => { bar.hidden = true; changes = null; suggestion = null; };
  const arm = (): void => { window.clearTimeout(timer); timer = window.setTimeout(hide, SHOWN_MS); };
  const hold = (): void => window.clearTimeout(timer);
  bar.addEventListener('pointerenter', hold);
  bar.addEventListener('pointerleave', () => { if (!bar.contains(document.activeElement)) arm(); });
  bar.addEventListener('focusin', hold);
  bar.addEventListener('focusout', (e) => { if (!bar.contains(e.relatedTarget as Node | null)) arm(); });

  /** Undo: the person's own write of a setting, Settings' path (world, sounds, the engine's copy), or the tools bar's preference. */
  async function write(key: string, value: unknown): Promise<boolean> {
    if (key === 'ui.toolbarFolded') {
      if (typeof value !== 'boolean') return false;
      prefs.setToolbarFolded(value);
      d.follower.restoreToolbar();
      return true;
    }
    const api = settingsApi(), native = nativeWrite(key, value);
    if (api === null || native === null) return false;
    return (await api.set(native.key, native.value)).ok;
  }

  function render(announce: string | null): void {
    clear(bar);
    if (changes !== null) {
      const text = changesText(changes), undo = undoWrites(changes);
      const row = h('div', { class: 'an-row' }, h('span', { class: 'ut', text, title: text }));
      if (undo.length > 0) {
        row.append(h('button', { class: 'btn small', type: 'button', text: t('archive.undo'), on: { click: () => { hide(); for (const [key, previous] of undo) void write(key, previous); } } }));
      }
      bar.append(row);
    }
    if (suggestion !== null) {
      const s = suggestion, text = suggestionText(s);
      bar.append(h('div', { class: 'an-row' }, h('span', { class: 'ut', text, title: text }),
        h('button', { class: 'btn small primary', type: 'button', text: t('agent.start'), on: { click: () => { hide(); d.tryDemo(s.suggestion === 'tour'); } } })));
    }
    if (announce !== null) live.textContent = announce;
    bar.hidden = changes === null && suggestion === null;
    if (!bar.contains(document.activeElement) && !bar.matches(':hover')) arm();
  }

  d.client.bus.on('event', (e) => {
    if (e.name === 'settings.updated' && changes !== null) {
      // A setting the person changed since the agent did is no longer the notice's to undo.
      const values = (e.data as { values?: Record<string, unknown> }).values ?? {};
      let next = changes;
      for (const [key, value] of Object.entries(values)) next = written(next, key, value);
      if (next !== changes) { changes = next; render(null); }
      return;
    }
    if (e.name !== 'mcp.notice') return;
    const n = readNotice(e.data);
    if (n === null) return;
    if (n.kind === 'changed' && n.key !== null) {
      changes = merge(bar.hidden ? null : changes, n);
      follow(n.key, n.value, d.follower);
      render(changesText(changes));
    } else {
      suggestion = n;
      render(suggestionText(n));
    }
  });
}
