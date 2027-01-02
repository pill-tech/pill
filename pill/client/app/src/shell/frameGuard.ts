// A sandboxed frame's own document, vouched for: the guard an html-view (viz/view.ts) and the diagram frame
// (wiki/diagramFrame.ts) put in the page they hand the sandbox host page (`sandboxFrame.ts`), and the app's side of it.
// A Sidebar View's bootstrap holds the same guard in its own words (sidebar-pages/frame.ts, `bootFrame`).
//
// A frame's loads are two: the sandbox host page, then the page the app made written in its place. Any other is a
// document the app did not put there. `document.open()` wipes the written page and every listener on it and its window
// (its leave guard with them), so a page could wipe itself and navigate before its own load and have its new document
// taken for the second load. So the second load counts only once the page's guard vouches for it over the frame's port
// (which only the document the app made holds: a document the frame navigated to cannot answer at all): its own window's
// trusted `load` heard, its document never reset. The wipe takes the document's children away (`<html>` with them): a
// `MutationObserver` on the document itself, its getters taken before the page ran, sees that and says `reset` at once,
// before a navigation queued after it can load. A page never removes the document's own direct children (its doctype,
// `<html>`, or any other node at the top level), in parsing or after; only the wipe does.
//
// A page in a process of its own (Chromium's, for a sandboxed frame) can wipe itself, navigate and then never return
// (`for (;;)`): its observer never runs, its leave guard is gone with the wipe, and a document that never finishes loading
// fires no `load`. Nothing is said at all, so silence is what tells: a frame is asked to vouch for as long as it lives
// (`watchUnload`, its `watch`). One that hangs in its page's first task may not even be heard to open its port.
//
// That process is every sandboxed frame's of the app, not one's: Chromium groups them by site, and the app has one. So a
// page that hangs holds up the others too, and taking its frame away does not free them: the process runs on, and takes
// each new frame in, until the last in it is gone. Nothing a page can ask for parts them: each already has an opaque
// origin of its own, `Origin-Agent-Cluster` is only a hint (it leaves them together), and grouping by document is a flag
// of the browser's. So a frame held up is as silent as the one that hung, and is ended the same way (`SILENT`), which
// empties the process for the next; and as neither can be told from the other, `SILENT` never says the page left, and an
// html-view ended by it keeps the reader's note and choices.
//
// All of this is so only where the browser gives sandboxed frames a process apart from the app's. Where they share the
// app's (seen in headless Chrome left to itself, and in full Chrome with isolation off), a page that hangs hangs the
// whole app with it: the timers here cannot run either, so no `SILENT` ever comes, and nothing in the app can end it.

/** What the guard says over the frame's port. */
export type GuardWord = "loaded" | "reset";

/**
 * The guard, run inside the frame before any of the page: serialized with `Function.prototype.toString` (`guardSource`),
 * so it names nothing outside itself. `say` is how it speaks over the frame's port (taken by the caller before the page
 * ran). Returns the answer to the app's `vouch`: `loaded` once its own window's trusted `load` was heard and its document
 * was never reset, else `reset`. `reset` is said at most once, whichever comes first: unasked, as it sees the wipe, or
 * as the answer to a `vouch` it cannot vouch for. After it, a `vouch` is answered with nothing (no second `reset`, and
 * never `loaded`).
 */
export function frameGuard(say: (word: GuardWord) => void): () => void {
  "use strict";
  const win = window;
  const rapply = Reflect.apply;
  const rdesc = Reflect.getOwnPropertyDescriptor;
  let loaded = false;
  let reset = false;
  // A capture listener on the window, added before any of the page's: a page cannot stop it, nor stand a load of its
  // own (`dispatchEvent`, never trusted) in for the browser's.
  win.addEventListener(
    "load",
    (e) => {
      if (e.isTrusted) loaded = true;
    },
    true,
  );
  const wiped = () => {
    if (reset) return;
    reset = true;
    try {
      say("reset");
    } catch {
      /* the app is gone */
    }
  };
  const wobj = win as unknown as Record<string, unknown>;
  const Watch = typeof win.MutationObserver === "function" ? win.MutationObserver : null;
  const getter = (C: unknown, name: string) => {
    const d = typeof C === "function" ? rdesc((C as { prototype: object }).prototype, name) : undefined;
    return d && typeof d.get === "function" ? d.get : null;
  };
  const removedOf = getter(wobj.MutationRecord, "removedNodes");
  const countOf = getter(wobj.NodeList, "length");
  if (Watch && removedOf && countOf) {
    try {
      const watch = new Watch((records: MutationRecord[]) => {
        for (let i = 0; i < records.length; i++) if ((rapply(countOf, rapply(removedOf, records[i], []), []) as number) > 0) return wiped();
      });
      rapply(Watch.prototype.observe, watch, [document, { childList: true }]);
    } catch {
      /* no watch: the vouch alone still catches it */
    }
  }
  return () => {
    if (!loaded || reset) return wiped();
    try {
      say("loaded");
    } catch {
      /* the app is gone */
    }
  };
}

/** The guard's source, for a bridge script that calls it: `(${guardSource()})(say)`. */
export function guardSource(): string {
  return frameGuard.toString();
}

/**
 * How long a frame's guard has to vouch for its second load before the frame is taken down. As long as the host page's
 * own start (HtmlView's and the diagram frame's `START_MOST_MS`): the answer is one round trip, but a busy or slow page's
 * event loop may hold it, and a frame that never vouches is taken down all the same, only later.
 */
export const LOADED_MS = 20_000;

export interface GuardClock {
  set(fn: () => void, ms: number): unknown;
  clear(t: unknown): void;
}

const realClock: GuardClock = {
  set: (fn, ms) => setTimeout(fn, ms),
  clear: (t) => clearTimeout(t as ReturnType<typeof setTimeout>),
};

/** Why a frame's loads end it. */
export const LOAD_ENDS = {
  another: "the frame loaded another document",
  unvouched: "the frame loaded a document its page did not vouch for",
  reset: "the page reset its document",
} as const;

/** Why a frame was ended for saying it leaves. */
export const LEFT = "the page left for another document";

/**
 * Why a frame was ended for saying nothing, a `leave` of its excused before or not: which of the two it was cannot be told
 * from outside it.
 */
export const SILENT = "the page stopped answering: it hung, or its frame went to another document";

/**
 * Whether a frame was ended for no answer alone (`SILENT`, or its second load never vouched for), so its page may only have
 * hung: never one that said it leaves or was wiped, or whose frame loaded again.
 */
export const endedSilent = (detail: string): boolean => detail === SILENT || detail === LOAD_ENDS.unvouched;

export interface LoadWatch {
  /** Whether the guard has vouched for the second load: only then may it be asked again (before its load, it says `reset`). */
  readonly vouched: boolean;
  /** The frame fired `load`. */
  load(): void;
  /** The frame's port opened: a vouch asked before it is asked now. */
  opened(): void;
  /** The guard's word, heard over the port. */
  heard(word: GuardWord): void;
  /** Hears no more; its wait is cleared. */
  stop(): void;
}

/**
 * The app's side of a frame's loads. The first is the sandbox host page's; at the second the guard is asked to vouch
 * (`ask`, which answers false while the frame's port is not open yet: asked again at `opened`), and the frame is ended
 * (`end`) unless `loaded` comes back within `ms`. A third load, or `reset` (asked or not), ends it at once. Ended once.
 */
export function watchLoads(o: { ask: () => boolean; end: (detail: string) => void; ms?: number; clock?: GuardClock }): LoadWatch {
  const clock = o.clock ?? realClock;
  let loads = 0;
  let vouching = false;
  let vouched = false;
  let early = false;
  let timer: unknown = null;
  let done = false;
  const clear = () => {
    if (timer !== null) clock.clear(timer);
    timer = null;
  };
  const stop = () => {
    done = true;
    early = false;
    vouching = false;
    vouched = false;
    clear();
  };
  const end = (detail: string) => {
    if (done) return;
    stop();
    o.end(detail);
  };
  return {
    get vouched() {
      return vouched;
    },
    load() {
      if (done) return;
      loads += 1;
      if (loads > 2) return end(LOAD_ENDS.another);
      if (loads !== 2) return;
      clear();
      timer = clock.set(() => {
        timer = null;
        end(LOAD_ENDS.unvouched);
      }, o.ms ?? LOADED_MS);
      vouching = true;
      early = !o.ask();
    },
    opened() {
      if (done || !early) return;
      early = !o.ask();
    },
    heard(word) {
      if (done) return;
      if (word === "reset") return end(LOAD_ENDS.reset);
      // Only an answer to the app's own ask: a page cannot make one up early, and the guard says it only when asked.
      if (!vouching) return;
      vouching = false;
      vouched = true;
      clear();
    },
    stop,
  };
}

/**
 * How long after the app's window says it may go (`beforeunload`), or is back (`watchUnload`), a frame's `leave` may still be
 * the app's own doing. The frame hears the same event after the app does, in a process of its own in some browsers, and
 * says so over a port: it is heard after a `setTimeout(0)` of the app's in Chromium, WebKit and Firefox alike, and one
 * said as the app was put away is heard only once it is back, after the event that says so.
 */
export const UNLOAD_SETTLE_MS = 1000;

/** How long after a frame vouched for itself, once a `leave` of its was excused, it is asked to again. */
export const VOUCH_AGAIN_MS = 2000;

/** How long such an ask waits for its answer, counted in seconds one by one: a machine asleep spends one, not all. */
export const VOUCH_WAIT_S = 5;

const TICK_MS = 1000;

/** How long after a frame vouched for itself it is asked to again, with no `leave` of its excused. */
export const VOUCH_EVERY_MS = 5000;

/**
 * How long a frame nothing is held against may say nothing, in seconds counted the same way: as long as its first vouch
 * may take (`LOADED_MS`), so a page busy with work of its own is given no less once it runs than as it starts.
 *
 * So another document can stay where the page was for this long after the ask it never answers, which comes up to
 * `VOUCH_EVERY_MS` later: 25 seconds. One that went before its own load can have that load just before the first wait is
 * out, which begins it anew: about 39 seconds. Both are of the app being seen, whole seconds at a time; the app hidden
 * and seen again meanwhile adds `VOUCH_WAIT_S` at most, however often.
 */
export const SILENT_WAIT_S = LOADED_MS / TICK_MS;

export interface OneWait {
  after(ms: number, fn: () => void): void;
  clear(): void;
}

/** One wait at a time. Safe on a clock that runs what it is given at once: what ran is never kept as still to run. */
export function oneWait(clock: GuardClock): OneWait {
  let timer: unknown = null;
  let turn = 0;
  const clear = () => {
    turn += 1;
    if (timer !== null) clock.clear(timer);
    timer = null;
  };
  return {
    after(ms, fn) {
      clear();
      const mine = turn;
      const t = clock.set(() => {
        if (mine !== turn) return;
        turn += 1;
        timer = null;
        fn();
      }, ms);
      if (mine === turn) timer = t;
    },
    clear,
  };
}

export interface UnloadWatch {
  /** Whether a frame's `leave`, heard now, may be the app's own going: each of the app's events excuses one. */
  excuses(): boolean;
  /**
   * The frame loaded (or its port opened): from a second on it is asked to vouch whether or not a `leave` of its was
   * excused, its wait begun anew.
   */
  watch(): void;
  /** The frame's guard vouched for its document (`loaded`, over its port). */
  heard(): void;
  /** Hears no more; its waits are cleared. */
  stop(): void;
}

/**
 * Tells a frame's `leave` that the app itself caused (it reloads, closes or goes elsewhere, and every frame in it hears
 * `beforeunload` and `pagehide` too) from a page's own navigation. Only the app's window (`ear`) is believed, never the
 * frame. The app's `beforeunload` excuses one `leave` and its `pagehide` one, as a frame says one for each. An excuse not
 * used is taken back `UNLOAD_SETTLE_MS` after an unload that never came (cancelled, a download) and after the app is back
 * (`pageshow`, or seen again or focused with none: iOS Safari and a home-screen app may say a return with one of these
 * alone, platform/foreground.ts). The port stays open throughout: what the page still says is heard.
 *
 * An excuse can go to the wrong `leave`: at a "Leave site?" dialog the person cancels, a frame may never hear of it, and a
 * page that navigates then spends the app's. One that goes on says a second `leave` as it goes, and is ended by it; one
 * that hangs its own process never does, and its new document may never finish loading either. So once a `leave` was
 * excused and the app is still here, the frame's guard is asked to vouch again (`ask`: false until it has vouched for the
 * frame's second load), at once and then every `VOUCH_AGAIN_MS` for as long as the frame lives, since the document it
 * went to may take any time to answer. Only the app's own document holds the port, so with no answer in `VOUCH_WAIT_S`
 * the frame is ended (`end`). Nothing is asked, or waited for, while the app is put away or its tab hidden: a browser may
 * hold a hidden frame's timers, its answer with them, for far longer than that. Once seen again it is asked at once, and
 * what it had waited still counts, or a page that hangs would stay for good under someone who looks away now and then. An
 * honest one may need a moment to run again, so `VOUCH_WAIT_S` of the wait is left to it then; once in a silence, or
 * looking away more often than that would do the same.
 *
 * A page can also go without a word (the top of this file), so from `watch` on a frame is asked with no `leave` excused too:
 * every `VOUCH_EVERY_MS`, and ended only after `SILENT_WAIT_S` with no answer, as a page may be busy that long in good
 * faith. Before its second load is vouched for it cannot be asked (`ask` answers false), and a page that went before its own
 * load may never have one: the same wait ends it.
 */
export function watchUnload(o: { ear: Pick<Window, "addEventListener" | "removeEventListener">; ask: () => boolean; end: (detail: string) => void; clock?: GuardClock }): UnloadWatch {
  const { ear } = o;
  // A window's own; an `ear` that is no window may have none.
  const doc = (ear as { document?: Document }).document;
  const clock = o.clock ?? realClock;
  const settling = oneWait(clock);
  const checking = oneWait(clock);
  let asked = false;
  let hidden = false;
  let away = false;
  let done = false;
  // The frame is asked from now on; a `leave` was excused, so sooner; whether an ask is out; the seconds it has waited.
  let watched = false;
  let doubted = false;
  let out = false;
  let waited = 0;
  // Whether this silence has had the wait it is left with on a return made up to `VOUCH_WAIT_S`.
  let eased = false;
  const pausedNow = () => away || doc?.visibilityState === "hidden";
  let paused = pausedNow();
  // Counted from the app's next turn: a "Leave site?" dialog holds the app's timers, and all that came due while it was
  // open would run at once as it closes, before what the frame said is heard.
  const settle = () => settling.after(0, () => settling.after(UNLOAD_SETTLE_MS, () => (asked = hidden = false)));
  // Its wait set first: the answer may come before `o.ask` returns.
  const send = () => {
    checking.after(TICK_MS, tick);
    out = true;
    if (!o.ask()) out = false;
  };
  const anew = () => {
    waited = 0;
    eased = false;
  };
  const ask = () => {
    anew();
    send();
  };
  // Its second load not vouched for yet: that has a wait of its own (`LOADED_MS`), but only once it loads.
  const most = () => (out && doubted ? VOUCH_WAIT_S : SILENT_WAIT_S);
  const tick = () => {
    waited += 1;
    if (waited >= most()) {
      stop();
      return o.end(SILENT);
    }
    // Asked again each second: a page that clears every timer may have lost the last ask.
    const was = out;
    send();
    if (!was && out) anew();
  };
  // Seen again in the middle of a wait: it goes on from where it was.
  const resume = () => {
    const was = out;
    send();
    if (!was && out) return anew();
    const left = most() - VOUCH_WAIT_S;
    if (waited <= left || eased) return;
    waited = left;
    eased = true;
  };
  // Only a change counts: told twice that the app is seen, a wait under way goes on.
  const syncPause = () => {
    const next = pausedNow();
    if (next === paused) return;
    paused = next;
    // What it was asked stays out: an answer that comes while the app is away counts.
    if (paused) checking.clear();
    else if (watched || doubted) resume();
  };
  // The app's own window alone: a capture listener there also hears what is dispatched at any element in the page.
  const ours = (e: Event) => !e.target || e.target === ear || e.target === doc;
  const onBeforeUnload = (e: Event) => {
    if (!ours(e)) return;
    asked = true;
    settle();
  };
  const onPageHide = (e: Event) => {
    if (!ours(e)) return;
    hidden = away = true;
    settling.clear();
    syncPause();
  };
  const back = () => {
    away = false;
    if (asked || hidden) settle();
    syncPause();
  };
  const onPageShow = (e: Event) => {
    if (ours(e)) back();
  };
  // A return with no `pageshow`, never while the page says it is hidden. Once: a focus said again keeps no excuse longer.
  const onSeen = () => (away && doc?.visibilityState !== "hidden" ? back() : syncPause());
  const onFocus = (e: Event) => {
    if (ours(e)) onSeen();
  };
  // Not every `doc` a test stands in hears events.
  const seen = typeof doc?.addEventListener === "function" ? doc : undefined;
  const stop = () => {
    done = true;
    asked = hidden = watched = doubted = out = false;
    settling.clear();
    checking.clear();
    ear.removeEventListener("beforeunload", onBeforeUnload, true);
    ear.removeEventListener("pagehide", onPageHide, true);
    ear.removeEventListener("pageshow", onPageShow, true);
    ear.removeEventListener("focus", onFocus, true);
    seen?.removeEventListener("visibilitychange", onSeen);
  };
  ear.addEventListener("beforeunload", onBeforeUnload, true);
  ear.addEventListener("pagehide", onPageHide, true);
  ear.addEventListener("pageshow", onPageShow, true);
  ear.addEventListener("focus", onFocus, true);
  seen?.addEventListener("visibilitychange", onSeen);
  return {
    excuses() {
      if (done || (!asked && !hidden)) return false;
      if (asked) asked = false;
      else hidden = false;
      if (!asked && !hidden) settling.clear();
      doubted = true;
      if (paused) anew();
      else ask();
      return true;
    },
    watch() {
      if (done) return;
      watched = true;
      out = false;
      anew();
      // Not asked at once: its second load asks for itself (`watchLoads`).
      if (!paused) checking.after(TICK_MS, tick);
    },
    heard() {
      if (!out) return;
      out = false;
      anew();
      if (!paused && !done) checking.after(doubted ? VOUCH_AGAIN_MS : VOUCH_EVERY_MS, ask);
    },
    stop,
  };
}
