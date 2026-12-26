// The status strip under the conversation header: what is there to act on, one line each (a message Shelltown still holds, a
// permission waiting on the notch, an engine warning), and short lines that fade (a notice, the outcome of a gesture). Empty, it takes
// no height at all. Every text is set as text, never as markup.
import { h } from '../core/dom.ts';
import { P } from './page-strings.ts';

/** `act`: something waits for the person; `bad`: something failed; `warn`: an engine warning; `info`: what happened. */
type StripTone = 'act' | 'bad' | 'warn' | 'info';
interface StripAction { label: string; run(): void; quiet?: boolean }
export interface StripLine {
  /** Stable while the line means the same thing: a line keeps its element (and the focus of its buttons) across updates. */
  key: string;
  tone: StripTone;
  text: string;
  /** The whole sentence when the line is cut, on hover. */
  detail?: string;
  actions?: StripAction[];
  /** The person may close the line; it stays closed until its key changes or another conversation opens. */
  dismiss?: boolean;
  /** Fades out after this many milliseconds. */
  ttl?: number;
}
/** Groups, in the order they are shown. */
type StripGroup = 'session' | 'outbox' | 'notice' | 'flash';
const ORDER: StripGroup[] = ['session', 'outbox', 'notice', 'flash'];

export interface Strip {
  el: HTMLElement;
  set(group: StripGroup, lines: StripLine[]): void;
  /** Adds one line to a group without touching the others of that group. */
  add(group: StripGroup, line: StripLine): void;
  /** Takes one line away, whichever group holds it. */
  remove(key: string): void;
  /** The outcome of a gesture: one line at a time, it fades. */
  flash(text: string, tone?: 'bad'): void;
  /** Another conversation: everything goes, closed lines included. */
  reset(): void;
}

export function createStrip(): Strip {
  const el = h('div', { class: 'cw-strip', role: 'status', aria: { live: 'polite' } });
  el.hidden = true;
  const groups = new Map<StripGroup, StripLine[]>();
  const nodes = new Map<string, { sig: string; node: HTMLElement }>();
  const timers = new Map<string, number>();
  const closed = new Set<string>();
  let seq = 0;

  const sigOf = (l: StripLine): string => JSON.stringify([l.tone, l.text, l.detail ?? '', (l.actions ?? []).map((a) => a.label), l.dismiss === true]);

  function drop(key: string): void {
    for (const [g, lines] of groups) groups.set(g, lines.filter((l) => l.key !== key));
    window.clearTimeout(timers.get(key));
    timers.delete(key);
    render();
  }

  function build(l: StripLine): HTMLElement {
    const node = h('div', { class: `cw-sl ${l.tone}` }, h('span', { class: 'sl-t', text: l.text, title: l.detail ?? l.text }));
    for (const a of l.actions ?? []) node.append(h('button', { class: `btn small${a.quiet === true ? '' : ' primary'}`, type: 'button', text: a.label, on: { click: () => a.run() } }));
    if (l.dismiss === true) node.append(h('button', { class: 'cw-sx', type: 'button', text: '×', title: P('dismiss'), aria: { label: P('dismiss') }, on: { click: () => { closed.add(l.key); drop(l.key); } } }));
    return node;
  }

  function render(): void {
    const wanted = ORDER.flatMap((g) => groups.get(g) ?? []).filter((l) => !closed.has(l.key));
    const keep = new Set(wanted.map((l) => l.key));
    for (const k of nodes.keys()) if (!keep.has(k)) nodes.delete(k);
    const order: HTMLElement[] = [];
    for (const l of wanted) {
      const sig = sigOf(l);
      let n = nodes.get(l.key);
      if (n === undefined || n.sig !== sig) {
        n = { sig, node: build(l) };
        nodes.set(l.key, n);
      }
      order.push(n.node);
      if (l.ttl !== undefined && !timers.has(l.key)) {
        const key = l.key;
        timers.set(key, window.setTimeout(() => { timers.delete(key); drop(key); }, l.ttl));
      }
    }
    // Only a change of lines or of their order touches the DOM: a line that stays keeps its element, and its button the focus.
    const now = [...el.children];
    if (order.length !== now.length || order.some((node, i) => node !== now[i])) el.replaceChildren(...order);
    el.hidden = wanted.length === 0;
  }

  return {
    el,
    set(group, lines) { groups.set(group, lines); render(); },
    add(group, line) { groups.set(group, [...(groups.get(group) ?? []).filter((l) => l.key !== line.key), line]); render(); },
    remove: (key) => drop(key),
    flash(text, tone) {
      for (const l of groups.get('flash') ?? []) { window.clearTimeout(timers.get(l.key)); timers.delete(l.key); }
      groups.set('flash', [{ key: `flash-${++seq}`, tone: tone === 'bad' ? 'bad' : 'info', text, dismiss: true, ttl: tone === 'bad' ? 9000 : 5000 }]);
      render();
    },
    reset() {
      for (const t of timers.values()) window.clearTimeout(t);
      timers.clear();
      groups.clear();
      closed.clear();
      render();
    },
  };
}
