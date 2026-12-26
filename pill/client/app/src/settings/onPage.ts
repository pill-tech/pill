// The sections of the Settings page on show, as the list of areas draws them under its row (S5): each section's name in
// the page's own order, the one in view, and a press that brings one to the top of its pane. Read from what the page
// has drawn, so a page made of any of Settings' section parts (`LSection`, Models' `Sec`, a project's `Part`) is listed
// with nothing asked of it. A short page lists none: it is all in view already.

import { createEffect, createSignal, onCleanup } from "solid-js";
import type { Accessor } from "solid-js";
import { phone } from "../kit/frame";
import { scrollPane, scrollWithin } from "../shell/scrollWithin";

const PAGE = ".us-main :is(.us-page, .pjp)";
/** Each part's own name: never one kept for a screen reader alone. */
const HEADS = ".us-sec:not(.pdef) > .us-sec-h h2, .u-set-sec > h2, .pjs2 > h2:not(.sr)";
/** Fewer than this, or a page not much taller than its pane, needs no list. */
const LEAST = 4;
const TALLER = 1.25;
/** How far under the pane's top a section counts as the one being read, in pixels. */
const READING = 96;
/** While a press scrolls the pane, what was pressed stays the one marked. */
const SETTLE_MS = 700;

export interface PageSections {
  names: Accessor<readonly string[]>;
  at: Accessor<string>;
  show: (name: string) => void;
}

/**
 * What may be pinned over the pane's top: Appearance's preview; the theme builder's bar, and its preview where that is
 * over the colors and not beside them.
 */
const COVERS = [`${PAGE} > .u-bar`, `${PAGE} .ap-pin`, `${PAGE}:not([data-ap-wide]) .ap-build-pv`].join(", ");
/** How much of the pane's top is covered by what is pinned there, one under the other, in pixels. */
const pinned = (): number => [...document.querySelectorAll<HTMLElement>(COVERS)].reduce((sum, el) => sum + (getComputedStyle(el).position === "sticky" ? el.offsetHeight : 0), 0);

export function usePageSections(path: Accessor<string>): PageSections {
  const [names, setNames] = createSignal<readonly string[]>([], { ownedWrite: true });
  const [at, setAt] = createSignal("", { ownedWrite: true });
  let heads = new Map<string, HTMLElement>();
  let pane: HTMLElement | null = null;
  let held = 0;
  let frame = 0;
  const mark = () => {
    if (!pane || performance.now() < held) return;
    const top = pane.getBoundingClientRect().top + pinned() + READING;
    const end = pane.scrollTop + pane.clientHeight >= pane.scrollHeight - 2;
    let now = "";
    for (const [name, el] of heads) if (!now || end || el.getBoundingClientRect().top <= top) now = name;
    setAt(now);
  };
  const read = () => {
    const page = phone() ? null : document.querySelector<HTMLElement>(PAGE);
    heads = new Map();
    for (const h of page?.querySelectorAll<HTMLElement>(HEADS) ?? []) {
      const name = h.textContent?.trim() ?? "";
      if (name && !heads.has(name) && h.getClientRects().length) heads.set(name, h);
    }
    // Whatever scrolls the page (the app's own pane on the desktop); none while all of it is in view.
    const first = heads.values().next().value;
    const next = first ? scrollPane(first) : null;
    if (next !== pane) {
      pane?.removeEventListener("scroll", mark);
      pane = next;
      pane?.addEventListener("scroll", mark, { passive: true });
    }
    const list = pane && heads.size >= LEAST && pane.scrollHeight > pane.clientHeight * TALLER ? [...heads.keys()] : [];
    if (list.join("\n") !== names().join("\n")) setNames(list);
    mark();
  };
  const later = () => {
    cancelAnimationFrame(frame);
    frame = requestAnimationFrame(read);
  };
  const drawn = new MutationObserver(later);
  let on: string | null = null;
  createEffect(path, (now) => {
    held = 0;
    // The page before's are gone with it, before the next one is painted.
    if (now !== on) setNames([]);
    on = now;
    const main = document.querySelector(".us-main");
    drawn.disconnect();
    if (main) drawn.observe(main, { childList: true, subtree: true });
    later();
    // The page may be made after its row is pressed (its code still loading).
    const t = setTimeout(() => {
      const late = document.querySelector(".us-main");
      if (late && late !== main) drawn.observe(late, { childList: true, subtree: true });
      later();
    }, 400);
    return () => clearTimeout(t);
  });
  window.addEventListener("resize", later);
  onCleanup(() => {
    drawn.disconnect();
    pane?.removeEventListener("scroll", mark);
    window.removeEventListener("resize", later);
    cancelAnimationFrame(frame);
  });
  const show = (name: string) => {
    const h = heads.get(name);
    if (!h) return;
    held = performance.now() + SETTLE_MS;
    setAt(name);
    scrollWithin(h, { block: "start", margin: pinned() + 16 });
  };
  return { names, at, show };
}
