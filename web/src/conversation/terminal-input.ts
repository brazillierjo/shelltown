// What the terminal view sends to `terminal.input`: one call of at most 8 KiB (UTF-8), and Shift+Enter as a new line.
// A keyboard produces a few bytes at a time and a bracketed paste arrives in one piece: anything larger than a call is a paste (or a drop),
// whether or not the emulator wrapped it in bracketed-paste markers. It is refused, never cut: the engine closes a paste that lacks its
// end marker, and a text cut in pieces without markers would be typed as keys, each newline submitting a line.
export const INPUT_MAX = 8000;
const encoder = new TextEncoder();

/** The pieces to send in order (one, or none for an empty call), or `null` for data that is too large to go in one call. */
export function inputPieces(data: string): string[] | null {
  if (data === '') return [];
  return encoder.encode(data).length <= INPUT_MAX ? [data] : null;
}

/** A key, a paste, an input method event or a click happened this recently: what the emulator emits now is the person's. */
const TRUST_WINDOW_MS = 150;

/** Whether what the emulator wrote is the person's, to go to the CLI: within `TRUST_WINDOW_MS` of a real input of theirs (`sinceInput`,
 *  ms), or, while the main button they pressed on the terminal is held (`dragging`), the mouse reports of their drag (issue 155): a
 *  CLI that takes the mouse selects text with them. Never anything else on a drag, and never on a plain move. */
export function theirs(data: string, sinceInput: number, dragging: boolean): boolean {
  return sinceInput <= TRUST_WINDOW_MS || (dragging && mouseReportsOnly(data));
}

/** Nothing but SGR mouse reports (`CSI < button ; column ; row M|m`), the only reports the engine takes. A reply to a query, a key,
 *  text: never. */
function mouseReportsOnly(data: string): boolean {
  // eslint-disable-next-line no-control-regex -- a mouse report starts with ESC, on purpose
  return /^(?:\x1b\[<\d{1,3};\d{1,4};\d{1,4}[Mm])+$/.test(data);
}

/** The mouse modes a CLI sets (`CSI ? n h`), from the narrowest: clicks (9), presses and releases (1000), drags (1002), any move (1003). */
const MOUSE_MODES: Readonly<Record<number, number>> = { 9: 1, 1000: 2, 1002: 3, 1003: 4 };
const TRACKING: Readonly<Record<string, number>> = { none: 0, x10: 1, vt200: 2, drag: 3, any: 4 };

/** Whether `CSI ? params h` only sets a mouse mode no wider than the one in force (`tracking`, xterm.js's `mouseTrackingMode`). A
 *  terminal keeps these modes as flags, the widest counting, so that changes nothing; xterm.js takes the last one set for the only one.
 *  Claude Code sets 1000, 1002 then 1003 again when it redraws: xterm.js went through "presses and releases only", which dropped the
 *  drag being reported (the CLI's selection stopped at its first redraw), and cleared a selection made with Option (issue 155). Such a
 *  sequence is swallowed. */
export function keepsMouseMode(params: readonly (number | number[])[], tracking: string): boolean {
  const mode = params.length === 1 && typeof params[0] === 'number' ? MOUSE_MODES[params[0]] : undefined;
  return mode !== undefined && mode <= (TRACKING[tracking] ?? 0);
}

/** How many cells a selection from `start` to `end` (0-based columns and buffer lines, end excluded) covers, counted row after row
 *  as xterm.js's `select(column, row, length)` counts them on a screen of `cols` columns: it selects that range again. */
export function selectionSpan(range: { start: { x: number; y: number }; end: { x: number; y: number } }, cols: number): number {
  return (range.end.y - range.start.y) * cols + range.end.x - range.start.x;
}

/** The keys the emulator would send as Enter: Shift+Enter (issue 140). xterm.js writes CR for it, which submits the prompt; a line feed
 * (Ctrl+J) is a new line in the prompt of Claude Code and of Codex, and the same Enter to a shell. Never during a composition: the
 * input method takes that key. */
export function newLineKey(e: Pick<KeyboardEvent, 'key' | 'shiftKey' | 'altKey' | 'ctrlKey' | 'metaKey' | 'isComposing'>): boolean {
  return e.key === 'Enter' && e.shiftKey && !e.altKey && !e.ctrlKey && !e.metaKey && !e.isComposing;
}
