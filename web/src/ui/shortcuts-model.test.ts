import { describe, expect, it } from 'vitest';
import { closesSearch, shortcutHeld } from './shortcuts-model.ts';

describe('app shortcuts', () => {
  it('reads Cmd everywhere', () => {
    expect(shortcutHeld({ metaKey: true, ctrlKey: false }, false)).toBe(true);
    expect(shortcutHeld({ metaKey: true, ctrlKey: false }, true)).toBe(true);
  });
  it('leaves Ctrl to a text field (macOS text editing: Ctrl+N, Ctrl+K…), and reads it elsewhere', () => {
    expect(shortcutHeld({ metaKey: false, ctrlKey: true }, true)).toBe(false);
    expect(shortcutHeld({ metaKey: false, ctrlKey: true }, false)).toBe(true);
  });
  it('needs a modifier', () => {
    expect(shortcutHeld({ metaKey: false, ctrlKey: false }, false)).toBe(false);
  });
  it('closes the search before a command opens a layer over it', () => {
    for (const c of ['new', 'waiting', 'legend', 'dashboard', 'tour', 'terminals']) expect(closesSearch(c)).toBe(true);
    expect(closesSearch('search')).toBe(false);
    expect(closesSearch('floor.up')).toBe(false);
    expect(closesSearch('sidebar')).toBe(false);
  });
});
