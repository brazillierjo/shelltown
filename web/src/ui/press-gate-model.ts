// A list redrawn while a pointer is pressed on it loses the click: the row under the release is another element than the one under
// the press. The gate holds the redraws asked for during a press and lets the last one through once the press ends.

export class PressGate {
  private pressed = false;
  private late = false;

  /** A pointer went down on the list. */
  press(): void { this.pressed = true; }

  /** May the list be redrawn now? While a press lasts, no: the redraw is owed, for `release`. */
  allow(): boolean {
    if (!this.pressed) return true;
    this.late = true;
    return false;
  }

  /** The press ended (released, cancelled, the window left). True when a redraw was held back and is owed now. */
  release(): boolean {
    if (!this.pressed) return false;
    this.pressed = false;
    const owed = this.late;
    this.late = false;
    return owed;
  }
}
