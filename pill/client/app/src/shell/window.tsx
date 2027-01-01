// A long list drawn a window at a time: the rows in view plus a margin are
// in the page, the rest are spacers of the right height. Only the rows
// drawn watch their row, so a list of ten thousand costs what a screenful
// does. Each row's height is its own, measured once it is drawn (a name on
// two lines is taller than one on one); a row never drawn is guessed at the
// shortest seen. As rows above the view are drawn or measured, the row read
// at the view's top is kept where it was, so the list never jumps under the
// reader. A row holding focus in view is the one kept instead, in a list of any
// length, and through rows put in, taken out or moved above it too.

import { For, createEffect, createMemo, createSignal, flush, onCleanup, untrack } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import { anchorShift, focusAnchorShift, listTopBy, movedItself, offsetsOf, spanOf, swappedDown, windowAt, windowOf } from "./windowing";
import type { FocusSeen } from "./windowing";
import { createReflow, translateYOf } from "./spatialTransition";

export { windowOf };

/** Under this many keys a list is drawn whole: there is nothing to save. */
export const WINDOW_FROM = 60;

/** How long after Alt+Up or Alt+Down in a list its focused row's own move is taken for the person's (as `keptFocus`). */
const STEP_FOR_MS = 3000;

const SCROLLS = /(auto|scroll|overlay)/;
const CLIPS = /(auto|scroll|overlay|hidden|clip)/;

/**
 * The first ancestor that scrolls (its `overflow-y` lets it), or the page.
 * Whether it overflows yet does not matter: a list that is short now can
 * grow past its box later.
 */
export function scrollerOf(el: Element | null): Element | null {
  for (let at = el?.parentElement ?? null; at; at = at.parentElement) {
    if (SCROLLS.test(getComputedStyle(at).overflowY)) return at;
  }
  return null;
}

/** Every ancestor that cuts off what is outside it: what is in view is inside all of them and the page. */
function clipsOf(el: Element): Element[] {
  const out: Element[] = [];
  for (let at = el.parentElement; at && at !== document.documentElement && at !== document.body; at = at.parentElement) {
    if (CLIPS.test(getComputedStyle(at).overflowY)) out.push(at);
  }
  return out;
}

/** Where a drawn row sits in the whole list, for `aria-posinset` and `aria-setsize`. */
export interface RowAt {
  /** 1-based, in the whole list. */
  pos: Accessor<number>;
  /** How many the whole list holds. */
  size: Accessor<number>;
  /** How tall its row was measured (or is guessed), for a stand-in drawn while the row is not read yet. */
  height: Accessor<number>;
}

/**
 * Stands in for a row whose data is not read yet, as tall as the row is taken to be: a list drawn before its rows are
 * read keeps its length, and the rows under it do not jump up and back down as it is read.
 */
export function PendingRow(props: { at: RowAt }): JSX.Element {
  return (
    <li
      data-pending
      aria-hidden="true"
      aria-posinset={props.at.pos()}
      aria-setsize={props.at.size()}
      style={{ height: `${props.at.height()}px`, "list-style": "none", padding: "0", margin: "0", border: "0" }}
    />
  );
}

/**
 * Draws `keys` a window at a time inside a `<ul>` (or `tag`), keeping
 * `pin` (the thread on screen) and the row holding focus drawn wherever
 * they are. Short lists are drawn whole. Each row is given where it sits
 * (`at`): its `<li>` carries `aria-posinset={at.pos()}` and
 * `aria-setsize={at.size()}`, so a reader knows the list's real length and
 * focus can be followed.
 */
export function Windowed(props: {
  keys: string[];
  /** A row's height until one is measured. */
  rowHeight: number;
  margin?: number;
  class?: string;
  id?: string;
  tag?: "ul" | "ol";
  /** Drawn wherever it is, such as the thread on screen. */
  pin?: string | null;
  /** Told which keys are drawn, each time they change. */
  onShown?: (keys: string[]) => void;
  children: (key: string, at: RowAt) => JSX.Element;
}): JSX.Element {
  let list: HTMLElement | undefined;
  const [range, setRange] = createSignal({ start: 0, end: 0 }, { ownedWrite: true });
  const [focused, setFocused] = createSignal<string | null>(null, { ownedWrite: true });
  const margin = () => props.margin ?? 12;
  const whole = () => props.keys.length < WINDOW_FROM;

  // Each row's height as measured, the gap after it included (the distance from its top to the next one's), by key.
  // A row not measured yet is guessed at the shortest measured: most rows are one line. Kept apart from the page's
  // reactivity; `version` says they changed.
  const sizes = new Map<string, number>();
  let guess = 0;
  // The list's own gap between rows (a grid's or a flex's): a spacer is followed by one too, so it is that much
  // shorter than the rows it stands for.
  let gap = 0;
  // The width the heights were measured at: at another, names wrap otherwise and every height is measured again.
  let width = 0;
  let keysSeen: string[] | null = null;
  const [version, setVersion] = createSignal(0, { ownedWrite: true });
  // Before any row is measured: the height asked for and the list's gap after it, as a measured height counts it.
  const est = () => guess || props.rowHeight + gap;
  const offsets = createMemo(() => {
    version();
    return offsetsOf(props.keys, sizes, est());
  });

  // What cuts the view off, found again whenever the list's length or a size changes; the first of them that scrolls.
  let clips: Element[] = [];
  let scroller: Element | null = null;
  let stale = true;
  let ro: ResizeObserver | null = null;
  const watch = (els: Element[]) => {
    if (!ro || !list) return;
    ro.disconnect();
    ro.observe(list);
    for (const el of els) ro.observe(el);
  };
  const resolve = () => {
    if (!list || !list.isConnected) return;
    stale = false;
    const next = clipsOf(list);
    const same = next.length === clips.length && next.every((el, i) => el === clips[i]);
    clips = next;
    scroller = next.find((el) => SCROLLS.test(getComputedStyle(el).overflowY)) ?? document.scrollingElement;
    // Watching again only when they changed: a new watch reports at once, and that would come back here.
    if (!same) watch(next);
  };

  /** Each key's place in the whole list. */
  const index = createMemo(() => {
    const m = new Map<string, number>();
    props.keys.forEach((k, i) => m.set(k, i));
    return m;
  });
  const keyOf = (li: Element): string | undefined => {
    const pos = Number(li.getAttribute("aria-posinset") ?? 0);
    return pos > 0 ? props.keys[pos - 1] : undefined;
  };
  const drawnRows = () => (list ? [...list.querySelectorAll<HTMLElement>(":scope > li:not([data-spacer])")] : []);

  /** The part of the page the list can be seen in: inside every clip and the window. */
  const viewOf = () => {
    let top = 0;
    let bottom = window.innerHeight;
    for (const c of clips) {
      const r = c.getBoundingClientRect();
      top = Math.max(top, r.top);
      bottom = Math.min(bottom, r.bottom);
    }
    return { top, bottom };
  };

  // Each drawn row's height, from its top to the next thing laid out after it (a row, or a spacer whose top is where
  // the next row would be); the last, its own height and the gap. A stand-in (`PendingRow`) is not measured: it is
  // only as tall as it was guessed.
  const record = (): boolean => {
    if (!list) return false;
    let changed = false;
    const g = parseFloat(getComputedStyle(list).rowGap) || 0;
    if (g !== gap) (gap = g), (changed = true);
    for (const li of drawnRows()) {
      if (li.hasAttribute("data-pending")) continue;
      const k = keyOf(li);
      if (k === undefined) continue;
      const r = li.getBoundingClientRect();
      if (r.height <= 0) continue;
      let next = li.nextElementSibling;
      while (next && next.getAttribute("data-gap") === "0") next = next.nextElementSibling;
      const nr = next?.getBoundingClientRect();
      // Something laid out has a box; a spacer standing for no rows is not laid out at all.
      const h = nr && (nr.width > 0 || nr.height > 0) && nr.top > r.top ? nr.top - r.top : r.height + gap;
      if (Math.abs((sizes.get(k) ?? -1) - h) > 0.5) {
        sizes.set(k, h);
        changed = true;
      }
      // A row caught far shorter than a row can be (collapsing, half laid out) never becomes the guess for them all.
      if (h >= Math.max(16, props.rowHeight * 0.5) && (!guess || h < guess - 0.5)) (guess = h), (changed = true);
    }
    return changed;
  };

  /** The row of this list that focus is in, if it is in one. */
  const focusedRow = (): HTMLElement | null => {
    let at = list ? document.activeElement : null;
    while (at && at.parentElement !== list) at = at.parentElement;
    return at as HTMLElement | null;
  };
  /** A row's top on screen where it is laid out, whatever move is still playing on it. */
  const laidTop = (li: HTMLElement) => li.getBoundingClientRect().top - translateYOf(getComputedStyle(li).transform);

  // The row read at the view's top: which it is, its place in the list, and how far below the list's top it is. A row
  // holding focus in view is the one read, wherever in the view it is; a list drawn whole keeps no other.
  let anchor: { key: string; index: number; offset: number; scrollTop: number } | null = null;
  const pick = (view: { top: number; bottom: number }) => {
    anchor = null;
    if (!list || !scroller) return;
    const lr = list.getBoundingClientRect();
    const focus = focusedRow();
    for (const li of [...(focus ? [focus] : []), ...(whole() ? [] : drawnRows())]) {
      const r = li.getBoundingClientRect();
      if (r.height <= 0 || r.bottom <= view.top || r.top >= view.bottom) continue;
      const k = keyOf(li);
      const i = k === undefined ? undefined : index().get(k);
      if (k === undefined || i === undefined) continue;
      anchor = { key: k, index: i, offset: laidTop(li) - lr.top, scrollTop: scroller.scrollTop };
      return;
    }
  };
  // The rows above it changed height (drawn, read, measured, rewrapped): the view is scrolled by as much, so the row
  // read stays where it is on screen. Only what moved inside the list counts: what grows above the list, or the
  // reader's own scroll, is left as it is.
  const peekedAt = () => !!list?.closest(".app[data-swb-peek] > .col");
  // `sameTurn`: the anchor was picked in this same turn, so the reader cannot have scrolled since. A scroll other than the
  // one it was picked at is then the browser's, cut to a list that got shorter: counted from where it was, never twice.
  const hold = (sameTurn = false) => {
    const a = anchor;
    if (!a || !list || !scroller) return;
    const li = drawnRows().find((x) => keyOf(x) === a.key);
    const lr = list.getBoundingClientRect();
    const now = li ? { index: index().get(a.key) ?? -1, offset: li.getBoundingClientRect().top - lr.top } : null;
    const from = sameTurn && now?.index === a.index ? a.scrollTop : scroller.scrollTop;
    const to = from + anchorShift(a, now);
    // Peeked at under a swipe back, the column is being put back where it was left (`sidebarScroll.ts`), which is not
    // where the last frame before it was hidden read from: that place alone says where it stands.
    if (Math.abs(to - scroller.scrollTop) >= 0.5 && !peekedAt()) scroller.scrollTop = to;
    // Made up for once: where the row is now is where it is held from, so the next look never makes up for it again.
    if (now) Object.assign(a, { index: now.index, offset: now.offset, scrollTop: scroller.scrollTop });
  };

  // Rows close the gap a settled one left, and open one for a row put back with Undo (Wave N9b): played once the
  // heights below are recorded from true layout (`record`), in the same frame.
  const reflow = createReflow(() => list);
  let keysReflowed: string[] | null = null;
  const reflowNow = () => {
    keysReflowed = props.keys;
    const rows: { key: string; el: HTMLElement }[] = [];
    for (const li of drawnRows()) {
      if (li.hasAttribute("data-pending")) continue;
      const key = keyOf(li);
      if (key !== undefined) rows.push({ key, el: li });
    }
    reflow.commit(rows, props.keys);
  };
  let reflowFrame = 0;

  let frame = 0;
  const measure = () => {
    frame = 0;
    if (!list || whole()) {
      // A list drawn whole measures nothing of its own: its rows move only when its keys changed (a scroll never). While
      // it holds focus, the focused row is kept in place as rows above it change height (renamed, read, rewrapped).
      const focus = list?.getBoundingClientRect().height ? focusedRow() : null;
      if (!focus || anchor?.key !== keyOf(focus)) anchor = null;
      if (!list || (!focus && keysReflowed === props.keys)) return;
      reflow.sample();
      if (focus) {
        if (stale) resolve();
        hold();
        pick(viewOf());
      }
      reflowNow();
      return;
    }
    // Rows still moving are put where they are laid out first: what `record` and `hold` read below is true layout. This
    // may well run again while they move (a scroll, the list's `ResizeObserver`): a move whose row still settles in the
    // same place then goes on, never played twice.
    reflow.sample();
    if (stale) resolve();
    const n = props.keys.length;
    const lr = list.getBoundingClientRect();
    // Hidden (not laid out), the first rows; scrolled out of view, the edge nearest it.
    const hidden = lr.height === 0 && lr.top === 0;
    // Taken out of the page after it was laid out (a phone's drawer while a screen is open): the window it had stays
    // drawn, its rows and their watches kept, so it comes back where it was with no blank frame. A list that shrank
    // meanwhile is cut to its length by `drawn`.
    if (hidden && range().end > 0) return;
    if (hidden) {
      const next = windowOf({ count: n, rowHeight: est(), margin: margin(), first: Math.min(n, 40), listTop: 0, viewTop: 0, viewHeight: 0 });
      const cur = range();
      if (next.start !== cur.start || next.end !== cur.end) setRange(next);
      return;
    }
    let stale2 = false;
    // Another width: names wrap otherwise, so every height is measured again (the rows in view hold still). None at all
    // (its column between hidden and laid out) is no width to measure at: the heights known stand.
    if (list.clientWidth > 0 && list.clientWidth !== width) {
      if (width) {
        sizes.clear();
        guess = 0;
        stale2 = true;
      }
      width = list.clientWidth;
    }
    // Keys gone from the list: their heights forgotten.
    if (keysSeen !== props.keys) {
      keysSeen = props.keys;
      const at = index();
      for (const k of sizes.keys()) if (!at.has(k)) sizes.delete(k);
    }
    // Whatever moved the rows above the one read since the last frame (a row read in, a name rewrapped) is made up for
    // first; then rows are measured and the window moved, until it holds still, the row read kept in place each time,
    // all before the frame is drawn.
    hold();
    for (let pass = 0; pass < 4; pass++) {
      const grew = record() || stale2;
      stale2 = false;
      if (grew) setVersion((v) => v + 1);
      const view = viewOf();
      // The row read is picked before the window moves: the rows drawn next are those around it at the heights known now.
      pick(view);
      const off = offsetsOf(props.keys, sizes, est());
      const top = list.getBoundingClientRect().top;
      const held = anchor && !peekedAt() ? { index: anchor.index, top: top + anchor.offset } : null;
      const listTop = listTopBy(off, held, { listTop: top, scrollTop: scroller?.scrollTop ?? 0 });
      const next = windowAt({ offsets: off, margin: margin(), first: Math.min(n, 40), listTop, viewTop: view.top, viewHeight: Math.max(1, view.bottom - view.top) });
      const cur = range();
      const moved = next.start !== cur.start || next.end !== cur.end;
      if (moved) setRange(next);
      if (!grew && !moved) break;
      flush();
      hold(true);
    }
    pick(viewOf());
    reflowNow();
  };
  const soon = () => {
    if (!frame) frame = requestAnimationFrame(measure);
  };
  const changed = () => {
    stale = true;
    soon();
  };

  /** The places kept drawn wherever they are: the pinned row and the one holding focus. */
  const pinned = createMemo(() => {
    const at = index();
    const out: number[] = [];
    for (const k of [props.pin, focused()]) {
      const i = k ? at.get(k) : undefined;
      if (i !== undefined && !out.includes(i)) out.push(i);
    }
    return out.sort((x, y) => x - y);
  });

  /** The keys drawn, in order, with the places the spacer before each stands for, and after the last. */
  const drawn = createMemo(() => {
    const ks = props.keys;
    if (whole()) return { keys: ks, gaps: null as Map<string, [number, number]> | null, tail: [ks.length, ks.length] as [number, number] };
    const n = ks.length;
    const { start, end } = range();
    const s = Math.min(start, n);
    const e = Math.max(s, Math.min(end === 0 ? Math.min(n, 40) : end, n));
    const places: number[] = [];
    for (const p of pinned()) if (p < s) places.push(p);
    for (let i = s; i < e; i++) places.push(i);
    for (const p of pinned()) if (p >= e) places.push(p);
    const keys: string[] = [];
    const gaps = new Map<string, [number, number]>();
    let next = 0;
    for (const p of places) {
      const k = ks[p];
      if (k === undefined) continue;
      keys.push(k);
      if (p > next) gaps.set(k, [next, p]);
      next = p + 1;
    }
    return { keys, gaps, tail: [Math.min(next, n), n] as [number, number] };
  });
  const shown: Accessor<string[]> = () => drawn().keys;
  const gapBefore = (key: string): [number, number] => drawn().gaps?.get(key) ?? [0, 0];

  createEffect(
    () => shown(),
    (ks) => {
      props.onShown?.(ks);
    },
  );
  // Grown past (or shrunk under) a window, or changed at all: what is in view is looked at again.
  createEffect(
    () => props.keys.length,
    () => changed(),
  );
  // The focused row as it stood before the keys changed, and the keys the page was last drawn with. Read as the change is
  // worked out, which is before any of it is put in the page; made up for once all of it is, in that same turn: no frame
  // is drawn in between, and nobody scrolls (where the change waits for something, a scroll meanwhile reads it again:
  // `onScroll`). Measured down the scroller, not the list: a thread leaving the list above for this one moves the focused
  // row by what both did, often nothing.
  let before: FocusSeen | null = null;
  // When a row here was last moved with the keyboard: where that takes it, the person means to go too.
  let steppedAt = -Infinity;
  const onKeyDown = (e: KeyboardEvent) => {
    if (e.altKey && (e.key === "ArrowUp" || e.key === "ArrowDown")) steppedAt = performance.now();
  };
  let keysDrawn: string[] = [];
  const placeOf = (li: HTMLElement, s: Element) => laidTop(li) - (s === document.scrollingElement ? 0 : s.getBoundingClientRect().top) + s.scrollTop;
  const seeFocus = () => {
    before = null;
    const li = focusedRow();
    const key = li ? keysDrawn[Number(li.getAttribute("aria-posinset") ?? 0) - 1] : undefined;
    if (!li || key === undefined) return;
    if (stale) resolve();
    if (!scroller) return;
    const top = laidTop(li);
    const height = li.getBoundingClientRect().height;
    // Not laid out (a phone's drawer while a screen is open), neither it nor its scroller says where it stands.
    if (height <= 0) return;
    const view = viewOf();
    before = { key, keys: keysDrawn, offset: placeOf(li, scroller), scrollTop: scroller.scrollTop, inView: top + height > view.top && top < view.bottom };
    // A scroll from here on is this one: rows it holds still on screen are not then moved as if they had been pushed.
    if (before.inView && before.scrollTop > 0) reflow.markDirty();
  };
  const holdFocus = () => {
    const was = before;
    before = null;
    if (!was || !list || !scroller || peekedAt()) return;
    const li = drawnRows().find((x) => keyOf(x) === was.key);
    // Counted from where the scroll was, whatever the browser made of it since: cut to the end of a list that got shorter,
    // or, its focused row put elsewhere in the page (`moveBefore`) and out of sight there, scrolled to that row (Chrome).
    // Only a row the person moved with the keyboard is followed so: up, or down from the very top, where nothing is held.
    const followed = () => movedItself(was.key, was.keys, props.keys) || (was.scrollTop <= 0 && swappedDown(was.key, was.keys, props.keys));
    if (li && li.getBoundingClientRect().height > 0 && !(performance.now() - steppedAt < STEP_FOR_MS && followed())) {
      const to = was.scrollTop + focusAnchorShift(was, { keys: props.keys, offset: placeOf(li, scroller) });
      if (Math.abs(to - scroller.scrollTop) >= 0.5) scroller.scrollTop = to;
    }
    // Held from here: the measure to come makes up only for what moves after this.
    if (was.inView) pick(viewOf());
  };

  // Rows reordered in place (no row gone or come): nothing moves, but where each stands is seen again, so the next
  // settle moves rows from where they are now. A measure in the same frame does it already.
  createEffect(
    () => {
      const ks = props.keys;
      untrack(seeFocus);
      return ks;
    },
    (ks) => {
      holdFocus();
      keysDrawn = ks;
      if (reflowFrame || typeof requestAnimationFrame !== "function") return;
      reflowFrame = requestAnimationFrame(() => {
        reflowFrame = 0;
        if (!list || frame || keysReflowed === props.keys) return;
        reflow.sample();
        reflowNow();
      });
    },
  );

  // The row holding focus: found by its place in the list, kept drawn until focus leaves the list.
  const onFocusIn = (e: FocusEvent) => {
    let row = e.target as Element | null;
    while (row && row.parentElement !== list) row = row.parentElement;
    const key = row ? keyOf(row) : undefined;
    if (key !== undefined && key !== focused()) setFocused(key);
    // Held in place from now on: where it stands is seen once the browser has brought it into view.
    soon();
  };
  const onFocusOut = () => {
    // After the move: focus going to another row comes in again; the window losing focus keeps it where it was.
    queueMicrotask(() => {
      if (!list || !list.contains(document.activeElement)) setFocused(null);
    });
  };

  const onScroll = () => {
    if (before) seeFocus();
    soon();
  };

  const later: Array<() => void> = [];
  const attach = (el: HTMLElement) => {
    list = el;
    el.addEventListener("focusin", onFocusIn);
    el.addEventListener("focusout", onFocusOut);
    el.addEventListener("keydown", onKeyDown, { capture: true });
    // Scrolls do not bubble; caught on the way down, any scroller's (the page's too) is heard.
    document.addEventListener("scroll", onScroll, { capture: true, passive: true });
    window.addEventListener("resize", changed);
    ro = typeof ResizeObserver !== "undefined" ? new ResizeObserver(changed) : null;
    later.push(() => {
      if (reflowFrame) cancelAnimationFrame(reflowFrame);
      reflowFrame = 0;
      reflow.dispose();
      el.removeEventListener("focusin", onFocusIn);
      el.removeEventListener("focusout", onFocusOut);
      el.removeEventListener("keydown", onKeyDown, { capture: true });
      document.removeEventListener("scroll", onScroll, { capture: true });
      window.removeEventListener("resize", changed);
      ro?.disconnect();
      ro = null;
    });
    // Once in the page: until then it has no ancestors to scroll it.
    queueMicrotask(() => {
      // Its gap known from the start, so the first spacers (guessed) count it as the rows measured later will.
      if (el.isConnected) gap = parseFloat(getComputedStyle(el).rowGap) || 0;
      ro?.observe(el);
      changed();
    });
  };
  onCleanup(() => {
    if (frame) cancelAnimationFrame(frame);
    for (const fn of later.splice(0)) fn();
  });

  // A spacer stays in the page with its row, hidden while it stands for no rows: were it put in and taken out,
  // the list's diff would move the row after it (Solid moves nodes with `moveBefore`), and a moved row that holds
  // focus is scrolled back into view by the browser. It is as tall as the rows it stands for, less the gap after it.
  const spacer = (places: Accessor<[number, number]>) => {
    const rows = () => places()[1] - places()[0];
    return (
      <li
        data-spacer
        data-gap={rows() > 0 ? undefined : "0"}
        aria-hidden="true"
        style={{ display: rows() > 0 ? "block" : "none", height: `${rows() > 0 ? spanOf(offsets(), places()[0], places()[1], gap) : 0}px`, "list-style": "none", padding: "0", margin: "0", border: "0" }}
      />
    );
  };
  const size = () => props.keys.length;
  const body = () => (
    <>
      <For each={shown()}>
        {(key) => {
          const at: RowAt = {
            pos: () => (index().get(key) ?? 0) + 1,
            size,
            height: () => {
              version();
              return Math.max(0, (sizes.get(key) ?? est()) - gap);
            },
          };
          return (
            <>
              {whole() ? null : spacer(() => gapBefore(key))}
              {props.children(key, at)}
            </>
          );
        }}
      </For>
      {whole() ? null : spacer(() => drawn().tail)}
    </>
  );
  // No scroll anchoring by the browser on its rows: the spacers keep the list's height and the list keeps the row read
  // in place itself (`hold`); the browser would otherwise hold a focused row (kept drawn far from the window) where it
  // was, pulling the scroll back to it.
  const style = { "overflow-anchor": "none" } as const;
  return props.tag === "ol" ? (
    <ol ref={attach} class={props.class} id={props.id} style={style}>
      {body()}
    </ol>
  ) : (
    <ul ref={attach} class={props.class} id={props.id} style={style}>
      {body()}
    </ul>
  );
}
