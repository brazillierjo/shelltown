// A select narrower than its longest option. WebKit clips the shown text with no "…" (text-overflow does not apply to a select):
// every label is cut in the middle to the select's width instead, so the start (a folder's name) and the end (where it is) both
// stay readable, whichever option is chosen and however; the select's tooltip says the whole chosen one.

/** `text` cut in the middle with "…", as long as `fits` accepts it; unchanged when it fits. */
export function middleCut(text: string, fits: (s: string) => boolean): string {
  if (fits(text)) return text;
  const chars = [...text];
  const cut = (k: number): string => `${chars.slice(0, Math.ceil(k / 2)).join('').trimEnd()}…${chars.slice(chars.length - Math.floor(k / 2)).join('').trimStart()}`;
  // The most characters kept that still fit.
  let lo = 0, hi = chars.length - 1;
  while (lo < hi) {
    const mid = Math.ceil((lo + hi) / 2);
    if (fits(cut(mid))) lo = mid; else hi = mid - 1;
  }
  return cut(lo);
}

/** The labels a select should show, or null when it has nothing to change.
 *  `fulls` are the whole labels, `shown` the ones on screen, `room` the width its text has, `fitted` the room it was last
 *  fitted to (undefined the first time), `resized` whether this is the select changing size rather than its options.
 *
 *  A select with no width of its own is as wide as its longest label. Cutting its labels narrows it, which would call for a
 *  shorter cut, then a narrower select, down to "…". So labels are cut only when the longest does not fit, and a select that
 *  got narrower while its labels still fit has only followed them: it is left alone. One pixel of slack both ways, because
 *  the canvas and the select may round a glyph differently. */
export function labelsFor(fulls: string[], shown: string[], room: number, fitted: number | undefined, resized: boolean, width: (s: string) => number): string[] | null {
  const SLACK = 1;
  if (resized && fitted !== undefined && room <= fitted + SLACK && shown.every((s) => width(s) <= room + SLACK)) return null;
  if (fulls.every((s) => width(s) <= room + SLACK)) return fulls;
  return fulls.map((s) => middleCut(s, (cut) => width(cut) <= room - SLACK));
}

let measure: CanvasRenderingContext2D | null = null;
/** The room each fitted select's labels were last cut for. */
const fitted = new WeakMap<HTMLSelectElement, number>();
const watched = new WeakSet<HTMLSelectElement>(), pending = new WeakSet<HTMLSelectElement>();

/** Cuts every option's label to the select's content width (padding and chevron excluded). */
function refit(sel: HTMLSelectElement, resized: boolean): void {
  if (!sel.isConnected) return;
  const ctx = (measure ??= document.createElement('canvas').getContext('2d'));
  if (ctx === null) return;
  const options = [...sel.options];
  for (const o of options) o.dataset.full ??= o.text;
  const fulls = options.map((o) => o.dataset.full ?? o.text);
  // New options: the room is read with the whole labels in place, since the select may be as wide as what it shows.
  if (!resized) options.forEach((o, i) => { if (o.text !== fulls[i]) o.text = fulls[i]; });
  const cs = getComputedStyle(sel);
  const room = sel.clientWidth - parseFloat(cs.paddingLeft) - parseFloat(cs.paddingRight);
  if (!(room > 0)) return;
  ctx.font = `${cs.fontWeight} ${cs.fontSize} ${cs.fontFamily}`;
  const labels = labelsFor(fulls, options.map((o) => o.text), room, fitted.get(sel), resized, (s) => ctx.measureText(s).width);
  if (labels === null) return;
  options.forEach((o, i) => { if (o.text !== labels[i]) o.text = labels[i]; });
  fitted.set(sel, room);
  showWhole(sel);
}
const showWhole = (sel: HTMLSelectElement): void => { sel.title = sel.selectedOptions[0]?.dataset.full ?? ''; };

/** Keeps the select's labels cut to its width: now, when its width changes and when its options are replaced. Each select has
 *  its own observers, which go with it. A change of width is handled on the next frame, never inside the observer: a label
 *  rewritten there resizes the select under the observer's feet, which the page reports as an error. */
function fitSelect(sel: HTMLSelectElement): void {
  if (watched.has(sel)) return;
  watched.add(sel);
  const later = (): void => {
    if (pending.has(sel)) return;
    pending.add(sel);
    window.requestAnimationFrame(() => { pending.delete(sel); refit(sel, fitted.has(sel)); });
  };
  later();
  new ResizeObserver(later).observe(sel);
  new MutationObserver(() => refit(sel, false)).observe(sel, { childList: true });
  sel.addEventListener('change', () => showWhole(sel));
}

/** Every select that appears under `root`, now or later, is fitted: one place for the whole page. */
export function fitSelectsIn(root: HTMLElement): void {
  if (typeof ResizeObserver === 'undefined') return;
  const scan = (n: Node): void => {
    if (n instanceof HTMLSelectElement) fitSelect(n);
    else if (n instanceof Element) for (const s of n.querySelectorAll('select')) fitSelect(s);
  };
  scan(root);
  new MutationObserver((records) => { for (const r of records) for (const n of r.addedNodes) scan(n); }).observe(root, { childList: true, subtree: true });
}
