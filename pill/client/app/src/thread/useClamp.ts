// A box held at a few lines until opened (a question between sessions, its answer, a second opinion's question and
// answer): whether it holds more than it shows, and opening it when a keyboard reaches a control it cuts off.

import { createEffect, createSignal, onCleanup } from "solid-js";
import { noteLayoutRead } from "./follow";

/**
 * How many lines a cut must hide more than to be worth its fade and its toggle. That many or fewer, the toggle takes
 * about the room the words would, so the box is drawn whole (`data-whole`). Every box cut by this hook needs its own CSS
 * rule for `data-whole` that lifts its cut (discussions.css, inline-composer.css): without one its last lines are out of
 * reach.
 */
const WORTH_LINES = 3;

/** One line of a box's own words (px): its computed line height, or about it where that is `normal`. */
export function lineOf(style: { lineHeight: string; fontSize: string }): number {
  return parseFloat(style.lineHeight) || (parseFloat(style.fontSize) || 16) * 1.25;
}

/** Whether what a cut hides (`over`, px) is three lines or fewer of `line` px: too little to cut. A pixel for rounding. */
export const tooFewToCut = (over: number, line: number): boolean => over > 1 && over <= WORTH_LINES * line + 1;

/** Where a cut box's fade begins, as a share of its height: peer-consult.css's mask, `#000 70%` then transparent. */
const FADE_FROM = 0.7;

/** Whether a focus is the keyboard's (`:focus-visible`); an engine that cannot say is taken as a keyboard's. */
function keyboardFocus(el: Element): boolean {
  try {
    return el.matches(":focus-visible");
  } catch {
    return true;
  }
}

/**
 * Whether a clamped box holds more than it shows: measured as drawn, again when it or what is in it changes size, and
 * again when its words are drawn anew (the markdown renderer arriving after the plain words, an id made a chip once it
 * resolves), which may leave a clamped box's own size as it was. `open` keeps the answer once known while the box is
 * opened (unclamped, it no longer overflows), and it is measured again once closed. `reveal` opens it: called when focus
 * lands on something in the box that its clamp cuts off (a Tab onto a chip, a link or a Run below the sixth line), so a
 * keyboard never stands on a control no one can see.
 */
export function useClamp(open: () => boolean, reveal?: () => void) {
  const [long, setLong] = createSignal(false, { ownedWrite: true });
  let el: HTMLElement | undefined;
  let asked = 0;
  // How tall the words are: the blocks in the box, to the last one's end, when there are any (the reply renderer's);
  // never the box's scroll height then, which a chip's finger-sized tap area (positioned past its line) would add to.
  // Plain words alone: their own lines' extent (a clipped box is no scroller, so its scroll height is not theirs).
  const height = (box: HTMLElement) => {
    const top = box.getBoundingClientRect().top;
    if (!box.children.length) {
      if (typeof document === "undefined" || !box.firstChild) return box.scrollHeight;
      const r = document.createRange();
      r.selectNodeContents(box);
      return r.getBoundingClientRect().bottom - top + box.scrollTop;
    }
    let end = 0;
    for (const k of box.children) end = Math.max(end, k.getBoundingClientRect().bottom - top);
    // Measured from the box's own top, not where it is scrolled to: a clamped box scrolled (a find in the page, a focus
    // inside it, where overflow: clip is not known) would otherwise read short and lose its fade and toggle.
    return end + box.scrollTop;
  };
  const measure = () => {
    asked = 0;
    if (!el || !el.isConnected || open()) return;
    // Measured clamped: a box drawn whole for its few lines more is asked again as the clamp would have it.
    el.removeAttribute("data-whole");
    const over = height(el) - el.clientHeight;
    const few = tooFewToCut(over, lineOf(getComputedStyle(el)));
    // That read laid the thread out with this box, and any beside it not measured yet, at its shortest.
    noteLayoutRead(el);
    if (few) el.setAttribute("data-whole", "");
    setLong(over > 1 && !few);
  };
  // One measure a frame, however many changes came in it.
  const soon = () => {
    if (asked) return;
    asked = typeof requestAnimationFrame === "function" ? requestAnimationFrame(measure) : (queueMicrotask(measure), 1);
  };
  const ro = typeof ResizeObserver === "function" ? new ResizeObserver(soon) : null;
  // The box and the blocks in it: a block growing inside a box held at six lines leaves the box's own size alone.
  const watchKids = () => {
    if (!el || !ro) return;
    for (const k of el.children) ro.observe(k);
  };
  const mo =
    typeof MutationObserver === "function"
      ? new MutationObserver(() => {
          watchKids();
          soon();
        })
      : null;
  // Focus inside a clamped box on something it cuts off, or a box an older engine (overflow: hidden, no clip) has already
  // scrolled: opened, so the focus is seen. Cut off is any of it past the box's bottom edge, or, once the box is faded
  // where it is cut (data-long), a keyboard's focus anywhere in the fade (the mask's last 30%), where it can hardly be read.
  const onFocusIn = (e: FocusEvent) => {
    if (!reveal || !el || open() || !(e.target instanceof Element) || e.target === el) return;
    const box = el.getBoundingClientRect();
    // The fade counts only for a keyboard's focus (focus-visible): a pointer pressing a control it can see there means
    // that control, never the card opening under it. Past the bottom edge, any focus is on something unseen.
    const fade = el.hasAttribute("data-long") && keyboardFocus(e.target);
    const edge = fade ? box.top + box.height * FADE_FROM : box.bottom + 0.5;
    const cut = el.scrollTop > 0 || e.target.getBoundingClientRect().bottom > edge;
    if (!cut) return;
    // Back at its top before it opens: an opened box has nothing to scroll, and nothing is left hidden above.
    el.scrollTop = 0;
    reveal();
  };
  // Closed again: measured again, so words that shrank or widened to fit while open lose their fade and toggle.
  createEffect(
    () => open(),
    (isOpen) => void (!isOpen && soon()),
  );
  const unwatch = () => {
    ro?.disconnect();
    mo?.disconnect();
    el?.removeEventListener("focusin", onFocusIn);
  };
  onCleanup(() => {
    unwatch();
    if (asked && typeof cancelAnimationFrame === "function") cancelAnimationFrame(asked);
  });
  const ref = (e: HTMLElement) => {
    if (el) unwatch();
    el = e;
    ro?.observe(e);
    watchKids();
    mo?.observe(e, { childList: true, subtree: true, characterData: true });
    e.addEventListener("focusin", onFocusIn);
    queueMicrotask(measure);
  };
  return { ref, long };
}
