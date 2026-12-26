// Original generic icons (art/characters/icons.ts) as small canvases, enlarged nearest-neighbour by the CSS.
import { renderIcon, type IconId } from '../art/characters/index.ts';
import { hashString } from '../art/pixel.ts';

/** Pixel icon of each protocol tool family (`ToolIcon`); the legend shows one bubble per icon (a test checks it). */
export const TOOL_ICONS: Readonly<Record<string, IconId>> = {
  terminal: 'terminal', 'file-read': 'file', 'file-edit': 'pencil', 'file-write': 'pencil', 'file-search': 'search', 'web-search': 'globe', 'web-fetch': 'globe',
  agent: 'subagent', 'task-list': 'card', plan: 'card', question: 'bell', notebook: 'file', schedule: 'clock', worktree: 'branch', message: 'link', skill: 'bolt',
  mcp: 'toolbox', generic: 'toolbox', error: 'warning', cloud: 'cloud', database: 'database',
};

const ALT: IconId[] = ['database', 'cloud', 'link', 'card', 'bolt', 'clock', 'branch', 'search', 'bell', 'globe', 'subagent', 'file'];
/** A generic toolbox gets a different icon depending on the tool's name: distinct servers are not mistaken for each other. */
const iconId = (toolIcon: string, key?: string): IconId => {
  const base = TOOL_ICONS[toolIcon] ?? 'toolbox';
  return base === 'toolbox' && key !== undefined && key !== '' ? ALT[hashString(key) % ALT.length] : base;
};

const cache = new Map<IconId, ImageData>();
function data(id: IconId): ImageData {
  let d = cache.get(id);
  if (d === undefined) {
    const p = renderIcon(id);
    d = new ImageData(new Uint8ClampedArray(p.data), p.width, p.height);
    cache.set(id, d);
  }
  return d;
}

export function drawIcon(canvas: HTMLCanvasElement, toolIcon: string, key?: string): void {
  const id = iconId(toolIcon, key);
  if (canvas.dataset.icon === id) return;
  canvas.dataset.icon = id;
  canvas.width = 16; canvas.height = 16;
  canvas.getContext('2d')?.putImageData(data(id), 0, 0);
}

export function iconCanvas(toolIcon: string, cls = 'ico', key?: string): HTMLCanvasElement {
  const c = document.createElement('canvas');
  c.className = cls;
  c.setAttribute('aria-hidden', 'true');
  drawIcon(c, toolIcon, key);
  return c;
}
