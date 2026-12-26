// Older pieces read in on their own when the turns drawn leave the top of the thread near the screen. A long run of
// work folds into a few rows, so the window's last pieces can draw shorter than the pane: nothing then scrolls, and
// the thread's opening message would be out of reach. Each ask is for a window not asked from before (one that
// failed, or a line that is down, is not asked again and again), and only so many are asked on their own each time a
// thread opens; the reader's own scroll, or Show earlier, asks again.
//
// Scrolled up (the end let go of), they are asked for ahead of the first turn: while turns are still above those
// drawn, within `AHEAD_VIEWS` screens of the window's top. Read in then, the spacer above takes them up (virtual.ts,
// the room it makes for older history) and a fling under way runs on with no write to the scroll; read in only once
// the first turn is drawn, there is no spacer left to take them up and the scroll is put back by a write.

/** The most pages of older pieces read in on their own each time a thread opens (200 joined pieces each). */
export const MAX_AUTO_PAGES = 10;

/** How near the top of the thread the screen is for older pieces to be read in (px). */
export const NEAR_TOP = 200;

/**
 * How far ahead of the window's top older pieces are asked for while turns are still above those drawn: within this many
 * screens of turns above the range, and never less than `AHEAD_MIN` (px).
 */
export const AHEAD_VIEWS = 6;
export const AHEAD_MIN = 5000;

/** Where the screen is in a thread scrolled up, for an ask ahead of the window's top. */
export interface Ahead {
  /** The summed heights of the turns above those drawn (virtual.ts `Span.above`). */
  above: number;
  /** How tall the screen is. */
  view: number;
  /** Held at its end, following it: nothing is asked ahead (a thread opening, a reply streaming in). */
  held: boolean;
  /**
   * Still opening (follow.ts `opening`): its layout, markdown and composer settling, or the live tail put back (Jump to
   * latest, Back from Expanded). Nothing is asked on its own until it has opened, the first turn drawn or not; the
   * reader's own input ends the opening at once, and Show earlier asks whatever this says.
   */
  opening?: boolean;
}

/** What an automatic ask has asked for so far in the open thread. */
export interface AutoPager {
  /** The window last asked from (`after:pieces`). */
  cursor: string | null;
  /** How many asks were made on their own. */
  pages: number;
}

/** The parts of a thread's window the asks read. */
export interface Earlier {
  after: number;
  pieces: readonly unknown[];
  more: boolean;
  loading: boolean;
  failed?: string;
}

export const newPager = (): AutoPager => ({ cursor: null, pages: 0 });

/**
 * A thread opened anew, the reader's own scroll, or Show earlier: older pieces may be asked for again. `keepCursor`: only
 * the count starts again, and the window last asked from is still not asked from again (an ask ahead of the window's top).
 */
export function resetPager(p: AutoPager, keepCursor = false): void {
  if (!keepCursor) p.cursor = null;
  p.pages = 0;
}

export const cursorOf = (w: Earlier): string => `${w.after}:${w.pieces.length}`;

/**
 * Whether the screen is near enough the window's top to ask for older pieces: the first turn drawn (`start` 0) and the
 * screen's top (`top`, read once a thread held at its end was put there) near the thread's top; or, told where it is
 * (`ahead`) and not held at the end, turns still above those drawn but within `AHEAD_VIEWS` screens of them. Never with
 * a pane of no height, nor while the thread is still opening (`ahead.opening`).
 */
export function nearTop(start: number, top: number, ahead?: Ahead): boolean {
  // A hidden pane (no height: another tab, a collapsed panel) shows nothing, near the top or not; nor does a thread
  // still opening, its turns about to be laid out anew.
  if (ahead && (ahead.view <= 0 || ahead.opening)) return false;
  if (start === 0) return top < NEAR_TOP;
  return !!ahead && !ahead.held && ahead.above < Math.max(AHEAD_MIN, AHEAD_VIEWS * ahead.view);
}

/**
 * Whether to ask for older pieces now: the window has older pieces, none are on the way, it did not fail, and the screen
 * is near its top (`nearTop`). Says yes once per window and at most `max` times; a yes is counted on the pager.
 */
export function autoMore(p: AutoPager, start: number, w: Earlier | undefined, top: number, max = MAX_AUTO_PAGES, ahead?: Ahead): boolean {
  if (!w || !w.more || w.loading || w.failed || !nearTop(start, top, ahead)) return false;
  const cursor = cursorOf(w);
  if (cursor === p.cursor || p.pages >= max) return false;
  p.cursor = cursor;
  p.pages++;
  return true;
}
