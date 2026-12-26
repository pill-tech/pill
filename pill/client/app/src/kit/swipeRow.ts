// A row swiped sideways on a touch screen shows its actions, as iOS's swipe actions do, either way:
//
// - Toward its start (left, in a left-to-right page): its trailing actions (`.ra`, Settle or Snooze, `ThreadActions`),
//   which slide in from the row's end. The row's face never slides that way: its title stays where it stands and is cut
//   short at the actions (settle-touch.css reads `--sx`, how far the finger has gone, negative). A long swipe takes the
//   last action (`full`) at once.
// - Toward its end (right): its leading actions (`.sw-lead`, `SwipeLead`: Pin and Unread), which slide in from the
//   row's start as the face moves aside with the finger (swipe-row.css, `--sx` positive, `data-sw-dir="right"`). A long
//   swipe takes the first of them (`fullLead`) at once. A row with no leading actions does not move that way at all.
//
// `--sx` is how far the row has gone toward its end: in a right-to-left page the finger's way is mirrored, so a swipe to
// the left there is a swipe toward the row's end, and swipe-row.css draws both trays on the mirrored sides.
//
// Only a touch or a pen swipes: a mouse has the row's actions on hover. Vertical movement is left to the page
// (`touch-action: pan-y`), so a list still scrolls under a finger. A swipe is never begun where the touch is another's:
// a strip that scrolls sideways (`[data-scroll-x]`, or scrolled sideways now, `inHorizontalScroller`), a field or a
// slider, anything that says `data-no-swipe-row`, and a rightward swipe begun at the screen's edge, which is the swipe
// back's (shell/swipeBack.ts). A row's drag to reorder (`pointerRefDrag`, HTML5 `draggable`) is a held press and is
// never this: the row is not dragged while it is swiped. The device taps once as a swipe crosses a mark: the actions
// shown past half their width, and a long swipe's reach (`hapticDetent`).

import { hapticDetent } from "../platform/haptics";
import { EDGE_PX as BACK_EDGE_PX } from "../shell/swipeBack";

/** A row's way: toward its start (its trailing actions, `left`) or toward its end (its leading ones, `right`). */
export type SwipeDir = "left" | "right";

/** How far the finger moves before the move is read as a swipe or a scroll. */
export const SWIPE_SLOP_PX = 10;
/** Where a touch is never a swipe of the row: a field, a slider, anything that says so. */
const KEEPS_ROW = 'input, textarea, select, [contenteditable]:not([contenteditable="false"]), [role="slider"], [data-no-swipe-row]';
/** The trailing tray, and the leading one, by default. */
const TRAIL = ":scope>.ra";
const LEAD = ":scope>.sw-lead";

let openRow: HTMLElement | null = null;
/** Rows shut by `closeSwipedRow`: the rest of a touch still down on one does nothing; the next touch clears it. */
const dropped = new WeakSet<HTMLElement>();

/**
 * The room from a swiped row's face's start edge to the row's end, rounded (`--swf`, settle-touch.css): from the face's
 * left to the row's right, left to right; from the face's right to the row's left, right to left (`rtl`), where the
 * row's end and its tray are on its left.
 */
export function faceRoom(row: { left: number; right: number }, face: { left: number; right: number }, rtl = false): number {
  return Math.round(rtl ? face.right - row.left : row.right - face.left);
}

/** A row's computed direction; a row out of a window or a style that cannot be read is left to right. */
function dirOf(el: HTMLElement): string {
  try {
    return el.ownerDocument?.defaultView?.getComputedStyle(el).direction ?? "ltr";
  } catch {
    return "ltr";
  }
}

function put(el: HTMLElement, x: number, mode: "move" | "open" | null, full = false): void {
  if (full) el.dataset.swFull = "";
  else delete el.dataset.swFull;
  if (mode) {
    // The height its face had at rest, held while it is swiped: its title keeps to one line then (settle-touch.css).
    // The face's, not the row's: a row may hold more than its face (the phone's Inbox keeps its first line apart).
    if (!el.dataset.sw || el.dataset.sw === "close") {
      const face = el.querySelector<HTMLElement>(":scope>:is(.row,.ar,.rtr,.htr)") ?? el;
      el.style.setProperty("--swh", `${face.offsetHeight}px`);
      // An answer that stands beside or under the face (an Inbox row's, `.akr-chw`, `.mbi-chw`) keeps its height as well.
      const beside = el.querySelector<HTMLElement>(":scope>:is(.akr-chw,.mbi-chw)");
      if (beside) el.style.setProperty("--swc", `${beside.offsetHeight}px`);
      // And the room from the face's own start edge to the row's end: the face gives up the tray's width from there,
      // whatever offset or margin a face has against the row. Right to left the row's end is its left (`faceRoom`).
      el.style.setProperty("--swf", `${faceRoom(el.getBoundingClientRect(), face.getBoundingClientRect(), dirOf(el) === "rtl")}px`);
    }
    el.dataset.sw = mode;
    if (x > 0) el.dataset.swDir = "right";
    else if (x < 0) el.dataset.swDir = "left";
    el.style.setProperty("--sx", `${x}px`);
    return;
  }
  if (!el.dataset.sw) return;
  // Closing slides back before the actions go.
  el.dataset.sw = "close";
  el.style.setProperty("--sx", "0px");
  setTimeout(() => {
    if (el.dataset.sw !== "close") return;
    delete el.dataset.sw;
    delete el.dataset.swDir;
    el.style.removeProperty("--sx");
    el.style.removeProperty("--swh");
    el.style.removeProperty("--swc");
    el.style.removeProperty("--swf");
  }, 220);
}

/** Closes the row left open, but `except`. */
export function closeSwiped(except?: HTMLElement): void {
  if (!openRow || openRow === except) return;
  put(openRow, 0, null);
  openRow = null;
}

/**
 * Closes this one row, open or under a finger still swiping it: what its actions act on has changed (its thread settled
 * or came back), so a tray it showed may be gone and another action may stand where the finger was going. The rest of a
 * touch still down does nothing, one only resting on the open row too: moved on it swipes nothing, let go it is no tap.
 * A row not swiped, or closing already, is left alone.
 */
export function closeSwipedRow(el: HTMLElement): void {
  const sw = el.dataset.sw;
  if (sw !== "open" && sw !== "move") return;
  dropped.add(el);
  put(el, 0, null);
  if (openRow === el) openRow = null;
}

/** The row left open now, if any. */
export function swipedRow(): HTMLElement | null {
  return openRow;
}

/**
 * What a touch or a scroll in leaves the open row open: its own menu (Snooze's) and its sheet (More's, `ThreadSheet`,
 * drawn on the page's body), which close the row themselves once a choice is made or they are closed.
 */
const KEEPS_OPEN = "[data-slot=menu-content], .sw-sheet";

if (typeof document !== "undefined") {
  // A touch anywhere else closes it, as a scroll does.
  document.addEventListener(
    "pointerdown",
    (e) => {
      const t = e.target as Element | null;
      if (!openRow || openRow.contains(t) || t?.closest?.(KEEPS_OPEN)) return;
      closeSwiped();
    },
    true,
  );
  document.addEventListener(
    "scroll",
    (e) => {
      // Every scroll in the app comes here: nothing to do unless a row is open.
      if (!openRow) return;
      const t = e.target as Element | null;
      if (t?.closest?.(KEEPS_OPEN)) return;
      closeSwiped();
    },
    true,
  );
}

/**
 * How far a row `width` wide, its actions `w` wide, is swiped before a long swipe takes its last action: past its
 * actions and 56px more, and past 60% of the row. A narrow row whose actions take nearly all of it (a 180px column
 * under a finger, four actions) could never be swiped that far, as a row slides no further than its own width: there
 * it is the row's width less 16px.
 */
export function fullAt(w: number, width: number): number {
  return Math.min(Math.max(w + 56, width * 0.6), width - 16);
}

/**
 * Whether a swipe that has slid the row to `x` (from `base`: 0 from rest, or where an open row already stood) is a long
 * one: past its mark (`fullAt`), and, from an open row, moved on by 40px at least. An open row on a narrow column already
 * stands near its mark, so a nudge on it (to look again, or a finger settling) never settles it; a long swipe from rest
 * is as before. Toward the row's start (`x` negative); a swipe toward its end is weighed mirrored (`-x`, `-base`).
 */
export function isFullSwipe(x: number, base: number, w: number, width: number): boolean {
  return -x > fullAt(w, width) && (base === 0 || base - x >= 40);
}

/** Where a row's swipe would stand, `x` from rest: never past the row's own width, nor toward a side with no actions. */
export function clampSwipe(x: number, width: number, lead: boolean, trail = true): number {
  return Math.min(lead ? width : 0, Math.max(trail ? -width : 0, x));
}

/** What a swipe let go at `x` does: its long swipe's action, open on a side, or back to rest. */
export function releaseOf(x: number, wTrail: number, wLead: number, full: boolean): { to: "full-left" | "full-right" | "open-left" | "open-right" | "close"; x: number } {
  if (full && x < 0) return { to: "full-left", x: 0 };
  if (full && x > 0) return { to: "full-right", x: 0 };
  if (x < 0 && wTrail > 0 && -x > wTrail / 2) return { to: "open-left", x: -wTrail };
  if (x > 0 && wLead > 0 && x > wLead / 2) return { to: "open-right", x: wLead };
  return { to: "close", x: 0 };
}

/** The marks a swipe crosses, each felt once as it is crossed (either way): its actions half shown, its long reach. */
export function swipeMarks(x: number, wTrail: number, wLead: number, full: boolean): { shown: SwipeDir | null; full: boolean } {
  const shown = x < 0 && wTrail > 0 && -x > wTrail / 2 ? "left" : x > 0 && wLead > 0 && x > wLead / 2 ? "right" : null;
  return { shown, full };
}

interface ScrollBox {
  scrollLeft: number;
  scrollWidth: number;
  clientWidth: number;
  parentElement: ScrollBox | null;
  matches?(sel: string): boolean;
  hasAttribute?(name: string): boolean;
}

/**
 * Whether a move `dx` (px, rightward positive) from `target` is a strip's own sideways scroll: inside a
 * `[data-scroll-x]` strip, or inside a box that scrolls sideways and has room to go that way. Walked from the target up
 * to `stop` (the row), not past it.
 */
export function inHorizontalScroller(target: unknown, dx: number, view: Pick<Window, "getComputedStyle"> | null = globalThis.window ?? null, stop: unknown = null): boolean {
  for (let el = target as ScrollBox | null; el && el !== stop; el = el.parentElement) {
    if (el.hasAttribute?.("data-scroll-x")) return true;
    if (!(el.scrollWidth > el.clientWidth + 1)) continue;
    let style: { overflowX?: string; direction?: string } = {};
    try {
      style = view?.getComputedStyle(el as unknown as Element) ?? {};
    } catch {
      style = {};
    }
    if (style.overflowX !== "auto" && style.overflowX !== "scroll") continue;
    // How far it is scrolled from its start: a right-to-left strip counts its scrollLeft down from 0. A finger moving
    // toward the strip's start (right in a left-to-right strip, left in a right-to-left one) scrolls back toward it, and
    // has room while the strip is not at its start; the other way, while it is not at its end.
    const rtl = style.direction === "rtl";
    const at = rtl ? -el.scrollLeft : el.scrollLeft;
    const most = el.scrollWidth - el.clientWidth;
    const towardStart = rtl ? dx < 0 : dx > 0;
    if (towardStart ? at > 0 : at < most - 1) return true;
  }
  return false;
}

export interface SwipeRowOptions {
  /** The trailing actions, a selector inside the row: `:scope>.ra` by default. */
  actions?: string;
  /** The leading actions: `:scope>.sw-lead` by default. A row without them never swipes toward its end. */
  lead?: string;
  /** Not now (a selection under way, a rename). */
  off?: () => boolean;
  /** What a long swipe toward the row's start does (Settle, Restore, the first Snooze). */
  full?: () => void;
  /** What a long swipe toward its end does (Pin or Unpin). */
  fullLead?: () => void;
  /** The tap as a mark is crossed: `hapticDetent` by default. */
  haptic?: () => void;
}

/** Makes `el` swipe to show its actions, either way. */
export function swipeRow(el: HTMLElement, opts: SwipeRowOptions = {}): void {
  const trailSel = opts.actions ?? TRAIL;
  const leadSel = opts.lead ?? LEAD;
  /** A press on an action the swipe showed (either tray) is that action's. */
  const onAction = (t: EventTarget | null) => !!(t as Element | null)?.closest?.(`${opts.actions ?? ".ra"}, .sw-lead`);
  const tray = (sel: string) => el.querySelector<HTMLElement>(sel);
  const haptic = opts.haptic ?? hapticDetent;
  let id = -1;
  let x0 = 0;
  let y0 = 0;
  let base = 0;
  let x = 0;
  let wTrail = 0;
  let wLead = 0;
  let lead = false;
  let rtl = false;
  let target: EventTarget | null = null;
  let marks: { shown: SwipeDir | null; full: boolean } = { shown: null, full: false };
  let mode: "maybe" | "swipe" | null = null;

  el.addEventListener("pointerdown", (e) => {
    if (e.pointerType === "mouse" || mode || opts.off?.()) return;
    if (el.dataset.sw === "open" && onAction(e.target)) return;
    if ((e.target as Element | null)?.closest?.(KEEPS_ROW)) return;
    dropped.delete(el);
    id = e.pointerId;
    x0 = e.clientX;
    y0 = e.clientY;
    target = e.target;
    base = el.dataset.sw === "open" ? x : 0;
    mode = "maybe";
  });

  el.addEventListener("pointermove", (e) => {
    if (e.pointerId !== id || !mode || dropped.has(el)) return;
    const raw = e.clientX - x0;
    const dy = e.clientY - y0;
    if (mode === "maybe") {
      // A sweep under way (sweep.ts) takes the finger: no swipe begins under it.
      if (opts.off?.()) return void (mode = null);
      if (Math.abs(dy) > SWIPE_SLOP_PX && Math.abs(dy) >= Math.abs(raw)) return void (mode = null);
      if (Math.abs(raw) < SWIPE_SLOP_PX || Math.abs(raw) < Math.abs(dy) * 1.2) return;
      const view = el.ownerDocument?.defaultView ?? null;
      try {
        rtl = view?.getComputedStyle(el).direction === "rtl";
      } catch {
        rtl = false;
      }
      const dx = rtl ? -raw : raw;
      // A strip that scrolls sideways under the finger keeps the move.
      if (inHorizontalScroller(target, raw, view, el)) return void (mode = null);
      lead = !!tray(leadSel);
      if (base === 0 && dx > 0) {
        // Toward the row's end: nothing there to show, or begun at the screen's edge, where it is the swipe back's.
        const width = view?.innerWidth ?? 0;
        const atEdge = rtl ? x0 >= width - BACK_EDGE_PX : x0 <= BACK_EDGE_PX;
        if (!lead || atEdge) return void (mode = null);
      }
      mode = "swipe";
      closeSwiped(el);
      try {
        el.setPointerCapture(e.pointerId);
      } catch {}
      put(el, base, "move");
      // Each tray's own width, rounded up: `offsetWidth` rounds 135.03 down to 135, and the tray, opened to -135, would
      // stand 0.03px short of home, its last pill under the 8px it keeps clear of the row's end (settle-touch.css).
      const t = tray(trailSel);
      wTrail = t ? Math.ceil(t.getBoundingClientRect().width) : 0;
      // The leading tray is drawn only while the row goes its way: measured now on a row open that way, else as it shows
      // (below).
      const l = base > 0 ? tray(leadSel) : null;
      wLead = l ? Math.ceil(l.getBoundingClientRect().width) : 0;
      // The marks where the row stands as the swipe takes it: a row already open is past its half, and touching it again
      // crosses nothing.
      marks = swipeMarks(base, wTrail, wLead, false);
    }
    const dx = rtl ? -raw : raw;
    const width = el.offsetWidth;
    x = clampSwipe(base + dx, width, lead);
    if (x > 0 && !wLead) {
      put(el, x, "move");
      const l = tray(leadSel);
      wLead = l ? Math.ceil(l.getBoundingClientRect().width) : 0;
    }
    const full = x < 0 ? !!opts.full && isFullSwipe(x, base, wTrail, width) : x > 0 ? !!opts.fullLead && isFullSwipe(-x, -base, wLead, width) : false;
    put(el, x, "move", full);
    const now = swipeMarks(x, wTrail, wLead, full);
    // Either way across a mark, as the swipe back's own mark taps (shell/swipeBack.ts): what let go would do changed.
    if (now.shown !== marks.shown || now.full !== marks.full) {
      marks = now;
      haptic();
    }
  });

  // The click a swipe's release may make is not a tap on the row; a tap on an action it showed still is.
  const swallow = () => {
    const stop = (ev: Event) => {
      el.removeEventListener("click", stop, true);
      if (onAction(ev.target)) return;
      ev.stopPropagation();
      ev.preventDefault();
    };
    el.addEventListener("click", stop, true);
    setTimeout(() => el.removeEventListener("click", stop, true), 400);
  };

  const end = (e: PointerEvent, cancelled: boolean) => {
    if (e.pointerId !== id) return;
    const was = mode;
    mode = null;
    id = -1;
    if (was !== "swipe" && !(was && dropped.has(el))) return;
    swallow();
    // Shut under the finger (`closeSwipedRow`): let go, it neither opens, takes a long swipe's action, nor taps the row.
    if (dropped.delete(el)) return;
    const full = !cancelled && el.dataset.swFull !== undefined;
    const r = cancelled ? { to: "close" as const, x: 0 } : releaseOf(x, wTrail, wLead, full);
    x = r.x;
    if (r.to === "full-left" || r.to === "full-right") {
      put(el, 0, null);
      if (openRow === el) openRow = null;
      if (r.to === "full-left") opts.full?.();
      else opts.fullLead?.();
      return;
    }
    if (r.to === "open-left" || r.to === "open-right") {
      put(el, x, "open");
      openRow = el;
      return;
    }
    put(el, 0, null);
    if (openRow === el) openRow = null;
  };
  el.addEventListener("pointerup", (e) => end(e, false));
  el.addEventListener("pointercancel", (e) => end(e, true));

  // Open, a tap on the row closes it rather than opening what the row opens.
  el.addEventListener(
    "click",
    (e) => {
      if (el.dataset.sw !== "open" || onAction(e.target)) return;
      e.stopPropagation();
      e.preventDefault();
      closeSwiped();
    },
    true,
  );
}
