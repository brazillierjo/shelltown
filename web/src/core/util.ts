// Small helpers the panels share: a request key, a byte count as the engine counts it, the reason code of an engine refusal, dates,
// the projects a folder choice offers.
import type { Project } from './client.ts';
import { duration, getLang, t, type Key } from './i18n.ts';

/** The person's projects, as every folder choice offers them (New session, the tools' terminal): those the engine lists (a folder that
 *  still exists, outside temporary places), the latest used first. */
export const offeredProjects = (projects: Iterable<Project>): Project[] =>
  [...projects].filter((p) => p.kind !== 'virtual' && p.listed === true).sort((a, b) => (b.lastActiveAt ?? 0) - (a.lastActiveAt ?? 0));

/** A fresh idempotency key. */
export const uid = (): string => (crypto.randomUUID !== undefined ? crypto.randomUUID() : `k-${Date.now()}-${Math.random().toString(36).slice(2)}`);

/** Bytes of a text as the engine counts them. */
export const byteLength = (text: string): number => new TextEncoder().encode(text).length;

/** The reason of an engine refusal (`handover.no_project`, `gesture.repo_trust`…), or null. */
function reasonOf(e: unknown): { code?: unknown; text?: unknown } | null {
  try { return (JSON.parse((e as Error).message) as { reason?: { code?: unknown; text?: unknown } | null }).reason ?? null; } catch { return null; }
}
/** The reason code of an engine refusal, or null. */
export function reasonCode(e: unknown): string | null { const c = reasonOf(e)?.code; return typeof c === 'string' ? c : null; }
/** The reason's words, in the app's language (the engine's text: show it as plain text), or null. */
export function reasonText(e: unknown): string | null { const x = reasonOf(e)?.text; return typeof x === 'string' && x !== '' ? x : null; }

/** A date in the language of the app. */
export function when(at: number): string {
  try { return new Date(at).toLocaleDateString(getLang(), { dateStyle: 'medium' }); } catch { return new Date(at).toISOString().slice(0, 10); }
}

/** "4 min ago", "just now"; `none` says it when there is no date. */
export const ago = (at: number | null, none: Key = 'card.none'): string => (at === null ? t(none) : Date.now() - at < 60000 ? t('dash.just_now') : t('dash.ago', { d: duration(Date.now() - at) }));
