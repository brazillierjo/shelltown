// The artifacts of the tools' dock: the pages Claude Code published on claude.ai from the conversations here (its `Artifact` tool),
// newest first. One opens in Shelltown's own browser, in the dock (issue 120); a page there that asks for a password offers the way to
// the person's own browser. Codex publishes none, and the list says so. Titles come from
// transcripts: shown as text only. Read again each time the list is shown.
import type { Deliverable, ProjectDeliverable } from '../../../../shared/protocol/protocol.d.ts';
import type { Client } from '../../core/client.ts';
import { aiOf } from '../../core/ai.ts';
import { h, redraw } from '../../core/dom.ts';
import { duration, t } from '../../core/i18n.ts';
import { glyph } from '../glyphs.ts';
import { tbButton } from '../tb-button.ts';
import type { DockTool } from '../tooldock.ts';
import { artifactRows, type ArtifactRow } from './artifacts-model.ts';

export function createArtifacts(d: { client: Client; shown(): string | null; open(url: string): void }): { tool: DockTool } {
  const { client } = d;
  const note = h('p', { class: 'ar-note' });
  const list = h('div', { class: 'ar-list', role: 'list' });
  const body = h('div', { class: 'ar' }, note, list);
  const refresh = tbButton(t('artifacts.refresh'), 'reload', () => void load());

  async function gather(): Promise<{ sessionId: string; sessionTitle: string | null; deliverable: Deliverable }[]> {
    const found: { sessionId: string; sessionTitle: string | null; deliverable: Deliverable }[] = [];
    const asks: Promise<void>[] = [];
    // A project's list covers its conversations; a conversation with no project (a discussion) is read on its own. Codex publishes none.
    for (const p of client.model.projects.values()) {
      asks.push(client.request<{ items: ProjectDeliverable[] }>('project.deliverables', { projectId: p.id })
        .then((r) => { for (const it of r.items) found.push({ sessionId: it.sessionId, sessionTitle: it.sessionTitle, deliverable: it.deliverable }); }, () => undefined));
    }
    for (const s of client.model.sessions.values()) {
      if (s.archived || s.projectId !== null || aiOf(s) !== 'claude') continue;
      asks.push(client.request<{ deliverables: Deliverable[] }>('session.deliverables', { sessionId: s.id })
        .then((r) => { for (const dl of r.deliverables) found.push({ sessionId: s.id, sessionTitle: s.title, deliverable: dl }); }, () => undefined));
    }
    await Promise.all(asks);
    return found;
  }

  let loading = 0, loadedAt = -Infinity;
  async function load(): Promise<void> {
    const token = ++loading;
    loadedAt = performance.now();
    body.classList.add('busy');
    const rows = artifactRows(await gather());
    if (token !== loading) return;
    body.classList.remove('busy');
    draw(rows);
  }

  function draw(rows: ArtifactRow[]): void {
    redraw(list, () => {
      const shown = d.shown();
      const codexHere = shown !== null && (() => { const s = client.model.sessions.get(shown); return s !== undefined && aiOf(s) === 'codex'; })();
      note.textContent = rows.length === 0 ? t('artifacts.none') : codexHere ? t('artifacts.codex') : t('artifacts.external');
      note.hidden = note.textContent === '';
      const now = Date.now();
      for (const r of rows) {
        const title = r.title ?? t('dash.artifact');
        const sub = [r.sessionTitle ?? t('card.untitled'), duration(Math.max(0, now - r.lastAt))].join(' · ');
        const btn = h('button', { class: 'ar-row', type: 'button', title: r.url === null ? t('artifacts.unavailable') : title, aria: { label: `${title} · ${sub}` },
          on: { click: () => { if (r.url !== null) d.open(r.url); } } },
        glyph('artifact'), h('span', { class: 'ar-t' }, h('span', { class: 'ar-n', text: title }), h('span', { class: 'ar-s', text: sub })));
        btn.disabled = r.url === null;
        list.append(h('div', { role: 'listitem' }, btn));
      }
    });
  }

  const tool: DockTool = {
    id: 'artifacts', name: t('artifacts.name'), tip: t('dock.tip.artifacts'), glyph: 'artifact', head: [h('span', { class: 'td-spring' }), refresh], body,
    shown: (on) => { if (on && performance.now() - loadedAt > 60_000) void load(); },
  };
  return { tool };
}
