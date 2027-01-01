// A thread follows its end and lets go of it (Thread.tsx): whether it is held there (`stuck`), what is the reader's
// own doing (a wheel, a finger, a key, a pointer held on it) and what is only the page moving (a turn redrawn
// shorter, the pane resized, the list keeping the turn read in place), and the watches that put it back at its end
// before a frame is drawn. Its own module so what Thread.tsx runs is what the long list's browser model
// (test/virtual-scroll-anchor.tear.tsx) mounts, line for line.

import { onCleanup } from "solid-js";
import type { useVirtual } from "./virtual";
import { movedPast } from "../kit/contextMenuModel";
import { isPassedThroughWheel } from "../shell/scrollPassThrough";
import { paneOwnsKey } from "./paneScope";
import { sayHeldEnd } from "./heldEnd";

/** How far down its screen a thread's top is covered (px): the question answered lies there, faded out (`.rdk`, discussions.css). */
const COVER = 72;
/** Where the fade under that question begins (px): a code block whose top is from here down has its header and all its code in sight. */
const CLEAR = 48;
/** How long after its turns are first in a thread is still opening (held at its end whatever the layout does). */
export const OPEN_MS = 1000;
/** The least of that left once the whole of its window is in, where its newest turns came a moment before the rest (`Window.hydrating`). */
export const OPEN_WHOLE_MS = 500;
/** The longest a thread is opening, its turns in or not (a window that never comes). */
export const OPEN_MAX_MS = 8000;
/** How many frames a fling's next scroll down stays the reader's, after its last one or the input that began it, however long they take. */
const COAST_FRAMES = 3;

/** What of the long list (virtual.ts) the follow tells: let go of just now, scrolled, resized, to measure in a frame. */
export type FollowList = Pick<ReturnType<typeof useVirtual>, "capture" | "scrolled" | "resized"> & Partial<Pick<ReturnType<typeof useVirtual>, "measure">>;

/**
 * How far a finger has gone before a pointer the browser cancels is one it took to scroll with (Android from 8, an iPhone
 * or iPad about 10): under it, the system took the finger (a call, a palm), and nothing scrolls.
 */
export const PAN_FROM = 5;
/** Scrolled down to within this of the end by the reader's own input, the thread is held there again at once. */
export const NEAR_END = 8;
/**
 * Let go of its end, a scroll this far short of it (px) reads no more of the page than where the scroll is: nothing at the
 * end is near, so how tall the turns and the pane are is taken as last read (a frame ago, by the list's own look).
 */
const FAR_FROM_END = 200;
/** Higher than the end clamping would leave the scroll by more than this (px), something else scrolled it up. */
const PAST_CLAMP = 40;
/** How long since the thread last scrolled before it is at rest (a fling's frames come one a frame apart). */
export const SCROLL_REST_MS = 150;

/** How long the glide to where a Send or Jump to latest goes takes (ms), eased out: fast off, slow in. */
export const GLIDE_MS = 280;
/** The longest one goes on (ms), however often where it goes moves meanwhile (a reply streaming in). */
export const GLIDE_MAX_MS = 900;
/** This near where it goes (px), there is nothing to see move: it is put there. */
export const GLIDE_LEAST = 2;
/** Where it goes moved this far in one frame, nearly there: it eases again for `GLIDE_AGAIN_MS`, never makes it up at once. */
const GLIDE_AGAIN = 24;
const GLIDE_AGAIN_MS = 180;
/** A frame moves it on by no more than this (ms): a slow page glides in fewer, longer steps, never in one. */
const GLIDE_FRAME_MS = 50;

/** A glide (`ThreadFollow.glide`): the reader's own Send or Jump to latest, taken where it goes in one move. */
export interface Glide {
  /** Where the scroll is going, read anew each frame; null: not known yet (what it goes to is not drawn), it waits. */
  to: () => number | null;
  /** In its first frame, before it moves: the turns it ends on drawn (virtual.ts `tail`). */
  ready?: () => void;
  /**
   * Whether where it goes is a turn's own place just now: that moves as turns above it change (its copy come in its place, one
   * drawn again), and so does everything on screen. The glide then keeps how far it still has to go, and moves with it at
   * once, so what it goes to only ever comes nearer on screen.
   */
  withTurn?: () => boolean;
  /** It got there (never when it was called off). */
  done?: () => void;
  /** Its first step now, not in the next frame: from the reader's own press, where the page may be brought up to date. */
  now?: boolean;
}

/**
 * How much of what is left a glide goes in a step: `gone` of `span` ms eased already, `ms` more (a cubic ease-out, taken
 * as a share of what is left, so where it goes may move under it with no jump).
 */
export const glideShare = (gone: number, ms: number, span: number): number => {
  const left = 1 - gone / span;
  const then = 1 - (gone + ms) / span;
  return then <= 0 || left <= 0 ? 1 : 1 - (then / left) ** 3;
};

export interface ThreadFollow {
  /** Held at the end: the reader is at the end and has not scrolled away. */
  stuck: boolean;
  /** When the reader last scrolled up on purpose (`performance.now()`), -Infinity once that is over. */
  upAt: number;
  /** When the reader's own input last came (`performance.now()`), -Infinity once it no longer counts. */
  intent: number;
  /** The reader's hand is on the thread, or their input came within 1.2s. */
  own(): boolean;
  /** The reader scrolled up within 1.2s. */
  goingUp(): boolean;
  /** The thread may put itself at its end. */
  follows(): boolean;
  /** Held at its end, as the long list reads it (`useVirtual`'s `atEnd`). */
  atEnd(): boolean;
  /** A finger or the main button on the thread (`useVirtual`'s `hand`). */
  hand(): boolean;
  /**
   * That hand may be scrolling it: a held button, or a finger gone further than a tap's wobble since it landed. A finger
   * that only rests (or taps) moves nothing: a scroll that moves under it is the page's.
   */
  scrolling(): boolean;
  /** Still opening: held at its end whatever the layout does. */
  opening(): boolean;
  /** The thread's turns are in: it stops opening `ms` from now (once). */
  opened(ms: number): void;
  /**
   * Opened again at its end, its turns drawn anew (the live tail back in place of a window jumped to): held there
   * whatever the layout does, as when it opened, until `opened` or the reader's own input.
   */
  reopen(): void;
  /** How tall the turns are, read now (a layout), the lowest kept for `onScroll`. */
  tall(el: HTMLElement): number;
  /** A height read by someone else (the list's measuring, the pane's): a turn shorter for that moment clamped the scroll then. */
  noteMeasure(h: number): void;
  /**
   * The list scrolled the thread itself (keeping the turn read in place): that scroll is not the reader's. With how tall
   * the turns and the pane were as it wrote it (read for the write itself), the next scroll is read against those.
   */
  noteTop(top: number, height?: number, view?: number): void;
  /** To the end now. */
  endNow(): void;
  /** To the end in the next frame; `force`: whatever the reader does. */
  toEnd(force?: boolean): void;
  /**
   * Taken to `g.to()` in one eased move, where it goes read again each frame. Until it is there the thread does not follow
   * its end (`follows`), so nothing else writes its scroll there first. Any input of the reader's calls it off where it
   * is, the end let go of. Put there at once with less motion asked for (`still`), or nearly there already.
   */
  glide(g: Glide): void;
  /** A glide is under way. */
  gliding(): boolean;
  /** Turns changed where a glide goes (`withTurn`): put where it is among them now, before the frame is drawn. */
  regrip(): void;
  /** Calls a glide off where it is, the end still held: the screen goes somewhere else at once. */
  stopGlide(): void;
  /** Tell the watch on every change that the end was held or let go of. */
  watchEnd(): void;
  /** The thread's scroll (its `onScroll`). */
  onScroll(): void;
  /** The reader's own input on the thread (a wheel, a finger, a press, a key). */
  reader(e: Event): void;
  /**
   * Once the thread is on the page (`onSettled`): its watches and listeners, and their teardown. `end: false`: not put
   * at its end on the first frame (Back to a reading kept as its file was Expanded, `#31183`).
   */
  mount(opts?: { end?: boolean }): (() => void) | undefined;
}

/** The threads on the page, by their scroller: what each is told of a layout read inside it (`noteLayoutRead`). */
const reads = new WeakMap<Element, (height: number) => void>();

/**
 * A part of a thread has just read its own layout (useClamp.ts): the thread it stands in, if any, is told how tall its
 * turns were then. A turn drawn anew (a message sent, once the hub has it) is shorter until its parts have measured
 * themselves, so that read pulls a thread held at its end up: untold, it takes that for the reader scrolling away, and
 * the reply comes in out of sight. The layout is clean here, so the height costs no other.
 */
export function noteLayoutRead(part: Element): void {
  for (let n = part.parentElement; n; n = n.parentElement) {
    const note = reads.get(n);
    if (note) return note(n.scrollHeight);
  }
}

export function createThreadFollow(o: {
  scroller: () => HTMLElement | undefined;
  /** The long list, read once it is made (it is made from this follow's own reads). */
  list: () => FollowList;
  /** A window jumped to, away from the live tail: its foot is not the thread's end. */
  detached?: () => boolean;
  /** A reply is streaming in at the end. */
  streaming?: () => boolean;
  /** Told whether it is held at its end each time the reader's scroll or input settles it (Jump to latest). */
  onStuckChange?: (stuck: boolean) => void;
  /** After each scroll is told to the list. */
  onScrolled?: () => void;
  /** After each resize the watch tells (the pane shown). */
  onResize?: () => void;
  /**
   * A message just sent is held at the top of the screen (promptAnchor.ts), or the room left below it is still drawn:
   * the thread never puts itself at its end meanwhile, its own Send's end included (the anchor puts the screen).
   */
  held?: () => boolean;
  /**
   * A reply parked just past the fold, no room below it: the end clamping its scroll (its turns shorter for a moment) is
   * told (`onResize`) before the frame is drawn, as it is while a prompt is held, so it can be put back.
   */
  parked?: () => boolean;
  /**
   * The end let go of by the page's own say (a write to `stuck`: Find revealing a match, a card or a reading walked to,
   * a row kept in place), not by the reader's scroll or input (those tell `onStuckChange`).
   */
  onLetGo?: () => void;
  /** Less motion asked for (appearance/motion.ts): a glide is put where it goes at once. */
  still?: () => boolean;
}): ThreadFollow {
  const detached = o.detached ?? (() => false);
  const held = o.held ?? (() => false);
  const parked = o.parked ?? (() => false);
  const sync = (s: boolean) => o.onStuckChange?.(s);
  // Held at the end: the reader is at the end and has not scrolled away. Only the reader's own scroll (a wheel, a
  // touch, a key, the scrollbar) lets go of it; a scroll the page made (a status row gone, a spacer resized, the end
  // clamped) never does, so a growing turn never unpins the thread under the reader.
  let stuck = true;
  // Watching every change in the thread is only for keeping it at its end: set up once the thread is on the page
  // (`mount`), and told each time the end is held or let go.
  let watchEnd: (() => void) | undefined;
  // Starts holding the end every frame again (`mount`), for a thread opened again.
  let rehold: (() => void) | undefined;
  let intent = -Infinity;
  // A pointer held down on the thread (its scrollbar's thumb above all, held a while before it is dragged) is the
  // reader's until it is let go.
  let pressed = false;
  // Fingers on the thread now (a pan's pointer is cancelled as it starts, so `pressed` does not say a finger rests).
  let touching = 0;
  let touchAt = -Infinity;
  const hand = () => pressed || (touching > 0 && performance.now() - touchAt < 4000);
  const own = () => pressed || performance.now() - intent < 1200;
  // When the reader last scrolled up on purpose (a wheel or a finger up, an up key): the end is let go of at once, and
  // nothing the thread does on its own takes them back down while their hand is on it.
  let upAt = -Infinity;
  const goingUp = () => performance.now() - upAt < 1200;
  // Frames drawn since the reader's last input down (`reader`), or the last scroll down of their fling since
  // (`onScroll`), counted only for a few: its next scroll, the first too, comes a frame or so later however long a frame
  // takes. On a slow page (a long reply streaming, frames of a second or more) that is past the time the reader's input
  // is remembered (`own`), and the fling would no longer be theirs.
  let coast = Infinity;
  let coastFrame = 0;
  const coasting = () => coast <= COAST_FRAMES;
  const coastOn = () => {
    // No frames to count (no requestAnimationFrame): never a coast, so it never outlasts the reader's input.
    if (typeof requestAnimationFrame !== "function") return void (coast = Infinity);
    coast = 0;
    if (coastFrame) return;
    const tick = () => {
      coastFrame = 0;
      if (++coast <= COAST_FRAMES) coastFrame = requestAnimationFrame(tick);
    };
    coastFrame = requestAnimationFrame(tick);
  };
  // The thread may put itself at its end: held there, and the reader is neither holding it nor scrolling it up.
  // Never on a window jumped to, away from the live tail: its foot is not the thread's end (Find, Wave F).
  // Nor while it glides to where it goes: put at its end then, it would be there in one jump.
  const follows = () => stuck && !pressed && !goingUp() && !detached() && !held() && !gliding;
  // How tall the turns are, read now. Reading it lays the page out now: turns that are shorter for that moment (one
  // redrawn, about to grow back) clamp the scroll then, so the lowest read is kept for the next scroll to know that
  // clamp for what it is (`onScroll`), never the reader scrolling up.
  const tall = (el: HTMLElement) => {
    const h = (known = el.scrollHeight);
    lowest = Math.min(lowest, h);
    return h;
  };
  const noteMeasure = (h: number) => {
    lowest = Math.min(lowest, h);
    // Told as none (the spacers drawn shorter, virtual.ts), it is no height read: the next scroll reads it.
    known = h;
    // Only ever higher between two scrolls: a turn shorter for a moment (one redrawn, about to grow back) is no end.
    if (h > laidOut) laidOut = h;
  };
  // To the end now: one read of how tall the turns are (a layout, if anything changed since the last), then one write,
  // and only when it is short of the end. For what runs once the page is laid out already: an animation frame, a resize
  // or a scroll, the reader's own input.
  const endNow = () => {
    const el = o.scroller();
    if (!el) return;
    const h = tall(el);
    if (h - el.scrollTop - el.clientHeight > 1) el.scrollTop = h;
    // Where it is, as the next scroll is read against: the end it settled at, not the one before. At the end already (a
    // turn shorter clamped the scroll there before its scroll was heard), that clamp is the page's, never the reader's.
    seen(el.scrollTop, h, el.clientHeight);
  };
  // The scroll as the next one is read against. A rubber band past either end (a WebKit phone or iPad) is where it
  // springs back to: the spring back is no move of the reader's. Read against the scroll as it is now, any turn shorter
  // or pane resized before it (`lowest`, `viewMoved`) is in it already: kept, they would read the reader's next scroll
  // up as the end clamping, however long after, and put it back at the end.
  const seen = (top: number, height: number, view: number) => {
    lastTop = Math.max(0, Math.min(top, height - view));
    lastHeight = known = height;
    laidOut = height;
    lastView = view;
    lowest = Infinity;
    viewMoved = false;
    redrawn = false;
    tookOut = false;
    putBack.clear();
  };
  // The thread's pane as last laid out had room: told by the resize watch (`mount`), never read here. A thread
  // whose pane is hidden is not put at its end until it is shown again (the watch then does it).
  let paneShown = true;
  // To the end in the next frame, before it is drawn: asked for as often as pieces stream in, done once a frame, so the
  // page is laid out once a frame and not once a piece. It is asked for only while the thread follows its end; in that
  // frame it still goes there unless the end was let go of or the reader scrolled up since (a press alone, with no way
  // up, keeps the pieces that came before it: they were asked for while it followed). `force`: whatever the reader
  // does (the thread opened, the reader's own Send).
  let ending = 0;
  let endForce = false;
  const toEnd = (force = false) => {
    endForce ||= force;
    if (ending) return;
    ending = requestAnimationFrame(() => {
      ending = 0;
      const forced = endForce;
      endForce = false;
      const scroller = o.scroller();
      if (!scroller?.isConnected || !paneShown) return;
      if (held() || gliding) return;
      if (forced || (stuck && !goingUp())) endNow();
    });
  };
  // The glide under way (`Glide`): where it is (`at`, kept to the fraction the scroll may round away), what the scroll
  // read once written there (`wrote`), where it was going as last read, how far that was from it (`left`), and how much of
  // its ease is gone.
  let gliding: (Glide & { asked: number; looked: number; began: number; last: number; at: number; wrote: number; goal: number | null; left: number; gone: number; span: number; frame: number }) | undefined;
  const stopGlide = () => {
    if (gliding?.frame) cancelAnimationFrame(gliding.frame);
    gliding = undefined;
  };
  /** Which way it goes: down (1), as to an end not read yet, or up (-1). */
  const ahead = (g: NonNullable<typeof gliding>) => (g.goal !== null && g.goal < g.at ? -1 : 1);
  // Written, and read as the next scroll is read against: the glide's own scroll is never the reader's.
  const glideTo = (g: NonNullable<typeof gliding>, el: HTMLElement, top: number) => {
    g.at = top;
    el.scrollTop = top;
    g.wrote = el.scrollTop;
    if (g.goal !== null) g.left = g.goal - top;
    seen(g.wrote, tall(el), el.clientHeight);
  };
  const regrip = () => {
    const g = gliding;
    const el = o.scroller();
    if (!g?.last || g.goal === null || !el?.isConnected) return;
    const to = g.to();
    if (gliding !== g || to === null || !g.withTurn?.()) return;
    const at = Math.max(0, to) - g.left;
    g.goal = Math.max(0, to);
    if (Math.abs(at - el.scrollTop) > 1) glideTo(g, el, at);
  };
  const glideStep = () => {
    const g = gliding;
    if (!g) return;
    g.frame = 0;
    const el = o.scroller();
    if (!el?.isConnected) return stopGlide();
    const next = () => {
      if (gliding === g) g.frame = requestAnimationFrame(glideStep);
    };
    if (!g.last) {
      g.ready?.();
      if (gliding !== g) return;
      g.at = g.wrote = el.scrollTop;
      // What is on screen is held from here, as scrolled up: turns above it measured on the way move nothing on screen.
      o.list().capture();
    }
    const to = g.to();
    if (gliding !== g) return;
    // Told once the turns it ends on are drawn: a slow phone can take longer over them than the whole move is given
    // (`GLIDE_MAX_MS`), and would then be put there at once.
    const now = performance.now();
    // Its first frame moves it a frame's worth: it sets off as it is asked for, not a frame later.
    const ms = g.last ? Math.min(GLIDE_FRAME_MS, Math.max(1, now - g.last)) : 16;
    g.last = now;
    // What it goes to is not drawn yet: it waits where it is, its ease not begun.
    g.looked ||= now;
    if (to === null && now - g.looked < GLIDE_MAX_MS) return next();
    g.began ||= now;
    const goal = to === null ? g.at : Math.max(0, to);
    if (g.goal !== null && g.withTurn?.()) g.at = goal - g.left;
    else if (g.goal !== null && Math.abs(goal - g.goal) > GLIDE_AGAIN && g.span - g.gone < GLIDE_AGAIN_MS) (g.gone = 0), (g.span = GLIDE_AGAIN_MS);
    g.goal = goal;
    // A pane not on screen (its height none) has nothing to see move, nor has one with less motion asked for.
    const there = !paneShown || o.still?.() || Math.abs(goal - g.at) <= GLIDE_LEAST || now - g.began > GLIDE_MAX_MS || g.gone + ms >= g.span;
    glideTo(g, el, there ? goal : g.at + (goal - g.at) * glideShare(g.gone, ms, g.span));
    g.gone += ms;
    if (!there) return next();
    gliding = undefined;
    g.done?.();
    // There, and following its end again: whatever came in on the way is caught up with now.
    if (follows()) endNow();
    sync(stuck);
    watchEnd?.();
    o.list().scrolled();
    o.onScrolled?.();
  };
  const glide = (g: Glide) => {
    stopGlide();
    gliding = { ...g, asked: performance.now(), looked: 0, began: 0, last: 0, at: 0, wrote: 0, goal: null, left: 0, gone: 0, span: GLIDE_MS, frame: 0 };
    if (g.now) glideStep();
    else gliding.frame = requestAnimationFrame(glideStep);
  };
  onCleanup(() => {
    stopGlide();
    if (ending) cancelAnimationFrame(ending);
    ending = 0;
    if (coastFrame) cancelAnimationFrame(coastFrame);
    coastFrame = 0;
  });
  // Opening: from the thread drawn until a moment after its turns are first in (their words, code and pictures drawn,
  // the Desk settled), only the reader's own input lets go of the end, and the end is held frame by frame. A turn
  // redrawn as it opens (plain words made markdown, code highlighted) can get shorter and grow back between two
  // scrolls: the end clamping then reads as a scroll up, and was let go of, leaving the thread short of its end.
  let openedAt = performance.now();
  let openUntil = Infinity;
  const opening = () => performance.now() < Math.min(openUntil, openedAt + OPEN_MAX_MS) && !own();
  const opened = (ms: number) => {
    if (openUntil === Infinity) openUntil = performance.now() + ms;
  };
  let lastTop = 0;
  let lastHeight = 0;
  let lastView = 0;
  // How tall the turns were as last laid out: at the last scroll, or since, as the resize watch saw them grow (`mount`)
  // or the long list measured them (`noteMeasure`).
  // The end as it stood a frame ago, where `lastHeight` can be one from long before (no scroll since).
  let laidOut = 0;
  // How tall the turns were when last read by anyone, the last of them (`laidOut` keeps the most since the last scroll).
  let known = 0;
  // The shortest the turns were, and whether the pane resized, at any layout since the last scroll: scroll events come
  // once a frame, so the turns can get shorter (clamping the scroll) and grow back between two of them.
  let lowest = Infinity;
  let viewMoved = false;
  // A turn drawn again (its code coloured, a table or a card put in its words' place), or turns drawn or let go
  // of above it, since the scroll was last read (`mount`'s watch of every change). WebKit can lay such a turn out twice in one
  // layout, short and then whole, and leave the scroll where the short one clamped it: no read ever finds the turns
  // shorter (`lowest`), and the scroll it tells of reads as the reader going up.
  let redrawn = false;
  // A row of the thread's own taken out since the scroll was last read, and the rows put in after it (`mount`'s watch of
  // every change): a message just sent, drawn again as the hub's copy of it at the foot. Laid out between the two, by
  // anything at all, the thread was shorter by what came after, and the end clamped the scroll there.
  let tookOut = false;
  const putBack = new Set<HTMLElement>();
  // How much of the thread those rows are, each with the room above it: measured, never guessed, so a scroll up further
  // than they could have clamped it is still the reader's.
  const putBackRoom = (el: HTMLElement) => {
    let room = 0;
    for (const n of putBack) {
      if (n.parentElement !== el) continue;
      let over = n.previousElementSibling as HTMLElement | null;
      // The room's own box (`.th-reach`) is out of the turns' flow: no row stands under it.
      while (over?.classList.contains("th-reach")) over = over.previousElementSibling as HTMLElement | null;
      room += over ? Math.max(0, n.offsetTop + n.offsetHeight - over.offsetTop - over.offsetHeight) : n.offsetHeight;
    }
    return room;
  };
  // When the thread last scrolled, by anyone: a fling coasts on long after the reader's input stops counting (`own`).
  let scrolledAt = -Infinity;
  const onScroll = () => {
    const scroller = o.scroller();
    if (!scroller) return;
    scrolledAt = performance.now();
    const list = o.list();
    // The glide's own scroll, or a flick's still coasting on the compositor under it (no input of the reader's behind it):
    // the next step puts it where the glide is, or goes on from there where the flick took it further the same way (never
    // drawn back against it). The list draws what comes near all the same.
    if (gliding) {
      const { goal, wrote } = gliding;
      const way = ahead(gliding);
      if (gliding.last && goal !== null && (scroller.scrollTop - wrote) * way > 1) {
        const on = way > 0 ? Math.min(goal, scroller.scrollTop) : Math.max(goal, scroller.scrollTop);
        if ((on - gliding.at) * way > 0) (gliding.at = gliding.wrote = on), (gliding.left = goal - on);
      }
      seen(scroller.scrollTop, scroller.scrollHeight, scroller.clientHeight);
      return list.scrolled();
    }
    // A fling up in a long thread, scroll after scroll, a frame apart: the end is nowhere near, and what it would be read
    // against is what the list's look read since the last one. Never with a prompt's room drawn: it ebbs as the reader goes
    // up, so the end comes nearer than was last read.
    const at = scroller.scrollTop;
    const far = !stuck && !held() && !viewMoved && lastView > 0 && at + lastView < Math.min(known, lastHeight) - FAR_FROM_END;
    const height = far ? known : scroller.scrollHeight;
    const view = far ? lastView : scroller.clientHeight;
    // Pulled past either end (a WebKit rubber band, past the end or the top) is read as at it: the spring back to it
    // is no scroll up, nor down to the end.
    const top = Math.max(0, Math.min(at, height - view));
    const gap = height - at - view;
    // The turns or the pane changed size since the last scroll: a turn streaming in, turns drawn and measured, the
    // composer growing or shrinking as it is typed in (B21).
    const again = redrawn;
    // Rows put back in where one was taken out: how short the thread was between the two, as no read may have found it.
    if (stuck && putBack.size) lowest = Math.min(lowest, height - putBackRoom(scroller));
    const resized = height !== lastHeight || view !== lastView || lowest !== Infinity || viewMoved || again;
    // Only the turns getting shorter or the pane resizing pulls the scroll back (the end clamping it): content growing
    // below never moves it up, so a scroll up while a turn streams is the reader's, however it came (a held scrollbar,
    // keys, find in the page, a screen reader).
    // Nor does it pull the scroll higher than the end the shortest of them left: well past that (a wheel scrolled on the
    // compositor, told before the wheel itself is, in the frame a status row at the foot goes), it is the reader's. Taken
    // for the clamp, they would be put back at the end for a frame. Not with a turn just drawn again (`redrawn`), whose
    // shortest was never read.
    const shortest = Math.min(height, lowest);
    const past = !again && view === lastView && !viewMoved && top < shortest - view - PAST_CLAMP;
    const clamped = !past && (shortest < lastHeight || view !== lastView || viewMoved);
    // Moved up and away from the end by anything but the end clamping (the reader, or the app bringing something into
    // sight): let go.
    const fell = top < lastTop - 2;
    // Down to the end as it stood at the last scroll: a fling that ran into the end while turns grew below it.
    const reached = top + view >= lastHeight - 4;
    // Down to the end as it was last laid out (a frame ago at most, or as of the last scroll): whatever is below now came
    // after the scroll got there. On a slow page (a long reply streaming, each frame long) a frame's pieces can be more
    // than the 40 the end at the last scroll is allowed.
    const caught = laidOut > 0 && top + view >= laidOut - 4;
    const up = fell && !clamped;
    // However slowly: a fling's last frames (a trackpad's, an iPad's or an iPhone's momentum) move by a fraction of a
    // pixel as they come to rest at the end.
    const down = top > lastTop + 0.05;
    // How far the screen itself went up: the end moving away as turns grow below is no move of it.
    const rose = lastTop - top;
    const grew = height > lastHeight;
    seen(top, height, view);
    // Held at the end, it is let go of by the reader moving it up (any distance: a trackpad's few pixels too), or moving
    // it away from the end; by anything else (find in the page, a screen reader) only once it is away from the end and
    // the thread has opened. Let go of, it is held again only when the reader's own scroll comes back down to the end:
    // never because the end came near on its own or the page moved it (a status row gone, a turn shorter, turns drawn
    // or measured), nor while they are scrolling up.
    // With the reader's hand on it, only the screen moving up lets go: a scroll up the end did not clamp, or, with a
    // pointer held on it, one that went up and away from the end even as the turns got shorter (a held scrollbar's thumb
    // dragged up). The end moving away as turns grow below it (a click, a tap or a scroll down while a reply streams),
    // or a turn shorter for a moment just after one, is no move of the screen.
    const was = stuck;
    if (stuck) {
      // With no input of theirs, only the screen itself going up and away lets go (find in the page, a screen reader):
      // a turn streaming in below widens the gap with every piece, and a scroll pulled back a few pixels then (a clamp
      // the thread never saw laid out) is not that; nor is one just after a turn was drawn again (`redrawn`).
      if (own() ? up || (pressed && fell && gap >= 40) : up && !again && !opening() && (rose >= 40 || (!grew && gap >= 40))) stuck = false;
    } else if (down && (own() || coasting()) && (pressed || !goingUp())) {
      // Still going down since the reader's own input (a fling coasting on, longer than their input is remembered):
      // theirs for as long as it goes on, so reaching the very end holds it there: the end now, or the end as it stood
      // at the last scroll, turns grown below since by less than 40, or the end as last laid out with whatever came below
      // since (`caught`: the frame's pieces, followed as they would have been). Short of any by a few pixels (a trackpad's
      // wobble a little above the end) it stays where the reader left it. Nothing else scrolls a thread let go of
      // down: the list's own moves are not counted (`onAdjust`), and the end clamping only moves it up.
      intent = performance.now();
      coastOn();
      if (gap <= 4 || (reached && gap < 40) || caught) (stuck = true), (upAt = -Infinity);
    }
    // Let go of just now: what is on screen is held from this moment (virtual.ts), before any piece streams in.
    if (was && !stuck) list.capture();
    // Held at the end, and left short of it by the layout (or still opening): back to it, unless the reader's hand is
    // on it or they are scrolling up.
    if (follows() && gap > 1 && (resized || opening())) endNow();
    sync(stuck);
    watchEnd?.();
    // The end clamping it as a prompt's room is still drawn (a parked reply's live row gone as its turn ends), or under a
    // parked reply still running (a line of it gone): looked at now, not in the frame. By then the reply may have grown back (Show less come under its code), and a scroll left
    // short of where it stood is no longer told from one the reader left there.
    if (fell && clamped && gap <= 1 && (held() || parked())) o.onResize?.();
    list.scrolled();
    o.onScrolled?.();
  };
  // Which way the reader's input scrolls the thread: up (-1), down (1), or it does not say (0: a press, a tap, a pinch).
  // A finger is read from where it was last read, not from the last move: a slow drag (under a pixel a move) adds up
  // until it says a way; sideways (a wide table or code panned) says nothing.
  // `slop`: not yet further than a tap's wobble from where it landed.
  // `dx`, `dy`: how far that wobble has gone, as last heard.
  // `id`: the finger it follows; another finger's move (one of two lifted) starts again from where that one is.
  let touch: { x: number; y: number; slop: boolean; dx: number; dy: number; id: number } | undefined;
  const way = (e: Event) => {
    if (e.type === "wheel") return (e as WheelEvent).ctrlKey ? 0 : Math.sign((e as WheelEvent).deltaY);
    if (e.type === "keydown") {
      const k = (e as KeyboardEvent).key;
      if (k === "ArrowUp" || k === "PageUp" || k === "Home" || (k === " " && (e as KeyboardEvent).shiftKey)) return -1;
      return k === "ArrowDown" || k === "PageDown" || k === "End" || k === " " ? 1 : 0;
    }
    if (e.type === "touchstart" || e.type === "touchmove") {
      const t = (e as TouchEvent).touches[0];
      if (!t) return (touch = undefined), 0;
      const was = touch;
      if (e.type === "touchstart" || !was || was.id !== t.identifier) return (touch = { x: t.clientX, y: t.clientY, slop: true, dx: 0, dy: 0, id: t.identifier }), 0;
      const dy = t.clientY - was.y;
      const dx = t.clientX - was.x;
      // A tap's wobble says nothing until the finger has gone further than it from where it landed: the screen has not
      // moved, so the end is not let go of (a real drag scrolls, and its scroll lets go at once). As far as a held finger
      // may drift with its menu still to open (`movedPast`): a hold that opens one never lets go of the end.
      if (was.slop ? !movedPast(dx, dy) : Math.abs(dy) <= 1 && Math.abs(dx) <= 1) return (was.dx = dx), (was.dy = dy), 0;
      touch = { x: t.clientX, y: t.clientY, slop: false, dx: 0, dy: 0, id: t.identifier };
      // A finger moving down the screen scrolls the thread up.
      return Math.abs(dy) > Math.abs(dx) ? (dy > 0 ? -1 : 1) : 0;
    }
    return 0;
  };
  // A box inside a turn that scrolls that way itself (a long output, a wide table) takes the wheel or the finger first:
  // the thread does not move, so it says nothing of where the reader is going in the thread.
  // A wheel handed on to the thread over such a box (shell/scrollPassThrough.ts: a sweep going past it, the box at its
  // end, a wide table's sideways noise) moved the thread: it says where the reader is going.
  const inner = (e: Event, dir: number) => {
    if (isPassedThroughWheel(e)) return false;
    const scroller = o.scroller();
    for (let n = e.target instanceof Element ? e.target : null; n && n !== scroller; n = n.parentElement) {
      if (n.scrollHeight <= n.clientHeight + 1) continue;
      const style = getComputedStyle(n);
      if (style.overflowY !== "auto" && style.overflowY !== "scroll") continue;
      // One that keeps its scroll to itself (overscroll contained) takes it even at its edge: the thread never moves.
      if (style.overscrollBehaviorY === "contain" || style.overscrollBehaviorY === "none") return true;
      if (dir < 0 ? n.scrollTop > 0 : n.scrollTop + n.clientHeight < n.scrollHeight - 1) return true;
    }
    return false;
  };
  // The reader going up: the end let go of at once, however little it moved, and nothing takes it back while it goes on. A
  // thread shorter than its pane has nowhere to go up to: it stays where it is.
  const goUp = () => {
    const scroller = o.scroller();
    // Turned back up: no fling down goes on (its frames counted for it end here).
    coast = Infinity;
    if (!scroller || !(tall(scroller) - scroller.clientHeight > 1)) return;
    const was = stuck;
    stuck = false;
    upAt = performance.now();
    // Let go of just now: what is on screen is held from this moment (virtual.ts), before any piece streams in.
    if (was) o.list().capture();
  };
  // The browser took the finger to scroll with (its pointer cancelled) before it went further than a tap's wobble: Android
  // does from 8px, straight or across. Going up, the end is let go of here, before the press is (`release`): let go of
  // after it, what streamed in while the finger rested would be caught up with first, the screen pulled down under it.
  // Only the browser's own cancel: a held finger's menu sends one as it opens (kit/ContextMenuHost.tsx), and moves nothing.
  const panned = (e: Event) => {
    if (e.type !== "pointercancel" || !e.isTrusted || !touch?.slop) return;
    const { x, y, dx, dy, id } = touch;
    if (dy < PAN_FROM || dy <= Math.abs(dx) || inner(e, -1)) return;
    touch = { x: x + dx, y: y + dy, slop: false, dx: 0, dy: 0, id };
    goUp();
    sync(stuck);
    watchEnd?.();
  };
  // The reader's own input can come after the scroll it caused (a wheel scrolled on the compositor): it is read again a
  // frame later, and a scroll up lets go of the end at once.
  const reader = (e: Event) => {
    // A pinch (a wheel with Ctrl, as a trackpad zooms): no scroll of the thread, and nothing of the reader's on it.
    if (e.type === "wheel" && (e as WheelEvent).ctrlKey) return;
    const scroller = o.scroller();
    // On its way before the Send or the press the glide answers (a wheel told after the scroll it caused): not theirs now.
    // Nor is a wheel going the glide's own way, or no way: a flick down goes on coasting, its wheels told, well after the
    // press that asked for the end, and would leave them short of what they asked for.
    if (gliding && (e.timeStamp < gliding.asked - 1 || (e.type === "wheel" && (e as WheelEvent).deltaY * ahead(gliding) >= 0))) return;
    intent = performance.now();
    // Any other input of theirs takes the thread from the glide, where it is: let go of short of where it goes, or, as
    // good as there, there (what waits on its getting there is told so: a prompt then held, promptAnchor.ts).
    if (gliding) {
      const { goal, at, done } = gliding;
      stopGlide();
      if (goal === null || Math.abs(goal - at) > NEAR_END) (stuck = false), o.list().capture();
      else done?.();
    }
    // The reader's hand is on it: the thread is theirs from now on, opened or not.
    openUntil = 0;
    let dir = way(e);
    if (dir && e.type !== "keydown" && inner(e, dir)) dir = 0;
    // Where the screen was as the input came: a press or a tap lets go of the end only once the screen itself went up
    // from here, never because the end moved away as turns grew below it. Read only for those (no way), and through
    // `tall`: the layout this read forces is the thread's own, so a turn shorter for that moment is known for a clamp.
    const from = dir === 0 && scroller ? (tall(scroller), scroller.scrollTop) : 0;
    if (dir < 0) goUp();
    else if (dir > 0) {
      upAt = -Infinity;
      // The first scroll of a fling can come later than the input is remembered too, where a frame takes that long.
      coastOn();
      // Down at (or within a few pixels of) the end: held again now, not only a frame later, when a piece streamed in
      // meanwhile may have moved the end away.
      if (!stuck && scroller && tall(scroller) - scroller.scrollTop - scroller.clientHeight <= NEAR_END) stuck = true;
    }
    sync(stuck);
    watchEnd?.();
    requestAnimationFrame(() => {
      const scroller = o.scroller();
      if (!scroller) return;
      const gap = tall(scroller) - scroller.scrollTop - scroller.clientHeight;
      // Held at the end, a scroll down never lets go of it, and a press, a tap or a key that says no way only once the
      // screen went up and away (the scrollbar, keys a widget passed on). Let go of, scrolling down to the very end
      // with no room left to scroll (no scroll to say so) holds it again. Anything else leaves it as the scroll left it.
      if (stuck) {
        if (dir === 0 && scroller.scrollTop < from - 2 && gap >= 40) {
          stuck = false;
          o.list().capture();
        }
      } else if (dir > 0 && gap <= NEAR_END && !goingUp()) (stuck = true), (upAt = -Infinity);
      sync(stuck);
      watchEnd?.();
    });
  };
  const mount = (opts: { end?: boolean } = {}) => {
    // Mounted again (a pane come back on screen): laid out again, as far as is known, until its watch says otherwise.
    paneShown = true;
    if (opts.end !== false) toEnd(true);
    // Every part of the thread is watched, not only its box: a reply's words as they stream and as their markdown and
    // code are drawn, a status row coming and going, the Desk and the composer growing. A resize is seen after layout
    // and before paint, so the correction is never drawn as a jump: at the end, it stays at the end.
    const scroller = o.scroller();
    if (scroller) sayHeldEnd(scroller, follows);
    if (!scroller || typeof ResizeObserver === "undefined") return;
    const el = scroller;
    reads.set(el, noteMeasure);
    // Held at the end every frame while it opens (a margin or a gap that changes is no box that resizes).
    let holding = 0;
    const hold = () => {
      holding = 0;
      if (!opening()) return;
      if (stuck && paneShown && !held() && !gliding) endNow();
      holding = requestAnimationFrame(hold);
    };
    holding = requestAnimationFrame(hold);
    rehold = () => {
      if (!holding) holding = requestAnimationFrame(hold);
    };
    // Scrolled up, the list itself keeps the turn at the top in place as turns above it resize (virtual.ts), told here
    // before the frame is drawn: a second hand on the scroll here would fight it.
    const ro = new ResizeObserver((entries) => {
      tell();
      let self = false;
      for (const e of entries) if (e.target === el) (self = true), (paneShown = e.contentRect.height > 0 && e.contentRect.width > 0);
      // Hidden (its pane not drawn), there is nothing to hold: once shown again, this is told again.
      if (!paneShown) return;
      // Only ever higher between two scrolls (`seen` starts it again): a turn shorter for a moment and grown back is
      // no end the reader reached, as with `noteMeasure`.
      known = el.scrollHeight;
      laidOut = Math.max(laidOut, known);
      lowest = Math.min(lowest, known);
      if (el.clientHeight !== lastView) viewMoved = true;
      // Read before the list writes its own: a parked reply's scroll gone up, no scroll of it heard yet.
      const pulled = parked() && el.scrollTop < lastTop - 1;
      if (follows()) {
        endNow();
        // The pane's own box: another size, or its padding alone (Find opened over it), which the list keeps as last read.
        if (self) o.list().resized();
      } else if (!gliding && !self && !own() && !coasting() && performance.now() - scrolledAt > SCROLL_REST_MS && below(entries)) {
        // Scrolled up and reading (no input of the reader's under way, the scroll at rest: a fling, a drag or its momentum
        // coasting on past the input still measures as it goes),
        // and only turns that start below the top of the screen resized (the reply streaming under the reader):
        // nothing above the line read moved, so nothing is put back now, piece by piece; the list measures them in its
        // next look.
        o.list().measure?.();
        // The room below a prompt is looked at all the same: a reply grown past it (Show less come under its code as it
        // ends) is held by it no longer, or the thread would stand short of its end with no way there offered. So is a
        // parked one the end pulled up, put back before it is seen there.
        if (held() || pulled) o.onResize?.();
        return;
      } else o.list().resized();
      // A taller pane, or turns that got shorter, can leave the top of the thread on screen.
      o.onResize?.();
      // Gliding, a pane grown taller (a phone's keyboard put away) can clamp the scroll short of where the glide is until
      // the room below is drawn for it (`onResize`): put back before the frame is drawn, or, at the very end, left there.
      if (gliding?.last && el.scrollTop < gliding.wrote - 1) {
        glideTo(gliding, el, gliding.at);
        gliding.at = Math.min(gliding.at, gliding.wrote + 1);
      }
    });
    ro.observe(el);
    // Turns drawn while this watch is being told (the thread parked or a turn put back as it is told: the page is drawn
    // again before the browser is done telling) are watched from the next frame. Watched at once, as deep as the turns
    // being told, they could not be told in that step any more: the browser tells them a frame later all the same, and
    // raises "ResizeObserver loop completed with undelivered notifications". Any other turn is told no later for it: the
    // next frame's own layout is the first to be told of.
    const late = new Set<Element>();
    let telling = 0;
    const tell = () => {
      if (telling) return;
      telling = requestAnimationFrame(() => {
        telling = 0;
        for (const n of late) if (n.parentElement === el) ro.observe(n);
        late.clear();
      });
    };
    // Every box resized starts below the top of the screen: growing or shrinking, it moves only what is under it. Read
    // after layout (a resize watch), so no layout is forced.
    const below = (entries: ResizeObserverEntry[]) => {
      const edge = el.scrollTop + 1;
      for (const e of entries) {
        const t = e.target as Partial<HTMLElement>;
        if (typeof t.offsetTop !== "number" || t.offsetParent !== el || t.offsetTop < edge) return false;
      }
      return entries.length > 0;
    };
    // Never the list's spacers: their heights are the list's own (virtual.ts), set by it as it answers this very watch,
    // and watched they would be told again in the same frame ("ResizeObserver loop completed with undelivered
    // notifications" in WebKit). Nor the room's box (`.th-reach`, Prompt-to-Top): out of the turns' flow, sized by the
    // thread's own look in the frame, it moves no turn.
    const isRow = (n: Node): n is HTMLElement => n instanceof Element && !n.classList.contains("vsp") && !n.classList.contains("th-reach");
    const watch = (n: Element) => {
      if (!isRow(n)) return;
      if (telling) late.add(n);
      else ro.observe(n);
    };
    for (const c of el.children) watch(c);
    const mo = new MutationObserver((records) => {
      for (const r of records) {
        for (const n of r.addedNodes) if (n instanceof Element) watch(n);
        for (const n of r.removedNodes) if (n instanceof Element) late.delete(n), ro.unobserve(n);
      }
    });
    mo.observe(el, { childList: true });
    // Anything changed in the thread, held at its end: looked at once in the next frame, before it is drawn. A margin or
    // a gap that moves (a first turn's, a class or style changed) is no box that resizes, so the watch above misses it.
    let looking = 0;
    const look = () => {
      looking = 0;
      if (!paneShown) return;
      if (follows()) endNow();
      // A prompt held at the top (Prompt-to-Top): never put at its end, so the redraw is settled here, for this frame alone
      // as `endNow` settles it. Kept, the next scroll up with no input (find in the page, a screen reader), however long
      // after, would be taken for that redraw's, and the prompt put back over it.
      else if ((redrawn || tookOut) && held()) seen(el.scrollTop, tall(el), el.clientHeight);
    };
    // Whether a change drew a turn again, or put one in or out above another. While a reply streams, not from that reply on:
    // it is drawn piece by piece, and a scroll up meanwhile (find in the page, a screen reader) is the reader's.
    const redrew = (records: MutationRecord[]) => {
      let live: Element | null | undefined;
      const told = (n: Element | null) => {
        if (live === undefined) live = o.streaming?.() ? ([...el.querySelectorAll(":scope > .ag[data-k]")].at(-1) ?? null) : null;
        return !live || (n !== live && !!(n && n.compareDocumentPosition(live) & Node.DOCUMENT_POSITION_FOLLOWING));
      };
      return records.some((r) => {
        if (r.type !== "childList" || ![...r.removedNodes, ...r.addedNodes].some((n) => n instanceof Element)) return false;
        const at = r.target === el ? r.nextSibling : r.target;
        const turn = (at instanceof Element ? at : at?.parentElement)?.closest("[data-k]") ?? null;
        return !!turn && told(turn);
      });
    };
    // The thread's own rows out, and in after one went (`putBack`). One put in with none gone before it only makes the
    // thread taller, and one gone with none put in leaves it as short as the next scroll reads it: neither hides a clamp.
    const swapped = (records: MutationRecord[]) => {
      for (const r of records) {
        if (r.target !== el) continue;
        tookOut ||= [...r.removedNodes].some(isRow);
        // Gone again before the scroll was read: let go of at once, as a tab in the background draws no frame to do it in.
        // One only moved is out, then in again.
        for (const n of r.removedNodes) putBack.delete(n as HTMLElement);
        if (tookOut) for (const n of r.addedNodes) if (isRow(n)) putBack.add(n);
      }
    };
    const changed = new MutationObserver((records) => {
      if (!stuck) return;
      redrawn ||= redrew(records);
      swapped(records);
      if (!looking) looking = requestAnimationFrame(look);
    });
    // Watched only while held at its end: scrolled up, a streaming reply makes no records for it.
    let watching = false;
    watchEnd = () => {
      if (stuck === watching) return;
      watching = stuck;
      if (watching) changed.observe(el, { childList: true, subtree: true, characterData: true, attributes: true, attributeFilter: ["class", "style"] });
      else changed.disconnect();
    };
    watchEnd();
    // A code block cut again by its Show less (md/Words.tsx `foldCode`), pressed from deep in it: its top, far above the
    // screen, is brought just under what covers the thread's own (`COVER`), before a frame is drawn. One whose top is in
    // sight (`CLEAR`) moves nothing, nor does one at the thread's very start: the end is never let go of, Jump to latest
    // never offered, for the last few pixels of a fade. The end is let go of where it would take the block's top out of
    // sight again.
    const folded = (e: Event) => {
      if (!paneShown || !(e.target instanceof Element)) return;
      // First what the shorter block moves by itself: the end followed, or the turn read put back, and held from there.
      if (follows()) endNow();
      else o.list().resized();
      const at = e.target.getBoundingClientRect().top - el.getBoundingClientRect().top - el.clientTop;
      const off = Math.max(-el.scrollTop, at - COVER);
      if (at >= CLEAR || off >= -1) return;
      stopGlide();
      stuck = false;
      el.scrollTop += off;
      // The page's own write, never the reader's scroll up (`onScroll`).
      seen(el.scrollTop, tall(el), el.clientHeight);
      o.list().capture();
      sync(stuck);
      watchEnd?.();
    };
    el.addEventListener("pill:folded", folded);
    // The boundary: a turn shorter for a moment and grown back is told from the reader scrolling up only when the
    // moment was laid out by a read the thread knows of: its own (`tall`), the long list's measuring (virtual.ts
    // `onMeasure`), the pane's (`noteMeasure`), a part's own (`noteLayoutRead`), or seen by its resize watch; or, by
    // whatever it was laid out, when a whole row was taken out and one put back (`putBack`). A turn itself laid out
    // shorter by anything else in that moment still reads as a scroll up once the thread has opened: as find in the page
    // or a screen reader moving it does, it lets go, and Jump to latest is offered. So it does where the turn grew back
    // only in part (`past` in `onScroll`): 200 shorter unseen, then 100 back, the scroll stands 100 above any end the
    // thread knows of, where one grown back by no more than `PAST_CLAMP` is still taken for the clamp.
    const events = ["wheel", "touchstart", "touchmove", "pointerdown"] as const;
    for (const e of events) el.addEventListener(e, reader, { passive: true });
    // A finger's moves are all aimed at what it first touched, even once that is gone from the page (a streaming reply's
    // words drawn again under it): they never reach the thread then. So each finger is heard on what it touched too,
    // and its moves told to the thread only once that is no longer in it (in it, they reach the thread themselves).
    // Heard until that finger is lifted (or the next touch finds it lifted unseen); a finger on the thread's own box
    // reaches it whatever happens.
    const fingers = new Map<Node, () => void>();
    // How many fingers are on the screen, as the last touch told it (all of them, wherever they rest): heard on the thread,
    // and on what each finger touched, so a finger lifted from a turn drawn away meanwhile is heard lifted at once.
    const fingersOn = (e: TouchEvent) => {
      touching = e.touches.length;
      touchAt = performance.now();
      // Every finger lifted: nothing holds the thread any more, whether or not its pointer was told let go (a tap on a
      // card that opened a sheet, a gesture cancelled, a touch-only iPad or iPhone).
      if (touching === 0 && (e.type === "touchend" || e.type === "touchcancel")) {
        touch = undefined;
        release();
      }
    };
    const touched = (e: TouchEvent) => {
      for (const [n, drop] of fingers) if (![...e.touches].some((t) => t.target === n)) drop();
      const n = e.target;
      if (!(n instanceof Node) || n === el || fingers.has(n)) return;
      const moved = (m: Event) => {
        fingersOn(m as TouchEvent);
        if (!el.contains(n)) reader(m);
      };
      const lifted = (m: Event) => {
        fingersOn(m as TouchEvent);
        if (![...(m as TouchEvent).touches].some((t) => t.target === n)) drop();
      };
      const drop = () => {
        fingers.delete(n);
        n.removeEventListener("touchmove", moved);
        n.removeEventListener("touchend", lifted);
        n.removeEventListener("touchcancel", lifted);
      };
      n.addEventListener("touchmove", moved, { passive: true });
      n.addEventListener("touchend", lifted, { passive: true });
      n.addEventListener("touchcancel", lifted, { passive: true });
      fingers.set(n, drop);
    };
    el.addEventListener("touchstart", touched, { passive: true });
    // Pressed on the thread's own box rather than a turn in it: its scrollbar (or the padding around the turns).
    let onBar = false;
    // Only the main button holds the thread: a right click opens a menu, and its letting go is often never told.
    const press = (e: PointerEvent) => {
      if (e.button !== 0) return;
      pressed = true;
      onBar = e.target === el;
      // The reader's hand on it: what is on screen is held from now, before any piece streams in (virtual.ts).
      o.list().capture();
    };
    // Let go of: held at the end, what came in while it was held is caught up with at once.
    const release = () => {
      onBar = false;
      if (!pressed) return;
      pressed = false;
      if (follows()) toEnd();
    };
    const ended = (e: Event) => {
      panned(e);
      release();
    };
    // Let go wherever it is let go, seen before anything else hears of it; and a pointer moving with no button down is
    // proof it was let go, should the letting go itself have been missed.
    const moved = (e: PointerEvent) => e.buttons === 0 && release();
    // A scrollbar's thumb dragged down to the end and let go of: macOS often tells no letting go of it (no pointerup, no
    // move after). The scroll coming to rest at the end, held there again, is let go of then.
    const rested = () => {
      if (pressed && onBar && stuck) release();
    };
    for (const e of ["touchstart", "touchmove", "touchend", "touchcancel"] as const) el.addEventListener(e, fingersOn, { passive: true });
    el.addEventListener("pointerdown", press, { passive: true });
    el.addEventListener("scrollend", rested, { passive: true });
    const ends = ["pointerup", "pointercancel", "mouseup", "lostpointercapture", "contextmenu"] as const;
    for (const e of ends) globalThis.addEventListener(e, ended, { capture: true, passive: true });
    // A finger lifted anywhere (the turn it touched drawn away, a sheet opened over the thread): heard as it is.
    for (const e of ["touchend", "touchcancel"] as const) globalThis.addEventListener(e, fingersOn, { capture: true, passive: true });
    // The window losing focus (another app, another tab): not an element's blur, such as the composer's as the thread
    // is pressed, which a capturing listener would hear too.
    globalThis.addEventListener("blur", release, { passive: true });
    globalThis.addEventListener("pointermove", moved, { capture: true, passive: true });
    // Keys scroll the thread only with the focus on the page (after a click on a turn's words) or in the thread itself,
    // and never in a field or a widget that takes those keys for itself: an ask's answer typed in, a menu, a list or a
    // group of options moved through, the sidebar's rows reordered (Alt), the composer (B21). Heard as they bubble, so
    // a widget that handles one first (and says so) keeps it.
    const SCROLL_KEYS = new Set(["ArrowUp", "ArrowDown", "PageUp", "PageDown", "Home", "End", " "]);
    const OWN_KEYS =
      'input, textarea, select, [contenteditable], [role="menu"], [role="menubar"], [role="listbox"], [role="radiogroup"], [role="combobox"], [role="tree"], [role="slider"], [role="spinbutton"], [role="dialog"], [role="alertdialog"]';
    const key = (e: KeyboardEvent) => {
      if (!SCROLL_KEYS.has(e.key) || e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey) return;
      const t = e.target;
      const inScroller = t instanceof Node && el.contains(t);
      if (t !== document.body && t !== document.documentElement && !inScroller) return;
      // Two threads side by side (Wave N12): a key on the page itself scrolls only the pane it is meant for.
      if (!inScroller && !paneOwnsKey(el, e)) return;
      if (t instanceof Element && t.closest(OWN_KEYS)) return;
      // Space presses a button, opens a link or a fold: it scrolls nothing then.
      if (e.key === " " && t instanceof Element && t.closest("button, a[href], summary")) return;
      reader(e);
    };
    document.addEventListener("keydown", key, { passive: true });
    // The keyboard's focus landing on a control in the thread while it is let go of (Shift+Tab from Jump to latest to the
    // last reply's buttons). The browser scrolls it clear of the Desk's band laid over the thread's foot (the thread's
    // scroll padding), but at the very end there is no room left to scroll, and Tab is no scroll of the reader's: the
    // control stayed whole under the band (WCAG 2.2 SC 2.4.11). There, the thread is held at its end again, as a scroll
    // down to it does, so the band goes. Only for a control that is hidden: one in sight near the end, one higher up, or
    // one the browser had the room to bring into view, leaves the reader where they are (a card opened with Enter lets go
    // of the end on purpose: Thread's `showCard`). Read a frame later, the browser's own scroll done.
    const focused = (e: FocusEvent) => {
      const t = e.target;
      if (stuck || !(t instanceof Element) || t === el || !t.matches(":focus-visible")) return;
      requestAnimationFrame(() => {
        if (stuck || pressed || detached() || !paneShown || !el.isConnected || document.activeElement !== t) return;
        const gap = tall(el) - el.scrollTop - el.clientHeight;
        if (!hiddenAtEnd(t, gap)) return;
        // As Jump to latest: the reader's own say, over a flick up just before it.
        stuck = true;
        upAt = -Infinity;
        intent = -Infinity;
        sync(stuck);
        watchEnd?.();
        endNow();
        o.list().scrolled();
      });
    };
    // Under what is laid over the thread's foot (as tall as its scroll padding), with less than that left to scroll, and
    // less than it would take to bring it out.
    const hiddenAtEnd = (t: Element, gap: number) => {
      const pad = parseFloat(getComputedStyle(el).scrollPaddingBottom) || 0;
      if (gap > pad) return false;
      const under = t.getBoundingClientRect().bottom - (el.getBoundingClientRect().top + el.clientTop + el.clientHeight - pad);
      return under > 1 && under > gap;
    };
    el.addEventListener("focusin", focused, { passive: true });
    return () => {
      reads.delete(el);
      // No longer heard: a finger or a button down now is lifted unheard, and holds nothing once it is mounted again; nor
      // is the thread put at its end meanwhile.
      paneShown = false;
      pressed = false;
      touching = 0;
      touch = undefined;
      watchEnd = undefined;
      rehold = undefined;
      ro.disconnect();
      if (telling) cancelAnimationFrame(telling);
      mo.disconnect();
      changed.disconnect();
      if (looking) cancelAnimationFrame(looking);
      if (holding) cancelAnimationFrame(holding);
      el.removeEventListener("pill:folded", folded);
      for (const e of events) el.removeEventListener(e, reader);
      el.removeEventListener("touchstart", touched);
      for (const drop of [...fingers.values()]) drop();
      el.removeEventListener("pointerdown", press);
      el.removeEventListener("scrollend", rested);
      for (const e of ["touchstart", "touchmove", "touchend", "touchcancel"] as const) el.removeEventListener(e, fingersOn);
      for (const e of ends) globalThis.removeEventListener(e, ended, { capture: true });
      for (const e of ["touchend", "touchcancel"] as const) globalThis.removeEventListener(e, fingersOn, { capture: true });
      globalThis.removeEventListener("blur", release);
      globalThis.removeEventListener("pointermove", moved, { capture: true });
      document.removeEventListener("keydown", key);
      el.removeEventListener("focusin", focused);
    };
  };
  return {
    get stuck() {
      return stuck;
    },
    set stuck(v: boolean) {
      const was = stuck;
      stuck = v;
      // Let go of by the page (Find, a card walked to): the screen goes there, never on to where it glided.
      if (!v) stopGlide();
      if (was && !v) o.onLetGo?.();
    },
    get upAt() {
      return upAt;
    },
    set upAt(v: number) {
      upAt = v;
    },
    get intent() {
      return intent;
    },
    set intent(v: number) {
      intent = v;
    },
    own,
    goingUp,
    follows,
    atEnd: () => stuck && !detached(),
    hand,
    // A finger's pointer is `pressed` too: a finger on the thread is told by its touch alone.
    scrolling: () => hand() && !(touching > 0 && touch?.slop),
    opening,
    opened,
    reopen: () => {
      openedAt = performance.now();
      openUntil = Infinity;
      rehold?.();
    },
    tall,
    noteMeasure,
    noteTop: (top, height, view) => {
      const el = height === undefined || view === undefined ? o.scroller() : undefined;
      // The list moved the screen with what it holds above (turns measured on the way): the glide goes on from there.
      if (gliding) (gliding.at += top - gliding.wrote), (gliding.wrote = top);
      seen(top, height ?? el?.scrollHeight ?? lastHeight, view ?? el?.clientHeight ?? lastView);
    },
    endNow,
    toEnd,
    glide,
    gliding: () => gliding !== undefined,
    regrip,
    stopGlide,
    watchEnd: () => watchEnd?.(),
    onScroll,
    reader,
    mount,
  };
}
