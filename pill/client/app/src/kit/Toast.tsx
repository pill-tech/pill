// The toasts (K4, K19; ruling 35; Direction A, the stacked deck): what just happened, in the window's top-right corner
// (the phone's top, edge to edge), newest in front and up to two peeking 10px under it. A pointer over the stack, the
// focus in it, or an open Details fans it out, 8px apart, with "Clear all (N)" under it when two or more are up, and
// holds every toast's time until they leave. No timer is drawn: the time runs in the model (`toastModel.ts`) alone.
// A card goes with ×, a swipe right or up, on every screen, or Escape when no window is open over the page; ⌘Z / Ctrl+Z
// presses an Undo that asks for it. A toast shown again by its `id` changes in place.
//
// Once a toast is down its actions are gone from the page and it takes no press: nothing unseen can be pressed or
// heard (Review 1, P1-1). The host is a manual popover raised into the top layer each time a toast shows, so it stands
// over an open sheet; `Sheet` and `Confirm` keep it out of their inert page (`TOAST_HOST`).
//
// A toast about an answer (`foot`) stands at the open ask's foot instead while one is on screen, one line in the answer
// bar's own room (`toastFoot.ts`): the corner is that ask's head, which the next answer is read from. It is no card of the
// deck then: the newest alone is drawn there, and one under it is seen, and its Undo ⌘Z's, once that goes. Clear all
// leaves it be.
//
// One host for the whole app, put on the page the first time a toast is shown, so no screen mounts its own.

import { For, Show, createEffect, createMemo, createSignal, onCleanup, onSettled } from "solid-js";
import type { Accessor } from "solid-js";
import { render } from "@solidjs/web";
import { bindPersistentLayer } from "@ui-sdk/core";
import type { JSX } from "@solidjs/web";
import { Ic } from "../ui";
// `say` here: a card is `t` throughout this file.
import { t as say } from "../i18n/t";
import { StreamProgressBar } from "./StreamProgressBar";
import type { StreamProgress } from "../files/progress";
import { copyText } from "../clipboard";
import { letterIs } from "../shell/letterIs";
import { isTypingActive } from "../shell/typing";
import { AFTER_MS } from "./say";
import { alignOf, boxesMeet, createToastModel, detailsShown, liveActions, partsShown } from "./toastModel";
import { holdScrolled } from "./toastScrollHold";
import { toastFoot } from "./toastFoot";
import { wireSwipe } from "./toastSwipe";
import type { SwipeEl } from "./toastSwipe";
import type { Box, ToastAction, ToastDetailItem, ToastDetails, ToastItem, ToastOptions, ToastPart, ToastRing, ToastTone } from "./toastModel";
import "./frame";
import "./toast-rich.css";
import { lessMotion } from "../appearance/motion";

export type { ToastAction, ToastDetailItem, ToastDetails, ToastItem, ToastOptions, ToastPart, ToastRing, ToastTone };

/** The host's selector: what a modal keeps alive beside itself (`persistentElements`). */
export const TOAST_HOST = ".u-toasts";

/** At rest, the cards drawn: the front one and two peeking under it. Fanned out, at most five. */
const DECK = 3;
const FAN = 5;
/** What each card under the front one shows below it, at rest; and the room between cards fanned out. */
const PEEK = 10;
const GAP = 8;
const SHRINK = 0.048;
/**
 * The room the deck keeps from a menu: the strip under it that still holds the pointer (unified.css, `::after`) reaches
 * up to 10px past its foot and would take the presses of a menu's first row there, and two floating panels nearer than
 * that read as one.
 */
const CLEAR = 10;
/** Given back, the deck takes no press until it is seen: its wait and its fade (unified.css, 120ms and 220ms). */
const BACK_MS = 340;
/** How tall the deck stands at rest: its front card, and what each card drawn behind it shows below. */
const restHeight = (front: number, up: number): number => front + Math.min(Math.max(0, up - 1), DECK - 1) * PEEK;

const reduced = (): boolean => lessMotion();
const phoneWide = (): boolean =>
  typeof document !== "undefined" && (document.documentElement.dataset.uAt === "phone" || (typeof matchMedia === "function" && matchMedia("(max-width: 600px)").matches));

const [items, setItems] = createSignal<readonly ToastItem[]>([], { ownedWrite: true });
const model = createToastModel((next) => setItems(next), undefined, { exitMs: () => (reduced() ? 0 : 220) });
/** Pointer over the stack, focus in it. */
const [hover, setHover] = createSignal(false, { ownedWrite: true });
const [focused, setFocused] = createSignal(false, { ownedWrite: true });
/** A pointer that hovers (never a finger, whose `:hover` stays behind it) is over the stack, as the page last said. */
let pointerOver = false;
/**
 * The last toast down lets go of every hold (the model's `take`). One raised as it goes, where it stood (a download's
 * failure over its bar, a View being customized), can be drawn under a pointer the page never says left the stack, or came:
 * it is held again here. Raised elsewhere (a download's failure in the corner, its bar under the page's bar), the page says
 * the pointer left, and lets go.
 */
function holdUnderPointer(): void {
  if (!pointerOver || !stack?.matches(":hover")) return;
  setHover(true);
  model.hold("hover");
}
/** What the hidden live region says: the words of the last toast shown or changed (not `silent`). */
const [said, setSaid] = createSignal("", { ownedWrite: true });

/** An ask is open with a foot for a toast to stand at: said as one is raised, and measured as the stack is laid out. */
const [footUp, setFootUp] = createSignal(false, { ownedWrite: true });
/** The same, as the stack is laid out: a signal just set reads as it was until the page is drawn. */
let standsAtFoot = false;
function setFoot(on: boolean): void {
  standsAtFoot = on;
  setFootUp(on);
}

const live = () => items().filter((t) => t.on);
/** The toasts at the ask's foot now, newest first; every other is the deck's. */
const atFoot = (t: ToastItem): boolean => t.foot && (t.on ? standsAtFoot : els.get(t.key)?.dataset.dock !== undefined);
const deck = () => live().filter((t) => !atFoot(t));
/** Held unseen at the ask's foot, under a newer one there. */
const underFoot = (t: ToastItem): boolean => atFoot(t) && model.items().find((x) => x.on && x.foot) !== t;
const expanded = () => live().length > 0 && (hover() || focused() || live().some((t) => t.open));

let host: HTMLElement | null = null;
let stack: HTMLElement | null = null;
/** Each card's element, by its key. */
const els = new Map<string, HTMLElement>();
/** Each card's box and what is in it (`.u-toast-in`), by its key: what a card stands at, whatever the deck cuts of it. */
const boxes = new Map<string, { card: HTMLElement; inner: HTMLElement }>();
/** Unscaled heights: a card scaled down in the deck still measures what it is. */
const heights = new Map<string, number>();

/**
 * A card's whole height, unscaled and never cut: what is in it, which never shrinks to the card (`flex: none`), and the
 * card's own border. A card behind, cut to the deck's height (`data-capped`), still measures all of itself, so cutting
 * it never changes what it measures and the deck is never laid out twice for it.
 */
function naturalHeight(key: string, el: HTMLElement): number {
  const b = boxes.get(key);
  if (!b) return el.offsetHeight;
  const h = b.inner.offsetHeight + (b.card.offsetHeight - b.card.clientHeight);
  return h > 0 ? h : el.offsetHeight;
}

/**
 * Says on the page's root when the deck stands below the bar, over the top of the page, and how tall it stands at rest:
 * a toast that stays, anywhere (`data-u-toast-persistent`), and on the phone one with an action too, which drops below
 * the bar there for its seven seconds (`data-u-toast-phone-act`, unified.css). A page whose top it would cover moves
 * clear of either (the channel setup wizard, `setup.css`; in-thread Find, `search.css`); an open ask (`ask-view.css`),
 * Home, an overview, the Inbox and Settings (`toast-clear.css`) read the first alone and hold still under one with an
 * action. Those four, scrolled, hold still under one that stays too (`holdScrolled`). The height
 * (`--u-toast-persistent-h`, set while either mark is) is the deck at rest, never fanned out, so a pointer over the stack
 * never moves the page under it: the front card plus 10px for each one peeking behind it, never less than the tallest
 * toast that stays among the cards drawn.
 */
function syncToastRoot(persistent: boolean, phoneAct: boolean, height?: number): void {
  if (typeof document === "undefined") return;
  const root = document.documentElement;
  const stood = root.dataset.uToastPersistent === "1";
  const grew = persistent && root.style.getPropertyValue("--u-toast-persistent-h") !== `${Math.ceil(height ?? 52)}px`;
  const settle = persistent !== stood || grew ? holdScrolled() : null;
  // Written only when it changes: layout() runs on every hover, resize frame and drag end.
  if (persistent) {
    if (root.dataset.uToastPersistent !== "1") root.dataset.uToastPersistent = "1";
  } else if (root.dataset.uToastPersistent !== undefined) delete root.dataset.uToastPersistent;
  if (phoneAct) {
    if (root.dataset.uToastPhoneAct !== "1") root.dataset.uToastPhoneAct = "1";
  } else if (root.dataset.uToastPhoneAct !== undefined) delete root.dataset.uToastPhoneAct;
  if (persistent || phoneAct) {
    const next = `${Math.ceil(height ?? 52)}px`;
    if (root.style.getPropertyValue("--u-toast-persistent-h") !== next) root.style.setProperty("--u-toast-persistent-h", next);
  } else if (root.style.getPropertyValue("--u-toast-persistent-h") !== "") root.style.removeProperty("--u-toast-persistent-h");
  settle?.();
}

/** How long a card behind takes to ease to its cut and back to whole: the deck's own move (unified.css). */
const CAP_MS = 320;
/** A card easing back to whole (`data-capped="out"`): when it is whole and its cut is taken off, by its key. */
const uncapping = new Map<string, ReturnType<typeof setTimeout>>();

/**
 * Cuts a card behind to the deck's height (`--u-toast-cap`). Cut from whole, it is first held at its whole height and
 * only then eased down to the cut (unified.css), so a short toast raised in front of a tall one never snaps the tall
 * one's foot up by the difference (#32068 N3). What it measures never changes: its content keeps its own height.
 */
function capCard(key: string, el: HTMLElement, whole: number, cap: number): void {
  clearTimeout(uncapping.get(key));
  uncapping.delete(key);
  if (el.dataset.capped === undefined && !reduced()) {
    el.style.setProperty("--u-toast-cap", `${Math.ceil(whole)}px`);
    el.dataset.capped = "1";
    // Drawn once at its whole height: the cut eases from there rather than jumping to it.
    void boxes.get(key)?.card.offsetHeight;
  } else if (el.dataset.capped !== "1") el.dataset.capped = "1";
  el.style.setProperty("--u-toast-cap", `${cap}px`);
}

/**
 * Lets a cut card be whole again: eased back to its whole height, then its cut taken off (at once, under reduced
 * motion). A card that grows while it eases back eases on to its new height, its cut kept until that move is done too.
 */
function uncapCard(key: string, el: HTMLElement, whole: number): void {
  if (el.dataset.capped === undefined) return;
  const done = () => {
    uncapping.delete(key);
    if (el.dataset.capped !== "out") return;
    delete el.dataset.capped;
    el.style.removeProperty("--u-toast-cap");
  };
  const next = `${Math.ceil(whole)}px`;
  if (el.dataset.capped === "out" && el.style.getPropertyValue("--u-toast-cap") === next) return;
  el.style.setProperty("--u-toast-cap", next);
  el.dataset.capped = "out";
  clearTimeout(uncapping.get(key));
  if (reduced()) done();
  else uncapping.set(key, setTimeout(done, CAP_MS));
}

/** Lets go of the ask's foot: what it is followed by, and the room its bar made. */
let unfollow: (() => void) | null = null;
function leaveFoot(): void {
  unfollow?.();
  unfollow = null;
  toastFoot()?.room(0);
}

/**
 * The ask an answer brought has its room for the toast about it made as that toast is raised or changed, before anything
 * lays the ask out (a focus given, the pointer's own look at what is under it): it is laid out once, its room in it.
 */
function readyFoot(): void {
  const first = live().find((t) => t.foot);
  if (first && !first.open) toastFoot()?.ready();
}

/**
 * The toasts about an answer at the open ask's foot (`toastFoot.ts`): the newest in its place, any under it held unseen.
 * With no ask open, or a sheet or dialog over it (whose own buttons are at the foot), they are the deck's.
 */
function layoutFoot(): void {
  const foot = toastFoot();
  const mine = live().filter((t) => t.foot);
  // An ask come since, before the first thing measured here (`modalOpen` measures too).
  readyFoot();
  const page = foot && mine.length && !modalOpen() ? foot.read() : null;
  if (!!page !== standsAtFoot) setFoot(!!page);
  for (const t of items()) {
    const el = els.get(t.key);
    // One leaving goes from where it stood.
    if (el && t.on && !(page && t.foot)) {
      delete el.dataset.dock;
      delete el.dataset.bare;
    }
  }
  if (!page || !foot) return leaveFoot();
  unfollow ??= foot.follow(relayout);
  mine.forEach((t, i) => {
    const el = els.get(t.key);
    if (!el) return;
    if (i === 0) {
      foot.stand(page, el, () => naturalHeight(t.key, el), t.open);
      delete el.dataset.tucked;
    } else {
      el.dataset.dock = "page";
      el.dataset.tucked = "1";
    }
    delete el.dataset.index;
    if (el.dataset.dragging !== "1") el.style.setProperty("--u-toast-o", i === 0 ? "1" : "0");
    el.toggleAttribute("inert", i > 0);
    if (i > 0) el.setAttribute("aria-hidden", "true");
    else el.removeAttribute("aria-hidden");
  });
}

/** A sheet or a dialog is open over the page. */
function modalOpen(): boolean {
  try {
    return [...document.querySelectorAll<HTMLElement>(KEEP_OVER)].some((e) => e.getClientRects().length > 0);
  } catch {
    return false;
  }
}

/** Where every card stands: the deck at rest, fanned out when held. Cards leaving keep the place they had. */
function layout(): void {
  if (!stack) return;
  const up = deck();
  const fan = expanded();
  stack.dataset.expanded = fan ? "1" : "0";
  stack.dataset.many = up.length >= 2 ? "1" : "0";
  // A toast that stays (an update, work under way) drops the stack below the page's bar, clear of its controls.
  if (up.some((t) => t.duration === 0)) stack.dataset.persistent = "1";
  else delete stack.dataset.persistent;
  // One with an action stays seven seconds: on the phone it drops below the bar too, so the next screen's Back, title and
  // stepper are never under it (Film 2 capture). Leaving ones count until gone, so the deck never slides up over the bar
  // as it fades.
  if (items().some((t) => t.actions.length > 0 && !atFoot(t))) stack.dataset.act = "1";
  else delete stack.dataset.act;
  for (const t of up) {
    const el = els.get(t.key);
    const h = el ? naturalHeight(t.key, el) : 0;
    if (h > 0) heights.set(t.key, h);
  }
  // Every card up gone while a leaving one still holds the page's mark (an action's counts until it is off the page):
  // the newest leaving card's last height, never 52, so the page under it does not step twice as it leaves.
  const lead = up[0] ?? items().find((t) => !t.on && !atFoot(t) && heights.has(t.key));
  const front = heights.get(lead?.key ?? "") ?? 52;
  const persistent = stack.dataset.persistent === "1";
  // On the phone one with an action stands below the bar too (unified.css), for its seven seconds and as it leaves: the
  // page makes room for it by a mark of its own, so an open ask, which reads only one that stays, never moves.
  const phoneAct = stack.dataset.act === "1" && document.documentElement.dataset.uAt === "phone";
  const deckH = restHeight(front, up.length);
  // Never under the tallest toast that stays among the cards drawn: a short toast that goes, raised in front of it, cuts
  // it to its own height for a moment, and the page under the deck holds still rather than rising for it and falling
  // again as it leaves. One tucked past the deck (`DECK`) is not drawn, so it holds no room.
  const stayH = up.reduce((m, t, i) => (i < DECK && t.duration === 0 ? Math.max(m, heights.get(t.key) ?? 0) : m), 0);
  const restH = Math.max(deckH, stayH);
  syncToastRoot(persistent, phoneAct, restH);
  let y = 0;
  up.forEach((t, i) => {
    const el = els.get(t.key);
    if (!el) return;
    const h = heights.get(t.key) ?? front;
    el.dataset.index = String(i);
    el.style.setProperty("--u-toast-z", String(40 - i));
    let ty = 0;
    let scale = 1;
    let opacity = 1;
    let shown = true;
    /** At rest, a card behind taller than the deck stands from the deck's top and is cut to it (its foot shown). */
    let capH = 0;
    if (fan) {
      shown = i < FAN;
      ty = y;
      opacity = shown ? 1 : 0;
      if (shown) y += h + GAP;
    } else if (i > 0) {
      const n = Math.min(i, DECK);
      scale = 1 - n * SHRINK;
      // The card's foot sits `PEEK` under the one in front of it, whatever their heights. A card behind taller than the
      // front one would stand above the stack's top, over the page's bar: it stands at the top instead, cut from above to
      // the deck's height, so only its foot peeks under the front card.
      const rawTy = front - h * scale + n * PEEK;
      if (rawTy < 0) capH = Math.floor((front + n * PEEK) / scale);
      ty = rawTy < 0 ? 0 : rawTy;
      shown = i < DECK;
      // Opaque: the cards behind step down in tone (unified.css), never in opacity, so no page text shows through them.
      opacity = shown ? 1 : 0;
    }
    if (capH > 0) capCard(t.key, el, h, capH);
    else uncapCard(t.key, el, h);
    el.style.setProperty("--u-toast-y", `${Math.round(ty)}px`);
    el.style.setProperty("--u-toast-scale", scale.toFixed(3));
    if (el.dataset.dragging !== "1") el.style.setProperty("--u-toast-o", String(opacity));
    if (shown) delete el.dataset.tucked;
    else el.dataset.tucked = "1";
    // At rest only the front card is reached: Tab and a screen reader meet the cards behind once the deck fans out, and
    // never one tucked past the five it shows (M4; Review 2, P2-A).
    const behind = (!fan && i > 0) || !shown;
    el.toggleAttribute("inert", behind);
    if (behind) el.setAttribute("aria-hidden", "true");
    else el.removeAttribute("aria-hidden");
  });
  stack.style.setProperty("--u-toast-clear-y", `${Math.round(y)}px`);
  // The deck moved or changed (a toast raised while a menu is open, a resize): whether it still meets the menu, now and
  // as its move eases in (`settleYield`): a toast raised over a menu already open lands on it only once its move is done.
  if (menus.size || yielding) {
    checkYield();
    settleYield();
  }
}

let queued = false;
function relayout(): void {
  if (queued) return;
  queued = true;
  const go = () => {
    queued = false;
    layoutFoot();
    layout();
  };
  if (typeof requestAnimationFrame === "function") requestAnimationFrame(go);
  else queueMicrotask(go);
}
const sizes = typeof ResizeObserver === "function" ? new ResizeObserver(() => relayout()) : null;

/**
 * A menu or a list opened where the deck stands (Version history beside a thread, a bar's More, under a toast that
 * stays): every popup that opens raises the host over it again (`bindPersistentLayer`, so the toasts stand over an open
 * sheet), so a card would cover the menu's rows and take their presses. While one is open and its box meets a card the
 * deck steps aside, unseen, never pressed and out of Tab's reach, its time held, and comes back as the menu closes
 * (unified.css, `data-yield`). A sheet or a dialog keeps the deck over it: only a menu or a list steps it aside, or a
 * popup that asks to (`data-u-toast-yield`). Its own box, wherever the menu lands: the desktop, a tablet, the phone.
 */
export const YIELD_TO = "[role=menu],[role=listbox],[data-u-toast-yield]";
/**
 * A modal sheet or dialog (`Sheet`, `Dialog`, `Confirm`; Go to, Search, a phone's Start in): the deck stays over it (K19,
 * P1-3) even where a list is drawn in it. A menu presented as a sheet is a menu (`role=menu`), never one of these.
 */
export const KEEP_OVER = '[role=dialog][aria-modal=true],[role=alertdialog],dialog:modal';
/** The menus open now, by the popup that opened: what each measures is the menu in it. */
const menus = new Map<HTMLElement, HTMLElement>();
/** Menus drawn on the page with no popover (`yieldToMenu`): open for as long as they are on the page. */
const drawn = new Set<HTMLElement>();
/** The deck has stepped aside for a menu. */
let yielding = false;
let yieldQueued = 0;
const menuSizes = typeof ResizeObserver === "function" ? new ResizeObserver(() => queueYield()) : null;
/**
 * Where a menu lands is written into its style by the library's placement, in the frame it opens or any one after (its
 * anchor followed as the page moves): each placement measured again, never only the first frames after it opened.
 */
const menuMoves = typeof MutationObserver === "function" ? new MutationObserver(() => queueYield()) : null;

function popupOpen(el: HTMLElement): boolean {
  if (!el.isConnected) return false;
  if (drawn.has(el)) return true;
  if (el instanceof HTMLDialogElement && el.open) return true;
  try {
    return el.matches(":popover-open");
  } catch {
    return true;
  }
}

/** Whether a popup is, or holds, a modal sheet or dialog: the deck stays over it (`KEEP_OVER`). */
function keepsOver(el: HTMLElement): boolean {
  try {
    return el.matches(KEEP_OVER) || !!el.querySelector(KEEP_OVER);
  } catch {
    // No `:modal` in this browser: the roles alone say it.
    const roles = "[role=dialog][aria-modal=true],[role=alertdialog]";
    return el.matches(roles) || !!el.querySelector(roles);
  }
}

/**
 * A popup opened: kept while it is open when it is (or holds) a menu or a list, never the toasts' own host and never a
 * modal sheet or dialog, whatever list it draws (Go to's, Search's, Start in's).
 */
function trackPopup(el: HTMLElement): boolean {
  if (!host || host.contains(el) || menus.has(el)) return false;
  const menu = el.matches(YIELD_TO) ? el : el.querySelector<HTMLElement>(YIELD_TO);
  if (!menu || keepsOver(el)) return false;
  watchMenu(el, menu);
  return true;
}

function watchMenu(el: HTMLElement, menu: HTMLElement): void {
  menus.set(el, menu);
  menuSizes?.observe(menu);
  for (const placed of new Set([el, menu])) menuMoves?.observe(placed, { attributes: true, attributeFilter: ["style"] });
}

/**
 * A menu drawn on the page with no popover (the context menu and its submenu, the PDF view's zoom presets): no `toggle`
 * says it opened, so it says so itself, as it is drawn, and lets go as it goes. The deck steps aside for it as for a
 * popover menu, where its box meets a card. Says how to let go; taken off the page, it is let go of anyway.
 */
export function yieldToMenu(el: HTMLElement): () => void {
  if (menus.has(el)) return () => {};
  drawn.add(el);
  watchMenu(el, el);
  queueYield();
  return () => {
    if (untrackPopup(el)) queueYield();
  };
}

function untrackPopup(el: HTMLElement): boolean {
  const menu = menus.get(el);
  if (!menu) return false;
  menus.delete(el);
  drawn.delete(el);
  menuSizes?.unobserve(menu);
  // A MutationObserver has no unobserve: let go of every element, then watch again the menus still open.
  if (menuMoves) {
    menuMoves.disconnect();
    for (const [open, m] of menus) for (const placed of new Set([open, m])) menuMoves.observe(placed, { attributes: true, attributeFilter: ["style"] });
  }
  return true;
}

function onPopupToggle(e: Event): void {
  const el = e.target;
  if (!(el instanceof HTMLElement)) return;
  // A sheet has its own buttons at the foot: a toast about an answer is up in the corner while it is open.
  if (live().some((t) => t.foot) && !host?.contains(el) && el !== host) relayout();
  const changed = (e as Event & { newState?: string }).newState === "open" ? trackPopup(el) : untrackPopup(el);
  if (changed) queueYield();
}

/** Measured once the menu is placed beside its button: the frame it opens in, and the one after. */
function queueYield(): void {
  if (typeof requestAnimationFrame !== "function") return checkYield();
  if (yieldQueued) return;
  yieldQueued = requestAnimationFrame(() => {
    yieldQueued = requestAnimationFrame(() => {
      yieldQueued = 0;
      checkYield();
    });
    checkYield();
  });
}

/**
 * The deck's own move (its `top` as a toast that stays drops it below the bar, each card's place) eases over `CAP_MS`:
 * measured where it stands at each frame of it while a menu is open, so it steps aside as it reaches the menu, and once
 * more as the move ends (`transitionend`). Bounded: no frame is asked for past the move, nor with no menu open.
 */
const SETTLE_MS = CAP_MS + 80;
let settleUntil = 0;
let settleFrame = 0;
function settleYield(): void {
  if (typeof requestAnimationFrame !== "function" || typeof performance === "undefined") return;
  settleUntil = performance.now() + SETTLE_MS;
  if (settleFrame) return;
  const tick = () => {
    settleFrame = 0;
    if (!menus.size && !yielding) return;
    checkYield();
    if (performance.now() < settleUntil) settleFrame = requestAnimationFrame(tick);
  };
  settleFrame = requestAnimationFrame(tick);
}

/** A move of the deck or a card ended (or was cut short): where it stands now, if a menu is open. */
function onDeckMoved(e: Event): void {
  if (e.target !== stack && !(e.target instanceof HTMLElement && e.target.classList.contains("u-toast-item"))) return;
  if (menus.size || yielding) queueYield();
}

/**
 * What of the deck a menu is measured against. A Details opened: every card drawn, where it stands. Else the deck at
 * rest, even while a pointer or the focus fans it out: stepping aside ends that hover, so a fan measured would fold,
 * clear the menu, come back under the pointer and fan again for as long as it moves there (Review 2, P2-A). Its top is
 * the stack's own, which follows the deck's moves and never a card's: the front one gone from a fan, the next is the
 * front while it still stands where it was fanned to, over a menu the deck at rest is clear of (Review 3, m1).
 */
function deckBoxes(): Box[] {
  const drawnOf = (ts: readonly ToastItem[]) =>
    ts.flatMap((t) => {
      const el = els.get(t.key);
      return el && el.dataset.tucked !== "1" ? [el.getBoundingClientRect()] : [];
    });
  return [...drawnOf(live().filter(atFoot)), ...restBoxes(deck(), drawnOf)];
}
function restBoxes(up: readonly ToastItem[], drawnOf: (ts: readonly ToastItem[]) => Box[]): Box[] {
  if (up.some((t) => t.open)) return drawnOf(up);
  // The newest one on the page: one just raised may not be drawn yet.
  const front = up.find((t) => els.has(t.key));
  const r = front && els.get(front.key)?.getBoundingClientRect();
  if (!front || !r || r.width <= 0 || r.height <= 0) return [];
  const top = stack?.getBoundingClientRect().top ?? r.top;
  return [{ left: r.left, top, right: r.right, bottom: top + restHeight(Math.max(r.height, heights.get(front.key) ?? 0), up.length) }];
}

function checkYield(): void {
  for (const el of [...menus.keys()]) if (!popupOpen(el)) untrackPopup(el);
  const cards = menus.size && stack ? deckBoxes() : [];
  setYielding(cards.length > 0 && boxesMeet(cards, [...menus.values()].map((m) => m.getBoundingClientRect()), CLEAR));
}

/** Runs while the deck, just given back, still takes no press (`BACK_MS`). */
let backTimer: ReturnType<typeof setTimeout> | undefined;

function setYielding(on: boolean): void {
  // Held again each time it is measured stepped aside: the last toast down lets go of every hold (`take`), and a toast
  // raised in the same frame must not run out its time unseen behind the menu.
  if (on) model.hold("yield");
  if (on === yielding) return;
  yielding = on;
  if (!on) model.release("yield");
  if (!stack) return;
  const el = stack;
  el.toggleAttribute("inert", on);
  clearTimeout(backTimer);
  if (on) {
    el.dataset.yield = "1";
    delete el.dataset.back;
    return;
  }
  delete el.dataset.yield;
  // The menu went at a press, and the second of a double press lands where its row was: never on a Reload or a × just
  // come back there. The pointer alone waits; the focus and ⌘Z are the deck's again at once.
  el.dataset.back = "1";
  backTimer = setTimeout(() => delete el.dataset.back, BACK_MS);
}

/** Raises the host into the top layer, over any sheet or popover opened before this toast. */
function raise(): void {
  if (!host || typeof host.showPopover !== "function") return;
  // The member is in a toast (its Undo focused): raising it again would take the focus out from under them.
  if (host.contains(document.activeElement)) return;
  try {
    if (host.matches(":popover-open")) {
      // Up already, with nothing else in the top layer: over everything as it is, and the page need not be laid out again.
      if (document.querySelectorAll(":popover-open, dialog:modal, :fullscreen").length === 1) return;
      host.hidePopover();
    }
    host.showPopover();
  } catch {
    // A browser with no popover: the host stays where it is, at its z-index.
  }
}

let raising = false;
/**
 * An answer's line is raised once what the press changes is all on the page, still ahead of the frame: opening the host
 * lays the page out, and the line shown first, then the next ask drawn, had it laid out twice. A card new on the page has
 * it raised before it is measured (`raiseNow`). Any other toast is raised at once: with its card already in the host, most
 * of the page's ease to make room for one that stays was over before its first frame was drawn.
 */
function raiseSoon(): void {
  if (raising) return;
  raising = true;
  queueMicrotask(raiseNow);
}
/**
 * The raise still to come, now. In a host not yet open a card has no height: the page under a toast that stays was given
 * the room of a plain one, then the card's own a frame later, and jumped where it eases.
 */
function raiseNow(): void {
  if (!raising) return;
  raising = false;
  raise();
}

/**
 * Shows a toast and says its id. `toast("Saved")`, `toast("Dismissed", { label: "Undo", run })`, or the whole of it:
 * `toast({ id, text, subtitle, tone, icon, actions, details, duration, ... })`. One with the id of a toast that is up
 * changes that one in place.
 */
export function toast(text: string, action?: ToastAction): string;
export function toast(opts: ToastOptions): string;
export function toast(a: string | ToastOptions, action?: ToastAction): string {
  mountToasts();
  const o: ToastOptions = typeof a === "string" ? { text: a, ...(action ? { action } : {}) } : a;
  // Drawn as the line it will be from its first frame, not as a card first.
  if (o.foot && !standsAtFoot && toastFoot()?.up()) setFoot(true);
  const was = o.id === undefined ? undefined : model.items().find((t) => t.on && t.id === o.id);
  const before = was?.text;
  // From the ask's foot to the corner (an answer, then its failure) or back: another card, never one that crosses the page.
  if (was && standsAtFoot && was.foot !== !!o.foot) model.dismiss(was.id);
  const id = model.show(o);
  holdUnderPointer();
  if (!o.silent && o.text !== before) announce(o.heard ?? o.text);
  raiseSoon();
  if (!o.foot) raiseNow();
  relayout();
  return id;
}

/**
 * Says a toast's words in the one hidden polite region, which is always on the page and never inert (P1-3): a card
 * put on the page with its words already in it is often not read, and never behind a modal.
 */
function announce(text: string): void {
  setSaid("");
  const put = () => setSaid(text);
  if (typeof requestAnimationFrame === "function") requestAnimationFrame(put);
  else queueMicrotask(put);
}

/** The screen went elsewhere: where a toast about an answer stands is looked at again, now and once the screen is still. */
export function followToasts(): void {
  if (!host || !live().some((t) => t.foot)) return;
  relayout();
  clearTimeout(stillTimer);
  stillTimer = setTimeout(relayout, STILL_MS);
}
let stillTimer: ReturnType<typeof setTimeout> | undefined;
/** A phone's screen slides in: past its longest. */
const STILL_MS = 420;

/** Changes the toast with this id in place (`progress` and `subtitle` alone keep its time). */
export function updateToast(id: string, patch: Partial<ToastOptions>): string | undefined {
  if (!model.isOpen(id) && patch.text === undefined) return undefined;
  mountToasts();
  const before = model.items().find((t) => t.on && t.id === id);
  const out = model.update(id, patch);
  const after = model.items().find((t) => t.on && t.id === id);
  if (after && !after.silent && after.text !== before?.text) announce(after.text);
  relayout();
  return out;
}

/** Takes a toast down now: the one with this id, or the newest. The app does, so its `onDismiss` does not run. */
export function dismissToast(id?: string): void {
  model.dismiss(id);
}

/** Takes every toast down. */
export function dismissAllToasts(): void {
  model.dismissAll();
}

/** Whether any toast is up. */
export const hasToast = (): boolean => live().length > 0;

/** Whether the toast with this id is up. */
export const isToastOpen = (id: string): boolean => model.isOpen(id);

/** Puts the focus on the first action of the toast with this id, if it is drawn; says whether it did. */
export function focusToastAction(id: string): boolean {
  const b = host?.querySelector<HTMLButtonElement>(`.u-toast-item[data-toast="${CSS.escape(id)}"]:not([data-leaving]) .u-toast-a:not(:disabled)`);
  if (!b) return false;
  b.focus({ preventScroll: true });
  return document.activeElement === b;
}

/**
 * Whether a press was made in words that took the focus on their own and are still untouched, the focus in them yet.
 * Their editor takes every ⌘Z (`preventDefault`), even with nothing to undo. One that did undo something changed the
 * words, which took the mark off (thread/Composer.tsx) before the press got here.
 */
function inUntouched(e: KeyboardEvent): boolean {
  const box = (e.target as Partial<Element> | null)?.closest?.("[data-autofocused]");
  return !!box?.contains(document.activeElement);
}

/**
 * Escape takes the front toast down only when the focus is in the toasts: the page's own Escape (an ask's focus mode,
 * a reader, a window) is never taken from it (Review 1, P2-1). ⌘Z / Ctrl+Z presses an Undo that asks for it, once per
 * press (a held key repeats nothing), never while the member types in a field or a select has the keys
 * (`isTypingActive`, `includeSelect`): a read-only or disabled field, a disabled select, and words that took the focus
 * on their own and are still untouched (`data-autofocused`) hold no keys from it. A press something else took is not
 * the toast's, but for ⌘Z in those untouched words (`inUntouched`). An Undo that is not seen is not ⌘Z's: a deck
 * stepped aside for a menu, a line under a newer one at the ask's foot.
 */
function onKey(e: KeyboardEvent): void {
  if (!live().length) return;
  const undoChord = (e.metaKey || e.ctrlKey) && !e.shiftKey && !e.altKey && letterIs(e, "z");
  if (e.defaultPrevented && !(undoChord && inUntouched(e))) return;
  if (e.key === "Escape" && !e.isComposing) {
    if (!host?.contains(document.activeElement)) return;
    if (model.escape()) e.preventDefault();
    return;
  }
  if (undoChord) {
    if (e.repeat || yielding || isTypingActive(document, { includeSelect: true })) return;
    if (model.undo((t) => !underFoot(t))) e.preventDefault();
  }
}

/**
 * The focus hold follows where the focus is: a pressed action's button taken off the page, or a card made inert, moves
 * the focus out with no focusout in some browsers (Review 1, P2-4c).
 */
function syncFocus(): void {
  if (!focused() || host?.contains(document.activeElement)) return;
  setFocused(false);
  model.release("focus");
}

/** Drag right or up to dismiss, on every screen; down, not up, at an ask's foot (`toastSwipe.ts`). Says how to let go of a drag under way. */
function swipe(el: HTMLElement, t: Accessor<ToastItem>): () => void {
  return wireSwipe(el as unknown as SwipeEl, {
    on: () => t().on,
    low: () => atFoot(t()),
    hold: () => model.hold("drag"),
    release: () => model.release("drag"),
    dismiss: () => model.dismiss(t().id, true),
    layout,
    win: window,
  });
}

/** The key hint an Undo shows on the desktop (hidden on the phone): ⌘Z on a Mac, Ctrl+Z elsewhere. */
const undoKey = (): string => (typeof navigator !== "undefined" && /Mac|iPhone|iPad|iPod/i.test(navigator.platform || navigator.userAgent) ? "⌘Z" : "Ctrl+Z");

function ActionBtn(props: { t: Accessor<ToastItem>; a: ToastAction; i: number; right?: boolean; rank?: number }): JSX.Element {
  const kbd = () => props.a.kbd ?? (props.a.undo ? undoKey() : undefined);
  return (
    <button
      type="button"
      class="u-toast-a"
      data-primary={props.a.primary ? "" : undefined}
      data-quiet={props.a.quiet && !props.a.primary ? "" : undefined}
      data-align={props.right ? "right" : undefined}
      data-undo={props.a.undo ? "" : undefined}
      data-rank={props.rank}
      disabled={props.a.disabled}
      onClick={(e: MouseEvent) => {
        e.stopPropagation();
        model.press(props.t().id, props.i);
        requestAnimationFrame(syncFocus);
      }}
    >
      <Show when={props.a.phoneLabel} fallback={props.a.label}>
        {(p) => (
          <>
            <span class="u-toast-a-full">{props.a.label}</span>
            <span class="u-toast-a-short">{p()}</span>
          </>
        )}
      </Show>
      <Show when={kbd()}>{(k) => <kbd class="u-toast-k">{k()}</kbd>}</Show>
    </button>
  );
}

/** The arc's circle: r 6.5 in an 18 box, so its length is 2π times 6.5. */
const DIAL_R = 6.5;
const DIAL_LEN = 2 * Math.PI * DIAL_R;

/** What the toast is about, at its start: its icon, a spinner while work is under way, or the arc of a multi-part ask. */
function Well(props: { t: Accessor<ToastItem> }): JSX.Element {
  const t = props.t;
  const icon = () => t().icon ?? (t().tone === "fault" ? "i-fault" : "i-check");
  return (
    <span class="u-toast-well" aria-hidden="true" data-dial={t().ring && !t().loading ? "1" : undefined}>
      <Show when={!t().loading} fallback={<i class="u-toast-spin" />}>
        <Show when={t().ring} fallback={<Ic i={icon()} class="u-toast-ic" />}>
          {(r) => <Dial r={r()} />}
        </Show>
      </Show>
    </span>
  );
}

function Fraction(props: { r: ToastRing }): JSX.Element {
  return (
    <span class="u-toast-frac" aria-label={say("common.kit.toast.answeredOf", { done: String(props.r.done), total: String(props.r.total) })}>
      {props.r.done}/{props.r.total}
    </span>
  );
}

function Close(props: { t: Accessor<ToastItem> }): JSX.Element {
  return (
    <button
      type="button"
      class="u-toast-x"
      aria-label={say("common.kit.toast.close")}
      title={say("common.kit.toast.close")}
      onClick={(e: MouseEvent) => {
        e.stopPropagation();
        model.dismiss(props.t().id, true);
      }}
    >
      <Ic i="i-x" class="u-toast-ic" />
    </button>
  );
}

function DetailsToggle(props: { t: Accessor<ToastItem>; rank?: number }): JSX.Element {
  const t = props.t;
  return (
    <button
      type="button"
      class="u-toast-det-toggle"
      data-rank={props.rank}
      aria-expanded={t().open ? "true" : "false"}
      onClick={(e: MouseEvent) => {
        e.stopPropagation();
        model.toggleDetails(t().id);
      }}
    >
      {t().open ? say("common.kit.toast.hideDetails") : say("common.kit.toast.details")}
      <Ic i="i-down" class="u-toast-chev" />
    </button>
  );
}

/**
 * A toast about an answer at the open ask's foot: one line, in the order it is read and reached by Tab. What was done, its
 * actions with Undo at their end, and Close. As it narrows, what it is not for gives way first (`lineRanks`).
 */
function Line(props: { t: Accessor<ToastItem> }): JSX.Element {
  const t = props.t;
  const acts = () => {
    const all = liveActions(t());
    const ranks = toastFoot()?.ranks(all);
    return all.map((a, i) => ({ a, i, rank: ranks?.[i] ?? 1 }));
  };
  return (
    <div class="u-toast-line">
      <Well t={t} />
      {/* Its own direction, as a title has: right to left, its closing quote stays at its end. */}
      <span class="u-toast-t" title={t().text}>
        <bdi>{t().text}</bdi>
      </span>
      <Show when={t().ring}>{(r) => <Fraction r={r()} />}</Show>
      <For each={acts().filter((x) => !x.a.undo)}>{(x) => <ActionBtn t={t} a={x.a} i={x.i} rank={x.rank} />}</For>
      <Show when={t().details}>
        <DetailsToggle t={t} rank={2} />
      </Show>
      <For each={acts().filter((x) => x.a.undo)}>{(x) => <ActionBtn t={t} a={x.a} i={x.i} rank={x.rank} />}</For>
      <Close t={t} />
    </div>
  );
}

/** A multi-part ask's progress in the icon's place: a track and the arc answered so far (never a timer). */
function Dial(props: { r: ToastRing }): JSX.Element {
  const whole = () => props.r.done >= props.r.total;
  return (
    <svg class="u-toast-dial" viewBox="0 0 18 18" data-whole={whole() ? "1" : undefined}>
      <circle class="u-toast-dial-track" cx="9" cy="9" r={DIAL_R} />
      <circle
        class="u-toast-dial-arc"
        cx="9"
        cy="9"
        r={DIAL_R}
        stroke-dasharray={DIAL_LEN.toFixed(2)}
        stroke-dashoffset={(DIAL_LEN * (1 - props.r.done / props.r.total)).toFixed(2)}
      />
    </svg>
  );
}

/** The parts of a multi-part ask: a tick for each answered, an open circle for each still asked; past four, counted. */
function Parts(props: { parts: ToastPart[] }): JSX.Element {
  const view = () => partsShown(props.parts);
  return (
    <ul class="u-toast-parts">
      <For each={view().shown}>
        {(p) => (
          <li class="u-toast-part" data-done={p.done ? "1" : undefined}>
            <span class="u-toast-part-mark" aria-hidden="true">
              <Show when={p.done}>
                <Ic i="i-check" class="u-ic" />
              </Show>
            </span>
            <span class="u-toast-part-l">
              <span class="u-sr">{p.done ? say("common.kit.toast.answered") : say("common.kit.toast.stillAsked")}</span>
              {p.label}
            </span>
          </li>
        )}
      </For>
      <Show when={view().more > 0}>
        <li class="u-toast-part u-toast-part-more">{say("common.kit.toast.more", { n: String(view().more) })}</li>
      </Show>
    </ul>
  );
}

/** A batch's Details: each row's title, and its explicit links (Thread, View); a link closes the toast, then goes. */
function DetailRows(props: { t: Accessor<ToastItem>; items: ToastDetailItem[] }): JSX.Element {
  // Five rows at most: a long sweep never pushes Undo all and Hide details off a phone's screen (P2-2).
  const view = () => detailsShown(props.items);
  return (
    <ul class="u-toast-det-rows">
      <For each={view().shown}>
        {(row, r) => (
          <li class="u-toast-det-row">
            <span class="u-toast-det-row-l">{row.label}</span>
            <span class="u-toast-det-acts">
              <For each={row.actions}>
                {(a, i) => (
                  <button
                    type="button"
                    class="u-toast-det-link"
                    data-primary={a.primary ? "" : undefined}
                    onClick={(e: MouseEvent) => {
                      e.stopPropagation();
                      model.pressDetail(props.t().id, r(), i());
                    }}
                  >
                    {a.label}
                  </button>
                )}
              </For>
            </span>
          </li>
        )}
      </For>
      <Show when={view().more > 0}>
        <li class="u-toast-det-row u-toast-det-more">{say("common.kit.toast.more", { n: String(view().more) })}</li>
      </Show>
    </ul>
  );
}

/** A trace in Details: mono, scrolled past 120px, with a quiet Copy. */
function DetailsCode(props: { code: string }): JSX.Element {
  const [copied, setCopied] = createSignal(false, { ownedWrite: true });
  let timer: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => clearTimeout(timer));
  return (
    <div class="u-toast-details-code-wrap">
      <pre class="u-toast-details-code">{props.code}</pre>
      <button
        type="button"
        class="u-toast-details-copy"
        onClick={(e: MouseEvent) => {
          e.stopPropagation();
          void copyText(props.code).then((ok) => {
            clearTimeout(timer);
            setCopied(ok);
            if (ok) timer = setTimeout(() => setCopied(false), AFTER_MS);
          });
        }}
      >
        {copied() ? say("common.copied") : say("common.copy")}
      </button>
    </div>
  );
}

function Card(props: { t: Accessor<ToastItem> }): JSX.Element {
  const t = props.t;
  let el!: HTMLDivElement;
  let card!: HTMLDivElement;
  let inner!: HTMLDivElement;
  const key = t().key;
  const [entering, setEntering] = createSignal(!reduced(), { ownedWrite: true });
  const acts = () => liveActions(t());
  // Option C: anything more than a line and one action puts every action in the footer, never on the card's body.
  const rich = () => !!(t().subtitle || t().progress !== undefined || t().ring || t().parts || t().details || acts().length > 1);
  /** The footer's actions, left ones first, each with its index (what `press` and ⌘Z name). */
  const footActs = () => {
    const hasDetails = !!t().details;
    const all = acts().map((a, i) => ({ a, i, right: alignOf(a, hasDetails) === "right" }));
    return [...all.filter((x) => !x.right), ...all.filter((x) => x.right)];
  };
  /** Three or more items in the footer: a phone shows each action's short label. */
  const crowded = () => acts().length + (t().details ? 1 : 0) >= 3;
  const bytesIn = (): StreamProgress | null => {
    const p = t().progress;
    return p !== undefined && typeof p !== "number" ? p : null;
  };
  /** A file's bytes with one thing to press (Cancel): it ends the figures' own row, as it does in a viewer; no footer. */
  const barAct = () => (bytesIn() && acts().length === 1 && !t().details ? acts()[0]! : null);
  const percent = (): number => {
    const p = t().progress;
    return typeof p === "number" ? p : 0;
  };
  const inline = () => !rich() && acts().length === 1;
  const compact = () => !rich() && acts().length === 0;
  /** At the open ask's foot, one line; with its Details open, the card they are read in. */
  let wasLine = false;
  // As it leaves it is what it was: the foot is let go of with it.
  const line = createMemo(() => (t().on ? (wasLine = t().foot && footUp() && !t().open) : wasLine));
  let stopDrag = () => {};
  let morphTimer: ReturnType<typeof setTimeout> | undefined;

  onSettled(() => {
    els.set(key, el);
    boxes.set(key, { card, inner });
    // What is in the card, never the card: a card cut to the deck changes its own height, never this one's.
    sizes?.observe(inner);
    stopDrag = swipe(el, t);
    raiseNow();
    layout();
    const settle = () => {
      setEntering(false);
      layout();
      if (t().focusAction) focusToastAction(t().id);
    };
    if (typeof requestAnimationFrame === "function") requestAnimationFrame(() => requestAnimationFrame(settle));
    else settle();
  });
  onCleanup(() => {
    stopDrag();
    clearTimeout(morphTimer);
    sizes?.unobserve(inner);
    clearTimeout(uncapping.get(key));
    uncapping.delete(key);
    els.delete(key);
    boxes.delete(key);
    heights.delete(key);
    relayout();
  });
  // The caller's `data-*` on the card, changed with it in place.
  createEffect(
    () => t().data,
    (data, was) => {
      for (const k of Object.keys(was ?? {})) delete card.dataset[k];
      for (const [k, v] of Object.entries(data ?? {})) card.dataset[k] = v;
    },
  );
  // Changed in place: a short pulse says it is the same card with new words.
  createEffect(
    () => t().n,
    (n, was) => {
      if (was === undefined || n === was || reduced()) return;
      // The card's own timer, not the effect's cleanup: a change within 300ms must not leave the pulse on (M1).
      clearTimeout(morphTimer);
      el.dataset.morph = "1";
      morphTimer = setTimeout(() => delete el.dataset.morph, 300);
      readyFoot();
      relayout();
    },
  );
  createEffect(
    () => `${t().on} ${t().open}`,
    () => relayout(),
  );

  return (
    <div
      ref={el}
      class="u-toast-item"
      data-toast={t().id}
      data-entering={entering() ? "1" : undefined}
      data-leaving={t().on ? undefined : "1"}
      data-line={line() ? "1" : undefined}
      data-compact={compact() && !line() ? "1" : undefined}
      data-rich={rich() && !line() ? "1" : undefined}
      data-open={t().open ? "1" : undefined}
      inert={!t().on}
    >
      <div ref={card} class="u-toast-card" data-tone={t().tone}>
        <div ref={inner} class="u-toast-in">
          <Show when={!line()} fallback={<Line t={t} />}>
            <div class="u-toast-main">
              <Well t={t} />
              <div class="u-toast-body">
                <Show when={t().ring} fallback={<span class="u-toast-t">{t().text}</span>}>
                  {(r) => (
                    <span class="u-toast-t-row">
                      <span class="u-toast-t">{t().text}</span>
                      <Fraction r={r()} />
                    </span>
                  )}
                </Show>
                <Show when={t().subtitle}>{(s) => <span class="u-toast-s">{s()}</span>}</Show>
                <Show when={t().parts}>{(p) => <Parts parts={p()} />}</Show>
                {/* A file's bytes: the one bar every read of a file is shown by, how many of how many said under it. */}
                <Show when={bytesIn()}>{(p) => <StreamProgressBar class="u-toast-stream" progress={p()} label={t().text} delay={0} compact={!barAct()} cancelLabel={barAct()?.label} onCancel={() => model.press(t().id, 0)} />}</Show>
                <Show when={typeof t().progress === "number"}>
                  <span class="u-toast-prog">
                    <span class="u-toast-track">
                      <span class="u-toast-fill" style={{ width: `${percent()}%` }} />
                    </span>
                    <span class="u-toast-pct">{Math.round(percent())}%</span>
                  </span>
                </Show>
              </div>
              <div class="u-toast-right">
                <Show when={inline() && acts()[0]}>{(a) => <ActionBtn t={t} a={a()} i={0} />}</Show>
                <Close t={t} />
              </div>
            </div>
            {/* Details sit above the footer, full width: the actions never float in the middle of an open card. */}
            <Show when={t().details}>
              {(d) => (
                <div class="u-toast-details">
                  {/* Closed, nothing in it is focused, pressed or heard (its Copy included). */}
                  <div class="u-toast-details-clip" inert={!t().open} aria-hidden={t().open ? undefined : "true"}>
                    <div class="u-toast-details-box">
                      <Show when={d().summary}>{(s) => <p class="u-toast-details-summary">{s()}</p>}</Show>
                      <Show when={d().items?.length ? d().items : undefined}>{(rows) => <DetailRows t={t} items={rows()} />}</Show>
                      <Show when={d().code}>{(c) => <DetailsCode code={c()} />}</Show>
                    </div>
                  </div>
                </div>
              )}
            </Show>
            <Show when={!inline() && !barAct() && (acts().length > 0 || t().details)}>
              <div class="u-toast-foot" data-crowded={crowded() ? "1" : undefined}>
                <For each={footActs()}>{(x) => <ActionBtn t={t} a={x.a} i={x.i} right={x.right} />}</For>
                <Show when={t().details}>
                  <DetailsToggle t={t} />
                </Show>
              </div>
            </Show>
          </Show>
        </div>
      </div>
    </div>
  );
}

function ToastHost(): JSX.Element {
  /** The corner's cards, which Clear all counts and clears: never the line at the ask's foot, nor its Undo. */
  const cards = () => live().filter((t) => !(t.foot && footUp()));
  // Taken off the page: no page is left making room for a toast that is gone, and no relayout queued after (a card's
  // cleanup, a resize) finds the stack to mark the page again.
  // Taken off the page while stepped aside for a menu: the toasts' time is let go of again.
  onCleanup(() => setYielding(false));
  // A move of the deck or a card done, or cut short: measured against an open menu again (`settleYield`).
  onSettled(() => {
    const el = stack;
    if (!el) return;
    el.addEventListener("transitionend", onDeckMoved);
    el.addEventListener("transitioncancel", onDeckMoved);
    return () => {
      el.removeEventListener("transitionend", onDeckMoved);
      el.removeEventListener("transitioncancel", onDeckMoved);
    };
  });
  onCleanup(() => {
    leaveFoot();
    stack = null;
    syncToastRoot(false, false);
  });
  createEffect(
    () => `${expanded()} ${items().map((t) => `${t.key}${t.on ? "" : "-"}`).join(",")}`,
    () => {
      // The last one gone: nothing is under the pointer or holds the focus any more (the model lets go too).
      if (!live().length) {
        setHover(false);
        setFocused(false);
      }
      readyFoot();
      relayout();
      if (typeof requestAnimationFrame === "function") requestAnimationFrame(syncFocus);
    },
  );
  return (
    <>
      <div
        ref={(el: HTMLDivElement) => (stack = el)}
        class="u-kit u-toast-stack"
        role="region"
        aria-label={say("common.kit.toast.region")}
        onPointerEnter={(e: PointerEvent) => {
          if (e.pointerType === "touch") return;
          pointerOver = true;
          setHover(true);
          model.hold("hover");
        }}
        onPointerLeave={() => {
          pointerOver = false;
          setHover(false);
          model.release("hover");
        }}
        onFocusIn={() => {
          setFocused(true);
          model.hold("focus");
        }}
        onFocusOut={(e: FocusEvent) => {
          if (stack?.contains(e.relatedTarget as Node | null)) return;
          setFocused(false);
          model.release("focus");
        }}
      >
        <For each={items()} keyed={(t) => t.key}>
          {(t) => <Card t={t} />}
        </For>
        <Show when={expanded() && cards().length >= 2}>
          <div class="u-toast-clear">
            <button type="button" class="u-toast-a" onClick={() => model.dismissAll(true, (t) => !atFoot(t))}>
              {say("common.kit.toast.clearAll", { n: String(cards().length) })}
            </button>
          </div>
        </Show>
      </div>
      {/* The one voice of the toasts: always here, outside every card, so a toast raised over a modal is heard too. */}
      <div class="u-sr" role="status" aria-live="polite" aria-atomic="true">
        {said()}
      </div>
    </>
  );
}

/** Puts the one toast host on the page, once. */
export function mountToasts(): void {
  if (host || typeof document === "undefined") return;
  host = document.createElement("div");
  host.className = "u-toasts";
  // A manual popover: in the top layer once raised, closed only by this file.
  host.setAttribute("popover", "manual");
  document.body.append(host);
  // Never inert under any ui-sdk modal, drawer or popover opened later, and raised over each popup as it opens (P1-3).
  bindPersistentLayer(host);
  render(() => <ToastHost />, host);
  window.addEventListener("keydown", onKey);
  window.addEventListener("resize", relayout);
  // A menu over the deck steps it aside (`YIELD_TO`): one open already as the first toast shows, and each one after.
  document.addEventListener("toggle", onPopupToggle, true);
  window.addEventListener(
    "scroll",
    () => {
      if (menus.size) queueYield();
      // A phone's answer bar goes with the ask it ends: a toast about an answer stands in it, or clear of it.
      if (standsAtFoot && phoneWide()) relayout();
    },
    { capture: true, passive: true },
  );
  try {
    for (const el of document.querySelectorAll<HTMLElement>(":popover-open")) trackPopup(el);
  } catch {
    // A browser with no popover: nothing is in the top layer to meet.
  }
  if (menus.size) queueYield();
}
