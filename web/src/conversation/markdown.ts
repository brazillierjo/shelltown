// Markdown: markdown-it yields tokens only, never HTML. The tokens become a render tree (vnode.ts).
// No raw HTML (html: false), no remote image loaded, and a link is text: its address follows its words, nothing opens it.
import MarkdownIt from 'markdown-it';
type Token = ReturnType<InstanceType<typeof MarkdownIt>['parse']>[number];
import { clip, hostOf, neutralize } from './safe.ts';
import { el, withAttrs, type VEl, type VNode } from './vnode.ts';

const md = new MarkdownIt({ html: false, linkify: true, typographer: false, breaks: true });
md.linkify.set({ fuzzyLink: false, fuzzyEmail: false, fuzzyIP: false });

const MAX_MARKDOWN = 200_000;

export interface MdOptions {
  /** Renders a code block (syntax colouring done elsewhere). */
  code: (lang: string, text: string) => VNode;
  /** The rendering's words. */
  words: { blockedImage: string };
}

const attr = (t: Token, name: string): string | null => { const v = t.attrGet(name); return v === null ? null : String(v); };

const OPEN: Record<string, (t: Token) => VEl> = {
  paragraph_open: () => el('p', undefined),
  heading_open: (t) => el(`h${Math.min(6, Math.max(3, Number(t.tag.slice(1)) + 2))}`, `md-h md-${t.tag}`),
  bullet_list_open: () => el('ul', undefined),
  ordered_list_open: (t) => { const e = el('ol', undefined); const s = attr(t, 'start'); if (s !== null && /^\d{1,6}$/.test(s)) withAttrs(e, { start: s }); return e; },
  list_item_open: () => el('li', undefined),
  blockquote_open: () => el('blockquote', undefined),
  table_open: () => el('div', 'tablewrap', el('table', undefined)),
  thead_open: () => el('thead', undefined), tbody_open: () => el('tbody', undefined), tr_open: () => el('tr', undefined),
  th_open: () => el('th', undefined), td_open: () => el('td', undefined),
  strong_open: () => el('strong', undefined), em_open: () => el('em', undefined), s_open: () => el('s', undefined),
};
const CLOSE = new Set(['paragraph_close', 'heading_close', 'bullet_list_close', 'ordered_list_close', 'list_item_close', 'blockquote_close', 'table_close', 'thead_close', 'tbody_close', 'tr_close', 'th_close', 'td_close', 'strong_close', 'em_close', 's_close']);

function parseTokens(text: string): Token[] {
  return md.parse(neutralize(text.length > MAX_MARKDOWN ? text.slice(0, MAX_MARKDOWN) : text), {});
}

function tokensToVNodes(tokens: Token[], o: MdOptions): VNode[] {
  const root = el('div', undefined);
  // Stack: the element that receives the children, and the one to be popped on close (the table is wrapped).
  const stack: { host: VEl; node: VEl }[] = [{ host: root, node: root }];
  const top = (): VEl => stack[stack.length - 1].host;
  const inline = (kids: Token[] | null, into: VEl): void => {
    const links: VEl[] = [];
    for (const t of kids ?? []) {
      const tgt = links.length > 0 ? links[links.length - 1] : into;
      switch (t.type) {
        case 'text': tgt.kids.push(t.content); break;
        case 'code_inline': tgt.kids.push(el('code', 'inl', t.content)); break;
        case 'softbreak': case 'hardbreak': tgt.kids.push(el('br', undefined)); break;
        case 'strong_open': case 'em_open': case 's_open': { const e = OPEN[t.type](t); tgt.kids.push(e); links.push(e); break; }
        case 'strong_close': case 'em_close': case 's_close': links.pop(); break;
        // A link is text, never a target (every preview is read, not browsed): its address follows its words.
        case 'link_open': {
          const e = withAttrs(el('span', 'inertlink'), { 'data-url': clip(neutralize(attr(t, 'href') ?? ''), 120) });
          tgt.kids.push(e); links.push(e); break;
        }
        case 'link_close': {
          const e = links.pop();
          // The address follows the words, unless the words are the address (a bare link found in the text).
          const url = e?.attrs?.['data-url'] ?? '';
          const words = e === undefined ? '' : e.kids.map((k) => (typeof k === 'string' ? k : '')).join('').trim();
          if (e !== undefined && e.cls === 'inertlink' && words !== url) {
            const outer = links.length > 0 ? links[links.length - 1] : into;
            outer.kids.push(el('span', 'lh', ` (${url})`));
          }
          break;
        }
        case 'image': {
          const src = attr(t, 'src') ?? '';
          const host = hostOf(src);
          tgt.kids.push(withAttrs(el('span', 'imgph', `${o.words.blockedImage}${host !== null ? ` (${host})` : ''}`, t.content ? ` — ${clip(t.content, 80)}` : ''), { 'data-act': 'none' }));
          break;
        }
        default: if (t.content) tgt.kids.push(t.content);
      }
    }
  };
  for (const t of tokens) {
    if (t.type === 'inline') { inline(t.children, top()); continue; }
    if (t.type === 'fence' || t.type === 'code_block') { top().kids.push(o.code((t.info ?? '').trim().split(/\s+/)[0] ?? '', t.content.replace(/\n$/, ''))); continue; }
    if (t.type === 'hr') { top().kids.push(el('hr', undefined)); continue; }
    const open = OPEN[t.type];
    if (open !== undefined) {
      if (t.hidden) { stack.push({ host: top(), node: top() }); continue; }
      const node = open(t);
      const host = t.type === 'table_open' ? (node.kids[0] as VEl) : node;
      top().kids.push(node); stack.push({ host, node }); continue;
    }
    if (CLOSE.has(t.type)) { if (stack.length > 1) stack.pop(); continue; }
  }
  return root.kids;
}

export function markdownToVNodes(text: string, o: MdOptions): VNode[] {
  return tokensToVNodes(parseTokens(text), o);
}
