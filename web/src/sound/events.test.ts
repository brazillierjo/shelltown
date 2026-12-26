import { describe, expect, it, vi } from 'vitest';
import { Bus } from '../core/bus.ts';
import type { Client, ClientEvents, Session } from '../core/client.ts';
import type { SoundEngine } from './engine.ts';
import { installSoundEvents } from './events.ts';

describe('sound event ownership', () => {
  it('ignores snapshots, catch-up and unchanged states; distinguishes outcomes and viewing', () => {
    const bus = new Bus<ClientEvents>();
    const link = { synced: true };
    const play = vi.fn();
    installSoundEvents({ bus, link } as Client, { play } as unknown as SoundEngine, () => 'ses_selected');
    const update = (state: string, previous: string, id = 'ses_other'): void => {
      bus.emit('session:updated', { session: { id, state } as Session, previous: { state: previous } as Session, patch: {} });
    };
    update('done', 'working');
    update('error', 'working', 'ses_selected');
    expect(play.mock.calls).toEqual([['success', false], ['failure', true]]);
    play.mockClear();
    update('done', 'done');
    update('waiting_permission', 'working');
    link.synced = false; update('done', 'working');
    expect(play).not.toHaveBeenCalled();
  });
});
