import { describe, expect, it } from 'vitest';
import { renamedTitle, renameFieldKey, startsRename } from './header-model.ts';

const press = (key: string, mods: Partial<{ metaKey: boolean; ctrlKey: boolean; altKey: boolean; repeat: boolean }> = {}) => ({ key, metaKey: false, ctrlKey: false, altKey: false, repeat: false, ...mods });
const typed = (key: string, o: Partial<{ isComposing: boolean; keyCode: number }> = {}) => ({ key, isComposing: false, keyCode: 0, ...o });

describe('the title starts its rename from the keyboard', () => {
  it('with Enter or F2, and Space as on any button', () => {
    expect(startsRename(press('Enter'))).toBe(true);
    expect(startsRename(press('F2'))).toBe(true);
    expect(startsRename(press(' '))).toBe(true);
  });
  it('not with another key, nor with a modifier (the panel keeps ⌘F and its shortcuts)', () => {
    expect(startsRename(press('a'))).toBe(false);
    expect(startsRename(press('Tab'))).toBe(false);
    expect(startsRename(press('Escape'))).toBe(false);
    expect(startsRename(press('Enter', { metaKey: true }))).toBe(false);
    expect(startsRename(press('F2', { ctrlKey: true }))).toBe(false);
    expect(startsRename(press(' ', { altKey: true }))).toBe(false);
  });
  it('not with a key held down: the Enter that saved the name gives the focus back to the title, which must not reopen', () => {
    expect(startsRename(press('Enter', { repeat: true }))).toBe(false);
  });
});

describe('the rename field', () => {
  it('keeps the name with Enter and gives the old one back with Escape', () => {
    expect(renameFieldKey(typed('Enter'))).toBe('save');
    expect(renameFieldKey(typed('Escape'))).toBe('cancel');
    expect(renameFieldKey(typed('a'))).toBeNull();
  });
  it('leaves the Enter that confirms an input method composition alone, however WebKit reports it', () => {
    expect(renameFieldKey(typed('Enter', { isComposing: true }))).toBeNull();
    expect(renameFieldKey(typed('Enter', { keyCode: 229 }))).toBeNull();
    expect(renameFieldKey(typed('Escape', { isComposing: true }))).toBeNull();
  });
});

describe('the name sent', () => {
  it('is the trimmed text typed', () => {
    expect(renamedTitle('  Cache, second pass ', 'Cache')).toBe('Cache, second pass');
    expect(renamedTitle('First name', null)).toBe('First name');
  });
  it('is nothing for an empty name or the same name: the session keeps its own', () => {
    expect(renamedTitle('', 'Cache')).toBeNull();
    expect(renamedTitle('   ', 'Cache')).toBeNull();
    expect(renamedTitle(' Cache ', 'Cache')).toBeNull();
    expect(renamedTitle('', null)).toBeNull();
  });
});
