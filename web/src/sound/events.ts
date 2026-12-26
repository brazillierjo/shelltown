// Existing protocol events only; snapshots and replay catch-up never make sound.
import type { Client } from '../core/client.ts';
import type { SoundEngine } from './engine.ts';

export function installSoundEvents(client: Client, sound: SoundEngine, selectedId: () => string | null): void {
  client.bus.on('session:updated', ({ session, previous }) => {
    if (!client.link.synced) return;
    const looking = selectedId() === session.id;
    if (session.state === 'done' && previous.state !== 'done') sound.play('success', looking);
    else if (session.state === 'error' && previous.state !== 'error') sound.play('failure', looking);
  });
}
