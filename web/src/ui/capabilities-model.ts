// Capabilities (issue #41): what the panel says about the protocol answer, with no DOM so it can be tested. Names, descriptions and
// origins come from files (possibly of a repository that is not approved): untrusted text, shown with `textContent` only.
import type { CapabilityItem, CapabilityProvider, Requests } from '../../../shared/protocol/protocol.d.ts';
import type { Key } from '../core/i18n.ts';

/** The answer to `capabilities.get`. */
export type CapabilitiesGetResult = Requests['capabilities.get']['result'];
export type CapabilityState = CapabilityItem['state'];
export type CapabilityKind = CapabilityItem['kind'];
export type StateFilter = 'all' | CapabilityState;
export const STATE_FILTERS: readonly StateFilter[] = ['all', 'loaded', 'available', 'not_loaded', 'needs_approval', 'disabled'];
const KIND_ORDER: readonly CapabilityKind[] = ['skill', 'command', 'mcp_server', 'plugin'];

/** Items matching the state filter and the search words (every word, anywhere in name, description or origin). */
export function filterItems(items: readonly CapabilityItem[], state: StateFilter, query: string): CapabilityItem[] {
  const words = query.toLowerCase().split(/\s+/).filter((w) => w !== '');
  return items.filter((i) => {
    if (state !== 'all' && i.state !== state) return false;
    if (words.length === 0) return true;
    const hay = `${i.name}\n${i.description ?? ''}\n${i.from}\n${i.target ?? ''}`.toLowerCase();
    return words.every((w) => hay.includes(w));
  });
}

/** One provider's items, grouped by kind in a fixed order (skills, commands, connectors, plugins), empty groups left out. */
export function groupByKind(items: readonly CapabilityItem[]): { kind: CapabilityKind; items: CapabilityItem[] }[] {
  return KIND_ORDER.map((kind) => ({ kind, items: items.filter((i) => i.kind === kind) })).filter((g) => g.items.length > 0);
}

/** Providers always come Claude first, then Codex. */
export const orderedProviders = (providers: readonly CapabilityProvider[]): CapabilityProvider[] =>
  (['claude', 'codex'] as const).flatMap((id) => providers.filter((p) => p.provider === id));

export const stateKey = (s: CapabilityState): Key => `capabilities.state.${s}`;
export const stateHintKey = (s: CapabilityState): Key => `capabilities.hint.${s}`;
export const kindKey = (k: CapabilityKind): Key => `capabilities.kind.${k}`;
export const scopeKey = (s: CapabilityItem['scope']): Key => `capabilities.scope.${s}`;

/** The sentence that says where the answer comes from: what the session loaded, or only what is configured, and why. */
export function liveKey(live: CapabilitiesGetResult['live']): Key {
  return live.known || live.reason === null ? 'capabilities.live.known' : (`capabilities.live.${live.reason}` as Key);
}

const STATUS_TONE: Readonly<Record<string, 'ok' | 'warn'>> = { connected: 'ok', failed: 'warn', 'needs-auth': 'warn', pending: 'warn', disabled: 'warn' };
const STATUS_KEYS: Readonly<Record<string, Key>> = {
  connected: 'capabilities.status.connected', failed: 'capabilities.status.failed', 'needs-auth': 'capabilities.status.needs_auth',
  pending: 'capabilities.status.pending', disabled: 'capabilities.status.disabled',
};
/** A status the session gave: a known one is translated, an unknown one is shown as it came (already neutralised by the engine). */
export function statusText(status: string, translate: (k: Key) => string): string {
  const k = STATUS_KEYS[status];
  return k === undefined ? status : translate(k);
}
export const statusTone = (status: string): 'ok' | 'warn' | 'plain' => STATUS_TONE[status] ?? 'plain';

/** True for an item whose live state is a problem the person can act on (a connector that failed or needs to sign in). */
export const needsAttention = (i: CapabilityItem): boolean => i.state === 'loaded' && i.status !== null && statusTone(i.status) === 'warn';

/** Counts per state, for the summary line. */
export function countByState(items: readonly CapabilityItem[]): Record<CapabilityState, number> {
  const out: Record<CapabilityState, number> = { loaded: 0, available: 0, not_loaded: 0, disabled: 0, needs_approval: 0 };
  for (const i of items) out[i.state] += 1;
  return out;
}

/** The repository is listed but its files are not loaded by sessions Shelltown starts. */
export const repoHeldBack = (r: CapabilitiesGetResult): boolean => r.repoState !== null && (r.repoState.state === 'unreviewed' || r.repoState.state === 'changed');

/** Which projects the scope selector lists: the person's (`listed`, as the New session folder list), and, while the demo runs, its invented ones (they have no folder). */
export function selectableProjects(projects: Iterable<{ id: string; name: string; kind: string; listed?: boolean }>, demoActive: boolean): { id: string; name: string }[] {
  return [...projects].filter((p) => (p.kind === 'virtual' ? demoActive : p.listed === true)).map((p) => ({ id: p.id, name: p.name })).sort((a, b) => a.name.localeCompare(b.name));
}
