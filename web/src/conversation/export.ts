// Markdown export of a conversation: text, code, diffs, tools (command and result summary). Pure, no DOM.
// No secret passes through here that the engine has not already masked: the text received is the text exported.
import type { Message } from '../../../shared/protocol/protocol.d.ts';

type Blocks = Message['blocks'];

const fence = (lang: string | null | undefined, text: string): string => {
  // A fence longer than any run of ` in the content, so the block never breaks.
  const longest = Math.max(2, ...[...text.matchAll(/`+/g)].map((m) => m[0].length));
  const f = '`'.repeat(longest + 1);
  return `${f}${lang ?? ''}\n${text.replace(/\n$/, '')}\n${f}`;
};

/** The export's words, in the page's language. `{name}` and `{tool}` are replaced. */
export interface ExportWords { you: string; agent: string; tool: string; result: string; failed: string; ok: string; image: string; file: string; unnamed: string; permission: string; simulated: string; pair: string }
// A function replacement: a `$&` or `$'` in a file or tool name is text, not a pattern.
const sub = (text: string, k: string, v: string): string => text.replace(`{${k}}`, () => v);
/** "label: value", with the punctuation of the language. */
const pair = (labels: ExportWords, label: string, value: string): string => labels.pair.replace('{label}', () => label).replace('{value}', () => value);

function blockToMd(b: Blocks[number], labels: ExportWords): string {
  switch (b.kind) {
    case 'text': return b.text;
    case 'thinking': return `> ${b.text.replace(/\n/g, '\n> ')}`;
    case 'code': return fence(b.language, b.text);
    case 'diff': return `${b.path !== null ? `**${b.path.display}**` : ''}\n\n${fence('diff', b.hunks.flatMap((h) => h.lines).join('\n'))}`.trim();
    case 'tool': {
      const head = `**${pair(labels, labels.tool, b.name)}**${b.input.summary ? ` — \`${b.input.summary.replace(/`/g, "'")}\`` : ''}`;
      const res = b.result;
      const out = res === null ? '' : `\n\n${pair(labels, labels.result, res.summary ?? (res.isError ? labels.failed : labels.ok))}${res.blocks.length > 0 ? `\n\n${res.blocks.map((r) => blockToMd(r as Blocks[number], labels)).join('\n\n')}` : ''}`;
      return head + out;
    }
    case 'image': return `_[${b.alt ? pair(labels, labels.image, b.alt) : labels.image}]_`;
    case 'file': return `_[${sub(labels.file, 'name', b.name ?? labels.unnamed)}]_`;
    case 'notice': return `_${b.label.text ?? b.label.code}_`;
    case 'permission': return `_[${sub(labels.permission, 'tool', b.permission.toolName)}]_`;
    default: return '';
  }
}

export function conversationToMarkdown(title: string, messages: Message[], opts: ExportWords & { isSimulated?: boolean }): string {
  const lines = [`# ${title.replace(/\n/g, ' ')}`, ''];
  if (opts.isSimulated === true) lines.push(`_${opts.simulated}_`, '');
  for (const m of [...messages].sort((a, b) => a.ordinal - b.ordinal)) {
    const body = m.blocks.map((b) => blockToMd(b, opts)).filter((s) => s !== '').join('\n\n');
    if (body === '') continue;
    lines.push(`## ${m.role === 'human' ? opts.you : opts.agent}`, '', body, '');
  }
  return lines.join('\n').replace(/\n{3,}/g, '\n\n').trimEnd() + '\n';
}
