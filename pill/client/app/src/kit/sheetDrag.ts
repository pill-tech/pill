// A phone's sheet pulled down by a finger and let go (waves/active #26622): the kit's Sheet and Confirm, Attach's sheet
// (attach/RefPicker.tsx), the Deliverable Surface's Notes and, by delegation, Dismiss ask's sheet, the boards'
// picker sheets and a workbook's filter list (`.pksh`). Its own module, with what it reads of the page handed in, so it
// is run with no page (`test/sheet-drag.test.mjs`).
//
// The sheet follows the finger 1:1 (`translate`, the CSS keeps its own `transform` for its way in) and the scrim clears
// with it (`--u-pull`, 0 to 1). Let go past `min(120px, 28%)` of its height, or flicked down faster than 0.5px/ms, it
// carries on down at the finger's speed and is dismissed as it leaves; otherwise it springs back. While a finger holds
// it, it is `data-settled`: the keyboard's slide (shell/viewport.ts) leaves it where the finger puts it, and its way
// in no longer runs (unified.css).
//
// It never takes a gesture that is something else: a press on a field or in an editor, a drag that starts sideways,
// one over a list that is scrolled down (that drag scrolls the list back up first), or one with words selected.
// The library's own sheets under a finger alone (`data-driver="scroll-snap"`) drag themselves and are left be.
//
// A sheet taken while it is still on its way (rising, eased to another height, springing back) is taken from where it
// is: that motion ends, and the drag starts as far from where the sheet stands as it was, so nothing jumps under the
// finger.
//
// A sheet that stands at two heights (the Deliverable Surface's Notes: half, and whole) says so (`stops`), and is then
// dragged between them by the same rules: pulled up by its top it grows with the finger (`--u-lift`, which its own CSS
// adds to its height) and, let go past the threshold of the room above it, carries on to its taller height; pulled
// down from that one it goes back to the shorter, never off the screen. Held by its top with a taller height above it,
// it goes both ways under the one finger (over where it stood it grows, under it it is pulled), and flicked back the
// other way as it is let go, it goes back to where it stood. A sheet that says nothing is as it ever was.

import { hapticDetent } from "../platform/haptics";
import { lessMotion } from "../appearance/motion";
import { touchMoves, type TouchMoves } from "../shell/touchMoves";
import { inTerminal } from "./terminalRows";

/** How far down, at most, a sheet let go is dismissed from: `min(DISMISS_PX, DISMISS_PART × height)`. */
export const DISMISS_PX = 120;
export const DISMISS_PART = 0.28;
/** A flick down faster than this (px/ms) dismisses it from anywhere. */
export const FLICK = 0.5;
/** A finger has to move this far before the gesture is read as a drag (or a scroll, or a sideways swipe). */
export const SLOP_PX = 8;
/** The spring back, and the slowest way out. */
export const BACK_MS = 240;
/** The way out never quicker than this, however fast the flick. */
const OUT_MIN_MS = 120;
/** The finger's speed is read over its last moves within this. */
const SPEED_MS = 100;
/** A sheet with a taller height is pulled up to it by its top alone: this far down from its top edge (its grab). */
export const LIFT_PX = 48;
/** What a press there is for: never a drag. */
export const NOT_DRAG = "input, textarea, select, [contenteditable]:not([contenteditable=false]), [data-no-sheet-drag]";
/** The library's own phone sheets under a finger alone: they drag themselves. */
const LIBRARY_DRIVEN = '[data-driver="scroll-snap"]';
/** A host the library stands one of its own phone sheets in (ui-sdk's scroll-snap driver): the sheet a child of it. */
const SCRIM_OF = ':scope > [data-driver="scroll-snap"]';

/** How far a finger may wander on the scrim and still be a tap: ui-sdk's own for a touch's outside press. */
export const TAP_SLOP = 10;
/**
 * How long a sheet a tap frees (`sheetDrag`: one left where a lost finger had it) stands still after the lift, for the
 * tap's click to land on what was pressed: a browser finds what a click is on where things are once the finger is up.
 */
export const CLICK_MS = 60;

type ScrimPoint = { identifier: number; clientX: number; clientY: number };
/** The touch event a scrim hears (a `TouchEvent`, as much of it as is read). */
export type ScrimTouch = {
  type: string;
  target: EventTarget | null;
  currentTarget: EventTarget | null;
  cancelable: boolean;
  touches: ArrayLike<ScrimPoint>;
  changedTouches: ArrayLike<ScrimPoint>;
  preventDefault(): void;
};

/** A click on the scrim where the finger came down: ui-sdk's outside press for a touch (its `click` within 10px of its press). */
const clickAt = (host: Element, x: number, y: number) => {
  host.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, clientX: x, clientY: y, view: host.ownerDocument?.defaultView ?? null }));
};

/**
 * The scrim over a library sheet: a finger dragged on it moves nothing, a finger's tap on it shuts the sheet. On a touch
 * screen ui-sdk stands its sheets (a Popover or Menu `presentation="sheet"`: the model picker, a menu's sheet, a
 * proposal's or a new project's picker) in a host as tall as the window, which it scrolls to bring them up (its
 * scroll-snap driver, `hover: none` and `pointer: coarse`); the scrim over the page is that host. A drag there would
 * scroll the host down to where the sheet is gone, and the library takes that for a swipe away. So every move of a
 * finger begun on the host itself (not in the sheet) is cancelled: the sheet stays, and the page behind (held) stays
 * too. The sheet itself is pulled from its own body as before.
 *
 * A cancelled move costs the tap its click on iOS (WebKit sends none once a `touchmove` was cancelled), and a real
 * finger always wanders a pixel or two. So the tap is finished here: one finger down on the scrim and lifted within
 * `TAP_SLOP` of where it landed has its `touchend` cancelled (no click of the browser's own, so none twice and none on
 * what lies beneath once the sheet is gone) and one click sent to the scrim where it landed instead, the library's
 * outside press (it shuts the sheet once and takes the click). Where it landed, not where it lifted: the library checks
 * its own 10px from its pointer's press, rounded otherwise than a touch's point, so a finger lifted 9-10px away could
 * pass the slop here and fail it there; at the press point it is 0px from it. A second finger, a finger that wandered past the slop (a drag), a
 * touch the browser cancelled, or an end it will not let be cancelled shuts nothing.
 *
 * One per host (it keeps that host's finger). `of`: the host, where what hears it is not the host itself (its moves, heard
 * on the document: `wireSheetDrags`); `click` is for the tests.
 */
export function scrimTouches(click: (host: Element, x: number, y: number) => void = clickAt, of?: Element): (e: ScrimTouch) => void {
  let tap: { id: number; x: number; y: number } | null = null;
  const find = (list: ArrayLike<ScrimPoint>, id: number) => {
    for (let i = 0; i < list.length; i++) {
      const p = list[i];
      if (p?.identifier === id) return p;
    }
    return undefined;
  };
  const wandered = (from: { x: number; y: number }, t: ScrimPoint) => Math.hypot(t.clientX - from.x, t.clientY - from.y) > TAP_SLOP;
  return (e) => {
    const host = of ?? (e.currentTarget as Element | null);
    if (!host || !host.querySelector(SCRIM_OF)) return void (tap = null);
    if (e.type === "touchstart") {
      const t = e.touches.length === 1 && e.target === host ? e.touches[0] : undefined;
      tap = t ? { id: t.identifier, x: t.clientX, y: t.clientY } : null;
      return;
    }
    if (e.type === "touchmove") {
      if (e.target === host && e.cancelable) e.preventDefault();
      if (!tap) return;
      const t = find(e.touches, tap.id);
      if (e.touches.length > 1 || !t || wandered(tap, t)) tap = null;
      return;
    }
    const was = tap;
    tap = null;
    if (e.type !== "touchend" || !was || e.touches.length > 0 || !e.cancelable) return;
    const t = find(e.changedTouches, was.id);
    if (!t || wandered(was, t)) return;
    e.preventDefault();
    click(host, was.x, was.y);
  };
}

/** Whether a drag of this far, at this speed, on a sheet this tall, dismisses it. */
export function dismisses(dy: number, height: number, speed: number): boolean {
  if (dy <= 0) return false;
  // Rounded: 28% of a 300px sheet is 84px, not 84.00000000000001.
  return dy >= Math.min(DISMISS_PX, Math.round(Math.max(1, height) * DISMISS_PART)) || (speed > FLICK && dy > SLOP_PX);
}

interface StyleLike {
  setProperty(name: string, value: string): void;
  removeProperty(name: string): void;
}
interface TouchLike {
  clientX: number;
  clientY: number;
  identifier?: number;
}
interface TouchEventLike {
  touches: ArrayLike<TouchLike>;
  changedTouches?: ArrayLike<TouchLike>;
  target: unknown;
  composedPath?(): readonly unknown[];
  cancelable?: boolean;
  preventDefault(): void;
  type: string;
}
/** The other heights of a sheet that has two, from the one it stands at: how much taller, how much shorter (px; 0: none). */
export interface SheetStops {
  taller: number;
  shorter: number;
}
/** What the drag reads and writes of the sheet. */
export interface SheetEl {
  addEventListener(type: string, fn: (e: TouchEventLike) => void, opts?: AddEventListenerOptions | boolean): void;
  removeEventListener(type: string, fn: (e: TouchEventLike) => void): void;
  getBoundingClientRect(): { top: number; height: number };
  style: StyleLike;
  dataset: Record<string, string | undefined>;
  closest?(sel: string): unknown;
  getClientRects?(): { length: number };
  ownerDocument?: Document | null;
}
export interface SheetDragOptions {
  /** Takes the sheet down as Close does: called once it has left the screen. */
  onDismiss(): void;
  /** Whether it may be taken down now (a Confirm whose action is out may not): read as a drag starts and as it is let go. */
  canDismiss?: () => boolean;
  /**
   * Whether it stands as a sheet now, for one that is a rail or a box at another width: its moves are listened for only
   * while it is drawn and does (`sheetDrag`). Read as its box changes and as a finger comes down. Left out, always.
   */
  standing?: () => boolean;
  /** The scrim under it, cleared as it is pulled. */
  scrim?: () => { style: StyleLike } | null;
  /** The list a press at `target` would scroll, if any, and how far it is scrolled. */
  scroller?: (target: unknown) => { scrollTop: number } | null;
  /** Whether a press at `target` is for something else (a field, an editor). */
  ignore?: (target: unknown) => boolean;
  /** Whether words are selected on the page. */
  selecting?: () => boolean;
  /** Whether the member asks for less motion: the sheet goes and comes back at once. */
  reduced?: () => boolean;
  /** Only a press within this many px of the sheet's top starts a drag (a sheet wired by delegation: its grab). */
  topOnly?: number;
  /**
   * A sheet that stands at more than one height: what is above and under the one it stands at (where it rests, never
   * where a motion still has it: the drag ends that motion as it starts), read as a finger comes down.
   * - Pulled up by its top (within `topOnly`, else `LIFT_PX`, of its top edge) it grows as far as the finger goes, never
   *   past `taller`: how far is `--u-lift` on the sheet (px), which the sheet's own CSS adds to its height (registered
   *   not to inherit, unified.css: written on every move, it restyles the sheet alone). Let go past the threshold of
   *   that room, or flicked up, it carries on to it, and `onStop("taller")` runs there.
   * - Pulled down with a `shorter` height under it and let go past the threshold of that drop, it goes down by that
   *   much, not off the screen, and `onStop("shorter")` runs there in place of `onDismiss`.
   * - Taken by its top with a `taller` height above it, it follows the finger both ways in the one drag. A sheet with
   *   another height that is flicked back the other way as it is let go springs back, however far it had come.
   * The sheet is at its new height by the time `onStop` returns: the drag then takes off all it put on with no
   * transition, so nothing moves.
   */
  stops?: () => SheetStops | null;
  onStop?: (to: "taller" | "shorter") => void;
  /**
   * A light tap as the drag crosses a mark, either way: where let go it would be dismissed, or go on to its taller or
   * its shorter height (`detentOf`). `hapticDetent` by default.
   */
  onDetent?: () => void;
  now?: () => number;
  timer?: (fn: () => void, ms: number) => unknown;
  clearTimer?: (handle: unknown) => void;
}
/** A wired sheet's stop (every listener off, any timer cleared, the sheet and its scrim as they were), and its way back. */
export type SheetDrag = (() => void) & {
  /** Springs it back to where it stands (a dismissal refused once it was let go). */
  back(): void;
  /** Takes off all the drag left on it, at once (the sheet closed, or kept in the page hidden). */
  reset(): void;
};

/**
 * Which mark a drag `d` px from where the sheet stands (down positive) has crossed, should it be let go there with no
 * speed: its taller height (pulled up past the threshold of the room above it), its shorter one (pulled down past that
 * drop's threshold), or away (past its own threshold, where it may go). None short of each.
 */
export function detentOf(d: number, height: number, room: SheetStops, canDismiss = true): "taller" | "shorter" | "dismiss" | null {
  if (d < 0) return room.taller > 0 && dismisses(Math.min(room.taller, -d), room.taller, 0) ? "taller" : null;
  if (room.shorter > 0) return dismisses(d, room.shorter, 0) ? "shorter" : null;
  return canDismiss && dismisses(d, height, 0) ? "dismiss" : null;
}

/** Wires the drag on `el`. */
export function sheetDrag(el: SheetEl, o: SheetDragOptions): SheetDrag {
  const now = o.now ?? (() => performance.now());
  const timer = o.timer ?? ((fn: () => void, ms: number) => setTimeout(fn, ms));
  const clearTimer = o.clearTimer ?? ((h: unknown) => clearTimeout(h as ReturnType<typeof setTimeout>));
  const ignore = o.ignore ?? defaultIgnore;
  const scrollerOf = o.scroller ?? defaultScroller(el);
  const selecting = o.selecting ?? defaultSelecting;
  const reduced = o.reduced ?? defaultReduced;
  const canDismiss = o.canDismiss ?? (() => true);
  const detent = o.onDetent ?? hapticDetent;
  /** The mark this drag stands past now (`detentOf`): crossing it either way taps. */
  let mark: ReturnType<typeof detentOf> = null;
  let x0 = 0;
  let y0 = 0;
  let from = 0;
  let height = 0;
  let state: "idle" | "pending" | "drag" | "gone" = "idle";
  let list: { scrollTop: number } | null = null;
  let moves: [number, number][] = [];
  let leaving = false;
  /** Which way this drag goes: down (pulled away, or to a shorter height) or up (to a taller one). */
  let way: "down" | "up" = "down";
  /** The sheet's other heights as this drag started, and whether it was pressed by its top. */
  let room: SheetStops = { taller: 0, shorter: 0 };
  let byTop = false;
  /** Taken by its top with a taller height above it: this drag goes up as well as down. */
  let bothWays = false;
  /** How far from where it stands the sheet was as this drag took it (px; under it is over 0): still on its way there. */
  let off = 0;
  /** The finger that started it: a second one never moves it, and its lifting alone never ends it. */
  let finger: number | undefined;
  /**
   * Left part-way by a finger whose lift never came (what it pressed was taken out of the page mid-drag, as a note's
   * card is once the note is resolved: the browser sends the rest of a touch where it began). Known at the next lone
   * finger down, and until it is taken by one or has sprung back. It never moves under that finger until it drags.
   */
  let stuck = false;
  const timers = new Set<unknown>();
  const later = (fn: () => void, ms: number) => {
    const h = timer(() => {
      timers.delete(h);
      fn();
    }, ms);
    timers.add(h);
  };
  const clearTimers = () => {
    for (const h of timers) clearTimer(h);
    timers.clear();
  };

  const pull = (dy: number, ms = 0) => {
    const s = o.scrim?.();
    if (!s) return;
    if (ms) s.style.setProperty("transition", `opacity ${ms}ms linear`);
    else s.style.removeProperty("transition");
    s.style.setProperty("--u-pull", String(Math.max(0, Math.min(1, dy / Math.max(1, height)))));
  };
  const put = (dy: number) => el.style.setProperty("translate", `0 ${Math.max(0, Math.round(dy * 10) / 10)}px`);
  /** Grown by this much, for the sheet's own CSS to add to its height: never past the room above it. */
  const lift = (h: number) => el.style.setProperty("--u-lift", `${Math.max(0, Math.min(room.taller, Math.round(h * 10) / 10))}px`);
  const EASE = "var(--u-ease-nav, cubic-bezier(0.32, 0.72, 0, 1))";
  const mine = (list: ArrayLike<TouchLike> | undefined): TouchLike | undefined => {
    if (!list) return undefined;
    for (let i = 0; i < list.length; i++) if (list[i]!.identifier === finger) return list[i];
    return undefined;
  };
  /** Everything the drag put on the sheet and its scrim, off. */
  const clean = (keepAnimation: boolean) => {
    el.style.removeProperty("transition");
    el.style.removeProperty("translate");
    el.style.removeProperty("--u-lift");
    if (!keepAnimation) el.style.removeProperty("animation");
    delete el.dataset.settled;
    const s = o.scrim?.();
    s?.style.removeProperty("transition");
    s?.style.removeProperty("--u-pull");
  };
  /** Back to where it stands, at the nav's ease (at once under less motion), and let go of. */
  const back = () => {
    clearTimers();
    state = "idle";
    leaving = false;
    stuck = false;
    finger = undefined;
    const ms = reduced() ? 1 : BACK_MS;
    if (way === "up") {
      el.style.setProperty("transition", `height ${ms}ms ${EASE}`);
      lift(0);
    } else {
      el.style.setProperty("transition", `translate ${ms}ms ${EASE}`);
      put(0);
    }
    pull(0, ms);
    // Its way in stays off: a sheet sprung back is where it stood, and never rises again under the finger.
    later(() => {
      if (state === "drag" || leaving) return;
      clean(true);
    }, ms);
  };
  const reset = () => {
    clearTimers();
    state = "idle";
    leaving = false;
    stuck = false;
    finger = undefined;
    clean(false);
  };
  /**
   * On to another of its heights, from `at` px of the way there at `speed` (px/ms): `onStop` is told once it is there,
   * and what the drag put on the sheet comes off with no transition, the sheet at its new height by then.
   */
  const settle = (to: "taller" | "shorter", at: number, speed: number) => {
    state = "gone";
    leaving = true;
    finger = undefined;
    const all = to === "taller" ? room.taller : room.shorter;
    const left = Math.max(0, all - at);
    const ms = reduced() ? 1 : Math.round(Math.max(OUT_MIN_MS, Math.min(BACK_MS, speed > 0 ? left / speed : BACK_MS)));
    if (to === "taller") {
      el.style.setProperty("transition", `height ${ms}ms ${EASE}`);
      lift(all);
    } else {
      el.style.setProperty("transition", `translate ${ms}ms ${EASE}`);
      put(all);
    }
    later(() => {
      try {
        o.onStop?.(to);
      } finally {
        // Its own height is the new one now. With no transition, and read once so that holds, the lift and the pull
        // come off in the same frame: the sheet's top stays where the finger left it. Whatever `onStop` did (thrown,
        // too): a sheet left "on its way" would never be dragged again.
        el.style.setProperty("transition", "none");
        el.style.removeProperty("translate");
        el.style.removeProperty("--u-lift");
        el.getBoundingClientRect();
        state = "idle";
        leaving = false;
        clean(true);
      }
    }, ms);
  };

  // Its moves are heard on the document, not the sheet: with the toasts' host open over the window (`kit/Toast.tsx`, open
  // from the first toast on, whether one shows or not) Chromium lets a finger's first moves go past a listener on what
  // is under it, and the browser then scrolls and takes the finger from the drag. Listened for only while the sheet is
  // drawn as one (never one closed and kept in the page, nor a rail), so the page has none while nothing can be pulled;
  // and from then on, not only once a finger is down (`shell/touchMoves.ts`). A finger down elsewhere is not its own.
  const heard: TouchMoves = touchMoves((el.ownerDocument ?? el) as EventTarget, (e) => move(e), { late: true });
  const look = () => heard.want(el.getClientRects?.().length !== 0 && !el.closest?.(LIBRARY_DRIVEN) && (o.standing?.() ?? true));
  const sized = el.ownerDocument && typeof ResizeObserver === "function" ? new ResizeObserver(look) : null;

  const start = (e: TouchEventLike) => {
    look();
    if (state === "drag") {
      if (e.touches.length !== 1) return;
      stuck = true;
    }
    // Still where it was left, whatever this finger presses: only its drag moves the sheet, or its lift (`free`).
    if (stuck) clearTimers();
    if (leaving || e.touches.length !== 1) return void (state = "idle");
    if (el.closest?.(LIBRARY_DRIVEN) || ignore(e.target) || selecting() || !canDismiss()) return void (state = "idle");
    const t = e.touches[0]!;
    const box = el.getBoundingClientRect();
    if (o.topOnly !== undefined && t.clientY - box.top > o.topOnly) return void (state = "idle");
    finger = t.identifier;
    x0 = t.clientX;
    y0 = t.clientY;
    height = box.height;
    // The way a sheet left part-way went is how it springs back.
    if (!stuck) way = "down";
    const stops = o.stops?.() ?? null;
    room = { taller: Math.max(0, stops?.taller ?? 0), shorter: Math.max(0, stops?.shorter ?? 0) };
    byTop = t.clientY - box.top <= (o.topOnly ?? LIFT_PX);
    bothWays = room.taller > 0 && byTop;
    list = scrollerOf(e.target);
    moves = [[now(), t.clientY]];
    state = "pending";
  };
  const move = (e: TouchEventLike) => {
    if (state === "idle" || state === "gone") return;
    // One that began off the sheet is heard on the document too: never the sheet's, though its own finger was lost with
    // no end heard (`stuck`) and this one has its number.
    if (e.composedPath && !e.composedPath().includes(el)) return;
    // A second finger on the sheet: not a drag any more. One held already goes back to where it stood.
    if (e.touches.length !== 1) return void (state === "drag" ? back() : (state = "idle"));
    const t = mine(e.touches) ?? (finger === undefined ? e.touches[0] : undefined);
    if (!t) return;
    const dx = t.clientX - x0;
    const dy = t.clientY - y0;
    if (state === "pending") {
      if (Math.abs(dx) < SLOP_PX && Math.abs(dy) < SLOP_PX) return;
      // Sideways, up, over a list scrolled down, or words being selected: not this gesture. Up is one only for a
      // sheet with a taller height above it, pulled by its top.
      const up = dy < 0;
      if (Math.abs(dx) > Math.abs(dy) || selecting()) return void (state = "idle");
      if (up ? !bothWays : !!(list && list.scrollTop > 0)) return void (state = "idle");
      clearTimers();
      state = "drag";
      way = up ? "up" : "down";
      const was = el.getBoundingClientRect().top;
      el.dataset.settled = "";
      // Its way in is over: it stays where the finger puts it, and never runs again under it.
      el.style.setProperty("animation", "none");
      el.style.setProperty("transition", "none");
      // What an earlier drag left on it is off too, or it would stand, for the measure below, where that drag had it.
      el.style.removeProperty("translate");
      el.style.removeProperty("--u-lift");
      // Taken while still on its way (rising, eased by a press on its grab, springing back): that motion ends here, and
      // the sheet is where it stands, at the height it has there. The drag starts as far from there as the sheet was,
      // so it stays under the finger. Over where it stands is a height only a lift can show (`bothWays`, or one left
      // lifted, wherever it is pressed): any other sheet is simply where it stands.
      const rest = el.getBoundingClientRect();
      const gap = was - rest.top;
      if (stuck && gap < 0) bothWays = room.taller > 0;
      stuck = false;
      off = Math.abs(gap) < 1 || (gap < 0 && !bothWays) ? 0 : gap;
      height = rest.height;
      from = dy;
      mark = null;
    }
    if (e.cancelable !== false) e.preventDefault();
    // Where the sheet is from where it stands: as far as the finger has taken it, from where it was taken.
    const d = dy - from + off;
    // Both ways under the one finger: over where it stood it grows (and is not moved), under it it is pulled (and is
    // its own height). Each is held at nothing on the other's side.
    if (bothWays) {
      way = d < 0 ? "up" : "down";
      lift(-d);
    }
    put(d);
    pull(d);
    // Up only where it may go up; never a lift's mark on a sheet pulled down alone.
    // Weighed as the release weighs it (`end`): by the finger's own travel, not what was left of a motion it cut short.
    const took = dy - from;
    const crossed = detentOf(bothWays || took >= 0 ? took : 0, height, room, room.shorter > 0 || canDismiss());
    if (crossed !== mark) {
      mark = crossed;
      try {
        detent();
      } catch {
        // A tap that fails is no reason for the drag to.
      }
    }
    const at = now();
    moves.push([at, t.clientY]);
    while (moves.length > 2 && at - moves[0]![0] > SPEED_MS) moves.shift();
  };
  /**
   * A finger that landed on a sheet left part-way is up, and did not take it: the sheet springs back, once that tap's
   * click has landed. A cancelled touch sends none. With another finger still down it waits for the last.
   */
  const free = (e: TouchEventLike) => {
    if (!stuck || e.touches.length > 0) return;
    if (e.type === "touchcancel") return back();
    clearTimers();
    later(back, CLICK_MS);
  };
  const end = (e: TouchEventLike) => {
    if (state !== "drag") {
      if (state !== "gone") state = "idle";
      return free(e);
    }
    // Another finger lifted: the one that holds it still does.
    const t = mine(e.changedTouches) ?? (finger === undefined ? e.changedTouches?.[0] : undefined);
    if (!t && finger !== undefined && e.type !== "touchcancel") return;
    const y = t ? t.clientY : (moves.at(-1)?.[1] ?? y0);
    // How far the finger took it, and where that leaves it from where it stands: one number, but for a sheet taken on
    // its way. Where it goes next is the finger's own doing (`took`): what was left of a motion it cut short never
    // counts, so a sheet touched as it rises is not sent away, and one barely moved goes on to where it was going.
    const took = y - y0 - from;
    const moved = took + off;
    if (bothWays) way = moved < 0 ? "up" : "down";
    const d = Math.max(0, moved);
    const [t0, y1] = moves[0] ?? [now(), y];
    const speed = (y - y1) / Math.max(1, now() - t0);
    // A sheet with two heights: up to its taller one, or down to its shorter one, by the threshold of the way there.
    // Flicked back the other way as it is let go, it goes back to where it stood, however far it had come.
    if (way === "up") {
      const h = Math.max(0, Math.min(room.taller, -moved));
      if (e.type !== "touchcancel" && speed <= FLICK && dismisses(Math.min(room.taller, -took), room.taller, -speed)) return settle("taller", h, -speed);
      return back();
    }
    if (room.shorter > 0) {
      if (e.type !== "touchcancel" && -speed <= FLICK && dismisses(took, room.shorter, speed)) return settle("shorter", d, speed);
      return back();
    }
    if (room.taller > 0 && -speed > FLICK) return back();
    // Let go past its threshold and still free to go (a Confirm whose action went out meanwhile is not): down and away.
    if (e.type !== "touchcancel" && dismisses(took, height, speed) && canDismiss()) {
      state = "gone";
      leaving = true;
      finger = undefined;
      const left = Math.max(0, height - d);
      const ms = reduced() ? 1 : Math.round(Math.max(OUT_MIN_MS, Math.min(BACK_MS, speed > 0 ? left / speed : BACK_MS)));
      el.style.setProperty("transition", `translate ${ms}ms cubic-bezier(0.4, 0, 1, 1)`);
      put(height + 16);
      pull(height, ms);
      later(() => o.onDismiss(), ms);
      return;
    }
    back();
  };
  const passive = { passive: true } as const;
  el.addEventListener("touchstart", start, passive);
  look();
  sized?.observe(el as unknown as Element);
  el.addEventListener("touchend", end, passive);
  el.addEventListener("touchcancel", end, passive);
  const stop = () => {
    // Taken off by type and listener alone: `passive` is not part of what names a listener.
    el.removeEventListener("touchstart", start);
    sized?.disconnect();
    heard.stop();
    el.removeEventListener("touchend", end);
    el.removeEventListener("touchcancel", end);
    reset();
  };
  return Object.assign(stop, { back, reset });
}

function defaultIgnore(target: unknown): boolean {
  return typeof Element !== "undefined" && target instanceof Element && !!target.closest(NOT_DRAG);
}

function defaultReduced(): boolean {
  return lessMotion();
}

function defaultSelecting(): boolean {
  if (typeof getSelection !== "function") return false;
  const s = getSelection();
  return !!s && !s.isCollapsed && s.toString().trim() !== "";
}

/** The nearest list inside the sheet a press at `target` would scroll down, or none. */
function defaultScroller(sheet: SheetEl): (target: unknown) => { scrollTop: number } | null {
  return (target) => {
    if (typeof Element === "undefined" || !(target instanceof Element)) return null;
    for (let at: Element | null = target; at && (at as unknown) !== sheet; at = at.parentElement) {
      if (at.scrollHeight > at.clientHeight + 1 && /(auto|scroll)/.test(getComputedStyle(at).overflowY)) return at;
    }
    const own = sheet as unknown as Element;
    return own.scrollHeight > own.clientHeight + 1 ? own : null;
  };
}

/**
 * The sheets the kit does not draw (Dismiss ask's, the boards' picker sheets, a workbook's filter list in the
 * Deliverable Surface), dragged from their grab (their top 48px) and dismissed as Escape dismisses them. Each is wired
 * as it is put in the page or opened (a `MutationObserver` on the body, and the popovers' `toggle`), so its non-passive
 * `touchmove` is there before the first finger lands and that first drag can keep the page from scrolling;
 * a press on one not wired yet wires it too.
 *
 * Let go past the threshold, it carries on down and Escape is sent. Where the library takes the sheet away it is left
 * down there while its way out runs, and the drag let go of once it is gone (or hidden, kept in the page); where the
 * library refuses (Dismiss ask while its dismissal is out: `dismissible={false}`), it springs back to where it stood.
 * One kept in the page and opened again (its `toggle`) has all of its last drag taken off first.
 */
export const DELEGATED = ".akd.akd-ph, .pkp.upop.pksh, .hp.upop.pksh, .dlv-filter-pop.upop.pksh";
/** How long a sheet taken away may stay drawn before the drag gives it up (the library's way out: ~200ms). */
const GONE_MS = 600;
/** What the check reads of a delegated sheet. */
export interface ShownEl {
  isConnected: boolean;
  getClientRects(): { length: number };
  closest(sel: string): unknown;
}
/**
 * Whether a delegated sheet still stands after its Escape: in the page, drawn, and neither it nor what holds it on its
 * way out. The library says a way out twice: `data-ending-style` while its exit runs, `data-closed` once it is closed.
 * Dismiss ask's veil clears its `data-ending-style` as its 200ms fade ends (asks-dismiss.css) while the dialog may still
 * be drawn; `data-closed` is there by then, so a sheet taken away never reads as refused (and sprung back into sight).
 */
export function stillShown(el: ShownEl): boolean {
  return el.isConnected && el.getClientRects().length > 0 && !el.closest("[data-ending-style], [data-closed]");
}
export function wireSheetDrags(doc: Document): () => void {
  const wired = new Map<HTMLElement, SheetDrag>();
  /** The sheets taken away and still waited on (`GONE_MS`). */
  const going = new Map<HTMLElement, ReturnType<typeof setTimeout>>();
  const waited = (sheet: HTMLElement) => {
    clearTimeout(going.get(sheet));
    going.delete(sheet);
  };
  const wire = (sheet: HTMLElement) => {
    if (wired.has(sheet) || sheet.closest(LIBRARY_DRIVEN)) return;
    const drag: SheetDrag = sheetDrag(sheet as unknown as SheetEl, {
      topOnly: 48,
      scrim: () => null,
      onDismiss: () => {
        sheet.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", code: "Escape", bubbles: true, cancelable: true }));
        // Two frames for the library to start its way out (or not).
        requestAnimationFrame(() =>
          requestAnimationFrame(() => {
            if (!sheet.isConnected) return forget(sheet);
            if (stillShown(sheet)) return drag.back();
            // On its way out: left down there until it is gone or hidden, then let go of.
            waited(sheet);
            going.set(
              sheet,
              setTimeout(() => {
                going.delete(sheet);
                if (sheet.isConnected) drag.reset();
                else forget(sheet);
              }, GONE_MS),
            );
          }),
        );
      },
    });
    wired.set(sheet, drag);
  };
  const forget = (sheet: HTMLElement) => {
    waited(sheet);
    wired.get(sheet)?.();
    wired.delete(sheet);
  };
  // The open popovers that hold one of the library's own phone sheets, their scrims held still under a finger and
  // tapped shut (`scrimTouches`): listened to from its opening (or from its sheet's coming, whichever is last), so the
  // first move of a finger is already one the page can cancel, once a toast has shown too: the moves on the document
  // (`sheetDrag`), the rest on the host. A popover with no such sheet (an iPad's, the desktop's, a kit sheet's) is never
  // listened to. (A web view with no popovers has no `:popover-open` either,
  // nor any library sheet to hold: never a throw that would leave the kit's own sheets unwired.)
  const hosts = new Map<HTMLElement, { on: EventListener; moves: TouchMoves }>();
  const opened = (t: HTMLElement) => {
    try {
      return t.matches(":popover-open");
    } catch {
      return false;
    }
  };
  const host = (t: HTMLElement) => {
    if (hosts.has(t) || !opened(t) || !t.querySelector(SCRIM_OF)) return;
    const touched = scrimTouches(clickAt, t);
    const on = touched as unknown as EventListener;
    t.addEventListener("touchstart", on, { passive: true });
    t.addEventListener("touchend", on, { passive: false });
    t.addEventListener("touchcancel", on, { passive: true });
    hosts.set(t, { on, moves: touchMoves(doc, touched, { late: false }) });
  };
  const unhost = (t: HTMLElement) => {
    const h = hosts.get(t);
    if (!h) return;
    h.moves.stop();
    for (const type of ["touchstart", "touchend", "touchcancel"]) t.removeEventListener(type, h.on);
    hosts.delete(t);
  };
  // A library sheet come into (or gone from) a host: the host listened to while it is open and holds one.
  const sheetIn = (n: Node) => {
    const p = n instanceof Element ? n.parentElement : null;
    if (!p) return;
    if (p.querySelector(SCRIM_OF)) host(p);
    else unhost(p);
  };
  const scan = (n: Node) => {
    if (!(n instanceof HTMLElement)) return;
    if (n.matches(DELEGATED)) wire(n);
    if (n.firstElementChild) for (const s of n.querySelectorAll<HTMLElement>(DELEGATED)) wire(s);
  };
  const mo = new MutationObserver((records) => {
    for (const r of records) {
      if (inTerminal(r)) continue;
      if (r.type === "attributes") {
        sheetIn(r.target);
        continue;
      }
      for (const n of r.addedNodes) {
        scan(n);
        if (n instanceof HTMLElement && n.matches(LIBRARY_DRIVEN)) sheetIn(n);
      }
      for (const n of r.removedNodes) {
        if (!(n instanceof HTMLElement)) continue;
        for (const [sheet] of wired) if (!sheet.isConnected && (n === sheet || n.contains(sheet))) forget(sheet);
        for (const [h] of hosts) if (!h.isConnected && (n === h || n.contains(h))) unhost(h);
      }
      // Its sheet gone from a host still open: let go of.
      const from = r.target;
      if (r.removedNodes.length && from instanceof HTMLElement && hosts.has(from) && !from.querySelector(SCRIM_OF)) unhost(from);
    }
  });
  if (doc.body) {
    mo.observe(doc.body, { childList: true, subtree: true, attributes: true, attributeFilter: ["data-driver"] });
    for (const s of doc.querySelectorAll<HTMLElement>(DELEGATED)) wire(s);
    // Wired by a first touch: a sheet may be up already.
    try {
      for (const p of doc.querySelectorAll<HTMLElement>(":popover-open")) host(p);
    } catch {
      // No popovers in this web view.
    }
  }
  // A popover kept in the page and opened again: wired (or still wired) as it opens, and as it first was. What its last
  // drag left on it comes off (one pulled away is left down there while its way out runs, one sprung back keeps its
  // way in switched off), and its way out is waited on no longer: it rises from the foot again, where it stands, and
  // is the next finger's from its first move.
  const toggled = (e: Event) => {
    const t = e.target;
    if (!(t instanceof HTMLElement)) return;
    if ((e as ToggleEvent).newState !== "open") return unhost(t);
    host(t);
    for (const [sheet, drag] of wired) {
      if (sheet !== t && !t.contains(sheet)) continue;
      waited(sheet);
      drag.reset();
    }
    scan(t);
  };
  // A press on one not wired yet: wired now, and the press is its first (a listener added to the sheet while the press
  // is on its way down to it, in the document's capture phase, hears that same press).
  const pressed = (e: Event) => {
    const t = e.target;
    if (t instanceof Element) {
      const sheet = t.closest<HTMLElement>(DELEGATED);
      if (sheet) wire(sheet);
    }
  };
  doc.addEventListener("toggle", toggled, true);
  doc.addEventListener("touchstart", pressed, { capture: true, passive: true });
  return () => {
    mo.disconnect();
    doc.removeEventListener("toggle", toggled, true);
    doc.removeEventListener("touchstart", pressed, { capture: true });
    for (const sheet of [...wired.keys()]) forget(sheet);
    for (const h of [...hosts.keys()]) unhost(h);
  };
}
