// Who a keyboard shortcut of the app belongs to, apart from ui/index.ts so the rules can be tested without a page.

/** The modifier a shortcut of the app (⌘K, ⌘N, ⌘T…) is read with. Cmd always; Ctrl only outside a text field: Ctrl+N, Ctrl+K,
 *  Ctrl+T, Ctrl+B, Ctrl+D and Ctrl+J are macOS's own text-editing keys (next line, kill to the end, transpose…), so in an input, a
 *  text area, an editable element or a terminal they stay with the field. */
export function shortcutHeld(e: { metaKey: boolean; ctrlKey: boolean }, inField: boolean): boolean {
  return e.metaKey || (e.ctrlKey && !inField);
}

/** The commands that open a layer of their own (a dialog, a panel, the wall, the tour, another conversation): the search dialog, if
 *  it shows, closes first, so the layer never opens under it. */
const OVER_SEARCH = new Set(['new', 'waiting', 'legend', 'dashboard', 'tour', 'terminals']);
export const closesSearch = (command: string): boolean => OVER_SEARCH.has(command);
