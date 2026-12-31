// The Inbox's one sweep: a drag from any row's tick approves every row it crosses, access requests and asks alike, from
// one group on into the next (Access requests, Blocking, Non-blocking, Snoozed while it is unfolded). One controller for
// the desktop's and the iPad's list (`NeedsYou.tsx`) and the phone's (`MobileInbox.tsx`).
//
// A mouse, a trackpad or a pen sweeps from the press. A finger holds a tick `TICK_HOLD_MS` first: moved before then it
// scrolls the list, let go before then it taps that one tick. Held, the row lights with a tick under the finger, the list
// stops scrolling under it, and it sweeps up or down.
//
// Every row from the first to the one the pointer has reached is lit, and approved as it is let go over the list, a
// group's head or the room between rows included. Let go off the list (the sidebar, the pane's head, outside the window),
// or with Escape, a second finger or the window left, it approves nothing. A row with nothing to send is passed over, and
// so is one that has to be answered by itself ("One at a time"). Near the list's top or foot the list moves by itself.
// Shift+click on a tick takes every row from the last ticked, across the groups too. None of it ever selects words.
//
// The rows are read from the list as it is drawn, so a folded group or a row behind "Show more" is never swept unseen, and
// as they stood when the sweep began: one that comes meanwhile never joins it.

import { createEffect, createMemo, createSignal, onCleanup } from "solid-js";
import type { Accessor } from "solid-js";
import { hapticTick } from "../platform/haptics";
import { TICK_DRAG_PX, TICK_HOLD_MS, dropPicked, markSweep, pillTop } from "../shell/sweep";
import type { PillAt } from "../shell/sweep";
import { touchMoves } from "../shell/touchMoves";
import { edgeStep } from "../shell/swipe";
import { scrollerOf } from "../shell/window";
import { clickStart, pressCounts, pressSettled } from "./focusQueue";
import { askKey, bulkSafe, keyId, makeAnchor, reqKey, rowReached, shiftRange, sweepEnd, sweepRange } from "./sweepApprove";
import type { Anchor } from "./sweepApprove";
import type { SweepWord } from "./rowAnswer";

/** The rows a sweep may reach: every ask and access request drawn, but a Settled one. */
const ROWS = "li:is([data-ask-id], [data-request-id]):not(.akd-st)";
/** The rows' ticks, the desktop's and the phone's: their own clicks are `tick`'s. */
const TICKS = ".apr, .mbi-tick";
/** The head the count stands on: the desktop's pane header, the phone's tabs. */
const HEAD = ":scope > .mh, .mbi-tabs";
/** How far a finger moves before the list may move by itself near its edges. */
const EDGE_AFTER_PX = 6;
/** How far past the list's foot a finger may still let go: a mouse has the window's edge there. */
const FINGER_SLACK_PX = 24;
/** How long after a finger's sweep the click its lift may make is not one more tick. */
const LIFT_CLICK_MS = 350;
/** Half the count's height here, under a finger too: it takes no press (`.swp-inbox`, asks-focus.css). */
const PILL_HALF_H = 16;
/** Half the room the count takes across, for which of the head's own controls stand under it; and what each verb past
 *  its first (`Approve 2 · Decline 1`) adds to that half. */
const PILL_HALF_W = 76;
const PILL_VERB_HALF_W = 48;

export interface InboxSweepOpts {
  /** The list's element (`.akn-l`, `.mbi-panel`), while it is in sight. */
  list: () => HTMLElement | null;
  /** Every row's key in the list's order, drawn or not: what Shift+click's anchor stands among. */
  all: () => readonly string[];
  /** A row its tick answers now: something to send, not already on its way. */
  tickable: (key: string) => boolean;
  /** A row that is only ever answered by itself. */
  risky: (key: string) => boolean;
  /** A row whose answer nothing takes back (`recall.ts`): its press waits longer, though it may be swept with others. */
  final?: (key: string) => boolean;
  /** What answering these rows does, for the count: a verb and how many, in the order said. */
  says: (keys: string[]) => SweepWord[];
  /** Answers these rows, in order. */
  approve: (keys: string[]) => void;
}

export interface InboxSweep {
  /** The rows letting go now would approve. */
  swept: Accessor<ReadonlySet<string>>;
  /** The rows in the sweep passed over ("One at a time"). */
  passed: Accessor<ReadonlySet<string>>;
  /** What letting go does, and where to say so: once there are two rows or more. */
  pill: Accessor<{ says: SweepWord[]; touch: boolean; at: PillAt } | null>;
  /** A tick pressed. */
  down: (key: string, e: PointerEvent) => void;
  /** A tick clicked: that row, or with Shift every row from the last ticked. */
  tick: (key: string, e: MouseEvent) => void;
}

interface Live {
  start: string;
  current: string;
  /** It has been on another row than its first. */
  wandered: boolean;
  touch: boolean;
  pointer: number;
  /** When its press began, on the page's clock. */
  since: number;
  /** The rows as they stood when it began. */
  ids: readonly string[];
}

/** Whether a sweep is under way, for the ticks' own touch listeners. */
let sweeping = false;
function refusePan(e: TouchEvent): void {
  if (sweeping && e.cancelable) e.preventDefault();
}
function blockingStart(): void {}
/**
 * Makes a tick one a finger can hold and sweep from, as it is drawn. A tick lets a finger scroll the list
 * (`touch-action: pan-y`), so the first move after the hold would be the browser's pan unless it is refused as a touch,
 * and WebKit and Chrome settle whether a touch can be refused as it starts: each tick has its own non-passive
 * `touchstart` and `touchmove` from the first (as a View's row, `views/SidebarSlot.tsx`). A move is refused only while a
 * sweep is under way, so a finger that moves before its hold is up still scrolls; one that only drifts, then holds, has
 * the list held still for it as well (`freeze`).
 *
 * In Chromium the tick's own listeners are not enough: with those alone a finger held, then drawn down, lights no row,
 * even where its first move is still on the tick (why is not known). With the document listening too it sweeps, so it
 * does for as long as a finger is on a tick (`moves`), and never otherwise.
 *
 * Its `mousedown` selects no words and takes no focus, where `pointerdown` alone may not stop them (Safari with a
 * trackpad); nor is a selection or a drag ever begun on it.
 */
export function sweepableTick(tick: HTMLElement): void {
  tick.addEventListener("touchstart", blockingStart, { passive: false });
  tick.addEventListener("touchmove", refusePan, { passive: false });
  for (const type of ["mousedown", "selectstart", "dragstart"]) tick.addEventListener(type, (e) => e.preventDefault());
}

const keyOf = (li: HTMLElement): string => (li.dataset.askId ? askKey(li.dataset.askId) : reqKey(li.dataset.requestId ?? ""));

export function createInboxSweep(opts: InboxSweepOpts): InboxSweep {
  const [state, setState] = createSignal<Live | null>(null);
  const [at, setAt] = createSignal<PillAt | null>(null);
  /** The sweep now, read at once: the signal is drawn from on the next frame. */
  let s: Live | null = null;
  /** A finger down on a tick, not yet held long enough to sweep. */
  let hold: { key: string; pointer: number; x: number; y: number; since: number; timer: ReturnType<typeof setTimeout> } | null = null;
  let pointer = { x: 0, y: 0 };
  let origin = pointer;
  /** The pointer has moved since the press: from then on the list may move by itself. */
  let moved = false;
  let frame = 0;
  let scroller: HTMLElement | null = null;
  let head: HTMLElement | null = null;
  /** The scroller held still under a finger's sweep (`freeze`). */
  let frozen: HTMLElement | null = null;
  /** The click a release makes is not one more tick. */
  let swallow = false;
  let swallowTimer: ReturnType<typeof setTimeout> | undefined;
  /** The row last ticked, for Shift: its neighbours as they stood, so a range holds after it leaves the list. */
  let anchor: Anchor | null = null;

  const drawn = (): HTMLElement[] => [...(opts.list()?.querySelectorAll<HTMLElement>(ROWS) ?? [])];

  const range = createMemo(() => {
    const v = state();
    return v ? sweepRange([...v.ids], v.start, v.current) : [];
  });
  const swept = createMemo<ReadonlySet<string>>(() => new Set(bulkSafe(range(), opts.risky).filter(opts.tickable)));
  const passed = createMemo<ReadonlySet<string>>(() => new Set(range().length > 1 ? range().filter((k) => opts.risky(k) && opts.tickable(k)) : []));
  const pill = createMemo(() => {
    const v = state();
    const where = at();
    const rows = swept();
    return v && where && rows.size > 1 ? { says: opts.says([...rows]), touch: v.touch, at: where } : null;
  });

  const clearSelection = () => window.getSelection()?.removeAllRanges();
  /** The document's own, from a finger's press on a tick until it scrolls, lifts or its sweep is over (`sweepableTick`). */
  const moves = touchMoves(document, refusePan, { late: true });
  const listen = () => moves.want(!!(hold || s?.touch));
  /** Whether a press here is a sweep's, or a finger's that may become one. */
  const pressing = () => !!(s || hold);
  const letCaptureGo = (e: PointerEvent) => {
    try {
      (e.target as Element | null)?.releasePointerCapture?.(e.pointerId);
    } catch {}
  };
  const eatClick = (ms: number) => {
    swallow = true;
    clearTimeout(swallowTimer);
    swallowTimer = setTimeout(() => (swallow = false), ms);
  };

  /**
   * Holds the list still under a finger that sweeps. Refusing its moves (`refusePan`) is not enough on iOS: a finger that
   * drifted a pixel before its hold was up has had a move let through, and from then on WebKit pans whatever is refused.
   * Refused from the first move instead, a slow swipe begun on a tick would never scroll. A scroller that hides its
   * overflow has no pan to begin, and still moves by `scrollTop` near its edges. Where a scrollbar takes room (a touch
   * laptop's) it is left alone: the rows would shift, and the refused moves do there.
   */
  const freeze = (el: HTMLElement | null) => {
    if (!el || el.offsetWidth - el.clientWidth > el.clientLeft * 2) return;
    frozen = el;
    el.style.setProperty("overflow-y", "hidden");
  };
  const thaw = () => {
    frozen?.style.removeProperty("overflow-y");
    frozen = null;
  };

  const set = (v: Live | null) => {
    if (!!v !== !!s) markSweep("sweeping", v ? 1 : -1);
    sweeping = !!v;
    s = v;
    listen();
    setState(v);
    if (v) return;
    thaw();
    if (frame) cancelAnimationFrame(frame);
    frame = 0;
    setAt(null);
  };
  const dropHold = () => {
    if (!hold) return;
    clearTimeout(hold.timer);
    hold = null;
    listen();
    markSweep("sweepingHold", -1);
  };
  /** Lets it go with nothing approved; the click a release still to come makes is no tick. */
  const letGo = () => {
    dropHold();
    if (!s) return;
    clearTimeout(swallowTimer);
    swallow = true;
    set(null);
  };

  /** Where the list can be seen: its scroller's box, under a head that stays over it. */
  const view = () => {
    const b = scroller?.getBoundingClientRect() ?? { left: 0, right: innerWidth, top: 0, bottom: innerHeight };
    const top = head && scroller?.contains(head) ? Math.max(b.top, head.getBoundingClientRect().bottom) : b.top;
    return { left: b.left, right: b.right, top, bottom: b.bottom };
  };
  /** Whether a point is on the list: across its pane, from its first row's group to the pane's foot. */
  const inside = (x: number, y: number, touch: boolean): boolean => {
    const list = opts.list();
    if (!list) return false;
    const v = view();
    return x >= v.left && x <= v.right && y >= Math.max(v.top, list.getBoundingClientRect().top) && y <= v.bottom + (touch ? FINGER_SLACK_PX : 0);
  };
  /** Lights up to the row the pointer has reached. Beside the list, the sweep stays as it was lit. */
  const reach = () => {
    if (!s) return;
    const v = view();
    if (pointer.x < v.left || pointer.x > v.right) return;
    const y = Math.min(Math.max(pointer.y, v.top + 1), v.bottom - 1);
    const ids = new Set(s.ids);
    const boxes = drawn().flatMap((li) => {
      const key = keyOf(li);
      if (!ids.has(key)) return [];
      const r = li.getBoundingClientRect();
      return [{ key, top: r.top, bottom: r.bottom }];
    });
    const key = rowReached(boxes, s.start, y);
    if (key && key !== s.current) set({ ...s, current: key, wandered: s.wandered || key !== s.start });
  };
  /** Near the list's top and foot it moves by itself, each frame, lighting the rows as they come. */
  const edge = () => {
    frame = 0;
    if (!s) return;
    if (scroller && moved) {
      const v = view();
      // Beside the list nothing lights (`reach`), so nothing moves either.
      const step = pointer.x < v.left || pointer.x > v.right ? 0 : edgeStep(pointer.y, v.top, v.bottom);
      const was = scroller.scrollTop;
      if (step) scroller.scrollTop = was + step;
      if (scroller.scrollTop !== was) reach();
    }
    if (s) frame = requestAnimationFrame(edge);
  };

  const begin = (key: string, id: number, x: number, y: number, since: number, touch: boolean): boolean => {
    const list = opts.list();
    const ids = drawn().map(keyOf);
    if (!list || !ids.includes(key)) return false;
    clearSelection();
    origin = pointer = { x, y };
    moved = false;
    scroller = scrollerOf(list) as HTMLElement | null;
    head = list.closest(".main")?.querySelector<HTMLElement>(HEAD) ?? null;
    const b = scroller?.getBoundingClientRect() ?? { left: 0, top: 0, width: innerWidth };
    const toasts = [...document.querySelectorAll(".u-toast-item:not([data-leaving])")].map((t) => t.getBoundingClientRect()).filter((r) => r.width > 0 && r.left < b.left + b.width && b.left < r.right);
    setAt({ top: pillTop(PILL_HALF_H, head?.getBoundingClientRect() ?? null, b, !!(head && scroller?.contains(head)), toasts), left: b.left, width: b.width });
    set({ start: key, current: key, wandered: false, touch, pointer: id, since, ids });
    if (touch) freeze(scroller);
    frame ||= requestAnimationFrame(edge);
    return true;
  };
  /** The finger has held its tick: it sweeps from here. */
  const engage = () => {
    const h = hold;
    dropHold();
    if (h && opts.tickable(h.key) && begin(h.key, h.pointer, h.x, h.y, h.since, true)) hapticTick();
  };

  const down = (key: string, e: PointerEvent) => {
    if (!e.isPrimary) return;
    swallow = false;
    if (s) set(null);
    if (!opts.tickable(key)) return;
    if (e.pointerType === "touch") {
      letCaptureGo(e);
      dropHold();
      hold = { key, pointer: e.pointerId, x: e.clientX, y: e.clientY, since: performance.now(), timer: setTimeout(engage, TICK_HOLD_MS) };
      listen();
      markSweep("sweepingHold", 1);
      return;
    }
    // A Mac's Ctrl+click asks for a menu: no sweep.
    if (e.button !== 0 || e.ctrlKey) return;
    e.preventDefault();
    e.stopPropagation();
    letCaptureGo(e);
    begin(key, e.pointerId, e.clientX, e.clientY, performance.now(), false);
  };

  const onMove = (e: PointerEvent) => {
    if (hold && e.pointerId === hold.pointer) {
      // Moved before it was held: the finger scrolls the list.
      if (Math.hypot(e.clientX - hold.x, e.clientY - hold.y) > TICK_DRAG_PX) dropHold();
      return;
    }
    if (!s || e.pointerId !== s.pointer) return;
    // The list gone from under it (another screen), or the button found up (let go where its release was never heard).
    if (!opts.list() || (!s.touch && (e.buttons & 1) === 0)) return void (letGo(), (swallow = false));
    // Only the pointer moving extends a sweep: a row that comes under a still one is never one it crossed.
    if (e.clientX === pointer.x && e.clientY === pointer.y) return;
    dropPicked();
    pointer = { x: e.clientX, y: e.clientY };
    reach();
    // From here on the list may move by itself: a finger's hold is meant already; a mouse's press only once it is drawn
    // up or down, or onto another row, so a click with a slip in it near the list's foot never takes the rows below.
    moved ||= s.wandered || (s.touch ? Math.hypot(pointer.x - origin.x, pointer.y - origin.y) >= EDGE_AFTER_PX : Math.abs(pointer.y - origin.y) >= TICK_DRAG_PX);
  };
  const onUp = (e: PointerEvent) => {
    // A tap: its own click answers that row.
    if (hold && e.pointerId === hold.pointer) return dropHold();
    if (swallow) eatClick(e.pointerType === "touch" ? LIFT_CLICK_MS : 0);
    const v = s;
    if (!v || e.pointerId !== v.pointer) return;
    // Where it was lit, over the rows as they stood, less any that left the list meanwhile. Off the list: nothing.
    const live = drawn().map(keyOf);
    const end = sweepEnd(v, inside(e.clientX, e.clientY, v.touch) ? v.current : null, live);
    dropPicked();
    set(null);
    // A press that never left its row is the tick's own click.
    if (!v.touch && !v.wandered && end !== null) return;
    eatClick(v.touch ? LIFT_CLICK_MS : 0);
    if (end === null) return;
    if (end === v.start) {
      // A mouse brought back to where it began: nothing. A finger's lit row is taken as it lifts: held on it alone, only
      // if the row had been in its place when the finger came down.
      if (!v.touch || !(v.wandered || counts(end, v.since))) return;
    }
    const still = new Set(live);
    take(sweepRange([...v.ids], v.start, end).filter((k) => still.has(k)), end, v.start !== end);
  };
  /** Approves what can be of `keys` (`many`: more than one was meant, so none that goes by itself), from `end` for Shift. */
  const take = (keys: string[], end: string, many: boolean) => {
    anchor = makeAnchor(opts.all(), end);
    const ok = (many ? keys.filter((k) => !opts.risky(k)) : keys).filter(opts.tickable);
    if (ok.length) opts.approve(ok);
  };
  /** Whether a press on a row's tick that began at `at` counts: one that goes by itself, or that no Undo takes back, waits longer, as on its ask. */
  const counts = (key: string, at: number): boolean => (opts.risky(key) || opts.final?.(key) ? pressSettled : pressCounts)(`row:${keyId(key)}`, at);
  const tick = (key: string, e: MouseEvent) => {
    e.stopPropagation();
    // A click with no press of a pointer (the keyboard's) is never a release's.
    if (swallow && e.detail > 0) return void (swallow = false);
    // Only a row that had been in its place for a while takes a press: never one that just moved under the pointer.
    if (!counts(key, clickStart(e))) return;
    if (e.shiftKey) {
      e.preventDefault();
      clearSelection();
    }
    // Shift: every row from the last ticked, as a drag would take them.
    const keys = e.shiftKey ? shiftRange(drawn().map(keyOf), anchor, key) : [key];
    take(keys, key, keys.length > 1);
  };

  const onDown = (e: PointerEvent) => {
    // A new press: the click of the one before it has come, or never will.
    if (e.isPrimary) swallow = false;
    // A second finger lets a hold or a finger's sweep go.
    if ((hold && e.pointerId !== hold.pointer) || (s?.touch && e.pointerId !== s.pointer)) letGo();
  };
  const onCancel = (e: PointerEvent) => {
    if (hold && e.pointerId === hold.pointer) dropHold();
    if (!s || e.pointerId !== s.pointer) return;
    dropPicked();
    set(null);
  };
  /** The click a sweep's release makes anywhere but on a tick (a row's own button, a group's head) opens nothing. */
  const onClick = (e: MouseEvent) => {
    if (!swallow || e.detail === 0 || (e.target as Element | null)?.closest?.(TICKS)) return;
    swallow = false;
    e.preventDefault();
    e.stopPropagation();
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.key !== "Escape" || !s) return;
    e.preventDefault();
    e.stopPropagation();
    letGo();
  };
  // A press drawn across rows never selects their words or drags them, and a held finger opens no callout.
  const onSelect = (e: Event) => {
    if (pressing()) e.preventDefault();
  };
  // What the browser picks all the same (WebKit's long press asks no `selectstart`) is let go as it comes.
  const onSelection = () => {
    if (pressing()) dropPicked();
  };
  const onMenu = (e: Event) => {
    if (pressing()) e.preventDefault();
  };

  window.addEventListener("pointermove", onMove);
  window.addEventListener("pointerup", onUp);
  window.addEventListener("pointercancel", onCancel);
  window.addEventListener("pointerdown", onDown, true);
  window.addEventListener("click", onClick, true);
  window.addEventListener("keydown", onKey, true);
  window.addEventListener("blur", letGo);
  document.addEventListener("selectstart", onSelect, true);
  document.addEventListener("selectionchange", onSelection, true);
  document.addEventListener("dragstart", onSelect, true);
  document.addEventListener("contextmenu", onMenu, true);
  onCleanup(() => {
    dropHold();
    clearTimeout(swallowTimer);
    if (frame) cancelAnimationFrame(frame);
    if (s) markSweep("sweeping", -1);
    if (s) sweeping = false;
    thaw();
    s = null;
    moves.stop();
    window.removeEventListener("pointermove", onMove);
    window.removeEventListener("pointerup", onUp);
    window.removeEventListener("pointercancel", onCancel);
    window.removeEventListener("pointerdown", onDown, true);
    window.removeEventListener("click", onClick, true);
    window.removeEventListener("keydown", onKey, true);
    window.removeEventListener("blur", letGo);
    document.removeEventListener("selectstart", onSelect, true);
    document.removeEventListener("selectionchange", onSelection, true);
    document.removeEventListener("dragstart", onSelect, true);
    document.removeEventListener("contextmenu", onMenu, true);
  });

  // Of the head's own controls, those the count stands over give way; the rest stay (the screen keeps its name, the tab
  // its mark). No layout moves.
  createEffect(
    pill,
    (p) => {
      const h = head;
      if (!p || !h) return;
      const mid = p.at.left + p.at.width / 2;
      const half = PILL_HALF_W + PILL_VERB_HALF_W * (p.says.length - 1);
      const under = [...h.querySelectorAll<HTMLElement>("h1, button, a")].filter((c) => {
        const r = c.getBoundingClientRect();
        return r.width > 0 && r.left < mid + half && r.right > mid - half;
      });
      for (const c of under) c.dataset.underCount = "";
      return () => {
        for (const c of under) delete c.dataset.underCount;
      };
    },
  );

  return { swept, passed, pill, down, tick };
}
