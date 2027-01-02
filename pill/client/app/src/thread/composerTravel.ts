// The composer of New thread, once its first message is sent, goes from the middle of the pane to the thread's foot
// (an iPad, a desktop): the thread's own composer, drawn in the same commit, starts where that one stood and moves home,
// `transform` alone. Primed first: it is drawn at its start, that frame reaches the screen, and only then does it move,
// so none of the way is spent while the thread is still being built.
//
// With the keys or their bar up, or going meanwhile, it travels all the same: their own slide is on `translate`
// (shell/viewport.ts), so the two add up and neither takes the other's place. Never on a phone, whose two composers stand
// in the same place. With less motion it is at its foot at once.

import { reducedMotion } from "../shell/spatialTransition";
import { TRAVEL_ID } from "../shell/viewport";

/** How long the composer takes to its foot (ms), on the curve of a pushed screen. */
export const TRAVEL_MS = 280;
const EASE_NAV = "cubic-bezier(0.32, 0.72, 0, 1)";
/** Closer than this to its foot already, it does not move (px). */
const LEAST_PX = 8;
/** Where a composer stood is only read by the thread it was left for, drawn in the same beat. */
const KEPT_MS = 1_000;

let left: { thread: string; foot: number; at: number } | null = null;

const boxOf = (cmp: Element | null | undefined): Element | null => cmp?.querySelector(":scope > .comp") ?? cmp ?? null;

/** New thread's composer, as the screen goes to the `thread` it just started: where its box ended. */
export function composerLeft(cmp: Element | null | undefined, thread: string, now = performance.now()): void {
  const box = boxOf(cmp);
  left = box ? { thread, foot: box.getBoundingClientRect().bottom, at: now } : null;
}

/** How far over its foot a composer just drawn starts (negative: up), 0 for one that stays. Pure. */
export function travelFrom(was: { thread: string; foot: number; at: number } | null, thread: string, foot: number, now: number, held: boolean): number {
  if (!was || was.thread !== thread || held || now - was.at > KEPT_MS) return 0;
  const dy = Math.round(was.foot - foot);
  return Math.abs(dy) < LEAST_PX ? 0 : dy;
}

/**
 * The composer of `thread`, just drawn at its foot: put where New thread's stood, and moved home once that is on screen.
 * `phone`: the phone's layout. Returns its undo, for a composer that goes meanwhile.
 */
export function composerTravels(cmp: HTMLElement | null | undefined, thread: string, phone: boolean): () => void {
  const was = left;
  if (!cmp || was?.thread !== thread) return () => {};
  left = null;
  const held = phone || reducedMotion() || typeof cmp.animate !== "function";
  // (Read only when it may move: a phone's Send lays nothing out for this.)
  const dy = held ? 0 : travelFrom(was, thread, boxOf(cmp)!.getBoundingClientRect().bottom, performance.now(), held);
  if (!dy) return () => {};
  const rest = () => {
    cmp.style.removeProperty("z-index");
    cmp.style.removeProperty("transform");
    cmp.style.removeProperty("will-change");
  };
  let anim: Animation | null = null;
  cmp.style.transform = `translateY(${dy}px)`;
  cmp.style.willChange = "transform";
  // Over the Desk's fade (`.th>.desk::before`, on layer 1), which it crosses on its way.
  cmp.style.zIndex = "2";
  // The second frame after this one: the first runs before the primed frame is painted.
  let frame = requestAnimationFrame(() => {
    frame = requestAnimationFrame(() => {
      frame = 0;
      cmp.style.removeProperty("transform");
      const easing = getComputedStyle(document.documentElement).getPropertyValue("--u-ease-nav").trim() || EASE_NAV;
      anim = cmp.animate([{ transform: `translateY(${dy}px)` }, { transform: "translateY(0)" }], { duration: TRAVEL_MS, easing, id: TRAVEL_ID, fill: "none" });
      anim.onfinish = anim.oncancel = rest;
    });
  });
  return () => {
    if (frame) cancelAnimationFrame(frame);
    anim?.cancel();
    rest();
  };
}
