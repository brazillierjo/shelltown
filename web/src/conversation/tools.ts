// The conversation panel's tools, at the right of its header, and its "More" menu. Apart from index.ts because each button also
// shows the state of what it opens (pressed, a count), and the menu mirrors the buttons it stands in for.
import type { Session } from '../../../shared/protocol/protocol.d.ts';
import { h } from '../core/dom.ts';
import { t } from '../core/i18n.ts';
import { archivePlan } from '../ui/archive-model.ts';
import { bindMenu } from '../ui/menu.ts';
import { pixelGlyph as glyph, type PixelGlyphName as GlyphName } from '../ui/pixel-glyphs.ts';
import type { OpenIn } from './open-in.ts';
import { P } from './page-strings.ts';
import type { PersonaPanel } from './persona.ts';

/** A tool of the header: an icon button, and the same action as a row of the "More" menu when the header is narrow. */
interface Tool { btn: HTMLButtonElement; row: HTMLButtonElement | null }

/** What each button does. */
export interface ToolsDeps {
  review(tab: 'files' | 'deliverables'): void;
  search(): void;
  handover(): void;
  knowledge(): void;
  capabilities(): void;
  journal(): void;
  exportMarkdown(): void;
  /** The title's rename; Enter or Escape there give the focus back to `back` (the "More" button). */
  rename(back: HTMLElement): void;
  archive(): void;
  /** "Enlarge", and back beside the stage. */
  enlarge(): void;
  /** "Pop out": a window floating over the office, and back docked beside it. */
  popOut(): void;
  close(): void;
  /** "Open in…" and the persona panel bring their own buttons. */
  openIn: OpenIn;
  persona: PersonaPanel;
  /** The header and the window: the menu opens under the one and scrolls within the other. */
  head(): HTMLElement;
  win(): HTMLElement;
}

export interface Tools {
  /** The buttons, for the header's right. */
  el: HTMLElement;
  /** The "More" menu, for the window. */
  menu: HTMLElement;
  /** The search's button: the search panel shows on it whether it is open. */
  searchButton: HTMLButtonElement;
  /** The session changed: the handover needs a project, Archive what the engine can take, "Open in…" follows. */
  paint(s: Session): void;
  /** The review opened, closed or changed tab, or knows a count: its two buttons follow. */
  paintReview(state: { open: boolean; tab: string; files: number | null; deliverables: number | null }): void;
  /** The raw log opened or closed. */
  pressJournal(open: boolean): void;
  /** Over the whole window ("Enlarge"), popped out or beside the stage: the buttons say the way back. */
  paintMode(m: 'docked' | 'cover' | 'float'): void;
  closeMore(refocus?: boolean): void;
  moreOpen(): boolean;
}

export function createTools(d: ToolsDeps): Tools {
  const { openIn, persona: personaPanel } = d;
  // Header tools: the review tools, "Open in…", the handover and Archive are icons with a tooltip; every other tool is a named row of
  // the "More" menu (its button stays in the page, hidden, for its pressed state).
  const moreMenu = h('div', { class: 'cw-openin cw-moremenu', role: 'menu', aria: { label: P('more') } });
  const iconBtn = (label: string, g: GlyphName, on: () => void): HTMLButtonElement => h('button', { class: 'cw-ibtn', type: 'button', title: label, aria: { label }, on: { click: on } }, glyph(g, 'gl main'));
  // The tools of the menu: a row shows the state of its (hidden) button, search or raw log open, when the menu opens.
  const menuTools: Tool[] = [];
  /** `name`: the menu row's short name, when the tooltip (`label`) is a sentence. */
  const tool = (label: string, g: GlyphName, on: () => void, secondary: boolean, own?: HTMLButtonElement, name = label): Tool => {
    const btn = own ?? iconBtn(label, g, on);
    if (!secondary) return { btn, row: null };
    btn.classList.add('cw-sec');
    const row = h('button', { class: 'cw-mi', type: 'button', role: 'menuitem', title: label === name ? undefined : label, on: { click: () => { closeMore(false); on(); } } }, glyph(g, 'gl'), h('span', { text: name }));
    moreMenu.append(row);
    menuTools.push({ btn, row });
    return { btn, row };
  };
  const showTool = (x: Tool, on: boolean): void => { x.btn.hidden = !on; if (x.row !== null) x.row.hidden = !on; };
  const btnReview = iconBtn(P('review'), 'layers', () => d.review('files'));
  const reviewCount = h('span', { class: 'cw-count', aria: { hidden: 'true' } });
  reviewCount.hidden = true;
  btnReview.append(reviewCount);
  btnReview.setAttribute('aria-pressed', 'false');
  const btnDeliv = iconBtn(P('deliverables'), 'file-plus', () => d.review('deliverables'));
  const delivCount = h('span', { class: 'cw-count', aria: { hidden: 'true' } });
  delivCount.hidden = true;
  btnDeliv.append(delivCount);
  btnDeliv.setAttribute('aria-pressed', 'false');
  const tHand = tool(t('handover.open'), 'swap', () => d.handover(), false);
  tHand.btn.setAttribute('aria-haspopup', 'dialog');
  const tSearch = tool(P('search'), 'search', () => d.search(), true);
  const btnSearch = tSearch.btn;
  btnSearch.setAttribute('aria-keyshortcuts', 'Meta+F');
  const tKnow = tool(t('knowledge.open'), 'book', () => d.knowledge(), true, undefined, t('knowledge.title'));
  const tCaps = tool(t('capabilities.open'), 'toolbox', () => d.capabilities(), true, undefined, t('capabilities.title'));
  // The persona panel owns its button (its pressed state); the menu row toggles the same panel.
  const tPersona = tool(personaPanel.button.title, 'person', () => personaPanel.toggle(), true, personaPanel.button);
  const tJournal = tool(P('journal'), 'journal', () => d.journal(), true);
  const tExport = tool(P('exportMd'), 'copy', () => d.exportMarkdown(), true);
  // Last, apart from the tools, what changes the conversation itself: Rename (the title's own rename, which a double-click also
  // starts), then Archive: the agent leaves the floor (the HUD asks first when its CLI still runs, and offers Undo), also an icon of
  // the header.
  const btnMore = h('button', { class: 'cw-ibtn cw-more', type: 'button', title: P('more'), aria: { label: P('more') } }, glyph('more', 'gl main'));
  const renameRow = h('button', { class: 'cw-mi end', type: 'button', role: 'menuitem', title: P('rename'), on: { click: () => { closeMore(false); d.rename(btnMore); } } }, glyph('pencil', 'gl'), h('span', { text: P('renameRow') }));
  const btnArchive = iconBtn(t('archive.this'), 'archive', () => d.archive());
  const archiveRow = h('button', { class: 'cw-mi', type: 'button', role: 'menuitem', on: { click: () => { closeMore(false); d.archive(); } } }, glyph('archive', 'gl'), h('span', { text: t('archive.do') }));
  moreMenu.append(renameRow, archiveRow);
  btnMore.setAttribute('aria-haspopup', 'menu');
  btnMore.setAttribute('aria-expanded', 'false');
  const btnRead = iconBtn(P('readMode'), 'expand', () => d.enlarge());
  btnRead.append(glyph('collapse', 'gl alt'));
  const btnPop = iconBtn(P('popOut'), 'popout', () => d.popOut());
  btnPop.append(glyph('dock', 'gl alt'));
  const btnClose = iconBtn(P('close'), 'close', () => d.close());
  const el = h('div', { class: 'cw-btns' }, btnReview, btnDeliv, btnSearch, openIn.button, tHand.btn, tKnow.btn, tCaps.btn, tPersona.btn, tJournal.btn, tExport.btn, btnArchive, btnMore,
    h('span', { class: 'cw-sep', aria: { hidden: 'true' } }), btnPop, btnRead, btnClose);

  const paintReviewButton = (btn: HTMLElement, badge: HTMLElement, on: boolean, name: string, n: number | null): void => {
    btn.classList.toggle('on', on);
    btn.setAttribute('aria-pressed', String(on));
    const label = n === null ? name : `${name} (${n})`;
    btn.title = label;
    btn.setAttribute('aria-label', label);
    badge.hidden = n === null || n === 0;
    badge.textContent = n === null ? '' : String(n);
  };

  const more = bindMenu({
    button: btnMore, menu: moreMenu, rows: () => [...moreMenu.querySelectorAll<HTMLElement>('.cw-mi:not([hidden])')],
    place: () => {
      for (const { btn, row } of menuTools) {
        const pressed = btn.getAttribute('aria-pressed');
        row?.classList.toggle('on', pressed === 'true' || btn.classList.contains('on'));
        if (pressed !== null) { row?.setAttribute('role', 'menuitemcheckbox'); row?.setAttribute('aria-checked', pressed); }
      }
      openIn.close(false);
      const head = d.head();
      moreMenu.style.top = `${head.offsetHeight - 4}px`;
      // A small window: the menu scrolls inside the window rather than past its bottom edge.
      moreMenu.style.maxHeight = `${Math.max(120, d.win().clientHeight - head.offsetHeight - 6)}px`;
    },
  });
  const closeMore = more.close;

  return {
    el,
    menu: moreMenu,
    searchButton: btnSearch,
    paint(s) {
      // The engine says why a conversation cannot be handed over (a discussion, say) when the dialog asks for the note.
      showTool(tHand, s.projectId !== null);
      archiveRow.hidden = btnArchive.hidden = archivePlan(s) === null;
      openIn.refresh(s);
    },
    paintReview({ open, tab, files, deliverables }) {
      paintReviewButton(btnReview, reviewCount, open && tab !== 'deliverables', P('review'), files);
      paintReviewButton(btnDeliv, delivCount, open && tab === 'deliverables', P('deliverables'), deliverables);
    },
    pressJournal(open) { tJournal.btn.classList.toggle('on', open); tJournal.btn.setAttribute('aria-pressed', String(open)); },
    paintMode(m) {
      btnRead.title = m === 'cover' ? P('exitRead') : P('readMode');
      btnRead.setAttribute('aria-label', btnRead.title);
      btnRead.classList.toggle('on', m === 'cover');
      btnPop.title = m === 'float' ? P('dockBack') : P('popOut');
      btnPop.setAttribute('aria-label', btnPop.title);
      btnPop.classList.toggle('on', m === 'float');
      btnPop.hidden = m === 'cover';
    },
    closeMore,
    moreOpen: () => !moreMenu.hidden,
  };
}
