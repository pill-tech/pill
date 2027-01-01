// Where a toast about an answer stands on the page `toastFoot.ts` describes, and which of its line's actions give way first.
// It comes with the ask (`asks/askFoot.ts`), never with the first screen.
//
// Pure, with no page: test/toast-foot.test.mjs drives it as data.

import type { FootPage, FootPlace } from "./toastFoot";
import type { Box } from "./toastModel";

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
