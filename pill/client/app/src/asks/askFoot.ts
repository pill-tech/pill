// The foot of the ask on screen, for the toast an answer leaves there (kit/toastFoot.ts): its answer bar, and the room the
// bar makes at its own top while the toast stands in it (`data-said`, ask-view.css). Read only while such a toast is up.
//
// A desktop's and an iPad's bar is docked at the pane's foot whatever the ask's length. A phone's ends the ask: it holds
// the toast while it is in view, kept at the foot for as long (it makes room upward, so its buttons never move), and a
// longer ask's, still below the fold, leaves it to a pill over the page.
//
// It comes with the two pages such a toast stands on, an ask's and a notice's, and so does the sheet the line is drawn by:
// with neither on screen there is no foot to stand at, and the app's first screen waits on none of it (boot-budget.test.mjs).

import "../kit/toast-foot.css";
import { setToastFoot } from "../kit/toastFoot";
import type { FootHost, FootPage } from "../kit/toastFoot";
import { FOOT_GAP, footPlace, lineRanks } from "../kit/toastFootPlace";

/** The ask, or the notice, on screen: never one kept or made ready out of sight. */
const PANE = ".main.akv:is([data-ask],[data-notice]):not([data-parked])";
/** A pinned file over the window: the ask's own bar is under it. */
const OVER = ".akp-file:is([data-placement=compare],[data-placement=fullpage])";
/** The column of an ask's words and of its bar's controls (ask-view.css), its sides, and the bar's room over its rows. */
const MEASURE = 752;
const SIDE = 16;
const LEAD = 10;
/** A line's own height, which the bar's room is with nothing said (`--akb-said`'s fallback, ask-view.css). */
const LINE = 32;
/** The bar's room given back: the line's fade it waits for, its own ease (ask-view.css), and a moment. */
const EASE_MS = 420;

const pane = (): HTMLElement | null => document.querySelector<HTMLElement>(PANE);
const barOf = (p: HTMLElement): HTMLElement | null => p.querySelector<HTMLElement>(":scope>.akv-a>:is(.akb,.akn-foot)");

/** The bar last read, and the one with room in it now, and how much. */
let bar: HTMLElement | null = null;
let held: { el: HTMLElement; px: number; guess?: boolean } | null = null;
/** What a line took last (its own height, and the gap), and the bar that was made ready for one. */
let last = LINE + FOOT_GAP;
let tried: HTMLElement | null = null;
/** The bar giving its room back, and when that is as if it had never been. */
let easing: { el: HTMLElement; done: ReturnType<typeof setTimeout> } | null = null;

function clear(el: HTMLElement): void {
  delete el.dataset.said;
  el.style.removeProperty("--akb-said");
}

function read(): FootPage | null {
  const p = pane();
  const el = p && barOf(p);
  bar = null;
  watch(p, el);
  if (!p) return null;
  const over = p.querySelector<HTMLElement>(OVER);
  const on = over ?? p;
  const at = on.getBoundingClientRect();
  if (at.width <= 0 || at.height <= 0) return null;
  // Inside its scrollbar, at the end or (right to left) the start: the line's ends are the words' and the bar's own.
  const box = { left: at.left + on.clientLeft, top: at.top, right: at.right - (on.offsetWidth - on.clientWidth - on.clientLeft), bottom: at.bottom };
  const page = { pane: box, measure: MEASURE, side: SIDE, lead: LEAD };
  const boxes = (root: HTMLElement, sel: string) => [...root.querySelectorAll<HTMLElement>(sel)].map((e) => e.getBoundingClientRect()).filter((r) => r.width > 0 && r.height > 0);
  if (over) return { ...page, bar: null, had: 0, holds: false, clear: boxes(over, ".dlv-foot,.dlv-decide,.dlv-bottom") };
  // Still giving back the last line's room: that is over now, so the bar is measured with none in it.
  if (el?.dataset.said === "out") clear(el);
  let r = el?.getBoundingClientRect();
  // None, or one with nothing in it yet (a pinned file's answers are drawn once the file is there).
  if (!el || !r || r.height <= 0) return { ...page, bar: null, had: 0, holds: false, clear: boxes(p, ":is(.btn,.u-btn).pri,.um-secret-bar") };
  bar = el;
  let had = held?.el === el ? held.px : 0;
  // Where the bar ends in the page's own flow, with no room made in it: at the pane's foot, or (a long ask's, on a phone)
  // below it.
  const phone = document.documentElement.dataset.uAt === "phone";
  const end = phone ? el.parentElement!.getBoundingClientRect().bottom + SIDE - had : r.bottom;
  const holds = end <= at.bottom + 2;
  // The ask has grown past the pane (its pinned file drawn), or been scrolled: the bar goes with its end at once, its
  // buttons where they are with no room made, never kept at the foot while the room eases away.
  if (!holds && had) {
    clear(el);
    held = null;
    had = 0;
    r = el.getBoundingClientRect();
  }
  return { ...page, bar: r, had, holds, clear: [] };
}

function make(el: HTMLElement, px: number, guess: boolean): void {
  if (held && held.el !== el) clear(held.el);
  held = { el, px, guess };
  // Written only for a taller one: everything in the bar inherits it, and would be styled again for a height it has.
  if (px - FOOT_GAP === LINE) el.style.removeProperty("--akb-said");
  else el.style.setProperty("--akb-said", `${px - FOOT_GAP}px`);
  el.dataset.said = "";
}

function ready(): void {
  const p = pane();
  const el = p && barOf(p);
  // One with nothing in it yet is no bar to stand in (`read`).
  if (!el?.firstElementChild || el === tried) return;
  tried = el;
  if (held?.el !== el) make(el, last, true);
}

function room(px: number): void {
  if (px > 0 && bar) {
    last = px;
    if (held?.el === bar && held.px === px) held.guess = false;
    else make(bar, px, false);
    return;
  }
  const was = held?.el;
  const unseen = held?.guess;
  held = null;
  if (!was) return;
  // Made ready in this frame and not wanted after all: never drawn, so nothing to ease.
  if (unseen) return clear(was);
  // Eased back, then as if it had never been.
  was.dataset.said = "out";
  if (easing) clearTimeout(easing.done);
  if (easing && easing.el !== was) clear(easing.el);
  easing = { el: was, done: setTimeout(() => was.dataset.said === "out" && clear(was), EASE_MS) };
}

/** What is followed while a toast stands at the foot: the pane and its bar as last read, and whom to tell. */
let told: (() => void) | null = null;
let at: HTMLElement | null = null;
let foot: HTMLElement | null = null;
const sizes = typeof ResizeObserver === "function" ? new ResizeObserver(() => told?.()) : null;
/** Its bar drawn a moment after it, a pinned file taken over the window and back, or the page turned to read the other way. */
const drawn = typeof MutationObserver === "function" ? new MutationObserver(() => told?.()) : null;

function watch(p: HTMLElement | null, b: HTMLElement | null): void {
  if (!told || (p === at && b === foot)) return;
  sizes?.disconnect();
  drawn?.disconnect();
  at = p;
  foot = b;
  if (!p) return;
  sizes?.observe(p);
  if (b) sizes?.observe(b);
  const article = p.querySelector(":scope>.akv-a");
  if (article) drawn?.observe(article, { childList: true });
  drawn?.observe(p, { subtree: true, attributes: true, attributeFilter: ["data-placement"] });
  // The pane changes sides, its size as it was.
  drawn?.observe(document.documentElement, { attributes: true, attributeFilter: ["dir"] });
}

function follow(moved: () => void): () => void {
  told = moved;
  const p = pane();
  watch(p, p && barOf(p));
  return () => {
    watch(null, null);
    told = null;
  };
}

function stand(page: FootPage, el: HTMLElement, tall: () => number, card: boolean): void {
  const place = () => footPlace(page, tall(), { card, rtl: document.documentElement.dir === "rtl" });
  let at = place();
  // A pill is taller than the line in the bar it was: measured as what it is now.
  if (at.on === "page" && el.dataset.dock !== "page") {
    el.dataset.dock = "page";
    at = place();
  }
  room(at.room);
  el.dataset.dock = at.on;
  if (at.bare) el.dataset.bare = "";
  else delete el.dataset.bare;
  el.style.setProperty("--u-toast-fx", `${Math.round(at.left)}px`);
  el.style.setProperty("--u-toast-fy", `${Math.round(at.top)}px`);
  el.style.setProperty("--u-toast-fw", `${Math.round(at.width)}px`);
}

export const ASK_FOOT: FootHost = { up: () => !!pane(), ready, read, room, follow, stand, ranks: lineRanks };
setToastFoot(ASK_FOOT);
