// "Customize the agent" draws its choices again after each one (persona.ts): the keyboard focus must stay on the control that was
// chosen. Each control carries a key, `group:value`; this says which key takes the focus back.

/** The key to focus once the controls are drawn again: the one that had the focus, else (it is gone or disabled) the first one
 *  that can take it in its group, else none. */
export function refocusKey(had: string | null, controls: readonly { key: string; disabled: boolean }[]): string | null {
  if (had === null) return null;
  if (controls.some((c) => c.key === had && !c.disabled)) return had;
  const group = had.slice(0, had.indexOf(':') + 1);
  if (group === '') return null;
  return controls.find((c) => c.key.startsWith(group) && !c.disabled)?.key ?? null;
}
