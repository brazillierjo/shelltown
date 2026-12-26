// The mode a new conversation starts in, per CLI, in each CLI's own words (issue #73). Pure: Settings › Claude Code and Codex and the new
// conversation dialog read it. The engine decides; this only says what to show and what to send. A permissive choice goes out as
// is and waits for the native gesture on the notch: nothing here can widen a mode.
import type { Ai } from '../core/ai.ts';
import type { RepoConfig } from '../../../shared/protocol/protocol.d.ts';
import type { Key } from '../core/i18n.ts';

/** Claude Code's modes (`claude --permission-mode`, CLI 2.1.292), in the order its own picker cycles them. */
export const CLAUDE_MODES = ['manual', 'acceptEdits', 'plan', 'auto', 'bypassPermissions'] as const;
/** Codex's presets, as codex-cli 0.167 names them in its permissions picker. */
export const CODEX_PRESETS = ['read-only', 'workspace', 'full-access'] as const;
export type CodexPreset = (typeof CODEX_PRESETS)[number] | 'custom';

const LABEL: Record<(typeof CLAUDE_MODES)[number] | CodexPreset, Key> = {
  manual: 'set.perm.manual', acceptEdits: 'set.perm.accept_edits', plan: 'set.perm.plan', auto: 'set.perm.auto', bypassPermissions: 'set.perm.bypass',
  'read-only': 'set.codex_mode.read_only', workspace: 'set.codex_mode.workspace', 'full-access': 'set.codex_mode.full', custom: 'set.codex_mode.custom',
};
/** The words of a mode, either CLI's: Codex's `custom` for anything unknown. */
export const modeLabel = (mode: string): Key => (Object.hasOwn(LABEL, mode) ? LABEL[mode as keyof typeof LABEL] : LABEL.custom);

const PAIRS: Record<(typeof CODEX_PRESETS)[number], { approval: string; sandbox: string }> = {
  'read-only': { approval: 'on-request', sandbox: 'read-only' },
  workspace: { approval: 'on-request', sandbox: 'workspace-write' },
  'full-access': { approval: 'never', sandbox: 'danger-full-access' },
};

/** The approval and sandbox of a preset: what Settings writes. */
export const codexPair = (preset: (typeof CODEX_PRESETS)[number]): { approval: string; sandbox: string } => PAIRS[preset];

/** The preset an approval and a sandbox are; any other pair is `custom`. */
export function codexPreset(approval: unknown, sandbox: unknown): CodexPreset {
  return CODEX_PRESETS.find((p) => PAIRS[p].approval === approval && PAIRS[p].sandbox === sandbox) ?? 'custom';
}

/** Wider than asking: the engine asks the notch before it is a default or before a conversation starts in it (unless the default covers it). */
export function isPermissive(ai: Ai, mode: string): boolean {
  return ai === 'claude' ? mode !== 'manual' && mode !== 'plan' : mode === 'full-access' || mode === 'custom';
}

/** The cautious mode of each CLI. */
export const CAUTIOUS: Record<Ai, string> = { claude: 'manual', codex: 'workspace' };

/** The permissive defaults that hold in a repository not approved yet, as the engine decides (`claude_default_holds`): Claude Code's
 *  Auto, whose conversation runs there with the person's own settings only. */
const BEFORE_APPROVAL: Record<Ai, readonly string[]> = { claude: ['auto'], codex: [] };

/**
 * The mode the dialog preselects for a new conversation: the CLI's default, except a permissive one `BEFORE_APPROVAL` does not keep in a
 * repository whose configuration is not approved yet (`held`: the dialog says why). A `custom` Codex default is offered as Default, the
 * nearest preset.
 */
export function startMode(ai: Ai, fallback: string, repo: RepoConfig['state'] | null): { mode: string; held: boolean } {
  const mode = ai === 'codex' && fallback === 'custom' ? CAUTIOUS.codex : fallback;
  const held = isPermissive(ai, mode) && !BEFORE_APPROVAL[ai].includes(mode) && (repo === 'unreviewed' || repo === 'changed');
  return { mode: held ? CAUTIOUS[ai] : mode, held };
}
