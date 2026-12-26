// The rename of the conversation's title, apart from header.ts so its rules can be tested without a page.

/** A key on the focused title: Enter and F2 start the rename, Space too, as on any button. Never with ⌘, Ctrl or Option (⌘F, say,
 *  belongs to the panel), nor held down: the Enter that saved a name and gave the focus back to the title would open it again. */
export function startsRename(e: { key: string; metaKey: boolean; ctrlKey: boolean; altKey: boolean; repeat: boolean }): boolean {
  if (e.metaKey || e.ctrlKey || e.altKey || e.repeat) return false;
  return e.key === 'Enter' || e.key === 'F2' || e.key === ' ';
}

/** A key in the rename field: Enter keeps the name, Escape gives the old one back, any other key types. An Enter that confirms an
 *  input method's composition (Japanese, Chinese, Korean) is the input method's: WebKit ends the composition before it reports the
 *  key, which then only says so by its code 229. */
export function renameFieldKey(e: { key: string; isComposing: boolean; keyCode: number }): 'save' | 'cancel' | null {
  if (e.isComposing || e.keyCode === 229) return null;
  if (e.key === 'Enter') return 'save';
  if (e.key === 'Escape') return 'cancel';
  return null;
}

/** The title to send, or null when nothing would change: an empty name (spaces only) or the one the session already has. */
export function renamedTitle(typed: string, current: string | null): string | null {
  const value = typed.trim();
  return value === '' || value === (current ?? '') ? null : value;
}
