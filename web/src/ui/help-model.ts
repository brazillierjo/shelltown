// Help: what the "?" panel at the top right says, without DOM, so it can be tested. Six folded sections: Shelltown in one minute, what
// the signs mean (the legend, legend-model.ts), the terminal of Claude Code, the terminal of Codex, Shelltown's keys, the introduction.
// Text only: nothing here types into a terminal or runs anything; "Show" points at a zone of the window.
//
// The terminal tips are the CLIs' own gestures and commands, never a copy of their help. Each one was checked on a version of the
// CLI (`checked`, the version its `--version` gives) against that version's own strings, help or documentation, without any
// conversation; the panel hides a tip when the installed CLI is older than that version, its version unreadable or the CLI absent.
// Checking a newer CLI: confirm each tip on it, then raise `checked` (or drop the tip it lost).
import type { Key } from '../core/i18n.ts';
import { compareVersions } from '../core/release-notes.ts';

/** A zone of the window that "Show" points at: a button of the corner rings, or the office shows what can be clicked. */
export type ShowTarget = 'dashboard' | 'reveal';

/** One line of "Shelltown in one minute". */
export interface Basic { id: string; name: Key; text: Key; show?: ShowTarget }

export const HELP_BASICS: Basic[] = [
  { id: 'office', name: 'help.office', text: 'help.office.t' },
  { id: 'rooms', name: 'help.rooms', text: 'help.rooms.t', show: 'reveal' },
  { id: 'city', name: 'help.city', text: 'help.city.t' },
  { id: 'terminal', name: 'help.terminal', text: 'help.terminal.t' },
  { id: 'dictation', name: 'help.dictation', text: 'help.dictation.t' },
  { id: 'notch', name: 'help.notch', text: 'help.notch.t' },
  { id: 'dashboard', name: 'legend.dashboard', text: 'help.dashboard.t', show: 'dashboard' },
  { id: 'memories', name: 'memory.title', text: 'help.memories.t', show: 'reveal' },
  { id: 'handover', name: 'help.handover', text: 'help.handover.t' },
  { id: 'assistants', name: 'help.assistants', text: 'help.assistants.t' },
  { id: 'seasons', name: 'help.seasons', text: 'help.seasons.t' },
];

export type Cli = 'claude' | 'codex';

/** A gesture or a command of a CLI's terminal. `keys`: what is pressed or typed (a `legend.*` key names a key in the app's language;
 *  a word after "/" is a command). `checked`: the CLI version it was checked on. */
export interface Tip { id: string; keys: string[]; name: Key; text: Key; checked: string }

/** The terminal of one CLI: its tips, then where it says more (`more`, with `cmd` typed in its terminal). */
export interface CliHelp { tips: Tip[]; more: { text: Key; cmd: string } }

// Checked against `claude` 2.1.292: its command table (`/focus` toggles the focus view, a bench trial with a fake API saw it, `/voice`
// "hold space to speak", the dictation language in `/config`, `/model`,
// `/compact`, `/resume`, `/statusline`, `/help`), its default key bindings (`ctrl+j` new line, `shift+tab` mode, `escape` cancel) and
// its hints ("Double-tap esc to rewind", "@ for file paths", "! for shell mode", "/ for commands"). The image is Shelltown's own
// gesture for a Claude Code it hosts (decision 0032).
const CLAUDE = '2.1.292';
// Checked against `codex` 0.167.1 (`codex-cli 0.167.1`): its tips, its slash commands, its default key map (`ctrl-j` new line,
// `esc` interrupt) and its shortcut overlay ("@ Mention files", "esc esc Edit last message", "ctrl+v Paste image"), at the tag
// `rust-v0.167.1`. It has no `/help`: `?` on an empty prompt lists its shortcuts.
const CODEX = '0.167.1';

const tip = (id: string, keys: string[], name: Key, text: Key, checked: string): Tip => ({ id, keys, name, text, checked });

export const HELP_CLIS: Record<Cli, CliHelp> = {
  claude: { more: { text: 'help.more', cmd: '/help' }, tips: [
    tip('newline', ['⌃J'], 'help.tip.newline', 'help.tip.newline.t', CLAUDE),
    tip('interrupt', ['legend.esc'], 'help.tip.interrupt', 'help.tip.interrupt.t', CLAUDE),
    tip('rewind', ['legend.esc', 'legend.esc'], 'help.tip.rewind', 'help.tip.rewind.t', CLAUDE),
    tip('mode', ['⇧⇥'], 'help.tip.mode', 'help.tip.mode.t', CLAUDE),
    tip('file', ['@'], 'help.tip.file', 'help.tip.file.t', CLAUDE),
    tip('shell', ['!'], 'help.tip.shell', 'help.tip.shell.t', CLAUDE),
    tip('commands', ['/'], 'help.tip.commands', 'help.tip.commands.t', CLAUDE),
    tip('focus', ['/focus'], 'help.tip.focus', 'help.tip.focus.t', CLAUDE),
    tip('image', ['⌘V'], 'help.tip.image', 'help.tip.image.t', CLAUDE),
    tip('voice', ['/voice'], 'help.tip.voice', 'help.tip.voice.t', CLAUDE),
    tip('model', ['/model'], 'help.tip.model', 'help.tip.model.t', CLAUDE),
    tip('compact', ['/compact'], 'help.tip.compact', 'help.tip.compact.t', CLAUDE),
    tip('resume', ['/resume'], 'help.tip.resume', 'help.tip.resume.t', CLAUDE),
    tip('statusline', ['/statusline'], 'help.tip.statusline', 'help.tip.statusline.t', CLAUDE),
  ] },
  codex: { more: { text: 'help.more_empty', cmd: '?' }, tips: [
    tip('newline', ['⌃J'], 'help.tip.newline', 'help.tip.newline.t', CODEX),
    tip('interrupt', ['legend.esc'], 'help.tip.interrupt', 'help.tip.interrupt.t', CODEX),
    tip('edit', ['legend.esc', 'legend.esc'], 'help.tip.edit', 'help.tip.edit.t', CODEX),
    tip('file', ['@'], 'help.tip.file', 'help.tip.file.t', CODEX),
    tip('shell', ['!'], 'help.tip.shell', 'help.tip.shell.t', CODEX),
    tip('commands', ['/'], 'help.tip.commands', 'help.tip.commands.t', CODEX),
    tip('image', ['⌃V'], 'help.tip.image', 'help.tip.image_codex.t', CODEX),
    tip('model', ['/model'], 'help.tip.model', 'help.tip.model_codex.t', CODEX),
    tip('review', ['/review'], 'help.tip.review', 'help.tip.review.t', CODEX),
    tip('compact', ['/compact'], 'help.tip.compact', 'help.tip.compact.t', CODEX),
    tip('voice', ['/voice'], 'help.tip.voice_codex', 'help.tip.voice_codex.t', CODEX),
  ] },
};

/** "2.1.292 (Claude Code)", "codex-cli 0.167.1" → "2.1.292", "0.167.1"; null when no version can be read. */
export function versionOf(text: string | null | undefined): string | null {
  return /\d+\.\d+(?:\.\d+)?/.exec(text ?? '')?.[0] ?? null;
}

/** The tips the installed CLI has: those checked on its version or an older one; none when it is absent or its version unreadable. */
export function tipsFor(help: CliHelp, installed: { found: boolean; version: string | null } | null | undefined): Tip[] {
  const have = installed?.found === true ? versionOf(installed.version) : null;
  return have === null ? [] : help.tips.filter((x) => compareVersions(have, x.checked) >= 0);
}

export type HelpSectionId = 'basics' | 'signs' | Cli | 'keys' | 'intro';

/** The six sections, in order, folded when the panel opens. "signs" is the legend (LEGEND_SECTIONS), "keys" its keyboard (LEGEND_KEYS). */
export const HELP_SECTIONS: { id: HelpSectionId; title: Key }[] = [
  { id: 'basics', title: 'help.sec.basics' },
  { id: 'signs', title: 'help.sec.signs' },
  { id: 'claude', title: 'help.sec.claude' },
  { id: 'codex', title: 'help.sec.codex' },
  { id: 'keys', title: 'help.sec.keys' },
  { id: 'intro', title: 'help.sec.intro' },
];
