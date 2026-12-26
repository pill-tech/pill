// A sideways strip with fades at its ends (the provenance strip's 40px, `legibility.css`; an ask's read-back, its
// `scroll-padding-inline`, `asks-focus.css`): a chip the keys reach is scrolled clear of them. Chrome's own focus scroll
// stops at the strip's edge (it brings a half-seen chip just into the box, `scroll-padding-inline` or not), so a chip
// reached by Tab could still sit under a fade. Pure DOM, like `moreEnds`: it registers no cleanup of its own, and the
// one watch (`focusClear`) hands back what lets it go.

import { lessMotion } from "../appearance/motion";

/** How wide each end's fade is, as `legibility.css` draws it. */
export const FADE_PX = 40;

/** Whether a chip's box runs under a fade at either end of its strip's. */
const faded = (s: DOMRect, r: DOMRect, fade: number) => r.left < s.left + fade || r.right > s.right - fade;

/**
 * How far to scroll a strip (added to its `scrollLeft`) so `el` stands clear of the fades at either end, in either
 * direction of writing (Chrome's `scrollLeft` runs the same physical way right to left, 0 down to negative, so a
 * physical shift is the same shift either way). A chip too wide to clear both is set clear at its start (its name's
 * first words, right to left its right): its end runs on under the far fade. Held to the strip's run, so it never asks
 * past an end (there is no fade there to clear). 0 when it is clear already.
 */
export function clearShift(strip: HTMLElement, el: Element, fade = FADE_PX): number {
  const s = strip.getBoundingClientRect();
  const r = el.getBoundingClientRect();
  if (!faded(s, r, fade)) return 0;
  const rtl = typeof strip.matches === "function" && strip.matches(":is([dir=rtl],[dir=rtl] *)");
  const lo = s.left + fade;
  const hi = s.right - fade;
  let dx = 0;
  if (r.width > hi - lo) dx = rtl ? r.right - hi : r.left - lo;
  else if (r.left < lo) dx = r.left - lo;
  else dx = r.right - hi;
  // The strip's run: 0..run left to right, -run..0 right to left.
  const run = Math.max(0, strip.scrollWidth - strip.clientWidth);
  const [min, max] = rtl ? [-run, 0] : [0, run];
  const to = Math.min(max, Math.max(min, strip.scrollLeft + dx));
  const shift = to - strip.scrollLeft;
  return Math.abs(shift) < 0.5 ? 0 : shift;
}

/** How far to scroll a strip so `el` stands in its middle. The strip's own ends stop it short of there. */
export function centreShift(strip: HTMLElement, el: Element): number {
  const s = strip.getBoundingClientRect();
  const r = el.getBoundingClientRect();
  return r.left + r.width / 2 - (s.left + s.width / 2);
}

/** How a strip scrolls where the member asked for less motion, or did not. `instant` whatever a sheet's `scroll-behavior` says. */
export const stripMotion = (): ScrollBehavior => (lessMotion() ? "instant" : "smooth");

/** Whether the keys put the focus on `el`: a pointer's or a finger's moves no strip, so a press lands on the chip it began on. */
export function keyed(el: Element): boolean {
  try {
    return el.matches(":focus-visible");
  } catch {
    return true;
  }
}

export interface Clearing {
  /** How wide the strip's fades are. */
  fade?: number;
  /** Where a chip under one goes: just clear of it (left out), or the strip's middle, its neighbours in reach. */
  to?: "nearest" | "centre";
  behavior?: ScrollBehavior;
}

/** Scrolls a strip so `el` stands clear of its fades; one that is clear already moves nothing. The strip alone scrolls, never the page. */
export function bringClear(strip: HTMLElement, el: Element, { fade = FADE_PX, to = "nearest", behavior = stripMotion() }: Clearing = {}): void {
  if (!faded(strip.getBoundingClientRect(), el.getBoundingClientRect(), fade)) return;
  const left = to === "centre" ? centreShift(strip, el) : clearShift(strip, el, fade);
  if (left) strip.scrollBy({ left, behavior });
}

/**
 * Scrolls a chip the keys reach (`:focus-visible`) clear of the strip's fades, once the browser's own focus scroll has
 * run (a frame after focus): smoothly, or at once under `prefers-reduced-motion`. A chip a pointer or a finger focused
 * is left where it is: the strip never moves under a press. Returns what stops the watching.
 */
export function focusClear(strip: HTMLElement, fade = FADE_PX): () => void {
  let frame: number | null = null;
  const raf = typeof requestAnimationFrame === "function" ? requestAnimationFrame : (fn: () => void) => (fn(), null);
  const onFocus = (e: Event) => {
    const el = e.target as Element | null;
    if (!el || el === strip || !keyed(el)) return;
    if (frame !== null && typeof cancelAnimationFrame === "function") cancelAnimationFrame(frame);
    frame = raf(() => {
      frame = null;
      if (typeof document !== "undefined" && document.activeElement !== el) return;
      bringClear(strip, el, { fade });
    }) as number | null;
  };
  strip.addEventListener("focusin", onFocus);
  return () => {
    strip.removeEventListener("focusin", onFocus);
    if (frame !== null && typeof cancelAnimationFrame === "function") cancelAnimationFrame(frame);
    frame = null;
  };
}
