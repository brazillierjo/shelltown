// The tools' dock's width (tooldock.ts draws it), its pure logic.

/** The narrowest the dock gets, and what the stage keeps beside it. */
const MIN = 320, STAGE_KEEP = 360;

/** Its width in a window `w` wide whose sidebar takes `side`: the one the person dragged it to (`chosen`), else about a quarter of
 *  the window, between 380 and 560 px; never narrower than 320 px, never so wide the stage keeps less than 360 px. */
export function dockWidthFor(w: number, side: number, chosen: number | null): number {
  const most = Math.max(MIN, w - side - STAGE_KEEP);
  return Math.round(Math.min(most, chosen === null ? Math.max(380, Math.min(560, w * 0.28)) : Math.max(MIN, chosen)));
}
