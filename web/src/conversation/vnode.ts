// Neutral render tree: allow-listed elements and text. No string is ever interpreted as HTML.
export interface VEl { tag: string; cls?: string; attrs?: Record<string, string>; kids: VNode[]; key?: string }
export type VNode = string | VEl;

export const ALLOWED_TAGS = new Set([
  'div', 'span', 'p', 'h3', 'h4', 'h5', 'h6', 'ul', 'ol', 'li', 'blockquote', 'hr', 'strong', 'em', 's', 'code', 'pre', 'br',
  'table', 'thead', 'tbody', 'tr', 'th', 'td', 'button', 'img', 'canvas', 'details', 'summary', 'small', 'time', 'kbd',
]);
// Allowed attributes: never href, src (except a blob set by the frame), style or on*.
export const ALLOWED_ATTRS = /^(data-[a-z0-9-]+|aria-[a-z]+|role|title|tabindex|type|start|colspan|alt|lang)$/;

export function el(tag: string, cls: string | undefined, ...kids: (VNode | null | false | undefined)[]): VEl {
  const out: VEl = { tag, kids: kids.filter((k): k is VNode => k !== null && k !== false && k !== undefined) };
  if (cls !== undefined) out.cls = cls;
  return out;
}
export function withAttrs(e: VEl, attrs: Record<string, string>): VEl { e.attrs = { ...(e.attrs ?? {}), ...attrs }; return e; }

/** Plain text of a tree (tests, search, copy). */
export function textOf(n: VNode): string {
  return typeof n === 'string' ? n : n.kids.map(textOf).join('');
}
