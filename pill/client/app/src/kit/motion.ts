// Wave N9d, the app's small motion: what a press, a choice, a fold, a sheet going away or a message sent looks like as
// it happens. The resting looks and the CSS half are `design/motion.css`'s; this is the half a stylesheet cannot do.
//
// Five rules, and everything here keeps them:
//
// 1. It answers a hand. A choice glides, an icon turns to a tick and a fold opens in step only within a moment of the
//    member's own press or key (`handled`). What arrives by itself (a synced row, a streamed turn, a page of history, a
//    row the scroll drew again) never plays.
// 2. It never holds anything up. The state is already changed and the page already live when a motion starts: it shows
//    what happened, and nothing waits for it.
// 3. The compositor's properties alone: `translate`, `scale`, `opacity` and `clip-path`. Never a height, never a margin.
// 4. Nothing is left. Every animation is a Web Animation with `fill: "none"`; the marks and layers it needs go with it.
//    At rest there is no `transform`, no `clip-path`, no layer, no timer and no frame asked for.
// 5. It can be cut short. A second press starts from where the first one's motion stands on screen.
//
// Less motion asked (or a test that did not ask for any, `reducedMotion`): none of it plays, everything is at once.

import { hapticTick } from "../platform/haptics";
import { reducedMotion } from "../shell/spatialTransition";

/** Every animation played here carries this id (the tests find them by it). */
export const MOTION_ID = "n9d";

/** How long after a press or a key a change still counts as its answer. */
export const HAND_MS = 900;
/** A choice's fill on its way to the next choice. */
export const GLIDE_MS = 260;
/** The mark of the place open, on its way down a list, along the rail or across the dock. */
export const MARK_MS = 240;
/** That mark, where no row is open any more: out as a row's own fill goes (`motion.css`, a highlight). */
export const MARK_OUT_MS = 140;
/** What stands around a fold, moving to make or take its room. */
export const FOLD_MS = 220;
/** An icon turned to another in place. */
export const SWAP_MS = 220;
/** A mark taken: pressed in for a quarter of it, and back. */
export const LAND_MS = 280;
/** A message sent, coming up from the composer. */
export const SENT_MS = 260;
/** The arrow of Send, away and back. */
export const LAUNCH_MS = 320;
/** The panes making or taking the sidebar's room. */
export const PANE_MS = 240;
/** Ways out: a phone's sheet, a window, a drawer, a floating panel, a layer the size of the page. */
export const LEAVE_MS = { sheet: 280, window: 140, drawer: 180, pop: 100, fade: 100 } as const;

/** The curves the tokens say (`motion.css`, `unified.css`), for when they cannot be read. */
const EASE_SPRING = "cubic-bezier(0.22, 1, 0.36, 1)";
const EASE_SETTLE = "cubic-bezier(0.22, 1, 0.36, 1)";
const EASE_TACTILE = "cubic-bezier(0.3, 0.7, 0.4, 1)";
const EASE_ARRIVE = "cubic-bezier(0.16, 1, 0.3, 1)";
const EASE_LEAVE = "cubic-bezier(0.2, 0.8, 0.2, 1)";
const EASE_NAV = "cubic-bezier(0.32, 0.72, 0, 1)";

const now = (): number => (typeof performance !== "undefined" ? performance.now() : Date.now());

// ------------------------------------------------------------------------------------------------ pure

export interface Box {
  top: number;
  left: number;
  width: number;
  height: number;
}
/** An `inset()`'s four sides, px, as CSS orders them: top, right, bottom, left. */
export type Sides = [number, number, number, number];

const r2 = (n: number): number => Math.round(n * 100) / 100;

/** The sides that show, of a layer drawn over `over`, only the part over `part`. */
export function sidesOf(part: Box, over: Box): Sides {
  return [r2(part.top - over.top), r2(over.left + over.width - part.left - part.width), r2(over.top + over.height - part.top - part.height), r2(part.left - over.left)];
}

export const insetOf = (s: Sides, radius = 0): string => `inset(${s.map((n) => `${n}px`).join(" ")}${radius ? ` round ${radius}px` : ""})`;

/** The sides an `inset(…)` as computed says (one to four of them), or null for anything else. */
export function readInset(v: string | null | undefined): Sides | null {
  const m = /^inset\(([^)]*?)(?:\s+round\s[^)]*)?\)$/.exec((v ?? "").trim());
  if (!m) return null;
  const n = m[1]!.trim().split(/\s+/).map(parseFloat);
  if (!n.length || n.some((x) => !Number.isFinite(x))) return null;
  const top = n[0]!;
  const right = n[1] ?? top;
  return [top, right, n[2] ?? top, n[3] ?? right];
}

/** Whether a computed colour paints nothing. */
export function clear(colour: string | null | undefined): boolean {
  const c = (colour ?? "").trim();
  return !c || c === "transparent" || /^rgba\([^)]*,\s*0(?:\.0+)?\)$/.test(c) || /\/\s*0(?:\.0+)?%?\)$/.test(c);
}

/** A line on the page and how far (px) what draws it starts from its place: over it (negative) or under it. */
export interface Edge {
  at: number;
  dy: number;
}

/**
 * How much of a part a fold showed is cut as it opens, from its top and from its foot, to be uncovered in step with what
 * moves around it: only what is between `head` (the foot of the fold's own line, which moves only when the fold grows
 * upward) and `next` (the top of the first thing after it, which starts over its place) is seen, all the way.
 */
export function uncover(part: { top: number; bottom: number }, head: Edge | null, next: Edge | null): [top: number, foot: number] {
  return [head ? r2(Math.max(0, head.at + head.dy - part.top)) : 0, next ? r2(Math.max(0, part.bottom - next.at - next.dy)) : 0];
}

/** How long a sheet takes to leave with `left` px to go: a short one is not slow, a tall one not a blur. */
export function sheetOutMs(left: number, most: number = LEAVE_MS.sheet): number {
  return Math.round(Math.min(most, Math.max(most * 0.64, (left / 640) * most)));
}

// ------------------------------------------------------------------------------------------------ playing

const animates = (el: Element | null | undefined): el is HTMLElement => !!el && typeof (el as HTMLElement).animate === "function";

/** Whether anything may play now. */
const still = (): boolean => reducedMotion();

function token(name: string, fallback: string): string {
  try {
    return getComputedStyle(document.documentElement).getPropertyValue(name).trim() || fallback;
  } catch {
    return fallback;
  }
}
const spring = (): string => token("--u-ease-spring", EASE_SPRING);
const arriving = (): string => token("--u-ease", EASE_ARRIVE);

/** What plays on an element, by what it is for: one of each at a time. */
const running = new WeakMap<Element, Map<string, Animation>>();

function halt(el: Element, slot: string): void {
  const a = running.get(el)?.get(slot);
  if (!a) return;
  running.get(el)!.delete(slot);
  try {
    a.cancel();
  } catch {
    /* gone */
  }
}

/** Plays `frames` on `el` in its `slot`, whatever played there cut short, and drops it at its end; `done` runs once either way. */
function play(el: Element, slot: string, frames: Keyframe[], opts: { duration: number; easing?: string; delay?: number; pseudoElement?: string }, done?: () => void): Animation | null {
  if (!animates(el)) return null;
  halt(el, slot);
  let a: Animation;
  try {
    a = el.animate(frames, { ...opts, id: MOTION_ID, fill: "none" });
  } catch {
    done?.();
    return null;
  }
  const slots = running.get(el) ?? new Map<string, Animation>();
  running.set(el, slots.set(slot, a));
  let ended = false;
  const end = () => {
    if (ended) return;
    ended = true;
    if (slots.get(slot) === a) slots.delete(slot);
    done?.();
  };
  a.onfinish = end;
  a.oncancel = end;
  return a;
}

// ------------------------------------------------------------------------------------------------ the hand

let hand: { at: number; el: Element | null; touch: boolean } = { at: -Infinity, el: null, touch: false };

/** Whether a change now answers the member's own press or key. */
export function handled(ms = HAND_MS, at = now()): boolean {
  return at - hand.at <= ms;
}
/** The member's press or key, said to the engine (its own listeners; a test's). */
export function noteHand(el: Element | null, touch = false, at = now()): void {
  hand = { at, el, touch };
}

/** What the member's hand was last on. */
export const handEl = (): Element | null => hand.el;

/** What a press works: the hand on any part of it is on it. */
const CONTROL = "button, [role=button], [role=switch], [role=menuitem], [role=menuitemradio], [role=menuitemcheckbox], [role=radio], [role=checkbox], [role=tab], a[href], summary, label";
/** Whether the hand is in `el`, or on what holds it (a list that keeps the focus itself and moves its choice by the arrows). */
const handIn = (el: Element): boolean => !!hand.el && (el.contains(hand.el) || hand.el.contains(el));
function handOn(el: Element): boolean {
  // A label's words press what it holds, or what it names.
  return handIn(el.closest("label") ?? el.closest(CONTROL) ?? el) || (hand.el?.closest("label") as HTMLLabelElement | null | undefined)?.control === el;
}

// ------------------------------------------------------------------------------------------------ a choice's fill, gliding

/** The controls whose picked choice wears a fill. */
const TRACKS = ".u-seg, .seg, .aseg, .u-mp-views, .u-mp-spd, .lsp-sw, .skd, .atabs, .um-int-tabs, .ab-seg";
/** The ones whose picked choice wears a line under it. */
const LINES = ".mbi-tabs";
/** Those whose own code already ticks under the finger as the choice changes. */
const OWN_TICK = ".u-mp-views, .mbi-tabs, .ags-seg";
/** How far a line's layer stands out of its track, whose edge the line is drawn on; a fill's is the track's own size. */
const LINE_OUT = 2;

/**
 * A box as it is once its element's own `scale` (as computed) is let go of: a tile or a chip pressed under a finger is still
 * springing back as what it opened is drawn, and what goes to it goes to the size it comes to rest at.
 */
export function unpressed(r: Box, scale: string | null | undefined): Box {
  const [x = 1, y = x] = (scale ?? "").split(" ").map(parseFloat).filter((n) => n > 0);
  if (x === 1 && y === 1) return { top: r.top, left: r.left, width: r.width, height: r.height };
  const [width, height] = [r.width / x, r.height / y];
  return { top: r2(r.top - (height - r.height) / 2), left: r2(r.left - (width - r.width) / 2), width: r2(width), height: r2(height) };
}

/**
 * The painted box of a choice: its own, less a clear border or padding kept for the finger (`background-clip`: a segment's
 * `padding-box`, a dock tab's `content-box`), and without its press.
 */
function painted(el: Element, cs: CSSStyleDeclaration): Box {
  const r = unpressed(el.getBoundingClientRect(), cs.scale);
  const content = cs.backgroundClip === "content-box";
  if (!content && cs.backgroundClip !== "padding-box") return r;
  const px = (v: string): number => parseFloat(v) || 0;
  const [t, e, b, s] = [
    px(cs.borderTopWidth) + (content ? px(cs.paddingTop) : 0),
    px(cs.borderRightWidth) + (content ? px(cs.paddingRight) : 0),
    px(cs.borderBottomWidth) + (content ? px(cs.paddingBottom) : 0),
    px(cs.borderLeftWidth) + (content ? px(cs.paddingLeft) : 0),
  ];
  return { top: r.top + t, left: r.left + s, width: r.width - s - e, height: r.height - t - b };
}

/** Transitions of `el`'s own on its fill (and of the layer it may draw it on, `::before`), over: it reads as it comes to be. */
function settleFill(el: Element): void {
  for (const a of el.getAnimations?.({ subtree: true }) ?? []) {
    const p = (a as Partial<CSSTransition>).transitionProperty;
    const on = a.effect as KeyframeEffect | null;
    if (p && on?.target === el && (on.pseudoElement ? p === "opacity" : p.startsWith("background"))) a.finish();
  }
}

/**
 * The picked choice's fill (or line) goes from `from` to `to` over its track, rather than jumping: a layer the size of
 * the track (`[data-u-glide]::before`, motion.css) cut to the fill's shape, the cut alone moving, so a pill stays a pill
 * whatever the two choices' widths. The choice's own fill steps aside meanwhile and is back, in the same place, at the
 * end. Pressed again part way, it goes on from where it is. It comes to rest and never past it: the fill is 2px off the
 * track's end, and on a phone's wide control a spring's hundredth would lay it over the rim.
 */
export function glide(track: HTMLElement, from: Element, to: Element): void {
  if (still() || !animates(track)) return;
  const line = track.matches(LINES);
  // A track scrolled sideways: a layer its own size would scroll with it, cut at the first screenful. The fill crosses it
  // as a list's mark does, on a layer the size of the choice.
  if (track.scrollWidth > track.clientWidth + 1 && /auto|scroll/.test(getComputedStyle(track).overflowX)) {
    if (!line && to instanceof HTMLElement) glideMark(track, placeIn(track, from), to, { from });
    return;
  }
  const at = readInset(running.get(track)?.has("glide") ? getComputedStyle(track, "::before").clipPath : null);
  halt(track, "glide");
  // Its mark off first: under it the choice's own fill is stood aside, and would read as none.
  delete track.dataset.uGlide;
  settleFill(to);
  const cs = getComputedStyle(to, line ? "::after" : null);
  if (clear(cs.backgroundColor)) return;
  const t = track.getBoundingClientRect();
  if (!t.width || !t.height) return;
  const out = line ? LINE_OUT : 0;
  const over: Box = { top: t.top + track.clientTop - out, left: t.left + track.clientLeft - out, width: track.clientWidth + 2 * out, height: track.clientHeight + 2 * out };
  const boxOf = (el: Element): Box => {
    if (!line) return painted(el, getComputedStyle(el));
    const r = el.getBoundingClientRect();
    const h = parseFloat(cs.height) || 2;
    return { top: r.bottom - (parseFloat(cs.bottom) || 0) - h, left: r.left, width: r.width, height: h };
  };
  const end = boxOf(to);
  const start = at ?? sidesOf(boxOf(from), over);
  const stop = sidesOf(end, over);
  if (start.every((n, i) => Math.abs(n - stop[i]!) < 0.5)) return;
  const radius = r2(Math.min(parseFloat(cs.borderTopLeftRadius) || 0, end.height / 2));
  track.style.setProperty("--_glide", cs.backgroundColor);
  track.dataset.uGlide = line ? "line" : "fill";
  if (getComputedStyle(track).position === "static") track.dataset.uGlideAt = "";
  const a = play(track, "glide", [{ clipPath: insetOf(start, radius) }, { clipPath: insetOf(stop, radius) }], { duration: GLIDE_MS, easing: token("--u-ease-settle", EASE_SETTLE), pseudoElement: "::before" }, () => {
    // Cut short by the next glide of the same track, which has marked it for itself by now: left to it.
    if (running.get(track)?.has("glide")) return;
    track.style.removeProperty("--_glide");
    delete track.dataset.uGlide;
    delete track.dataset.uGlideAt;
  });
  if (!a) delete track.dataset.uGlide;
}

// ------------------------------------------------------------------------------------------------ the mark of the place open

/** A mark on its way: what it is drawn on, whom it goes to, and from where to where (in its list's own content). */
interface Flight {
  parts: HTMLElement[];
  /** What hides the end of the row's name meanwhile, in its actions: painted with all that is under them. */
  plate: HTMLElement | null;
  to: HTMLElement;
  start: Box;
  end: Box;
  anim: Animation | null;
}
const flights = new WeakMap<Element, Flight>();

/** The box `p` of the way from `a` to `b`. */
export const along = (a: Box, b: Box, p: number): Box => {
  const at = (k: keyof Box): number => r2(a[k] + (b[k] - a[k]) * p);
  return { top: at("top"), left: at("left"), width: at("width"), height: at("height") };
};
const alike = (a: Box, b: Box): boolean => (["top", "left", "width", "height"] as const).every((k) => Math.abs(a[k] - b[k]) < 0.5);

/**
 * Where a mark sets out from, when the row it leaves is scrolled out of sight: just past the edge it is beyond, so that it
 * comes in over that edge, cut by the list's own scroller, and never crosses screens of rows no one sees.
 */
export function reined(from: Box, view: Box): Box {
  const hold = (v: number, least: number, most: number): number => r2(Math.max(least, Math.min(most, v)));
  return { ...from, top: hold(from.top, view.top - from.height, view.top + view.height), left: hold(from.left, view.left - from.width, view.left + view.width) };
}

/** The fade a row's actions begin with (px): narrower than that, they are not shown. */
export const PLATE_FADE = 12;

/** The least box that holds both. */
export function around(a: Box, b: Box): Box {
  const [top, left] = [Math.min(a.top, b.top), Math.min(a.left, b.left)];
  return { top, left, width: r2(Math.max(a.left + a.width, b.left + b.width) - left), height: r2(Math.max(a.top + a.height, b.top + b.height) - top) };
}

/**
 * On a screen of fewer device pixels to one than this, Chrome smooths a scrolling list's words in colour, and only those
 * drawn straight on an opaque layer: a mark moved by its `translate` is a layer of its own, and every word over it turns
 * grey until it lands. There the mark is one still box round its whole way, and its `clip-path` alone moves (as a choice's
 * fill, `glide`): nothing is lifted off the list. At more, a list that scrolls has grey words anyway, and the compositor
 * moves the mark whatever the page is busy with. (Not told apart: a page zoomed to 150% on a screen of one to one, and a
 * list too short to scroll. Their words can still turn grey on the way.)
 */
export const COLOURED_UNDER = 1.5;

/** How a mark goes from `start` to `end`: the box its layer has, and what of it moves. `cut`: by its `clip-path` alone. */
export function markWay(start: Box, end: Box, radius: number, cut: boolean): { box: Box; radius: number; frames: [Keyframe, Keyframe] } {
  if (cut) {
    const box = around(start, end);
    return { box, radius: 0, frames: [{ clipPath: insetOf(sidesOf(start, box), radius) }, { clipPath: insetOf(sidesOf(end, box), radius) }] };
  }
  const one = Math.abs(start.width - end.width) < 0.5 && Math.abs(start.height - end.height) < 0.5;
  const box = { top: end.top, left: end.left, width: Math.max(start.width, end.width), height: Math.max(start.height, end.height) };
  const shape = (b: Box): Keyframe => (one ? {} : { clipPath: insetOf([0, r2(box.width - b.width), r2(box.height - b.height), 0], radius) });
  return { box, radius: one ? radius : 0, frames: [{ translate: `${r2(start.left - end.left)}px ${r2(start.top - end.top)}px`, ...shape(start) }, { translate: "0px 0px", ...shape(end) }] };
}

/** Where what `el` paints stands in `list`'s own content, whatever it is scrolled to. */
export function placeIn(list: HTMLElement, el: Element): Box {
  const r = painted(el, getComputedStyle(el));
  const l = list.getBoundingClientRect();
  return { top: r2(r.top - l.top - list.clientTop + list.scrollTop), left: r2(r.left - l.left - list.clientLeft + list.scrollLeft), width: r2(r.width), height: r2(r.height) };
}

/** The row a mark was going to is its own again, and so are its actions. */
function bare(f: Flight): void {
  f.plate?.remove();
  f.plate = null;
  delete f.to.dataset.uMarked;
}

/** Ends the mark on its way over `list`, if it is still `f`: its layers go, and its row wears its own fill again. */
function land(list: HTMLElement, f = flights.get(list)): void {
  if (!f || flights.get(list) !== f) return;
  flights.delete(list);
  for (const p of f.parts) p.remove();
  delete list.dataset.uMarking;
  bare(f);
  // At once, in the same colour and the same place: a fade in (the hover lift's, on a rail tile) would blink here.
  settleFill(f.to);
}

/**
 * No row of `list` is the place open any more: a mark still on its way to one stops where it is and goes as softly as a
 * row's own fill does, never on to a row that is not open. That row is given back at once.
 */
export function dropMark(list: HTMLElement): void {
  const f = flights.get(list);
  if (!f) return;
  f.anim?.pause();
  bare(f);
  for (const p of f.parts) play(p, "gone", [{ opacity: 1 }, { opacity: 0 }], { duration: MARK_OUT_MS, easing: "linear" }, () => land(list, f));
}

/**
 * The mark of the place open (a row's fill in a list, the rail's tile with its bar, the dock's pill) goes from `was`
 * to `to`, rather than jumping. A list is no track (`glide`, above): it scrolls, its rows come and go and differ in height,
 * so the mark is a layer in the list's own content and under every row's words, moved by its `translate` (and cut by a
 * `clip-path` only between two sizes), or by its cut alone (`COLOURED_UNDER`). It scrolls with the rows, is cut where they
 * are, and takes no press. The row gone to stands its own fill aside, and is back in it at the end. Asked again part way,
 * it goes on from where it is.
 *
 * `from`: the row it leaves, whose fill goes with it. `under`: what the row gone to wore under the pointer, kept until
 * the mark has come over it: a row pressed never goes bare first, nor dims while the mark is still rows away. `plate`: what
 * stands over that row's end and hides its words there (a thread's actions), painted in the row's own tone. A plate of one
 * tone would show against a mark half over it, so meanwhile it is painted with what is under it, the mark on its way too
 * (motion.css, `data-u-mark="plate"`). Never a mask on the row itself: words under one lose their colour.
 */
export function glideMark(list: HTMLElement, was: Box, to: HTMLElement, how: { from?: Element | null; under?: string | null; plate?: HTMLElement | null } = {}): boolean {
  if (still() || !animates(list) || !animates(to)) return false;
  // Windows' High Contrast paints the place open itself: a layer of ours would be the page's own colour there.
  if (typeof matchMedia === "function" && matchMedia("(forced-colors: active)").matches) return false;
  const flying = flights.get(list);
  const share = flying?.anim?.effect?.getComputedTiming().progress;
  const at = flying ? (typeof share === "number" ? along(flying.start, flying.end, share) : flying.end) : was;
  if (flying) {
    halt(flying.parts[0]!, "mark");
    land(list, flying);
  }
  if (how.from?.isConnected) settleFill(how.from);
  settleFill(to);
  const own = getComputedStyle(to);
  // Some rows draw their fill on a layer of their own.
  const cs = clear(own.backgroundColor) ? getComputedStyle(to, "::before") : own;
  const ink = cs.backgroundColor;
  if (clear(ink)) return false;
  const end = placeIn(list, to);
  const start = reined(at, { top: list.scrollTop, left: list.scrollLeft, width: list.clientWidth, height: list.clientHeight });
  if (!end.width || !end.height || alike(start, end)) return false;
  const corner = cs.borderTopLeftRadius;
  const radius = r2(Math.min(corner.endsWith("%") ? (parseFloat(corner) / 100) * end.height : parseFloat(corner) || 0, end.height / 2));
  const layer = (into: HTMLElement, kind: string, at: Box, colour: string, round: number): HTMLElement => {
    const el = document.createElement("span");
    el.dataset.uMark = kind;
    el.setAttribute("aria-hidden", "true");
    el.style.cssText = `top:${at.top}px;left:${at.left}px;width:${at.width}px;height:${at.height}px;background-color:${colour}${round ? `;border-radius:${round}px` : ""}`;
    into.append(el);
    return el;
  };
  // (The rail's mark has a bar beside it, drawn from its box, so it is moved with the box at any scale: the most there is to
  // turn grey over it is a tile's one letter.)
  const way = markWay(start, end, radius, devicePixelRatio < COLOURED_UNDER && !list.matches(".rail"));
  const rest = !clear(how.under) ? layer(list, "under", end, how.under!, radius) : null;
  const mark = layer(list, "mark", way.box, ink, way.radius);
  const f: Flight = { parts: rest ? [mark, rest] : [mark], plate: null, to, start, end, anim: null };
  flights.set(list, f);
  list.dataset.uMarking = getComputedStyle(list).position === "static" ? "at" : "";
  to.dataset.uMarked = "";
  const time = { duration: MARK_MS, easing: token("--u-ease-settle", EASE_SETTLE) };
  let over: HTMLElement | null = null;
  // (On a touch screen they are kept for a reader alone, a pixel wide.)
  if (how.plate && how.plate.offsetWidth > PLATE_FADE) {
    to.dataset.uMarked = "plate";
    const at = placeIn(list, how.plate);
    f.plate = document.createElement("span");
    f.plate.dataset.uMark = "plate";
    f.plate.setAttribute("aria-hidden", "true");
    if (rest) f.plate.style.backgroundColor = how.under!;
    over = layer(f.plate, "over", { ...way.box, top: r2(way.box.top - at.top), left: r2(way.box.left - at.left) }, ink, way.radius);
    how.plate.prepend(f.plate);
  }
  settleFill(to);
  f.anim = play(mark, "mark", way.frames, time, () => land(list, f));
  if (over && f.anim) play(over, "mark", way.frames, time);
  if (!f.anim) land(list, f);
  return !!f.anim;
}

// ------------------------------------------------------------------------------------------------ a screen come to

/** A screen, or a part of one, just gone to: how long it takes to be whole, and to be in its place. */
export const VIEW_MS = { seen: 110, still: 150 } as const;
/** How much of it is there on its first frame: enough that two screens much alike never blink between them. */
export const VIEW_FROM = 0.5;

/**
 * A screen just gone to comes up in its place, whole in a tenth of a second and live from the first frame. `from`: the
 * few px it settles by, from the side its mark went to (none: it only comes up).
 */
export function arriveView(el: Element, from: { x: number; y: number } = { x: 0, y: 0 }): void {
  if (still()) return;
  play(el, "seen", [{ opacity: VIEW_FROM }, { opacity: 1 }], { duration: VIEW_MS.seen, easing: "linear" });
  if (from.x || from.y) play(el, "place", [{ translate: `${from.x}px ${from.y}px` }, { translate: "0px 0px" }], { duration: VIEW_MS.still, easing: token("--u-ease-settle", EASE_SETTLE) });
}

// ------------------------------------------------------------------------------------------------ an icon, a mark

/** The controls that turned to a tick lately: turned back by themselves, they fade rather than jump. */
const turned = new WeakMap<Element, number>();
/** When the last of them did: past `TURN_BACK_MS` of it none has a turn back to wait for, whatever changes on the page. */
let turnedLast = -Infinity;
const TURN_BACK_MS = 4000;

/** An icon that became another in place (Copy to a tick, an eye to a closed one): it comes up into its place. */
function swapIcon(svg: Element | null): void {
  const c = svg?.closest(CONTROL);
  if (!svg || !c) return;
  if (handled(1500) && handOn(svg)) {
    turnedLast = now();
    turned.set(c, turnedLast);
    play(svg, "swap", [{ scale: 0.6, opacity: 0 }, { opacity: 1, offset: 0.5 }, { scale: 1, opacity: 1 }], { duration: SWAP_MS, easing: spring() });
  } else if (now() - (turned.get(c) ?? -Infinity) < TURN_BACK_MS) {
    turned.delete(c);
    play(svg, "swap", [{ opacity: 0 }, { opacity: 1 }], { duration: SWAP_MS, easing: "linear" });
  }
}

/**
 * A mark just made (a choice taken, a box ticked): it is pressed in as its fill comes, and springs back. From the size it
 * has, as most marks stood there before they were taken (an empty ring, a tick to approve by): one that began small would
 * shrink in one frame first.
 */
export function pop(el: Element | null | undefined): void {
  if (!el || still()) return;
  play(el, "pop", [{ scale: 1, easing: token("--u-ease-tactile", EASE_TACTILE) }, { scale: 0.82, offset: 0.25, easing: spring() }, { scale: 1 }], { duration: LAND_MS });
}

/** How far a beat swells: a place gone to (an icon), a count that went up (small, so more of it). */
export const BEAT = { place: 1.08, count: 1.16 } as const;
/**
 * A count that went up, or a place just gone to: one small beat. It only swells, from the size it has: the finger that
 * pressed a place still has it small (its own press, dock.css) and lets go of it meanwhile, so a beat that began smaller
 * would drop it further in one frame first.
 */
export function beat(el: Element | null | undefined, to: number = BEAT.place): void {
  if (!el || still()) return;
  play(el, "beat", [{ scale: 1, easing: "cubic-bezier(0.3, 0, 0.3, 1)" }, { scale: to, offset: 0.4, easing: "cubic-bezier(0.4, 0, 0.2, 1)" }, { scale: 1 }], { duration: 300 });
}

/** Something new in its place (a count's first, a chip): it comes up where it stands. */
export function arrive(el: Element | null | undefined): void {
  if (!el || still()) return;
  play(el, "arrive", [{ scale: 0.8, opacity: 0 }, { opacity: 1, offset: 0.5 }, { scale: 1, opacity: 1 }], { duration: SWAP_MS, easing: spring() });
}

// ------------------------------------------------------------------------------------------------ a message sent

/** Messages whose arrival was shown: once each, whatever draws them again. */
const shown = new Set<string>();
/** When a bubble that stood for a message (its files going up) gave its place to it. */
let relayed = -Infinity;
/** Said as such a bubble goes: the message drawn in its place has arrived already. */
export function relaySent(at = now()): void {
  relayed = at;
}

/**
 * The bubble of a message just sent grows out of the composer's corner. Once for each message, only as the member sends it
 * (`sentAt`, ms since the epoch, and their own press or key a moment ago: a contact's words handed to a turn wait there
 * too, and did not come from the composer): a pending message drawn again by a scroll, a thread come back to or a page opened later
 * stands as it is. It only ever grows (never pushed down first), so the thread's end stays where the scroll holds it.
 */
export function arriveSent(el: Element, id: string, sentAt: number, clock = Date.now()): void {
  if (shown.has(id)) return;
  shown.add(id);
  if (shown.size > 200) shown.delete(shown.values().next().value!);
  if (clock - sentAt > 1500 || !handled(1500) || now() - relayed < 400 || still()) return;
  const rtl = !!el.closest("[dir=rtl]");
  const transformOrigin = rtl ? "0% 100%" : "100% 100%";
  play(
    el,
    "sent",
    [
      { transformOrigin, scale: 0.94, opacity: 0 },
      { transformOrigin, opacity: 1, offset: 0.45 },
      { transformOrigin, scale: 1, opacity: 1 },
    ],
    { duration: SENT_MS, easing: arriving() },
  );
}

/** Send's arrow goes up and a new one comes from below, once the words have gone. */
function launch(form: Element): void {
  const icon = form.querySelector(".snd > svg");
  if (!icon) return;
  const field = form.querySelector(".rte");
  if (!field || field.hasAttribute("data-empty")) return;
  requestAnimationFrame(() => {
    // Refused (no hub, nothing to send): the words are still there, and so is the arrow.
    if (!icon.isConnected || !field.hasAttribute("data-empty") || still()) return;
    play(
      icon,
      "launch",
      [
        { translate: "0 0", opacity: 1, easing: "cubic-bezier(0.4, 0, 1, 1)" },
        { translate: "0 -8px", opacity: 0, offset: 0.36 },
        { translate: "0 8px", opacity: 0, offset: 0.37, easing: arriving() },
        { translate: "0 0", opacity: 1 },
      ],
      { duration: LAUNCH_MS },
    );
  });
}

// ------------------------------------------------------------------------------------------------ a fold

/** Where nothing around a fold is moved: the transcript places its own turns (virtual.ts), read from their boxes. */
const PLACED = ".msgs";
/** A fold never moves anything past these: a window of its own, the frame. */
const EDGE = ".app, .u-sheet, .pdr, .pcf, [popover], dialog, body";
const FOLD_ITEMS = 60;
const FOLD_ROWS = 400;
/** What opens over the page (a menu, a list, a panel) makes no room: not a fold. */
const FOLDS = "[aria-expanded]:not([aria-haspopup], [role=combobox], input), summary";
/** Rows whose name opens them and whose chevron only folds them (a sub-wiki's): one fold, whichever of the two is pressed. */
const NAMED_FOLDS = ".wk-nr, .wk-shr";

interface FoldSeen {
  trigger: HTMLElement;
  at: number;
  /** What stands around it and where it stood on screen, its own line first. */
  items: Array<[HTMLElement, number]>;
  /** Every element beside it then: what is not among them after is what it showed. */
  beside: Set<Element>;
  parents: Element[];
  calm: boolean;
}
let fold: FoldSeen | null = null;

/** Whether it scrolls now (a box cut only sideways computes to `auto` downward too). */
const scrolls = (el: Element): boolean => el.scrollHeight > el.clientHeight + 1 && /auto|scroll/.test(getComputedStyle(el).overflowY);

/** What stands around a fold, read as it is pressed: up to its scroller (or its window), a screenful past the edges. */
function seeFold(trigger: HTMLElement): FoldSeen {
  const items: Array<[HTMLElement, number]> = [[trigger, trigger.getBoundingClientRect().top]];
  const seen: FoldSeen = { trigger, at: now(), items, beside: new Set([trigger]), parents: [], calm: !!trigger.closest(PLACED) };
  const reach = window.innerHeight;
  for (let n: Element = trigger, up = 0; up < 12; up++) {
    const p = n.parentElement;
    if (!p || n.matches(EDGE)) break;
    seen.parents.push(p);
    // A list whose rows close and open their own gaps (N9b's reflow) moves them itself; one too long to read is left.
    if (p.hasAttribute("data-reflow") || p.childElementCount > FOLD_ROWS) seen.calm = true;
    for (const s of p.children) {
      seen.beside.add(s);
      if (s === n || seen.calm) continue;
      // Rows a list places by their measured boxes (`<Windowed>`): moved, they would be measured wrong.
      if (s.hasAttribute("data-spacer")) {
        seen.calm = true;
        continue;
      }
      const r = s.getBoundingClientRect();
      if (!(r.height || r.width) || r.bottom < -reach || r.top > 2 * reach) continue;
      if (items.length < FOLD_ITEMS && animates(s)) items.push([s, r.top]);
    }
    if (scrolls(p)) break;
    n = p;
  }
  return seen;
}

/** What a fold showed: the body it names and whatever else is new beside it (the folds that go with a half). */
function bodiesOf(f: FoldSeen): HTMLElement[] {
  const named = f.trigger.getAttribute("aria-controls");
  const el = named ? document.getElementById(named) : null;
  const near = f.trigger.tagName === "SUMMARY" ? [...(f.trigger.parentElement?.children ?? [])].filter((e) => e !== f.trigger) : f.parents.slice(0, 5).flatMap((p) => [...p.children].filter((e) => !f.beside.has(e)));
  const all = [...new Set([el, ...near])];
  const ok = (e: Element | null): e is HTMLElement => animates(e) && !e.contains(f.trigger) && e.getClientRects().length > 0 && !/fixed|absolute/.test(getComputedStyle(e).position);
  return all.filter(ok).filter((e, _, those) => !those.some((o) => o !== e && o.contains(e))).slice(0, 8);
}

/**
 * A fold opened or closed: its room is made or taken at once in the layout, and what stands around it glides from where
 * it was, the body uncovered in step. In a list that places its own rows the body alone fades in.
 */
function playFold(f: FoldSeen, open: boolean): void {
  const dy = new Map<HTMLElement, number>();
  if (!f.calm) {
    for (const [el] of f.items) halt(el, "fold");
    for (const [el, top] of f.items) if (el.isConnected) dy.set(el, r2(top - el.getBoundingClientRect().top));
  }
  const far = Math.max(0, ...[...dy.values()].map(Math.abs));
  // Further than the window is tall: gone from sight or come from nowhere, not moved.
  const glides = far >= 1 && far <= window.innerHeight;
  const ease = arriving();
  let next: Edge | null = null;
  if (glides) {
    for (const [el, d] of dy) {
      if (Math.abs(d) < 1) continue;
      if (!next && el !== f.trigger && f.trigger.compareDocumentPosition(el) & Node.DOCUMENT_POSITION_FOLLOWING) next = { at: el.getBoundingClientRect().top, dy: d };
    }
    for (const [el, d] of dy) {
      if (Math.abs(d) < 1) continue;
      // A long list that draws only what is in view read its place part way: told to look again at the end.
      play(el, "fold", [{ translate: `0 ${d}px` }, { translate: "0 0" }], { duration: FOLD_MS, easing: ease }, el.querySelector("[data-spacer]") ? () => look(el) : undefined);
    }
  }
  if (!open) return;
  const moved = glides ? (dy.get(f.trigger) ?? 0) : 0;
  const head: Edge | null = moved ? { at: f.trigger.getBoundingClientRect().bottom - moved, dy: moved } : null;
  for (const body of bodiesOf(f)) {
    if (head || next) {
      const [top, foot] = uncover(body.getBoundingClientRect(), head, next);
      // Past its sides nothing is cut: a row's hover ground or a chip's shade may stand out of it.
      play(body, "body", [{ clipPath: insetOf([top, -24, foot, -24]), opacity: 0 }, { opacity: 1, offset: 0.6 }, { clipPath: insetOf([0, -24, 0, -24]), opacity: 1 }], { duration: FOLD_MS, easing: ease });
    } else play(body, "body", [{ translate: "0 -4px", opacity: 0 }, { translate: "0 0", opacity: 1 }], { duration: FOLD_MS, easing: ease });
  }
}

/** Has the lists in `el` that draw only what is in view look again at what is: as a scroll that went nowhere does. */
function look(el: Element): void {
  for (let p = el.parentElement; p; p = p.parentElement) if (scrolls(p)) return void p.dispatchEvent(new Event("scroll"));
}

// ------------------------------------------------------------------------------------------------ the sidebar's room

/** A bar as wide as its pane is moved by what it holds (its name goes, its tools stay put); a column's own, whole. */
const BARS = ".thh, .pgh, .mh, .u-bar";
/** The words of a part: the first box in it narrower than the pane, which says where its column stands. */
function wordsOf(part: Element, wide: number): Element {
  let at = part;
  for (let i = 0; i < 6 && at.getBoundingClientRect().width > wide - 48; i++) {
    const kids = [...at.children].filter((c) => c.getClientRects().length > 0 && c.getBoundingClientRect().height > 0);
    const kid = kids.find((c) => c.getBoundingClientRect().width <= wide - 48) ?? kids.find((c) => c.childElementCount > 0);
    if (!kid) break;
    at = kid;
  }
  return at;
}

/**
 * The frame's panes as the sidebar folds away or comes back. Called just before the change, in its own task: where the
 * panes stand is read now, and on the next frame, the change drawn, each part of a pane glides from where its words
 * stood to where they stand (a centred column by half the sidebar, a wide bar's name by all of it, its tools not at all).
 * A part whose words were laid out anew (a narrow window: another width) is where it is, unmoved; a bar's own are one
 * line, whatever room it gives them, and go with the edge they start from, but only with something under them: never a
 * name sliding alone over a page that did not. The sidebar, coming back, comes in from its edge.
 */
export function glidePanes(): void {
  const app = typeof document === "undefined" ? null : document.querySelector(".app.r27");
  if (!app || still() || typeof requestAnimationFrame !== "function") return;
  const drawn = (sel: string) => [...app.querySelectorAll<HTMLElement>(sel)].filter((p) => p.getClientRects().length > 0);
  const SIDE = ":scope > :is(.sh, .rail, .col, .sft)";
  const sideWas = new Set(drawn(SIDE));
  const rtl = app.matches("[dir=rtl], [dir=rtl] *");
  const start = (r: DOMRect): number => (rtl ? r.right : r.left);
  const was: Array<{ pane: Element; part: HTMLElement; words: Element; at: number; width: number; line: boolean }> = [];
  for (const pane of drawn(":scope > :is(.main, .th):not([data-parked])")) {
    const wide = pane.getBoundingClientRect().width;
    const bar = (c: Element): boolean => c.matches(BARS) && c.getBoundingClientRect().width > wide - 48;
    const parts = [...pane.children].flatMap((c) => {
      const line = bar(c);
      return (line ? [...c.children] : [c]).map((part) => ({ part, line }));
    });
    for (const { part, line } of parts.slice(0, 24)) {
      if (!animates(part) || !part.getClientRects().length) continue;
      const words = wordsOf(part, wide);
      const r = words.getBoundingClientRect();
      was.push({ pane, part, words, at: start(r), width: r.width, line });
    }
  }
  requestAnimationFrame(() => {
    const easing = token("--u-ease-nav", EASE_NAV);
    for (const { part } of was) halt(part, "pane");
    const moves = was.map(({ pane, part, words, at, width, line }) => {
      const r = words.getBoundingClientRect();
      return { pane, part, line, dx: words.isConnected && (line || Math.abs(r.width - width) <= 1) ? r2(at - start(r)) : 0 };
    });
    const gliding = new Set(moves.filter((m) => !m.line && Math.abs(m.dx) >= 2).map((m) => m.pane));
    for (const { pane, part, dx } of moves) if (Math.abs(dx) >= 2 && gliding.has(pane)) play(part, "pane", [{ translate: `${dx}px 0` }, { translate: "0 0" }], { duration: PANE_MS, easing });
    const from = rtl ? 16 : -16;
    for (const el of drawn(SIDE)) if (!sideWas.has(el)) play(el, "pane", [{ translate: `${from}px 0`, opacity: 0 }, { translate: "0 0", opacity: 1 }], { duration: PANE_MS, easing });
  });
}

// ------------------------------------------------------------------------------------------------ ways out

export type LeaveHow = keyof typeof LEAVE_MS;

/** What a picture of a part cannot carry: it would load, play or run again. Its box stands in for it. */
const LIVE = "iframe, video, audio, canvas, object, embed, model-viewer";
/** Except a canvas that says it is only a drawing (`data-u-pic`): what is on it is copied with it. */
const DRAWING = "canvas[data-u-pic]";
/**
 * A field that holds a secret, by any of the marks one carries; and by how it is drawn (`secret`). Every field of a kept
 * secret or a card (`.vf-in`) is one: a card's number and a secret its eye shows are drawn plain, with nothing on them to
 * say so. Only a field its own form says is plain (`data-u-plain`: its label, its name) is not.
 */
const SECRET = "[type=password], [data-1p-ignore], [data-lpignore], [data-form-type], .um-secret-in, .us-secret, .vf-in:not([data-u-plain]), [class*=secret]";
/** Whether a field's value is a secret's: never copied into a picture, whatever is on screen. */
function secret(field: Element): boolean {
  const drawn = getComputedStyle(field).getPropertyValue("-webkit-text-security");
  return field.matches(SECRET) || (!!drawn && drawn !== "none");
}
/** Past this many elements a picture costs more than it shows (a phone's copy of them, a frame): its ground alone. */
const PICTURE_MAX = { fine: 2500, coarse: 1200 } as const;
const pictureMax = (): number => (typeof matchMedia === "function" && matchMedia("(pointer: coarse)").matches ? PICTURE_MAX.coarse : PICTURE_MAX.fine);
/**
 * What ties an element to the page, or says what it is: off every part of a picture. Its role too: what asks the page
 * whether a menu or a dialog is open (whose Escape is it?) must not find one in what has already closed.
 */
const TIES = ["id", "name", "for", "autofocus", "tabindex", "role", "aria-modal", "aria-labelledby", "aria-describedby", "aria-controls", "aria-live", "data-autofocused"];

let leaving: { parts: HTMLElement[]; timer: ReturnType<typeof setTimeout> } | null = null;

/** The picture going away now, gone at once. */
export function clearLeaving(): void {
  const l = leaving;
  leaving = null;
  if (!l) return;
  clearTimeout(l.timer);
  for (const p of l.parts) p.remove();
}

/** A picture of `el` as it stands in `box`: a copy that loads nothing, runs nothing, says nothing and carries no secret. */
export function picture(el: HTMLElement, box: DOMRect): { pic: HTMLElement; scrolled: Array<[Element, number, number]> } {
  const all = el.getElementsByTagName("*");
  const whole = all.length <= pictureMax();
  const cs = getComputedStyle(el);
  const pic = el.cloneNode(whole) as HTMLElement;
  const scrolled: Array<[Element, number, number]> = [];
  if (whole) {
    const copies = [...pic.getElementsByTagName("*")];
    for (let i = 0; i < copies.length; i++) {
      const from = all[i]!;
      const to = copies[i]!;
      if (from.scrollTop || from.scrollLeft) scrolled.push([to, from.scrollTop, from.scrollLeft]);
      for (const t of TIES) if (to.hasAttribute(t)) to.removeAttribute(t);
      if (from instanceof HTMLSelectElement) (to as HTMLSelectElement).selectedIndex = from.selectedIndex;
      if ((from instanceof HTMLInputElement || from instanceof HTMLTextAreaElement) && secret(from)) {
        const copy = to as HTMLInputElement | HTMLTextAreaElement;
        copy.removeAttribute("value");
        copy.value = "\u2022".repeat(Math.min(24, from.value.length));
      }
    }
    // After the walk above, which pairs the two by their place. A custom element is one that would start again too.
    for (let i = 0; i < copies.length; i++) {
      const to = copies[i]!;
      if (!to.matches(LIVE) && !to.localName.includes("-")) continue;
      if (to.matches(DRAWING)) {
        const from = all[i] as HTMLCanvasElement;
        if (from.width && from.height) (to as HTMLCanvasElement).getContext("2d")?.drawImage(from, 0, 0);
        continue;
      }
      const r = all[i]!.getBoundingClientRect();
      const place = document.createElement("div");
      place.className = to.getAttribute("class") ?? "";
      place.style.cssText = `width:${r.width}px;height:${r.height}px;flex:none`;
      to.replaceWith(place);
    }
  }
  for (const t of [...TIES, "aria-label", "data-slot", "data-open", "data-starting-style", "data-settled"]) pic.removeAttribute(t);
  pic.dataset.uLeave = "";
  pic.setAttribute("aria-hidden", "true");
  pic.setAttribute("inert", "");
  pic.setAttribute("popover", "manual");
  Object.assign(pic.style, {
    position: "fixed",
    inset: "auto",
    top: `${box.top}px`,
    left: `${box.left}px`,
    boxSizing: "border-box",
    width: `${box.width}px`,
    height: `${box.height}px`,
    minWidth: "0",
    minHeight: "0",
    maxWidth: "none",
    maxHeight: "none",
    margin: "0",
    padding: `${cs.paddingTop} ${cs.paddingRight} ${cs.paddingBottom} ${cs.paddingLeft}`,
    borderStyle: cs.borderTopStyle,
    borderWidth: `${cs.borderTopWidth} ${cs.borderRightWidth} ${cs.borderBottomWidth} ${cs.borderLeftWidth}`,
    borderColor: cs.borderTopColor,
    background: cs.backgroundColor,
    color: cs.color,
    transform: "none",
    translate: "none",
    scale: "none",
    opacity: "1",
    animation: "none",
    transition: "none",
    pointerEvents: "none",
  });
  return { pic, scrolled };
}

/** A drawing's copy, its paints and clips its own: left to the ids of the one copied, they go as that one is hidden. */
function drawing(from: SVGElement): SVGElement {
  const to = from.cloneNode(true) as SVGElement;
  const own = new Set([...to.querySelectorAll("[id]")].map((e) => e.id));
  if (!own.size) return to;
  for (const e of [to, ...to.querySelectorAll("*")]) {
    for (const a of [...e.attributes]) {
      const v = a.name === "id" ? (own.has(a.value) ? `${a.value}-tx` : a.value) : a.value.replace(/(^|url\(["']?)#([^"')\s]+)/g, (all, at: string, id: string) => (own.has(id) ? `${at}#${id}-tx` : all));
      if (v !== a.value) e.setAttributeNS(a.namespaceURI, a.name, v);
    }
  }
  return to;
}
/** What may stand in empty for all it holds, once wholly off the window: a box in the flow, never a cell or a run of words. */
const OFF_WINDOW = /^(DIV|SECTION|ARTICLE|LI|UL|OL|P|PRE|FIGURE|TABLE|DETAILS|H[1-6])$/;
/** A still keeps its ids, which some parts are styled by (a thread's title): it is put after the live screen in the page,
   so a look-up by id finds the live one. */
const STILL_TIES = TIES.filter((t) => t !== "id");
/** The most elements a still holds: past it the frame's ground alone. A phone's window shows a few hundred. */
const STILL_MAX = 1200;

/**
 * A still picture of `parts` of the phone's frame `app` as they stand now, for a move between two screens
 * (`shell/spatialTransition.ts`): a copy of the frame itself with the copies in it, so every rule that draws them draws
 * the picture too. Only what the window shows is copied, a box of the same size standing in for each part off it, so a
 * long thread costs what a short one does. Nothing in it loads, plays, takes a press, is read, or carries a secret.
 */
export function frameStill(app: HTMLElement, parts: readonly HTMLElement[]): { el: HTMLElement; settle(): void } {
  const w = window.innerWidth;
  const h = window.innerHeight;
  const scrolled: Array<[Element, number, number]> = [];
  let n = 0;
  const box = (to: HTMLElement, r: DOMRect) => {
    for (const [k, v] of [["box-sizing", "border-box"], ["width", `${r.width}px`], ["height", `${r.height}px`], ["min-height", "0"], ["flex", "none"]] as const) to.style.setProperty(k, v, "important");
  };
  /** `from` alone, with nothing in it and nothing that ties it to the page. */
  const untied = (from: Element): HTMLElement => {
    const to = from.cloneNode(false) as HTMLElement;
    for (const t of STILL_TIES) to.removeAttribute(t);
    return to;
  };
  const copy = (from: Element): Node | null => {
    if (++n > STILL_MAX) return null;
    if (from instanceof HTMLCanvasElement && from.matches(DRAWING)) {
      const to = untied(from) as HTMLCanvasElement;
      if (from.width && from.height) to.getContext("2d")?.drawImage(from, 0, 0);
      return to;
    }
    if (from.matches(LIVE) || from.localName.includes("-")) {
      const place = document.createElement("div");
      place.className = from.getAttribute("class") ?? "";
      box(place, from.getBoundingClientRect());
      return place;
    }
    if (from instanceof SVGElement) return drawing(from);
    const to = untied(from);
    if (from.scrollTop || from.scrollLeft) scrolled.push([to, from.scrollTop, from.scrollLeft]);
    if (from instanceof HTMLSelectElement) {
      to.append(...[...from.childNodes].map((o) => o.cloneNode(true)));
      (to as HTMLSelectElement).selectedIndex = from.selectedIndex;
      return to;
    }
    if ((from instanceof HTMLInputElement || from instanceof HTMLTextAreaElement) && secret(from)) {
      to.removeAttribute("value");
      (to as HTMLInputElement).value = "\u2022".repeat(Math.min(24, from.value.length));
      return to;
    }
    for (const c of from.childNodes) {
      if (c.nodeType === 3) {
        to.append(c.cloneNode());
        continue;
      }
      if (!(c instanceof Element)) continue;
      if (OFF_WINDOW.test(c.tagName)) {
        const r = c.getBoundingClientRect();
        if (r.height && (r.bottom <= 0 || r.top >= h || r.right <= 0 || r.left >= w)) {
          const gap = untied(c);
          box(gap, r);
          gap.style.visibility = "hidden";
          to.append(gap);
          n++;
          continue;
        }
      }
      const k = copy(c);
      if (!k) return null;
      to.append(k);
    }
    return to;
  };
  const el = untied(app);
  for (const t of ["id", "data-screen", "data-tx-peek", "data-tx-dock", "inert"]) el.removeAttribute(t);
  // The room the dock takes is the page's to say, and gone with the dock: the picture keeps what it had.
  el.style.setProperty("--u-dock", getComputedStyle(app).getPropertyValue("--u-dock"));
  el.classList.add("u-tx-frame");
  for (const part of parts) {
    const k = copy(part);
    if (k) el.append(k);
  }
  return {
    el,
    settle: () => {
      for (const [part, top, left] of scrolled) (part.scrollTop = top), (part.scrollLeft = left);
    },
  };
}

/** Whether a window is drawn, and not on its own way out (the library's `data-closed`). */
const stands = (el: HTMLElement): boolean => el.isConnected && !el.hasAttribute("data-closed") && el.getClientRects().length > 0 && getComputedStyle(el).visibility !== "hidden";

/**
 * Shows `el` going away: what closed is gone from the page at once (the focus back, the page under it live), and a
 * picture of it, that takes no press and is read by no one, leaves in its stead: a phone's sheet down off the foot, a
 * window or a floating panel back a little as it fades, a drawer toward its edge. Called while `el` is still as it was
 * drawn. A sheet the finger already pulled away is not shown leaving twice.
 */
export function leave(el: HTMLElement | null | undefined, how: LeaveHow, scrim?: HTMLElement | null): void {
  if (!el || !el.isConnected || !animates(el) || still()) return;
  const box = el.getBoundingClientRect();
  if (!box.width || !box.height || box.top >= window.innerHeight - 8 || box.bottom <= 0) return;
  const home = el.parentElement;
  if (!home) return;
  // Where it stood, and what that stood in: should its place go with it, the nearest that stays keeps the same rules.
  const homes: Element[] = [];
  for (let p: Element | null = home; p; p = p.parentElement) homes.push(p);
  clearLeaving();
  const { pic, scrolled } = picture(el, box);
  const parts: HTMLElement[] = [pic];
  let shade: HTMLElement | null = null;
  if (scrim?.isConnected) {
    const cs = getComputedStyle(scrim);
    shade = document.createElement("div");
    shade.dataset.uLeave = "scrim";
    shade.setAttribute("aria-hidden", "true");
    shade.setAttribute("inert", "");
    shade.setAttribute("popover", "manual");
    shade.style.cssText = `position:fixed;inset:0;width:auto;height:auto;margin:0;padding:0;border:0;pointer-events:none;background:${cs.backgroundColor};opacity:${cs.opacity}`;
    parts.unshift(shade);
  }
  const ms = how === "sheet" ? sheetOutMs(window.innerHeight - box.top) : LEAVE_MS[how];
  // The page's top layer, over what closed; in place, so the caller's own rules still draw it.
  const put = (into: Element) => {
    for (const p of parts) {
      into.append(p);
      try {
        p.showPopover?.();
      } catch {
        /* no top layer here: drawn over the page by its own order */
      }
    }
    for (const [part, top, left] of scrolled) (part.scrollTop = top), (part.scrollLeft = left);
  };
  put(home);
  const mine = { parts, timer: setTimeout(clearLeaving, ms + 200) };
  leaving = mine;
  const done = () => leaving === mine && clearLeaving();
  // Right after the change that closed it is written, before anything is drawn; and once more on the frame, for a place
  // that goes a turn later.
  const rehome = () => {
    if (leaving === mine && !pic.isConnected) put(homes.find((h) => h.isConnected) ?? document.body);
  };
  queueMicrotask(rehome);
  requestAnimationFrame(() => {
    // Still open after all, a frame on (its closing held back, or taken back at once): it is not leaving, and no picture
    // of it is drawn over it.
    if (leaving === mine && stands(el)) clearLeaving();
    else rehome();
  });
  const rtl = !!el.closest("[dir=rtl]");
  // What moves eases; what fades does so evenly (eased as the move is, a window is all but gone in two frames, its scrim
  // still there behind it). A sheet only moves, and its scrim clears in step with it, as it does under a finger's pull.
  const moves: Record<LeaveHow, Keyframe[] | null> = {
    sheet: [{ translate: "0 0" }, { translate: `0 ${Math.ceil(window.innerHeight - box.top + 8)}px` }],
    window: [{ scale: 1, translate: "0 0" }, { scale: 0.985, translate: "0 4px" }],
    drawer: [{ translate: "0 0" }, { translate: `${rtl ? -24 : 24}px 0` }],
    pop: [{ scale: 1 }, { scale: 0.985 }],
    fade: null,
  };
  const sheet = how === "sheet";
  const easing = sheet ? token("--u-ease-nav", EASE_NAV) : token("--u-ease-out", EASE_LEAVE);
  if (shade) play(shade, "fade", [{ opacity: getComputedStyle(shade).opacity }, { opacity: 0 }], { duration: ms, easing: sheet ? easing : "linear" });
  const move = moves[how];
  if (move) play(pic, "move", move, { duration: ms, easing }, sheet ? done : undefined);
  if (!sheet) play(pic, "fade", [{ opacity: 1 }, { opacity: 0 }], { duration: ms, easing: "linear" }, done);
}

// ------------------------------------------------------------------------------------------------ the page

const PICKED = ["aria-checked", "aria-selected"];

/** Whether the hand is on another choice of `to`'s own group: the arrows are pressed on the one they leave. */
const inGroup = (to: Element): boolean => !!hand.el && !!to.matches("[role=radio]") && !!to.closest("[role=radiogroup]")?.contains(hand.el);

/** A choice's choice changed: its fill glides; a mark in it lands. A switch's knob is the stylesheet's (motion.css). */
function picked(recs: MutationRecord[]): void {
  const on = recs.filter((r) => PICKED.includes(r.attributeName!) && r.oldValue !== "true" && (r.target as Element).getAttribute(r.attributeName!) === "true");
  const off = recs.filter((r) => PICKED.includes(r.attributeName!) && r.oldValue === "true" && (r.target as Element).getAttribute(r.attributeName!) !== "true");
  for (const { target } of on) {
    const to = target as HTMLElement;
    if (to.getAttribute("role") === "switch") continue;
    const track = to.closest<HTMLElement>(`${TRACKS}, ${LINES}`);
    const from = off.find((r) => track?.contains(r.target))?.target as Element | undefined;
    if (track && from) {
      // The hand anywhere on the track: the arrows are pressed on the choice they leave.
      if (!handIn(track)) continue;
      glide(track, from, to);
      if (hand.touch && !track.matches(OWN_TICK)) hapticTick();
    } else if (!track && to.matches("[role=checkbox], [role=radio], [role=menuitemradio], [role=menuitemcheckbox]") && (handOn(to) || inGroup(to))) pop(to.querySelector("svg"));
  }
  for (const { target, attributeName } of [...on, ...off]) {
    const sw = target as HTMLElement;
    if (attributeName !== "aria-checked" || sw.getAttribute("role") !== "switch" || !handOn(sw)) continue;
    if (hand.touch) hapticTick();
  }
}

/**
 * Listens for the member's hand and for what it changes, over the whole page. One observer of five attributes, and
 * nothing done for a change no hand made: a turn streaming in costs it a time compared. Returns its stop.
 */
export function startMotion(doc: Document = document): () => void {
  const root = doc.documentElement;
  // A test that asked for no motion gets none from the stylesheet either (motion.css).
  const g = globalThis as { __PILL_TEST__?: unknown; __PILL_MOTION__?: unknown };
  if (g.__PILL_TEST__ === true && g.__PILL_MOTION__ !== true) root.dataset.uStill = "";
  const elOf = (e: Event) => (e.target instanceof Element ? e.target : null);
  const down = (e: PointerEvent) => noteHand(elOf(e), e.pointerType === "touch");
  const key = (e: KeyboardEvent) => {
    if (!e.isComposing) noteHand(elOf(e), false);
  };
  const click = (e: Event) => {
    const el = elOf(e);
    // A click with no press of its own before it (a screen reader's, a voice's) is a hand's too, though none felt.
    if (!handled()) noteHand(el, false);
    else if (el && !hand.el?.isConnected) hand.el = el;
    else if (el && !handOn(el)) noteHand(el, false);
    if (still()) return;
    const at = el?.closest<HTMLElement>(FOLDS) ?? el?.closest(NAMED_FOLDS)?.querySelector<HTMLElement>(FOLDS);
    fold = at ? seeFold(at) : null;
    const tick = el?.closest(".apr");
    if (tick) pop(tick.querySelector("svg"));
  };
  const change = (e: Event) => {
    const i = e.target;
    if (!(i instanceof HTMLInputElement) || !/^(radio|checkbox)$/.test(i.type)) return;
    // Taken or let go of, it ticks as a native one does, under the finger that did it alone: a click a script made, or a
    // change it told of, is felt by no one.
    if (hand.touch && handled() && handOn(i)) hapticTick();
    if (i.checked) pop(i.closest("label")?.querySelector(".aop-m, svg, .adot, .cbx"));
  };
  const submit = (e: Event) => {
    if (e.target instanceof Element && !still()) launch(e.target);
  };
  const changed = (recs: MutationRecord[]) => {
    if (!handled(1500)) {
      // Nothing of a hand's, but a tick turning back by itself.
      if (recs.length > 40 || now() - turnedLast >= TURN_BACK_MS || still()) return;
      for (const r of recs) if (r.attributeName === "href" && (r.target as Element).localName === "use") swapIcon((r.target as Element).closest("svg"));
      return;
    }
    picked(recs);
    if (still()) return;
    for (const r of recs) {
      const el = r.target as HTMLElement;
      const v = el.getAttribute(r.attributeName!);
      if (v === r.oldValue) continue;
      if (r.attributeName === "href") {
        if (el.localName === "use" && r.oldValue) swapIcon(el.closest("svg"));
      } else if (r.attributeName === "aria-current") {
        if (v === "page" && el.matches(".u-dock-b")) beat(el.querySelector(":scope > svg"));
      } else if (r.attributeName === "aria-expanded" || r.attributeName === "open") {
        const f = fold;
        if (!f || now() - f.at > 600 || !(f.trigger === el || (el.tagName === "DETAILS" && f.trigger.parentElement === el))) continue;
        fold = null;
        const open = r.attributeName === "open" ? v !== null : v === "true";
        // On the frame, before it is drawn: a list keeps the place of rows it has not read yet (`PendingRow`) and has them,
        // at their own height, a turn or two later. Most are in by then, and what is under them glides from the right place.
        requestAnimationFrame(() => playFold(f, open));
      }
    }
  };
  const passive = { capture: true, passive: true } as const;
  doc.addEventListener("pointerdown", down, passive);
  doc.addEventListener("keydown", key, passive);
  doc.addEventListener("click", click, passive);
  doc.addEventListener("change", change, passive);
  doc.addEventListener("submit", submit, passive);
  const seen = new MutationObserver(changed);
  seen.observe(root, { subtree: true, attributes: true, attributeOldValue: true, attributeFilter: [...PICKED, "aria-expanded", "aria-current", "href", "open"] });
  return () => {
    seen.disconnect();
    doc.removeEventListener("pointerdown", down, true);
    doc.removeEventListener("keydown", key, true);
    doc.removeEventListener("click", click, true);
    doc.removeEventListener("change", change, true);
    doc.removeEventListener("submit", submit, true);
    clearLeaving();
    fold = null;
  };
}
