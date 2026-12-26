// The terminals' font (every terminal: a conversation's, the wall's, the tools' shell), its pure logic: the fonts offered, the family
// and size xterm draws with, and which of them the Mac has. Only fonts already on the Mac: Shelltown ships none and loads none. The
// macOS ones are always offered; the others (popular coding fonts) only when installed. The default is Maple Mono where the Mac has
// it, else SF Mono (the interface's own monospace).

export interface FontChoice {
  /** Kept in the settings: lowercase letters, digits and hyphens. */
  id: string;
  /** Shown in the menus, in its own font. */
  name: string;
  /** The CSS families, best first; the fallback is added after them. */
  family: string;
  /** Comes with macOS: always offered. */
  system?: true;
}

/** What follows every family: a glyph a font lacks is drawn by a monospaced font of the Mac. */
const FALLBACK = 'Menlo, monospace';

/** The interface's own monospace: the default where the Mac lacks Maple Mono. */
const SF_MONO: FontChoice = { id: 'sf-mono', name: 'SF Mono', family: 'ui-monospace, "SF Mono"', system: true };

export const FONT_CHOICES: readonly FontChoice[] = [
  SF_MONO,
  { id: 'menlo', name: 'Menlo', family: 'Menlo', system: true },
  { id: 'monaco', name: 'Monaco', family: 'Monaco', system: true },
  { id: 'andale-mono', name: 'Andale Mono', family: '"Andale Mono"', system: true },
  { id: 'courier-new', name: 'Courier New', family: '"Courier New"', system: true },
  { id: 'jetbrains-mono', name: 'JetBrains Mono', family: '"JetBrains Mono"' },
  { id: 'jetbrains-mono-nf', name: 'JetBrainsMono Nerd Font', family: '"JetBrainsMono Nerd Font Mono", "JetBrainsMono Nerd Font"' },
  { id: 'fira-code', name: 'Fira Code', family: '"Fira Code"' },
  { id: 'fira-code-nf', name: 'FiraCode Nerd Font', family: '"FiraCode Nerd Font Mono", "FiraCode Nerd Font"' },
  { id: 'geist-mono', name: 'Geist Mono', family: '"Geist Mono"' },
  { id: 'cascadia-code', name: 'Cascadia Code', family: '"Cascadia Code", "Cascadia Mono"' },
  { id: 'source-code-pro', name: 'Source Code Pro', family: '"Source Code Pro"' },
  { id: 'ibm-plex-mono', name: 'IBM Plex Mono', family: '"IBM Plex Mono"' },
  { id: 'hack', name: 'Hack', family: 'Hack, "Hack Nerd Font Mono"' },
  { id: 'iosevka', name: 'Iosevka', family: 'Iosevka, "Iosevka Term"' },
  { id: 'maple-mono', name: 'Maple Mono', family: '"Maple Mono NF", "Maple Mono"' },
  { id: 'meslo', name: 'Meslo', family: '"MesloLGS NF", "MesloLGM Nerd Font Mono", "Meslo LG M"' },
  { id: 'roboto-mono', name: 'Roboto Mono', family: '"Roboto Mono"' },
  { id: 'ubuntu-mono', name: 'Ubuntu Mono', family: '"Ubuntu Mono"' },
  { id: 'victor-mono', name: 'Victor Mono', family: '"Victor Mono"' },
  { id: 'inconsolata', name: 'Inconsolata', family: 'Inconsolata' },
];

/** The font drawn when the person chose none: Maple Mono where the Mac has it (`offered`, from `offeredFonts`), else SF Mono. */
export const defaultFont = (offered: readonly FontChoice[]): FontChoice => offered.find((c) => c.id === 'maple-mono') ?? SF_MONO;

/** The size xterm draws at when the person chose none, and the sizes they may choose (whole pixels). */
export const DEFAULT_SIZE = 12.5;
const MIN_SIZE = 10;
const MAX_SIZE = 20;
/** The sizes Settings lists (0, the default, before them). */
export const TERM_SIZES: readonly number[] = [10, 11, 12, 13, 14, 15, 16, 18, 20];

/** A font's families, from its id; the interface's own monospace (`fallback`) for none or an unknown one. */
export function fontFamily(id: string, fallback: string): string {
  const f = FONT_CHOICES.find((c) => c.id === id);
  return f === undefined ? fallback : `${f.family}, ${FALLBACK}`;
}

/** A size kept (0: none chosen) as xterm draws it. */
export const fontSize = (n: number): number => (Number.isInteger(n) && n >= MIN_SIZE && n <= MAX_SIZE ? n : DEFAULT_SIZE);

/** One step smaller (-1) or larger (1) than `now` (0: the default): whole pixels, within the sizes offered. */
export function stepSize(now: number, dir: -1 | 1): number {
  const at = fontSize(now);
  const next = dir > 0 ? Math.floor(at) + 1 : Math.ceil(at) - 1;
  return Math.min(MAX_SIZE, Math.max(MIN_SIZE, next));
}

/** The fonts offered: the Mac's own, then those installed (`has` tells, from a family's first name). */
export const offeredFonts = (has: (family: string) => boolean): FontChoice[] => FONT_CHOICES.filter((c) => c.system === true || has(c.family));
