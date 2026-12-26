// Whether what xterm.js is drawing was said before (its node's window as it is first watched, output kept for a pane put
// back, the window again after a lag, what was missed while the line or its machine was away) or is said now. xterm.js draws in turn, a while after it is given: so the end of
// a replay is a mark in the same line, and counts only if no other replay began since. Pure.

export class Replay {
  private turn = 0;
  private on = true;

  /** Drawing what was said before. True from the start: a pane's first output always is. */
  get running(): boolean {
    return this.on;
  }

  begin(): void {
    this.turn++;
    this.on = true;
  }

  /** Ends it once all that was written so far is drawn (`mark` puts its callback in xterm.js's line). */
  end(mark: (drawn: () => void) => void, then?: () => void): void {
    const mine = this.turn;
    mark(() => {
      if (mine !== this.turn) return;
      this.on = false;
      then?.();
    });
  }
}
