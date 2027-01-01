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
//
// A fling outruns turns drawn only as they come near: a phone's flick covers a screen in a tenth of a second, and one
// slow frame then puts the bare spacer on screen. So how fast the reader scrolls is followed (`pace`): the turns ahead
// of a fast scroll are drawn further out, those behind it are let go of only once it rests, and a frame's look moves the
// range once, leaving the rest to the next frame.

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

/**
 * What a turn that is no message or reply has before it after the spacer, by its class: the grid's 12 gap and its own
 * margin, the same at every density. A quiet row and a message with nothing to draw (neither has a margin), a handoff
 * line (2, design/thread-unified.css), where the member had read to (4, thread/discussions.css) and a session's
 * divider (8, design/board9a.css). virtual.test.mjs holds each to those sheets.
 */
export const FIXED_LEADS = { act: 12, "me-nil": 12, hseam: 14, fsh: 16, tdiv: 20 };
const fixedLead = (n: HTMLElement): number | undefined => {
  for (const [c, px] of Object.entries(FIXED_LEADS)) if (n.classList?.contains(c)) return px;
  return undefined;
};

/**
 * Whether the page may set a reply or message after turn `a` closer to it, or further from it, than it will to the
 * spacer once `a` is let go of: after a member's message (design/message-actions.css, on a finger's screen or with its
 * versions), and after a turn with a margin below it too (a handoff line, a divider, where the member had read to).
 */
const setsNext = (a: HTMLElement): boolean => ["me", "hseam", "tdiv", "fsh"].some((c) => a.classList?.contains(c));

/** How many turns from the top of the list, or of the screen, are kept to find where they went. */
const HEADS = 4;

/** How many times a frame's look measures, moves the range and puts the screen back before it gives the rest a frame. */
const PASSES = 4;

/** How many times a turn brought to the screen (`bring`) is moved to its place and drawn for before the frame is. */
const BRINGS = 6;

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
const OVERSCAN = 1600;
const OVERSCAN_VIEWS = 2.25;

/**
 * With older history still to read in, the window's first turn is drawn only once the screen is this near it (screens, and
 * px at least), however far ahead the others are: with it drawn there is no spacer left, and a page read in then is put
 * right by writing the scroll, mid-fling.
 */
const FIRST_VIEWS = 1.25;
const FIRST_MIN = 900;

/** Following the end, how much further up turns are drawn than the overscan: a screen, and never less than this (px). */
const SLACK_MIN = 900;

/**
 * How fast the reader scrolls (px a ms) before turns are drawn further ahead (`SLOW`), before it is a fling (`FAST`: a
 * thumb's flick runs at 4 to 9, reading at well under 1), and from where on they are drawn as far ahead as ever (`FULL`).
 */
const SLOW = 0.5;
const FAST = 1.5;
const FULL = 4;
/** How far ahead of a fling at full speed turns are drawn: this many screens, `LEAD_MAX` at most (px). */
const LEAD_VIEWS = 4.5;
const LEAD_MAX = 4000;
/** How much further ahead one look may reach than the look before it (px): the turns ahead come a few a frame. */
const LEAD_STEP = 700;
/**
 * What a look mid-fling draws at once: the screen, as far on as the fling goes in a frame and a half (this many screens
 * ahead at least, `NEXT_BACK` behind), and `LEAD_STEP` more; the rest of what is wanted comes a step a frame. A frame held
 * up lets the fling get far: all that is wanted there drawn in one look is another frame held up, and so on for ever.
 */
const NEXT_VIEWS = 0.75;
const NEXT_BACK = 0.25;
/**
 * Until a fling rests, the turns behind it are kept this far (screens, and px at least): taking them off the page is work
 * for a frame that has none to spare, and a flick back finds them there. Past `MOST_DRAWN` turns in all they are let go of
 * as it goes. That is when the letting go starts, not the most there ever are: what the screen and the fling ahead of it
 * want is always drawn, so a thread of very short turns has a few more.
 */
const TRAIL_VIEWS = 6;
const TRAIL_MIN = 6000;
const MOST_DRAWN = 140;
/**
 * With no scroll for this long a fling is over (ms), if the next frame finds the scroll where it was; and once it has been
 * slower than one for `SLOWED_MS`, the reader dragging on from it.
 */
const COOL_MS = 160;
const SLOWED_MS = 600;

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

/**
 * How long the scroll is still (no scroll seen, no hand on it) before what the spacer took up is given back (ms), and how
 * many frames in a row must then find it where it was: a page held up mid-fling hears no scroll for a while either, and
 * its fling's next scroll comes with the first frame after.
 */
const IDLE_MS = 320;
const CALM_FRAMES = 2;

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
  /** Told as other turns are drawn, or the same ones again: they are on the page, and nothing of it has been read yet. */
  onDrawn?: () => void;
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
  /** Its thread is kept out of sight (`parked.ts`): nothing of it is read or written until it is back. */
  away?: () => boolean;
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
   * The turns at the end drawn and measured now, wherever the screen is, then the screen put where `place` says (null: at
   * the end) and drawn for there, before any frame shows it: a glide to the end from far up a long thread sets off among
   * turns that are drawn, never over the spacer. In a frame or the reader's own press, never in an effect.
   */
  tail(place: () => number | null): void;
  /**
   * Turn `at` brought to the screen now, before any frame shows the way there: the screen put where the list knows it to
   * be, drawn and measured for there, then moved by what `off` says the turn (its element) is still out by (px), until it
   * is where it is to be or an end stops it. Null, nothing moved: following the end, or the pane not laid out. In a frame
   * or the reader's own press, never in an effect.
   */
  bring(at: number, off: (turn: HTMLElement) => number): HTMLElement | null;
  /**
   * The page put the scroll where it is itself (a jump's landing): drawn for there now, before the frame, and never taken
   * for the reader's scroll. Read as a fling of theirs, a far jump was settled one pass a frame, each of them seen.
   * `turn`: the turn (its key) a new landing is on, moved or not, which holds the screen from here as one brought to it
   * does (`bring`), in place of the last landing's; null: none, the landing is outside the turns. Left out: the same
   * landing still, whichever turn it is on.
   */
  landed(turn?: string | null): void;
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
  /** The reader is flinging it (`FAST`): what can wait for the scroll to slow should. */
  flinging(): boolean;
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
  // only a write puts the turn read back: mid-fling, on the frame the end is let go of. Never less than `SLACK_MIN`: a
  // short pane (a phone on its side, a keyboard up) is no less far off one turn's estimate than a tall one.
  const slackFor = (height: number) => (o.overscan === undefined ? Math.max(height, SLACK_MIN) : 0);
  const sizes = new Map<string, number>();
  // Counts every change to the heights held (measured, guessed or scaled): what is worked out from them is kept until then.
  let heights = 0;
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
    heights++;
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
  // Nor, for that moment, while the turns at the end are drawn from further up (`tail`): then it is as if it followed.
  let tailing = false;
  const following = () => tailing || (o.atEnd() && (o.follow ?? o.atEnd)());

  // Older turns read in above move what was at the top of the screen down
  // by their heights: the range follows it until the screen is put back.
  // The first turns are kept with where they began: older pieces that join
  // the first turn (its start was not in the window) give it another key,
  // so the next one still there says how far the list moved.
  let shift = 0;
  let heads: Array<{ k: string; at: number }> = [];
  // The turns and where each started, as the range was last found: for a front let go of past all of `heads`.
  let lastItems: T[] = [];
  let lastOff = new Float64Array(1);
  // Where each turn starts, from the heights held now: worked out again only for other turns or other heights, never for
  // a scroll (a frame of a fling asks several times, over every turn of a long thread).
  let offAt: { items: T[]; heights: number; off: Float64Array<ArrayBuffer> } | null = null;
  const offsets = (items: T[]) => {
    if (offAt && offAt.items === items && offAt.heights === heights) return offAt.off;
    const off = new Float64Array(items.length + 1);
    for (let i = 0; i < items.length; i++) off[i + 1] = off[i]! + size(items[i]!);
    offAt = { items, heights, off };
    return off;
  };
  // Where the turn of key `k` is in the list, or -1: where it was last time (`near`) if it still is, else by a map of
  // them all, made once a list and only when asked.
  let placesAt: { items: T[]; at: Map<string, number> } | null = null;
  const indexOf = (items: T[], k: string, near: number) => {
    const t = items[near];
    if (t !== undefined && o.key(t) === k) return near;
    if (placesAt?.items !== items) placesAt = { items, at: new Map(items.map((x, i) => [o.key(x), i] as const)) };
    return placesAt.at.get(k) ?? -1;
  };
  // What is drawn above the first turn (Show earlier, an ask, the first turn's own margin after them), as last read with
  // the first turn drawn; and what each turn has before it drawn first after the spacer (the gap, its margin: a reply's
  // 8, a quiet row's none), read once it was. A spacer of the turns above plus the one, less the other, puts each turn
  // where it is with all of them drawn: drawing the first turn or letting it go moves nothing.
  let head = 0;
  const leads = new Map<string, number>();
  // What a turn not drawn first yet is taken to have before it once it is (`expect`): scrolled down, the turns above it
  // let go of, the spacer is then drawn in one go as tall as they were, not a few pixels off and put right after.
  const expected = new Map<string, number>();
  const leadOf = (k: string) => leads.get(k) ?? expected.get(k) ?? between();
  const lead = (item: T | undefined) => (item ? leadOf(o.key(item)) : between());
  // What each kind of turn (its element's name and class) had before it, drawn first after the spacer: the page may set
  // two turns closer or further apart than it sets either from the spacer.
  const kinds = new Map<string, number>();
  const kindOf = (n: HTMLElement) => (n.className ? `${n.tagName}.${n.className}` : "");
  // A range by the turns it draws, not their places: turns read in above (every index moved) are no other range.
  const pair = (s: Span) => {
    const items = o.items();
    const a = items[s.start];
    const b = s.end > s.start ? items[s.end - 1] : undefined;
    return `${a ? o.key(a) : ""}:${b ? o.key(b) : ""}`;
  };
  // The first turn drawn and the one after the last, last time, by key: turns read in above or gone keep them.
  let held: { first: string; last: string; start: number; end: number } | null = null;
  // What was drawn as the last look began: a fling's step is taken from there (`LEAD_STEP`), once a look, however often the
  // range is found again within it (its spacer put right, what it drew settled). Taken from what is drawn by then, each
  // time would draw a step more, above the screen, with nothing left to take up what those turns come to but the scroll.
  let stepFrom: { first: string; last: string; start: number; end: number } | null = null;
  // The spacer alone is being drawn again, for what moved above (`restore`): the turns drawn stay the ones drawn. Found
  // again then, at the speed the look just read, the range would draw turns above the screen whose heights nothing but
  // the scroll is left to take up.
  let spacing = false;
  // The first turn the look under way drew above the ones drawn as it began (`rangeOf`).
  let keep: string | null = null;
  // A cycle seen (the list moving the range back and forth on its own): until the reader scrolls, the range only grows.
  // Going round needs it to shrink and grow back, so this ends the cycle; turns that fold or are read in meanwhile are
  // still drawn as they come near, so the screen is never left on a spacer.
  let frozen = false;
  // The first index from which the turns start past `from`, and the first one past `to`.
  // Both found by halves: where the turns start only ever goes up.
  const startPast = (off: Float64Array, n: number, from: number) => {
    let lo = 0;
    let hi = Math.max(0, n - 1);
    while (lo < hi) {
      const mid = (lo + hi) >>> 1;
      if (off[mid + 1]! <= from) lo = mid + 1;
      else hi = mid;
    }
    return lo;
  };
  const stopPast = (off: Float64Array, n: number, start: number, to: number) => {
    let lo = Math.min(start + 1, n);
    let hi = n;
    while (lo < hi) {
      const mid = (lo + hi) >>> 1;
      if (off[mid]! < to) lo = mid + 1;
      else hi = mid;
    }
    return lo;
  };
  // How fast the reader scrolls (px a ms, up below 0), smoothed over a few looks; where the scroll was at the last look
  // and when; how much further than the overscan turns are drawn that way (px).
  let speed = 0;
  let paceTop = NaN;
  let paceAt = 0;
  // How long the last frame it moved in took (ms).
  let frameMs = 16;
  // How many looks in a row found it moved: one alone (a wheel's notch, a key) is no fling, however far it went.
  let moves = 0;
  let ahead = 0;
  // How much further at the most, on a pane `height` tall.
  const leadFor = (height: number) => Math.max(0, Math.min(LEAD_MAX, Math.round(height * LEAD_VIEWS)) - overFor(height));
  // A fling under way, from its first fast look until it rests (`cooled`); and which way the last one went (up below 0):
  // what was drawn ahead of it stays at rest too, for the reader going on that way.
  let flying = false;
  let went = 0;
  let fastAt = 0;
  let cooled = false;
  let cooling: ReturnType<typeof setTimeout> | undefined;
  const flinging = () => flying && Math.abs(speed) >= FAST;
  // Read at the start of each look. Only the reader's own scroll counts: the list's writes are taken out as they are made
  // (`go`). True once a fling was over with this look: what was kept behind it is let go of now.
  const pace = (el: HTMLElement): boolean => {
    // A caller that says how much is drawn beyond the screen is given that, however fast it is scrolled.
    if (o.overscan !== undefined) return false;
    const now = performance.now();
    const top = el.scrollTop;
    const by = Number.isFinite(paceTop) ? top - paceTop : 0;
    const took = now - paceAt;
    const still = !(Math.abs(by) > STILL);
    const rest = cooled && still;
    // Another look in the same frame says nothing of how fast it goes.
    if (still && !rest && took < 8) return false;
    paceTop = top;
    paceAt = now;
    cooled = false;
    moves = still ? 0 : moves + 1;
    if (moves > 1) frameMs = took;
    const was = flying;
    if (rest || following()) {
      speed = ahead = 0;
      flying = false;
      moves = 0;
      if (following()) went = 0;
    } else if (still) speed *= 0.6;
    else if (speed === 0 && took > 100) {
      // The first scroll after a rest (a notch of a wheel, a key, a finger setting off): how long it took is not known.
      speed = Math.max(-SLOW * 2, Math.min(SLOW * 2, by / 100));
    } else {
      // As far as it went in the time it took, however long the frame: a page held up mid-fling is flung on no faster.
      const v = by / Math.max(4, took);
      speed = v * speed < 0 ? v / 2 : (speed + v) / 2;
    }
    if (moves > 1 && Math.abs(speed) >= FAST) {
      flying = true;
      fastAt = now;
    } else if (now - fastAt > SLOWED_MS) flying = false;
    if (Math.abs(speed) >= SLOW) went = flying ? Math.sign(speed) : went * speed < 0 ? 0 : went;
    if (!following()) {
      const want = (moves > 1 || flying ? leadFor(el.clientHeight) : 0) * Math.max(0, Math.min(1, (Math.abs(speed) - SLOW) / (FULL - SLOW)));
      ahead = Math.min(want, ahead + LEAD_STEP);
    }
    clearTimeout(cooling);
    cooling = undefined;
    if (flying) {
      cooling = setTimeout(() => {
        cooling = undefined;
        cooled = true;
        soon();
      }, COOL_MS);
    }
    return was && !flying;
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
      const a = indexOf(items, held.first, held.start);
      const b = indexOf(items, held.last, held.end - 1);
      if (a >= 0 && b >= a) was = { start: a, end: b + 1 };
    }
    if (spacing && was) return spanOf(items, off, was.start, was.end);
    const over = overFor(height);
    const from = end ? total - height - over - slackFor(height) : top - over - (speed < 0 ? ahead : 0);
    const to = end ? total : top + height + over + (speed > 0 ? ahead : 0);
    let start = startPast(off, n, from);
    let stop = stopPast(off, n, start, to);
    if (was && frozen) {
      start = Math.min(start, was.start);
      stop = Math.max(stop, was.end);
    } else if (was && was.start < stop && was.end > start) {
      // Kept only where the two meet: past a gap (a jump, a fling a held-up frame let get far) none of what lies between
      // was drawn, and keeping up to there would draw it.
      const band = Math.max(hystFor(height), head + 200, slackFor(height));
      // Flung, neither side is let go of until it rests: only what is a long way behind it, and what is past the band
      // there once too many are drawn. At rest, what was drawn ahead of the last one is kept.
      const far = flying ? Math.max(band, TRAIL_MIN, height * TRAIL_VIEWS) : band;
      const lead = band + leadFor(height);
      const kept = (up: number, down: number) => {
        const a = Math.min(start, Math.max(was!.start, startPast(off, n, from - up)));
        return { a, b: Math.max(stop, Math.min(was!.end, stopPast(off, n, a, to + down))) };
      };
      let { a, b } = kept(went < 0 ? Math.max(far, lead) : far, went > 0 ? Math.max(far, lead) : far);
      if (flying && b - a > MOST_DRAWN) ({ a, b } = kept(speed > 0 ? band : far, speed > 0 ? far : band));
      start = a;
      stop = b;
    }
    if (!end && !frozen && flinging()) {
      let a = stepFrom ? indexOf(items, stepFrom.first, stepFrom.start) : -1;
      let b = stepFrom ? indexOf(items, stepFrom.last, stepFrom.end - 1) : -1;
      // One of its ends gone (let go of from the window, or drawn again under another key): as many as were drawn, from the
      // other. Else what is on the page past the screen would be let go of, to be drawn again a step a look.
      const most = stepFrom ? stepFrom.end - stepFrom.start - 1 : 0;
      if (a < 0 && b >= 0) a = Math.max(0, b - most);
      else if (b < 0 && a >= 0) b = Math.min(n - 1, a + most);
      const next = Math.min(over + ahead, Math.max(height * NEXT_VIEWS, Math.abs(speed) * frameMs * 1.5));
      const back = height * NEXT_BACK;
      const up = top - (speed < 0 ? next : back);
      const down = top + height + (speed > 0 ? next : back);
      const met = a >= 0 && b >= a && a < stop && b >= start;
      start = Math.max(start, startPast(off, n, Math.min(met ? off[a]! : up, up) - (speed < 0 ? LEAD_STEP : 0)));
      stop = Math.min(stop, stopPast(off, n, start, Math.max(met ? off[b + 1]! : down, down) + (speed > 0 ? LEAD_STEP : 0)));
    }
    if (start === 0 && n > 1 && (o.older?.() ?? 0) > 0) {
      const near = o.overscan ?? Math.max(FIRST_MIN, Math.round(height * FIRST_VIEWS));
      // Drawn already, it is let go of only well past that, as any other is.
      const past = was?.start === 0 ? Math.max(hystFor(height), head + 200, slackFor(height)) : 0;
      if (off[1]! <= (end ? total - height - slackFor(height) : top) - near - past) start = 1;
    }
    // A turn this look drew above the screen is never let go of in the same look: drawn taller than it was taken to be,
    // it moves where the screen is among the turns down by as much, and the next pass would let it go (and the one
    // after draw it again).
    if (!end && keep !== null) {
      const k = indexOf(items, keep, start);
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
          const was = indexOf(items, h.k, 0);
          if (was < 0) continue;
          shift += off[was]! - h.at;
          found = true;
          break;
        }
        // None of them is left: the window's oldest turns were let go of, more than `HEADS` at once (the sync engine
        // cutting a view held at the live tail back in one step). Where the first turns now were before says how far.
        if (!found) {
          for (let i = 0; i < HEADS && i < items.length; i++) {
            const k = o.key(items[i]!);
            const was = lastItems.findIndex((t) => o.key(t) === k);
            if (was < 0) continue;
            shift += off[i]! - lastOff[was]!;
            break;
          }
        }
      }
      heads = items.slice(0, HEADS).map((t, i) => ({ k: o.key(t), at: off[i]! }));
      lastItems = items;
      lastOff = off;
      total = off[items.length]!;
      const end = following();
      if (end) frozen = false;
      const s = rangeOf(items, off, view().top + shift, view().height, end);
      held = s.end > s.start ? { first: o.key(items[s.start]!), last: o.key(items[s.end - 1]!), start: s.start, end: s.end } : null;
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
  // Asked once an element in a look (its passes ask again of the same ones), and once in a whole fling: a computed style
  // read in a loop is a restyle each time anything was drawn in between.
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
      const all = n.children;
      // Down the page in order: the ones wholly above are passed over by halves, a long reply's paragraphs many (one
      // out of the flow among them may answer for the wrong half: what is found is then a little further down).
      let lo = 0;
      for (let hi = all.length; hi - lo > 8; ) {
        const mid = (lo + hi) >>> 1;
        if (all[mid]!.getBoundingClientRect().bottom <= edge) lo = mid + 1;
        else hi = mid + 1;
      }
      for (let i = lo; i < all.length; i++) {
        const c = all[i]!;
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
  // The turn a jump just landed on, and until when it is what holds the screen: the turns around it are drawn with it, and
  // each may still grow (its markdown drawn, its code cut). Held by the one across the top, as a reader's screen is, what
  // grew in that one below the line held would push the turn gone to down the screen. A scroll of the reader's ends it, and
  // so does the next landing (`landed`): held by the last one's, what grew above that would push the new one off the screen.
  let brought: { k: string; until: number } | null = null;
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
    if (brought && now >= brought.until) brought = null;
    let landedAt = -1;
    if (brought) for (let i = first; landedAt < 0 && i < all.length && all[i]!.offsetTop < top + el.clientHeight; i++) if (all[i]!.dataset.k === brought.k) landedAt = i;
    // A turn across the top of the screen that was only just drawn, after the one below it (read in above, or drawn
    // in place of the spacer as the reader scrolls up), may still grow as it is drawn again: the next turn, on screen
    // and there before it, holds the screen instead, so what is read below does not move.
    const s = all[first]!;
    const next = all[first + 1];
    if (brought && landedAt >= 0) {
      first = landedAt;
      lookOnceSettled(brought.until - now);
    } else if (typeof s.getBoundingClientRect === "function" && s.offsetTop < top && now - seen.get(s.dataset.k!)! < FRESH_MS && next && next.offsetTop < top + el.clientHeight && seen.get(s.dataset.k!)! > seen.get(next.dataset.k!)!) {
      first++;
      lookOnceSettled(seen.get(s.dataset.k!)! + FRESH_MS - now);
    }
    const turns: Array<{ k: string; at: number }> = [];
    for (let i = first; i < all.length && i < first + HEADS; i++) turns.push({ k: all[i]!.dataset.k!, at: all[i]!.offsetTop });
    anchor = { turns, inner: within(el, all[first]!, top), top, height: tall(el), after: afterNow() };
    return all;
  };
  // Where the scroll was as the last look ended, or where the list put it since: a look starting anywhere else follows a
  // scroll of the reader's (or the page's). Not where the list last wrote it alone: what moves above is mostly taken up by
  // the spacer with no write, and one scroll of the reader's would then be taken for a new one by every look after it.
  // Less what the reader crept since (`STILL` or less, no move yet): a scroll that slow adds up to one, look after look.
  let leftAt = NaN;
  // Scrolls to `to`, only if it is a move at all; `height` and `view`, what the write was worked out from, if read for it.
  const go = (el: HTMLElement, to: number, height?: number, view?: number) => {
    const was = el.scrollTop;
    if (!(Math.abs(to - was) > STILL)) return;
    el.scrollTop = to;
    // Between looks, from here afresh, never moved along by as much as was written: a clamp of the page's this puts right
    // would be left in it, and taken for a scroll of the reader's.
    leftAt = el.scrollTop;
    // The list's own write is no part of how fast the reader scrolls (`pace`).
    paceTop += leftAt - was;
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
  // `only`: the spacer alone (`spacing`).
  const apply = (only = false) => {
    const el = o.scroller();
    const before = el && !following() && shown(el) ? el.scrollTop : NaN;
    setVersion((x) => x + 1);
    const was = looking;
    looking = true;
    spacing = only;
    try {
      flush();
    } finally {
      spacing = false;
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
    // Taken away with none of the turns held still drawn: the screen had come down far from them, in that room (a
    // scrollbar's track clicked, its thumb dragged fast, an indicator scrubbed) or past it (a fling that outran the turns
    // drawn). It is put where it is among the turns (`view`, as the range was found from it), the room gone from above
    // them: in the room itself, the window's top; past it, the turns the reader flung to, never the top for them.
    // Never left for the end to clamp the scroll, the page that much shorter. Only with a turn held (`anchor`): none
    // held, the list was following the end, and the screen is left where it is.
    // Never as the window's oldest pieces are let go of (`after` rose, the run keeping to its bound): with `after` told,
    // `target` already answers then (by what the page grew or shrank), so this only guards a `target` that ever gives
    // nothing after `after` rose; the top of the thread is no place the reader went.
    if (to === undefined && dropped && a && !(o.after && afterNow() > a.after)) to = Math.max(0, Math.round(view().top + shift + head + padTop(el)));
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
      if (absorb === "flush") apply(true);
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

  // Where the thread's content starts in what scrolls (its padding), read again once the pane is another size or a resize
  // is told (its padding alone changed, too: Find opened over it, follow.ts): a style read in each pass of each frame is a
  // restyle each time a turn was drawn in between.
  let padAt: { el: HTMLElement; w: number; h: number; top: number } | null = null;
  const padTop = (el: HTMLElement) => {
    if (typeof getComputedStyle !== "function") return 0;
    const w = el.clientWidth;
    const h = el.clientHeight;
    if (padAt && padAt.el === el && padAt.w === w && padAt.h === h) return padAt.top;
    const p = parseFloat(getComputedStyle(el).paddingTop);
    padAt = { el, w, h, top: Number.isFinite(p) ? p : 0 };
    return padAt.top;
  };
  // Each drawn turn's height is the distance to the next one's top, so the
  // gap and margins between turns are counted once. With the first turn
  // drawn, what is above it is read too; with the spacer above, what the
  // first turn drawn has before it after the spacer. What each turn after it
  // would have there is taken from its kind, or from what it has now.
  const record = (el: HTMLElement, nodes: NodeListOf<HTMLElement> = drawn(el)) => {
    let changed = false;
    // Opened at its end with nothing measured yet: the guess is learned from what this measures (`guess`).
    const learn = !learned && sizes.size === 0 && nodes.length > 0 && following();
    let sum = 0;
    const s = span();
    const first = nodes[0];
    const items = o.items();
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
        if (Math.abs(leadOf(k) - l) > STILL) changed = true;
        leads.set(k, l);
        const kind = kindOf(first);
        if (kind) kinds.set(kind, l);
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
        const item = items[indexOf(items, k, s.start + i)];
        if (item !== undefined) {
          measured.actual += h;
          measured.estimated += estimated(item);
          measured.n++;
        }
      }
      // Measured for the first time: kept whatever it is (a turn's own estimate is not the one guess), and a change unless
      // it is as tall as the one guess was.
      if (had === undefined ? o.estimateItem !== undefined || Math.abs(guess - h) > STILL : Math.abs(had - h) > STILL) changed = true;
      if (had === undefined || Math.abs(had - h) > STILL) {
        sizes.set(k, h);
        heights++;
      }
      if (b && !leads.has(b.dataset.k!) && !expected.has(b.dataset.k!)) {
        // Set by the turn before it otherwise than the spacer will, what it has before it now says nothing of what it will
        // have: that is then what is taken for a turn not read yet. A turn that is no message or reply has its own.
        const now = fixedLead(b) ?? (setsNext(a) ? undefined : Math.max(-2 * BETWEEN, Math.min(4 * BETWEEN, h - a.offsetHeight)));
        const gap = kinds.get(kindOf(b)) ?? now;
        if (gap !== undefined) expected.set(b.dataset.k!, gap);
      }
    }
    // Following the end, the scroll is written each look: the estimates' scale is learned there.
    if (following() && relearn()) changed = true;
    if (learn) {
      learned = true;
      if (nodes.length >= LEARN) {
        const mean = Math.max(LEARN_MIN, Math.min(LEARN_MAX, sum / nodes.length));
        if (Math.abs(mean - guess) > STILL) {
          guess = mean;
          heights++;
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
    return offsets(items)[Math.min(start, items.length)]!;
  };
  // A thread not laid out (its pane hidden), or kept out of sight (`away`: its box is there, and reading it would lay out
  // what no one sees), has nothing to hold or measure: the list leaves it alone until it is shown again.
  const shown = (el: HTMLElement) => !o.away?.() && el.clientHeight > 0 && el.clientWidth > 0;
  // Part of the screen past the turns drawn, with turns there to draw: a spacer on screen.
  const bare = (el: HTMLElement, nodes: NodeListOf<HTMLElement>) => {
    const s = span();
    const top = el.scrollTop;
    const first = nodes[0];
    const last = nodes[nodes.length - 1];
    if (!first || !last) return o.items().length > 0;
    return (s.start > 0 && first.offsetTop > top) || (s.end < o.items().length && last.offsetTop + last.offsetHeight < top + el.clientHeight);
  };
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
    if (!still || !flying) still = new WeakMap();
    try {
      // Scrolled by the reader (or the page) since the last look, or since the list put it: whatever cycle was seen is over.
      const startedAt = el.scrollTop;
      const scrolledTo = !(Math.abs(startedAt - leftAt) <= STILL);
      // Too little to be a move: kept for the next look to add to.
      const crept = scrolledTo ? 0 : startedAt - leftAt;
      if (scrolledTo) {
        brought = null;
        trail = [];
        frames = 0;
        if (frozen) {
          frozen = false;
          setVersion((x) => x + 1);
        }
      }
      // A fling over: what was kept behind it is let go of (`rangeOf`), the turn read still.
      let trim = pace(el);
      stepFrom = held;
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
        // Still where it was in this frame: and in the next one, then it is a rest.
        else if (owed() && !following() && ++calm < CALM_FRAMES) {
          due = true;
          soon();
        } else if (owed() && !following()) {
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
        if (estimateWidth(w) !== estimateWidth(width || width0)) {
          estimates = new WeakMap();
          heights++;
        }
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
        kinds.clear();
        padAt = null;
      }
      // Another size of pane: the range held as it was may no longer cover it.
      if (stale || Math.abs(view().height - el.clientHeight) > STILL) frozen = false;
      // Flung, the range moves once a frame, the turns it draws measured in the next: they are drawn well ahead of the
      // screen, and every pass more is the page laid out again within this frame. Not with a spacer on screen: then as
      // many as at rest.
      let most = flinging() && !stale ? 1 : PASSES;
      let pass = 0;
      for (; pass < most; pass++) {
        // Where the screen is among the turns, from the heights held once measured again: turns above the screen measured
        // again change the spacer once drawn, and the screen with it (put back after), so the range is found from where
        // the screen will be, not where it was.
        if (stale) {
          sizes.clear();
          expected.clear();
          heights++;
        }
        const grew = record(el, nodes) || stale || trim;
        stale = trim = false;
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
        if (pass + 1 === most && most < PASSES && bare(el, nodes)) most = PASSES;
      }
      // The list moving the range back to one it moved it from on its own, look after look (each one's write to the
      // scroll asking for the next), is a cycle too.
      const ended = pair(span());
      if (!cycle && ended !== began && trail.includes(ended)) cycle = true;
      // The range a scroll of the reader's moved on from is none the list moved from on its own: back to it once (what was
      // drawn ahead of a fling let go of as it rests) is no cycle.
      trail = [...trail, ...(scrolledTo ? [] : [began]), ended].slice(-TRAIL);
      if (cycle && !following()) {
        frozen = true;
        frames = 0;
      } else if (pass === most) {
        // Still moving: the rest in the next frame, for so many frames; then the next scroll or resize looks again.
        if (++frames < FRAMES) soon();
        else frames = 0;
      } else frames = 0;
      // Whatever moved the scroll within a look was the list, or the page clamping it: none of it the reader's (`pace`).
      paceTop = el.scrollTop;
      leftAt = paceTop - crept;
    } finally {
      looking = false;
      if (!flying) still = null;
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
    clearTimeout(cooling);
    cooling = undefined;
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
  // How many frames in a row have found it there since (`CALM_FRAMES`).
  let calm = 0;
  let idle: ReturnType<typeof setTimeout> | undefined;
  const idleMs = o.idleMs ?? IDLE_MS;
  const ask = () => {
    due = true;
    calm = 0;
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
    padAt = null;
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
      o.onDrawn?.();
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

  const tail = (place: () => number | null) => {
    const el = o.scroller();
    if (!el || looking || el.isConnected === false || !shown(el)) return;
    if (frame) cancelAnimationFrame(frame);
    tailing = true;
    try {
      apply();
      look();
    } finally {
      tailing = false;
    }
    const to = place();
    if (to !== null) go(el, to);
    look();
  };

  const landed = (turn?: string | null) => {
    if (turn !== undefined) brought = turn === null ? null : { k: turn, until: performance.now() + FRESH_MS };
    const el = o.scroller();
    if (!el || looking || el.isConnected === false || !shown(el)) return;
    // No fling, and none of one: what the last one drew ahead of it or behind it is not wanted here.
    paceTop = leftAt = el.scrollTop;
    paceAt = performance.now();
    speed = ahead = moves = went = 0;
    flying = cooled = false;
    clearTimeout(cooling);
    cooling = undefined;
    // Somewhere else: whatever cycle was seen is over, and a give-back asked for waits again.
    trail = [];
    frames = 0;
    if (frozen) {
      frozen = false;
      setVersion((x) => x + 1);
    }
    due = false;
    if (frame) cancelAnimationFrame(frame);
    look();
    if (owed()) arm();
  };

  const bring = (at: number, off: (turn: HTMLElement) => number): HTMLElement | null => {
    const el = o.scroller();
    const item = o.items()[at];
    if (!el || item === undefined || looking || following() || el.isConnected === false || !shown(el)) return null;
    const k = o.key(item);
    brought = { k, until: performance.now() + FRESH_MS };
    for (let i = 0; i < BRINGS; i++) {
      const turn = node(el, k);
      const top = el.scrollTop;
      // Not drawn: where the heights held put it, told from the first turn drawn, so what the spacer took up is counted.
      const by = turn ? off(turn) : heightTo(at) - listTop(el);
      if (turn && Math.abs(by) <= 1) return turn;
      go(el, top + by);
      // An end of the thread: as near as it goes.
      if (turn && Math.abs(el.scrollTop - top) < 1) return turn;
      landed();
    }
    return node(el, k);
  };

  return { span, scrolled, tail, bring, landed, measure: soon, resized, capture, rested, guessed: () => guess, bias: () => bias, reserve: () => reserve, flinging };
}
