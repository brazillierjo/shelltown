// "Open in…": resume the conversation in the chosen terminal or in Claude Desktop, or open the folder in the chosen editor.
// The engine says what is possible for the session (`session.openOptions`); the menu shows only that. No path or command
// goes through the page: it sends a session, a place and a way. A session running under Shelltown is stopped first
// (the engine refuses otherwise: two writers), after which the page waits until the engine no longer offers a stop.
import { consumePress } from '../core/press.ts';
import type { OpenOption, Session } from '../../../shared/protocol/protocol.d.ts';
import type { Client } from '../core/client.ts';
import { clear, h } from '../core/dom.ts';
import { pixelGlyph as glyph } from '../ui/pixel-glyphs.ts';
import { P, type PKey } from './page-strings.ts';
import { errorCode } from './send.ts';

export interface OpenIn { button: HTMLButtonElement; menu: HTMLElement; refresh(s: Session): void; /** Hides the button (an assistant's conversation). */ hide(): void; close(refocus?: boolean): void; isOpen(): boolean }

export interface OpenInDeps {
  client: Client;
  session(): Session | undefined;
  notice(text: string): void;
}

const wait = (ms: number): Promise<void> => new Promise((r) => setTimeout(r, ms));

/** The label and explanation of an option: the place, and the way to get there. */
export function describe(o: OpenOption): { label: PKey; hint: PKey } {
  if (o.target === 'editor') return { label: 'openEditor', hint: 'openHintEditor' };
  if (o.way === 'copy') return { label: 'openCopy', hint: 'openHintCopy' };
  const desktop = o.target === 'desktop';
  return { label: o.stopFirst ? (desktop ? 'openStopDesktop' : 'openStopTerminal') : desktop ? 'openDesktop' : 'openTerminal', hint: o.stopFirst ? 'openHintStop' : 'openHintResume' };
}

export function createOpenIn(d: OpenInDeps): OpenIn {
  const { client } = d;
  const button = h('button', { class: 'cw-ibtn', type: 'button', title: P('openIn'), aria: { label: P('openIn'), haspopup: 'menu', expanded: 'false' }, on: { click: () => (menu.hidden ? open() : close()) } }, glyph('external', 'gl main'));
  button.hidden = true;
  const menu = h('div', { class: 'cw-openin', role: 'menu', aria: { label: P('openIn') } });
  menu.hidden = true;
  let known = '';
  let busy = false;

  const optionsOf = async (id: string): Promise<OpenOption[]> => ((await client.request<{ options: OpenOption[] }>('session.openOptions', { sessionId: id })).options ?? []);

  /** The button exists only if the session has something to offer: a light local query, only when its facts change. */
  function refresh(s: Session): void {
    const key = `${s.id}|${s.source}|${s.processAlive}|${s.state}|${s.provider.sessionId}`;
    if (key === known) return;
    known = key;
    void optionsOf(s.id).then((list) => { if (known === key) button.hidden = list.length === 0; }).catch(() => { if (known === key) button.hidden = true; });
  }

  function hide(): void { known = ''; button.hidden = true; close(false); }

  function open(): void {
    const s = d.session();
    if (s === undefined) return;
    const id = s.id;
    void optionsOf(id).then((list) => {
      // Another conversation shown while the engine answered: these options are not its own, and nothing opens.
      if (d.session()?.id !== id) return;
      clear(menu);
      if (list.length === 0) { button.hidden = true; return; }
      for (const o of list) {
        const text = describe(o);
        menu.append(h('button', { class: 'cw-oi', type: 'button', role: 'menuitem', on: { click: () => void run(o, id) } }, h('span', { class: 'oi-l', text: P(text.label) }), h('span', { class: 'oi-h', text: P(text.hint) })));
      }
      // Under its button, wherever the header put it (the tools can wrap onto a second row, issue #51); both are placed in the window.
      menu.style.top = `${button.offsetTop + button.offsetHeight + 4}px`;
      menu.hidden = false;
      button.setAttribute('aria-expanded', 'true');
      button.classList.add('on');
      void menu.offsetWidth;
      menu.classList.add('in');
      menu.querySelector<HTMLElement>('.cw-oi')?.focus();
    }).catch(() => { if (d.session()?.id === id) d.notice(P('openFailed')); });
  }

  function close(refocus = true): void {
    if (menu.hidden) return;
    menu.hidden = true;
    menu.classList.remove('in');
    button.setAttribute('aria-expanded', 'false');
    button.classList.remove('on');
    if (refocus) button.focus();
  }

  /** Waits until the engine no longer offers to stop the session: it is the one that knows it is no longer running. */
  async function waitStopped(id: string): Promise<boolean> {
    for (let i = 0; i < 40; i++) {
      await wait(250);
      if (!(await optionsOf(id)).some((o) => o.stopFirst)) return true;
    }
    return false;
  }

  /** `id`: the session the menu's options were read for; a menu left from another conversation acts on nothing. */
  async function run(o: OpenOption, id: string): Promise<void> {
    const s = d.session();
    if (s === undefined || s.id !== id) { close(false); return; }
    if (busy) return;
    close(false);
    busy = true;
    try {
      if (o.stopFirst) {
        d.notice(P('openStopping'));
        await client.request('session.stop', { sessionId: s.id, mode: 'terminate', cancelQueued: false });
        if (!(await waitStopped(s.id))) { d.notice(P('openTwoWriters')); return; }
      }
      await client.request('session.openIn', { sessionId: s.id, target: o.target, way: o.way });
      d.notice(P('openDone'));
    } catch (e) {
      d.notice(errorCode(e) === 'two_writers' ? P('openTwoWriters') : P('openFailed'));
    } finally {
      busy = false;
    }
  }

  // Arrow keys move within the menu; Tab and a click outside close it.
  menu.addEventListener('keydown', (e) => {
    const items = [...menu.querySelectorAll<HTMLElement>('.cw-oi')];
    const at = items.indexOf(document.activeElement as HTMLElement);
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') { e.preventDefault(); items[(at + (e.key === 'ArrowDown' ? 1 : items.length - 1)) % items.length]?.focus(); }
    else if (e.key === 'Home') { e.preventDefault(); items[0]?.focus(); }
    else if (e.key === 'End') { e.preventDefault(); items[items.length - 1]?.focus(); }
    else if (e.key === 'Tab') close(e.shiftKey);
  });
  window.addEventListener('pointerdown', (e) => { if (!menu.hidden && !menu.contains(e.target as Node) && !button.contains(e.target as Node)) { consumePress(e); close(false); } }, true);
  window.addEventListener('blur', () => close(false));

  return { button, menu, refresh, hide, close, isOpen: () => !menu.hidden };
}
