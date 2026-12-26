import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { SoundEngine } from './engine.ts';

describe('native sound routing', () => {
  beforeEach(() => {
    vi.stubGlobal('window', { addEventListener: vi.fn() });
    vi.stubGlobal('document', { visibilityState: 'visible', hasFocus: () => true });
  });
  afterEach(() => { vi.unstubAllGlobals(); });
  it('stays silent until enabled, restores engine categories, routes previews without Web Audio', async () => {
    const route = vi.fn();
    const sound = new SoundEngine(route);
    await sound.preview('request');
    sound.play('success');
    expect(route).not.toHaveBeenCalled();
    sound.restore(true, 0.25, { 'sound.finished': false, 'sound.needsYou': true, 'sound.interface': false });
    expect(route).not.toHaveBeenCalled(); // Restoration never announces old work.
    sound.play('success'); sound.play('interface');
    expect(route).not.toHaveBeenCalled();
    sound.play('request', true);
    expect(route).not.toHaveBeenCalled();
    sound.play('request');
    expect(route).toHaveBeenLastCalledWith('request', false, false);
    await sound.preview('success'); // Explicit preview can audition a muted category.
    expect(route).toHaveBeenLastCalledWith('success', false, true);
    sound.setVolume(0);
    route.mockClear(); await sound.preview('request'); sound.play('request');
    expect(route).not.toHaveBeenCalled();
    sound.setVolume(0.4); await sound.set(false); await sound.preview('request'); sound.play('request');
    expect(route).not.toHaveBeenCalled();
  });
  it('coalesces a completion burst before it can flood the engine request channel', () => {
    const route = vi.fn();
    const sound = new SoundEngine(route);
    sound.restore(true, 0.4);
    for (let i = 0; i < 100; i++) sound.play(i % 2 ? 'failure' : 'success');
    expect(route).toHaveBeenCalledTimes(1);
  });

});
