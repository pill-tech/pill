// Where a toast about an answer stands while an ask is open (kit/Toast.tsx draws it; asks/askFoot.ts says what is there).
//
// The deck's corner is the open ask's own head: its title, its stepper, its keys. An answer goes straight on to the next
// ask, so a card there covered the very words the next answer is read from (Wave 2 of ask triage). While an ask is open
// such a toast is one line at the page's foot instead, over nothing:
//
//   in the bar     the answer bar makes a line of room at its own top and the toast stands in it. A docked bar grows
//                  upward, so the button under the hand keeps its place.
//   over the page  no bar in view (a long ask on a phone, one answered by its part's own buttons): a pill at the foot,
//                  clear of any bar or main button there.
//
// Pure, with no page: test/toast-foot.test.mjs drives it as data.

import type { Box } from "./toastModel";

/** What is at the foot of the page a toast is about, in window coordinates. */
export interface FootPage {
  /** The page on screen. */
  pane: Box;
  /** The column its words and its bar's controls keep: at most `measure` wide, `side` in from each side. */
  measure: number;
  side: number;
  /** Its answer bar as it stands, with the room it has made already (`had`); null with none. */
  bar: Box | null;
  had: number;
  /** The bar's own room over its first row. */
  lead: number;
  /** The bar stands at the pane's foot now, or would with no room made in it: it takes the toast in. */
  holds: boolean;
  /** What a pill over the page keeps clear of: a bar that does not hold it, a part's own main button. */
  clear: readonly Box[];
}

/** Where the toast stands: its box's start and top, its width, and the room its bar makes for it (0: none). */
export interface FootPlace {
  on: "bar" | "page";
  left: number;
  top: number;
  width: number;
  room: number;
  /** It stands on the pane's very foot, with nothing under it: a home indicator's room is still to be kept there. */
  bare: boolean;
}

/** Between the line and the bar's next row: the bar's own gap. */
export const FOOT_GAP = 8;
/** A pill's room under it, and from what it keeps clear of. */
export const FOOT_OFF = 12;
/** A pill's width: the same whatever it says, so a run of answers never has it jump about. */
export const FOOT_PILL = 440;
/** A card with its Details open is the deck's own width. */
export const FOOT_CARD = 356;

/** The top of a box `h` tall over `foot`, moved up past each of `clear` it would stand on (the lowest first). */
function over(foot: number, h: number, left: number, width: number, clear: readonly Box[]): number {
  let bottom = foot - FOOT_OFF;
  for (const c of [...clear].sort((a, b) => b.bottom - a.bottom)) {
    if (c.right <= left || c.left >= left + width) continue;
    if (c.top < bottom + FOOT_OFF && c.bottom > bottom - h - FOOT_OFF) bottom = c.top - FOOT_OFF;
  }
  return bottom - h;
}

/** Where a toast `h` tall stands on `p`. `card`: its Details are open, so it is a card over the page, never a line. */
export function footPlace(p: FootPage, h: number, { card = false, rtl = false }: { card?: boolean; rtl?: boolean } = {}): FootPlace {
  const wide = p.pane.right - p.pane.left;
  const column = Math.max(0, Math.min(p.measure, wide - 2 * p.side));
  const start = p.pane.left + (wide - column) / 2;
  if (!card && p.holds && p.bar) {
    const room = Math.ceil(h) + FOOT_GAP;
    // The bar's foot is where it was: what it grows by goes over it.
    return { on: "bar", left: start, top: p.bar.top + p.had - room + p.lead, width: column, room, bare: false };
  }
  const width = Math.min(column, card ? FOOT_CARD : FOOT_PILL);
  const left = card ? (rtl ? start : start + column - width) : start + (column - width) / 2;
  const top = over(p.pane.bottom, h, left, width, p.bar ? [...p.clear, p.bar] : p.clear);
  return { on: "page", left, top: Math.max(p.pane.top + FOOT_OFF, top), width, room: 0, bare: top === p.pane.bottom - FOOT_OFF - h };
}

/** The foot of the page on screen now, and the hold a toast has on it while it stands there. */
export interface FootHost {
  /** Whether there is such a page now: asked as a toast is raised, so it measures nothing. */
  up(): boolean;
  /**
   * Makes the room a line took last in a bar just come on screen, before anything is measured: the ask an answer brought
   * is laid out once in its first frame, not again for the room. It only writes, so it may be asked at any time. Once for
   * each bar; what `room` is told next is what stands.
   */
  ready(): void;
  /** What is at its foot, measured; null once there is none. */
  read(): FootPage | null;
  /** Makes `px` of room in the bar last read, at once; 0 gives it back, eased. */
  room(px: number): void;
  /** Calls `moved` when what `read` last measured has changed by itself (the bar grown or drawn late); says how to stop. */
  follow(moved: () => void): () => void;
}

let host: FootHost | null = null;
/** Says where toasts about an answer stand (`asks/askFoot.ts`, once, with the first ask opened); what it returns takes it back. */
export function setToastFoot(h: FootHost): () => void {
  host = h;
  return () => {
    if (host === h) host = null;
  };
}
export const toastFoot = (): FootHost | null => host;

/**
 * Which of a line's actions give way first as it narrows (toast-foot.css): the one it is for keeps its place at every
 * width (its Undo, else its first), then a quiet link, then the rest. 1 is never dropped.
 */
export function lineRanks(actions: readonly { undo?: boolean; quiet?: boolean }[]): number[] {
  const undo = actions.findIndex((a) => a.undo);
  if (undo < 0) return actions.map((_, i) => i + 1);
  const rest = actions.map((a, i) => ({ i, quiet: !!a.quiet })).filter((x) => x.i !== undo);
  const order = [...rest.filter((x) => x.quiet), ...rest.filter((x) => !x.quiet)];
  return actions.map((_, i) => (i === undo ? 1 : order.findIndex((x) => x.i === i) + 2));
}
