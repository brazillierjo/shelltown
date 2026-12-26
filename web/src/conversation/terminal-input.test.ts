import { describe, expect, it } from 'vitest';
import { INPUT_MAX, inputPieces, keepsMouseMode, newLineKey, selectionSpan, theirs } from './terminal-input.ts';

describe('terminal input pieces', () => {
  it('a key or a short text goes as it is', () => {
    expect(inputPieces('a')).toEqual(['a']);
    expect(inputPieces('\x1b[A')).toEqual(['\x1b[A']);
    expect(inputPieces('')).toEqual([]);
  });
  it('a paste that does not fit is refused, never cut, with or without bracketed-paste markers', () => {
    expect(inputPieces(`\x1b[200~${'x'.repeat(INPUT_MAX)}\x1b[201~`)).toBeNull();
    expect(inputPieces('x\n'.repeat(INPUT_MAX))).toBeNull(); // newlines would submit lines if it were typed as keys
    expect(inputPieces('\x1b[200~short\x1b[201~')).toEqual(['\x1b[200~short\x1b[201~']);
  });
  it('the limit is counted in bytes, not characters', () => {
    expect(inputPieces('é'.repeat(INPUT_MAX / 2))).not.toBeNull(); // 8000 bytes
    expect(inputPieces('é'.repeat(INPUT_MAX / 2 + 1))).toBeNull();
  });
});

describe('what the emulator writes goes to the CLI only when it is the person\'s', () => {
  const press = '\x1b[<0;10;5M', drag = '\x1b[<32;11;5M\x1b[<32;14;6M', release = '\x1b[<0;20;9m';
  it('right after a real input: a key, a paste, a click', () => {
    expect(theirs('a', 0, false)).toBe(true);
    expect(theirs(press, 100, false)).toBe(true);
    expect(theirs('a', 151, false)).toBe(false);
  });
  it('the whole drag of a held press, release included, beyond the trust window (issue 155)', () => {
    expect(theirs(drag, 5000, true)).toBe(true);
    expect(theirs(release, 5000, true)).toBe(true);
    // The same reports without a held press: a plain move never opens the door.
    expect(theirs(drag, 5000, false)).toBe(false);
  });
  it('a drag lets nothing but mouse reports through', () => {
    expect(theirs('y', 5000, true)).toBe(false);
    expect(theirs(`${drag}y`, 5000, true)).toBe(false);
    expect(theirs('\x1b[I', 5000, true)).toBe(false); // a focus report
    expect(theirs('\x1b[2;1R', 5000, true)).toBe(false); // the reply to a query
    expect(theirs('\x1b[M #!', 5000, true)).toBe(false); // the old encoding, which the engine drops
    expect(theirs('', 5000, true)).toBe(false);
  });
});

describe('a mouse mode set again changes nothing', () => {
  it('a mode no wider than the one in force is swallowed: Claude Code\'s redraw sets 1000, 1002, 1003 (issue 155)', () => {
    for (const mode of [1000, 1002, 1003]) expect(keepsMouseMode([mode], 'any')).toBe(true);
    expect(keepsMouseMode([1000], 'drag')).toBe(true);
    expect(keepsMouseMode([9], 'vt200')).toBe(true);
  });
  it('a wider mode, the first one, or anything else goes to the emulator', () => {
    expect(keepsMouseMode([1003], 'vt200')).toBe(false);
    expect(keepsMouseMode([1000], 'none')).toBe(false);
    expect(keepsMouseMode([1006], 'any')).toBe(false); // the encoding
    expect(keepsMouseMode([2004], 'any')).toBe(false);
    expect(keepsMouseMode([1000, 1006], 'any')).toBe(false); // with another mode: left whole to the emulator
    expect(keepsMouseMode([[1000]], 'any')).toBe(false);
    expect(keepsMouseMode([], 'any')).toBe(false);
  });
});

describe('a selection is selected again after a change of rows', () => {
  // Where xterm.js 6 ends a selection made with `select(column, row, length)` (SelectionModel.finalSelectionEnd).
  const endOf = (x: number, y: number, length: number, cols: number): [number, number] => {
    const to = x + length;
    if (to <= cols) return [to, y];
    return to % cols === 0 ? [cols, y + Math.floor(to / cols) - 1] : [to % cols, y + Math.floor(to / cols)];
  };
  const again = (sx: number, sy: number, ex: number, ey: number, cols = 80) => endOf(sx, sy, selectionSpan({ start: { x: sx, y: sy }, end: { x: ex, y: ey } }, cols), cols);
  it('ends where it ended: on one line, over several, at the end of a line', () => {
    expect(again(3, 10, 20, 10)).toEqual([20, 10]);
    expect(again(70, 10, 5, 13)).toEqual([5, 13]);
    expect(again(0, 4, 80, 9)).toEqual([80, 9]);
    // At the start of the next line: the same cells, the end of the line before.
    expect(again(12, 200, 0, 201)).toEqual([80, 200]);
  });
});

describe('Shift+Enter is a new line', () => {
  const key = (over: Partial<KeyboardEvent>) => newLineKey({ key: 'Enter', shiftKey: false, altKey: false, ctrlKey: false, metaKey: false, isComposing: false, ...over });
  it('Shift+Enter alone, never Enter or another combination', () => {
    expect(key({ shiftKey: true })).toBe(true);
    expect(key({})).toBe(false); // Enter still submits
    expect(key({ shiftKey: true, altKey: true })).toBe(false);
    expect(key({ shiftKey: true, ctrlKey: true })).toBe(false);
    expect(key({ shiftKey: true, metaKey: true })).toBe(false);
    expect(key({ key: 'a', shiftKey: true })).toBe(false);
  });
  it('not while an input method composes', () => {
    expect(key({ shiftKey: true, isComposing: true })).toBe(false);
  });
});
