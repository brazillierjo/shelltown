// Building the DOM without innerHTML: the CSP enforces Trusted Types.
type Child = Node | string | null | undefined | false;
export interface Props { class?: string; text?: string; title?: string; type?: string; role?: string; tabindex?: number; on?: Record<string, (e: never) => void>; aria?: Record<string, string>; attrs?: Record<string, string> }

export function h<K extends keyof HTMLElementTagNameMap>(tag: K, props: Props = {}, ...children: Child[]): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag);
  if (props.class !== undefined) el.className = props.class;
  if (props.text !== undefined) el.textContent = props.text;
  if (props.title !== undefined) el.title = props.title;
  if (props.type !== undefined) el.setAttribute('type', props.type);
  if (props.role !== undefined) el.setAttribute('role', props.role);
  if (props.tabindex !== undefined) el.tabIndex = props.tabindex;
  for (const [k, v] of Object.entries(props.aria ?? {})) el.setAttribute(`aria-${k}`, v);
  for (const [k, v] of Object.entries(props.attrs ?? {})) el.setAttribute(k, v);
  for (const [k, fn] of Object.entries(props.on ?? {})) el.addEventListener(k, fn as EventListener);
  for (const c of children) if (c !== null && c !== undefined && c !== false) el.append(c);
  return el;
}

export const clear = (el: Element): void => { while (el.firstChild) el.firstChild.remove(); };

/**
 * Draws an element's content again (`fill` appends the new one) and keeps the person's place: every box around it that was
 * scrolled stays where it was, and the focus goes back to the new element with the same `data-key`. Without it, a layout read
 * in the middle of the redraw, while the old rows are gone, snaps the list back to its top (WebKit), and the clicked row loses
 * the keyboard.
 */
export function redraw(el: HTMLElement, fill: () => void): void {
  const kept: [HTMLElement, number][] = [];
  for (let p: HTMLElement | null = el; p !== null; p = p.parentElement) if (p.scrollTop > 0) kept.push([p, p.scrollTop]);
  const active = document.activeElement;
  const key = active instanceof HTMLElement && el.contains(active) ? active.dataset.key : undefined;
  clear(el);
  fill();
  for (const [p, top] of kept) p.scrollTop = top;
  if (key !== undefined) el.querySelector<HTMLElement>(`[data-key="${CSS.escape(key)}"]`)?.focus({ preventScroll: true });
}

/** Replaces a list's options (value, label); its value is kept when still offered, otherwise the first option's (the default). */
export function fillSelect(s: HTMLSelectElement, options: readonly (readonly [string, string])[], value: string): void {
  clear(s);
  for (const [v, text] of options) { const o = h('option', { text }); o.value = v; s.append(o); }
  s.value = options.some(([v]) => v === value) ? value : (options[0]?.[0] ?? '');
}

/** An element where typing goes (a field, a text area, an editable region): keys there belong to it, not to the scene. */
export const isTextField = (el: Element | null): boolean => el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement || (el instanceof HTMLElement && el.isContentEditable);
