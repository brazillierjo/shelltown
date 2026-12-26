// Help: the "?" button of the top-right corner and its panel on the right, over the world. Six folded sections, each read in a few
// seconds: Shelltown in one minute, what the signs mean (the legend), the terminal of Claude Code and of Codex, Shelltown's keys, the
// introduction. The content comes from help-model.ts. Text only: "Show" points at a zone, nothing types into a terminal. At the foot,
// always in view, "Send feedback…" asks the app to open the project's issues (host.ts); a browser tab has no such foot.
import { consumePress } from '../core/press.ts';
import type { SetupInfo } from '../../../shared/protocol/protocol.d.ts';
import { aiIcon, aiLabel } from '../core/ai.ts';
import type { Client } from '../core/client.ts';
import { clear, h, isTextField } from '../core/dom.ts';
import { inNativeHost, sendFeedback } from '../core/host.ts';
import { t, type Key } from '../core/i18n.ts';
import { glyph } from './glyphs.ts';
import { iconCanvas } from './icons.ts';
import { focusBack } from './popup.ts';
import { HELP_BASICS, HELP_CLIS, HELP_SECTIONS, tipsFor, type Cli, type CliHelp, type HelpSectionId, type ShowTarget } from './help-model.ts';
import { LEGEND_KEYS, LEGEND_SECTIONS, type Entry, type Sign } from './legend-model.ts';
import { agentColor } from './toolbar-model.ts';

const FOCUSABLE = 'button:not(:disabled), [href], summary, [tabindex]:not([tabindex="-1"])';
/** Within reach of Tab: not hidden, and not inside a folded section (its summary is). */
const reachable = (el: HTMLElement): boolean => el.closest('[hidden]') === null && (el.tagName === 'SUMMARY' || el.closest('details:not([open])') === null);

/** A few distinct agent colours, drawn from the same function as the toolbar. */
function sampleColors(n: number): string[] {
  const seen: string[] = [];
  for (let seed = 1; seen.length < n && seed < 200; seed++) { const c = agentColor(seed); if (!seen.includes(c)) seen.push(c); }
  return seen;
}

const cap = (s: string): string => s.charAt(0).toUpperCase() + s.slice(1);
/** A key as pressed (`legend.*` names it in the app's language), or a command as typed (a word after "/"). */
const keyEl = (k: string): HTMLElement => (k.length > 1 && k.startsWith('/') ? h('code', { text: k }) : h('kbd', { text: k.startsWith('legend.') ? t(k as Key) : k }));

/** The sign of a legend entry, drawn as in the app. */
function signEl(sign: Sign): HTMLElement {
  const box = h('span', { class: 'lg-sign', aria: { hidden: 'true' } });
  switch (sign.k) {
    case 'dot': box.append(h('span', { class: `lg-dot ${sign.tone}` })); break;
    case 'bubble': {
      // As in the world: "!" for a permission request, "?" for an unknown state, otherwise the tool's pixel icon.
      const mark = sign.tone === 'wait' ? '!' : sign.tone === 'unknown' ? '?' : '';
      box.append(h('span', { class: `bubble k-${sign.tone}` }, mark !== '' ? h('b', { class: 'bm', text: mark }) : iconCanvas(sign.icon ?? 'generic')));
      break;
    }
    case 'glyph': box.append(glyph(sign.name)); break;
    case 'pixel': box.append(iconCanvas(sign.icon)); break;
    case 'ai': box.append(aiIcon(sign.ai)); break;
    case 'colors': for (const c of sampleColors(4)) { const d = h('span', { class: 'lg-shirt' }); d.style.background = c; box.append(d); } break;
    case 'keys': box.classList.add('keys'); box.removeAttribute('aria-hidden'); for (const k of sign.keys) box.append(keyEl(k)); break;
    case 'chip': box.append(h('span', { class: 'lg-chip', text: t(sign.text) })); break;
    case 'plate': box.append(h('span', { class: 'lg-plate', text: '1 ·  !' })); break;
    case 'map': box.append(h('span', { class: 'lg-map' }, h('i'))); break;
    case 'notch': box.append(h('span', { class: 'lg-notch' })); break;
    case 'pennant': for (const c of sampleColors(2)) { const d = h('span', { class: 'lg-pennant' }); d.style.background = c; box.append(d); } break;
    case 'cabinet': box.append(h('span', { class: 'lg-cabinet', text: '7' })); break;
  }
  return box;
}

const txt = (name: string, text: Key): HTMLElement => h('div', { class: 'lg-txt' }, h('b', { text: name }), h('span', { text: t(text) }));
const entryEl = (en: Entry): HTMLElement =>
  h('li', { class: 'lg-entry', attrs: { 'data-entry': en.id } }, signEl(en.sign), txt(en.sign.k === 'ai' ? aiLabel(en.sign.ai) : cap(t(en.name)), en.text));

export interface Help { open(): void; close(): void; toggle(): void; isOpen(): boolean; button: HTMLButtonElement }

/** `onIntro`: "Replay the introduction" (the welcome screens); `onTour`: "Replay the tour" (the demo's guided tour). `show`: points
 *  at a zone. */
export function mountHelp(d: { root: HTMLElement; client: Client; onIntro: () => void; onTour: () => void; show: (to: ShowTarget) => void }): Help {
  const { root, client } = d;
  const title = t('help.title');
  const button = h('button', { class: 'btn icon', type: 'button', aria: { label: t('help.open'), haspopup: 'dialog', expanded: 'false', keyshortcuts: '?' }, title: t('help.open'), on: { click: () => toggle() } }, glyph('question'));

  const closeBtn = h('button', { class: 'btn icon ghost', type: 'button', aria: { label: t('help.close') }, title: t('help.close'), on: { click: () => close() } }, glyph('close'));
  const panel = h('aside', { class: 'legend', role: 'dialog', aria: { label: title }, attrs: { tabindex: '-1' } });
  panel.hidden = true;
  const body = h('div', { class: 'lg-body' });
  panel.append(h('header', { class: 'lg-head' }, glyph('question'), h('h2', { text: title }), closeBtn), body);
  if (inNativeHost()) {
    panel.append(h('footer', { class: 'hp-foot' },
      h('button', { class: 'btn small', type: 'button', on: { click: (e: MouseEvent) => sendFeedback(e) } }, glyph('mail'), h('span', { text: t('help.feedback') })),
      h('p', { text: t('help.feedback.t') })));
  }
  root.append(panel);

  const sections = new Map<HelpSectionId, HTMLDetailsElement>();
  /** Each CLI's list of tips, and what it shows (their ids), so that an unchanged list is not drawn again. */
  const cliLists = new Map<Cli, { help: CliHelp; list: HTMLElement; shown: string | null }>();

  function basics(): HTMLElement {
    return h('ul', { class: 'lg-list hp-basics' }, ...HELP_BASICS.map((b) => {
      const name = t(b.name);
      let show: HTMLButtonElement | null = null;
      if (b.show !== undefined) {
        const to = b.show;
        show = h('button', { class: 'btn small ghost hp-show', type: 'button', text: t('help.show'), aria: { label: `${t('help.show')}: ${name}` }, on: { click: () => d.show(to) } });
      }
      return h('li', { class: 'hp-basic', attrs: { 'data-entry': b.id } }, txt(name, b.text), show);
    }));
  }
  /** "More: /help in the terminal": the CLI's own help, never copied here. */
  function more(help: CliHelp): HTMLElement {
    const [before, after = ''] = t(help.more.text, { cmd: '\u0000' }).split('\u0000');
    return h('p', { class: 'hp-more' }, before, keyEl(help.more.cmd), after);
  }
  function content(id: HelpSectionId): Node[] {
    switch (id) {
      case 'basics': return [basics()];
      case 'signs': return LEGEND_SECTIONS.map((sec) => {
        const hid = `lg-h-${sec.id}`;
        return h('section', { class: 'lg-sec', attrs: { 'aria-labelledby': hid } }, h('h4', { text: t(sec.title), attrs: { id: hid } }), h('ul', { class: 'lg-list' }, ...sec.entries.map(entryEl)));
      });
      case 'keys': return [h('ul', { class: 'lg-list' }, ...LEGEND_KEYS.map(entryEl))];
      case 'intro': return [h('p', { class: 'hp-lead', text: t('help.intro.t') }), h('div', { class: 'hp-replay' },
        h('button', { class: 'btn small', type: 'button', text: t('legend.replay'), on: { click: () => { close(false); d.onIntro(); } } }),
        h('button', { class: 'btn small', type: 'button', text: t('tour.replay'), on: { click: () => { close(false); d.onTour(); } } }))];
      case 'claude': case 'codex': {
        const help = HELP_CLIS[id];
        const list = h('ul', { class: 'lg-list' });
        cliLists.set(id, { help, list, shown: null });
        return [list, more(help)];
      }
    }
  }

  let built = false;
  function build(): void {
    clear(body);
    for (const sec of HELP_SECTIONS) {
      const el = h('details', { class: 'hp-sec', attrs: { 'data-section': sec.id } }, h('summary', {}, h('h3', { text: t(sec.title) })), h('div', { class: 'hp-in' }, ...content(sec.id)));
      // Opened low in the panel, a section scrolls up to its title so that what it holds shows.
      el.addEventListener('toggle', () => {
        if (!el.open) return;
        const box = body.getBoundingClientRect(), r = el.getBoundingClientRect();
        if (r.bottom > box.bottom) body.scrollTo({ top: body.scrollTop + r.top - box.top, behavior: root.classList.contains('reduce') ? 'auto' : 'smooth' });
      });
      sections.set(sec.id, el);
      body.append(el);
    }
    built = true;
  }

  /** The terminal sections: the tips the installed CLIs have (`setup.get`), none for a CLI that is absent. */
  function paintClis(info: SetupInfo | null): void {
    for (const [cli, at] of cliLists) {
      const tips = tipsFor(at.help, info?.[cli]);
      const ids = tips.map((x) => x.id).join();
      const sec = sections.get(cli);
      if (sec !== undefined) sec.hidden = tips.length === 0;
      if (ids === at.shown) continue;
      at.shown = ids;
      const list = at.list;
      clear(list);
      // The keys first, on the name's line: a column of keys would wrap "Esc Esc" and narrow the text.
      for (const x of tips) list.append(h('li', { class: 'hp-tip', attrs: { 'data-entry': x.id } }, h('p', {}, h('span', { class: 'hp-keys' }, ...x.keys.map(keyEl)), h('b', { text: t(x.name) })), h('span', { text: t(x.text) })));
    }
  }
  let setup: SetupInfo | null = null;
  /** Not known yet: the engine reads both CLIs' `--version` together, in the background, after the first `setup.get`; until then a
   *  CLI it found has no version, and neither has the other. */
  const pending = (s: SetupInfo | null): boolean => {
    if (s === null) return true;
    const found = [s.claude, s.codex].filter((x) => x.found);
    return found.length > 0 && found.every((x) => x.version === null);
  };
  let reading = false;
  /** Which CLIs are installed, in which version: asked a few times while the engine reads them, then kept (the engine keeps them too).
   *  A failed request keeps what was known. */
  async function readSetup(): Promise<void> {
    if (reading) return;
    reading = true;
    for (let attempt = 0; attempt < 6; attempt++) {
      try { setup = (await client.request<{ setup?: SetupInfo }>('setup.get', {})).setup ?? setup; } catch { /* kept */ }
      if (built) paintClis(setup);
      if (!pending(setup)) break;
      await new Promise((r) => setTimeout(r, 500));
    }
    reading = false;
  }
  // Read ahead once the app has settled, so that the first open shows its terminal sections at once instead of pushing the rest down.
  window.setTimeout(() => void readSetup(), 1500);

  let wasOpen = false;
  function open(): void {
    if (wasOpen) return;
    if (!built) build();
    wasOpen = true;
    paintClis(setup);
    if (pending(setup)) void readSetup();
    panel.hidden = false;
    void panel.offsetWidth;
    panel.classList.add('in');
    button.setAttribute('aria-expanded', 'true');
    button.classList.add('on');
    closeBtn.focus();
  }
  /** `refocus`: gives focus back to the button (ordinary close); false when chaining into another window. */
  function close(refocus = true): void {
    if (!wasOpen) return;
    wasOpen = false;
    panel.classList.remove('in');
    panel.hidden = true;
    button.setAttribute('aria-expanded', 'false');
    button.classList.remove('on');
    if (refocus) focusBack(button);
  }
  const toggle = (): void => (wasOpen ? close() : open());

  // Escape closes; Tab stays in the panel; "?" opens or closes outside an input field. Capture phase: Escape must
  // not also leave the floor.
  window.addEventListener('keydown', (e) => {
    if (wasOpen && e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); close(); return; }
    if (wasOpen && e.key === 'Tab') {
      const items = [...panel.querySelectorAll<HTMLElement>(FOCUSABLE)].filter(reachable);
      if (items.length === 0) return;
      const first = items[0], last = items[items.length - 1], at = document.activeElement;
      if (!panel.contains(at)) { e.preventDefault(); first.focus(); }
      else if (e.shiftKey && at === first) { e.preventDefault(); last.focus(); }
      else if (!e.shiftKey && at === last) { e.preventDefault(); first.focus(); }
      return;
    }
    if (e.key !== '?' || e.ctrlKey || e.altKey || e.metaKey) return;
    const el = e.target as Element | null;
    if (isTextField(el) || el instanceof HTMLSelectElement) return;
    // An open modal window keeps control.
    if (root.querySelector('.mdl:not([hidden]), .scrim:not([hidden])') !== null) return;
    e.preventDefault();
    toggle();
  }, true);
  // A click outside closes the panel.
  window.addEventListener('pointerdown', (e) => {
    const el = e.target as Node;
    if (wasOpen && !panel.contains(el) && !button.contains(el)) { consumePress(e); close(false); }
  }, true);

  return { open, close: () => close(), toggle, isOpen: () => wasOpen, button };
}
