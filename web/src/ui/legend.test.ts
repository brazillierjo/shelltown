import { describe, expect, it } from 'vitest';
import protocolSrc from '../../../shared/protocol/protocol.d.ts?raw';
import { t, type Key } from '../core/i18n.ts';
import { TOOL_ICONS } from './icons.ts';
import { LEGEND_KEYS, LEGEND_SECTIONS, LEGEND_STATES, LEGEND_TOOL_ICONS, STATE_KEY, STATE_ORDER } from './legend-model.ts';

/** The protocol states, read from the generated file: a new state without a legend entry makes this test fail. */
const protocolStates = (): string[] => {
  const m = /export type SessionState = ([^;]+);/.exec(protocolSrc);
  if (m === null) throw new Error('SessionState not found in the protocol');
  return [...m[1].matchAll(/"([a-z_]+)"/g)].map((x) => x[1]);
};

/** The protocol tool families, read from the generated file. */
const protocolToolIcons = (): string[] => {
  const m = /export type ToolIcon = ([^;]+);/.exec(protocolSrc);
  if (m === null) throw new Error('ToolIcon not found in the protocol');
  return [...m[1].matchAll(/"([a-z-]+)"/g)].map((x) => x[1]);
};

describe('legend', () => {
  it('every pixel icon a tool bubble can show has its entry, once', () => {
    const drawn = new Set(protocolToolIcons().map((f) => TOOL_ICONS[f] ?? 'toolbox'));
    const listed = LEGEND_TOOL_ICONS.map((f) => TOOL_ICONS[f]);
    expect(new Set(listed).size).toBe(listed.length);
    expect([...new Set(listed)].sort()).toEqual([...drawn].sort());
  });

  it('every protocol state has its entry, without duplicates', () => {
    const states = protocolStates();
    expect(states.length).toBeGreaterThan(0);
    expect([...STATE_ORDER].sort()).toEqual([...states].sort());
    expect(Object.keys(STATE_KEY).sort()).toEqual([...states].sort());
    expect(LEGEND_STATES.map((e) => e.id).sort()).toEqual(states.map((s) => `state.${s}`).sort());
  });

  it('every cited text exists, and the entries have a unique identifier', () => {
    const ids = new Set<string>();
    const keys: Key[] = [];
    for (const sec of [...LEGEND_SECTIONS, { title: 'help.sec.keys' as Key, entries: LEGEND_KEYS }]) {
      keys.push(sec.title);
      for (const en of sec.entries) {
        expect(ids.has(en.id), en.id).toBe(false);
        ids.add(en.id);
        keys.push(en.name, en.text);
        if (en.sign.k === 'chip') keys.push(en.sign.text);
        if (en.sign.k === 'keys') for (const k of en.sign.keys) if (k.startsWith('legend.')) keys.push(k as Key);
      }
    }
    for (const k of keys) expect(t(k), k).toBeTruthy();
  });

  it('no text longer than two lines (90 characters in the panel)', () => {
    for (const en of [...LEGEND_SECTIONS.flatMap((sec) => sec.entries), ...LEGEND_KEYS]) expect(t(en.text).length, en.id).toBeLessThanOrEqual(90);
  });
});
