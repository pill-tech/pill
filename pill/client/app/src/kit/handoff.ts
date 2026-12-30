// One ask hands over to the next (Wave N9e; made instant 30 Dec 2026), in Focus and in a Quick review. The next ask is
// there, whole, readable and taking keys, on the first frame after the press: nothing of it is held back, faded in or
// waited for, and nothing is copied from the one that goes. What was done to the one that left is still felt, in where the
// next comes to rest from, a few pixels and a sixth of a second:
//
//   answered   from below: the one before went up, it is sent
//   dismissed  from below, less: it was let go
//   snoozed    from the end of the line, where the one before went for later
//   undone     from above: the one taken back comes down again
//   stepped    from the side it was on
//
// What both have stays still: the row of Back and the counter, and the answer bar, which is under the hand and takes the
// next press where it stands.
//
// It keeps the rules of kit/motion.ts: compositor properties alone (a place, never an opacity: words are read at once),
// `fill: "none"`, and nothing with less motion asked.

import { reducedMotion } from "../shell/spatialTransition";
import { handled } from "./motion";
import { plays } from "./pieces";

/** What was done to the ask that leaves, or how the next was gone to. */
export type Verb = "answered" | "dismissed" | "snoozed" | "undone" | "next" | "previous";

export const HANDOFF_ID = "n9e";
/** How long the next ask takes to come to rest: it is read and answered meanwhile. */
export const IN_MS = 160;
/** How long the next ask is waited for: past it, it is simply there. */
export const WAIT_MS = 700;
const COMES = "cubic-bezier(0.16, 1, 0.3, 1)";

export interface Path {
  x: number;
  y: number;
}

/** Where the next ask comes to rest from, by what was done. Right to left, sideways turns round. */
export function comesFrom(verb: Verb, rtl = false, sideways = false): Path {
  const end = rtl ? -1 : 1;
  switch (verb) {
    case "answered":
      return { x: 0, y: 10 };
    case "dismissed":
      return { x: 0, y: 6 };
    case "snoozed":
      return { x: -10 * end, y: 0 };
    case "undone":
      return { x: 0, y: -10 };
    case "next":
      return sideways ? { x: 10 * end, y: 0 } : { x: 0, y: 8 };
    case "previous":
      return sideways ? { x: -10 * end, y: 0 } : { x: 0, y: -8 };
  }
}

/** What comes in: its place alone, never its opacity, so it is read from the first frame. */
export const inFrames = (from: Path): Keyframe[] => [{ translate: `${from.x}px ${from.y}px` }, { translate: "0px 0px" }];

// ------------------------------------------------------------------------------------------------ the page

interface Left {
  verb: Verb;
  at: number;
  sideways: boolean;
}
let left: Left | null = null;

const now = (): number => performance.now();
/** Read off the page's own mark, never the drawn style: that would have the page styled in the press. */
const isRtl = (): boolean => document.documentElement.dir === "rtl";

function run(el: Element | null | undefined, frames: Keyframe[], ms: number): void {
  if (!el || typeof el.animate !== "function") return;
  try {
    el.animate(frames, { duration: ms, easing: COMES, id: HANDOFF_ID, fill: "none" });
  } catch {
    // An engine that refuses the frames: it is simply there.
  }
}

/** The ask drawn in `root` is left now, and by what: called just before the address changes. Reads and copies nothing of it. */
export function handOff(root: HTMLElement | null | undefined, verb: Verb, opts: { sideways?: boolean } = {}): void {
  left = null;
  if (!root?.isConnected || !plays("handoff") || document.visibilityState !== "visible") return;
  left = { verb, at: now(), sideways: !!opts.sideways };
}

/** Whether an ask was handed over just now, and to be taken by the screen that comes. */
export const handingOver = (): Verb | null => (left && now() - left.at < WAIT_MS ? left.verb : null);

/**
 * Runs what the next ask's first frame can do without (a pinned file's own view, say) once that frame has been painted;
 * now, when none is being handed over. The way to call it off.
 */
export function afterHandOver(run: () => void): () => void {
  if (!handingOver() || typeof requestAnimationFrame !== "function") return run(), () => {};
  let frame = requestAnimationFrame(() => (frame = requestAnimationFrame(run)));
  return () => cancelAnimationFrame(frame);
}

/**
 * The next ask is drawn in `root` (or the list, after the last) and comes to rest. Called before it is painted once. False
 * when nothing was handed over: it is simply there.
 */
export function arriveFrom(root: HTMLElement | null | undefined): boolean {
  const l = left;
  left = null;
  if (!l || !root?.isConnected || now() - l.at > WAIT_MS) return false;
  // Said on it before it is painted: no arrival of its own plays over it (design/polish.css).
  root.dataset.handed = "";
  if (!handled(4000) || reducedMotion()) return true;
  const article = root.querySelector<HTMLElement>(":scope > .akv-a");
  if (!article) return true;
  const frames = inFrames(comesFrom(l.verb, isRtl(), l.sideways));
  for (const el of article.querySelectorAll(":scope > :is(.akv-h, .akv-b)")) run(el, frames, IN_MS);
  return true;
}
