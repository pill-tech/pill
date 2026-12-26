// Where a box beside a selection goes: centred on it, wholly on the screen.

/** The space kept clear of the screen's edges. */
export const EDGE = 12;

/** The left edge of a box `width` wide, centred on `mid`, on a screen `screen` wide, `EDGE` clear of both sides. */
export function placed(mid: number, width: number, screen: number): number {
  const w = Math.min(width, screen - 2 * EDGE);
  return Math.round(Math.min(Math.max(mid - w / 2, EDGE), screen - EDGE - w));
}

/** The dock's height (`.slm-dock`, dictation.css: 44px buttons). */
const DOCK_TALL = 44;

export interface Dock {
  mid: number;
  /** Null: at the screen's foot (`.slm-dock`'s `bottom`), with no row to stand in for. */
  top: number | null;
}

/**
 * Where a finger's selection has its toolbar: in the place of `row` (the composer's last row, or a channel chat's foot),
 * away from the words, their handles and the system's own Copy and Paste menu beside them.
 */
export function docked(pane: { left: number; right: number }, row?: { top: number; height: number }): Dock {
  return { mid: Math.round((pane.left + pane.right) / 2), top: row?.height ? Math.round(row.top + row.height / 2 - DOCK_TALL / 2) : null };
}
