// Settling many threads by sweeping over their rows (#20442), one controller per list: the column's Threads or
// Discussions, its Working and Snoozed folds, and Home's threads.
//
// A finger's or a pen's alone (#20442, the owner's `reorder_on_hold`): a finger held on a row lifts it to rearrange or
// carry (#26877), so a finger sweeps from a swiped row's Settle pill instead. A tap on the pill settles that row (its
// click); held there `TICK_HOLD_MS`, or drawn up or down from it, the tray shuts and the sweep begins on that row: every
// row from it to the one under the finger is lit, the list does not scroll under it, and let go over two or more they
// are settled, on its own row that one. A second finger, Escape (a tablet's keyboard), or a release far from the list
// lets it go.
//
// A mouse (and a pen on a row not swiped) sweeps from the row's hover Settle (`.stl`, beside its `···`; the owner,
// 2026-12-22: "the settle and drag to settle back"). A press alone is a plain click: its own click settles that row,
// nothing lit. Drawn up or down `TICK_DRAG_PX`, or onto another row of the list (`OVER_MIN_PX` from the press at least), the sweep begins: every row from it to
// the one under the pointer is lit with the count, and let go over two or more they are settled, back on its own row
// that one. Drawn sideways along its own row, it is still only a press (no sweep until up, down or onto a row). Escape, the main button found up, the window losing focus or a
// release far from the list lets it go; the click its release makes is never one more settle (`takeClick`). A mouse's
// press on a swiped row's pill (a trackpad's, on an iPad) stays a plain click.
//
// Near the scroller's top or foot the list moves by itself (`edgeStep`), the row under the pointer lit as it comes. A
// count says what letting go does (`SweepPill`, settle.tsx). Rows carry `data-sweep` (the list's key) and
// `data-row-id`: a sweep reaches only its own list's rows.

import { createMemo, createSignal, onCleanup, untrack } from "solid-js";
import type { Accessor } from "solid-js";
import { closeSwiped, edgeStep, within } from "./swipe";
import { touchMoves } from "./touchMoves";
import { scrollerOf as scrollerAbove } from "./window";

export type SweepState = { start: string; current: string; touch: boolean };

/** Where the count stands while a sweep is under way: over the scroller's top, centred on it. */
export type PillAt = { top: number; left: number; width: number };

export interface SweepOpts {
  /** The list's key: its rows' `data-sweep`. */
  key: string;
  /** The rows the sweep reaches, in the order drawn. */
  order: () => readonly string[];
  /** A row it never takes: the one being renamed. */
  skip?: () => string | null;
  /** Let go over these rows: settle them. */
  settle: (ids: string[]) => void;
  /**
   * A sweep from a row's tick let go on that same row (a sweep brought back, a finger's hold on the pill): settle that
   * one row the way its tick's click does (the list's single settle: its anchor, the focus moved on).
   * `from`: what it began on. Left out, the tick's own click is left to settle it.
   */
  one?: (id: string, from: Element | null) => void;
  /** A finger's sweep has begun: the list drops what a tap would have done (an opening, a double tap). */
  onHold?: () => void;
  /** Said each time a sweep begins or ends. */
  onChange?: (s: SweepState | null) => void;
  /**
   * Where the count stands: centred on this element's height, the list's header band (the column's section head, a
   * fold's head, Home's pane header), so it covers no row and never the project's title. Kept within the scroller's top
   * when that band has scrolled away, and below a toast standing there. Left out, it stands over the scroller's top.
   */
  head?: () => Element | null;
  /** The head's own controls give way under the count while a sweep is under way (`swp-head`): no layout moves. */
  headFade?: boolean;
}

export interface Sweep {
  key: string;
  state: Accessor<SweepState | null>;
  /** The rows lit now. */
  swept: Accessor<ReadonlySet<string>>;
  /** How many would be settled if let go now, and where to say so. */
  pill: Accessor<{ count: number; touch: boolean; at: PillAt } | null>;
  /** Whether one is under way now, read at once (not on the next frame). */
  active: () => boolean;
  /** A row's tick pressed: a finger's (or a pen's) on a swiped row's Settle pill, a mouse's (or a pen's) on a row's hover Settle. */
  startTick: (id: string, e: PointerEvent) => void;
  /** Lets it go with nothing settled. */
  cancel: () => void;
  /** True once for the click a sweep's release makes on a tick: that click is not one more settle. */
  takeClick: () => boolean;
}

/**
 * The rows from `a` to `b` in a list's drawn order, either way round. A row that is not drawn (or no `a`) is its own end,
 * alone: `[b]`.
 */
export function rangeIn(order: readonly string[], a: string | null, b: string): string[] {
  if (!a) return [b];
  const ia = order.indexOf(a);
  const ib = order.indexOf(b);
  if (ia === -1 || ib === -1) return [b];
  return order.slice(Math.min(ia, ib), Math.max(ia, ib) + 1);
}

/** The kind of pointer last pressed anywhere: a tap once a finger has selected toggles the selection, a mouse's opens. */
let lastPointer = "mouse";
if (typeof document !== "undefined") document.addEventListener("pointerdown", (e) => (lastPointer = e.pointerType || "mouse"), true);
export const lastPointerType = (): string => lastPointer;

/** How many sweeps are under way now, and how many fingers hold a tick for one, across every list and the Inbox's. */
const marks = { sweeping: 0, sweepingHold: 0 };
/**
 * Whether any list's sweep is under way, read at once. Another gesture on the same rows (#26877's held-row drag) stands
 * down while one is; `<html data-sweeping>` says the same to CSS and to code that reads the page.
 */
export const sweepActive = (): boolean => marks.sweeping > 0;
/**
 * Counts a sweep (or a hold that may become one) in or out: `<html data-sweeping>` and `<html data-sweeping-hold>` stand
 * while any is, so one list taken off the page never clears another's.
 */
export function markSweep(mark: keyof typeof marks, by: 1 | -1): void {
  marks[mark] = Math.max(0, marks[mark] + by);
  if (typeof document === "undefined") return;
  if (marks[mark] > 0) document.documentElement.dataset[mark] = "";
  else delete document.documentElement.dataset[mark];
}
/** Lets selected words go; a bare caret (a composer's) stays. */
export function dropPicked(): void {
  const s = window.getSelection();
  if (s && !s.isCollapsed) s.removeAllRanges();
}

/**
 * The element that scrolls `el`'s list (the column, Home's pane): the first above it that may scroll, overflowing now or
 * not (window.tsx's). Its box bounds where a release still settles, and where the list moves by itself.
 */
const scrollerOf = (el: Element | null): HTMLElement | null => scrollerAbove(el) as HTMLElement | null;

/** Half the count pill's height: 36px under a finger, 32 with a mouse (`.swp-pill`). Centred on a header by its middle. */
const pillHalf = (touch: boolean) => (touch ? 18 : 16);
/** How far the count keeps from the head's foot, where the list's first row begins: it never touches a lit row. */
const PILL_CLEAR_PX = 4;
/** How long a finger holds a swiped row's Settle pill before it sweeps (a tap is quicker). */
export const TICK_HOLD_MS = 230;
/** How far a finger draws up or down from the pill before it sweeps at once; further any other way, it was no hold. */
export const TICK_DRAG_PX = 8;
/**
 * How far a mouse's press on Settle moves before another row under it begins a sweep: a hand's jitter at Settle's foot
 * (a few pixels over the row below) stays a press, its click that one row's settle.
 */
export const OVER_MIN_PX = 4;
/** How far a finger moves after its sweep began before the list may move by itself near its edges. */
const EDGE_AFTER_PX = 6;

/**
 * Where the count stands: on the head's middle, `PILL_CLEAR_PX` clear of its foot (a mouse's head is no taller than the
 * count: it stands that much higher); a head inside the scroller (the column's section or fold head) that has
 * scrolled above its top keeps the count within it, a head above the scroller (Home's pane header) never; and below any
 * toast standing there.
 */
export function pillTop(
  half: number,
  head: { top: number; height: number } | null,
  scroller: { top: number } | null,
  headInScroller: boolean,
  toasts: readonly { top: number; bottom: number }[],
): number {
  const floor = scroller ? scroller.top + 8 : 8;
  let top = head && head.height > 0 ? Math.min(head.top + head.height / 2 - half, head.top + head.height - PILL_CLEAR_PX - half * 2) : floor;
  if ((!head || headInScroller) && top < floor) top = floor;
  // A toast is drawn over everything (the top layer): the count steps below each one it would stand under.
  for (const t of [...toasts].sort((a, b) => a.top - b.top)) if (top < t.bottom && t.top < top + half * 2) top = t.bottom + 8;
  return Math.max(0, top);
}
export function createSweep(opts: SweepOpts): Sweep {
  const [state, setState] = createSignal<SweepState | null>(null);
  const [at, setAt] = createSignal<PillAt | null>(null);
  /** The sweep now, read at once: the signal is drawn from on the next frame. */
  let s: SweepState | null = null;
  let scroller: HTMLElement | null = null;
  let pointer = { id: -1, x: 0, y: 0, known: false };
  /** Where a sweep began: a finger's moves are told from it (the list moves near its edges only once it has moved). */
  let origin = { x: 0, y: 0 };
  /** The row a finger's sweep began on: the one row's settle is told where it began. */
  let pressedOn: Element | null = null;
  /** The list's head the count stands on: faded under it only while the count is shown (never for a click). */
  let headEl: Element | null = null;
  /** The row a sweep began on: any focus its press gave it is let go with the sweep. */
  let heldRow: HTMLElement | null = null;
  let frame = 0;
  /** A finger put down on a swiped row's Settle pill, waiting `TICK_HOLD_MS` (or a draw up or down) to sweep. */
  let pending: { id: string; pointer: number; x: number; y: number; el: HTMLElement; timer: ReturnType<typeof setTimeout> } | null = null;
  /** A mouse (or a pen) pressed on a row's hover Settle, not yet drawn far enough to sweep: let go, its click settles. */
  let mousePending: { id: string; pointer: number; x: number; y: number; el: HTMLElement } | null = null;
  /** Escape let a mouse's sweep go: the click its release makes is not a tap on a row or a button. */
  let escapedMouse = -1;
  let clickTaken = false;

  // Held, a finger never scrolls the list, opens a callout or selects words.
  const onTouchMove = (e: TouchEvent) => {
    if (s?.touch && e.cancelable) e.preventDefault();
  };
  // Listened for only while a finger sweeps (there is one of these for every list), on every engine: its sweep only ever
  // begins on Settle, which the browser never pans from (`touch-action: none`, settle-touch.css), so no pan is under way
  // that this would come too late to refuse.
  const moves = touchMoves(document, onTouchMove, { late: true });

  const set = (v: SweepState | null) => {
    if (!s && v) markSweep("sweeping", 1);
    else if (s && !v) {
      markSweep("sweeping", -1);
      // However a mouse's sweep ends (let go, Escape, the window left), the row it was pressed on is not left filled.
      if (!s.touch) letFocusGo();
    }
    s = v;
    moves.want(!!v?.touch);
    setState(v);
    opts.onChange?.(v);
    // The head gives way only while the count stands on it.
    headEl?.classList.toggle("swp-head", !!v);
    if (!v) {
      if (frame) cancelAnimationFrame(frame);
      frame = 0;
      setAt(null);
      headEl = null;
    }
  };
  /**
   * The press a sweep began with focused its row; left focused, the row keeps its hover-and-focus fill and its actions
   * after the sweep (#20442 Step 3: a row filled under a pick). That focus is not a keyboard's: let go.
   */
  const letFocusGo = () => {
    const held = heldRow;
    heldRow = null;
    const on = document.activeElement;
    if (held && on instanceof HTMLElement && held.contains(on)) on.blur();
  };
  const skip = () => opts.skip?.() ?? null;
  const rangeOf = (v: SweepState) => rangeIn(opts.order(), v.start, v.current).filter((id) => id !== skip());

  // Lit: the rows it would take, never the one being renamed (#20442 Minor 6).
  const swept = createMemo<ReadonlySet<string>>(() => {
    const v = state();
    if (!v) return new Set<string>();
    const off = skip();
    return new Set(rangeIn(opts.order(), v.start, v.current).filter((id) => id !== off));
  });
  const pill = createMemo(() => {
    const v = state();
    const where = at();
    if (!v || !where) return null;
    return { count: rangeIn(opts.order(), v.start, v.current).filter((id) => id !== untrack(skip)).length, touch: v.touch, at: where };
  });

  /** The row of this list at a point, if any. */
  const rowAt = (x: number, y: number): string | null => {
    const el = document.elementFromPoint(x, y)?.closest<HTMLElement>("[data-sweep]");
    if (!el || el.dataset.sweep !== opts.key) return null;
    const id = el.dataset.rowId ?? null;
    return id && opts.order().includes(id) ? id : null;
  };
  /** Lights up to the row at a point: within the scroller, so a pointer past its top or foot still reaches its edge row. */
  const reach = (x: number, y: number) => {
    if (!s) return;
    let px = x;
    let py = y;
    if (scroller) {
      const b = scroller.getBoundingClientRect();
      px = Math.min(Math.max(x, b.left + 8), b.right - 8);
      py = Math.min(Math.max(y, b.top + 2), b.bottom - 2);
    }
    const id = rowAt(px, py);
    if (id && id !== s.current && id !== skip()) set({ ...s, current: id });
  };

  /** While a sweep is under way: the list moves near its scroller's top and foot, each frame. */
  const edge = () => {
    frame = 0;
    if (!s) return;
    if (scroller && pointer.known) {
      const b = scroller.getBoundingClientRect();
      const step = edgeStep(pointer.y, b.top, b.bottom);
      if (step) {
        const was = scroller.scrollTop;
        scroller.scrollTop = was + step;
        if (scroller.scrollTop !== was) reach(pointer.x, pointer.y);
      }
    }
    frame = requestAnimationFrame(edge);
  };

  const begin = (v: SweepState, from: Element | null, x: number, y: number) => {
    scroller = scrollerOf(from);
    // A finger never moves the list by itself until it has moved (`onMove`).
    pointer = { id: pointer.id, x, y, known: false };
    origin = { x, y };
    const b = scroller?.getBoundingClientRect();
    const head = opts.head?.() ?? null;
    const h = head?.getBoundingClientRect() ?? null;
    const left = b ? b.left : 0;
    const width = b ? b.width : innerWidth;
    const toasts = [...document.querySelectorAll(".u-toast-item:not([data-leaving])")]
      .map((t) => t.getBoundingClientRect())
      .filter((r) => r.width > 0 && r.left < left + width && left < r.right);
    setAt({ top: pillTop(pillHalf(v.touch), h, b ?? null, !!(scroller && head && scroller.contains(head)), toasts), left, width });
    headEl = opts.headFade ? head : null;
    set(v);
    if (!frame) frame = requestAnimationFrame(edge);
  };

  const dropPending = () => {
    if (!pending) return;
    clearTimeout(pending.timer);
    pending = null;
    markSweep("sweepingHold", -1);
  };

  /** The click a finger's release makes after a sweep or a pick is not a tap on the row (it would open it). */
  const swallowClick = () => {
    const stop = (ev: Event) => {
      window.removeEventListener("click", stop, true);
      ev.stopPropagation();
      ev.preventDefault();
    };
    window.addEventListener("click", stop, true);
    setTimeout(() => window.removeEventListener("click", stop, true), 450);
  };

  const cancel = () => {
    dropPending();
    mousePending = null;
    if (s) set(null);
  };

  /** A finger's hold on the pill (or its draw up or down) becomes a sweep: the tray shuts, the row it began on lights. */
  const engage = () => {
    const p = pending;
    if (!p) return;
    dropPending();
    if (!p.el.isConnected) return;
    closeSwiped();
    opts.onHold?.();
    try {
      navigator.vibrate?.(10);
    } catch {}
    getSelection()?.removeAllRanges();
    heldRow = p.el;
    pressedOn = p.el;
    pointer = { id: p.pointer, x: p.x, y: p.y, known: false };
    begin({ start: p.id, current: p.id, touch: true }, p.el, p.x, p.y);
  };

  /**
   * A mouse's press on a row's Settle drawn far enough (up or down, or onto another row): a sweep, at once, from its
   * row to the one under it. No hold, no tray to shut: the list may move near its edges from the start.
   */
  const engageMouse = (e: PointerEvent, over: string | null) => {
    const p = mousePending;
    mousePending = null;
    if (!p || !p.el.isConnected) return;
    opts.onHold?.();
    getSelection()?.removeAllRanges();
    heldRow = p.el;
    pressedOn = p.el;
    pointer = { id: p.pointer, x: e.clientX, y: e.clientY, known: true };
    begin({ start: p.id, current: over ?? p.id, touch: false }, p.el, e.clientX, e.clientY);
    pointer = { ...pointer, known: true };
  };

  const onMove = (e: PointerEvent) => {
    // A mouse let go with Escape or the window's blur, its release never heard here (outside the window): no press any
    // more, so its next click is never swallowed.
    if (escapedMouse !== -1 && e.pointerId === escapedMouse && (e.buttons & 1) === 0) escapedMouse = -1;
    if (mousePending && e.pointerId === mousePending.pointer) {
      // Its main button is up (let go outside the window): no press any more.
      if ((e.buttons & 1) === 0) {
        mousePending = null;
        return;
      }
      const dx = e.clientX - mousePending.x;
      const dy = e.clientY - mousePending.y;
      // Onto another row only once moved `OVER_MIN_PX`: a jitter at Settle's edge over the next row is still a press.
      const at = Math.hypot(dx, dy) >= OVER_MIN_PX ? rowAt(e.clientX, e.clientY) : null;
      const over = at && at !== mousePending.id && at !== skip() ? at : null;
      // Drawn up or down, or onto another row: a sweep. Along its own row (a hand's sideways drift, a draw toward the
      // next row's words): still only a press; let go off Settle, its click lands on no button and settles nothing.
      if (over || (Math.abs(dy) >= TICK_DRAG_PX && Math.abs(dy) >= Math.abs(dx))) engageMouse(e, over);
      else return;
    }
    if (pending && e.pointerId === pending.pointer) {
      const dx = e.clientX - pending.x;
      const dy = e.clientY - pending.y;
      // Drawn up or down from the pill: a sweep at once. Moved any other way first: no hold (its click is no settle).
      if (Math.abs(dy) >= TICK_DRAG_PX && Math.abs(dy) > Math.abs(dx)) engage();
      else {
        if (Math.hypot(dx, dy) > TICK_DRAG_PX) dropPending();
        return;
      }
    }
    if (!s || e.pointerId !== pointer.id) return;
    // A mouse's sweep whose button is found up (let go outside the window, its release never heard): let go.
    if (!s.touch && (e.buttons & 1) === 0) {
      set(null);
      return;
    }
    // Moved off where it began (or onto another row): from now on the list may move by itself near its edges.
    const moved = pointer.known || s.current !== s.start || Math.hypot(e.clientX - origin.x, e.clientY - origin.y) >= EDGE_AFTER_PX;
    pointer = { id: pointer.id, x: e.clientX, y: e.clientY, known: moved };
    reach(e.clientX, e.clientY);
  };

  const onUp = (e: PointerEvent) => {
    // A tap on the pill (let go before its hold): its own click settles that row. A mouse's click on Settle the same.
    if (pending && e.pointerId === pending.pointer) dropPending();
    if (mousePending && e.pointerId === mousePending.pointer) mousePending = null;
    // A mouse's sweep let go with Escape: the click this release makes opens no row and presses no button.
    if (escapedMouse !== -1 && e.pointerId === escapedMouse) {
      escapedMouse = -1;
      swallowClick();
    }
    // A sweep let go with Escape: the click this release makes is not a settle, nor any after it.
    if (clickTaken) setTimeout(() => (clickTaken = false), 0);
    const v = s;
    if (!v || e.pointerId !== pointer.id) return;
    const ids = rangeOf(v);
    set(null);
    // A mouse's release always makes a click (on Settle, a row's face, or what holds them both): never a settle or an
    // opening, whatever the sweep did.
    if (!v.touch) {
      clickTaken = true;
      setTimeout(() => (clickTaken = false), 0);
      swallowClick();
    }
    letFocusGo();
    // Far from the list (another pane): let go, nothing settled.
    const far = scroller?.getBoundingClientRect();
    if (far && !within(e.clientX, e.clientY, far)) return;
    if (ids.length >= 2) return opts.settle(ids);
    // Let go on the row it began on (held on the pill, or drawn away and back): that one row. Only this release makes
    // a tap's click (on the pill, or the row's face under the shut tray, which would open it): taken. A moved sweep
    // makes none, and a quick tap after it is never eaten (Minor 8).
    if (v.current === v.start && v.start !== skip()) {
      if (v.touch) {
        clickTaken = true;
        setTimeout(() => (clickTaken = false), 0);
        swallowClick();
      }
      // A mouse's sweep brought back to its row: its click is taken (above), so that one row is settled here.
      if (opts.one) opts.one(v.start, pressedOn);
      else if (!v.touch) opts.settle(ids);
    }
  };

  const onCancel = (e: PointerEvent) => {
    if (pending && e.pointerId === pending.pointer) dropPending();
    if (mousePending && e.pointerId === mousePending.pointer) mousePending = null;
    if (s && e.pointerId === pointer.id) set(null);
  };

  const onKey = (e: KeyboardEvent) => {
    if (e.key !== "Escape" || !s) return;
    e.preventDefault();
    e.stopPropagation();
    if (!s.touch) escapedMouse = pointer.id;
    set(null);
    clickTaken = true;
  };
  // The window losing focus mid-press (another app, a dialog): nothing kept pressed or lit, `<html data-sweeping>` gone.
  // A mouse's sweep let go this way is as one let go with Escape: its release back on Settle (or a row) clicks nothing.
  // A blur with no sweep under way (a second one in the same press, one after Escape) leaves that guard as it stands.
  const onBlur = () => {
    if (s && !s.touch) escapedMouse = pointer.id;
    cancel();
  };
  // A press drawn across rows, a mouse's or a finger's, never selects their words; what the browser picks all the same
  // (WebKit's long press asks no `selectstart`) is let go as it comes.
  const pressing = () => !!(s || pending || mousePending);
  const onSelectStart = (e: Event) => {
    if (pressing()) e.preventDefault();
  };
  const onSelection = () => {
    if (pressing()) dropPicked();
  };

  // A second finger lets a hold or a finger's sweep go.
  const onDown = (e: PointerEvent) => {
    // A new press: whatever press Escape or the blur let go has ended, its release unheard.
    if (e.pointerId === escapedMouse) escapedMouse = -1;
    if (e.pointerType === "mouse") return;
    if (pending && e.pointerId !== pending.pointer) dropPending();
    if (s?.touch && e.pointerId !== pointer.id) set(null);
  };
  const onMenu = (e: Event) => {
    if (pending || s?.touch) e.preventDefault();
  };

  window.addEventListener("pointermove", onMove);
  window.addEventListener("pointerup", onUp);
  window.addEventListener("pointercancel", onCancel);
  window.addEventListener("pointerdown", onDown, true);
  window.addEventListener("keydown", onKey);
  window.addEventListener("blur", onBlur);
  document.addEventListener("selectstart", onSelectStart, true);
  document.addEventListener("selectionchange", onSelection, true);
  document.addEventListener("contextmenu", onMenu, true);
  onCleanup(() => {
    dropPending();
    mousePending = null;
    if (frame) cancelAnimationFrame(frame);
    if (s) {
      s = null;
      markSweep("sweeping", -1);
      opts.onChange?.(null);
    }
    headEl?.classList.remove("swp-head");
    window.removeEventListener("pointermove", onMove);
    window.removeEventListener("pointerup", onUp);
    window.removeEventListener("pointercancel", onCancel);
    window.removeEventListener("pointerdown", onDown, true);
    window.removeEventListener("keydown", onKey);
    window.removeEventListener("blur", onBlur);
    document.removeEventListener("selectstart", onSelectStart, true);
    document.removeEventListener("selectionchange", onSelection, true);
    moves.stop();
    document.removeEventListener("contextmenu", onMenu, true);
  });

  return {
    key: opts.key,
    state,
    swept,
    pill,
    active: () => !!s,
    startTick(id, e) {
      clickTaken = false;
      escapedMouse = -1;
      // A row this list reaches, never the one being renamed, one press at a time.
      if (!e.isPrimary || s || pending || mousePending || id === skip() || !opts.order().includes(id)) return;
      const li = (e.target as Element | null)?.closest?.<HTMLElement>("[data-sweep]") ?? null;
      if (!li || li.dataset.sweep !== opts.key) return;
      const swiped = li.dataset.sw === "open";
      // A mouse's main button (or a pen's) on a row's hover Settle: pending until drawn far enough (`onMove`); let go
      // first, its own click settles that row. A mouse's press on a swiped row's pill is a plain click.
      if (e.pointerType === "mouse" || (e.pointerType === "pen" && !swiped)) {
        if (swiped || e.button !== 0) return;
        try {
          (e.target as Element | null)?.releasePointerCapture?.(e.pointerId);
        } catch {}
        mousePending = { id, pointer: e.pointerId, x: e.clientX, y: e.clientY, el: li };
        return;
      }
      // A finger's (or a pen's) on a swiped row's pill alone (the tray open).
      if (e.pointerType !== "touch" && e.pointerType !== "pen") return;
      if (!swiped) return;
      // The tray shuts under the finger as the sweep begins: its moves follow what is under it, not the hidden pill.
      try {
        (e.target as Element | null)?.releasePointerCapture?.(e.pointerId);
      } catch {}
      pending = { id, pointer: e.pointerId, x: e.clientX, y: e.clientY, el: li, timer: setTimeout(engage, TICK_HOLD_MS) };
      markSweep("sweepingHold", 1);
    },
    cancel,
    takeClick() {
      if (!clickTaken) return false;
      clickTaken = false;
      return true;
    },
  };
}
