// The long lists of models in Settings (a provider's 460, pill-router's, a harness's on one source or several): only the
// rows near what is on screen are on the page, between spacers as tall as the rows left out. A list of `VIRTUAL_ABOVE`
// rows or fewer is drawn whole, with no spacer. And the search over one (`createFind`).
//
// A row's height is measured once it is drawn; until then it is taken to be as tall as those measured are on average. The
// page scrolls natively, and under a finger on an iPhone or iPad it is never written to while it does: a write mid-fling is
// what they draw as the list yanked back. Rows met from below (after a jump down) may come out other than guessed: the
// spacer over them takes that up (`shift`), so the row being read stays put, and gives it back with one write once the
// scroll has rested. Read on up to the top with no rest, it has to go on the way: under such a finger bit by bit (`eased`),
// the rows a little faster or slower than it; where a scroll takes a write at any time, by one as the first row comes near.

import { For, createEffect, createMemo, createSignal, flush, onCleanup, untrack } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";

/** The most rows a list has and is still drawn whole. */
export const VIRTUAL_ABOVE = 50;
/** Drawn beyond the screen on each side (px), and never fewer rows than this. */
const OVERSCAN = 600;
const SIDE = 8;
/** The most rows drawn, unless the screen itself and `SIDE` on each side are more. */
const MOST = 40;
/** Rows no longer wanted that may stay drawn at each end: see `steady`. */
const SLACK = 2;
/** Times the window is found again within one frame, as what it drew is measured. */
const TRIES = 4;
/** Drawn before the list knows where it stands. */
const FIRST = 20;
/** A row's height before any is measured (px). */
const GUESS = 76;
const GUESS_PHONE = 108;
/** With no scroll for this long, and no finger on it, the list is at rest. */
const REST_MS = 320;
/** Chrome's scroll takes a write and flings on, Android's as well; no other's is known to under a finger. */
const FLINGS_ON = /Chrome\//.test(globalThis.navigator?.userAgent ?? "");
/** Typed in a long list, how long the filter waits for the next letter. */
const TYPING_MS = 50;

// ------------------------------------------------------------ where the rows are: pure

/** Where each row starts, and after the last one the height of them all. */
export function offsetsOf(keys: readonly string[], sizes: ReadonlyMap<string, number>, guess: number): Float64Array {
  const off = new Float64Array(keys.length + 1);
  for (let i = 0; i < keys.length; i++) off[i + 1] = off[i]! + (sizes.get(keys[i]!) ?? guess);
  return off;
}

/** The row `y` falls in: the first or the last where it is past either end. */
export function rowAt(off: Float64Array, y: number): number {
  let [lo, hi] = [0, Math.max(0, off.length - 2)];
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (off[mid]! <= y) lo = mid;
    else hi = mid - 1;
  }
  return lo;
}

/** The rows to draw (`end` not among them) for a screen that shows `lo` to `hi` of the list. */
export function windowOf(off: Float64Array, lo: number, hi: number): { start: number; end: number } {
  const last = off.length - 2;
  const [first, final] = [rowAt(off, lo), rowAt(off, hi)];
  // What is always drawn, then as much of the overscan as `MOST` leaves room for, the same on both sides.
  const [least, most] = [Math.max(0, first - SIDE), Math.min(last, final + SIDE)];
  const room = Math.max(0, Math.floor((MOST - (most - least + 1)) / 2));
  return {
    start: Math.max(Math.min(least, rowAt(off, lo - OVERSCAN)), least - room, 0),
    end: Math.min(Math.max(most, rowAt(off, hi + OVERSCAN)), most + room, last) + 1,
  };
}

/**
 * `want`, but for an end of `now` that draws a row or two more: that one stays. Drawing a row can move the page by itself (a
 * row met taller than guessed, at the end of the scroll), which must not be what drops the row again.
 */
export function steady(now: { start: number; end: number }, want: { start: number; end: number }, n: number): { start: number; end: number } {
  return {
    start: now.start <= want.start && want.start - now.start <= SLACK ? now.start : want.start,
    end: now.end >= want.end && now.end - want.end <= SLACK && now.end <= n ? now.end : want.end,
  };
}

export interface Span {
  start: number;
  end: number;
  /** What the spacer over `start` holds beyond the rows it stands for (px). */
  shift: number;
}
export type Part = { row: number } | { gap: number; id: string };

/**
 * The list from its top: its rows drawn, `pins` among them wherever they are, and a spacer for each run left out. All that is
 * over `start`, rows kept there and spacers, comes to `off[start] + shift`, however few spacers there are to hold it.
 */
export function partsOf(off: Float64Array, span: Span, pins: readonly number[]): Part[] {
  const n = off.length - 1;
  const [start, end] = [Math.min(span.start, n), Math.min(span.end, n)];
  const kept = [...new Set(pins)].filter((i) => i >= 0 && i < n).sort((a, b) => a - b);
  const run = (from: number, to: number, rows: readonly number[], id: (slot: number) => string) => {
    const out: Part[] = [];
    let next = from;
    [...rows, to].forEach((i, slot) => {
      if (off[i]! > off[next]!) out.push({ gap: off[i]! - off[next]!, id: id(slot) });
      if (slot < rows.length) out.push({ row: i });
      next = i + 1;
    });
    return out;
  };
  // A spacer is named by its place from the list's own end on its side. So the one there stays as the window leaves a kept
  // row behind, and the new one comes between those two: that row is never moved in the page, which takes the keyboard off it.
  const over = run(0, start, kept.filter((i) => i < start), (slot) => `above-${slot}`);
  const under = kept.filter((i) => i >= end);
  // The spacer nearest the window takes the shift, those further up what is more than it can give.
  let left = span.shift;
  for (let i = over.length - 1; i >= 0 && left; i--) {
    const p = over[i]!;
    if (!("gap" in p)) continue;
    const gap = p.gap + left;
    over[i] = { gap: Math.max(0, gap), id: p.id };
    // All of it, or what is over: never the rest of a sum, which would be a spacer of its own.
    left = Math.min(0, gap);
  }
  // None there to take it: one over them all.
  if (left > 0) over.unshift({ gap: left, id: "lead" });
  const drawn = Array.from({ length: end - start }, (_, i): Part => ({ row: start + i }));
  return [...over, ...drawn, ...run(end, n, under, (slot) => `below-${under.length - slot}`)].filter((p) => "row" in p || p.gap > 0);
}

/** The most the spacers over `start` can give up (px): what is there but for the rows `pins` keeps drawn. */
export function roomOver(off: Float64Array, start: number, pins: readonly number[]): number {
  let room = off[start] ?? 0;
  for (const i of new Set(pins)) if (i >= 0 && i < start) room -= off[i + 1]! - off[i]!;
  return Math.max(0, room);
}

/**
 * The shift still held once the screen's top has gone from `from` to `lo` in the list. Down, or where it is: all of it. Up:
 * as much less as the way left to `end` is shorter, so it comes to nothing there and never goes in one step.
 */
export function eased(shift: number, from: number, lo: number, end: number): number {
  if (!shift || lo >= from) return shift;
  return from > end ? (shift * Math.max(0, lo - end)) / (from - end) : 0;
}

// ------------------------------------------------------------ the list

type Piece<T> = { key: string; item: T } | { key: string; gap: number };

/** `rows` (plain data, all of them), each the object it was in `was` where it says the same. */
export function asBefore<T extends object>(rows: readonly T[], was: readonly T[], by: (row: T) => string): readonly T[] {
  const old = new Map(was.map((row) => [by(row), row] as const));
  return rows.map((row) => {
    const o = old.get(by(row));
    return o && (o === row || JSON.stringify(o) === JSON.stringify(row)) ? o : row;
  });
}

/** Written only where it says something else: a row that stays as it is is left alone. */
const say = (el: Element, name: string, to: string | null) => {
  if (el.getAttribute(name) === to) return;
  if (to === null) el.removeAttribute(name);
  else el.setAttribute(name, to);
};

/** What Solid puts a list's rows in order by, where there is one. */
type Mover = { moveBefore?: (node: Node, before: Node | null) => void };

/**
 * `ul` given a `moveBefore` that never moves the row with the keyboard in it: those between it and its place go to its other
 * side. Taken out and put in again (WebKit has no `moveBefore`) it loses the keyboard; moved by the browser's own it keeps it,
 * but Chrome then scrolls back to it, so Home or the wheel after a switch is pressed gets nowhere.
 */
export function keepsFocus(ul: HTMLElement): void {
  if (Object.hasOwn(ul, "moveBefore")) return;
  const own = (ul as Mover).moveBefore;
  const put = (node: Node, before: Node | null) => void (own ? own.call(ul, node, before) : ul.insertBefore(node, before));
  (ul as Mover).moveBefore = (node, before) => {
    if (node === before) return;
    if (!node.contains(document.activeElement)) return put(node, before);
    const after = !before || !!(node.compareDocumentPosition(before) & Node.DOCUMENT_POSITION_FOLLOWING);
    if (after) while (node.nextSibling !== before) put(node.nextSibling!, node);
    else {
      const stop = node.nextSibling;
      for (let x: Node = before; x !== node; ) {
        const next = x.nextSibling!;
        put(x, stop);
        x = next;
      }
    }
  };
}

const sameList = (a: readonly string[], b: readonly string[]) => a === b || (a.length === b.length && a.every((k, i) => k === b[i]));

/**
 * The rows of a `<ul>`, each an `<li>` that `children` draws. `keepKey` names a row that stays drawn wherever the screen is
 * (its editor is open); so does the row with the keyboard in it.
 */
export function VirtualRows<T extends object>(props: { each: readonly T[]; by: (item: T) => string; keepKey?: string; children: (item: Accessor<T>) => JSX.Element }): JSX.Element {
  const by = untrack(() => props.by);
  const draw = untrack(() => props.children);
  // What the hub writes of one row comes back as a new object for each: only those that differ are told of it.
  const each = createMemo((was?: readonly T[]) => asBefore(props.each, was ?? [], by));
  const keys = createMemo(() => each().map(by), { equals: sameList });
  const places = createMemo(() => new Map(keys().map((k, i) => [k, i] as const)));

  const sizes = new Map<string, number>();
  /** Counts each change to `sizes`: what is drawn from them is drawn again. */
  let heights = 0;
  let known: { keys: readonly string[]; heights: number; off: Float64Array } | null = null;
  const offsets = (list: readonly string[]) => {
    if (known?.keys !== list || known.heights !== heights) {
      let sum = 0;
      sizes.forEach((h) => (sum += h));
      const guess = sizes.size ? sum / sizes.size : document.documentElement.dataset.uAt === "phone" ? GUESS_PHONE : GUESS;
      known = { keys: list, heights, off: offsetsOf(list, sizes, guess) };
    }
    return known.off;
  };

  type Now = Span & { focus: string; heights: number };
  /** The window found last. `span` says it changed; one found as the list is drawn (`stand`) is read here alone. */
  let now: Now = { start: 0, end: FIRST, shift: 0, focus: "", heights: 0 };
  const [span, setSpan] = createSignal<Now>(now, { ownedWrite: true });
  const put = (next: Now) => {
    if ((Object.keys(next) as Array<keyof Now>).every((k) => next[k] === now[k])) return;
    now = next;
    setSpan(next);
  };

  // A model's piece is one object for as long as the model is, so a scroll tells the rows that stay nothing.
  const held = new WeakMap<T, Piece<T>>();
  const pieceOf = (item: T): Piece<T> => {
    let p = held.get(item);
    if (!p) held.set(item, (p = { key: by(item), item }));
    return p;
  };
  const pinned = (at: ReadonlyMap<string, number>, keep: string | undefined, focus: string) => [keep, focus].map((k) => (k ? (at.get(k) ?? -1) : -1));
  /** The keys last drawn from: another list than those has its window found before the rows on screen go. */
  let from: readonly string[] | null = null;
  const pieces = createMemo((): Piece<T>[] => {
    const all = each();
    const names = keys();
    const was = from;
    from = names;
    if (all.length <= VIRTUAL_ABOVE) return all.map(pieceOf);
    span();
    if (was && was !== names) untrack(() => stand(names));
    return partsOf(offsets(names), now, pinned(places(), props.keepKey, now.focus)).map((p) => ("row" in p ? pieceOf(all[p.row]!) : { key: `\u0000${p.id}`, gap: p.gap }));
  });

  // ---------------------------------------------------------- measured, and moved as the page scrolls

  const drawn = new Map<string, HTMLElement>();
  const keyOf = new WeakMap<Element, string>();
  const watched = new Set<Element>();
  let list: HTMLElement | null = null;
  /** Everything around the list that scrolls, and so cuts it off. */
  let cuts: HTMLElement[] = [];
  /** What the list keeps over its first row and under its last (px). */
  let pads = { over: 0, under: 0 };
  /** Those of them told not to hold the page still: see `free`. */
  let freed: HTMLElement[] = [];
  /** The row at the top of the screen, and where in the list it stands (px): it stays there whatever is measured. */
  let reading: { key: string; at: number } | null = null;
  /** Where in the list the top of the screen was at the last look, and how far over it the rows were drawn. */
  let last = { lo: 0, over: 0 };
  let width = 0;
  let frame = 0;
  /** Looks since the last frame, each brought on by what the one before it drew. */
  let tries = 0;
  let resting: ReturnType<typeof setTimeout> | undefined;
  let touched = false;
  /** Scrolled by a finger, or a pad on what has a touch screen, where a write would stop its fling. */
  let finger = !FLINGS_ON && navigator.maxTouchPoints > 0;
  let giving = false;
  /** How tall the list is held to be (px): see `hold`. */
  let tallest = 0;

  const measured = (key: string, h: number) => {
    if (h <= 0 || Math.abs((sizes.get(key) ?? 0) - h) < 0.05) return;
    sizes.set(key, h);
    heights++;
  };
  const measure = (el: HTMLElement, key: string) => measured(key, el.getBoundingClientRect().height);
  /** Another width wraps every row anew: what was measured at the last one says nothing. */
  const rewrapped = () => {
    if (!list?.clientWidth || list.clientWidth === width) return;
    width = list.clientWidth;
    sizes.clear();
    drawn.forEach(measure);
  };
  /** What the spacer above has to take up for the row being read to stay where it is. */
  const shiftFor = (off: Float64Array) => {
    const i = reading && untrack(places).get(reading.key);
    return i === undefined || i === null ? 0 : reading!.at - off[i]!;
  };
  /** A shift the rows over `start` have the room for: over the first row there may be more than its place, never less. */
  const roomed = (off: Float64Array, start: number, shift: number, focus: string) => Math.max(shift, -roomOver(off, start, pinned(untrack(places), untrack(() => props.keepKey), focus)));
  /** From where to where in `el`, the list, the screen shows. */
  const screenOn = (el: HTMLElement) => {
    const box = el.getBoundingClientRect();
    if (!box.width) return null;
    let [top, bottom] = [0, innerHeight];
    for (const c of cuts) {
      const b = c.getBoundingClientRect();
      [top, bottom] = [Math.max(top, b.top), Math.min(bottom, b.bottom)];
    }
    bottom = Math.max(top, bottom);
    const first = box.top + pads.over;
    return { lo: top - first, hi: bottom - first, top, bottom };
  };
  /** The row with the keyboard in it. */
  const focused = () => {
    let row: Element | null = document.activeElement;
    while (row && row.parentElement !== list) row = row.parentElement;
    return (row && keyOf.get(row)) ?? "";
  };
  /**
   * Another list, still to be drawn: its window is found from where the screen is, before the rows there now are taken from
   * under it. The row being read stays put where it is among the new ones too; else the page stays scrolled as far as it is.
   */
  const stand = (all: readonly string[]) => {
    reading = null;
    now = { ...now, shift: 0 };
    const ul = drawn.values().next().value?.parentElement;
    if (!ul?.isConnected) return;
    if (ul !== list) listen(ul);
    rewrapped();
    // Drawn whole until now, its rows were never measured, or not since they changed.
    drawn.forEach(measure);
    const seen = screenOn(ul);
    if (!seen) return;
    hold(ul);
    // Laid out as held before any row goes.
    ul.getBoundingClientRect();
    free();
    const { start, end } = windowOf(offsets(all), seen.lo, seen.hi);
    now = { start, end, shift: 0, focus: focused(), heights };
    last = { lo: seen.lo, over: 0 };
    for (const [key, el] of drawn) {
      const b = el.getBoundingClientRect();
      const i = b.bottom > seen.top && b.top < seen.bottom ? places().get(key) : undefined;
      const at = b.top - seen.top + seen.lo;
      if (i !== undefined && i >= start && i < end && (!reading || at < reading.at)) reading = { key, at };
    }
  };
  /**
   * While the list moves, the browser is not to hold the page still by what is on it (scroll anchoring, WebKit's too by now):
   * it would by "Add a model", say, once the rows over that are others, and add its own to the shift. At rest it may again.
   */
  const free = () => {
    freed = cuts;
    for (const c of freed) c.style.overflowAnchor = "none";
    wait();
  };
  const bind = () => {
    for (const c of freed) c.style.overflowAnchor = "";
    freed = [];
  };
  /** What scrolls the list: the box with the furthest to go, not one in it that a pixel or two stick out of. */
  const paneNow = () => {
    const far = (el: Element) => el.scrollHeight - el.clientHeight;
    return cuts.reduce<Element | null>((a, c) => (a && far(a) >= far(c) ? a : c), document.scrollingElement);
  };
  /**
   * The list never shorter than it is now. WebKit may lay the page out with rows taken out and those for them not there yet:
   * the page is that much shorter for a moment, and one scrolled further than that is cut off there and stays so.
   */
  const hold = (el: HTMLElement) => {
    const end = el.lastElementChild?.getBoundingClientRect().bottom;
    const tall = end === undefined ? 0 : end + pads.under - el.getBoundingClientRect().top;
    if (Math.abs(tall - tallest) < 0.5) return;
    tallest = tall;
    el.style.alignContent = "start";
    el.style.boxSizing = "border-box";
    el.style.minHeight = `${tall}px`;
  };
  const release = (el: HTMLElement) => {
    tallest = 0;
    el.style.alignContent = el.style.boxSizing = el.style.minHeight = "";
  };
  /** Finds the rows to draw for where the screen is now. */
  const look = () => {
    const all = untrack(keys);
    if (giving || all.length <= VIRTUAL_ABOVE || !list?.isConnected) return;
    rewrapped();
    const seen = screenOn(list);
    if (!seen) return;
    hold(list);
    const { lo, hi } = seen;
    const off = offsets(all);
    let shift = lo > 0 ? shiftFor(off) : 0;
    // A shift down is gone by the first row, over which there is room for it; one up, by the last row over the window.
    if (finger) shift = eased(shift, last.lo, lo, shift > 0 ? 0 : last.over + (SLACK * off[all.length]!) / all.length);
    const y = lo - shift;
    const { start, end } = steady(now, windowOf(off, y, hi - shift), all.length);
    const focus = focused();
    // What the spacers are not to hold, the scroll does, before either is painted: in whole pixels, as it may take no other.
    const by = finger ? 0 : Math.round((start ? roomed(off, start, shift, focus) : 0) - shift);
    const holds = finger ? roomed(off, start, shift, focus) : shift + by;
    const at = rowAt(off, y);
    reading = { key: all[at]!, at: off[at]! + holds };
    last = { lo: y + holds, over: y - off[start]! };
    put({ start, end, shift: holds, focus, heights });
    const scrolled = by && paneNow();
    if (scrolled) scrolled.scrollTop += by;
  };
  const soon = () => {
    frame ||= requestAnimationFrame(() => {
      frame = tries = 0;
      look();
    });
  };
  /** At rest, what the spacer took up is given back: it and the scroll change together, so nothing moves on screen. */
  const rest = () => {
    if (touched) return wait();
    const by = Math.round(now.shift);
    const scrolled = by && reading && paneNow();
    if (scrolled) {
      reading!.at -= by;
      // The rows stay as they are until the scroll is written: it brings the next look.
      giving = true;
      put({ ...now, shift: now.shift - by });
      flush();
      giving = false;
      scrolled.scrollTop -= by;
    }
    bind();
  };
  const wait = () => {
    clearTimeout(resting);
    resting = setTimeout(rest, REST_MS);
  };

  const sizer = new ResizeObserver((seen) => {
    const was = heights;
    const wide = width;
    rewrapped();
    if (list && tallest) hold(list);
    for (const e of seen) {
      const key = keyOf.get(e.target);
      if (key === undefined || !e.contentRect.width) continue;
      measured(key, e.borderBoxSize?.[0]?.blockSize ?? e.target.getBoundingClientRect().height);
    }
    if (heights === was) return;
    // The spacers now, before this frame is painted; other rows in the next one, as an observer never sees those it adds.
    // (Its width changed, every row did: then at once, as those drawn may be far too few.)
    if (width === wide) tries = TRIES;
    const off = offsets(untrack(keys));
    put({ ...now, shift: roomed(off, now.start, shiftFor(off), now.focus), heights });
    soon();
    if (now.shift) wait();
  });

  const onScroll = (e: Event) => {
    if (!list || untrack(keys).length <= VIRTUAL_ABOVE || !(e.target as Node).contains(list)) return;
    soon();
    free();
  };
  const cutsOf = (el: HTMLElement) => {
    const out: HTMLElement[] = [];
    for (let x = el.parentElement; x && x !== document.body; x = x.parentElement) if (/auto|scroll/.test(getComputedStyle(x).overflowY)) out.push(x);
    return out;
  };
  const around = (el: HTMLElement) => {
    cuts = cutsOf(el);
    const c = getComputedStyle(el);
    pads = { over: parseFloat(c.paddingTop) + parseFloat(c.borderTopWidth) || 0, under: parseFloat(c.paddingBottom) + parseFloat(c.borderBottomWidth) || 0 };
  };
  const onResize = () => {
    if (list) around(list);
    soon();
  };
  // Its end is told to what was touched alone, which may have left the page by then: heard there, never from the window.
  const onLift = (e: TouchEvent) => {
    touched = e.touches.length > 0;
    if (!touched) for (const k of ["touchend", "touchcancel"] as const) (e.currentTarget as HTMLElement).removeEventListener(k, onLift);
  };
  const onTouch = (e: TouchEvent) => {
    touched = true;
    finger = !FLINGS_ON;
    for (const k of ["touchend", "touchcancel"] as const) (e.target as HTMLElement).addEventListener(k, onLift, { passive: true });
  };
  const passive = { passive: true, capture: true } as const;
  /** Heard only once the list is long, from the page the rows are in. */
  const listen = (el: HTMLElement) => {
    if (!list) {
      addEventListener("scroll", onScroll, passive);
      addEventListener("resize", onResize, { passive: true });
      window.visualViewport?.addEventListener("resize", onResize, { passive: true });
      addEventListener("touchstart", onTouch, passive);
    }
    list = el;
    around(el);
    keepsFocus(el);
  };
  onCleanup(() => {
    sizer.disconnect();
    if (list) release(list);
    bind();
    cancelAnimationFrame(frame);
    clearTimeout(resting);
    removeEventListener("scroll", onScroll, passive);
    removeEventListener("resize", onResize);
    window.visualViewport?.removeEventListener("resize", onResize);
    removeEventListener("touchstart", onTouch, passive);
  });

  // Drawn: what is new is measured before it is painted, and the window found again from what it came to.
  createEffect(
    () => [pieces(), keys().length] as const,
    ([, n]) => {
      const long = n > VIRTUAL_ABOVE;
      const ul = drawn.values().next().value?.parentElement;
      if (long && ul && ul !== list) listen(ul);
      if (!long && tallest && list) release(list);
      const at = untrack(places);
      drawn.forEach((el, key) => {
        if (long && !watched.has(el)) {
          watched.add(el);
          sizer.observe(el);
        }
        // Which of how many it is, for a screen reader: the page holds only some of them.
        say(el, "aria-posinset", long ? `${(at.get(key) ?? 0) + 1}` : null);
        say(el, "aria-setsize", long ? `${n}` : null);
      });
      // What the list ends with, below its rows ("Add a model"), may open and close.
      const end = long && ul?.lastElementChild;
      if (end && !watched.has(end) && !keyOf.has(end) && !end.classList.contains("acx-vpad")) {
        watched.add(end);
        sizer.observe(end);
      }
      // Measured once all is written, so the page is laid out once and not again for each row.
      if (long) drawn.forEach((el, key) => sizes.has(key) || measure(el, key));
      // Found again at once, before the paint; should it still not settle, in the next frame, so it can never hold up the page.
      if (tries++ < TRIES) look();
      else if (long) soon();
    },
  );

  return (
    <For each={pieces()} keyed={(p) => p.key}>
      {(p) => {
        const first = untrack(p);
        if ("gap" in first) return <li class="acx-vpad" role="presentation" aria-hidden="true" style={{ height: `${(p() as { gap: number }).gap}px` }} />;
        const el = draw(() => (p() as { item: T }).item);
        if (el instanceof HTMLElement) {
          drawn.set(first.key, el);
          keyOf.set(el, first.key);
          onCleanup(() => {
            if (drawn.get(first.key) === el) drawn.delete(first.key);
            watched.delete(el);
            sizer.unobserve(el);
          });
        }
        return el;
      }}
    </For>
  );
}

// ------------------------------------------------------------ its search

/**
 * The search over a list: `q` is what the field shows, at once; `asked` what the rows are found by, a moment after the last
 * letter in a long list, so fast typing never queues one filter behind another; `found` the rows.
 */
export function createFind<T>(rows: Accessor<readonly T[]>, words: (row: T) => string) {
  const [q, setQ] = createSignal("");
  const [asked, setAsked] = createSignal("");
  // Each row's words once, and only while something is asked for.
  const indexed = createMemo(() => rows().map((row) => ({ row, words: words(row).toLowerCase() })), { lazy: true });
  const found = createMemo((): readonly T[] => {
    const w = asked().trim().toLowerCase();
    return w ? indexed().filter((r) => r.words.includes(w)).map((r) => r.row) : rows();
  });
  let typing: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => clearTimeout(typing));
  const type = (text: string) => {
    setQ(text);
    clearTimeout(typing);
    if (!text.trim() || untrack(rows).length <= VIRTUAL_ABOVE) setAsked(text);
    else typing = setTimeout(() => setAsked(text), TYPING_MS);
  };
  return { q, type, asked: createMemo(() => asked().trim()), found };
}
