// Back by a swipe in from the left edge on a touch screen, as iOS's own navigation does, and Android's system Back:
// both take the app's one Back (`route.ts` `back`), so a screen opened from a notification, by its address or after a
// reload still goes up to the screen above it, and iOS, Android and a phone's browser go back the same way.
//
// A swipe begins within `EDGE_PX` of the left edge and is read only once the finger has moved: mostly sideways and to
// the right, it is the swipe (the page no longer scrolls under it); otherwise it is the page's, a scroll. A sheet, a
// dialog or a menu on screen, a field, a row whose actions are open (`shell/swipe.ts`, swiped left) and a strip
// scrolled away from its start (one marked `data-scroll-x`, or any that scrolls sideways) keep the touch; a strip at its
// start lets the swipe begin. Past `armAt` (or flicked, its speed read over the last `VELOCITY_WINDOW_MS`), let go, it
// goes back; the device taps once as it crosses. In the iOS app the web view's own back gesture stays off
// (`MainViewController`): this is the one way, so one swipe never goes back twice. Its mark is drawn by `swipe-back.css`.
//
// Back on a phone to the list its drawer holds (`peekSide`): the screen follows the finger 1:1 (`trackPane`): the pane
// in front (`.app.r27 > :is(.main, .th)`) moves aside with it, on a sheet the size of the window, over the list it goes
// back to, dimmed (`.sh`, `.rail`, `.col`, and the dock where only the list has it, drawn under it with a parallax,
// `data-swb-peek="side"`, at the place it was scrolled to: `onPeek`), the row it was opened from lit until the swipe is
// off the page, as a tapped Back's is (`leftRow`). Each part's `transform` or `opacity` is written on
// the part itself, once a frame: never a variable on the app, which every element in it would be styled again for. A
// tablet or a desktop never peeks: its sidebar is on screen already, so it has the mark and Back at once (the pane tracks
// there only for a caller that names no `peekSide`). Back to any other screen (a thread, the Inbox, an ask, a doc, another
// project) never shows the list under it, which is not where Back goes: the edge's mark alone, a pill saying where
// (`label`), and Back at once when let go. Let go, it springs on to the edge and goes back, or springs home, in a time
// read from the finger's speed (`springDuration`). With less motion asked for (`prefers-reduced-motion: reduce`) nothing
// moves: the mark alone, and Back at once. In a right-to-left page the swipe comes in from the right edge, leftward.
//
// Where Back goes nowhere (a phone's root, `can`), the same swipe is still taken from the browser, and does nothing: left
// alone, Chrome reads it as its own Back and loads the page before this one, whatever `overscroll-behavior` says. Chrome
// takes that Back anywhere on the screen, not the edge alone, and over a sheet or a field too. So where Back goes nowhere
// in such a browser (`browserBack`), any other sideways move toward Back is held from it as well, unless something under
// the finger moves by it (`takesSideways`) or a page zoomed in pans by it (`pansSideways`); one that turns out aslant is
// let go of, and scrolls.

import type { PlatformKind } from "../platform/types";
import { turns } from "../turns";
import { POP_PARALLAX, cancelSpatialTransitions, clearSwipeBackCommit, lightLeftRow, markSwipeBackCommitted } from "./spatialTransition";
import { lessMotion } from "../appearance/motion";
import { refusesLate, touchMoves } from "./touchMoves";
import { TYPED_INPUT_TYPES } from "./typing";

const SVG = "http://www.w3.org/2000/svg";
/** How near the left edge a swipe may begin. */
export const EDGE_PX = 40;
/** How far the finger moves before the move is read as a swipe or a scroll. */
export const SLOP_PX = 8;
/** A swipe flicked at least this fast (px/ms), and this far, goes back however short. */
export const FLICK_SPEED = 0.35;
export const FLICK_MIN_PX = 32;
/** How far back the finger's speed is read as it lets go (ms): one last frame that stood still never zeroes a flick. */
export const VELOCITY_WINDOW_MS = 80;
/** The name Android's system Back calls on the page (`PillNativePlugin.kt`): true when the page went back. */
export const NATIVE_BACK = "pillNativeBack";

/** What is on screen over the page and takes a Back itself: a modal sheet or dialog, a menu (as `ThreadLayout` reads them). */
const OVERLAYS = 'dialog[open], [aria-modal="true"], [role="alertdialog"], [role="menu"], [data-slot="menu-content"]';
/** A field being typed in (as `viewport.ts` and `Composer.tsx` read one). */
const FIELDS = 'input, textarea, select, [contenteditable]:not([contenteditable="false"]), [role="textbox"]';
/** Words typed in as they stand: every field of `FIELDS` but an `<input>`, whose type says (`takesWords`), and a `<select>`. */
const WORDS = 'textarea, [contenteditable]:not([contenteditable="false"]), [role="textbox"]';
/** Where a touch is never a swipe back: a field or a slider, a row whose actions are open, anything that says so. */
const KEEPS_TOUCH = `${FIELDS}, [role="slider"], [data-sw="open"], [data-no-swipe-back]`;
/** How long after a system Back's Escape an overlay still on screen is taken as one Escape does not close. */
export const CLOSE_CHECK_MS = 300;
/** How long an overlay Escape did not close is gone past by Back: one hidden and shown again later takes Escape again. */
export const UNCLOSED_TTL_MS = 3000;
/** What a finger moves along by itself, with no scroll of its own to read: a slider, a player's own controls. */
const SLIDES = 'input[type="range"], [role="slider"], video, audio';
/** A finger down this long (ms) before it moves is a held press: with words picked by it, its move picks more of them. */
export const HELD_PRESS_MS = 400;
/** A strip that scrolls sideways by its own say: a swipe begun on it is the strip's. */
const SCROLLS_X = "[data-scroll-x]";
/** The pane in front, which follows the finger. */
export const PANE = ".app.r27 > :is(.main, .th):not([data-parked])";
/** How long a spring after the finger lets go takes, at least and at most (ms). */
export const SPRING_MIN_MS = 140;
export const SPRING_MAX_MS = 320;
/** How long a committed swipe's pane is held at the edge, at most, for its Back to land (as `route.ts` `stepBy` waits). */
export const HOLD_MS = 1500;
/** On to the edge, and back home: each settles softly at its end. */
export const COMMIT_EASE = "cubic-bezier(0.22, 1, 0.36, 1)";
export const CANCEL_EASE = "cubic-bezier(0.25, 1, 0.5, 1)";

/**
 * How long the pane takes to spring the `distance` (px) left to go at the finger's `velocity` (px/ms) as it let go: the
 * time that speed would take, never under `SPRING_MIN_MS` nor over `SPRING_MAX_MS`, and nothing with less motion asked.
 */
export function springDuration(distance: number, velocity: number, reduced: boolean): number {
  if (reduced) return 0;
  const d = Math.abs(distance);
  const v = Math.abs(velocity);
  const ms = v > 0.01 ? d / v : SPRING_MAX_MS;
  return Math.round(Math.min(SPRING_MAX_MS, Math.max(SPRING_MIN_MS, ms)));
}

/** How far a swipe goes before it goes back when let go: about a quarter of the screen, 64px at least and 120px at most. */
export function armAt(width: number): number {
  return Math.min(120, Math.max(64, width * 0.26));
}

/** What a move from the edge is, `dx` to the right and `dy` down from where it began. */
export function readMove(dx: number, dy: number): "wait" | "swipe" | "scroll" {
  if (Math.abs(dx) < SLOP_PX && Math.abs(dy) < SLOP_PX) return "wait";
  return dx > 0 && dx >= Math.abs(dy) * 1.1 ? "swipe" : "scroll";
}

/** Whether a swipe let go `dx` to the right, moving at `speed` px/ms as it ended, goes back on a screen `width` wide. */
export function goesBack(dx: number, speed: number, width: number): boolean {
  return dx >= armAt(width) || (dx >= FLICK_MIN_PX && speed >= FLICK_SPEED);
}

/**
 * Whether this device swipes back from the edge: the iOS and Android apps, and a touch screen's browser, but never a
 * tab in iOS Safari, whose own edge swipe goes back a page already (two Backs for one swipe). A home-screen app there
 * has none, so it swipes.
 */
export function swipeBackWanted(kind: PlatformKind, nav: { userAgent: string; maxTouchPoints?: number; standalone?: boolean }, coarse: boolean): boolean {
  if (kind === "ios" || kind === "android") return true;
  if (kind !== "web" || !coarse) return false;
  return !onIos(nav) || nav.standalone === true;
}

/** Whether a browser is iOS's or iPadOS's (an iPad's says it is a Mac, one with a touch screen). */
function onIos(nav: { userAgent: string; maxTouchPoints?: number }): boolean {
  return /iPhone|iPad|iPod/.test(nav.userAgent) || (/Macintosh/.test(nav.userAgent) && (nav.maxTouchPoints ?? 0) > 1);
}

/**
 * Whether the browser may have a Back of its own on a sideways swipe begun anywhere, as Chrome does: a web page's, never
 * an app's web view, nor iOS (whose own is at the edge alone, and a home-screen app there has none).
 */
export function browserSwipesBack(kind: PlatformKind, nav: { userAgent: string; maxTouchPoints?: number }): boolean {
  return kind === "web" && !onIos(nav);
}

/** The sheets, dialogs and menus drawn on screen now, bottom first (document order: a menu in a sheet, or one put at
 * the end of the page over it, comes after it). One made inert is under a modal, whatever its place in the document (a
 * sheet put after the full screen a view in it went to, `inertAround`): never the top one, and never on screen
 * for a Back. */
function overlaysOpen(doc: Pick<Document, "querySelectorAll">): Element[] {
  return Array.from(doc.querySelectorAll(OVERLAYS)).filter((el) => el.getClientRects().length > 0 && !el.closest?.("[inert]"));
}

/** The top sheet, dialog or menu drawn on screen now: the one a Back closes first. */
export function overlayOpen(doc: Pick<Document, "querySelectorAll">): Element | null {
  return overlaysOpen(doc).at(-1) ?? null;
}

/**
 * Whether a strip stands at its start, within a pixel (the browser rounds a scroll): a move toward its start has nothing
 * of its own to scroll then. A right-to-left strip counts down from 0.
 */
function atStart(el: Element, rtl: boolean): boolean {
  const left = Number(el.scrollLeft) || 0;
  return rtl ? left >= -1 : left <= 1;
}

/** An element's own computed style, read safely: nothing for a fake, a node gone, or a view that cannot say. */
function styleOf(el: Element, view: Pick<Window, "getComputedStyle"> | null): { overflowX?: string; direction?: string } {
  try {
    return view?.getComputedStyle(el) ?? {};
  } catch {
    return {};
  }
}

/** Whether `el` is wider than its box: the cheap half of `scrollsX`, read before any computed style. */
function widerThanBox(el: Element): boolean {
  return el.scrollWidth > el.clientWidth + 1;
}

/** Whether a computed style lets a box scroll sideways under a finger: `overflow-x: auto | scroll`. */
function overflowScrolls(style: { overflowX?: string }): boolean {
  return style.overflowX === "auto" || style.overflowX === "scroll";
}

/**
 * Whether a touch's innermost node is a custom element whose insides cannot be seen from here: a host with no open
 * `shadowRoot` (a closed root, or one not yet attached). A composed path read outside a closed root stops at its host.
 */
function sealedHost(el: Element | undefined): boolean {
  if (!el) return false;
  const name = String((el as Element).localName ?? (el as Element).tagName ?? "").toLowerCase();
  return name.includes("-") && !(el as Element).shadowRoot;
}

/**
 * What a touch landed in, innermost first: its composed path where the event gives one (Pierre's code and diff views draw
 * their scroller in an open shadow root, so the event's target is the host and its `parentElement`s never reach it), else
 * the target's own ancestors. Elements only (the document, the window and shadow roots are left out).
 */
function touchedChain(target: Element | null, path?: readonly EventTarget[] | null): Element[] {
  const isEl = (n: unknown): n is Element => !!n && typeof (n as Element).scrollWidth === "number" && typeof (n as Element).closest === "function";
  if (path && path.length) return path.filter(isEl);
  const out: Element[] = [];
  for (let el: Element | null = target; el; el = el.parentElement) out.push(el);
  return out;
}

/**
 * Whether a touch beginning at `x` on `target` may be a swipe back: at the edge, and on nothing that keeps it. `x` is
 * from the edge the swipe comes in from: the left, or in a right-to-left page (`rtl`) the right. Every element the touch
 * landed in (`path`, its composed path, through open shadow roots) that scrolls sideways keeps it while scrolled away from
 * its start, read in its own direction; at its start a move toward it is nothing of the strip's, so it is the swipe's. A
 * strip marked `data-scroll-x` that fits its box (a narrow table, short code lines, a few chips) has nothing to keep, so
 * the swipe takes it, once the composed path shows everything in it. Without a composed path, or with the touch on a
 * custom element sealed from here (a closed shadow root), the strip's scroller may be out of sight: it keeps the touch,
 * as it always did, so an edge swipe never takes a code or diff view's sideways scroll. Widths are read before any
 * computed style: most of a path is no wider than its box.
 */
export function mayStart(x: number, target: Element | null, doc: Pick<Document, "querySelectorAll">, view: Pick<Window, "getComputedStyle"> | null = globalThis.window ?? null, rtl = false, path?: readonly EventTarget[] | null): boolean {
  if (x > EDGE_PX || overlayOpen(doc)) return false;
  if (!target?.closest) return true;
  if (target.closest(KEEPS_TOUCH)) return false;
  const chain = touchedChain(target, path);
  if (chain.some((el) => el.matches?.(KEEPS_TOUCH))) return false;
  const strip = target.closest(SCROLLS_X);
  // Innermost first: a scroller at or before the marked strip in the chain is the strip's own (in its light or shadow tree).
  const stripAt = strip ? chain.indexOf(strip) : -1;
  let seen = false;
  for (const [i, el] of chain.entries()) {
    if (!widerThanBox(el)) continue;
    const style = styleOf(el, view);
    if (!overflowScrolls(style)) continue;
    if (!atStart(el, style.direction ? style.direction === "rtl" : rtl)) return false;
    if (stripAt >= 0 && i <= stripAt) seen = true;
  }
  if (strip) {
    // Scrolled at all (more than the browser's rounding either way), it is read in its own direction.
    if (Math.abs(Number(strip.scrollLeft) || 0) > 1) {
      const style = styleOf(strip, view);
      if (!atStart(strip, style.direction ? style.direction === "rtl" : rtl)) return false;
    }
    // Nothing in it scrolls sideways: allowed when the whole touch can be seen, else kept.
    if (!seen && (!path?.length || sealedHost(chain[0]))) return false;
  }
  return true;
}

/** Whether a strip has anything left to scroll for a finger moving right (`way` 1) or left (-1), past a rounded pixel. */
function roomFor(el: Element, way: 1 | -1, rtl: boolean): boolean {
  const left = Number(el.scrollLeft) || 0;
  const most = el.scrollWidth - el.clientWidth;
  // From 0 up to `most`; right to left, from `-most` up to 0.
  const [from, to] = rtl ? [-most, 0] : [0, most];
  return way > 0 ? left > from + 1 : left < to - 1;
}

/** Whether a field holds words with a caret in them: a box to tick, a button, a colour or a `<select>` has a value and no caret. */
const takesWords = (el: Element): boolean => !!el.matches?.(WORDS) || (!!el.matches?.("input") && TYPED_INPUT_TYPES.has((el as HTMLInputElement).type));

/**
 * Whether something the touch landed in (`chain`, innermost first) moves by a finger going right (`way` 1) or left (-1):
 * a slider, a field being typed in with words in it (the finger moves its caret), or a strip with more to scroll that way.
 * Then the move is its own. A field's words past its box are no strip: no finger scrolls them.
 */
export function takesSideways(chain: readonly Element[], way: 1 | -1, rtl: boolean, doc: Pick<Document, "activeElement">, view: Pick<Window, "getComputedStyle"> | null): boolean {
  return chain.some((el) => {
    if (el.matches?.(SLIDES)) return true;
    if (takesWords(el) && el.contains?.(doc.activeElement) && ((el as HTMLInputElement).value ?? el.textContent)) return true;
    if (!widerThanBox(el)) return false;
    const style = styleOf(el, view);
    return overflowScrolls(style) && roomFor(el, way, style.direction ? style.direction === "rtl" : rtl);
  });
}

/** Whether a page zoomed in has more of itself past the edge a finger going right (`way` 1) or left (-1) pans from, past a rounded pixel. */
function pansSideways(way: 1 | -1, doc: Document, view: Window | null): boolean {
  const seen = view?.visualViewport;
  if (!seen || !(seen.scale > 1)) return false;
  return way > 0 ? seen.offsetLeft > 1 : seen.offsetLeft + seen.width < doc.documentElement.clientWidth - 1;
}

/** Whether a sideways move is too far down or up to be a browser's Back, which wants about two across for each one down. */
function aslant(across: number, down: number): boolean {
  return down >= SLOP_PX && across < down * 2;
}

/** What `read` says, or false should it throw: a swipe never breaks on a question it asks. */
function safely(read: () => boolean): boolean {
  try {
    return read() === true;
  } catch {
    return false;
  }
}

/** Whether the page asks for less motion. */
function reducedMotion(view: Pick<Window, "matchMedia"> | null | undefined): boolean {
  return !!view && lessMotion(view);
}

/** Whether the page reads right to left. */
function isRtl(doc: Document): boolean {
  const root = (doc as Partial<Document>).documentElement;
  if (!root) return false;
  if (root.dir === "rtl" || doc.body?.dir === "rtl") return true;
  try {
    return doc.defaultView?.getComputedStyle(root).direction === "rtl";
  } catch {
    return false;
  }
}

/** The list's parts under the pane: its head, the projects' row and the column. */
const UNDER = ["sh", "rail", "col"];

/**
 * A pane following the finger: where it is drawn, how wide, and how to move it, spring it and put it back. What moves is
 * found once, as the swipe begins; each frame writes `transform` and `opacity` on those alone, which the compositor
 * takes with no style or layout of the page's.
 */
interface Track {
  app: HTMLElement;
  pane: HTMLElement;
  scrim: HTMLElement;
  /** The window-sized sheet the pane rides on, on a phone. */
  plate: HTMLElement | null;
  /** The sheet's lift: a strip of shadow along its leading edge, moving with it and gone by the time it is. */
  lift: HTMLElement;
  /** What is under the pane, in step (a peek alone): the list, and the dock where only the list has it. */
  under: HTMLElement[];
  width: number;
  /** Right to left: the pane goes left. */
  rtl: boolean;
  /** How far the finger last put it, drawn or about to be. */
  x: number;
  /** A frame asked for and not drawn yet: gives it up. */
  drop: (() => void) | null;
  /** Told the list under the pane is drawn (`true`) and put away again (`false`): only for a peek (`peekSide`). */
  onPeek?: (on: boolean) => void;
  /** Puts out the row lit in the list under the pane: the one the screen was opened from. */
  unlight?: () => void;
}

/**
 * The pane in front, made ready to follow the finger: none where there is no shell drawn (a page with no app, a unit
 * test's), where it is not on screen (the phone's sidebar open over it), or with less motion asked. `onPeek`: Back goes
 * to the list drawn under the pane (`data-swb-peek="side"`), told once it is drawn and before the frame is painted, so
 * it is put back where it was scrolled before it is seen. `leftRow`: whose row in that list is lit meanwhile.
 */
function trackPane(doc: Document, rtl: boolean, onPeek?: (on: boolean) => void, leftRow?: () => string | null): Track | null {
  if (typeof doc.querySelectorAll !== "function" || typeof doc.createElement !== "function") return null;
  if (reducedMotion(doc.defaultView)) return null;
  const pane = Array.from(doc.querySelectorAll<HTMLElement>(PANE)).find((el) => el.getClientRects().length > 0) ?? null;
  const app = pane?.parentElement ?? null;
  if (!pane || !app) return null;
  const box = pane.getBoundingClientRect();
  if (!(box.width > 0)) return null;
  const scrim = doc.createElement("div");
  scrim.className = "u-swb-scrim";
  scrim.setAttribute("aria-hidden", "true");
  // On a tablet the dimmed room is the pane's own: the sidebar beside it stays as it is.
  scrim.style.setProperty("--swb-l", `${box.left}px`);
  scrim.style.setProperty("--swb-w", `${box.width}px`);
  // On a phone the pane rides on a sheet the size of the window, so the status bar's strip and the foot go with it.
  const onPhone = app.classList?.contains?.("phn") === true;
  let plate: HTMLElement | null = null;
  // The sheet's shadow is a strip of its own beside its leading edge: one of the whole sheet is a screenful blurred, and
  // it could not fade without the sheet.
  const lift = doc.createElement("div");
  lift.className = "u-swb-lift";
  lift.setAttribute("aria-hidden", "true");
  if (!onPhone) {
    lift.style.setProperty("--swb-lt", `${box.top}px`);
    lift.style.setProperty("--swb-lh", `${box.height}px`);
    lift.style.setProperty("--swb-le", `${rtl ? box.left + box.width : box.left}px`);
  } else if (rtl) lift.style.setProperty("--swb-le", "100%");
  app.append(scrim);
  app.append(lift);
  if (onPhone && typeof app.insertBefore === "function") {
    plate = doc.createElement("div");
    plate.className = "u-swb-plate";
    plate.setAttribute("aria-hidden", "true");
    app.insertBefore(plate, pane);
  }
  if (onPeek) app.dataset.swbPeek = "side";
  // Read before the peek is told, which brings the list's dock up: a dock on screen now is both screens' and stands still
  // over the sheet; else it is the list's alone, and comes in with it, under the sheet.
  const own = !!onPeek && onPhone && !app.classList.contains("dock");
  if (own) app.dataset.swbDock = "under";
  app.dataset.swbActive = "drag";
  if (rtl) app.dataset.swbRtl = "";
  // Its box as the swipe began, held while it moves: on a phone the list drawn under it would take rows of the grid the
  // pane stood in alone (swipe-back.css holds it there).
  pane.style.setProperty("--swb-pt", `${box.top}px`);
  pane.style.setProperty("--swb-pl", `${box.left}px`);
  pane.style.setProperty("--swb-pw", `${box.width}px`);
  pane.style.setProperty("--swb-ph", `${box.height}px`);
  pane.dataset.swbPane = "";
  // The list drawn under the pane (and the pane out of its grid) first, then told: the list is laid out in its own box by
  // the time it puts back where it was scrolled (`sidebarScroll.ts`, at once inside `onPeek`), so no frame shows it at
  // its top.
  // A peek that cannot be told is no reason to strand the track: it is still taken off as any other is.
  try {
    onPeek?.(true);
  } catch (err) {
    console.error("A swipe back's peek could not be told:", err);
  }
  // Once the list is drawn: its rows are there to be found.
  let unlight: (() => void) | undefined;
  try {
    if (onPeek && leftRow) unlight = lightLeftRow(app, leftRow());
  } catch (err) {
    console.error("A swipe back's row could not be lit:", err);
  }
  const parts = own ? [...UNDER, "u-dock"] : UNDER;
  const under = onPeek ? Array.from(app.children).filter((el): el is HTMLElement => parts.some((c) => el.classList?.contains(c))) : [];
  // A sheet as wide as the window goes as far as the window is wide: on its side a phone's cutout leaves the pane narrower,
  // and as far as its own width alone the sheet would stop short of the edge.
  const width = plate ? doc.defaultView?.innerWidth || box.width : box.width;
  const t: Track = { app, pane, scrim, plate, lift, under, width, rtl, x: 0, drop: null, ...(onPeek ? { onPeek } : {}), ...(unlight ? { unlight } : {}) };
  // Where it starts from, in the same turn: the list is never painted out of step with the pane.
  drawTrack(t);
  return t;
}

/**
 * How much of the sheet's lift is left with `gone` of its way behind it (0 home, 1 off the window): whole for most of the
 * way, so its edge stays crisp under the finger, and none at the end, so nothing is seen to go as the track comes off.
 */
export const liftAt = (gone: number): number => Math.round((1 - gone ** 3) * 1000) / 1000;

/** Draws the track where it is (`x`): the pane on its sheet 1:1, what is under it in step, the room clearing. */
function drawTrack(t: Track): void {
  const gone = t.x / t.width;
  const way = t.rtl ? -1 : 1;
  const px = (n: number) => `translate3d(${Math.round(n * 100) / 100 || 0}px,0,0)`;
  const sheet = px(way * t.x);
  for (const el of [t.plate, t.pane, t.lift]) el?.style.setProperty("transform", sheet);
  t.lift.style.setProperty("opacity", String(liftAt(gone)));
  t.scrim.style.setProperty("opacity", String(Math.round((1 - gone) * 1000) / 1000));
  // The same distance for every part, whatever its own width, so the list and its dock move as one sheet.
  const under = px(-way * POP_PARALLAX * (t.width - t.x));
  for (const el of t.under) el.style.setProperty("transform", under);
}

/** Puts the pane `x` px aside (toward the edge it leaves by), at once. */
function moveTrack(t: Track, x: number): void {
  t.drop?.();
  t.drop = null;
  t.x = Math.max(0, Math.min(t.width, x));
  drawTrack(t);
}

/** Puts the pane `x` px aside on the next frame: a finger heard more than once a frame is drawn once, where it is. */
function followTrack(t: Track, x: number, view: Window | null): void {
  if (typeof view?.requestAnimationFrame !== "function") return moveTrack(t, x);
  t.x = Math.max(0, Math.min(t.width, x));
  if (t.drop) return;
  let off = false;
  const id = view.requestAnimationFrame(() => {
    if (off) return;
    t.drop = null;
    drawTrack(t);
  });
  t.drop = () => {
    off = true;
    view.cancelAnimationFrame?.(id);
  };
}

/** What is drawn moves over `ms` with `ease` from now on (a spring), or at once (`null`). */
function easeTrack(t: Track, spring: { ms: number; ease: string } | null): void {
  const over = (props: string[]) => props.map((k) => `${k} ${spring!.ms}ms ${spring!.ease}`).join(",");
  const put = (el: HTMLElement | null, ...props: string[]) => {
    if (spring) el?.style.setProperty("transition", over(props));
    else el?.style.removeProperty("transition");
  };
  for (const el of [t.pane, t.plate, ...t.under]) put(el, "transform");
  put(t.lift, "transform", "opacity");
  put(t.scrim, "opacity");
}

/** Whether the list the pane was over is the screen now: Back has landed on it. */
const landedSide = (t: Track): boolean => !!t.onPeek && t.app.classList?.contains("side") === true;

/** Takes off all a track put on the page, at once. */
function dropTrack(t: Track): void {
  t.drop?.();
  t.drop = null;
  delete t.app.dataset.swbActive;
  delete t.app.dataset.swbPeek;
  delete t.app.dataset.swbDock;
  delete t.app.dataset.swbRtl;
  delete t.pane.dataset.swbPane;
  for (const k of ["--swb-pt", "--swb-pl", "--swb-pw", "--swb-ph"]) t.pane.style.removeProperty(k);
  // The dock and the list outlive the swipe: nothing of it is left on them.
  for (const el of [t.pane, ...t.under]) for (const k of ["transition", "transform"]) el.style.removeProperty(k);
  t.scrim.remove();
  t.plate?.remove();
  t.lift.remove();
  t.unlight?.();
  t.onPeek?.(false);
}

/** What takes a system Back before the app does, latest first: a part of a screen with a step back of its own. */
const holders: { el: () => Element | null | undefined; back: () => boolean }[] = [];

/**
 * Gives `back` a system Back before the app's own, while `el` is on screen: `true` when it took it (a file open in an
 * archive goes back to the archive's list). A Back alone, never a move elsewhere (a notification's tap), which a leave
 * guard could not tell apart. A sheet or a menu open over it still closes first. Says how to stop.
 */
export function holdSystemBack(el: () => Element | null | undefined, back: () => boolean): () => void {
  const mine = { el, back };
  holders.push(mine);
  return () => {
    const i = holders.indexOf(mine);
    if (i >= 0) holders.splice(i, 1);
  };
}

/** Whether one of them took it: only one on screen, live, and in the top overlay where there is one. */
function heldBack(overlay: Element | null): boolean {
  for (const h of [...holders].reverse()) {
    const el = h.el();
    if (!el || !onScreen(el) || el.closest("[inert]") || (overlay && !overlay.contains(el))) continue;
    if (h.back()) return true;
  }
  return false;
}

/** An overlay a system Back's Escape left on screen: the next Back within `UNCLOSED_TTL_MS` goes past it (`systemBack`). */
let unclosed: { el: Element } | null = null;
/** The pane swiped away is gone: taken off the page, or a thread's, kept there out of sight for coming back to. */
const offPage = (el: Element) => el.isConnected === false || el.hasAttribute?.("data-parked") === true;
const onScreen = (el: Element) => el.isConnected !== false && el.getClientRects().length > 0;

/**
 * Android's system Back (`PillNativePlugin.kt`): a sheet, a dialog or a menu on screen is closed as Escape closes it,
 * with a field being typed in it let go first (a sheet keeps what is typed, and ignores Escape, while typing); else the
 * app's one Back. Most overlays close on the page's next turn, not at once, so a Back is taken as closing one; one still
 * on screen a moment later is one Escape does not close, and the next Back goes past it, to the app's one Back (a move
 * closes what was open over the screen). False when there is nowhere to go back to, so Android puts the app in the
 * back as it does.
 */
export function systemBack(doc: Document, back: () => boolean, after: (ms: number, fn: () => void) => void = (ms, fn) => void setTimeout(fn, ms)): boolean {
  const open = overlaysOpen(doc);
  const overlay = open.at(-1) ?? null;
  if (heldBack(overlay)) return true;
  if (overlay && overlay !== unclosed?.el) {
    unclosed = null;
    const typing = doc.activeElement as HTMLElement | null;
    if (typing && overlay.contains(typing) && typing.matches?.(FIELDS)) typing.blur?.();
    const at = doc.activeElement && overlay.contains(doc.activeElement) ? doc.activeElement : overlay;
    at.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", code: "Escape", bubbles: true, cancelable: true }));
    if (!onScreen(overlay)) return true;
    after(CLOSE_CHECK_MS, () => {
      // Still on screen, and nothing else closed in its place: an overlay Escape does not close, gone past for a while.
      if (!onScreen(overlay) || overlaysOpen(doc).length < open.length) return;
      const mark = { el: overlay };
      unclosed = mark;
      after(UNCLOSED_TTL_MS, () => {
        if (unclosed === mark) unclosed = null;
      });
    });
    return true;
  }
  unclosed = null;
  return back();
}

export interface SwipeBackOptions {
  /** The app's one Back; false when it went nowhere. */
  back(): boolean;
  /** Whether Back goes anywhere now: a swipe shows itself only then. False: the swipe is held from the browser's own Back. */
  can(): boolean;
  /** Whether the browser has a Back of its own on a sideways swipe anywhere (`browserSwipesBack`), held where `can` is false. */
  browserBack?: boolean;
  /** A light tap as the swipe crosses the mark (either way). */
  haptic?(): void;
  doc?: Document;
  /** Runs `fn` after `ms` (a spring's end, should its `transitionend` never come). */
  after?: (ms: number, fn: () => void) => void;
  /**
   * Whether Back goes to the list the phone's drawer holds (the project's own page, the sidebar beside it): only then
   * does the pane follow the finger over it. False: Back goes to another screen, so nothing is drawn under the finger
   * but the edge's mark saying where (`label`), and Back is at once. Left out: the pane follows the finger, its mark
   * drawn beside it (a unit test's page).
   */
  peekSide?(): boolean;
  /** Where Back goes, in a word or a title ("Inbox"): the edge's mark says it. */
  label?(): string;
  /** The list under the pane is about to be drawn (`true`) and is put away again (`false`). */
  onPeek?(on: boolean): void;
  /** The thread or outcome on screen, by the id its row in that list has (`data-row-id`): lit under the pane. Null: none. */
  leftRow?(): string | null;
}

/** Makes a swipe in from the left edge go back; the returned function undoes it. */
export function installSwipeBack(opts: SwipeBackOptions): () => void {
  const doc = opts.doc ?? document;
  const view = doc.defaultView;
  let id: number | null = null;
  /** `stay`: a swipe where Back goes nowhere, kept from the browser and otherwise nothing. */
  let mode: "maybe" | "swipe" | "stay" | null = null;
  /** Whether Back went anywhere as the finger came down (`can`). */
  let goes = false;
  /**
   * A touch that is no swipe back, where Back goes nowhere: its sideways move is held from the browser's own Back.
   * `on`: it is being held.
   */
  let guard: { id: number; x: number; y: number; t: number; rtl: boolean; chain: Element[]; on: boolean } | null = null;
  let x0 = 0;
  let y0 = 0;
  let dx = 0;
  /** The finger's way along the swipe over the last `VELOCITY_WINDOW_MS`: `dx` and when. */
  let samples: Array<{ dx: number; t: number }> = [];
  let armed = false;
  let rtl = false;
  let mark: HTMLElement | null = null;
  /** The pane following the finger, while a swipe is under way and as it springs. */
  let track: Track | null = null;
  /** Each spring's own number: a spring overtaken (a new touch, the swipe undone) does nothing at its end. */
  let gen = 0;
  /** A spring under way: ends it now (as if its time had run out). */
  let finishSpring: (() => void) | null = null;
  /** A Back gone out and not landed yet, its pane held at the edge (`holdTrack`): ends the hold now. */
  let held: (() => void) | null = null;
  const after = opts.after ?? ((ms: number, fn: () => void) => void setTimeout(fn, ms));
  const width = () => view?.innerWidth ?? 390;
  const sample = (at: number, t: number) => {
    samples.push({ dx: at, t });
    while (samples.length > 2 && t - samples[0]!.t > VELOCITY_WINDOW_MS) samples.shift();
  };
  /** The finger's speed (px/ms, toward Back) over the last `VELOCITY_WINDOW_MS`. */
  const speedNow = (): number => {
    const a = samples[0];
    const b = samples.at(-1);
    if (!a || !b || b.t <= a.t) return 0;
    return (b.dx - a.dx) / (b.t - a.t);
  };

  /** The mark's chevron, the app's own Back: the kit's class, for `.ic` is drawn inside the app alone and this is on the body. */
  const chevron = (): SVGSVGElement => {
    const svg = doc.createElementNS(SVG, "svg");
    svg.setAttribute("class", "u-ic");
    svg.setAttribute("aria-hidden", "true");
    const turn = turns("i-back");
    if (turn !== undefined) svg.setAttribute("data-turns", turn);
    const use = doc.createElementNS(SVG, "use");
    use.setAttribute("href", "#i-back");
    svg.append(use);
    return svg;
  };
  const draw = () => {
    // The pane following the finger over the list Back goes to says it all: no mark over it.
    if (track?.onPeek) return;
    if (!mark) {
      mark = doc.createElement("div");
      mark.className = "u-swb";
      mark.setAttribute("aria-hidden", "true");
      mark.style.setProperty("--swb-y", `${y0}px`);
      if (rtl) mark.dataset.rtl = "";
      mark.append(chevron());
      const said = (() => {
        try {
          return opts.label?.().trim() ?? "";
        } catch {
          return "";
        }
      })();
      if (said) {
        mark.dataset.label = "";
        const words = doc.createElement("span");
        words.className = "u-swb-l";
        words.textContent = said;
        mark.append(words);
      }
      doc.body.append(mark);
    }
    mark.style.setProperty("--swb-p", String(Math.min(1, dx / armAt(width()))));
    if (armed) mark.dataset.armed = "";
    else delete mark.dataset.armed;
  };
  const undraw = () => {
    const m = mark;
    mark = null;
    if (!m) return;
    m.dataset.out = "";
    setTimeout(() => m.remove(), 180);
  };
  const reset = () => {
    id = null;
    mode = null;
    dx = 0;
    samples = [];
    armed = false;
    moves.want(false);
    undraw();
  };
  /**
   * Springs the pane following the finger on to the edge (`commit`, then Back) or home, over `ms`, then takes off all
   * it put on the page in the same frame Back draws the screen behind. Ends at the pane's `transitionend`, or `ms` and a
   * little later should that never come; once, and never for a spring overtaken since.
   */
  const spring = (t: Track, commit: boolean, ms: number) => {
    const mine = ++gen;
    let done = false;
    const finish = () => {
      if (done) return;
      done = true;
      if (finishSpring === finish) finishSpring = null;
      t.pane.removeEventListener("transitionend", onEnd);
      if (mine !== gen || !commit) return dropTrack(t);
      // The app's Back puts its screen up in its own turn, and the history lands a moment later (`history.go(-1)`, then
      // `hashchange`): the screen left stays at the edge until it is off the page, never drawn back in place for a frame.
      const loc = view?.location;
      const was = loc?.hash;
      // The finger carried the pane off already: the Back it goes is never slid again (Wave N9b, `route.ts`).
      markSwipeBackCommitted();
      const went = opts.back();
      if (!went) clearSwipeBackCommit();
      // Landed already (a Back that draws its screen in the same turn): nothing to hold, not a frame.
      if (went && landedSide(t)) return dropTrack(t);
      if (went && loc && loc.hash === was && !offPage(t.pane)) return holdTrack(t, was);
      dropTrack(t);
    };
    const onEnd = (e: Event) => {
      if (e.target === t.pane && (e as TransitionEvent).propertyName === "transform") finish();
    };
    finishSpring = finish;
    t.app.dataset.swbActive = "settle";
    // Where the finger left it, drawn now should its frame still be to come, and read once, so the spring runs from
    // there rather than jumping.
    moveTrack(t, t.x);
    t.pane.addEventListener("transitionend", onEnd);
    t.pane.getBoundingClientRect();
    easeTrack(t, { ms, ease: commit ? COMMIT_EASE : CANCEL_EASE });
    moveTrack(t, commit ? t.width : 0);
    after(ms + 60, finish);
  };
  /**
   * Holds a committed swipe's pane at the edge until the screen Back goes to has taken its place. The router puts that
   * screen up before it asks the history to step (`route.ts` `stepBy`), drawn a moment after this turn: the list it was
   * over is the screen (`.side`), or the pane leaves the page, by the next frame, before it is painted, and the hold is
   * over, mostly well before the history lands. Where the pane is kept (a page of Settings to another), it is let go of a
   * frame after the step's `hashchange`, or its `popstate` where the address is still `was` (a step that brings no
   * `hashchange`); at `HOLD_MS` whatever comes. No swipe begins meanwhile.
   */
  const holdTrack = (t: Track, was: string | undefined) => {
    t.app.dataset.swbActive = "hold";
    easeTrack(t, null);
    moveTrack(t, t.width);
    let done = false;
    const frame = (fn: () => void) => {
      if (typeof view?.requestAnimationFrame === "function") view.requestAnimationFrame(() => fn());
      else after(16, fn);
    };
    const end = () => {
      if (done) return;
      done = true;
      if (held === end) held = null;
      view?.removeEventListener?.("hashchange", landed);
      view?.removeEventListener?.("popstate", popped);
      dropTrack(t);
    };
    const landed = () => (landedSide(t) ? end() : frame(end));
    // A new address is the `hashchange`'s to land; the same one never brings one.
    const popped = () => {
      if (landedSide(t) || view?.location?.hash === was) landed();
    };
    const watch = () => {
      if (done) return;
      if (offPage(t.pane) || landedSide(t)) return end();
      frame(watch);
    };
    held = end;
    view?.addEventListener?.("hashchange", landed);
    view?.addEventListener?.("popstate", popped);
    frame(watch);
    after(HOLD_MS, end);
  };
  const touchOf = (e: TouchEvent) => {
    for (const t of Array.from(e.changedTouches)) if (t.identifier === id) return t;
    return null;
  };
  // The click a swipe's release may make lands on whatever is under the finger: it is no tap. Taken back after 400ms, on
  // the click itself, or as the swipe back is undone.
  let unswallow: (() => void) | null = null;
  const swallowClick = () => {
    unswallow?.();
    const stop = (ev: Event) => {
      ev.stopPropagation();
      ev.preventDefault();
      unswallow?.();
    };
    const timer = setTimeout(() => unswallow?.(), 400);
    unswallow = () => {
      clearTimeout(timer);
      doc.removeEventListener("click", stop, { capture: true });
      unswallow = null;
    };
    doc.addEventListener("click", stop, { capture: true });
  };

  /** The touch held is let go of: its moves are listened for no more, but for a swipe's own. */
  const unguard = () => {
    guard = null;
    if (!mode) moves.want(false);
  };
  /** The same, as its finger lifts or is taken. */
  const lifted = (e: TouchEvent) => {
    if (guard && Array.from(e.changedTouches).some((t) => t.identifier === guard?.id)) unguard();
  };
  /** Holds a sideways move from the browser's own Back, while it is one and nothing under the finger moves by it. */
  const hold = (e: TouchEvent) => {
    const g = guard;
    const t = g && Array.from(e.changedTouches).find((c) => c.identifier === g.id);
    if (!g || !t) return;
    const across = Math.abs(t.clientX - g.x);
    const down = Math.abs(t.clientY - g.y);
    if (!g.on) {
      const read = readMove(across, down);
      if (read === "wait") return;
      const way = t.clientX > g.x ? 1 : -1;
      // Rightward is a browser's Back; in a page that reads right to left leftward is held too, as the app's own is there.
      const back = way > 0 || g.rtl;
      const picking = () => e.timeStamp - g.t > HELD_PRESS_MS && doc.getSelection?.()?.isCollapsed === false;
      if (!back || read === "scroll" || picking() || pansSideways(way, doc, view) || takesSideways(g.chain, way, g.rtl, doc, view)) return unguard();
      g.on = true;
    }
    // A scroll begun askew: the page's again.
    if (aslant(across, down)) return unguard();
    if (e.cancelable) e.preventDefault();
  };

  const start = (e: TouchEvent) => {
    unguard();
    // A swipe whose finger is gone with no end heard (its target taken out of the page under it): let go now, or no
    // touch would ever begin another.
    // Android's web view numbers each first finger 0 again, so a new touch with the swipe's own id is that one gone too.
    if (mode && (Array.from(e.changedTouches).some((t) => t?.identifier === id) || !Array.from(e.touches).some((t) => t?.identifier === id))) release();
    if (e.touches.length !== 1) return void (mode && release());
    const t = e.changedTouches[0];
    if (!t || mode) return;
    // A spring still under way ends now: its Back (or its way home) is done before another swipe begins.
    finishSpring?.();
    // A Back gone out and not landed: the screen it leaves is no swipe's.
    if (held) return;
    const guarded = () => {
      if (!opts.browserBack || opts.can()) return;
      const chain = touchedChain(e.target as Element | null, typeof e.composedPath === "function" ? e.composedPath() : null);
      guard = { id: t.identifier, x: t.clientX, y: t.clientY, t: e.timeStamp, rtl: isRtl(doc), chain, on: false };
      moves.want(true);
    };
    // Near neither edge: never a swipe back, and no style read for which way the page reads.
    if (t.clientX > EDGE_PX && width() - t.clientX > EDGE_PX) return guarded();
    rtl = isRtl(doc);
    const fromEdge = rtl ? width() - t.clientX : t.clientX;
    const path = typeof e.composedPath === "function" ? e.composedPath() : null;
    if (!mayStart(fromEdge, e.target as Element | null, doc, view, rtl, path)) return guarded();
    goes = opts.can();
    // A screen still sliding in, or a file still growing (Wave N9b), is put where it lands: the finger takes the screen
    // as it stands.
    if (goes) cancelSpatialTransitions();
    id = t.identifier;
    mode = "maybe";
    moves.want(true);
    x0 = t.clientX;
    y0 = t.clientY;
    samples = [{ dx: 0, t: e.timeStamp }];
  };
  /** The swipe let go of with no Back: the pane springs home, if one follows the finger. */
  const release = () => {
    const t = track;
    // Read before the swipe is let go of: reset clears both.
    const ms = springDuration(Math.max(0, dx), speedNow(), false);
    track = null;
    reset();
    if (t) spring(t, false, ms);
  };
  const move = (e: TouchEvent) => {
    if (guard) return hold(e);
    if (id === null || !mode) return;
    const t = touchOf(e);
    if (!t) return;
    dx = t.clientX - x0;
    // In a right-to-left page the swipe comes in from the right: leftward is its way.
    if (rtl) dx = -dx;
    if (mode === "maybe") {
      const read = readMove(dx, t.clientY - y0);
      if (read === "wait") return;
      if (read === "scroll") return reset();
      mode = goes ? "swipe" : "stay";
      // The pane follows the finger only over the list Back goes to; to any other screen, the mark alone.
      const peeking = goes && (opts.peekSide ? safely(opts.peekSide) : true);
      track = peeking ? trackPane(doc, rtl, opts.peekSide ? opts.onPeek ?? (() => {}) : undefined, opts.leftRow) : null;
    }
    if (e.cancelable) e.preventDefault();
    if (mode === "stay") return;
    sample(dx, e.timeStamp);
    const now = dx >= armAt(width());
    if (now !== armed) {
      armed = now;
      opts.haptic?.();
    }
    if (track) followTrack(track, dx, view);
    draw();
  };
  const end = (e: TouchEvent) => {
    lifted(e);
    const lift = id === null ? null : touchOf(e);
    if (!lift) return;
    const was = mode;
    // Where it let go counts too, read the same way as the moves before it.
    if (was === "swipe") sample(rtl ? x0 - lift.clientX : lift.clientX - x0, e.timeStamp);
    const speed = speedNow();
    const back = was === "swipe" && goesBack(dx, speed, width());
    const t = track;
    const left = t ? t.width - Math.max(0, Math.min(t.width, dx)) : 0;
    const gone = Math.max(0, dx);
    const v = speed;
    track = null;
    reset();
    if (was !== "swipe") return;
    swallowClick();
    // No pane follows the finger (none drawn, or less motion asked): Back at once.
    if (!t) {
      if (back) opts.back();
      return;
    }
    if (back) spring(t, true, springDuration(left, v, false));
    else spring(t, false, springDuration(gone, v, false));
  };
  const cancel = (e: TouchEvent) => {
    lifted(e);
    if (id !== null && touchOf(e)) release();
  };

  doc.addEventListener("touchstart", start, { capture: true, passive: true });
  // Not passive: once a move is the swipe, the page under it must not scroll. Only while a touch may be one, where that
  // is soon enough (`touchMoves.ts`), so no other scroll waits for it.
  const moves = touchMoves(doc, move, { capture: true, late: refusesLate(view?.navigator?.userAgent) });
  doc.addEventListener("touchend", end, { capture: true });
  doc.addEventListener("touchcancel", cancel, { capture: true });
  return () => {
    doc.removeEventListener("touchstart", start, { capture: true });
    doc.removeEventListener("touchend", end, { capture: true });
    doc.removeEventListener("touchcancel", cancel, { capture: true });
    unswallow?.();
    // Undone mid-swipe or mid-spring: nothing it put on the page stays, and no Back comes after.
    gen++;
    finishSpring?.();
    held?.();
    if (track) dropTrack(track);
    track = null;
    reset();
    moves.stop();
  };
}

/** Gives Android's system Back its way into the page (`NATIVE_BACK`); the returned function takes it away. */
export function installSystemBack(win: Window, back: () => boolean): () => void {
  const w = win as unknown as Record<string, unknown>;
  const fn = () => {
    try {
      return back() === true;
    } catch {
      return false;
    }
  };
  w[NATIVE_BACK] = fn;
  return () => {
    if (w[NATIVE_BACK] === fn) delete w[NATIVE_BACK];
  };
}
