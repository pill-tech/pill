// The chat's scroll (section 7.8, The chat; #38756): older messages come in by themselves as the transcript is scrolled
// near its top, and what was on screen stays exactly where it was while they land above it. No page, no Solid: the
// transcript (`.trx`, the scroller) and its column are plain elements here, so the chat and its test in Chrome
// (test/chat-infinite-scroll.test.mjs) run the very same code.
//
// The place kept is a line on screen (`captureAnchor`): the first bubble (`.bu`) whose bottom is under the scroller's
// top, the first wholly shown one where there is one, with how far below the top it stood. After anything changes in
// the transcript (a MutationObserver, before the browser paints) or its size does (a ResizeObserver), the scroller is
// moved by however far that line moved (`restoreAnchor`), then the place is taken again, so each chunk that lands on
// its own (a thread's older pieces, its sends, an older thread, the loading line going) is kept in turn. The browser's
// own scroll anchoring is off (`overflow-anchor: none` on `.s10k .trx`), so Chrome and WebKit (Safari, iPadOS and the
// phones' web views, which have none) behave the same, as the thread's list does (`thread/virtual.ts`).
//
// At the foot (`stuck`), the transcript keeps its foot instead, as something new comes in. Near the top (`NEAR_TOP_PX`)
// it asks for older ones (`load`), whenever the chat says it can (`canLoad`): by an IntersectionObserver on the 1px
// line at the column's top, by a scroll, and by a check once each change has landed, which also fills a transcript
// shorter than its screen. At most `MAX_AUTO_BURSTS` loads in a row without the member's hand (a scroll up, a wheel
// up, a touch, PageUp, ArrowUp or Home), so a chat whose older threads hold nothing said here never reads on forever.

/** How near the top (px) older messages are asked for: well before the member reaches the top. */
export const NEAR_TOP_PX = 360;
/** Loads in a row with no hand on the transcript, at most. */
export const MAX_AUTO_BURSTS = 6;
/** How near the foot (px) the transcript counts as at its foot, and keeps there. */
export const FOOT_PX = 48;
/**
 * How long (ms) a hub page's rows are waited for once its answer has come: the answer reaches the screen's lists a
 * moment after it is read (`paging.ts`), and the next page is never asked for before them (`hubExhaustion`'s 400ms).
 */
export const PAGE_SETTLE_MS = 450;
/** How far (px) a finger or a wheel moves the transcript before it counts as scrolled by hand: a tap that rolls is none. */
export const HAND_SCROLL_PX = 8;
/** How long (ms) after a touch's or a wheel's last move the transcript's own move is still that hand's. */
export const HAND_SCROLL_MS = 400;

/**
 * Whether the member's hand has moved the transcript, told from a tap that only rolled a little, and from moves nobody's
 * hand made (the shell bringing a field over a phone's keys, the browser's clamp as they go). Fed where the transcript
 * stands with the keeper's own writes left out (`scrollTop - keeper.written()`), so those never count either.
 */
export type HandScroll = {
  /** Nothing under way: the transcript stands at `at`. */
  clear(at: number): void;
  /** A `touchmove` or a `wheel`. True once it has moved the transcript. */
  hand(at: number): boolean;
  /** A `scroll`. True once a hand still on it, or just off it, has moved the transcript. */
  scrolled(at: number): boolean;
};

export function handScroll(now: () => number = Date.now): HandScroll {
  let last = 0;
  // Where the hand found it, while its move may still come (`until`).
  let from: number | null = null;
  let until = 0;
  return {
    clear(at) {
      last = at;
      from = null;
      until = 0;
    },
    hand(at) {
      if (Math.abs(at - last) > HAND_SCROLL_PX) return true;
      const t = now();
      if (from === null || t > until) from = at;
      until = t + HAND_SCROLL_MS;
      return false;
    },
    scrolled(at) {
      last = at;
      if (from === null || now() > until || Math.abs(at - from) <= HAND_SCROLL_PX) return false;
      from = null;
      return true;
    },
  };
}

/**
 * Whether the rows a page of older threads was asked for have landed, or never will: the chat holds more threads than
 * when it asked, the hub has no more, or the page failed. Until then the load counts as under way.
 */
export function rowsLanded(o: { threadsAt: number; threads: number; hubEarlier: boolean; error: boolean }): boolean {
  return o.threads > o.threadsAt || !o.hubEarlier || o.error;
}

/** A line on screen and where it stood, found again after the transcript changes. */
export type Anchor = {
  /** The bubble, or the run when no bubble shows. */
  el: HTMLElement | null;
  /** Its run (`.rn`). */
  runEl: HTMLElement | null;
  /** Its run's key (`data-key`), for a run drawn again. */
  runKey: string;
  /** The bubble's time (`data-at`), for a bubble drawn again, in a run that took older ones in. */
  at: string;
  /** The start of its words, to tell two bubbles of one time apart. */
  text: string;
  /** Its top, and its run's, below the scroller's top (px). */
  offset: number;
  runOffset: number;
  scrollTop: number;
  scrollHeight: number;
  /** Kept by the run whose name is being typed (`openRun`), wherever that field is drawn next. */
  naming?: boolean;
};

const TEXT = 64;
const textOf = (el: Element) => (el.textContent ?? "").slice(0, TEXT);

/** The first of `els` (top to bottom) whose bottom is under `top`, found by halves: a chat holds hundreds. */
function firstBelow(els: ArrayLike<HTMLElement>, top: number): number {
  let lo = 0;
  let hi = els.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (els[mid]!.getBoundingClientRect().bottom > top + 1) hi = mid;
    else lo = mid + 1;
  }
  return lo;
}

/** The run whose name is being typed over it (`SenderName`'s field, `.sn-e`), if any. */
const openRun = (trx: HTMLElement): HTMLElement | null => trx.querySelector(".sn-e")?.closest<HTMLElement>(".rn") ?? null;

/** That run, while its field is on screen: none once it was scrolled away from and left open. */
function shownRun(trx: HTMLElement): HTMLElement | null {
  const run = openRun(trx);
  const field = run?.querySelector(".sn-e")?.getBoundingClientRect();
  if (!run || !field) return null;
  const box = trx.getBoundingClientRect();
  return field.bottom > box.top && field.top < box.bottom ? run : null;
}

/** The line on screen to keep: the first bubble wholly shown, else the first partly shown, else the first run. */
function captureLine(trx: HTMLElement): Anchor {
  const top = trx.getBoundingClientRect().top;
  const base = { scrollTop: trx.scrollTop, scrollHeight: trx.scrollHeight };
  let el: HTMLElement | null = null;
  const bubbles = trx.querySelectorAll<HTMLElement>(".bu");
  const i = firstBelow(bubbles, top);
  if (i < bubbles.length) {
    el = bubbles[i]!;
    // The first wholly shown one nearby, if the first is cut by the top.
    for (let j = i; j < Math.min(bubbles.length, i + 4); j++) {
      if (bubbles[j]!.getBoundingClientRect().top >= top - 4) {
        el = bubbles[j]!;
        break;
      }
    }
  } else {
    const runs = trx.querySelectorAll<HTMLElement>(".rn");
    const k = firstBelow(runs, top);
    el = runs[k] ?? null;
  }
  if (!el) return { el: null, runEl: null, runKey: "", at: "", text: "", offset: 0, runOffset: 0, ...base };
  const runEl = el.classList.contains("rn") ? el : el.closest<HTMLElement>(".rn");
  return {
    el,
    runEl,
    runKey: runEl?.dataset.key ?? "",
    at: el.classList.contains("bu") ? (el.dataset.at ?? "") : "",
    text: textOf(el),
    offset: el.getBoundingClientRect().top - top,
    runOffset: runEl ? runEl.getBoundingClientRect().top - top : 0,
    ...base,
  };
}

/**
 * What on screen to keep: the line there (`captureLine`); while a name is being typed on screen, its run, by its top:
 * the field stays put as anything over it changes, and as its own header grows over its bubbles.
 */
export function captureAnchor(trx: HTMLElement): Anchor {
  const run = shownRun(trx);
  if (!run) return captureLine(trx);
  const box = trx.getBoundingClientRect();
  const b = run.querySelector<HTMLElement>(".bu");
  return {
    el: null,
    runEl: run,
    runKey: run.dataset.key ?? "",
    at: b?.dataset.at ?? "",
    text: b ? textOf(b) : "",
    offset: b ? b.getBoundingClientRect().top - box.top : 0,
    runOffset: run.getBoundingClientRect().top - box.top,
    scrollTop: trx.scrollTop,
    scrollHeight: trx.scrollHeight,
    naming: true,
  };
}

const quote = (v: string) => (typeof CSS !== "undefined" && CSS.escape ? CSS.escape(v) : v.replace(/["\\]/g, "\\$&"));

/**
 * How far the kept line has moved (px, down positive): by the bubble itself, else its run, else the run its name is
 * being typed over now (an older message joined it, and it was drawn again), else a bubble of its time and words (a run
 * drawn again that took an older message in), else its run by key, else by how much the transcript grew.
 */
export function anchorDelta(trx: HTMLElement, a: Anchor): number {
  const top = trx.getBoundingClientRect().top;
  if (a.el?.isConnected) return a.el.getBoundingClientRect().top - top - a.offset;
  if (a.runEl?.isConnected) return a.runEl.getBoundingClientRect().top - top - a.runOffset;
  const naming = a.naming ? openRun(trx) : null;
  if (naming) return naming.getBoundingClientRect().top - top - a.runOffset;
  if (a.at) {
    const same = [...trx.querySelectorAll<HTMLElement>(`.bu[data-at="${quote(a.at)}"]`)];
    const hit = same.find((b) => textOf(b) === a.text) ?? (same.length === 1 ? same[0] : undefined);
    if (hit) return hit.getBoundingClientRect().top - top - a.offset;
  }
  if (a.runKey) {
    const run = trx.querySelector<HTMLElement>(`.rn[data-key="${quote(a.runKey)}"]`);
    if (run) return run.getBoundingClientRect().top - top - a.runOffset;
  }
  return a.scrollTop + (trx.scrollHeight - a.scrollHeight) - trx.scrollTop;
}

/**
 * The scroller moved by however far the kept line moved, so it stands where it stood. What the scroller itself moved
 * since the line was taken (a fling's frame, Find's jump, whose scroll event has not come yet) is the member's, never
 * put back: only what landed above is. That move is taken raw, as the line's own move is (a negative `scrollTop`, iOS
 * pulled past the top, moves the line on screen just the same); only the write counts a negative one as 0.
 * Returns the move made (0 when under half a pixel).
 */
export function restoreAnchor(trx: HTMLElement, a: Anchor, write: (top: number) => void = (t) => (trx.scrollTop = t)): number {
  const delta = anchorDelta(trx, a) - (a.scrollTop - trx.scrollTop);
  if (!(Math.abs(delta) > 0.5)) return 0;
  write(Math.max(0, Math.max(0, trx.scrollTop) + delta));
  return delta;
}

/** Whether a key moves the transcript up: the member reading back by hand. */
export const upKey = (key: string) => key === "PageUp" || key === "ArrowUp" || key === "Home";

/** Whether another load may go now: one older to read, none under way, the line open, near the top, under the cap. */
export function mayLoad(o: { can: boolean; scrollTop: number; bursts: number }): boolean {
  return o.can && o.scrollTop <= NEAR_TOP_PX && o.bursts < MAX_AUTO_BURSTS;
}

export type Keeper = {
  /** At its foot, kept there as something new comes in. */
  stuck(): boolean;
  /** Loads in a row since the member's hand was last on the transcript. */
  bursts(): number;
  /** Another chat: at the foot, no line kept, the cap's count back to 0. */
  reset(): void;
  /** The member's hand (or the line back): the cap's count back to 0, and a load if one may go. */
  gesture(): void;
  /** Once something has landed: a load, if one may go. */
  check(): void;
  /** The 1px line at the column's top, watched as it comes near. */
  watchTop(el: HTMLElement | null): void;
  /**
   * Let go of the foot and the line kept, before a move of someone else's (Find's reveal), so none is taken back.
   * `keepAnchor`: of the foot alone, the line on screen taken now and kept, by its run: what lands above moves nothing,
   * while a scroll of someone else's is still theirs (`restoreAnchor`) and a header may grow where it stands.
   */
  release(opts?: { keepAnchor?: boolean }): void;
  /** How far its own writes have moved the transcript, all told (px): what is left of a move is someone else's. */
  written(): number;
  /** For the transcript's own `scroll` handler. */
  onScroll(): void;
  dispose(): void;
};

/**
 * The transcript's scroll kept: its foot while at its foot, else the line on screen; older messages asked for near its
 * top. `canLoad`: one older is there to read, none is under way, the line is open and no page has failed; `load`: read
 * one. Every write of `scrollTop` made here is told from the member's own scroll, so it never moves `stuck` or the line.
 */
export function keepScroll(
  trx: HTMLElement,
  o: { canLoad: () => boolean; load: () => void; onNearTop?: (near: boolean) => void },
): Keeper {
  let stuck = true;
  let anchor: Anchor | null = null;
  let bursts = 0;
  let lastTop = trx.scrollTop;
  // The `scrollTop` a write here left, until its scroll event comes.
  let wrote: number | null = null;
  let written = 0;
  let checking: ReturnType<typeof setTimeout> | null = null;
  let frame = 0;
  let top: HTMLElement | null = null;
  let disposed = false;
  // The transcript's height at the last write or settle: the frame's settle leaves an unchanged foot alone.
  let lastHeight = -1;
  // Whether the transcript was last told near its top (`onNearTop`), so each change is told once.
  let near: boolean | null = null;
  const tellNear = () => {
    if (disposed || !o.onNearTop) return;
    const now = trx.scrollTop <= NEAR_TOP_PX;
    if (now === near) return;
    near = now;
    o.onNearTop(now);
  };

  const write = (t: number) => {
    const was = trx.scrollTop;
    trx.scrollTop = t;
    if (Math.abs(trx.scrollTop - was) > 0.01) wrote = trx.scrollTop;
    written += trx.scrollTop - was;
    lastTop = trx.scrollTop;
    lastHeight = trx.scrollHeight;
    tellNear();
  };
  /** After a change: the foot kept, or the line put back and taken again. */
  const settle = () => {
    if (disposed) return;
    lastHeight = trx.scrollHeight;
    if (stuck) write(trx.scrollHeight);
    else if (anchor) {
      restoreAnchor(trx, anchor, write);
      anchor = captureAnchor(trx);
    }
  };
  const maybeLoad = () => {
    if (disposed) return;
    if (!mayLoad({ can: o.canLoad(), scrollTop: Math.max(0, trx.scrollTop), bursts })) return;
    bursts += 1;
    if (!stuck) anchor = captureAnchor(trx);
    o.load();
  };
  /** A load, if one may go, once what is under way has said so (its signals settle a task later). */
  const check = () => {
    if (checking !== null || disposed) return;
    checking = setTimeout(() => {
      checking = null;
      maybeLoad();
    }, 0);
  };
  /** Once more before the frame is painted, when every chunk of a change has landed: then a load, if one may go. */
  const later = () => {
    if (disposed || frame || typeof requestAnimationFrame !== "function") return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      // At the foot with nothing grown since: no write, so a scroll up begun in this frame is never pulled back.
      if (!(stuck && trx.scrollHeight === lastHeight)) settle();
      check();
    });
  };
  const changed = () => {
    if (disposed) return;
    settle();
    later();
  };

  const mo = new MutationObserver(changed);
  mo.observe(trx, { childList: true, subtree: true, characterData: true });
  const ro = typeof ResizeObserver === "function" ? new ResizeObserver(changed) : null;
  ro?.observe(trx);
  const col = trx.firstElementChild;
  if (col) ro?.observe(col);
  const io =
    typeof IntersectionObserver === "function"
      ? new IntersectionObserver((es) => es.some((e) => e.isIntersecting) && check(), { root: trx, rootMargin: `${NEAR_TOP_PX}px 0px 0px 0px` })
      : null;

  const gesture = () => {
    bursts = 0;
    check();
  };
  const onWheel = (e: WheelEvent) => e.deltaY < 0 && gesture();
  const onKey = (e: KeyboardEvent) => upKey(e.key) && gesture();
  trx.addEventListener("wheel", onWheel, { passive: true });
  trx.addEventListener("touchmove", gesture, { passive: true });
  trx.addEventListener("keydown", onKey);
  tellNear();
  queueMicrotask(() => {
    if (!disposed) write(trx.scrollHeight);
  });

  return {
    stuck: () => stuck,
    bursts: () => bursts,
    reset() {
      stuck = true;
      anchor = null;
      bursts = 0;
      write(trx.scrollHeight);
      check();
    },
    gesture,
    check,
    watchTop(el) {
      if (el === top) return;
      if (top) io?.unobserve(top);
      top = el;
      if (el) io?.observe(el);
    },
    release(opts) {
      stuck = false;
      // By the first run on screen, never a bubble in it, nor another field about to close: the header about to grow would
      // be pushed off the top.
      anchor = opts?.keepAnchor ? { ...captureLine(trx), el: null } : null;
      wrote = null;
      tellNear();
    },
    written: () => written,
    onScroll() {
      if (disposed) return;
      const now = trx.scrollTop;
      tellNear();
      // A write of ours: the line and the foot stay as they were.
      if (wrote !== null && Math.abs(now - wrote) <= 1) {
        wrote = null;
        lastTop = now;
        return;
      }
      wrote = null;
      if (now < lastTop - 1 || now > NEAR_TOP_PX) bursts = 0;
      lastTop = now;
      // Never while a name is being typed on screen, however near the foot: the foot kept as a phone's keys come up would
      // take the field off it.
      stuck = trx.scrollHeight - now - trx.clientHeight < FOOT_PX && !shownRun(trx);
      anchor = stuck ? null : captureAnchor(trx);
      if (now <= NEAR_TOP_PX) check();
    },
    dispose() {
      disposed = true;
      if (checking !== null) clearTimeout(checking);
      checking = null;
      mo.disconnect();
      ro?.disconnect();
      io?.disconnect();
      if (frame && typeof cancelAnimationFrame === "function") cancelAnimationFrame(frame);
      frame = 0;
      trx.removeEventListener("wheel", onWheel);
      trx.removeEventListener("touchmove", gesture);
      trx.removeEventListener("keydown", onKey);
    },
  };
}
