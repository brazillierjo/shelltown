// Interface icon paths (data only, no DOM): a single set, hand-drawn on a 20 × 20 grid (16 × 16 usable area, 2 margin),
// 1.5 stroke, rounded caps and joins, inherited colour (currentColor). No pack, no icon font.
// The bubbles placed in the world keep the pixel icons (art/characters/icons.ts): same metaphors, different material.
import type { ToolIcon } from '../../../shared/protocol/protocol.d.ts';

/** A path: string = stroke; object = filled shape (dots, stop square). */
export type Stroke = string | { fill: string };

/** Circle in two arcs, to stay within a single path language. */
const C = (cx: number, cy: number, r: number): string => `M${cx - r} ${cy}a${r} ${r} 0 1 0 ${2 * r} 0a${r} ${r} 0 1 0 ${-2 * r} 0`;
/** Rectangle with rounded corners. */
const R = (x: number, y: number, w: number, h: number, r: number): string =>
  `M${x + r} ${y}h${w - 2 * r}a${r} ${r} 0 0 1 ${r} ${r}v${h - 2 * r}a${r} ${r} 0 0 1 ${-r} ${r}h${-(w - 2 * r)}a${r} ${r} 0 0 1 ${-r} ${-r}v${-(h - 2 * r)}a${r} ${r} 0 0 1 ${r} ${-r}z`;
const dot = (cx: number, cy: number, r = 0.95): Stroke => ({ fill: C(cx, cy, r) });

/** Six-tooth gear, computed once: exact symmetry, notches wide enough to stay legible at 16 px. */
function gear(): string {
  const ro = 7.6, ri = 5.45, out = 12, root = 21;
  const pt = (r: number, deg: number): string => { const a = (deg - 90) * Math.PI / 180; return `${(10 + r * Math.cos(a)).toFixed(2)} ${(10 + r * Math.sin(a)).toFixed(2)}`; };
  let d = '';
  for (let i = 0; i < 6; i++) {
    const a = i * 60;
    d += `${i === 0 ? 'M' : 'L'}${pt(ri, a - root)}L${pt(ro, a - out)}L${pt(ro, a + out)}L${pt(ri, a + root)}A${ri} ${ri} 0 0 1 ${pt(ri, a + 60 - root)}`;
  }
  return `${d}z`;
}

const PAGE = 'M11.25 2.75H5.5a1.75 1.75 0 0 0-1.75 1.75v11a1.75 1.75 0 0 0 1.75 1.75h9a1.75 1.75 0 0 0 1.75-1.75V7.75z';
const SPEAKER = 'M3.5 8h2.6L10 4.75v10.5L6.1 12H3.5z';

export const GLYPHS = {
  // Commandes
  search: [C(8.75, 8.75, 5.25), 'M12.6 12.6 17 17'],
  plus: ['M10 4.5v11', 'M4.5 10h11'],
  fit: ['M3.75 7.5V3.75H7.5', 'M12.5 3.75h3.75V7.5', 'M16.25 12.5v3.75H12.5', 'M7.5 16.25H3.75V12.5'],
  minus: ['M4.5 10h11'],
  gear: [gear(), C(10, 10, 2.35)],
  // Gauge: a half dial and its needle.
  gauge: ['M3.25 14.5a6.75 6.75 0 0 1 13.5 0', 'M10 14.5l3.4-4.6', dot(10, 14.5, 1.15), 'M5.4 14.5h-.9', 'M15.5 14.5h-.9'],
  // Sliders: customise (the conversation), not to be confused with the gear of the general settings.
  sliders: ['M3.5 6.5h6.25', C(12.4, 6.5, 2.15), 'M14.55 6.5h1.95', 'M3.5 13.5h1.95', C(7.6, 13.5, 2.15), 'M9.75 13.5h6.75'],
  'sound-on': [SPEAKER, 'M13 7.4a3.6 3.6 0 0 1 0 5.2', 'M15.2 5.2a6.7 6.7 0 0 1 0 9.6'],
  'sound-off': [SPEAKER, 'M13.25 8.25l3.5 3.5', 'M16.75 8.25l-3.5 3.5'],
  archive: [R(2.75, 3.75, 14.5, 4, 1.25), 'M4.25 7.75v7a1.5 1.5 0 0 0 1.5 1.5h8.5a1.5 1.5 0 0 0 1.5-1.5v-7', 'M8.25 11h3.5'],
  'chevron-up': ['M6 12.25l4-4 4 4'],
  'chevron-down': ['M6 7.75l4 4 4-4'],
  'chevron-right': ['M8 6l4 4-4 4'],
  'chevron-left': ['M12 6l-4 4 4 4'],
  // Reload: an arrow going round, back to where it started.
  reload: ['M15.9 11.2a6 6 0 1 1-1.45-5.35', 'M14.75 2.75v3.5h-3.5'],
  // A phone: the iOS Simulator.
  phone: [R(5.75, 2.75, 8.5, 14.5, 1.75), 'M8.75 14.25h2.5'],
  // An artifact: a page with a spark in its corner.
  artifact: [PAGE, 'M11.25 2.75v5h5', 'M8.5 10.75l1 2 2 1-2 1-1 2-1-2-2-1 2-1z'],
  // A microphone: the capsule on its stand, dictation into a terminal.
  mic: [R(7.25, 2.75, 5.5, 9, 2.75), 'M4.75 9.75a5.25 5.25 0 0 0 10.5 0', 'M10 15v2.25', 'M7.75 17.25h4.5'],
  close: ['M5.75 5.75l8.5 8.5', 'M14.25 5.75l-8.5 8.5'],
  // More: three dots in a row, the tools that do not fit.
  more: [dot(4.75, 10, 1.25), dot(10, 10, 1.25), dot(15.25, 10, 1.25)],
  copy: [R(7.25, 7.25, 9.5, 9.5, 1.75), 'M12.75 7.25V5A1.75 1.75 0 0 0 11 3.25H5A1.75 1.75 0 0 0 3.25 5v6A1.75 1.75 0 0 0 5 12.75h2.25'],
  expand: ['M11.75 3.75h4.5v4.5', 'M8.25 16.25h-4.5v-4.5', 'M16.25 3.75l-5 5', 'M3.75 16.25l5-5'],
  collapse: ['M16.25 8.25h-4.5v-4.5', 'M3.75 11.75h4.5v4.5', 'M11.75 8.25l4.5-4.5', 'M8.25 11.75l-4.5 4.5'],
  paperclip: ['M15.75 9.25l-6.1 6.1a3.6 3.6 0 0 1-5.1-5.1l6.6-6.6a2.4 2.4 0 0 1 3.4 3.4l-6.6 6.6a1.2 1.2 0 0 1-1.7-1.7l6.1-6.1'],
  'arrow-up': ['M10 15.75v-11.5', 'M5.25 9L10 4.25 14.75 9'],
  stop: [{ fill: R(5.5, 5.5, 9, 9, 1.75) }],
  // Open elsewhere: an arrow leaving a window.
  external: ['M8.25 4.25H5.5A1.75 1.75 0 0 0 3.75 6v8.5a1.75 1.75 0 0 0 1.75 1.75H14a1.75 1.75 0 0 0 1.75-1.75v-2.75', 'M11 3.75h5.25V9', 'M16.25 3.75l-6.5 6.5'],
  // Dashboard: four tiles of different sizes.
  dashboard: [R(3.25, 3.25, 6, 7, 1.5), R(11.25, 3.25, 5.5, 4, 1.5), R(11.25, 9.25, 5.5, 7.5, 1.5), R(3.25, 12.25, 6, 4.5, 1.5)],
  // The frame's panels: the sidebar on the left, the conversation on the right (a window with that side marked).
  sidebar: [R(2.75, 3.75, 14.5, 12.5, 2), 'M7.75 3.75v12.5'],
  'panel-right': [R(2.75, 3.75, 14.5, 12.5, 2), 'M12.25 3.75v12.5'],
  // The office: a tower with its windows, the whole floor at a glance.
  office: ['M4.25 17.25V4.5a1.75 1.75 0 0 1 1.75-1.75h5.5a1.75 1.75 0 0 1 1.75 1.75v12.75', 'M13.25 8.25h1.75a1.75 1.75 0 0 1 1.75 1.75v7.25', 'M2.75 17.25h14.5', 'M7.25 6.5h2.75', 'M7.25 9.75h2.75', 'M7.25 13h2.75'],
  layers: ['M10 2.75l7.25 4-7.25 4-7.25-4z', 'M2.75 10.25l7.25 4 7.25-4', 'M2.75 13.75l7.25 4 7.25-4'],
  door: ['M4.75 17.25V4.5a1.75 1.75 0 0 1 1.75-1.75h7a1.75 1.75 0 0 1 1.75 1.75v12.75', 'M2.75 17.25h14.5', dot(12.25, 10.5)],
  person: [C(10, 6.75, 3.25), 'M4.25 17.25c.7-3.25 2.85-5 5.75-5s5.05 1.75 5.75 5'],
  // Outils
  journal: ['M4.5 5.5h11', 'M4.5 10h11', 'M4.5 14.5h6.5', dot(15, 14.5, 1.1)],
  terminal: [R(2.75, 3.75, 14.5, 12.5, 2), 'M6.25 8l2.5 2-2.5 2', 'M10.75 12.25h3'],
  file: [PAGE, 'M11.25 2.75v5h5', 'M7 11.25h6', 'M7 14h4'],
  'file-plus': [PAGE, 'M11.25 2.75v5h5', 'M10 10.25v5', 'M7.5 12.75h5'],
  pencil: ['M12.6 3.9a1.9 1.9 0 0 1 2.7 0l.8.8a1.9 1.9 0 0 1 0 2.7L7 16.5l-3.5.75.75-3.5z', 'M11.5 5l3.5 3.5'],
  'file-search': ['M3.25 5h7', 'M3.25 9h4.5', 'M3.25 13h4.5', C(13.25, 11.25, 3.5), 'M15.75 13.75l2 2'],
  globe: [C(10, 10, 7.25), 'M2.75 10h14.5', 'M10 2.75c-2.1 2-3.15 4.4-3.15 7.25s1.05 5.25 3.15 7.25', 'M10 2.75c2.1 2 3.15 4.4 3.15 7.25s-1.05 5.25-3.15 7.25'],
  link: ['M8.6 11.4a3.1 3.1 0 0 0 4.4 0l2.6-2.6a3.1 3.1 0 0 0-4.4-4.4l-1 1', 'M11.4 8.6a3.1 3.1 0 0 0-4.4 0l-2.6 2.6a3.1 3.1 0 0 0 4.4 4.4l1-1'],
  users: [C(7.75, 7.25, 2.75), 'M2.75 16.5c.55-2.6 2.45-4 5-4s4.45 1.4 5 4', 'M12.75 4.6a2.75 2.75 0 0 1 0 5.3', 'M14.75 12.75c1.35.55 2.2 1.75 2.5 3.75'],
  checklist: ['M9 5.5h7.5', 'M9 10h7.5', 'M9 14.5h7.5', 'M3.25 5.5l1.25 1.25L6.75 4.5', 'M3.25 10l1.25 1.25L6.75 9', 'M3.25 14.5l1.25 1.25 2.25-2.25'],
  clipboard: ['M7.25 4.25H6A1.75 1.75 0 0 0 4.25 6v9.5A1.75 1.75 0 0 0 6 17.25h8a1.75 1.75 0 0 0 1.75-1.75V6A1.75 1.75 0 0 0 14 4.25h-1.25', R(7.25, 2.75, 5.5, 3, 1), 'M7.5 9.75h5', 'M7.5 13h3.5'],
  question: [C(10, 10, 7.25), 'M7.9 7.9a2.2 2.2 0 1 1 3.05 2.05c-.6.25-.95.7-.95 1.35v.35', dot(10, 14.1)],
  book: ['M15.75 13.75V2.75H6A1.75 1.75 0 0 0 4.25 4.5v11', 'M4.25 15.5A1.75 1.75 0 0 1 6 13.75h9.75', 'M4.25 15.5A1.75 1.75 0 0 0 6 17.25h9.75v-3.5', 'M8 6.5h4.5'],
  // Hand over: work passes from one agent to the other.
  swap: ['M3.75 7h12', 'M12.5 3.75L15.75 7 12.5 10.25', 'M16.25 13h-12', 'M7.5 9.75L4.25 13l3.25 3.25'],
  clock: [C(10, 10, 7.25), 'M10 6v4l2.75 1.75'],
  branch: [C(6.25, 4.75, 1.75), C(6.25, 15.25, 1.75), C(13.75, 6.75, 1.75), 'M6.25 6.5v7', 'M13.75 8.5c0 3-2.5 3.75-7.25 5'],
  message: ['M4.5 3.75h11a1.75 1.75 0 0 1 1.75 1.75v7a1.75 1.75 0 0 1-1.75 1.75H9.25L5.5 17.25v-3H4.5a1.75 1.75 0 0 1-1.75-1.75v-7A1.75 1.75 0 0 1 4.5 3.75z'],
  bolt: ['M11.25 2.5L4.75 11h5l-1 6.5 6.5-8.5h-5z'],
  // A cup, steaming: the screen kept awake (as `caffeinate -d`).
  awake: ['M3.75 8.25h9.5v4a3.75 3.75 0 0 1-3.75 3.75h-2a3.75 3.75 0 0 1-3.75-3.75z', 'M13.25 9.25h.75a2 2 0 0 1 0 4h-.75', 'M7 2.75c-.8.9.8 1.6 0 2.75', 'M10.25 2.75c-.8.9.8 1.6 0 2.75'],
  // "Aa": the terminals' font.
  font: ['M2.75 15.25l3.75-10.5 3.75 10.5', 'M4.1 11.5h4.8', C(14, 12.75, 2.5), 'M16.5 10.25v5'],
  // Waves from a point: Remote Control (the conversation followed from elsewhere).
  remote: [dot(10, 10, 1.4), 'M7.2 7.2a4 4 0 0 0 0 5.6', 'M12.8 7.2a4 4 0 0 1 0 5.6', 'M4.6 4.6a7.6 7.6 0 0 0 0 10.8', 'M15.4 4.6a7.6 7.6 0 0 1 0 10.8'],
  plug: ['M7.25 2.75v3.5', 'M12.75 2.75v3.5', 'M4.75 6.25h10.5v2.5a5.25 5.25 0 0 1-10.5 0z', 'M10 14v3.25'],
  toolbox: [R(2.75, 6.75, 14.5, 10, 1.75), 'M7.25 6.75V5A1.25 1.25 0 0 1 8.5 3.75h3A1.25 1.25 0 0 1 12.75 5v1.75', 'M2.75 11h14.5', 'M8.75 11v1.75h2.5V11'],
  warning: ['M8.7 3.55a1.5 1.5 0 0 1 2.6 0l6.1 10.6a1.5 1.5 0 0 1-1.3 2.25H3.9a1.5 1.5 0 0 1-1.3-2.25z', 'M10 8v3.25', dot(10, 13.75)],
  // Session states in the input: read-only, plain information.
  mail: [R(2.75, 4.5, 14.5, 11, 1.75), 'M3.5 5.75l6.5 4.75 6.5-4.75'],
  hourglass: ['M5.75 2.75h8.5', 'M5.75 17.25h8.5', 'M6.75 2.75c0 3.25 3.25 4.5 3.25 7.25s-3.25 4-3.25 7.25', 'M13.25 2.75c0 3.25-3.25 4.5-3.25 7.25s3.25 4 3.25 7.25'],
  lock: [R(4.25, 8.75, 11.5, 8.5, 1.75), 'M6.75 8.75V6.5a3.25 3.25 0 0 1 6.5 0v2.25', dot(10, 13)],
  info: [C(10, 10, 7.25), 'M10 9.25v4.5', dot(10, 6.6)],
} satisfies Record<string, Stroke[]>;

export type GlyphName = keyof typeof GLYPHS;

/** The pictogram of each protocol tool (the same in the toolbar, the legend and the chat). */
const TOOL: Record<ToolIcon, GlyphName> = {
  terminal: 'terminal', 'file-read': 'file', 'file-edit': 'pencil', 'file-write': 'file-plus', 'file-search': 'file-search',
  'web-search': 'globe', 'web-fetch': 'link', agent: 'users', 'task-list': 'checklist', plan: 'clipboard', question: 'question',
  notebook: 'book', schedule: 'clock', worktree: 'branch', message: 'message', skill: 'bolt', mcp: 'plug', generic: 'toolbox',
};
/** The icon comes from hostile data: a key like `constructor` must never return an inherited member. */
export const toolGlyph = (icon: string): GlyphName => (Object.hasOwn(TOOL, icon) ? TOOL[icon as ToolIcon] : 'toolbox');

/** Family tint: the colour recognises the tool, the label names it; never the colour alone. */
const TOOL_TINT: Record<ToolIcon, string> = {
  terminal: 'mint', 'file-read': 'paper', 'file-edit': 'amber', 'file-write': 'paper', 'file-search': 'sky', 'web-search': 'sky', 'web-fetch': 'sky',
  agent: 'lilac', 'task-list': 'amber', plan: 'amber', question: 'lilac', notebook: 'paper', schedule: 'peach', worktree: 'peach',
  message: 'lilac', skill: 'peach', mcp: 'rose', generic: 'paper',
};
/** Tint of a tool, `paper` if unknown. */
export const toolTintOf = (icon: string): string => (Object.hasOwn(TOOL_TINT, icon) ? TOOL_TINT[icon as ToolIcon] : 'paper');
