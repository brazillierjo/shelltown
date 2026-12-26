// Claude Code's models for the pickers (issue 114). Claude Code lists none itself: its aliases follow the latest model of each family,
// and the versions are the ones its CLI knows (Claude Code 2.1.292), newest first. This list is updated with its releases. `[1m]`:
// the million-token context. What it runs when Shelltown passes none comes from the person's own settings (`claude.defaults`).

/** Each model Claude Code takes as `--model`, with its name for people. */
export const CLAUDE_MODEL_CHOICES: readonly (readonly [string, string])[] = [
  ['opus', 'Opus'], ['opus[1m]', 'Opus · 1M'], ['claude-opus-5-5', 'Opus 5.5'], ['claude-opus-5', 'Opus 5'], ['claude-opus-4-8', 'Opus 4.8'],
  ['sonnet', 'Sonnet'], ['sonnet[1m]', 'Sonnet · 1M'], ['claude-sonnet-5-5', 'Sonnet 5.5'], ['claude-sonnet-5', 'Sonnet 5'], ['claude-sonnet-4-6', 'Sonnet 4.6'],
  ['haiku', 'Haiku'], ['claude-haiku-4-5', 'Haiku 4.5'],
];

/** Every model a picker or a setting may hold: Claude Code's own choice (`''`), then the list. */
export const CLAUDE_MODEL_IDS: readonly string[] = ['', ...CLAUDE_MODEL_CHOICES.map(([id]) => id)];

/** A model's name for people: the list's, else as written. */
export const claudeModelLabel = (id: string): string => CLAUDE_MODEL_CHOICES.find(([v]) => v === id)?.[1] ?? id;

/** What Claude Code runs by itself, as its settings say (`claude.defaults`): null for what they do not set. */
export interface ClaudeDefaults { model: string | null; effort: string | null }
export const NO_CLAUDE_DEFAULTS: ClaudeDefaults = { model: null, effort: null };

/** The first entry of a picker (`''`: Shelltown passes nothing): named after what Claude Code will really run when its settings say
 *  (issue 113), with `fromSettings`; `own` only when nothing says it. */
export const ownChoice = (value: string | null, label: (v: string) => string, fromSettings: (name: string) => string, own: string): string =>
  value === null ? own : fromSettings(label(value));
