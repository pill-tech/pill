// The sidebar keeps where it was scrolled. On a phone the drawer (the rail and the column) is taken out of the page
// (`display: none`) while a screen is open, and the browser forgets an element's scroll when it is not laid out: Back
// would bring the drawer back at its top. Where each was scrolled is kept while it is on screen, per project for the
// column, and put back as it shows again (the drawer, or an edge swipe's peek at it: `shell/swipeBack.ts` `onPeek`), or
// as another project's column takes its place.
//
// A put-back place is held for a while against a list still coming in (`holdScroll`), told by the scroller's own size
// changing, never by reading its layout every frame: a swipe back draws the list under a moving pane, where one forced
// layout a frame is a dropped one. A list only peeked at is never kept as the place it was left (`capture`).

import { createEffect, onCleanup } from "solid-js";
import { peeking } from "./swipePeek";

/** Where a scroller was: its scrollTop and scrollLeft. */
export interface ScrollPos {
  top: number;
  left: number;
}

/** What a scroller said of itself when it was read. */
export interface ScrollSeen extends ScrollPos {
  /** Its box: both 0 while it is not laid out (`display: none`), when what it says of its scroll is not to be kept. */
  width: number;
  height: number;
}

/**
 * How long a put-back position is held against a list still coming in (layout, windowing, the worker's answer).
 * Positions are kept in pixels: across the phone breakpoint (600px) rows change height, so the same offset lands on
 * other rows. Only the drawer is ever hidden and shown again at phone width, where the offset is the drawer's own.
 */
export const RESTORE_FOR_MS = 1000;

/** The positions a scroller was left at, by key (a project, or `""` for Home). Pure: no page. */
export class ScrollMemory {
  private readonly saved = new Map<string, ScrollPos>();

  /** Keeps where it is, unless it is not laid out: a hidden scroller says 0, and that is not where it was left. */
  save(key: string, seen: ScrollSeen): boolean {
    if (seen.width <= 0 && seen.height <= 0) return false;
    this.saved.set(key, { top: seen.top, left: seen.left });
    return true;
  }

  /** Where it was left, if it was. */
  get(key: string): ScrollPos | undefined {
    return this.saved.get(key);
  }

  /** Where to put it back for `key`: where it was left, or the top for a key never seen. */
  target(key: string): ScrollPos {
    return this.saved.get(key) ?? { top: 0, left: 0 };
  }
}

/** What the scroller's showing was, and is now. */
export interface Showing {
  visible: boolean;
  key: string;
}

/**
 * Whether the scroller is to be put back: as it shows again, or when another key's content takes its place while it
 * shows. A screen changing within the same key (a thread, a discussion picked) leaves it alone.
 */
export function shouldRestore(prev: Showing | null, next: Showing): boolean {
  if (!next.visible || !prev) return false;
  return !prev.visible || prev.key !== next.key;
}

/** Within a pixel: the browser rounds a scroll to device pixels. */
export function reached(at: ScrollPos, want: ScrollPos): boolean {
  return Math.abs(at.top - want.top) <= 1 && Math.abs(at.left - want.left) <= 1;
}

/** The user's own hand on the scroller: a put-back in progress gives way to it. */
const HANDS = ["touchstart", "wheel", "pointerdown", "keydown"] as const;
/** About to leave (a row picked): where it is now is kept first, before the screen it opens can hide it. */
export const LEAVING = ["pointerdown", "click", "keydown"] as const;

/** What a scroller says of itself now. */
export const seenOf = (e: Element): ScrollSeen => ({ top: e.scrollTop, left: e.scrollLeft, width: e.clientWidth, height: e.clientHeight });

/** Its box and what it holds: whether a move of its scroll came with a change of size. */
const sizeOf = (e: Element): string => `${e.clientWidth} ${e.clientHeight} ${e.scrollWidth} ${e.scrollHeight}`;

/** How a hold ends: its time ran out, a hand took over, or something moved the scroller on purpose (`HoldRules`). */
export type HoldEnd = "time" | "hand" | "moved";

export interface HoldRules {
  /** Whose hands end it: the scroller's own (left out), or the whole window's. */
  hands?: EventTarget;
  /** Whether it goes on past its time (a swipe's peek is up). */
  stays?: () => boolean;
  /** Whether a scroll that no hand made, and no change of size explains, was meant: it then lets go. Left out: always. */
  meant?: () => boolean;
  /** Runs each time it is put back, in the same turn, before that frame is painted: may move it on (a row brought into view). */
  after?: () => void;
}

/**
 * Puts `e` back at `want` now, and holds it there for `RESTORE_FOR_MS` against what is still coming in: put back again
 * whenever its box or what it holds changes size (`ResizeObserver`, which reports after layout and before the frame is
 * painted, so a drift is never seen; its first report is also the frame a scroller told of too early is laid out), and
 * never read in between. The browser's own scroll anchoring is off meanwhile: rows coming in above would have it move
 * the list by their height. A list still too short clamps; it is put right as it grows. Ends once: `done` says how. The
 * returned function ends it early, saying nothing.
 */
export function holdScroll(e: HTMLElement, want: ScrollPos, done: (how: HoldEnd) => void, rules: HoldRules = {}): () => void {
  const hands = rules.hands ?? e;
  const anchored = e.style.getPropertyValue("overflow-anchor");
  let over = false;
  let size = "";
  let wrote = want;
  const put = () => {
    if (over) return;
    if (e.scrollTop !== want.top) e.scrollTop = want.top;
    if (e.scrollLeft !== want.left) e.scrollLeft = want.left;
    rules.after?.();
    // Where it could be put (a short list clamps it), and how big it was then: what its next scroll is weighed against.
    wrote = { top: e.scrollTop, left: e.scrollLeft };
    size = sizeOf(e);
  };
  const stop = () => {
    if (over) return;
    over = true;
    clearTimeout(timer);
    ro?.disconnect();
    mo?.disconnect();
    if (anchored) e.style.setProperty("overflow-anchor", anchored);
    else e.style.removeProperty("overflow-anchor");
    e.removeEventListener("scroll", onScroll);
    for (const t of HANDS) hands.removeEventListener(t, onHand, { capture: true });
  };
  const end = (how: HoldEnd) => {
    if (over) return;
    stop();
    done(how);
  };
  const onHand = () => end("hand");
  const onScroll = () => {
    if (over || reached({ top: e.scrollTop, left: e.scrollLeft }, wrote)) return;
    // Moved by what came in or went (rows drawn, a fold): put back. Else somebody scrolled it (Home in the dock, a row
    // brought into view).
    if (sizeOf(e) !== size || rules.meant?.() === false) put();
    else end("moved");
  };
  const onTime = () => {
    if (rules.stays?.()) {
      timer = setTimeout(onTime, RESTORE_FOR_MS);
      return;
    }
    put();
    end("time");
  };
  let timer = setTimeout(onTime, RESTORE_FOR_MS);
  const ro = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(put);
  const watched = new Set<Element>();
  const watch = () => {
    for (const c of [e, ...Array.from(e.children)]) {
      if (watched.has(c)) continue;
      watched.add(c);
      ro?.observe(c);
    }
  };
  const mo = typeof MutationObserver === "undefined" ? null : new MutationObserver(watch);
  mo?.observe(e, { childList: true });
  e.addEventListener("scroll", onScroll, { passive: true });
  for (const t of HANDS) hands.addEventListener(t, onHand, { capture: true, passive: true });
  e.style.setProperty("overflow-anchor", "none");
  put();
  watch();
  return stop;
}

/**
 * Keeps a sidebar scroller's place across being hidden and shown (a phone's drawer) and across keys (each project's
 * column). `visible`: on screen (not `display: none`). `key`: whose content it holds. Returns its `ref`.
 */
export function keepScroll(visible: () => boolean, key: () => string = () => ""): (el: HTMLElement) => void {
  const memory = new ScrollMemory();
  let el: HTMLElement | undefined;
  let showing: Showing | null = null;
  /** A put-back under way: ends it. */
  let letGo: (() => void) | null = null;
  /** How it stood when last worked out: on screen or not, only peeked at or not, and whose content it holds. */
  let stood: string | null = null;
  let glimpsed = false;

  const keep = () => {
    if (el && !letGo && showing?.visible) memory.save(showing.key, seenOf(el));
  };
  const capture = () => {
    // Under a swipe's pane it is only peeked at: nobody scrolled it there, so where it was left stands.
    if (!peeking()) keep();
  };
  const stop = () => {
    letGo?.();
    letGo = null;
  };
  const restore = (key: string) => {
    if (!el) return;
    stop();
    // At once, in the same turn the drawer came back: no frame drawn at the top. Its scroll events are not kept
    // meanwhile (`capture`). Held on for as long as a swipe's peek is up, then for its own time once landed.
    letGo = holdScroll(
      el,
      memory.target(key),
      (how) => {
        letGo = null;
        // Where it is now is where it was left, so a clamp later does not stand for it. A hand's own scroll says its own.
        if (how !== "hand") capture();
      },
      { stays: peeking },
    );
  };

  createEffect(
    () => {
      const peeked = peeking();
      const now = `${visible() ? 1 : 0}\u0000${key()}`;
      // About to be hidden, slid over or given another's content: where it is now is kept first, while the page still
      // stands as it was. Its scroll event comes only with the next frame drawn, which a screen opened by no press in
      // the list (a notification tapped, a link, a shortcut) may not wait for, and a hidden scroller says 0.
      if (stood !== null && !glimpsed && (now !== stood || peeked)) keep();
      stood = now;
      glimpsed = peeked;
      return now;
    },
    (v) => {
      const next: Showing = { visible: v.startsWith("1"), key: v.slice(2) };
      const prev = showing;
      showing = next;
      if (!next.visible) stop();
      else if (shouldRestore(prev, next)) restore(next.key);
    },
  );

  // A press during a put-back that is not a scroll (a row tapped): the put-back gives way first, so the place kept
  // before the screen it opens hides the drawer is where the drawer is now.
  const onLeave = () => {
    stop();
    capture();
  };
  onCleanup(() => {
    stop();
    if (!el) return;
    el.removeEventListener("scroll", capture);
    for (const t of LEAVING) el.removeEventListener(t, onLeave, { capture: true });
  });

  return (e: HTMLElement) => {
    el = e;
    e.addEventListener("scroll", capture, { passive: true });
    for (const t of LEAVING) e.addEventListener(t, onLeave, { capture: true, passive: true });
  };
}
