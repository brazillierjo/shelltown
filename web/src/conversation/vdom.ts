// Render tree to DOM, by reconciliation: the existing DOM is updated in place (text, attributes, children).
// A message that receives streamed text does not rebuild its paragraphs: selection and scrolling hold.
import { ALLOWED_ATTRS, ALLOWED_TAGS, type VEl, type VNode } from './vnode.ts';

/** The name of the element actually created: a name outside the list becomes a `span`. Only HTML elements: no other namespace. */
const tagOf = (v: VEl): string => (ALLOWED_TAGS.has(v.tag) ? v.tag : 'span');

function setAttrs(node: Element, v: VEl): void {
  const want = v.attrs ?? {};
  for (const name of node.getAttributeNames()) if (name !== 'class' && !(name in want)) node.removeAttribute(name);
  for (const [k, val] of Object.entries(want)) {
    if (!ALLOWED_ATTRS.test(k)) continue;
    if (node.getAttribute(k) !== val) node.setAttribute(k, val);
  }
  const cls = v.cls ?? '';
  if (cls === '') { if (node.hasAttribute('class')) node.removeAttribute('class'); } else if (node.getAttribute('class') !== cls) node.setAttribute('class', cls);
}

function create(v: VNode): Node {
  if (typeof v === 'string') return document.createTextNode(v);
  const node = document.createElement(tagOf(v));
  setAttrs(node, v);
  for (const k of v.kids) node.append(create(k));
  return node;
}

function sameKind(dom: Node, v: VNode): boolean {
  if (typeof v === 'string') return dom.nodeType === Node.TEXT_NODE;
  return dom.nodeType === Node.ELEMENT_NODE && (dom as Element).localName === tagOf(v);
}

/** Brings `parent` in line with `kids`. Elements marked `data-keep` (image already placed) keep their children. */
export function patch(parent: Node, kids: readonly VNode[]): void {
  const have = parent.childNodes;
  for (let i = 0; i < kids.length; i++) {
    const v = kids[i], dom = have[i];
    if (dom === undefined) { parent.appendChild(create(v)); continue; }
    if (!sameKind(dom, v)) { parent.replaceChild(create(v), dom); continue; }
    if (typeof v === 'string') { if (dom.nodeValue !== v) dom.nodeValue = v; continue; }
    setAttrs(dom as Element, v);
    if ((dom as Element).hasAttribute('data-media') && (dom as Element).querySelector('img') !== null && v.kids.some((k) => typeof k !== 'string' && k.tag === 'img')) {
      // The image is placed by the frame afterwards: it is not rebuilt on every render.
      continue;
    }
    patch(dom, v.kids);
  }
  while (parent.childNodes.length > kids.length) parent.removeChild(parent.lastChild as Node);
}
