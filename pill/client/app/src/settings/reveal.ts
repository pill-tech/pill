// Brings a named line of the open settings into view: a find of Settings' search, or a row that leads to a section of
// another page.

import { createSignal } from "solid-js";
import { scrollWithin } from "../shell/scrollWithin";

/**
 * The line being looked for now, by its name; "" when none is. A page that holds it folded away opens what it is in,
 * since only a line that shows is found.
 */
const [revealing, setRevealing] = createSignal("", { ownedWrite: true });
export { revealing };
const over = (words: string) => void setRevealing((now) => (now === words ? "" : now));

/**
 * Brings a line of the open settings into view and marks it a moment, once it is drawn. It first waits a beat, so
 * the tab a search opened has replaced the one it was on, then looks for up to three seconds while the tab loads.
 * `or`: the line it lands on while its own is not drawn. `focus`: the line's control takes the keyboard too.
 */
export function reveal(words: string, root: string, opts: { or?: string; focus?: boolean } = {}): void {
  setRevealing(words);
  setTimeout(() => look(words, root, opts, 60), 50);
}

function look(words: string, root: string, opts: { or?: string; focus?: boolean }, tries: number): void {
  const q = words.toLowerCase();
  // Only a setting's own line that shows: never words a release's notes happen to share (Places, Updates), nor
  // anything folded away or hidden.
  const shownIn = (sel: string) => [...document.querySelectorAll<HTMLElement>(`${root} :is(${sel})`)].filter((e) => !e.closest(".pfn") && e.getClientRects().length > 0);
  const exact = (name: string) => shownIn("h1,h2,h3,b,label,legend,.ilb span,.rl-info b,button,dt,th,.tnm,.us-row-n,.u-row-n,.pjr-n>span").find((e) => (e.textContent ?? "").trim().toLowerCase() === name);
  const el = exact(q) ??
    shownIn("h2,h3,b,.ilb span,.tnm,.us-row-n,.u-row-n").find((e) => (e.textContent ?? "").toLowerCase().includes(q)) ??
    (opts.or ? exact(opts.or.toLowerCase()) : undefined);
  if (!el) {
    if (tries > 0) setTimeout(() => look(words, root, opts, tries - 1), 50);
    else over(words);
    return;
  }
  const line = (el.closest("li, tr, .fd, .pjr, section") as HTMLElement | null) ?? el;
  // Its own pane only: never the window's panel or the app's frame, which would slide the whole window.
  scrollWithin(line, { block: "center" });
  if (opts.focus) line.querySelector<HTMLElement>("select, [role=switch]")?.focus({ preventScroll: true });
  line.setAttribute("data-found", "");
  over(words);
  setTimeout(() => line.removeAttribute("data-found"), 1600);
}
