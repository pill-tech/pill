// What a file was opened over, on a phone or an iPad (Wave N9e): a still picture of that screen, made as it is left and kept
// while the file is up, so a file pulled away by a finger (`kit/pullAway.ts`) shows the thread it goes back to, and lands
// in its own card there. The screen itself is not drawn meanwhile. It is a picture as a slide's is (`frameStill`): only
// what the window showed, nothing in it loads, runs or takes a press. One at a time, let go with the file.

import { frameStill } from "../kit/motion";
import { plays } from "../kit/pieces";
import { reducedMotion } from "./spatialTransition";

type Still = ReturnType<typeof frameStill>;
let kept: { file: string; still: Still } | null = null;

/** Whether a finger can touch this screen at all (a laptop's too): only there is a file pulled away, and what it covers pictured. */
const finger = (): boolean => typeof matchMedia === "function" && matchMedia("(any-pointer: coarse)").matches;

/** The frame's own parts: its list, its rail, its panes, its dock. */
const PARTS = ":scope > :is(.sh, .rail, .col, .sft, .main:not([data-parked]), .th:not([data-parked]), .u-dock)";

/** The screen on show now, kept for the file about to open over it: all of the frame, an iPad's sidebar with it. */
export function keepBehind(file: string): void {
  kept = null;
  if (!plays("files") || reducedMotion() || !finger()) return;
  const app = document.querySelector<HTMLElement>(".app.r27");
  const parts = app ? [...app.querySelectorAll<HTMLElement>(PARTS)].filter((el) => el.getClientRects().length > 0) : [];
  if (!app || !parts.length) return;
  const seat = cardIn(app, file)?.getBoundingClientRect().top;
  const still = frameStill(app, parts);
  const settle = still.settle;
  // A box stands in for each part off the window, and does not hold what overlapped its neighbour: a few px out by the
  // card. Its list is put where the card was.
  still.settle = () => {
    settle();
    const card = cardIn(still.el, file);
    const list = card?.closest<HTMLElement>(".msgs");
    if (card && list && seat !== undefined) list.scrollTop += card.getBoundingClientRect().top - seat;
  };
  kept = { file, still };
}
/** What `file` was opened over, if it is still kept. */
export const behind = (file: string): Still | null => (kept?.file === file ? kept.still : null);
export function dropBehind(file: string): void {
  if (kept?.file === file) kept = null;
}
/** Where `file` stands in a picture of the screen it was opened from: beside its thread if it was, else its card. */
export const cardIn = (el: Element | null | undefined, file: string): Element | null => el?.querySelector("section.dlv[data-placement=panel]") ?? [...(el?.querySelectorAll(`[data-deliverable="${CSS.escape(file)}"]`) ?? [])].filter((c) => !c.closest("[data-parked]")).at(-1) ?? null;

/** What a card still shows while its file is read. */
const WAITING = ".dlv-skel, .dla-media-wait";
/** How long the picture may stand in for the screen, at most: past it that screen is shown as it is. */
const COVER_MS = 1400;

/**
 * Puts the picture of the screen gone back to over the frame, `file` landed in its card there, until that card is drawn
 * again with the file in it: the thread draws its cards anew, and the file just put down would go for half a second. The
 * page under it is live meanwhile, and the picture is gone at the first press, key or scroll.
 */
export function coverUntilDrawn(still: Still, frame: Element, file: string): void {
  const el = still.el;
  el.classList.remove("pull-under");
  el.classList.add("pull-cover");
  frame.append(el);
  still.settle();
  const until = performance.now() + COVER_MS;
  const acts = ["pointerdown", "wheel", "keydown", "touchmove"] as const;
  const end = () => {
    for (const a of acts) window.removeEventListener(a, end, true);
    el.remove();
  };
  for (const a of acts) window.addEventListener(a, end, { capture: true, passive: true });
  const drawn = (): boolean => {
    const app = document.querySelector(".app.r27:not(.pull-cover)");
    const card = app && !app.querySelector(":scope > .dlv-page") ? cardIn(app, file) : null;
    if (!card || card.querySelector(WAITING)) return false;
    return [...card.querySelectorAll("img")].every((i) => i.complete && i.naturalWidth > 0);
  };
  let seen = 0;
  const look = () => {
    if (!el.isConnected) return;
    seen = drawn() ? seen + 1 : 0;
    if (seen > 2 || performance.now() > until) return end();
    requestAnimationFrame(look);
  };
  requestAnimationFrame(look);
}

let landedAt = -Infinity;
/** A finger has just carried a file back to where it came from: nothing else shows it going there. */
export const landed = (): void => void (landedAt = performance.now());
export const justLanded = (): boolean => performance.now() - landedAt < 700;
