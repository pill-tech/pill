// The sidebar's width, on a desktop or tablet: its edge drags it wider or narrower, and pushed in well past its
// narrowest it folds away; folded, a strip on the window's start edge (its right, right to left) pulls it out again
// (or a click on it, or Cmd/Ctrl with a backslash). Until the member sets a width (or after a double-click on the edge, or 0 on it, forgets it), the
// column takes a fifth of the window and follows it as it is resized. A phone keeps its drawer. The pure part is
// `sidebarResize.ts`.
//
// A file Expanded (`deliverables/expandedFocus.ts`) holds the column folded for focus while it is (`holdSidebarFocus`): the
// canvas takes the window. The hold is ephemeral: it never writes the kept fold (`COLLAPSED_KEY`), the edge, the strip
// and Cmd/Ctrl+\ only peek the column out or put it away again meanwhile, and once the last hold is let go (Back, the
// file left any way) the column is as the member last kept it.

import { Show, createSignal, onCleanup, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import "../i18n/catalogs/en/shell";
import { t } from "../i18n/t";
import { getPlatform } from "../platform";
import { phone } from "../route";
import { Ic } from "../ui";
import {
  CLICK_SLOP,
  MIN_COL_W,
  TOUCH_FLICK_IDLE_MS,
  TOUCH_PULL_OPEN_DX,
  clampSidebarWidth,
  clearSidebarWidth,
  columnTakes,
  defaultSidebarWidth,
  edgeDelta,
  edgeDrag,
  edgePull,
  isTouchTap,
  isToggleShortcut,
  loadSidebar,
  maxSidebarWidth,
  pullNudge,
  pullRelease,
  pullX,
  pullSlop,
  pullSpeed,
  saveSidebarCollapsed,
  saveSidebarWidth,
  splitterKey,
  touchPullOpens,
} from "./sidebarResize";
import { DragShield, shieldHolder } from "./dragShield";
import { sidebarKeys } from "./keyHints";
import { isTypingActive } from "./typing";
import { glidePanes } from "../kit/motion";
import { installHoldToggle } from "./shortcuts";

const store = (): Storage | null => {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
};

const kept = loadSidebar(store());
/**
 * The width the member chose, kept while folded and drawn narrower only while the window is too narrow for it; null
 * while none is chosen, when the column takes the window's default.
 */
const [chosen, setChosen] = createSignal<number | null>(kept.width, { ownedWrite: true });
const [collapsed, setCollapsed] = createSignal(kept.collapsed, { ownedWrite: true });
/** The hosts of a file that may be Expanded, each saying whether it is now (`holdSidebarFocus`). */
const [focusHolders, setFocusHolders] = createSignal<ReadonlyArray<() => boolean>>([], { ownedWrite: true });
/** How many Expanded files hold the column folded for focus now (one at a time but for a moment between two). */
const focusHolds = (): number => focusHolders().filter((on) => on()).length;
/** Under a focus hold: the member peeked the column out (the edge strip, its key, the bar's toggle). Never kept. */
const [focusPeek, setFocusPeek] = createSignal(false, { ownedWrite: true });
/** Folded as drawn now, a drag aside: a focus hold folds it unless peeked out; else the member's kept fold. */
const folded = (): boolean => (focusHolds() > 0 ? !focusPeek() : collapsed());

/**
 * Holds the column folded while `on` says a file is Expanded (non-phone: a phone keeps its drawer, `sidebarOff`): read as
 * the column is drawn, so it folds and comes back in the frame the file does. Returns the release; with the last hold
 * gone the column is as the member kept it. Never written to `localStorage`.
 */
export function holdSidebarFocus(on: () => boolean = () => true): () => void {
  const mine = () => on();
  setFocusHolders((all) => [...all, mine]);
  let held = true;
  return () => {
    if (!held) return;
    held = false;
    const left = untrack(focusHolders).filter((other) => other !== mine && untrack(other)).length;
    setFocusHolders((all) => all.filter((other) => other !== mine));
    if (left === 0) setFocusPeek(false);
  };
}

/** Puts a peek away once no file holds the column: the next one Expanded folds it afresh. */
export function dropSidebarPeek(): void {
  if (untrack(focusHolds) === 0) setFocusPeek(false);
}

/** A focus hold is in force now (an Expanded file is mounted). */
export const sidebarFocusHeld = (): boolean => focusHolds() > 0;
const [vw, setVw] = createSignal(typeof window === "undefined" ? 1440 : window.innerWidth, { ownedWrite: true });

/**
 * What the wide frame keeps left and right of a phone's notch on its side (`--u-safe-l` + `--u-safe-r`, the device's
 * `env(safe-area-inset-left/right)`), read from a 0x0 probe as the frame reads it: 0 on a desktop and an iPad. The
 * column's widest leaves the main pane its 320px past them (#24805 N5). One probe, made on the first read and left in
 * the page: a press measures again, and adding and taking away an element on every press would restyle the page under
 * the drag it starts (waves/active #30331).
 */
let probe: HTMLDivElement | null = null;
function measureSides(): number {
  if (typeof document === "undefined" || !document.body) return 0;
  if (!probe) {
    probe = document.createElement("div");
    probe.setAttribute("aria-hidden", "true");
    probe.style.cssText =
      "position:fixed;top:0;left:0;width:0;height:0;visibility:hidden;pointer-events:none;padding-inline:var(--u-safe-l, env(safe-area-inset-left, 0px)) var(--u-safe-r, env(safe-area-inset-right, 0px))";
  }
  if (!probe.isConnected) document.body.append(probe);
  const s = getComputedStyle(probe);
  return (parseFloat(s.paddingLeft) || 0) + (parseFloat(s.paddingRight) || 0);
}
const [sides, setSides] = createSignal(measureSides(), { ownedWrite: true });
/** The window and its insets as they are now: a turn of the phone changes both (the insets a frame later on iOS). */
function remeasure(): void {
  setVw(window.innerWidth);
  setSides(measureSides());
}
if (typeof window !== "undefined") {
  window.addEventListener("resize", () => {
    remeasure();
    requestAnimationFrame(remeasure);
  });
}

/**
 * The frame read right to left (its computed `direction`, from a `dir` attribute or the page's CSS): the column's end
 * edge is then on its left and the folded strip on the window's right, so a drag, a key and a pull are mirrored.
 */
function rtlOf(el: Element | null | undefined): boolean {
  try {
    return !!el && getComputedStyle(el).direction === "rtl";
  } catch {
    return false;
  }
}

/**
 * A drag under way: of the open column's edge, or a pull from the folded column's strip. Kept as plain values, each its
 * own signal, so a drag that only changes the width never wakes what reads whether the column is folded or dimmed (the
 * frame's classes, the sync's chrome), and a move that lands on the same pixel wakes nothing at all.
 */
const [dragKind, setDragKind] = createSignal<"edge" | "pull" | null>(null, { ownedWrite: true });
/** Mid-drag: previewed folded away (an edge pushed past folding, or a pull not yet far enough out). */
const [dragOff, setDragOff] = createSignal(false, { ownedWrite: true });
/** Mid-drag: the edge pushed past the column's narrowest. */
const [dragCollapsing, setDragCollapsing] = createSignal(false, { ownedWrite: true });
/** Mid-drag: the column's width while it is not previewed folded. */
const [dragWidth, setDragWidth] = createSignal(0, { ownedWrite: true });
/** The sidebar's hold on the drag shield: one drag of its edge or its strip at a time. */
const shieldDrag = shieldHolder();

function beginDrag(kind: "edge" | "pull", off: boolean, width: number): void {
  setDragKind(kind);
  setDragOff(off);
  setDragCollapsing(false);
  setDragWidth(width);
}

function showDrag(off: boolean, collapsing: boolean, width: number): void {
  setDragOff(off);
  setDragCollapsing(collapsing);
  setDragWidth(width);
}

/**
 * Mid-drag of the column's edge each thread's turns keep the width they had when the edge first moved (`--th-hold` on
 * the turns' scroller, app.css), and are laid out again once, on release, as a file panel's surface is mid-drag of its
 * own edge. Where the reading column is narrower than its 768 (a narrow window, or a file or the lineage beside the
 * thread) every move re-wrapped every turn: 80-90 ms a frame in Safari's engine beside a spreadsheet, the whole of the
 * drag's cost (itm_01MAC668J6VGQGAVWWRTXESM39). Where the column is at its 768 nothing shows: it holds what it has.
 */
function holdTurns(on: boolean): void {
  for (const el of document.querySelectorAll<HTMLElement>(".app.r27:not(.phn) > .th:not([data-parked]) > .msgs")) {
    if (!on) {
      el.style.removeProperty("--th-hold");
      continue;
    }
    // The track's own width, to the fraction of a pixel (a grid's resolved `grid-template-columns`), so holding it
    // re-wraps no line; else the scroller's content box.
    const cs = getComputedStyle(el);
    const track = /^\d+(?:\.\d+)?px$/.test(cs.gridTemplateColumns) ? cs.gridTemplateColumns : "";
    const w = el.clientWidth - parseFloat(cs.paddingLeft) - parseFloat(cs.paddingRight);
    if (track || w > 0) el.style.setProperty("--th-hold", track || `${w}px`);
  }
}

function endDrag(): void {
  resizing(false);
  holdTurns(false);
  shieldDrag(false);
  setDragKind(null);
  setDragOff(false);
  setDragCollapsing(false);
}

/** The column is folded away on screen now (a drag's preview counts). Never on a phone. */
export const sidebarOff = (): boolean => {
  if (phone()) return false;
  return dragKind() ? dragOff() : folded();
};

/** Pushed past its narrowest: a little further folds it. */
export const sidebarCollapsing = (): boolean => dragKind() === "edge" && dragCollapsing();

/** The column's width on screen now, in px: drawn narrower whenever the window leaves less room. */
export const sidebarWidth = (): number => {
  if (dragKind() && !dragOff()) return dragWidth();
  const c = chosen();
  return c === null ? defaultSidebarWidth(vw(), sides()) : clampSidebarWidth(c, vw(), sides());
};

/**
 * What the pane gives back to the column once no file is Expanded: 0 while the column is out, or where the member keeps
 * it folded. The room a thread has beside its file is the pane's less this.
 */
export const sidebarReturns = (): number => (!phone() && focusHolds() > 0 && folded() && !collapsed() ? columnTakes(vw(), sidebarWidth()) : 0);

/** For the shell: `--col-w`, which its grid draws the column at. */
export const sidebarStyle = (): { "--col-w": string } => ({ "--col-w": `${sidebarWidth()}px` });

const focusSoon = (selector: string) => requestAnimationFrame(() => document.querySelector<HTMLElement>(selector)?.focus());
/** The focus is on one of these now. */
const focusIn = (selector: string): boolean => !!(document.activeElement as Element | null)?.closest?.(selector);

function commitCollapsed(on: boolean): void {
  setCollapsed(on);
  saveSidebarCollapsed(store(), on);
}

function commitWidth(width: number): void {
  setChosen(width);
  saveSidebarWidth(store(), width);
}

/** Forgets the width the member chose: the column takes the window's default again, and follows the window. */
function resetWidth(): void {
  setChosen(null);
  clearSidebarWidth(store());
}

/** An Expanded file's own sidebar toggle, when it is drawn (a narrow surface hides it, deliverables.css; an ask read
 * in full over the pane, `.rd`, hides the pane and so the toggle with it). */
const DLV_TOGGLE = ".app.r27 > :is(.main, .th):not([data-parked]) .dlv-sb-toggle";

/**
 * Where a focus that went with the column lands: an Expanded file's own sidebar toggle while it is drawn (the strip is
 * hidden beside it, sidebar-ux.css, so it could take no focus), else the strip that brings the column back. Read a
 * frame on, once the fold is drawn and the toggle has the pane's width to show in.
 */
const focusAfterFold = () =>
  requestAnimationFrame(() => {
    const toggle = document.querySelector<HTMLElement>(DLV_TOGGLE);
    if (toggle && getComputedStyle(toggle).display !== "none" && toggle.getClientRects().length > 0) toggle.focus();
    else document.querySelector<HTMLElement>(".sb-pull")?.focus();
  });

/**
 * Folded away: a focus inside what goes (the edge, the column and its rail) moves to what brings it back (an Expanded
 * file's toggle, else the strip). Under a focus hold only the peek is put away: the kept fold is the member's, untouched.
 */
function fold(): void {
  glidePanes();
  const lose = focusIn(".sb-split, .app.r27 > :is(.sh, .rail, .col, .sft)");
  if (focusHolds() > 0) setFocusPeek(false);
  else commitCollapsed(true);
  if (lose) focusAfterFold();
}

/** Brought back: a focus on the strip, which goes, moves to the edge; any other stays where it is. A peek under a hold. */
function unfold(): void {
  glidePanes();
  const lose = focusIn(".sb-pull");
  if (focusHolds() > 0) setFocusPeek(true);
  else commitCollapsed(false);
  if (lose) focusSoon(".sb-split");
}

/** Folds the column away or brings it back, at the width it had. */
export function toggleSidebar(): void {
  if (phone()) return;
  if (folded()) unfold();
  else fold();
}

function resizing(on: boolean): void {
  if (on) document.documentElement.dataset.resizing = "sidebar";
  else delete document.documentElement.dataset.resizing;
}

/**
 * Whether the member is typing in a field (`typing.ts`, the one reading Update.tsx and WhatsNew.tsx share: through open
 * shadow roots, `deepActive`). Words that took the focus on their own and are still untouched (`data-autofocused`,
 * thread/Composer.tsx: Home's or a new discussion's) are no one's typing yet: Cmd/Ctrl+\ folds the column from there too.
 */
const typing = (): boolean => isTypingActive(document);

/** Cmd or Ctrl with a backslash, anywhere but a field: fold the column away, or bring it back; held down, once. */
export function useSidebarShortcut(): void {
  onCleanup(installHoldToggle(window, { match: (e) => isToggleShortcut(e, typing()), ready: () => !phone(), toggle: toggleSidebar }));
}

/** Takes the pointer a press began (a synthetic or an already lost one throws). */
const capture = (el: HTMLElement, id: number): void => {
  try {
    el.setPointerCapture(id);
  } catch {
    // Nothing held: the drag still follows the moves the window hears.
  }
};

/**
 * One pointer's moves, release and cancel, heard on the window for as long as a drag holds it: whatever is under the
 * pointer (the shield once the drag has moved, a frame, a pointer capture the browser would not give), the drag still
 * hears each of them once. Returns its stop.
 */
function follow(id: number, on: { move: (e: PointerEvent) => void; up: (e: PointerEvent) => void; cancel: () => void }): () => void {
  const mine = (f: (e: PointerEvent) => void) => (e: PointerEvent) => {
    if (e.pointerId === id) f(e);
  };
  const move = mine(on.move);
  const up = mine(on.up);
  const cancel = mine(() => on.cancel());
  window.addEventListener("pointermove", move, true);
  window.addEventListener("pointerup", up, true);
  window.addEventListener("pointercancel", cancel, true);
  return () => {
    window.removeEventListener("pointermove", move, true);
    window.removeEventListener("pointerup", up, true);
    window.removeEventListener("pointercancel", cancel, true);
  };
}

/**
 * Moves coalesced to one per frame: a fast mouse or a 120Hz screen sends several between two paints, and only the
 * last of them is ever drawn. A release works out its own last pixel, so it only drops the pending frame.
 */
function perFrame(draw: () => void): { ask: () => void; drop: () => void } {
  let raf = 0;
  return {
    ask: () => {
      if (!raf) raf = requestAnimationFrame(() => ((raf = 0), draw()));
    },
    drop: () => {
      if (raf) cancelAnimationFrame(raf);
      raf = 0;
    },
  };
}

/** The open column's edge: drag it, or with the keyboard step it, fold it away, or forget its width (0). */
function Splitter(): JSX.Element {
  let startX = 0;
  let startWidth = 0;
  let lastX = 0;
  let moved = false;
  let active = false;
  /** Right to left the column grows leftward: the pointer's move is mirrored (`edgeDelta`). */
  let rtl = false;
  let unfollow = () => {};
  // From the width it had, by how far the pointer moved: wherever on the edge it was pressed, nothing jumps.
  const at = (x: number) => edgeDrag(startWidth + edgeDelta(x, startX, rtl), vw(), sides());
  const frame = perFrame(() => {
    if (!active || !moved) return;
    const d = at(lastX);
    showDrag(d.collapsed, d.collapsing, d.width);
  });
  const down = (e: PointerEvent) => {
    if (e.button !== 0) return;
    // A second pointer (another finger on the strip, a pen beside the mouse) never takes over a drag under way.
    if (active) return;
    e.preventDefault();
    remeasure();
    capture(e.currentTarget as HTMLElement, e.pointerId);
    rtl = rtlOf(e.currentTarget as HTMLElement);
    startX = lastX = e.clientX;
    startWidth = sidebarWidth();
    moved = false;
    active = true;
    unfollow = follow(e.pointerId, { move, up, cancel });
    resizing(true);
    beginDrag("edge", false, startWidth);
  };
  const move = (e: PointerEvent) => {
    if (!active) return;
    lastX = e.clientX;
    if (!moved && Math.abs(lastX - startX) <= 1) return;
    if (!moved) {
      shieldDrag(true);
      holdTurns(true);
    }
    moved = true;
    frame.ask();
  };
  const up = () => {
    if (!active) return;
    active = false;
    unfollow();
    frame.drop();
    endDrag();
    if (!moved) return;
    // The last move decides, not the last frame drawn: a fast flick let go before its frame keeps its last pixel and
    // its fold.
    const d = at(lastX);
    // Folded, the width it had stays kept for when it comes back.
    if (d.collapsed) fold();
    else commitWidth(d.width);
  };
  const cancel = () => {
    if (!active) return;
    active = false;
    unfollow();
    frame.drop();
    endDrag();
  };
  onCleanup(cancel);
  const key = (e: KeyboardEvent) => {
    // 0 forgets the chosen width, as a double-click does. Not Escape: the page read in full and a panel over the pane
    // close on it from anywhere. A bare 0 only: Cmd or Ctrl with 0 is the browser's own zoom reset.
    if (e.key === "0" && !e.metaKey && !e.ctrlKey && !e.altKey) {
      e.preventDefault();
      resetWidth();
      return;
    }
    remeasure();
    const act = splitterKey(e.key, e.shiftKey, sidebarWidth(), vw(), sides(), rtlOf(e.currentTarget as HTMLElement));
    if (!act) return;
    e.preventDefault();
    if ("collapse" in act) fold();
    else commitWidth(act.width);
  };
  return (
    <div
      class="sb-split"
      role="separator"
      aria-orientation="vertical"
      aria-label={t("shell.resize.sidebar")}
      aria-valuenow={sidebarWidth()}
      aria-valuemin={MIN_COL_W}
      aria-valuemax={maxSidebarWidth(vw(), sides())}
      aria-keyshortcuts="ArrowLeft ArrowRight Home End Enter 0"
      tabindex="0"
      data-no-swipe-back=""
      onPointerDown={down}
      onLostPointerCapture={up}
      onDblClick={resetWidth}
      onKeyDown={key}
    />
  );
}

/** A light tap of the device as a finger's pull takes: best-effort, never in the way of the pull. */
function haptic(): void {
  try {
    void getPlatform()
      .haptics.impact("light")
      .catch(() => {});
  } catch {
    // No haptics here.
  }
}

/** How long, and how near the finger's release, the click a touch release makes is taken back. */
const SWALLOW_MS = 400;
const SWALLOW_PX = 24;
let unswallow: (() => void) | null = null;
/**
 * The click a finger's release on the strip makes (Chromium's tap, sent after the release and hit-tested again) lands
 * on whatever is under the finger by then: once the column opens, a project in its rail. Taken at the document, before
 * anything under it hears it, for `SWALLOW_MS` and only near (`x`, `y`), as the edge's swipe back takes its own
 * (`swipeBack.ts` `swallowClick`). Kept here, not on the strip: the strip is gone the moment the column opens. A key's
 * click (no pointer) is never taken.
 */
function swallowClickNear(x: number, y: number): void {
  unswallow?.();
  const stop = (ev: MouseEvent) => {
    if (ev.detail === 0 || Math.hypot(ev.clientX - x, ev.clientY - y) > SWALLOW_PX) return;
    ev.stopPropagation();
    ev.preventDefault();
    unswallow?.();
  };
  const timer = setTimeout(() => unswallow?.(), SWALLOW_MS);
  unswallow = () => {
    clearTimeout(timer);
    document.removeEventListener("click", stop, { capture: true });
    unswallow = null;
  };
  document.addEventListener("click", stop, { capture: true });
}

/**
 * The folded column's strip on the window's inline-start edge (the left, right to left the right): pull it out, click
 * or tap it, or press Enter on it. A tab sits on it, docked to the edge, and follows a pull a little before the
 * column opens. A finger's tap may drift more than a mouse's click (`pullSlop`) and opens at its release (`isTouchTap`:
 * never a vertical swipe or a long press), its trailing click taken back (`swallowClickNear`); a finger's short pull or
 * flick opens the column at its kept width (`touchPullOpens`). A mouse's and a pen's press stay as they were: a click
 * opens.
 * Marked `data-no-swipe-back`, so the edge's swipe back (`swipeBack.ts`) never takes a pull from it.
 */
function Pull(): JSX.Element {
  let startX = 0;
  let startY = 0;
  let downT = 0;
  /** The furthest the press wandered from where it began, any way. */
  let maxDrift = 0;
  /** Where the pointer last was in the window, for the click its release makes. */
  let atX = 0;
  let atY = 0;
  let lastX = 0;
  let lastT = 0;
  let speed = 0;
  let slop = CLICK_SLOP;
  let touch = false;
  let pointerId = -1;
  let pulled = false;
  let active = false;
  let armed = false;
  let nudged = 0;
  let strip: HTMLElement | null = null;
  let unfollow = () => {};
  // Where the strip starts: the window's start edge (left; right, right to left), or past a phone's notch on that side
  // (`--u-safe-start`). A pull is measured inward from there (`pullX`), as the rail and the column are laid out from
  // there.
  let box = { left: 0, right: 0 };
  let rtl = false;
  const inward = (clientX: number) => pullX(clientX, box, vw(), rtl);
  /** The tab follows the pull (its own `--pull-dx`, the strip's alone: the frame is never restyled for it). */
  const nudge = (dx: number) => {
    const n = pullNudge(dx);
    if (n === nudged || !strip) return;
    nudged = n;
    // Right to left the tab follows the pull leftward, into the window.
    if (n) strip.style.setProperty("--pull-dx", `${rtl ? -n : n}px`);
    else strip.style.removeProperty("--pull-dx");
  };
  /** A finger's pull far enough to open the column when let go: the tab says so, and the device taps once. */
  const arm = (on: boolean) => {
    if (on === armed || !strip) return;
    armed = on;
    if (on) {
      strip.setAttribute("data-armed", "");
      haptic();
    } else strip.removeAttribute("data-armed");
  };
  /** The strip as it was before the press. */
  const rest = () => {
    nudged = 0;
    armed = false;
    strip?.style.removeProperty("--pull-dx");
    strip?.removeAttribute("data-armed");
  };
  const frame = perFrame(() => {
    if (!active) return;
    nudge(lastX - startX);
    if (!pulled) return;
    const p = edgePull(lastX, vw(), sides());
    if (touch) arm(p.open || lastX - startX >= TOUCH_PULL_OPEN_DX);
    showDrag(!p.open, false, p.width);
  });
  const down = (e: PointerEvent) => {
    // As on the edge: a second pointer never takes over a pull under way.
    if (e.button !== 0 || active) return;
    strip = e.currentTarget as HTMLElement;
    remeasure();
    capture(strip, e.pointerId);
    const r = strip.getBoundingClientRect();
    box = { left: r.left, right: r.right };
    rtl = rtlOf(strip);
    startX = lastX = inward(e.clientX);
    startY = atY = e.clientY;
    atX = e.clientX;
    downT = lastT = e.timeStamp;
    maxDrift = 0;
    speed = 0;
    slop = pullSlop(e.pointerType);
    touch = e.pointerType === "touch";
    pointerId = e.pointerId;
    pulled = false;
    active = true;
    unfollow = follow(e.pointerId, { move, up, cancel });
    resizing(true);
    beginDrag("pull", true, MIN_COL_W);
  };
  const move = (e: PointerEvent) => {
    if (!active) return;
    const x = inward(e.clientX);
    speed = pullSpeed(speed, x - lastX, e.timeStamp - lastT);
    lastT = e.timeStamp;
    lastX = x;
    if (!pulled && Math.abs(x - startX) > slop) {
      pulled = true;
      shieldDrag(true);
    }
    atX = e.clientX;
    atY = e.clientY;
    maxDrift = Math.max(maxDrift, Math.hypot(x - startX, e.clientY - startY));
    frame.ask();
  };
  const up = (e: PointerEvent) => {
    // The release is a place the pointer was, too: a finger lifted in the frame it swiped in, with no move between,
    // is measured by it (never a tap), and the click it makes is taken back where it was let go.
    if (active) {
      atX = e.clientX;
      atY = e.clientY;
      maxDrift = Math.max(maxDrift, Math.hypot(inward(e.clientX) - startX, e.clientY - startY));
    }
    finish(inward(e.clientX), e.timeStamp);
  };
  /** Let go at `x` (inward from the strip's start edge) at `t`: where it was let go, and for a finger how fast, decides. */
  const finish = (x: number, t: number) => {
    if (!active) return;
    active = false;
    unfollow();
    frame.drop();
    endDrag();
    const wasArmed = armed;
    rest();
    // A finger's release: whatever click it makes lands on what is under the finger by then, never on the rail the
    // column brings back, nor the strip after a press that was no tap.
    if (touch) swallowClickNear(atX, atY);
    if (!pulled) {
      // A mouse's or a pen's press that never moved is a click, which `onClick` takes, as it always did. A finger's
      // tap opens here at its release (WebKit may drop its click); a vertical swipe or a long press stays folded.
      if (touch && isTouchTap(maxDrift, t - downT)) unfold();
      return;
    }
    // The click this release makes, if any, comes before this: past it, a press is a press again.
    setTimeout(() => (pulled = false), 0);
    const flick = t - lastT > TOUCH_FLICK_IDLE_MS ? 0 : speed;
    const next = pullRelease(startX, x, vw(), chosen() ?? defaultSidebarWidth(vw(), sides()), sides());
    // A finger's short pull or flick, not yet past the threshold: open at the kept width, nothing kept as if chosen.
    const short = next.collapsed && touch && touchPullOpens(x - startX, flick);
    if (next.collapsed && !short) return;
    // The device tapped once as the pull armed; a flick that never armed taps as it opens.
    if (touch && !wasArmed) haptic();
    // Pulled out and back to where it began, with no width chosen: a click after all, and the column comes back at the
    // window's default, still following the window; nothing is kept as if chosen.
    if (!short && (chosen() !== null || Math.abs(x - startX) > CLICK_SLOP)) commitWidth(next.width);
    unfold();
  };
  // Cancelled: nothing changes, and the page is itself again; a click that follows (WebKit's cancelled tap) still opens.
  const cancel = () => {
    if (!active) return;
    active = false;
    unfollow();
    frame.drop();
    endDrag();
    rest();
    pulled = false;
  };
  // Its pointer let go of before a release (iOS WebKit may, mid-pull): a pull is finished where it was last; a press
  // that never moved is put back, and the click that follows it opens the column.
  const lost = (e: PointerEvent) => {
    if (!active || e.pointerId !== pointerId) return;
    if (pulled) finish(lastX, e.timeStamp);
    else cancel();
  };
  onCleanup(cancel);
  return (
    <button
      type="button"
      class="sb-pull"
      aria-label={t("shell.resize.show")}
      data-tip={t("shell.resize.show")}
      data-tip-keys={sidebarKeys()}
      aria-keyshortcuts={"Meta+\\ Control+\\"}
      data-no-swipe-back=""
      onPointerDown={down}
      onLostPointerCapture={lost}
      onClick={(e: MouseEvent) => {
        // A pull let go already did its work; a key's click (no pointer) always opens. A finger's click after a release
        // is taken at the document first (`swallowClickNear`); one after a cancel or a capture lost before a release
        // still gets here, and opens the strip, still mounted.
        if (pulled && e.detail !== 0) return void (pulled = false);
        unfold();
      }}
    >
      <span class="sb-grip" aria-hidden="true">
        <Ic i="i-chev" />
      </span>
    </button>
  );
}

/**
 * The column's edge while it is open, the strip to pull it back while it is folded; each stays while a drag that
 * began on it is under way, so the pointer it holds is never let go mid-drag. And the drag shield (dragShield.tsx),
 * always in the frame and shown only once a drag has moved, so a press that never moves (a click, a double-click)
 * never meets it; a file panel's drag beside a thread shows it too.
 */
export function SidebarEdges(): JSX.Element {
  useSidebarShortcut();
  onCleanup(() => unswallow?.());
  return (
    <Show when={!phone()}>
      <Show when={!folded() || dragKind() === "edge"}>
        <Splitter />
      </Show>
      <Show when={folded() || dragKind() === "pull"}>
        <Pull />
      </Show>
      <DragShield />
    </Show>
  );
}
