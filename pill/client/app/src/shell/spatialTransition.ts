// Wave N9b, spatial transitions: where a screen, a file or a row came from is shown as it moves, on the GPU alone
// (`transform: translate3d`, `opacity`, `clip-path`), never by a layout property, and nothing at all with less motion
// asked. Three movers share this one engine:
//
// 1. A phone's drill-down (`route.ts` says which way each move goes, `App.tsx` plays it): a screen pushed slides in
//    from the trailing edge over a dimmed room, the list it was picked from still drawn under it; a screen popped back
//    to comes in from a little way off as a silhouette of the one left slides out. A swipe back the finger already moved
//    (`swipeBack.ts`) is never played twice.
// 2. A file growing from where it was opened (an inline card, a chip, the Side Panel) into its next host (the Side
//    Panel, Full screen, the Overlay), and a quiet silhouette shrinking back as it closes: the file's own controls are
//    never scaled, so every 44px target and every measured height stays exact at every frame.
// 3. Rows closing the gap a cleared row left (or opening one for a row put back with Undo): bounded FLIP, read after
//    the list's own measure of true layout (`NeedsYou`'s anti-misclick guard, `<Windowed>`'s row heights).
//
// Every animation is a Web Animation with `fill: "none"`, dropped at its end or cancel, so no `transform`,
// `will-change` or `clip-path` is ever left on an element (one left would make a box for its `position: fixed` parts).
// The module imports nothing and touches no page as it loads: the units load it under node.

/** Which way a move goes, as a phone shows it. */
export type NavDir = "push" | "pop" | "none";

/** A push's slide in (ms; the page's `--u-push` where it can be read), a pop's slide out, and a closing file's silhouette. */
export const PUSH_MS = 360;
export const POP_MS = 320;
export const GHOST_CLOSE_MS = 180;
/** How long a file's expansion takes. */
export const EXPAND_MS = 260;
/** How far (as a share of the width) a screen popped back to comes in from, and a list pushed over drifts, as iOS's parallax. */
export const POP_PARALLAX = 0.24;
/** The dimmed room's strongest: all of its own colour (`--_tx-room`, transitions.css, says how dark that is in each mode). */
export const SCRIM_MAX = 1;
/**
 * How long (ms) a move waits for the screen it goes to to be drawn: a time, never a count of frames (12 of them are
 * 200ms on a 60Hz screen but 100ms on a 120Hz one).
 */
export const PANE_WAIT_MS = 220;
/**
 * How many microtasks a move looks through for the screen it goes to before it waits for frames: the app draws a move in
 * a microtask of its own turn, so its animation is on the page before the browser paints that screen even once.
 */
export const FLUSH_HOPS = 3;
/** How long a captured origin stays good for the host that opens next. */
export const ORIGIN_TTL_MS = 500;
/** How long a committed swipe back keeps its Back from being played again. */
export const SWIPE_COMMIT_TTL_MS = 2000;
/** How many rows a reflow moves at most: the ones on screen. */
export const REFLOW_MAX_ROWS = 24;
/** A row's move, when the `--u-move` token cannot be read. */
export const REFLOW_MS = 220;
/** How far (px) a file's expansion travels at most beside its clip: a nudge, never a fling across the screen. */
export const EXPAND_NUDGE_PX = 24;

/** Every animation this engine plays carries this id (the tests and the pictures find them by it). */
export const ANIM_ID = "n9b";

/** The easing curves the tokens say (`unified.css`), for when they cannot be read. */
export const EASE_NAV = "cubic-bezier(0.32, 0.72, 0, 1)";
export const EASE_ARRIVE = "cubic-bezier(0.16, 1, 0.3, 1)";
export const EASE_LEAVE = "cubic-bezier(0.2, 0.8, 0.2, 1)";
/** The second wave's one spring (N9e: a file going home, a seal giving, All clear's tick): past its rest by a hundredth, once. */
const EASE_SPRING = "linear(0, 0.0756, 0.2384, 0.4225, 0.5921, 0.7316, 0.8372, 0.9118, 0.9607, 0.9903, 1.0064, 1.0135, 1.0152, 1.014, 1.0115, 1.0087, 1.0061, 1.004, 1.0024, 1.0013, 1)";
/** It, or `plain` where the browser knows no `linear()`. */
export const springEase = (plain: string): string => (typeof CSS !== "undefined" && CSS.supports?.("transition-timing-function", "linear(0, 1)") ? EASE_SPRING : plain);

/** The pane in front (as `swipeBack.ts` follows it) and the phone's list beside it. */
export const PANE_SEL = ":scope > :is(.main, .th):not([data-parked])";
export const LIST_SEL = ":scope > :is(.sh, .rail, .col)";
/** The phone's dock, over the list. */
export const DOCK_SEL = ":scope > .u-dock";

export interface Rect {
  top: number;
  left: number;
  width: number;
  height: number;
}

const now = (): number => (typeof performance !== "undefined" ? performance.now() : Date.now());

// ------------------------------------------------------------------------------------------------ pure: direction

export interface NavInput {
  /** A phone's window (`route.ts` `phone()`): only there does a move slide. */
  phone: boolean;
  /** Less motion asked. */
  reduced: boolean;
  /** The address it leaves and the one it goes to (as `hashOf` writes them). */
  from: string;
  to: string;
  /** Each a root the dock opens (`isRoot`). */
  fromRoot: boolean;
  toRoot: boolean;
  /** Whether the screen gone to is one above the one left (`upOf` climbed from it): a move up goes back. */
  toIsAncestor?: boolean;
  /** A step through the history: back (negative) or forward. */
  step?: number;
  /** A screen written over the shown one (`go(…, { replace: true })`). */
  replace?: boolean;
  /** A Back of the app's own (its header, a flow's Close): always back, whatever the depths say. */
  back?: boolean;
}

/**
 * Which way a move goes on a phone: none off a phone, with less motion, for the same screen, or between two roots
 * (the dock's peers); back for a step back or the app's Back, forward for a step forward. Otherwise by ancestry, never
 * by depth: up to a screen above the one left (a detail to its list, an outcome to its project) goes back; to a root
 * that is not above it (the dock's Inbox from an outcome) is a switch of tab, unmoved; a screen written over the shown
 * one is a change in place; any other new screen (a notice's thread, a task's thread, a link across) comes forward.
 */
export function classifyNav(i: NavInput): NavDir {
  if (!i.phone || i.reduced || i.from === i.to) return "none";
  if (i.fromRoot && i.toRoot) return "none";
  if (i.back) return "pop";
  if (i.step !== undefined && i.step !== 0) return i.step < 0 ? "pop" : "push";
  if (i.toIsAncestor) return "pop";
  if (i.toRoot) return "none";
  return i.replace ? "none" : "push";
}

// ------------------------------------------------------------------------------------------------ swipe back

let swipeCommitAt = -Infinity;

/** A swipe back the finger carried to the edge is about to go back: its Back is not played again. */
export function markSwipeBackCommitted(at = now()): void {
  swipeCommitAt = at;
}
/** The mark taken back (its Back went nowhere). */
export function clearSwipeBackCommit(): void {
  swipeCommitAt = -Infinity;
}
/** Whether a pop is the one a swipe just carried (within `SWIPE_COMMIT_TTL_MS`): true once, then the mark is gone. */
export function consumeSwipeBackCommit(at = now()): boolean {
  const fresh = at - swipeCommitAt <= SWIPE_COMMIT_TTL_MS && at >= swipeCommitAt;
  swipeCommitAt = -Infinity;
  return fresh;
}

// ------------------------------------------------------------------------------------------------ origins

/**
 * The origin waiting for its host, and (weakly: never kept alive by it) the element it was read from. Whoever takes it
 * keeps that element as its own close target (`sharedSurface`'s file, the Overlay's open): there is no one opener for
 * the whole page, so one host's close never shrinks onto, or forgets, another's.
 */
let origin: { rect: Rect; at: number; ref: WeakRef<Element> | null } | null = null;

const rectOf = (r: Pick<DOMRect, "top" | "left" | "width" | "height">): Rect => ({ top: r.top, left: r.left, width: r.width, height: r.height });
const usable = (r: Rect | null | undefined): r is Rect => !!r && r.width > 0 && r.height > 0 && Number.isFinite(r.top) && Number.isFinite(r.left);
const fresh = (o: { at: number } | null, at: number): boolean => !!o && at - o.at <= ORIGIN_TTL_MS && at >= o.at;

/**
 * Where a file is opened from (a card, a chip, the panel it leaves): kept for `ORIGIN_TTL_MS` for the host that takes
 * it next. An element is read now, and kept (weakly) for that host to shrink back to. `keep`: one already kept stands
 * (a card's beats the focused button the overlay's store reads after it).
 */
export function captureOrigin(from: Element | Rect | null | undefined, opts: { keep?: boolean; at?: number } = {}): void {
  const at = opts.at ?? now();
  if (opts.keep && origin && at - origin.at <= ORIGIN_TTL_MS) return;
  if (!from) return;
  const el = typeof (from as Element).getBoundingClientRect === "function" ? (from as Element) : null;
  const rect = el ? rectOf(el.getBoundingClientRect()) : (from as Rect);
  if (!usable(rect)) return;
  origin = { rect, at, ref: el && typeof WeakRef !== "undefined" ? new WeakRef(el) : null };
}
/** The origin kept, if still good, taken (once), with the element it was read from while that is still alive. */
export function takeOriginEntry(at = now()): { rect: Rect; el: Element | null } | null {
  const o = origin;
  origin = null;
  return o && fresh(o, at) ? { rect: o.rect, el: o.ref?.deref() ?? null } : null;
}
/** The origin kept, if still good, taken (once). */
export function takeOrigin(at = now()): Rect | null {
  return takeOriginEntry(at)?.rect ?? null;
}
/**
 * The element the origin waiting now was read from, left waiting (the Overlay's store notes it as its open's close
 * target; the Overlay itself takes the origin as it mounts).
 */
export function peekOriginElement(at = now()): Element | null {
  const o = origin;
  return o && fresh(o, at) ? o.ref?.deref() ?? null : null;
}
/** Whether an origin is waiting for its host (a phone's push gives way to the file's own expansion). */
export function hasOrigin(at = now()): boolean {
  return !!origin && at - origin.at <= ORIGIN_TTL_MS;
}
/** Drops the origin kept (a gallery's step opens in place: nothing grows). */
export function dropOrigin(): void {
  origin = null;
}
/**
 * An element a closing file's silhouette may shrink onto: on the page and drawn. Never rejected for being under
 * `[inert]`: a closing Overlay's own frame (`PinFrame`) makes everything around it inert until it is gone, and the
 * silhouette is drawn in that moment. (Focus going back to it keeps its own `[inert]` test.)
 */
export function shrinkTarget(el: Element | null | undefined): Element | null {
  return el && el.isConnected && el.getClientRects().length > 0 ? el : null;
}

// ------------------------------------------------------------------------------------------------ pure: geometry

export interface Inset {
  top: number;
  right: number;
  bottom: number;
  left: number;
}

/**
 * The `clip-path: inset(…)` that shows, of a box drawn at `to` and moved by (`dx`, `dy`), only the part over `from`:
 * each side at least 0 and within the box, two facing sides never crossing (an origin outside the box, or bigger, clips
 * nothing there).
 */
export function insetBetween(from: Rect, to: Rect, dx = 0, dy = 0): Inset {
  const clamp = (v: number, max: number) => Math.round(Math.max(0, Math.min(max, v)) * 100) / 100;
  const top = from.top - (to.top + dy);
  const left = from.left - (to.left + dx);
  const bottom = to.top + dy + to.height - (from.top + from.height);
  const right = to.left + dx + to.width - (from.left + from.width);
  // Each side within the box; two facing sides never cross (an origin partly outside keeps a sliver where it was).
  const pair = (a: number, b: number, size: number): [number, number] => {
    let x = Math.max(0, Math.min(size, a));
    let y = Math.max(0, Math.min(size, b));
    if (x + y > size - 1) {
      const k = Math.max(0, size - 1) / (x + y || 1);
      x *= k;
      y *= k;
    }
    return [clamp(x, size), clamp(y, size)];
  };
  const [t, b] = pair(top, bottom, to.height);
  const [l, r] = pair(left, right, to.width);
  return { top: t, right: r, bottom: b, left: l };
}

export const insetCss = (i: Inset, radius = 0): string => `inset(${i.top}px ${i.right}px ${i.bottom}px ${i.left}px${radius ? ` round ${radius}px` : ""})`;

/** How far toward its origin a growing file starts (its centre's way), never more than `EXPAND_NUDGE_PX` either way. */
export function nudgeToward(from: Rect, to: Rect, max = EXPAND_NUDGE_PX): { dx: number; dy: number } {
  // Half the way between the centres, then held to `max` either way.
  const c = (v: number) => Math.round(Math.max(-max, Math.min(max, v * 0.5)) * 100) / 100;
  return { dx: c(from.left + from.width / 2 - (to.left + to.width / 2)), dy: c(from.top + from.height / 2 - (to.top + to.height / 2)) };
}

/** Whether two boxes are far enough apart to be worth a move (a host that stands where the last one stood is not). */
export function differs(a: Rect, b: Rect, px = 2): boolean {
  return Math.abs(a.top - b.top) > px || Math.abs(a.left - b.left) > px || Math.abs(a.width - b.width) > px || Math.abs(a.height - b.height) > px;
}

/** A file's expansion from `from` into its box at `to`: the clip opens and the nudge settles as it comes in. */
export function expandFrames(from: Rect, to: Rect, radius = 12): Keyframe[] {
  const { dx, dy } = nudgeToward(from, to);
  // Nearly opaque from the start and whole by 30%: the screen under it never shows through as a second layer of words.
  return [
    { offset: 0, clipPath: insetCss(insetBetween(from, to, dx, dy), radius), transform: `translate3d(${dx}px, ${dy}px, 0)`, opacity: 0.92 },
    { offset: 0.3, opacity: 1 },
    { offset: 1, clipPath: insetCss({ top: 0, right: 0, bottom: 0, left: 0 }, 0), transform: "translate3d(0px, 0px, 0)", opacity: 1 },
  ];
}

/** A closing file's silhouette, drawn over `from`, shrinking onto `to` (or a little toward its middle) as it fades. */
export function collapseFrames(from: Rect, to: Rect | null, radius = 12): Keyframe[] {
  const end = to && usable(to) ? insetBetween(to, from) : { top: from.height * 0.04, right: from.width * 0.04, bottom: from.height * 0.04, left: from.width * 0.04 };
  // Still mostly there half way, so it is seen to shrink onto what opened it, then gone as it lands.
  return [
    { offset: 0, clipPath: insetCss({ top: 0, right: 0, bottom: 0, left: 0 }, 0), opacity: 0.95 },
    { offset: 0.55, opacity: 0.55 },
    { offset: 1, clipPath: insetCss(end, radius), opacity: 0 },
  ];
}

// ------------------------------------------------------------------------------------------------ pure: reflow

export interface ReflowPlan {
  /** Whether the change is one rows move for: a row gone, or one put back among the others (never appended at the end). */
  trigger: boolean;
  /** Each row that moves, and how far (px) it starts from where it now stands. */
  moves: Array<[string, number]>;
  /** Rows put back among the others: they fade in where they stand. */
  enters: string[];
}

/**
 * What a list's change moves. `before`/`after`: each row's top (px, from the list's top) as it was seen (its moving
 * offset included) and as it is laid out now; `beforeKeys`/`afterKeys`: the whole list's order (a windowed list's rows
 * not drawn included). Rows move only for a row gone or one put back among the others: never a first draw (nothing
 * before), a page more appended at the end, a reorder, or a row never seen before (`returning` says which new keys were
 * there earlier and went: only those are put back). `visible(key)` keeps to rows on screen; `skip(key)` leaves a
 * row under a finger alone. At most `max` rows move.
 */
export function reflowPlan(
  before: ReadonlyMap<string, number>,
  after: ReadonlyMap<string, number>,
  beforeKeys: readonly string[],
  afterKeys: readonly string[],
  opts: { max?: number; visible?: (key: string) => boolean; skip?: (key: string) => boolean; min?: number; returning?: (key: string) => boolean } = {},
): ReflowPlan {
  const none: ReflowPlan = { trigger: false, moves: [], enters: [] };
  if (!before.size || !beforeKeys.length) return none;
  const was = new Set(beforeKeys);
  const is = new Set(afterKeys);
  let removed = false;
  for (const k of beforeKeys) if (!is.has(k)) (removed = true);
  // Put back among the others: a new key with a key that was there before it after it.
  const enters: string[] = [];
  let seenOld = false;
  for (let i = afterKeys.length - 1; i >= 0; i--) {
    const k = afterKeys[i]!;
    if (was.has(k)) seenOld = true;
    else if (seenOld && (opts.returning ?? (() => true))(k)) enters.push(k);
  }
  if (!removed && !enters.length) return none;
  const max = opts.max ?? REFLOW_MAX_ROWS;
  const min = opts.min ?? 1;
  const moves: Array<[string, number]> = [];
  for (const k of afterKeys) {
    if (moves.length >= max) break;
    const a = after.get(k);
    const b = before.get(k);
    if (a === undefined || b === undefined) continue;
    if (opts.skip?.(k)) continue;
    if (opts.visible && !opts.visible(k)) continue;
    const dy = Math.round((b - a) * 100) / 100;
    if (Math.abs(dy) >= min) moves.push([k, dy]);
  }
  return { trigger: true, moves, enters: enters.reverse().filter((k) => after.has(k) && !opts.skip?.(k) && (!opts.visible || opts.visible(k))).slice(0, max) };
}

/** A `translate3d` matrix's vertical offset (`getComputedStyle(el).transform`): 0 when none. */
export function translateYOf(transform: string | null | undefined): number {
  if (!transform || transform === "none") return 0;
  const m3 = /^matrix3d\(([^)]+)\)$/.exec(transform);
  if (m3) return Number(m3[1]!.split(",")[13]) || 0;
  const m = /^matrix\(([^)]+)\)$/.exec(transform);
  if (m) return Number(m[1]!.split(",")[5]) || 0;
  return 0;
}

/** A CSS time (`220ms`, `0.22s`) in ms; `fallback` when it says nothing. */
export function msOf(v: string | null | undefined, fallback: number): number {
  const s = (v ?? "").trim();
  const m = /^(-?[\d.]+)(ms|s)$/.exec(s);
  if (!m) return fallback;
  const n = Number(m[1]) * (m[2] === "s" ? 1000 : 1);
  return Number.isFinite(n) && n >= 0 ? n : fallback;
}

// ------------------------------------------------------------------------------------------------ the page

/**
 * Whether nothing moves: the page asks for less motion, or a test harness drives the page (`__PILL_TEST__`, set by
 * `test/browser.mjs`) without asking for the motion itself (`__PILL_MOTION__`): a suite pressing a screen the moment it
 * opens presses it where it stands, never part way through a slide.
 */
export function reducedMotion(view: (Pick<Window, "matchMedia"> & { document?: Document }) | null | undefined = typeof window !== "undefined" ? window : null): boolean {
  const g = globalThis as { __PILL_TEST__?: unknown; __PILL_MOTION__?: unknown };
  if (g.__PILL_TEST__ === true && g.__PILL_MOTION__ !== true) return true;
  try {
    // As `appearance/motion.ts` answers it, said again here as this module imports nothing: the member's choice first.
    const choice = view?.document?.documentElement?.dataset?.uMotion;
    if (choice === "reduced" || choice === "full") return choice === "reduced";
    return !!view?.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
  } catch {
    return false;
  }
}

/** Whether Web Animations are there to play (a unit's page, an old engine: everything is at once). */
const animates = (el: Element | null | undefined): el is HTMLElement => !!el && typeof (el as HTMLElement).animate === "function";

function token(name: string, fallback: string): string {
  try {
    const v = getComputedStyle(document.documentElement).getPropertyValue(name).trim();
    return v || fallback;
  } catch {
    return fallback;
  }
}

/** Whether the page reads right to left. */
function rtlOf(el: Element | null): boolean {
  try {
    if (el?.closest?.("[dir=rtl]")) return true;
    return getComputedStyle(el ?? document.documentElement).direction === "rtl";
  } catch {
    return false;
  }
}

/**
 * Plays `frames` on `el` and drops it at its end or cancel (nothing kept: `fill: "none"`), then runs `done`. The
 * animation itself is returned (null where none plays).
 */
function play(el: HTMLElement, frames: Keyframe[], opts: KeyframeAnimationOptions, done?: () => void): Animation | null {
  let a: Animation;
  try {
    a = el.animate(frames, { ...opts, id: ANIM_ID, fill: "none" });
  } catch {
    // Told after this returns: a caller's `done` may name the animation it is given back.
    if (done) queueMicrotask(done);
    return null;
  }
  let ended = false;
  const end = () => {
    if (ended) return;
    ended = true;
    done?.();
  };
  a.onfinish = end;
  a.oncancel = end;
  return a;
}

/** A layer of the transition's own: never takes a touch, never read by a screen reader. */
function layer(cls: string, box: Rect | null, parent: Element): HTMLElement {
  const el = document.createElement("div");
  el.className = cls;
  el.setAttribute("aria-hidden", "true");
  el.setAttribute("inert", "");
  if (box) Object.assign(el.style, { top: `${box.top}px`, left: `${box.left}px`, width: `${box.width}px`, height: `${box.height}px` });
  parent.append(el);
  return el;
}

// ------------------------------------------------------------------------------------------------ 1. phone push / pop

interface Running {
  /** The frame it plays on. */
  app: HTMLElement;
  anims: Animation[];
  layers: HTMLElement[];
  frame: number;
  /** The pane pushed in, marked while it slides. */
  pane?: HTMLElement;
  /** Puts away the list held under a push (`holdList`), if one is. */
  letGo: (() => void) | null;
  /** A push between two screens that both have the dock: it stands still over them. */
  stands?: boolean;
  /** Sees a push's pane swapped for another part way (its code came in): the new one takes its place on the slide. */
  swaps?: MutationObserver;
}
let running: Running | null = null;

/** Takes off the page all a phone's transition put there. */
function clearOff(r: Running): void {
  if (running === r) running = null;
  r.swaps?.disconnect();
  for (const l of r.layers) l.remove();
  if (r.pane && running?.pane !== r.pane) delete r.pane.dataset.txIn;
  delete r.app.dataset.txDock;
  const letGo = r.letGo;
  r.letGo = null;
  letGo?.();
}

/** Ends the phone's transition under way at once (a swipe begins, another move comes): nothing it put stays. */
export function cancelPhoneTransition(): void {
  const r = running;
  running = null;
  if (!r) return;
  if (r.frame && typeof cancelAnimationFrame === "function") cancelAnimationFrame(r.frame);
  r.swaps?.disconnect();
  for (const a of r.anims) {
    // Its cancel is told a frame late, when the next move may be on the same pane.
    a.onfinish = a.oncancel = null;
    try {
      a.cancel();
    } catch {
      /* gone */
    }
  }
  clearOff(r);
}

/** Whether a phone's transition is under way (the tests read it). */
export function phoneTransitionRunning(): boolean {
  return running !== null;
}

const visibleKids = (app: Element, sel: string): HTMLElement[] => Array.from(app.querySelectorAll<HTMLElement>(sel)).filter((el) => el.getClientRects().length > 0);

/**
 * Lights the row of the list in `app` that the thread or outcome `id` was opened from (`data-tx-left`, transitions.css):
 * a Back's, tapped or swiped (`swipeBack.ts`). The returned function puts it out, fading as any highlight does. Nothing
 * where no row has that id.
 */
export function lightLeftRow(app: HTMLElement, id: string | null | undefined): () => void {
  const row = id ? app.querySelector<HTMLElement>(`:scope > .col li[data-row-id="${CSS.escape(id)}"] > .row`) : null;
  if (row) row.dataset.txLeft = "";
  return () => void delete row?.dataset.txLeft;
}

/** What a phone's move is told by the app that draws it. */
export interface PhoneMove {
  /** Whether the list on screen, if it is the one left, stays drawn under a push (left out: it does not). */
  under?: boolean;
  /** That list is held under the push (`true`, before the move is drawn), and put away again (`false`). */
  onPeek?: (on: boolean) => void;
  /** A still picture of `parts` of the frame as they stand now (`kit/motion.ts` `frameStill`); left out, or null: bare ground. */
  still?: StillOf;
  /** The thread or outcome a pop leaves: its row in the list gone back to (`data-row-id`) is lit until the list has landed. */
  left?: string | null;
}
export type StillOf = (app: HTMLElement, parts: HTMLElement[]) => Still | null;
/** A still picture: `el` to put on the page, then `settle` (its scrollers put back where they were). */
export interface Still {
  el: HTMLElement;
  settle(): void;
}

/** The box each part of the phone's list is held in under a push (`transitions.css`, `data-tx-peek`). */
const HELD = { "--tx-t": "top", "--tx-l": "left", "--tx-w": "width", "--tx-h": "height" } as const;

/**
 * Holds the phone's list (`parts`: its head, rail and column) drawn where it stands while a push slides over it: each in
 * the box it has now, out of the grid, so neither the screen coming in nor the dock going away moves it. Never taken off
 * the page in between, so it keeps where it was scrolled. The returned function puts it away.
 */
function holdList(app: HTMLElement, parts: HTMLElement[], onPeek?: (on: boolean) => void): () => void {
  const boxes = parts.map((el) => rectOf(el.getBoundingClientRect()));
  parts.forEach((el, i) => {
    for (const [name, side] of Object.entries(HELD)) el.style.setProperty(name, `${boxes[i]![side]}px`);
  });
  app.dataset.txPeek = "side";
  // Told or not, the list is put away as the move ends.
  const tell = (on: boolean) => {
    try {
      onPeek?.(on);
    } catch (err) {
      console.error("A push's peek could not be told:", err);
    }
  };
  tell(true);
  return () => {
    delete app.dataset.txPeek;
    for (const el of parts) for (const name of Object.keys(HELD)) el.style.removeProperty(name);
    tell(false);
  };
}

/** A still copy of the dock, for a layer it goes with: nothing in it is found by an id, pressed or read. */
function dockCopy(dock: HTMLElement): HTMLElement {
  const el = dock.cloneNode(true) as HTMLElement;
  for (const e of [el, ...el.querySelectorAll("[id]")]) e.removeAttribute("id");
  el.setAttribute("aria-hidden", "true");
  el.setAttribute("inert", "");
  return el;
}

/** The frame alone, nothing on it: its ground and its lift in its own mode, for a sheet with no picture. */
function bareFrame(app: HTMLElement): HTMLElement {
  const el = app.cloneNode(false) as HTMLElement;
  for (const t of ["id", "data-screen", "data-tx-peek", "data-tx-dock", "inert", "aria-hidden"]) el.removeAttribute(t);
  el.classList.add("u-tx-frame");
  return el;
}

/**
 * What the sheet a pop slides away shows: the frame as it stands, pictured (or bare), with its `dock` where it has one.
 * Made before anything is put on the page, so the page is measured as it stands and laid out no second time.
 */
function sheetOf(app: HTMLElement, pane: HTMLElement, dock: HTMLElement | null, still: StillOf | undefined): { frame: HTMLElement; dock: HTMLElement | null; settle(): void } {
  const shot = still?.(app, [pane]) ?? null;
  const frame = shot?.el ?? bareFrame(app);
  const copy = dock && dockCopy(dock);
  if (copy) frame.append(copy);
  return { frame, dock: copy, settle: () => shot?.settle() };
}
/** How far (px) an element is moved across by its transform now: 0 when none. */
function shiftOf(el: Element | null | undefined): number {
  try {
    const t = el ? getComputedStyle(el).transform : "";
    const m = /^matrix(3d)?\(([^)]+)\)$/.exec(t);
    return m ? Number(m[2]!.split(",")[m[1] ? 12 : 4]) || 0 : 0;
  } catch {
    return 0;
  }
}

/**
 * Plays a phone's move `dir` on the frame `app` (`.app.r27.phn`), read now as the screen it leaves and drawn, before the
 * browser paints it once, as the one it goes to: the move itself is never held.
 *
 * One sheet, one number. The screen in front is a sheet the size of the window (its own ground and its lift at the
 * leading edge, `.u-tx-plate` under a pane pushed in, `.u-tx-pane` round the picture of one popped), and `p` is how far
 * over the window it is, 1 home and 0 gone. What is under it drifts by `p` of 24% of the window and is dimmed by `p`, on
 * the sheet's own time and curve, so the three never come apart; a move that cuts another short starts from its `p`.
 *
 * What is under a push is the list itself, held (`move.under`), else a still picture of the screen left. What a pop takes
 * away is a still picture of the screen left. The dock stands still over both where both screens have it; where only one
 * does it goes with that one: on the sheet in front, or drifting with what is under.
 */
export function playPhoneTransition(dir: NavDir, app: HTMLElement | null | undefined, move: PhoneMove = {}): void {
  const plays = dir !== "none" && typeof document !== "undefined" && typeof requestAnimationFrame === "function" && !!app?.classList.contains("phn") && !reducedMotion() && !(dir === "push" && hasOrigin());
  if (!plays || !app) return cancelPhoneTransition();
  const rtl = rtlOf(app);
  const sign = rtl ? -1 : 1;
  const vw = window.innerWidth;
  // The screen left, read before the move draws the next one. A move cut short is let go of first, once it has said how
  // far over the window its sheet stood (1 where nothing moved): everything is then read, and pictured, at rest.
  const leaving = visibleKids(app, PANE_SEL)[0] ?? null;
  // A pop slides a pane away: the phone's list is no pane, and nothing is under it.
  if (dir === "pop" && !leaving) return cancelPhoneTransition();
  // The dock of a push cut short stood still, and is the screen's gone back to as well: it stays there, never on the sheet.
  const stood = dir === "pop" && !!running?.stands;
  const p = running && dir === "pop" ? Math.max(0, Math.min(1, 1 - (sign * shiftOf(leaving)) / vw)) : 1;
  cancelPhoneTransition();
  const left = leaving ? [leaving] : app.classList.contains("side") ? visibleKids(app, LIST_SEL) : [];
  const wasDock = visibleKids(app, DOCK_SEL)[0] ?? null;
  const screen = app.dataset.screen;
  const list = dir === "push" && move.under && app.classList.contains("side") ? visibleKids(app, LIST_SEL) : [];
  const r: Running = { app, anims: [], layers: [], frame: 0, letGo: null };
  running = r;
  const put = (cls: string, inside?: Node | null): HTMLElement => {
    const el = layer(cls, null, app);
    if (inside) el.append(inside);
    r.layers.push(el);
    return el;
  };
  // What moves is put on the page now, over the screen it pictures, so the one gone to is laid out once and with it; a
  // screen slow to come finds the one left still there, never bare ground. Every layer comes after the live screen in the
  // page: whatever looks a part up by its class or its id finds the live one.
  const sheet = dir === "pop" && leaving ? sheetOf(app, leaving, stood ? null : wasDock, move.still) : null;
  let settle = (): void => sheet?.settle();
  let still: HTMLElement | null = null;
  const shot = dir === "push" && !list.length && left.length ? move.still?.(app, left) : null;
  if (shot) {
    still = put("u-tx-still", shot.el);
    settle = () => shot.settle();
  }
  // The dock goes with what is under where the screen gone to has none: a still copy of it, taken before it does.
  const dock = dir === "push" && left.length && wasDock ? put("u-tx-dock", dockCopy(wasDock)) : null;
  // One only the screen gone to has is not drawn before its pane is: it comes in on it, never up over the screen left.
  if (dir === "push" && !wasDock) app.dataset.txDock = "wait";
  const scrim = put(dir === "push" ? "u-tx-scrim" : "u-tx-scrim u-tx-pop");
  const plate = dir === "push" ? put("u-tx-plate") : null;
  let ghost: HTMLElement | null = null;
  if (sheet) {
    // Beside the frame, never in it, so the frame's own change of screen never styles it again.
    ghost = layer("u-tx-ghost u-tx-pane", null, app.parentElement ?? app);
    ghost.append(sheet.frame);
    r.layers.push(ghost);
  }
  const low = () => r.layers.forEach((l) => l.classList.add("u-tx-low"));
  if (stood && wasDock) low();
  const x = (px: number): Keyframe => ({ transform: `translate3d(${Math.round(sign * px * 100) / 100}px, 0, 0)` });
  if (plate) Object.assign(plate.style, x(vw));
  if (ghost) Object.assign(ghost.style, x((1 - p) * vw));
  if (list.length) r.letGo = holdList(app, list, move.onPeek);
  const until = now() + PANE_WAIT_MS;
  const finish = () => {
    if (running !== r) return;
    if (r.anims.some((a) => a.playState === "running" || a.pending)) return;
    clearOff(r);
  };
  const add = (el: HTMLElement | null, frames: Keyframe[], time: KeyframeAnimationOptions, done: () => void = finish): Animation | null => {
    const a = animates(el) ? play(el, frames, time, done) : null;
    if (a) r.anims.push(a);
    return a;
  };
  /**
   * Puts `el` on the push under way, on the clock of `slide` (its plate: there from the first frame to the last): where
   * the rest is by now, never from the start again. Its move begins only once that clock runs, and takes it in the same
   * step: WebKit leaves a move already begun on the clock it began on, a frame behind to the end. `show` lets it be seen a
   * frame later. WebKit hands a move begun part way to the screen only with the page's next update: seen before that, it
   * stands still while its sheet goes on for as long as the page is busy (iOS: 126px off its page with the page held for
   * 83ms).
   */
  const join = (el: HTMLElement, slide: Animation | null, time: KeyframeAnimationOptions, show: () => void): void => {
    if (running !== r) return;
    // The slide's first frame is not out yet: asked again on the next, `el` still unseen (unless swapped for another since).
    if (slide && slide.startTime === null) return void requestAnimationFrame(() => el.isConnected && join(el, slide, time, show));
    const a = add(el, [x(vw), x(0)], time);
    if (a && slide) a.startTime = slide.startTime;
    requestAnimationFrame(() => {
      if (running === r) show();
    });
  };
  /** Looks for the screen gone to: first through this turn's microtasks, then on each frame until `PANE_WAIT_MS`. */
  const draw = (hop: number): void => {
    r.frame = 0;
    if (running !== r) return;
    const again = () => {
      if (hop < FLUSH_HOPS) return queueMicrotask(() => draw(hop + 1));
      if (now() >= until) return clearOff(r);
      settle();
      r.frame = requestAnimationFrame(() => draw(hop + 1));
    };
    // Still the screen being left: nothing on the page is measured yet.
    const drawn = screen === undefined ? null : app.dataset.screen !== screen;
    if (drawn === false) return again();
    const first = visibleKids(app, PANE_SEL)[0];
    // The pane left, seen again: the one gone to only where the frame says it drew the move (a page of Settings to
    // another, in the same pane).
    const pane = first && (drawn || first !== leaving) ? first : undefined;
    const easing = token("--u-ease-nav", EASE_NAV);
    const isDock = visibleKids(app, DOCK_SEL)[0] ?? null;
    if (dir === "push") {
      if (!animates(pane)) return again();
      settle();
      const time = { duration: msOf(token("--u-push", ""), PUSH_MS), easing };
      pane.dataset.txIn = "";
      r.pane = pane;
      add(pane, [x(vw), x(0)], time);
      const slide = add(plate, [x(vw), x(0)], time);
      add(scrim, [{ opacity: 0 }, { opacity: SCRIM_MAX }], time);
      // The pane swapped for another part way (`kit/later.tsx`: the screen's code came in): that one slides on. Its plate
      // stands in for it until it is seen.
      if (typeof MutationObserver === "function") {
        r.swaps = new MutationObserver(() => {
          if (running !== r || r.pane?.isConnected) return;
          const next = visibleKids(app, PANE_SEL)[0];
          if (!next) return;
          r.pane = next;
          next.dataset.txIn = "wait";
          join(next, slide, time, () => void (next.dataset.txIn = ""));
        });
        r.swaps.observe(app, { childList: true });
      }
      if (isDock) dock?.remove();
      r.stands = !!(wasDock && isDock);
      // One that comes up later than this (the keyboard going away) gets on where the pane is by then, on the slide's own
      // clock, once that runs. Its move begins only when it is drawn: WebKit holds one begun before that where it first shows.
      const late = (): void => {
        r.frame = 0;
        if (running !== r) return;
        const el = visibleKids(app, DOCK_SEL)[0];
        if (!el || (slide && slide.startTime === null)) return void (r.frame = requestAnimationFrame(late));
        join(el, slide, time, () => void (app.dataset.txDock = "in"));
      };
      if (isDock && !wasDock) {
        app.dataset.txDock = "in";
        add(isDock, [x(vw), x(0)], time);
      } else if (!wasDock) r.frame = requestAnimationFrame(late);
      for (const el of [...list, still, isDock ? null : dock]) add(el, [x(0), x(-POP_PARALLAX * vw)], time);
      if (!r.anims.length) finish();
      return;
    }
    // A pop: what it goes to is the pane above (a deeper detail's), else the phone's list.
    const arriving = pane ? [pane] : app.classList.contains("side") ? visibleKids(app, LIST_SEL) : [];
    if (!arriving.length) return again();
    settle();
    const time = { duration: POP_MS, easing };
    // The dock both screens have stands still over the sheet; one that comes back with the list is under it, and drifts.
    if (wasDock && isDock) {
      sheet?.dock?.remove();
      low();
    }
    for (const el of isDock && !wasDock ? [...arriving, isDock] : arriving) add(el, [x(-POP_PARALLAX * vw * p), x(0)], time);
    add(scrim, [{ opacity: SCRIM_MAX * p }, { opacity: 0 }], time);
    // It rests past the edge, so its last frame never shows it home again.
    if (ghost) Object.assign(ghost.style, x(vw + 48));
    add(ghost, [x((1 - p) * vw), x(vw)], time);
    // The row it was opened from, lit until the list has landed; it fades then as any highlight does (motion.css).
    if (!pane) r.letGo = lightLeftRow(app, move.left);
    if (!r.anims.length) finish();
  };
  queueMicrotask(() => draw(1));
}

// ------------------------------------------------------------------------------------------------ 2. a file grows and shrinks

const growing = new WeakMap<HTMLElement, Animation>();
/** Every file's expansion under way (`cancelSpatialTransitions` ends them all). */
const growingAll = new Set<Animation>();

/**
 * Ends every move under way at once, as a finger takes the screen (`swipeBack.ts`): a phone's slide, and a file's
 * expansion (whose clip and nudge would otherwise fight the pane the finger moves).
 */
export function cancelSpatialTransitions(): void {
  cancelPhoneTransition();
  for (const a of [...growingAll]) {
    try {
      a.cancel();
    } catch {
      /* gone */
    }
  }
  growingAll.clear();
}

/**
 * Grows `el` (a file's surface, the Overlay) out of `from` into where it stands now: its clip opens from the origin's
 * box as a small nudge settles. Read once the turn that drew it is done, before the browser paints it full size even
 * once; on the next frame only where its host is not laid out by then. `defer: false`: laid out already, played at once.
 * Never a `scale`: the file's controls keep their size at every frame. Nothing with less motion, or when it stands where
 * it came from.
 */
export function expandFrom(el: HTMLElement | null | undefined, from: Rect | null | undefined, opts: { radius?: number; ms?: number; defer?: boolean } = {}): void {
  if (!animates(el) || !usable(from) || reducedMotion()) return;
  /** False where it has no box yet: nothing to grow into. */
  const go = (): boolean => {
    const to = el.isConnected ? rectOf(el.getBoundingClientRect()) : null;
    if (!usable(to)) return false;
    if (!differs(from, to)) return true;
    growing.get(el)?.cancel();
    el.dataset.txGrow = "";
    const a = play(el, expandFrames(from, to, opts.radius ?? 12), { duration: opts.ms ?? EXPAND_MS, easing: token("--u-ease", EASE_ARRIVE) }, () => {
      if (growing.get(el) === a) growing.delete(el);
      if (a) growingAll.delete(a);
      delete el.dataset.txGrow;
    });
    if (a) (growing.set(el, a), growingAll.add(a));
    else delete el.dataset.txGrow;
    return true;
  };
  if (opts.defer === false) return void go();
  queueMicrotask(() => {
    if (!go() && typeof requestAnimationFrame === "function") requestAnimationFrame(() => void go());
  });
}

/**
 * A closing file's silhouette: drawn over `from` (where it stood) at once, shrinking onto `to` (what it was opened from,
 * when still on screen) as it fades. The file itself is gone already (closed at once); this takes no touch, is read by
 * no screen reader, and is let go at its end.
 */
export function collapseGhost(from: Rect | null | undefined, to: Element | Rect | null | undefined, opts: { radius?: number; ms?: number } = {}): HTMLElement | null {
  if (!usable(from) || typeof document === "undefined" || !document.body || reducedMotion()) return null;
  // A phone's pop already slides the screen (the file's Full screen) off: one silhouette, never two.
  if (running) return null;
  const target = to ? (typeof (to as Element).getBoundingClientRect === "function" ? rectOf((to as Element).getBoundingClientRect()) : (to as Rect)) : null;
  const ghost = layer("u-tx-ghost u-tx-file", from, document.body);
  if (typeof ghost.animate !== "function") {
    ghost.remove();
    return null;
  }
  const a = play(ghost, collapseFrames(from, usable(target) ? target : null, opts.radius ?? 12), { duration: opts.ms ?? GHOST_CLOSE_MS, easing: token("--u-ease-out", EASE_LEAVE) }, () => ghost.remove());
  if (!a) ghost.remove();
  return ghost;
}

// ------------------------------------------------------------------------------------------------ 3. rows reflow

export interface ReflowRow {
  key: string;
  el: HTMLElement;
}

export interface Reflow {
  /**
   * Before the list's own measure: every row still moving is put where it is laid out (its offset kept), so what the
   * measure reads is true layout. Its move is only lifted off it, its clock still running: `commit`, in the same turn,
   * puts it back or stops it.
   */
  sample(): void;
  /**
   * After the list's own measure, in the same frame: rows moved by a row gone or put back start where they were seen
   * and settle where they stand. A move `sample` lifted goes on as it was, never started again, when its row still
   * settles where it was going to (a measure that found nothing new, a scroll); else it settles from where it was seen.
   * `keys`: the whole list's order (a windowed list's undrawn rows too), else the rows'.
   */
  commit(rows: readonly ReflowRow[], keys?: readonly string[]): void;
  /**
   * The list is about to change (its rows' mutation seen, its measure not yet run): a scroll from now until `commit` is
   * the browser holding the rows in view for it (scroll anchoring), never the member's, so where the list stood before
   * it is kept. A list that relies on the browser's scroll anchoring from its very first change passes `{ anchor: true }`
   * to `createReflow`: else the scroller is first found here.
   */
  markDirty(): void;
  /** Forgets what it saw (the list swapped for another). */
  reset(): void;
  /** Stops every row's move (a list going away). */
  dispose(): void;
}

/** A swipe row under a finger or open: never moved under it. */
const swiping = (el: Element) => {
  const sw = (el as HTMLElement).dataset?.sw;
  return sw === "drag" || sw === "open" || !!el.querySelector?.('[data-sw="drag"], [data-sw="open"]');
};

/**
 * A list's bounded FLIP reflow. `container`: the box tops are read from (a scroll moves it and its rows alike, so a
 * scroll is never a move). A width change (a resize, a turn) is not a move either: it is only seen again.
 *
 * `anchor`: the list's scroller is found, and heard, from its first commit (the Inbox: a change's first `markDirty`
 * then forces no layout of its own, and a cached list's first clear never bounces). Left out, it is found only once a
 * change is first marked (`markDirty`): a list that has marked none (`<Windowed>`, whose measure runs on its own
 * scrolls, until its keys change under a focused row in view) never looks for a scroller nor hears a scroll.
 */
export function createReflow(container: () => HTMLElement | null | undefined, opts?: { anchor?: boolean }): Reflow {
  let tops = new Map<string, number>();
  let keys: string[] = [];
  let width = -1;
  const moving = new Map<HTMLElement, { anim: Animation; key: string }>();
  /** Offsets of the moving rows as `sample` saw them, by key. */
  let carried = new Map<string, number>();
  /** Moving rows whose animation `sample` lifted off them (its effect has no target), until `commit` in the same turn. */
  const lifted = new Map<HTMLElement, KeyframeEffect>();
  /** Rows that went, and when: one of them back (Undo) is put back; a row never seen is new, and moves nothing. */
  const gone = new Map<string, number>();
  const GONE_MS = 60_000;
  /**
   * The scroller the list scrolls in, and where it was scrolled to as the rows were last seen (kept with the member's
   * scrolling while no change is pending). A change's rows are read from the list's top, as ever; only a scroll that
   * came with the change (`markDirty` until `commit`: the browser's scroll anchoring holding the rows in view as one
   * goes above the fold) is taken out, so those rows never bounce. A scroll of the member's, or a layout shift above
   * the list with no scroll (a banner shown or put away), never moves a row.
   */
  let scroller: Element | null = null;
  let keptScrollTop: number | null = null;
  let dirty = false;
  /** Whether the list's scroll is followed at all: from the start (`anchor`), else from its first change marked. */
  let trackAnchor = !!opts?.anchor;
  /** Where `scroller`'s scroll events are heard: the page's own scroller says them on the window. */
  let heard: EventTarget | null = null;
  const pageScroller = (): Element | null => (typeof document !== "undefined" ? document.scrollingElement ?? null : null);
  const scrollTopOf = (el: Element | null): number => (el ? (el as HTMLElement).scrollTop || 0 : 0);
  const onScroll = () => {
    if (!dirty) keptScrollTop = scrollTopOf(scroller);
  };
  const unlisten = () => {
    heard?.removeEventListener?.("scroll", onScroll);
    heard = null;
  };
  /** The list's nearest scroller (by its `overflow-y`), else the page's; heard while kept, found again once let go. */
  const resolveScroller = (box: HTMLElement) => {
    if (scroller && scroller.isConnected !== false && box.isConnected && (scroller === pageScroller() || scroller.contains?.(box))) return;
    unlisten();
    scroller = null;
    for (let el: Element | null = box.parentElement; el; el = el.parentElement) {
      let y = "";
      try {
        y = getComputedStyle(el).overflowY;
      } catch {
        y = "";
      }
      if (/(auto|scroll|overlay)/.test(y)) {
        scroller = el;
        break;
      }
    }
    scroller ??= pageScroller();
    if (!scroller) return;
    const target: EventTarget | null = scroller === pageScroller() && typeof window !== "undefined" ? window : scroller;
    if (target && typeof target.addEventListener === "function") {
      target.addEventListener("scroll", onScroll, { passive: true });
      heard = target;
    }
    keptScrollTop = null;
  };
  const stop = (el: HTMLElement) => {
    lifted.delete(el);
    const m = moving.get(el);
    if (!m) return;
    moving.delete(el);
    try {
      m.anim.cancel();
    } catch {
      /* gone */
    }
  };
  /** Takes a move off its row without ending it; false where the page cannot (it is stopped then). */
  const lift = (el: HTMLElement, anim: Animation): boolean => {
    const effect = anim.effect as KeyframeEffect | null | undefined;
    if (!effect || effect.target !== el) return false;
    try {
      effect.target = null;
    } catch {
      return false;
    }
    lifted.set(el, effect);
    return true;
  };
  /**
   * Puts a lifted move back on its row: where its clock says by now, as if never lifted. One the browser has yet to
   * start (a frame or more after it is played, on a busy page) is started here: put back, it waits for its start anew,
   * and a measure on every frame (a scroll) would hold it on its first frame for as long as it went on.
   */
  const putBack = (el: HTMLElement) => {
    const effect = lifted.get(el);
    lifted.delete(el);
    if (!effect) return;
    effect.target = el;
    const anim = moving.get(el)?.anim;
    const at = document.timeline?.currentTime;
    if (anim && anim.startTime === null && typeof at === "number") anim.startTime = at - Number(anim.currentTime ?? 0);
  };
  const stopLifted = () => {
    for (const el of [...lifted.keys()]) stop(el);
  };
  const move = (el: HTMLElement, key: string, dy: number, ms: number, ease: string, enter = false) => {
    stop(el);
    if (!animates(el)) return;
    const frames: Keyframe[] = enter ? [{ opacity: 0 }, { opacity: 1 }] : [{ transform: `translate3d(0, ${dy}px, 0)` }, { transform: "translate3d(0, 0, 0)" }];
    const a = play(el, frames, { duration: ms, easing: ease }, () => {
      if (moving.get(el)?.anim === a) moving.delete(el);
    });
    if (a) moving.set(el, { anim: a, key });
  };
  return {
    sample() {
      carried = new Map();
      // Lifted by a measure that never came to its commit: not to be put back this late.
      stopLifted();
      // Every offset is read before any row is touched: one style pass, not one a row.
      for (const [el, m] of moving) {
        let y = 0;
        try {
          y = el.isConnected ? translateYOf(getComputedStyle(el).transform) : 0;
        } catch {
          y = 0;
        }
        if (y && el.isConnected) carried.set(m.key, y);
      }
      for (const [el, m] of [...moving]) if (!el.isConnected || !lift(el, m.anim)) stop(el);
    },
    commit(rows, all) {
      const box = container();
      if (!box || !box.isConnected) {
        stopLifted();
        return void (carried = new Map());
      }
      const base = box.getBoundingClientRect();
      const next = new Map<string, number>();
      const byKey = new Map<string, HTMLElement>();
      for (const r of rows) {
        const t = r.el.getBoundingClientRect();
        if (t.height <= 0 && t.width <= 0) continue;
        next.set(r.key, t.top - base.top);
        byKey.set(r.key, r.el);
      }
      const order = all ? [...all] : rows.map((r) => r.key);
      const w = Math.round(base.width);
      const resized = width >= 0 && Math.abs(w - width) > 1;
      // What was seen: where each row stood, from the list's top, and how far off it a moving row was. A scroll that came
      // with the change (scroll anchoring, while dirty) is taken out: the rows it held still on screen stay still.
      let shift = 0;
      if (trackAnchor) {
        resolveScroller(box);
        const scrollNow = scrollTopOf(scroller);
        shift = dirty && keptScrollTop !== null ? -(scrollNow - keptScrollTop) : 0;
        keptScrollTop = scrollNow;
      }
      const seen = new Map<string, number>();
      for (const [k, y] of tops) seen.set(k, y - shift);
      for (const [k, y] of carried) if (seen.has(k)) seen.set(k, seen.get(k)! + y);
      dirty = false;
      const held = carried;
      carried = new Map();
      const prevKeys = keys;
      const t = now();
      const is = new Set(order);
      for (const k of prevKeys) if (!is.has(k)) gone.set(k, t);
      for (const [k, at] of gone) if (t - at > GONE_MS) gone.delete(k);
      const back = new Set(order.filter((k) => gone.has(k)));
      for (const k of back) gone.delete(k);
      tops = next;
      keys = order;
      width = w;
      if (resized || reducedMotion()) return stopLifted();
      const vh = typeof window !== "undefined" ? window.innerHeight : 0;
      const visible = (k: string) => {
        const el = byKey.get(k);
        if (!el || !vh) return true;
        const t = el.getBoundingClientRect();
        const was = seen.has(k) ? base.top + seen.get(k)! : t.top;
        return (t.bottom > 0 && t.top < vh) || (was + t.height > 0 && was < vh);
      };
      const plan = reflowPlan(seen, next, prevKeys, order, { visible, skip: (k) => swiping(byKey.get(k)!), returning: (k) => back.has(k) });
      // A lifted move whose row still stands where it was going to has nothing to make up for: it goes on, not again.
      // Only now, past the last read of where rows are laid out.
      const going = new Set<string>();
      for (const el of [...lifted.keys()]) {
        const k = moving.get(el)?.key ?? "";
        const left = byKey.get(k) === el && seen.has(k) ? seen.get(k)! - next.get(k)! - (held.get(k) ?? 0) : NaN;
        if (Math.abs(left) < 0.5 && !swiping(el)) (going.add(k), putBack(el));
        else stop(el);
      }
      const ms = msOf(token("--u-move", ""), REFLOW_MS);
      const ease = token("--u-ease", EASE_ARRIVE);
      if (plan.trigger) {
        for (const [k, dy] of plan.moves) if (!going.has(k)) move(byKey.get(k)!, k, dy, ms, ease);
        for (const k of plan.enters) move(byKey.get(k)!, k, 0, ms, ease, true);
        return;
      }
      // No row gone or put back: rows whose place changed mid-move settle from where they were seen.
      for (const k of held.keys()) {
        if (going.has(k)) continue;
        const el = byKey.get(k);
        const was = seen.get(k);
        const at = next.get(k);
        if (!el || was === undefined || at === undefined || swiping(el)) continue;
        const dy = Math.round((was - at) * 100) / 100;
        if (Math.abs(dy) >= 1) move(el, k, dy, ms, ease);
      }
    },
    markDirty() {
      // The first change marked: its scroller is found now, and where it stands kept, before the change is laid out.
      if (!trackAnchor) {
        trackAnchor = true;
        const box = container();
        if (box && box.isConnected) {
          resolveScroller(box);
          keptScrollTop = scrollTopOf(scroller);
        }
      }
      dirty = true;
    },
    reset() {
      for (const el of [...moving.keys()]) stop(el);
      tops = new Map();
      keys = [];
      width = -1;
      carried = new Map();
      keptScrollTop = null;
      dirty = false;
    },
    dispose() {
      for (const el of [...moving.keys()]) stop(el);
      carried = new Map();
      unlisten();
      scroller = null;
    },
  };
}
