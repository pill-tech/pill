// Where a box beside a selection goes: centred on it, wholly in the column it is read in.

/** The space kept clear of the screen's edges. */
export const EDGE = 12;

/** How far across the screen a box may reach. */
export interface Room {
  left: number;
  right: number;
}

/** A column narrower than this holds no box of its own: it has the screen's room. */
const LEAST = 280;

/** The room of a whole screen `screen` wide: `EDGE` clear of both sides. */
export const screenRoom = (screen: number): Room => ({ left: EDGE, right: screen - EDGE });

/**
 * The room over the column words are read in: from its first letter to its last (its padding and its scrollbar left
 * out), so a box stands level with the words and never over the sidebar or a pane beside them, nor past the screen's
 * own room.
 */
export function roomOver(column: HTMLElement | undefined, screen: number): Room {
  const all = screenRoom(screen);
  if (!column) return all;
  const pad = getComputedStyle(column);
  const start = column.getBoundingClientRect().left + column.clientLeft;
  const left = Math.max(all.left, start + parseFloat(pad.paddingLeft));
  const right = Math.min(all.right, start + column.clientWidth - parseFloat(pad.paddingRight));
  return right - left < LEAST ? all : { left, right };
}

/** The left edge of a box `width` wide, centred on `mid`, wholly in `room` (as wide as it, when it is the narrower). */
export function placed(mid: number, width: number, room: Room): number {
  const w = Math.min(width, room.right - room.left);
  return Math.round(Math.min(Math.max(mid - w / 2, room.left), room.right - w));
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

interface Tall {
  top: number;
  bottom: number;
}

/** What a dock at the screen's foot may be over: its 44px and 8px under it, a phone's home bar, and a handle's reach. */
const FOOT_REACH = 100;
/** A dock over an edge, or under one: how far off it stands, and with its 44px and a handle's reach. */
const OFF = 8;
/** How far a selection's handle reaches from the words. */
const HANDLE = 12;
const REACH = OFF + DOCK_TALL + HANDLE;
/** At a pane's head: level with the Back beside it. */
const HEAD_OFF = 12;

/**
 * The same in an ask, whose answer bar's last row of buttons is its row: the toolbar stands in that row's place wherever
 * the whole of it is in the pane, docked at a tablet's foot or at the end of a phone's page (`over: "row"`), and what else
 * is in the bar stays. With the row out of sight, or no bar, it stands at the screen's foot, over what of the bar has come
 * up there (`over: "bar"`), or at the pane's head when the words are at that foot. A bar being dictated into (`live`) keeps
 * its controls in sight: at the head, or right over the bar when the words are up there. At the head it takes the place of
 * the ask's `title` (`over: "title"`) while the whole of that is in the pane, never the Back, stepper or actions beside it.
 */
export function dockedInAsk(pane: Tall, words: Tall, bar?: (Tall & { row: Tall | null; live: boolean }) | null, title?: Tall | null): { top: number | null; over: "row" | "bar" | "title" | null } {
  const row = bar && !bar.live ? bar.row : null;
  if (row && row.top >= pane.top && row.bottom <= pane.bottom + 0.5) return { top: Math.round((row.top + row.bottom - DOCK_TALL) / 2), over: "row" };
  const under = !!bar && bar.top < pane.bottom - OFF && bar.bottom > pane.bottom - FOOT_REACH;
  const named = !!title && title.top >= pane.top && title.bottom <= pane.bottom;
  // One read in full is several lines: on the first of them.
  const head = named
    ? { top: Math.round(title.top + Math.min(title.bottom - title.top, DOCK_TALL) / 2 - DOCK_TALL / 2), from: title.top - HANDLE, to: title.bottom + HANDLE }
    : { top: Math.round(pane.top + HEAD_OFF), from: pane.top, to: pane.top + REACH - OFF + HEAD_OFF };
  const last = under && bar.live ? { top: Math.round(bar.top - OFF - DOCK_TALL), from: bar.top - REACH, to: bar.top } : { top: null, from: pane.bottom - FOOT_REACH, to: pane.bottom };
  const places = under && bar.live ? [head, last] : [last, head];
  const at = places.find((p) => words.bottom <= p.from || words.top >= p.to) ?? places[0]!;
  return { top: at.top, over: at === head && named ? "title" : under && at.top === null ? "bar" : null };
}
