// A long thread draws only the turns near what is on screen. Each turn's
// height is measured once drawn (until then it is guessed); the turns above
// and below are a padding and a spacer of their summed heights. A thread
// read at its end stays at its end; one scrolled up keeps the turn at its
// top where it was when heights above it change: turns drawn in place of the
// spacer above, turns measured, a turn above redrawn taller (its code
// highlighted, a picture loaded), the pane made narrower or wider. All of it
// is made up for before the frame is drawn, so the reader never sees it move.
//
// Scrolled up with turns above the range (the spacer drawn), what moved above
// the turn read is taken up by the spacer (`bias`), not by writing the scroll:
// a fling under way (a phone's momentum, a trackpad's coast) runs on untouched,
// as a write to the scroll mid-fling is what a WebKit phone draws as the screen
// yanked back or snapped on, the scrollbar with it. What the spacer took up is
// given back (one write, the screen still) once the scroll rests, or as the
// first turn is drawn: the top of the thread never sits under a blank.
//
// Older history not read in yet is made room for in the same spacer
// (`reserve`): read in while turns are still above the range, what it adds
// above the turn read is taken up there too, so a fling across the window's
// top runs on untouched as well.

import { createEffect, createMemo, createSignal, flush, onCleanup } from "solid-js";
import type { Accessor } from "solid-js";
import { AHEAD_MIN, AHEAD_VIEWS } from "./autoMore";
import { metrics, onMetrics } from "../appearance/metrics";

export interface Span {
  start: number;
  end: number;
  /** The summed heights above `start` and from `end` on. */
  above: number;
  below: number;
  /**
   * How tall the spacer above is drawn (0 with `start` at 0): the turns above, what is drawn above the first turn
   * (Show earlier, an ask: `head`), less what the first turn drawn has before it after the spacer (the gap and its own
   * margin, read once drawn there). Turn `start` is then where it is with every turn above drawn.
   */
  spacer: number;
}

/** What one turn adds to the list in board 9a: the grid's 12 gap and a turn's 8 margin. */
export const BETWEEN = 20;
/** The same at the member's density. */
const between = (): number => metrics().gap;

/** How many turns from the top of the list, or of the screen, are kept to find where they went. */
const HEADS = 4;

/** How many times a frame's look measures, moves the range and puts the screen back before it gives the rest a frame. */
const PASSES = 4;

/** How long a turn just drawn may still be drawn again (its words made markdown, its code highlighted, its files read in). */
const FRESH_MS = 1500;

/** Less than this is no move: the scroll is not written, so a smooth scroll or a fling under way is never cut short. */
const STILL = 0.5;

/**
 * How much further than the turns drawn on its way in a turn has to be off screen before it is let go of (px, beyond
 * the overscan; more with a tall head above the first turn). Turns are drawn as they come near and let go of only well
 * past that: a range moved by a few pixels one way is never moved back by them the other way.
 */
const HYST = 240;

/**
 * Drawn beyond the screen on each side, unless the caller says otherwise (px): at least `OVERSCAN`, and more on a taller
 * screen (`OVERSCAN_VIEWS` of it), so a fling is drawn and painted ahead of the screen rather than as it comes on. Turns
 * are let go of past half as much again (`HYST` at least).
 */
const OVERSCAN = 900;
const OVERSCAN_VIEWS = 1.25;

/** The screen's height before the pane is laid out (px), and the least it is taken to be. */
const VIEW = 800;
const MIN_VIEW = 200;

/** A thread opened at its end learns the guess for turns not yet measured from this many measured, once. */
const LEARN = 4;
const LEARN_MIN = 36;
const LEARN_MAX = 720;

/**
 * The turns' own estimates (`estimateItem`) are scaled by how tall the turns measured so far came out against them, and
 * then taken this much taller: a spacer that errs tall is only ever given back, one that errs short runs out before the
 * first turn and the scroll is written mid-fling. Learned only while following the end or as the spacer is given back
 * by a write (the scroll is written then anyway; folded at rest into the room made for older history, with no write,
 * it is not), from this many first measurements at least.
 */
const TALL = 1.04;
const SCALE_MIN = 0.6;
const SCALE_MAX = 4;
const SCALE_FROM = 3;

/**
 * The room made above the turns for older history not read in yet (px): as tall as the turns held by the share the
 * older history is of them (`older`, counted as `RESERVE_SHARE` at most), and this much taller again, as a spacer that
 * errs tall is only ever given back; never more than `RESERVE_MAX`. Bounded by the window, not by all the history: the
 * scrollbar's thumb stays a usable size (a sixth of the page's at the least). A fling's way up to a window's top runs on
 * with no rest to make more room, so the share is what a long thread's run of pages there takes: at twice the window,
 * a 600-entry thread flung on to its top ran out of room and was written mid-fling; at four times it never is.
 */
const RESERVE_MAX = 80_000;
const RESERVE_SHARE = 4;
const RESERVE_TALL = 1.25;

/** How long the scroll is still (no scroll seen, no hand on it) before what the spacer took up is given back (ms). */
const IDLE_MS = 180;

/**
 * The width the turns' estimates are asked at, in steps this wide (px): a pane dragged wider or narrower a pixel at a
 * time (a split pane, iPad Stage Manager) asks them again only once it crossed a step, never every frame. No width
 * (not laid out yet) stays none.
 */
const EST_STEP = 16;
export const estimateWidth = (w: number) => (w > 0 ? Math.max(EST_STEP, Math.round(w / EST_STEP) * EST_STEP) : 0);

/** How many frames in a row a look may go on into the next one before it waits for something new to look at. */
const FRAMES = 8;

/** How many ranges the list moved through on its own (no scroll of the reader's in between) are kept to see a cycle. */
const TRAIL = 8;

const same = (a: Span, b: Span) => a.start === b.start && a.end === b.end && a.above === b.above && a.below === b.below && a.spacer === b.spacer;

export function useVirtual<T>(o: {
  items: Accessor<T[]>;
  key: (item: T) => string;
  scroller: () => HTMLElement | undefined;
  /** Held at its end (the reader has not scrolled up). */
  atEnd: () => boolean;
  /** Held at its end and the list may put it there itself: not while the reader's hand is on it. `atEnd` unless said. */
  follow?: () => boolean;
  /**
   * A live reply is streaming: it may update the same turn several times before the next frame. Scrolled up, such an
   * update (the same turns drawn, nothing read in above) is measured once the frame comes, not once a piece.
   */
  streaming?: () => boolean;
  /** The stored piece before the first one held: it drops as older pieces are read in above. */
  after?: Accessor<number>;
  /**
   * Told each time the list scrolled the thread itself (to keep the turn read in place), with where it put it; and, when
   * it read them for the write (put at the end), how tall the turns and the pane were. Held at the end with nothing to
   * write (already there), it is told all the same, `(scrollTop, height, view)` with no scroll written, so the follow
   * re-baselines where the end stands now (a turn shorter since its last scroll is read as that, never the reader).
   */
  onAdjust?: (top: number, height?: number, view?: number) => void;
  /**
   * Told how tall the turns were each time the list read it (`scrollHeight`), never read for it: a layout the list forced
   * while a turn was shorter for a moment (folded, redrawn, about to grow back) clamped the scroll then, and the caller
   * keeps the lowest it was told to know that clamp for what it is, never the reader scrolling up.
   */
  onMeasure?: (height: number) => void;
  estimate?: number;
  /**
   * The height of one turn not measured yet, from what it holds and how wide the pane is (px): read for nothing on the
   * page, asked once a turn a width. Unsaid: one guess for every turn (`estimate`, or learned).
   */
  estimateItem?: (item: T, width: number) => number;
  overscan?: number;
  /** The reader's hand is on it (a finger down, a button held): what the spacer took up is not given back meanwhile. */
  hand?: () => boolean;
  /** How long the scroll is still before what the spacer took up is given back (ms; `IDLE_MS` unless said). */
  idleMs?: number;
  /**
   * How much older history there is still to read in above the first turn, as a share of what is held (older pieces over
   * the pieces held: 0, none). Room is made for it in the spacer above (`reserve`), so older turns read in while turns
   * are above the range are taken up there, never by writing the scroll. Unsaid: none.
   */
  older?: () => number;
}): {
  span: Accessor<Span>;
  scrolled(): void;
  measure(): void;
  resized(): void;
  capture(): void;
  /**
   * Give back what the spacer took up now, the scroll known to be at rest (no hand on it). Not `scrollend`: a browser
   * ends a scroll at every notch of a wheel, mid-way through a quick run of them; the list waits `idleMs` with no scroll.
   */
  rested(): void;
  guessed(): number;
  /** What the spacer above holds beyond the turns it stands for (px; 0 once given back). */
  bias(): number;
  /** The room made in the spacer above for older history not read in yet (px). */
  reserve(): number;
} {
  // The height of a turn not measured yet. A thread opened at its end, with no guess said, learns it once from the first
  // turns measured there (`record`): short turns (a run of quick messages) are then drawn for the screen in one pass or
  // two, not four passes of too few. Only then, held at the end: scrolled up, the heights above the screen never change
  // with no turn measured, so the turn read never moves for it.
  let guess = o.estimate ?? 180;
  let learned = o.estimate !== undefined;
  // Drawn beyond a screen `height` tall, and how much further a turn is off it before it is let go of.
  const overFor = (height: number) => o.overscan ?? Math.max(OVERSCAN, Math.round(height * OVERSCAN_VIEWS));
  const hystFor = (height: number) => (o.overscan === undefined ? Math.max(HYST, Math.round(overFor(height) / 2)) : HYST);
  // Following the end, turns are drawn a screen further up again (and kept that far once let go of): the end let go of
  // by a fling, the first turns drawn above are a screen and more from the end. Drawn closer, a turn shorter than its
  // estimate (they err tall) takes more off the page than the screen is from its end, the end clamps the scroll, and
  // only a write puts the turn read back: mid-fling, on the frame the end is let go of. Never less than `OVERSCAN`: a
  // short pane (a phone on its side, a keyboard up) is no less far off one turn's estimate than a tall one.
  const slackFor = (height: number) => (o.overscan === undefined ? Math.max(height, OVERSCAN) : 0);
  const sizes = new Map<string, number>();
  const [version, setVersion] = createSignal(0, { ownedWrite: true });
  const first0 = o.scroller();
  const [view, setView] = createSignal({ top: 0, height: Math.max(MIN_VIEW, first0?.clientHeight || VIEW) }, { ownedWrite: true });
  // How wide the turns are laid out, as the last look read it (before any, as the pane was when the list was made).
  let width = 0;
  let width0 = o.estimateItem ? first0?.clientWidth || 0 : 0;
  // The member's sizes the turns were measured at (`metrics`): another text size wraps and stands every turn otherwise.
  let drawnAt = metrics().revision;
  // Each turn's height as said by `estimateItem`, for the width it was asked at: asked again only at another width.
  let estimates = new WeakMap<object, number>();
  const estimated = (item: T) => {
    const est = o.estimateItem!;
    const w = estimateWidth(width || width0);
    if (typeof item !== "object" || item === null) return est(item, w);
    const known = estimates.get(item);
    if (known !== undefined) return known;
    const h = Math.max(1, est(item, w));
    estimates.set(item, h);
    return h;
  };
  // How the estimates are scaled (`TALL`), and the first measurements against the estimates they replaced.
  let scale = 1;
  let measured = { actual: 0, estimated: 0, n: 0 };
  const size = (item: T) => sizes.get(o.key(item)) ?? (o.estimateItem ? estimated(item) * scale : guess);
  // The scale from what was measured, if it moved: the spacer stands for the turns above taken that much taller or
  // shorter, so only where the scroll is written anyway.
  const relearn = () => {
    if (!o.estimateItem || measured.n < SCALE_FROM || measured.estimated <= 0) return false;
    const next = Math.max(SCALE_MIN, Math.min(SCALE_MAX, (measured.actual / measured.estimated) * TALL));
    if (Math.abs(next - scale) <= scale * 0.02) return false;
    scale = next;
    return true;
  };
  // What the spacer above is drawn taller (or shorter) than the turns it stands for: what moved above the turn read,
  // taken up there rather than by writing the scroll (`restore`). Given back (`rebalance`) once the scroll rests, and
  // nothing once the first turn is drawn (no spacer).
  let bias = 0;
  // The room the spacer above makes for older history not read in yet (`older`), as drawn: set only where the scroll is
  // written anyway (following the end, given back at rest), and none with the first turn drawn. Older turns read in
  // while turns are above the range take it up (`bias` goes down by as much); what is left is given back at rest.
  let reserve = 0;
  // The summed heights of the turns, as the range was last found from them.
  let total = 0;
  const reserveFor = () => {
    const share = o.older?.() ?? 0;
    return share > 0 && total > 0 ? Math.min(RESERVE_MAX, Math.round(total * Math.min(share, RESERVE_SHARE) * RESERVE_TALL)) : 0;
  };
  // The room wanted now: none with the first turn drawn (no spacer to make it in). Scrolled up near the window's top,
  // where older pieces are asked for already (autoMore.ts `AHEAD_VIEWS`), none is made where there is none: made as the
  // first turn is let go of and taken away as it is drawn again, it would write the scroll each time. Following the end
  // it is made whatever the window's length (a short one is the first to be read on from).
  const reserveWant = () => {
    const s = span();
    if (s.start === 0) return 0;
    if (reserve === 0 && !following() && s.above < Math.max(AHEAD_MIN, AHEAD_VIEWS * view().height)) return 0;
    return reserveFor();
  };
  // With no older history to make room for (all of it read in, or none), what room the spacer above holds is never
  // given back down to less than this near the window's top while turns are above the range (px): the turns there are
  // only estimated, and one drawn taller than its estimate near the window's top (its opening turns, unlike the rest)
  // is taken up by it, never by a write to the scroll mid-fling. What a look draws beyond the screen (`overFor`). None
  // while following the end, or with the first turn drawn.
  const spare = () => (following() || span().start === 0 ? 0 : overFor(view().height));
  // A turn above the range never measured: only its estimate's error can need the spare room.
  const unseen = () => o.items().slice(0, span().start).some((t) => !sizes.has(o.key(t)));
  // The room kept, none wanted (`reserveWant`), where the scroll is written anyway (at rest, or as what the spacer took up
  // runs out). None while there is older history still to read in: `reserveWant` said none because the window's top is
  // near, and room made here would have the next rest make all of it, to be taken away again at the first turn. With none
  // left to read in, what is left of it (`kept`), never less than none; and within a few screens of the window's top
  // (where older pieces would be asked for, autoMore.ts), never less than what is kept spare, made if it is not there, but
  // only while a turn above was never measured: measured, the turns there are as tall as they are said to be. What is kept
  // is given back once the first turn is drawn (no spacer is drawn then): the first turn is drawn as the screen comes
  // within a look's reach of it among the turns, never into a blank.
  const spareFor = (kept: number) => {
    if (reserveFor() > 0) return 0;
    const near = span().above < Math.max(AHEAD_MIN, AHEAD_VIEWS * view().height);
    return near && unseen() ? Math.max(kept, spare()) : Math.max(0, kept);
  };
  // The room made far from what is wanted now (half or twice as tall): made again at the next rest. None wanted, room
  // left is kept until the first turn is drawn (`spareFor`); only following the end is it given back, there and then.
  const reserveOff = () => {
    if (span().start === 0) return false;
    const want = reserveWant();
    return want === 0 ? following() && reserve !== 0 : reserve < want / 2 || reserve > want * 2;
  };
  // Something to give back at rest: what the spacer took up, or the room for older history out of true.
  const owed = () => bias !== 0 || reserveOff();
  // Held at the end and following it. Held there with the reader's hand on it (a finger resting, a thumb pressed, words
  // being selected) it does not follow: the screen is kept where it is and the turns around it drawn, as scrolled up.
  const following = () => o.atEnd() && (o.follow ?? o.atEnd)();

  // Older turns read in above move what was at the top of the screen down
  // by their heights: the range follows it until the screen is put back.
  // The first turns are kept with where they began: older pieces that join
  // the first turn (its start was not in the window) give it another key,
  // so the next one still there says how far the list moved.
  let shift = 0;
  let heads: Array<{ k: string; at: number }> = [];
  // Every turn's key and where it started, as the range was last found: for a front let go of past all of `heads`.
  let lastKeys: string[] = [];
  let lastOff = new Float64Array(1);
  // Where each turn starts, from the heights held now.
  const offsets = (items: T[]) => {
    const off = new Float64Array(items.length + 1);
    for (let i = 0; i < items.length; i++) off[i + 1] = off[i]! + size(items[i]!);
    return off;
  };
  // What is drawn above the first turn (Show earlier, an ask, the first turn's own margin after them), as last read with
  // the first turn drawn; and what each turn has before it drawn first after the spacer (the gap, its margin: a reply's
  // 8, a quiet row's none), read once it was. A spacer of the turns above plus the one, less the other, puts each turn
  // where it is with all of them drawn: drawing the first turn or letting it go moves nothing.
  let head = 0;
  const leads = new Map<string, number>();
  const lead = (item: T | undefined) => (item ? (leads.get(o.key(item)) ?? between()) : between());
  // A range by the turns it draws, not their places: turns read in above (every index moved) are no other range.
  const pair = (s: Span) => {
    const items = o.items();
    const a = items[s.start];
    const b = s.end > s.start ? items[s.end - 1] : undefined;
    return `${a ? o.key(a) : ""}:${b ? o.key(b) : ""}`;
  };
  // The first turn drawn and the one after the last, last time, by key: turns read in above or gone keep them.
  let held: { first: string; last: string } | null = null;
  // The first turn the look under way drew above the ones drawn as it began (`rangeOf`).
  let keep: string | null = null;
  // A cycle seen (the list moving the range back and forth on its own): until the reader scrolls, the range only grows.
  // Going round needs it to shrink and grow back, so this ends the cycle; turns that fold or are read in meanwhile are
  // still drawn as they come near, so the screen is never left on a spacer.
  let frozen = false;
  // The first index from which the turns start past `from`, and the first one past `to`.
  const startPast = (off: Float64Array, n: number, from: number) => {
    let i = 0;
    while (i < n - 1 && off[i + 1]! <= from) i++;
    return i;
  };
  const stopPast = (off: Float64Array, n: number, start: number, to: number) => {
    let i = start + 1;
    while (i < n && off[i]! < to) i++;
    return Math.min(i, n);
  };
  const spanOf = (items: T[], off: Float64Array, start: number, end: number): Span => {
    const n = off.length - 1;
    return { start, end, above: off[start]!, below: off[n]! - off[end]!, spacer: start > 0 ? Math.max(0, Math.round(head + reserve + off[start]! - lead(items[start]) + bias)) : 0 };
  };
  // The turns to draw for a screen at `top`, `height` tall (or held at the end). Turns coming near are drawn at once;
  // those drawn last time are let go of only once well past the overscan (`HYST`), and never while frozen.
  const rangeOf = (items: T[], off: Float64Array, top: number, height: number, end: boolean): Span => {
    const n = off.length - 1;
    if (n === 0) return { start: 0, end: 0, above: 0, below: 0, spacer: 0 };
    const total = off[n]!;
    let was: { start: number; end: number } | null = null;
    if (held && !end) {
      const a = items.findIndex((t) => o.key(t) === held!.first);
      const b = items.findIndex((t) => o.key(t) === held!.last);
      if (a >= 0 && b >= a) was = { start: a, end: b + 1 };
    }
    const over = overFor(height);
    const from = end ? total - height - over - slackFor(height) : top - over;
    const to = end ? total : top + height + over;
    let start = startPast(off, n, from);
    let stop = stopPast(off, n, start, to);
    if (was && frozen) {
      start = Math.min(start, was.start);
      stop = Math.max(stop, was.end);
    } else if (was) {
      const band = Math.max(hystFor(height), head + 200, slackFor(height));
      start = Math.min(start, Math.max(was.start, startPast(off, n, from - band)));
      stop = Math.max(stop, Math.min(was.end, stopPast(off, n, start, to + band)));
    }
    // A turn this look drew above the screen is never let go of in the same look: drawn taller than it was taken to be,
    // it moves where the screen is among the turns down by as much, and the next pass would let it go (and the one
    // after draw it again).
    if (!end && keep !== null) {
      const k = items.findIndex((t) => o.key(t) === keep);
      if (k >= 0 && k < start) start = k;
    }
    return spanOf(items, off, start, Math.max(stop, Math.min(start + 1, n)));
  };
  const span = createMemo<Span>(
    () => {
      version();
      const items = o.items();
      const off = offsets(items);
      const now = items[0] ? o.key(items[0]) : undefined;
      if (heads.length && now !== heads[0]!.k) {
        let found = false;
        for (const h of heads) {
          const was = items.findIndex((t) => o.key(t) === h.k);
          if (was < 0) continue;
          shift += off[was]! - h.at;
          found = true;
          break;
        }
        // None of them is left: the window's oldest turns were let go of, more than `HEADS` at once (the sync engine
        // cutting a view held at the live tail back in one step). Where the first turns now were before says how far.
        if (!found) {
          for (let i = 0; i < HEADS && i < items.length; i++) {
            const was = lastKeys.indexOf(o.key(items[i]!));
            if (was < 0) continue;
            shift += off[i]! - lastOff[was]!;
            break;
          }
        }
      }
      heads = items.slice(0, HEADS).map((t, i) => ({ k: o.key(t), at: off[i]! }));
      lastKeys = items.map((t) => o.key(t));
      lastOff = off;
      total = off[items.length]!;
      const end = following();
      if (end) frozen = false;
      const s = rangeOf(items, off, view().top + shift, view().height, end);
      held = s.end > s.start ? { first: o.key(items[s.start]!), last: o.key(items[s.end - 1]!) } : null;
      return s;
    },
    // The same range is no change: nothing is drawn again, and no look is asked for.
    { equals: same },
  );

  // The turn at the top of the screen, and the few after it, with where each
  // was in the list when last looked at; and, inside the turn across the top
  // of the screen, the element there (a paragraph, a card, a line of code),
  // as the browser's own scroll anchoring holds it. Whatever moves the one
  // held (turns drawn or measured above it, older pieces read in, the turn
  // across the top redrawn taller above the screen's top, a card in it
  // opened) moves the screen by as much, and then where it is now is where it
  // is held from: putting the screen back twice never moves it twice, and the
  // reader's own scroll in between is kept, as only how far it moved counts.
  // That element gone (its turn drawn again), the turns after it hold the
  // screen first: what was drawn again is above them. Older pieces that join
  // the turn at the top give it another key: the next turn still drawn holds
  // the screen instead; with none, the screen moves down by what was added
  // above, only when older pieces were read in (the window's `after`
  // dropped): turns that took other keys in place, such as another version of
  // an edited message, leave the screen where it is.
  let anchor: {
    turns: Array<{ k: string; at: number }>;
    inner: { node: Element; turn: HTMLElement; at: number } | null;
    top: number;
    height: number;
    after: number;
  } | null = null;
  const afterNow = () => o.after?.() ?? 0;
  const drawn = (el: HTMLElement) => el.querySelectorAll<HTMLElement>(":scope > [data-k]");
  const node = (el: HTMLElement, k: string) => el.querySelector<HTMLElement>(`:scope > [data-k="${CSS.escape(k)}"]`);
  // Where what scrolls is on screen: it never moves as the thread scrolls (only what is inside it does), so a look reads it
  // once (`line`), again only after it brought the page up to date (`flush`). Outside a look, read each time.
  let lineAt: number | null = null;
  const line = (el: HTMLElement) => {
    if (lineAt !== null) return lineAt;
    const t = el.getBoundingClientRect().top;
    if (looking) lineAt = t;
    return t;
  };
  // Where an element is in the thread: where its turn is laid out (`offsetTop`), and how far into the turn it is, read
  // as two boxes on screen at once. Never the scroll's own place beside a box's: on a WebKit phone a fling's scroll is
  // the compositor's, and the page's `scrollTop` can be a frame behind the boxes read with it.
  const place = (turn: HTMLElement, n: Element) => (n === turn ? turn.offsetTop : turn.offsetTop + (n.getBoundingClientRect().top - turn.getBoundingClientRect().top));
  // Something that moves on its own (a running row's orbiting dot, anything transformed or animated): its place on
  // screen changes with no turn moving, so it is never what the screen is held by.
  // Asked once an element in a look (its passes ask again of the same ones): a computed style read in a loop is a
  // restyle each time anything was drawn in between.
  let still: WeakMap<Element, boolean> | null = null;
  const moving = (c: Element) => {
    if (typeof getComputedStyle !== "function") return false;
    const known = still?.get(c);
    if (known !== undefined) return known;
    const st = getComputedStyle(c);
    // Out of the flow too (a diff's sticky header, anything fixed or placed): it stays on screen as the thread scrolls.
    const m =
      st.position === "sticky" ||
      st.position === "fixed" ||
      st.position === "absolute" ||
      (!!st.transform && st.transform !== "none") ||
      (!!st.animationName && st.animationName !== "none");
    still?.set(c, m);
    return m;
  };
  // The element at the top of the screen inside turn `a`: the first one not wholly above it, as deep as it goes, past
  // anything that moves on its own (the one beside it, or the box it is in, holds instead). A turn that starts at the
  // top of the screen or below it has nothing across the top: none, and the turn itself holds it (`restore`), with no
  // box in it looked at.
  const within = (el: HTMLElement, a: HTMLElement, top: number): { node: Element; turn: HTMLElement; at: number } | null => {
    if (typeof a.getBoundingClientRect !== "function" || a.offsetTop >= top) return null;
    const edge = line(el);
    let n: Element = a;
    for (let depth = 0; depth < 12; depth++) {
      let next: Element | null = null;
      for (const c of n.children) {
        const r = c.getBoundingClientRect();
        if (r.height <= 0 || r.bottom <= edge || moving(c)) continue;
        next = c;
        break;
      }
      if (!next) break;
      n = next;
      if (n.getBoundingClientRect().top >= edge) break;
    }
    return { node: n, turn: a, at: place(a, n) };
  };
  // The first of the turns drawn (in order down the page) not wholly above `top`, or -1: found by halves, as a long
  // thread draws many.
  const firstBelow = (all: NodeListOf<HTMLElement>, top: number) => {
    let lo = 0;
    let hi = all.length;
    while (lo < hi) {
      const mid = (lo + hi) >>> 1;
      const a = all[mid]!;
      if (a.offsetTop + a.offsetHeight > top) hi = mid;
      else lo = mid + 1;
    }
    return lo < all.length ? lo : -1;
  };
  // How tall the turns are, read now, and told to the caller (`onMeasure`).
  const tall = (el: HTMLElement) => {
    const h = el.scrollHeight;
    o.onMeasure?.(h);
    return h;
  };
  // When each turn drawn now was first drawn.
  let seen = new Map<string, number>();
  // A turn across the top passed over as only just drawn (`hold`): once it is no longer, a look (at rest, it writes
  // nothing) holds the screen by it again. Otherwise the turn below would hold the screen until the next look, however
  // long after: a resize or rewrap then (a phone turned, a pane made narrower) moves the line read at the top by as
  // much as the turn across it grew or shrank.
  let fresh: ReturnType<typeof setTimeout> | undefined;
  const lookOnceSettled = (ms: number) => {
    clearTimeout(fresh);
    fresh = setTimeout(() => {
      fresh = undefined;
      if (!following()) soon();
    }, Math.max(0, ms) + 16);
  };
  // Holds the screen; gives back the turns drawn, read once, for the look to measure next without reading them again.
  const hold = (el: HTMLElement): NodeListOf<HTMLElement> => {
    const top = el.scrollTop;
    const now = performance.now();
    const was = seen;
    seen = new Map();
    const all = drawn(el);
    for (const a of all) seen.set(a.dataset.k!, was.get(a.dataset.k!) ?? now);
    // Following the end, nothing is held: the screen goes to the end whatever moved above (`restore`), so the turn at the
    // top and the element across it are not looked for (a walk through the turn's boxes, each one's place read, laid
    // out again for every piece streamed). Let go of, the first look holds the screen where the reader left it.
    if (following()) {
      anchor = null;
      return all;
    }
    let first = firstBelow(all, top);
    if (first < 0) {
      anchor = null;
      return all;
    }
    // A turn across the top of the screen that was only just drawn, after the one below it (read in above, or drawn
    // in place of the spacer as the reader scrolls up), may still grow as it is drawn again: the next turn, on screen
    // and there before it, holds the screen instead, so what is read below does not move.
    const s = all[first]!;
    const next = all[first + 1];
    if (typeof s.getBoundingClientRect === "function" && s.offsetTop < top && now - seen.get(s.dataset.k!)! < FRESH_MS && next && next.offsetTop < top + el.clientHeight && seen.get(s.dataset.k!)! > seen.get(next.dataset.k!)!) {
      first++;
      lookOnceSettled(seen.get(s.dataset.k!)! + FRESH_MS - now);
    }
    const turns: Array<{ k: string; at: number }> = [];
    for (let i = first; i < all.length && i < first + HEADS; i++) turns.push({ k: all[i]!.dataset.k!, at: all[i]!.offsetTop });
    anchor = { turns, inner: within(el, all[first]!, top), top, height: tall(el), after: afterNow() };
    return all;
  };
  // Where the list last put the scroll: a look starting anywhere else follows a scroll of the reader's (or the page's).
  let wrote = NaN;
  // Scrolls to `to`, only if it is a move at all; `height` and `view`, what the write was worked out from, if read for it.
  const go = (el: HTMLElement, to: number, height?: number, view?: number) => {
    if (!(Math.abs(to - el.scrollTop) > STILL)) return;
    el.scrollTop = to;
    wrote = el.scrollTop;
    o.onAdjust?.(el.scrollTop, height, view);
  };
  // Put back where the screen was before the page was brought up to date (`flush`), if that alone pulled it up. This
  // was WebKit laying a query-container pane out twice (the turns let go of gone, the ones drawn in their place not yet
  // sized, the scroll clamped to the shorter page and never put back); no thread pane, a phone's frame included, is a
  // query container on any surface now (design/app.css, itm_01MADGC702TKDTENNP4TVFYRE7). Kept as a guard that is
  // harmless when nothing was clamped: any layout pass or brief shrink during `flush` that clamps `scrollTop` would
  // leave the range found from a scroll that is no reader's, a turn higher each look, up to a blank screen. Never past
  // where the page now ends (it did get shorter), and nothing while following the end.
  const unclamp = (el: HTMLElement, before: number) => {
    if (following()) return;
    const h = tall(el);
    const v = el.clientHeight;
    const want = Math.min(before, Math.max(0, h - v));
    if (el.scrollTop < want - STILL) go(el, want, h, v);
  };
  // Where the screen is to move from: where it is, unless what was taken away below clamped it since it was held
  // (the end came up past it), which is no scroll of the reader's: then where it was held.
  const from = (el: HTMLElement, a: { top: number }) => {
    const now = el.scrollTop;
    return now < a.top - STILL && now >= tall(el) - el.clientHeight - 1 ? a.top : now;
  };
  // Where the scroll would go to put back what is held, or nothing to put back.
  const target = (el: HTMLElement, a: NonNullable<typeof anchor>): number | undefined => {
    const inner = a.inner;
    if (inner?.node.isConnected && el.contains(inner.node) && inner.turn.isConnected !== false) return from(el, a) + place(inner.turn, inner.node) - inner.at;
    // The element held is gone (its turn drawn again): the turns after it first. With no element held (no layout to
    // read one from), the turns in order.
    const order = inner ? [...a.turns.slice(1), a.turns[0]!] : a.turns;
    for (const t of order) {
      const n = node(el, t.k);
      if (n) return from(el, a) + n.offsetTop - t.at;
    }
    // None of them drawn, and the window's top moved: older pieces read in above (`after` dropped), or the oldest let go
    // of as the run keeps to its bound (`after` rose). Either way the screen moves by what the page grew or shrank above.
    if (o.after && afterNow() !== a.after) return Math.max(0, a.top + tall(el) - a.height);
    return undefined;
  };
  // The page brought up to date with what the list says now (the spacer's height), outside a look too: the list's own
  // watch of what it draws is not told (it would put back what this is putting back).
  const apply = () => {
    const el = o.scroller();
    const before = el && !following() && shown(el) ? el.scrollTop : NaN;
    setVersion((x) => x + 1);
    const was = looking;
    looking = true;
    try {
      flush();
    } finally {
      looking = was;
      if (!was) lineAt = null;
    }
    if (el && Number.isFinite(before) && shown(el)) unclamp(el, before);
  };
  // The spacer above as drawn, to set its height on the page itself inside an effect (where the page cannot be brought up
  // to date): the element just before the first turn drawn, if it is no turn and has a style to set.
  const spacerOf = (el: HTMLElement): HTMLElement | null => {
    const first = el.querySelector<HTMLElement>(":scope > [data-k]");
    const sp = first?.previousElementSibling as HTMLElement | null | undefined;
    return sp && !sp.dataset?.k && sp.style ? sp : null;
  };
  // How what moved above the turn read may be taken up by the spacer: `flush`, the page brought up to date with the
  // spacer's new height (a look, a resize watch); `dom`, its height set on the page directly (inside an effect, where the
  // page cannot be brought up to date: the list draws it the same once it is); `false`, not at all (what it took up is
  // being given back, by this write).
  type Absorb = "flush" | "dom" | false;
  const restore = (el: HTMLElement, absorb: Absorb) => {
    if (following()) {
      // The first turn drawn while following (the end range grew to the window's top: a keyboard put away, a taller
      // pane): no spacer, so nothing is held in it. Dropped here, with no write, not left to be dropped once let go of.
      if (span().start === 0) bias = reserve = 0;
      const h = tall(el);
      const v = el.clientHeight;
      const to = Math.max(0, h - v);
      // At the end already: nothing written, but the follow is told where it is and from what all the same, so a turn
      // shorter since its last scroll (told it as `onMeasure`) is read into where it stands now, with no scroll to do it.
      if (!(Math.abs(to - el.scrollTop) > STILL)) return o.onAdjust?.(el.scrollTop, h, v);
      return go(el, to, h, v);
    }
    // The first turn drawn: no spacer, and nothing held in it (what moved as it went is put back by the scroll).
    let dropped = false;
    if ((bias !== 0 || reserve !== 0) && span().start === 0) {
      bias = reserve = 0;
      dropped = true;
    }
    const a = anchor;
    let to = a ? target(el, a) : undefined;
    // Taken away with none of the turns held still drawn: the screen had come down in that room, far from them (a
    // scrollbar's track clicked, its thumb dragged fast, an indicator scrubbed). The window's top is put on screen:
    // never left for the end to clamp the scroll, the page that much shorter. Only with a turn held (`anchor`): none
    // held, the list was following the end, and the screen is left where it is.
    // Never as the window's oldest pieces are let go of (`after` rose, the run keeping to its bound): with `after` told,
    // `target` already answers then (by what the page grew or shrank), so this only guards a `target` that ever gives
    // nothing after `after` rose; the top of the thread is no place the reader went.
    if (to === undefined && dropped && a && !(o.after && afterNow() > a.after)) to = 0;
    if (to === undefined) return;
    const d = to - el.scrollTop;
    if (!(Math.abs(d) > STILL)) return;
    const s = span();
    // Turns above the range, and the spacer tall enough to take it: drawn that much shorter (or taller), what is below it
    // goes back where it was, and the scroll is left alone. Not where the end clamped the scroll (`from`): the page's
    // own move then is no move of what is above.
    if (absorb && a && s.start > 0 && s.spacer - d >= 0 && from(el, a) === el.scrollTop) {
      const sp = absorb === "dom" ? spacerOf(el) : null;
      const was = sp?.style.height;
      // Set on the page, the spacer is taken from its height there (the list's own may not be drawn yet), and the list
      // says the same height once it draws it.
      const want = sp ? Math.max(0, Math.round(sp.offsetHeight - d)) : 0;
      const by = sp ? want - s.spacer : -d;
      bias += by;
      if (absorb === "flush") apply();
      else {
        if (sp) sp.style.height = `${want}px`;
        setVersion((x) => x + 1);
      }
      const again = target(el, a);
      if (again === undefined) return arm();
      const left = again - el.scrollTop;
      // Less than a pixel left: the spacer is drawn in whole pixels and what moved need not be (a box inside a turn, on a
      // screen of 2 or 3 device pixels to one). Taken up all the same: a write for it mid-fling is the yank this avoids.
      if (!(Math.abs(left) >= 1)) return arm();
      // The spacer drawn otherwise than said (nothing of it taken up): as it was, and the scroll put back instead.
      if (Math.abs(left - d) <= STILL) {
        bias -= by;
        if (sp && was !== undefined) sp.style.height = was;
        setVersion((x) => x + 1);
      }
      to = again;
    } else if (absorb === "flush" && s.start > 0 && (bias !== 0 || reserveOff())) {
      // Not enough spacer to take it up: what it held is given back with this write, and the room for older history
      // made as it is wanted now (or, none wanted, kept spare).
      const want = reserveWant();
      const kept = reserve + bias;
      bias = 0;
      reserve = want > 0 ? want : spareFor(kept);
      apply();
      to = (a && target(el, a)) ?? to;
    }
    go(el, to);
  };
  // What moved since the last look is made up for, then the screen is held from where it is now.
  const settle = (el: HTMLElement, absorb: Absorb = "flush") => {
    restore(el, absorb);
    return hold(el);
  };

  // Where the thread's content starts in what scrolls (its padding).
  const padTop = (el: HTMLElement) => {
    if (typeof getComputedStyle !== "function") return 0;
    const p = parseFloat(getComputedStyle(el).paddingTop);
    return Number.isFinite(p) ? p : 0;
  };
  // Each drawn turn's height is the distance to the next one's top, so the
  // gap and margins between turns are counted once. With the first turn
  // drawn, what is above it is read too; with the spacer above, what the
  // first turn drawn has before it after the spacer.
  const record = (el: HTMLElement, nodes: NodeListOf<HTMLElement> = drawn(el)) => {
    let changed = false;
    // Opened at its end with nothing measured yet: the guess is learned from what this measures (`guess`).
    const learn = !learned && sizes.size === 0 && nodes.length > 0 && following();
    let sum = 0;
    const s = span();
    const first = nodes[0];
    const items = o.items();
    let byKey: Map<string, T> | undefined;
    if (first && items[s.start] && first.dataset.k === o.key(items[s.start]!)) {
      if (s.start === 0) {
        const h = first.offsetTop - padTop(el);
        if (Math.abs(h - head) > STILL) {
          head = h;
          changed = true;
        }
      } else {
        const sp = first.previousElementSibling as HTMLElement | null | undefined;
        const read = sp && typeof sp.offsetTop === "number" ? first.offsetTop - sp.offsetTop - sp.offsetHeight : first.offsetTop - padTop(el) - s.spacer;
        // A gap and a margin, never more: a spacer drawn otherwise than said is not learned from look after look.
        const l = Math.max(-2 * BETWEEN, Math.min(4 * BETWEEN, read));
        const k = first.dataset.k!;
        if (Math.abs((leads.get(k) ?? between()) - l) > STILL) {
          leads.set(k, l);
          changed = true;
        }
      }
    }
    for (let i = 0; i < nodes.length; i++) {
      const a = nodes[i]!;
      const b = nodes[i + 1];
      const h = b ? b.offsetTop - a.offsetTop : a.offsetHeight + between();
      const k = a.dataset.k!;
      sum += h;
      const had = sizes.get(k);
      // Its first measurement against its estimate (not the last turn drawn: its height is only its box's).
      if (had === undefined && o.estimateItem && b) {
        byKey ??= new Map(items.map((t) => [o.key(t), t] as const));
        const item = byKey.get(k);
        if (item !== undefined) {
          measured.actual += h;
          measured.estimated += estimated(item);
          measured.n++;
        }
      }
      // Measured for the first time: kept whatever it is (a turn's own estimate is not the one guess), and a change unless
      // it is as tall as the one guess was.
      if (had === undefined ? o.estimateItem !== undefined || Math.abs(guess - h) > STILL : Math.abs(had - h) > STILL) changed = true;
      if (had === undefined || Math.abs(had - h) > STILL) sizes.set(k, h);
    }
    // Following the end, the scroll is written each look: the estimates' scale is learned there.
    if (following() && relearn()) changed = true;
    if (learn) {
      learned = true;
      if (nodes.length >= LEARN) {
        const mean = Math.max(LEARN_MIN, Math.min(LEARN_MAX, sum / nodes.length));
        if (Math.abs(mean - guess) > STILL) {
          guess = mean;
          changed = true;
        }
      }
    }
    return changed;
  };

  // One look a frame, however often it is asked for: the screen put back
  // for what moved, the drawn turns measured, the range moved to where the
  // screen is now, and again, until it holds still, all before the frame is
  // drawn. It runs in an animation frame, never inside an effect, so it may
  // bring the page up to date itself (`flush`).
  let frame = 0;
  let looking = false;
  // Frames in a row a look went on into, and the ranges the list moved through since the reader last scrolled.
  let frames = 0;
  let trail: string[] = [];
  // The summed heights before turn `start`, as the list holds them now.
  const heightTo = (start: number) => {
    const items = o.items();
    let h = 0;
    for (let i = 0; i < start && i < items.length; i++) h += size(items[i]!);
    return h;
  };
  // A thread not laid out (its pane hidden) has nothing to hold or measure: the list leaves it alone until it is shown
  // again.
  const shown = (el: HTMLElement) => el.clientHeight > 0 && el.clientWidth > 0;
  // Where the screen's top is among the turns (0 at the first turn's top), as drawn now: the first turn drawn is where
  // the heights held put it (`spacer`), so what the spacer or the head is made up of never moves the range.
  const listTop = (el: HTMLElement, nodes: NodeListOf<HTMLElement> = drawn(el)) => {
    const s = span();
    const first = nodes[0];
    const items = o.items();
    if (first && items[s.start] && first.dataset.k === o.key(items[s.start]!)) return el.scrollTop - first.offsetTop + heightTo(s.start);
    // Not drawn as the list says yet: the turns laid out from the top, below a spacer taller by what it took up.
    return el.scrollTop - padTop(el) - head - (s.start > 0 ? bias + reserve : 0);
  };
  const look = () => {
    frame = 0;
    const el = o.scroller();
    if (!el || !shown(el)) return;
    looking = true;
    still = new WeakMap();
    try {
      // Scrolled by the reader (or the page) since the list last put it: whatever cycle was seen is over.
      if (!(Math.abs(el.scrollTop - wrote) <= STILL)) {
        trail = [];
        frames = 0;
        if (frozen) {
          frozen = false;
          setVersion((x) => x + 1);
        }
      }
      // What the spacer took up given back, the scroll at rest: the spacer drawn as tall as the turns it stands for, and
      // the turn read put back by one write (`restore`, told not to take it up again).
      let absorb: Absorb = "flush";
      // Following the end, the scroll is written to it each look: the room for older history is made as it is wanted, once
      // it is far from that (`reserveOff`), not as each piece streamed in moves what is wanted a little (the spacer, and
      // the page's height with it, would be laid out again for every piece).
      if (following() && reserveOff()) {
        reserve = reserveWant();
        apply();
      }
      if (due) {
        due = false;
        // The scroll moved since it was asked for (its scroll event not heard yet), or a hand came on it: not given
        // back now, the wait started again.
        if (owed() && !following() && (o.hand?.() || !(Math.abs(el.scrollTop - dueTop) <= STILL))) arm();
        else if (owed() && !following()) {
          const want = reserveWant();
          const kept = reserve + bias;
          // Still about as much room as older history wants, with what the spacer took up (older pieces read in take
          // the room they were made): that is the room now, the spacer drawn as it is, and nothing is written.
          if (want > 0 && kept >= want / 2 && kept <= want * 2) {
            reserve = kept;
            bias = 0;
          } else {
            bias = 0;
            // None wanted: what room is left kept, never less than what is kept spare near the window's top (`spareFor`).
            reserve = want > 0 ? want : spareFor(kept);
            absorb = false;
            // Written anyway: the estimates' scale is brought up to date with what was measured on the way. The turns above
            // then stand for other heights, so where the screen is among them is found again from the page (the turns
            // drawn and their heights) before the range is: never from where it was among the old ones.
            const rescaled = relearn();
            if (rescaled) {
              shift = 0;
              setView({ top: listTop(el), height: el.clientHeight });
            }
            if (rescaled || span().start > 0) apply();
          }
        }
      }
      // The turns drawn, read once a pass: where the screen was held, then measured from the same list.
      let nodes = settle(el, absorb);
      const began = pair(span());
      // The first turn drawn as the look began: one drawn above it in this look is kept (`keep`).
      let top0 = span().start;
      const seen = new Set([began]);
      let cycle = false;
      // Another width: every turn wraps otherwise, so each is measured again (the turn read holds still).
      let stale = false;
      const w = el.clientWidth;
      if (w > 0) {
        if (width > 0 && Math.abs(w - width) > STILL) stale = true;
        // The measurements against the estimates start again at any other width (each turn is measured again); the
        // estimates themselves only at another step of it (`estimateWidth`).
        if (Math.abs(w - width) > STILL) measured = { actual: 0, estimated: 0, n: 0 };
        if (estimateWidth(w) !== estimateWidth(width || width0)) estimates = new WeakMap();
        width = w;
        width0 = 0;
      }
      // Another text size, density or reading width: the same, and no estimate or gap of before stands.
      if (metrics().revision !== drawnAt) {
        drawnAt = metrics().revision;
        stale = true;
        measured = { actual: 0, estimated: 0, n: 0 };
        estimates = new WeakMap();
        leads.clear();
      }
      // Another size of pane: the range held as it was may no longer cover it.
      if (stale || Math.abs(view().height - el.clientHeight) > STILL) frozen = false;
      let pass = 0;
      for (; pass < PASSES; pass++) {
        // Where the screen is among the turns, from the heights held once measured again: turns above the screen measured
        // again change the spacer once drawn, and the screen with it (put back after), so the range is found from where
        // the screen will be, not where it was.
        if (stale) sizes.clear();
        const grew = record(el, nodes) || stale;
        stale = false;
        const top = listTop(el, nodes);
        const height = el.clientHeight;
        const v = view();
        // Following the end, the range is found from the end, not the screen's top (`rangeOf`): the top moving as the
        // reply streams in (put at the end again) is no move, and is not drawn again for. Let go of, the first look
        // finds the top moved from where it was last held and draws for it.
        const moved = shift !== 0 || (!following() && Math.abs(v.top - top) > STILL) || Math.abs(v.height - height) > STILL;
        // Still kept current while following (no pass for it: the range does not depend on it then), so the first range
        // found once the end is let go of, before any look, is the one on screen, not where the screen last was held.
        if (!moved && following() && Math.abs(v.top - top) > STILL) setView({ top, height });
        if (!grew && !moved) break;
        const s0 = span();
        const items0 = o.items();
        const k0 = pair(s0);
        if (grew) setVersion((x) => x + 1);
        if (moved) {
          shift = 0;
          setView({ top, height });
        }
        const before = el.scrollTop;
        flush();
        // The same range over the same turns (a scroll within what is drawn, the usual wheel tick): nothing was drawn
        // or let go of, so the screen held a moment ago is held still, and is not looked for again (a walk through
        // the boxes of the turn at the top, each one's place read). What changes inside a turn is seen as it resizes.
        if (span() === s0 && o.items() === items0) break;
        unclamp(el, before);
        lineAt = null;
        // Turns drawn above the first one drawn as the look began: kept for the rest of it.
        if (!following() && span().start < top0) {
          top0 = span().start;
          keep = o.key(o.items()[top0]!);
        }
        nodes = settle(el);
        // Back to a range this look already drew (and moved on from): it would go round for ever. Held as it is.
        const k = pair(span());
        if (k !== k0 && seen.has(k)) {
          cycle = true;
          break;
        }
        seen.add(k);
      }
      // The list moving the range back to one it moved it from on its own, look after look (each one's write to the
      // scroll asking for the next), is a cycle too.
      const ended = pair(span());
      if (!cycle && ended !== began && trail.includes(ended)) cycle = true;
      trail = [...trail, began, ended].slice(-TRAIL);
      if (cycle && !following()) {
        frozen = true;
        frames = 0;
      } else if (pass === PASSES) {
        // Still moving: the rest in the next frame, for so many frames; then the next scroll or resize looks again.
        if (++frames < FRAMES) soon();
        else frames = 0;
      } else frames = 0;
    } finally {
      looking = false;
      still = null;
      lineAt = null;
      keep = null;
    }
  };
  const soon = () => {
    if (!frame) frame = requestAnimationFrame(look);
  };
  onCleanup(() => {
    if (frame) cancelAnimationFrame(frame);
    frame = 0;
    clearTimeout(idle);
    idle = undefined;
    clearTimeout(fresh);
    fresh = undefined;
  });

  // The member's text size, density or reading width changed: every turn stands otherwise, seen by the next look.
  onCleanup(onMetrics(soon));

  // Giving back what the spacer took up (`bias`): asked for (`due`) once the scroll has been still `IDLE_MS` with no hand
  // on it (or `rested`); done by the next look. Every scroll seen, and every take-up, starts the wait again: a fling's
  // scrolls come a frame apart, so it is never given back mid-fling. Never on `scrollend`, which a browser sends at
  // every notch of a wheel too.
  let due = false;
  // Where the scroll was as the give-back was asked for: moved by the look that would give it back, it is no rest (a
  // fling's scroll held up behind a long task, heard only after the wait ran out).
  let dueTop = NaN;
  let idle: ReturnType<typeof setTimeout> | undefined;
  const idleMs = o.idleMs ?? IDLE_MS;
  const ask = () => {
    due = true;
    dueTop = o.scroller()?.scrollTop ?? NaN;
    soon();
  };
  const quiet = () => {
    idle = undefined;
    if (!owed() || following()) return;
    if (o.hand?.()) return arm();
    ask();
  };
  const arm = () => {
    clearTimeout(idle);
    idle = undefined;
    if (owed() && Number.isFinite(idleMs)) idle = setTimeout(quiet, idleMs);
  };
  const scrolled = () => {
    // A scroll since the give-back was asked for: not at rest after all, and it waits again.
    due = false;
    if (owed()) arm();
    soon();
  };
  const rested = () => {
    if (!owed() || following() || o.hand?.()) return;
    ask();
  };

  // A drawn turn resized (seen after layout, before paint): scrolled up, the
  // turn read is put back where it was now, and the heights are read in the
  // next look. A turn below the top of the screen growing (the reply being
  // streamed) moves nothing: the scroll is not touched.
  const resized = () => {
    const el = o.scroller();
    if (!el || looking || !shown(el)) return;
    if (!following()) settle(el);
    soon();
  };

  // Turns read in, drawn or let go of: the turn on screen stays where it
  // was. Then what was drawn is measured once it is on the page.
  let later = false;
  // The spacers as last drawn: drawn shorter while following the end (turns let go of above, older ones dropped from the
  // window), the page got shorter with no box the thread's resize watch is told of (it never watches the spacers), and
  // the end may clamp the scroll before it grows back. Told as a height of none (`onMeasure`): the next scroll is known
  // for the clamp it may be, never the reader scrolling up.
  let spacerWas = 0;
  let belowWas = 0;
  createEffect(
    () => [span(), o.items()] as const,
    ([range, items], previous) => {
      const s = span();
      if (o.items().length === 0) spacerWas = belowWas = 0;
      else {
        if (following() && (s.spacer < spacerWas || s.below < belowWas)) o.onMeasure?.(0);
        spacerWas = s.spacer;
        belowWas = s.below;
      }
      if (looking) return;
      // Following the end, the look puts it there before the frame is drawn: nothing is read here, so a reply streamed
      // in piece by piece lays the page out once a frame, not once a piece.
      // The page cannot be brought up to date inside an effect: what moved (older turns read in above, the range moved)
      // is taken up by the spacer's height set on the page itself, or else put back by the scroll. What the page is still
      // to draw from the same change (its effects after this one) is taken up just after, once it has: before the frame.
      if (!following()) {
        // Reading above a live reply: even checking the pane (`shown`) forces a style and layout pass, once a piece.
        // With the same turns drawn and nothing read in above, the turn read is held (`anchor`) and put back by the
        // next look, once before the frame; a turn that resizes is still put back as it does (the resize watch).
        // Older pieces read in (`after`), the range moved, a turn added or put in another's place: settled at once.
        // The spacer below is left out: a turn past the range not measured yet (the reply streaming, far below the
        // reader) is guessed taller with every piece, and nothing below what is drawn moves what the reader reads.
        // Turns added at the tail alone (a status row, the next reply starting, far below the reader) move nothing above
        // them either: with the drawn turns the same keys up to where the old list ended, they wait for the look too.
        const was = previous?.[0];
        const before = previous?.[1].length ?? 0;
        const tail = !!previous && items.length > before && !!was && range.end >= was.end;
        const kept =
          !!was && was.start === range.start && (tail || was.end === range.end) && was.above === range.above && was.spacer === range.spacer;
        if (anchor && o.streaming?.() && previous && kept && (tail || before === items.length) && anchor.after === afterNow()) {
          let unchanged = true;
          for (let i = range.start; i < Math.min(range.end, before); i++) {
            if (o.key(items[i]!) !== o.key(previous[1][i]!)) {
              unchanged = false;
              break;
            }
          }
          if (unchanged) return soon();
        }
        const el = o.scroller();
        if (el && shown(el)) {
          settle(el, "dom");
          if (!later) {
            later = true;
            queueMicrotask(() => {
              later = false;
              if (looking || following() || !shown(el) || el.isConnected === false) return;
              settle(el);
            });
          }
        }
      }
      soon();
    },
  );

  // Let go of the end just now (the reader scrolled up, or put a hand on it): what is on screen is held at once, and the
  // range is found from where the screen is, not from where it last was while it followed (`view` is kept current only
  // by a look). A piece streamed in, or a turn resized, before the next look then keeps the screen where it is. Nothing
  // is read while the list follows the end: only the moment it stops.
  const capture = () => {
    if (following()) return;
    const el = o.scroller();
    if (!el || el.isConnected === false || !shown(el)) return;
    const nodes = anchor ? drawn(el) : hold(el);
    const top = listTop(el, nodes);
    const height = el.clientHeight;
    const v = view();
    if (shift !== 0 || Math.abs(v.top - top) > STILL || Math.abs(v.height - height) > STILL) {
      shift = 0;
      setView({ top, height });
    }
    soon();
  };

  return { span, scrolled, measure: soon, resized, capture, rested, guessed: () => guess, bias: () => bias, reserve: () => reserve };
}
