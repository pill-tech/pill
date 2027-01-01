// Wave N9d-2, going somewhere: the mark of the place open glides from where it was to where it is (the rail's tile, a row
// of the sidebar, of Settings' areas, of a wiki's list or the Assistant's, the phone's dock), and the screen gone to comes
// up in its place, from the side its mark went to. The two motions themselves are kit/motion.ts's (`glideMark`,
// `arriveView`), by its five rules; this is what a move changed: seen just before the change is written to the page, and
// again on the next frame, before it is drawn. `kit/arriving.ts` calls it at those two moments.
//
// A phone's drill-down is N9b's (`shell/spatialTransition.ts`), as is a file growing from its card: where one of them
// plays, or a sheet goes down off the screen gone to, that screen does not come up as well. What stayed on the page
// through a move (a list beside its page, a bar) is not moved at all, nor is what looks the same in both: from one thread
// to another the head and the composer stand, and the name and the turns come up between them.

import { arriveView, clear, dropMark, glideMark, handEl, placeIn } from "./motion";
import type { Box } from "./motion";

// ------------------------------------------------------------------------------------------------ the marks

/**
 * The lists that mark the place open: the dock, the rail, the sidebar (Settings' areas too), a wiki's, the Assistant's, and
 * beside what is open from them the Inbox's and an outcome's.
 */
export const LISTS = ".u-dock, .rail, .col, .wk-nav, .alp, .main.akn, .tko .pn.ls";
/** What says it: the Inbox's row by its class (inbox-split.css), any other by `aria-current`. */
const OPEN = "[aria-current], .akr-op";
/** The rows of them that wear it as a fill. (Not Home's assistant card: a card at rest, with an edge of its own.) */
const ROWS = ".rail > button, .row, .us-side-row, .wk-row, .ait, .chrow, .u-dock-b, .akr-op, .ar.ot";
/** A sub-wiki's row wears it whole, round the link that says so and the chevron beside it. */
const WHOLE = ".wk-nr, .wk-shr";

/** A thread row's actions, over the end of its name (settle-touch.css): there under a pointer or the keyboard's focus. */
const PLATE = ":scope > .ra";

const drawn = (el: Element): boolean => el.getClientRects().length > 0;

/** The row of `list` that wears its mark now; none when no row does, or more than one. */
export function markedRow(list: Element): HTMLElement | null {
  let row: HTMLElement | null = null;
  for (const el of list.querySelectorAll<HTMLElement>(OPEN)) {
    const at = el.closest<HTMLElement>(WHOLE) ?? (el.matches(ROWS) ? el : null);
    if (!at || at === row || at.closest(LISTS) !== list || !drawn(at)) continue;
    if (row) return null;
    row = at;
  }
  return row;
}

export interface Marks {
  lists: Array<{ list: HTMLElement; row: HTMLElement; box: Box }>;
  /** What the hand is on, and what it wore under the pointer: kept under the mark as it comes over it. */
  pressed: { row: Element; colour: string } | null;
}

/** Where every mark on screen stands. */
export function seeMarks(frame: Element): Marks {
  const lists: Marks["lists"] = [];
  for (const list of frame.querySelectorAll<HTMLElement>(LISTS)) {
    const row = drawn(list) ? markedRow(list) : null;
    if (row) lists.push({ list, row, box: placeIn(list, row) });
  }
  const hand = handEl();
  const row = hand?.closest(WHOLE) ?? hand?.closest(`${ROWS}, .akr`);
  const colour = row?.isConnected ? getComputedStyle(row).backgroundColor : "";
  return { lists, pressed: row && !clear(colour) ? { row, colour } : null };
}

/** Which way a move went: -1, 0 or 1 across and down. */
export interface Way {
  x: number;
  y: number;
}
export const NOWHERE: Way = { x: 0, y: 0 };

/** The way from one box to another, along whichever axis they are further apart on. */
export function wayOf(from: Box, to: Box): Way {
  const dx = to.left - from.left;
  const dy = to.top - from.top;
  if (Math.abs(dx) < 1 && Math.abs(dy) < 1) return NOWHERE;
  return Math.abs(dx) > Math.abs(dy) ? { x: Math.sign(dx), y: 0 } : { x: 0, y: Math.sign(dy) };
}

/**
 * Sends each mark that another row wears now from where it stood. Says which way the move went: the way of the list the
 * hand is on, else of the first that moved. A list gone or come with the move (Settings' areas in the sidebar's place)
 * has no mark to send: its row wears it at once. One with no row open any more (a new discussion) lets go of a mark still
 * on its way.
 */
export function moveMarks(was: Marks): Way {
  let way = NOWHERE;
  let led = false;
  const hand = handEl();
  for (const { list, row, box } of was.lists) {
    if (!list.isConnected || !drawn(list)) continue;
    const to = markedRow(list);
    if (!to) dropMark(list);
    if (!to || to === row) continue;
    const went = wayOf(box, placeIn(list, to));
    glideMark(list, box, to, { from: row, under: was.pressed?.row === to ? was.pressed.colour : null, plate: to.closest("li.trw:not([data-sw])")?.querySelector<HTMLElement>(PLATE) });
    const leads = !!hand && list.contains(hand);
    if (way === NOWHERE || (leads && !led)) way = went;
    led ||= leads;
  }
  return way;
}

// ------------------------------------------------------------------------------------------------ the screens

/** The frame's own panes, and the phone's list. */
const PANES = ":is(.main, .th):not([data-parked])";
const SIDES = ".sh, .rail, .col";
/** What places its own rows by their measured boxes, or is typed in: never looked into. */
const SEALED = ".msgs, [contenteditable], svg, .pd-md, [data-u-mark]";
/** What opens over a screen is placed by the window: never moved with the screen it was opened from. */
const OVER = ".u-sheet, .u-scrim, .pdr, .pcf, dialog[open], [data-dlv-overlay]";
const DEEP = 9;
const LOOKED = 260;
const WIDE = 60;
/** More new parts than this come up as the one they stand in. */
const PARTS = 8;

/** How far (px) a screen settles: a pane beside the sidebar, and a phone's, between two places of the dock. */
export const SETTLE_PX = { pane: 4, phone: 8 } as const;

export interface Screens {
  project: string | null;
  roots: Set<Element>;
  /** What stood in each part looked into: what is not among them after is new. */
  held: Map<Element, Set<Element>>;
}

const rootsOf = (frame: Element): HTMLElement[] => ([...frame.children] as HTMLElement[]).filter((c) => c.matches(`${PANES}, ${SIDES}`) && drawn(c));

/** What is on screen now. */
export function seeScreens(frame: Element, project: string | null): Screens {
  const roots = rootsOf(frame);
  const held: Screens["held"] = new Map();
  let level: Element[] = roots.filter((r) => r.matches(PANES));
  for (let deep = 0; deep < DEEP && level.length && held.size < LOOKED; deep++) {
    const next: Element[] = [];
    for (const p of level) {
      if (held.size >= LOOKED) break;
      if (p.childElementCount > WIDE || p.matches(SEALED)) continue;
      held.set(p, new Set(p.children));
      next.push(...p.children);
    }
    level = next;
  }
  return { project, roots: new Set(roots), held };
}

/** (A trail's names are changed where they stand: they never come up.) */
const shows = (el: Element): boolean => {
  if (!drawn(el) || el.matches(`${OVER}, .u-cr, .sr, [popover], [data-u-mark], [data-u-leave], script, style`)) return false;
  // What only keeps its room (a wiki bar's name while the doc's own heading is on screen) has nothing to bring up.
  const s = getComputedStyle(el);
  return s.visibility !== "hidden" && !/fixed|absolute/.test(s.position);
};

/** What came to stand in `root` since `held`: each new part, outermost only; a part most of whose rows are new, whole. */
export function newIn(root: Element, held: Screens["held"]): Element[] {
  const parts: Element[] = [];
  const look = [root];
  for (let i = 0; i < look.length; i++) {
    const had = held.get(look[i]!);
    if (!had) continue;
    const fresh: Element[] = [];
    for (const c of look[i]!.children) had.has(c) ? look.push(c) : fresh.push(c);
    const seen = fresh.filter(shows);
    if (seen.length > PARTS) {
      // A list drawn anew. One that only grew (a page more, a row or two put in) stands as it is.
      if (fresh.length * 2 > look[i]!.childElementCount) parts.push(look[i]!);
    } else parts.push(...seen);
  }
  return parts.length > PARTS * 2 ? [] : parts;
}

/** A thread's pane, the one just left and kept out of sight for coming back to (Thread.tsx `parked`) too. */
const THREAD = ".th";
/** Two threads laid out alike. A new one with nothing to read yet stands in the middle of its pane (new-start.css). */
const twins = (a: Element, b: Element): boolean => a.matches(THREAD) && b.matches(THREAD) && a.hasAttribute("data-calm") === b.hasAttribute("data-calm");
/**
 * What is new in a thread (a new one, Home's) that took its twin's place: its name, and its turns. Its head and its
 * composer, and who stands at it, are in the same place and look the same: never moved between the two.
 */
export function threadParts(th: Element): Element[] {
  const parts = [...th.querySelectorAll(":scope > .thh > .who, :scope > .msgs")].filter(shows);
  return parts.length ? parts : [th];
}

/** A pane that stands in for one still on its way (`later`, App.tsx): empty. */
const blank = (el: Element): boolean => !el.childElementCount && !el.textContent;

export interface Went {
  way: Way;
  phone: boolean;
}

/**
 * The screens that came with a move, each coming up in its place. False when the one gone to is not here yet (its code
 * still loading): asked again on the next frame.
 */
export function showScreens(frame: Element, was: Screens, project: string | null, went: Went): boolean {
  const roots = rootsOf(frame);
  if (roots.some((r) => !was.roots.has(r) && blank(r))) return false;
  const far = went.phone ? SETTLE_PX.phone : SETTLE_PX.pane;
  const from = { x: went.way.x * far, y: went.way.y * far };
  const rest = { x: 0, y: 0 };
  for (const root of roots) {
    const pane = root.matches(PANES);
    if (!was.roots.has(root)) {
      const over = !!root.querySelector(OVER);
      // The name only comes up, in its line; the turns settle, their scroller with them.
      if ([...was.roots].some((r) => twins(r, root))) for (const part of threadParts(root)) arriveView(part, over || part.matches(".who") ? rest : from);
      // A pane, or the phone's list in its place. The sidebar's own column, come back in Settings' place, only comes up.
      else arriveView(root, (pane || went.phone) && !over ? from : rest);
    }
    // A list that places its own rows is never moved in its scroller (kit/motion.ts): it only comes up.
    else if (pane) for (const part of newIn(root, was.held)) arriveView(part, part.querySelector(`[data-spacer], .msgs, ${OVER}`) || part.matches("[data-spacer]") ? rest : from);
    // The sidebar turned to another project: one column, come up as one (its lists are read a turn apart).
    else if (root.matches(".col") && was.project !== project) arriveView(root, went.phone ? from : rest);
  }
  return true;
}
