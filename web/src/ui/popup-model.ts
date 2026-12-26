// Where a sheet opened from left of the stage (the sidebar, the tools' panel) starts: pure, so that it can be tested.

/** The sheet's left edge: `gap` px after what opened it, and never under the panel that holds that opener (a small button in the
 *  sidebar's foot ends well before the sidebar does). */
export function sheetLeftBeside(openerRight: number, stageLeft: number, gap = 8): number {
  return Math.round(Math.max(openerRight, stageLeft) + gap);
}
