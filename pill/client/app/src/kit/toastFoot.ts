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
// What is here is what the first screen holds: the shapes, and who answers. The sums are in `toastFootPlace.ts`, which comes
// with the ask (boot-budget.test.mjs).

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
  /**
   * Stands the toast drawn in `el` on `page`, as `read` said it, and makes its room there. `tall` measures it as it is
   * drawn now; `card`: its Details are open.
   */
  stand(page: FootPage, el: HTMLElement, tall: () => number, card: boolean): void;
  /** Which of a line's actions give way first as it narrows (`lineRanks`). */
  ranks(actions: readonly { undo?: boolean; quiet?: boolean }[]): number[];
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
