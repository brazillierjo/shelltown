import { describe, expect, it } from 'vitest';
import { Client, mergePatch } from './client.ts';
import { createReplayTransport } from './replay.ts';

describe('mergePatch (RFC 7396)', () => {
  it('merges objects, replaces arrays, deletes on null', () => {
    const out = mergePatch({ a: 1, b: { c: 2, d: 3 }, e: [1, 2] }, { b: { c: 9 }, e: [3], a: null });
    expect(out).toEqual({ a: null, b: { c: 9, d: 3 }, e: [3] });
  });
});

describe('protocol client', () => {
  it('receives the replay snapshot, then the events', async () => {
    const client = new Client(createReplayTransport({ sessions: 8, rooms: 3, script: false, seed: 1 }), 'fr');
    await new Promise<void>((resolve) => { const off = client.bus.on('snapshot', () => { off(); resolve(); }); });
    expect(client.model.sessions.size).toBeGreaterThanOrEqual(8);
    expect(client.model.rooms.size).toBeGreaterThan(1);
    expect(client.link.synced).toBe(true);
    const id = [...client.model.sessions.keys()][0];
    const res = await client.request('session.list', {});
    expect(res).toBeTruthy();
    expect(client.model.sessions.has(id)).toBe(true);
    client.close();
  });
});
