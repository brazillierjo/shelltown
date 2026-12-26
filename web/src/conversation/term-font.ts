// The terminals' font, chosen in the status bar's menu or in Settings › Conversations, applied at once to every terminal (each view
// listens). Which fonts the Mac has is measured once, by drawing a sample in each one: a missing font draws in its fallback's widths.
import { prefs } from '../core/prefs.ts';
import { token } from '../core/tokens.ts';
import { defaultFont, FONT_CHOICES, fontFamily, fontSize, offeredFonts, type FontChoice } from './term-font-model.ts';

const listeners = new Set<() => void>();

/** What the terminals draw with now. A font the person installed needs its canvases kept in the document (below). */
export function termFont(): { family: string; size: number } {
  const id = prefs.termFont() || defaultFont(termFonts()).id;
  const family = fontFamily(id, token('--mono'));
  held = FONT_CHOICES.some((c) => c.id === id && c.system !== true) ? family : null;
  if (held !== null) keepCanvasesInDocument();
  return { family, size: fontSize(prefs.termFontSize()) };
}

/** Calls `fn` each time the font or its size changes; returns how to stop. */
export function onTermFont(fn: () => void): () => void {
  listeners.add(fn);
  return () => { listeners.delete(fn); };
}

export function setTermFont(id: string, size = prefs.termFontSize()): void {
  if (id !== prefs.termFont()) prefs.setTermFont(id);
  if (size !== prefs.termFontSize()) prefs.setTermFontSize(size);
  redrawTerminals();
}

/** Every terminal draws again with the font kept (after the preferences are read back from the engine). */
export function redrawTerminals(): void { for (const fn of listeners) fn(); }

/** A family is on the Mac when a sample set in it differs from the same sample in each generic family it would fall back to. Measured
 *  in the page's own text (WebKit lets a detached canvas see only the fonts that come with macOS, not those the person installed):
 *  every sample is set first, then every width read, so the page is laid out once. */
function measure(): (family: string) => boolean {
  // No page to measure in (a test runner): the Mac's own fonts only.
  if (typeof document === 'undefined' || typeof document.createElement !== 'function' || document.body == null) return () => false;
  const box = document.createElement('div');
  box.setAttribute('aria-hidden', 'true');
  for (const [k, v] of [['position', 'absolute'], ['visibility', 'hidden'], ['left', '-9999px'], ['top', '0']]) box.style.setProperty(k, v);
  const sample = (font: string): HTMLElement => {
    const span = document.createElement('span');
    span.textContent = 'mmmmmmmmmmlli10WW@';
    span.style.setProperty('white-space', 'pre');
    span.style.font = `72px ${font}`;
    box.append(span, document.createElement('br'));
    return span;
  };
  const BASES = ['monospace', 'serif', 'sans-serif'];
  const bases = BASES.map(sample);
  // The Mac's own fonts are always offered: only the others are measured.
  const tried = FONT_CHOICES.filter((c) => c.system !== true).map((c) => ({ family: c.family, spans: BASES.map((b) => sample(`${c.family}, ${b}`)) }));
  document.body.append(box);
  const baseWidths = bases.map((b) => b.getBoundingClientRect().width);
  const has = new Set(tried.filter((t) => t.spans.some((span, i) => span.getBoundingClientRect().width !== baseWidths[i])).map((t) => t.family));
  box.remove();
  return (family) => has.has(family);
}

/** WebKit draws in a font the person installed only on a canvas that is in the document; a detached one falls back to Times or
 *  Menlo. xterm's WebGL renderer draws each glyph on a detached canvas before it goes to the GPU, so with such a font the cells,
 *  measured in the page, held glyphs of another font (accents out of place). While the terminals use such a font (`held`), a
 *  detached canvas given it joins a hidden holder in the document first; the holder keeps the latest ones (a canvas that left joins
 *  again the next time it is given the font). Nothing else changes: the canvas is not shown and draws as before. Installed the first
 *  time such a font is chosen; with the Mac's own fonts no canvas is touched. */
let held: string | null = null;
let patched = false;
function keepCanvasesInDocument(): void {
  if (patched || typeof CanvasRenderingContext2D === 'undefined') return;
  patched = true;
  const proto = CanvasRenderingContext2D.prototype;
  const desc = Object.getOwnPropertyDescriptor(proto, 'font');
  // The native setter, kept to be called with the context it belongs to (`.call(this, …)` below).
  // eslint-disable-next-line @typescript-eslint/unbound-method
  const set = desc?.set;
  if (desc === undefined || set === undefined) return;
  let holder: HTMLElement | null = null;
  Object.defineProperty(proto, 'font', {
    ...desc,
    set(value: string) {
      // xterm sets "<weight> <size>px <family>": the string first, the canvas only for the terminals' own font.
      if (held !== null && typeof value === 'string' && value.endsWith(held)) {
        const canvas: unknown = (this as CanvasRenderingContext2D).canvas;
        if (canvas instanceof HTMLCanvasElement && !canvas.isConnected) {
          if (holder === null || !holder.isConnected) {
            holder = document.createElement('div');
            holder.setAttribute('aria-hidden', 'true');
            holder.style.setProperty('display', 'none');
            document.body.append(holder);
          }
          holder.append(canvas);
          while (holder.childElementCount > 32) holder.firstElementChild?.remove();
        }
      }
      set.call(this, value);
    },
  });
}

/** The name of the font drawn when the person chose none: the menus' "Default (…)". */
export const defaultFontName = (): string => defaultFont(termFonts()).name;

let offered: FontChoice[] | null = null;
/** The fonts offered on this Mac (measured once). */
export function termFonts(): FontChoice[] {
  if (offered === null) { const has = measure(); offered = offeredFonts(has); }
  return offered;
}
