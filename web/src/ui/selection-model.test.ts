import { describe, expect, it } from 'vitest';
import { Selection, rowClick } from './selection-model.ts';

const order = ['a', 'b', 'c', 'd', 'e'];

describe('Selection', () => {
  it('toggles rows with ⌘-click', () => {
    const s = new Selection();
    s.toggle('b'); s.toggle('d');
    expect(s.ids(order)).toEqual(['b', 'd']);
    s.toggle('b');
    expect(s.ids(order)).toEqual(['d']);
  });

  it('extends from the last row clicked, in either direction', () => {
    const s = new Selection();
    s.toggle('b'); s.extend('d', order);
    expect(s.ids(order)).toEqual(['b', 'c', 'd']);
    s.toggle('e'); s.extend('c', order);
    expect(s.ids(order)).toEqual(['b', 'c', 'd', 'e']);
  });

  it('starts at the row when there is no anchor, and ignores a row that is not listed', () => {
    const s = new Selection();
    s.extend('c', order);
    expect(s.ids(order)).toEqual(['c']);
    s.extend('zz', order);
    expect(s.size).toBe(1);
  });

  it('returns the ids in the list order, whatever the click order', () => {
    const s = new Selection();
    s.toggle('d'); s.toggle('a');
    expect(s.ids(order)).toEqual(['a', 'd']);
  });

  it('keeps a lone row for a right-click outside the selection', () => {
    const s = new Selection();
    s.toggle('a'); s.toggle('b'); s.only('e');
    expect(s.ids(order)).toEqual(['e']);
  });

  it('clears, and says whether there was something', () => {
    const s = new Selection();
    expect(s.clear()).toBe(false);
    s.toggle('a');
    expect(s.clear()).toBe(true);
    expect(s.size).toBe(0);
  });

  it('prunes what left the list, and changes its key with its content', () => {
    const s = new Selection();
    s.toggle('a'); s.toggle('c');
    const k = s.key();
    expect(s.prune(['a', 'b'])).toBe(true);
    expect(s.ids(order)).toEqual(['a']);
    expect(s.key()).not.toBe(k);
    expect(s.prune(['a', 'b'])).toBe(false);
  });
});

describe('a click on a row', () => {
  const plain = { metaKey: false, shiftKey: false }, meta = { metaKey: true, shiftKey: false }, shift = { metaKey: false, shiftKey: true };
  it('opens it, or toggles and extends the selection with ⌘ and ⇧', () => {
    expect(rowClick(plain, false)).toBe('open');
    expect(rowClick(meta, false)).toBe('toggle');
    expect(rowClick(shift, false)).toBe('extend');
  });
  it('checks it in select mode, where ⇧ still extends', () => {
    expect(rowClick(plain, true)).toBe('toggle');
    expect(rowClick(meta, true)).toBe('toggle');
    expect(rowClick(shift, true)).toBe('extend');
  });
});
