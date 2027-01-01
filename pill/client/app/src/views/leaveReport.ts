// When a View's own `leave` is told against it. Its frame hears the app's window go as the app does (closed, reloaded, sent
// elsewhere) and says `leave`, which may be heard before the app's own `beforeunload` or `pagehide`, or with neither ever
// heard (a window closed at once): it looks like a page that navigated. The frame is ended either way, at once
// (sidebar-pages/sandbox.ts). Only the report waits, `UNLOAD_SETTLE_MS`, and goes only if the app is still here by then.

import { UNLOAD_SETTLE_MS, oneWait, type GuardClock, type OneWait } from "../shell/frameGuard";

const realClock: GuardClock = {
  set: (fn, ms) => setTimeout(fn, ms),
  clear: (t) => clearTimeout(t as ReturnType<typeof setTimeout>),
};

export interface LeaveReport {
  /** Sends in `UNLOAD_SETTLE_MS`, unless the app's window is put away, or says it goes before then. */
  schedule(send: () => void): void;
  /** Hears no more; what waits is never sent. */
  stop(): void;
}

/**
 * Only the app's own window (`ear`) says it goes, never the frame. A tab only hidden is not one going: a View that
 * navigates in the background is told on all the same.
 *
 * A `leave` heard after the app's `beforeunload` is held, not dropped: the app's own was excused before it came here
 * (`watchUnload`), so if the app stays (a "Leave site?" dialog cancelled) this one is the page's. One heard from the app's
 * `pagehide` until a settle after its return is dropped: a frame may say two for that one, and both be heard only then.
 */
export function makeLeaveReport(o: { ear: Pick<Window, "addEventListener" | "removeEventListener">; clock?: GuardClock }): LeaveReport {
  const { ear } = o;
  // A window's own; an `ear` that is no window may have none.
  const doc = (ear as { document?: Document }).document;
  const clock = o.clock ?? realClock;
  const held = new Set<OneWait>();
  const settling = oneWait(clock);
  // What was heard since the app's `beforeunload`, until the app's next turn; null outside that.
  let asking: (() => void)[] | null = null;
  // Put away (`pagehide`), and not back yet; the same, until it has settled once back.
  let away = false;
  let quiet = false;
  let stopped = false;

  const hold = (send: () => void) => {
    const wait = oneWait(clock);
    held.add(wait);
    wait.after(UNLOAD_SETTLE_MS, () => {
      held.delete(wait);
      send();
    });
  };
  const drop = () => {
    for (const wait of held) wait.clear();
    held.clear();
    asking = null;
  };
  const schedule = (send: () => void) => {
    if (stopped || quiet) return;
    if (asking) asking.push(send);
    else hold(send);
  };
  // Counted from the app's next turn, as `watchUnload` does: a "Leave site?" dialog holds the app's timers, and what came
  // due while it was open would run at once as it closes.
  const settle = () =>
    settling.after(0, () => {
      settling.after(UNLOAD_SETTLE_MS, () => (quiet = false));
      const sends = asking;
      asking = null;
      // Each as if heard now: on a clock that runs at once what it is given, one sent may have stopped this.
      sends?.forEach((send) => schedule(send));
    });

  // The app's own window alone: a capture listener there also hears what is dispatched at any element in the page.
  const ours = (e: Event) => !e.target || e.target === ear || e.target === doc;
  const onBeforeUnload = (e: Event) => {
    if (!ours(e)) return;
    drop();
    // It may yet stay (cancelled, a download).
    asking = [];
    settle();
  };
  const onPageHide = (e: Event) => {
    if (!ours(e)) return;
    away = quiet = true;
    drop();
    // Gone until it is back, if it ever is (the back/forward cache).
    settling.clear();
  };
  const back = () => {
    away = false;
    if (quiet) settle();
  };
  const onPageShow = (e: Event) => {
    if (ours(e)) back();
  };
  // A return with no `pageshow`, as `watchUnload` hears it: never while the page says it is hidden, and once.
  const onSeen = () => {
    if (away && doc?.visibilityState !== "hidden") back();
  };
  const onFocus = (e: Event) => {
    if (ours(e)) onSeen();
  };
  // Not every `doc` a test stands in hears events.
  const seen = typeof doc?.addEventListener === "function" ? doc : undefined;
  ear.addEventListener("beforeunload", onBeforeUnload, true);
  ear.addEventListener("pagehide", onPageHide, true);
  ear.addEventListener("pageshow", onPageShow, true);
  ear.addEventListener("focus", onFocus, true);
  seen?.addEventListener("visibilitychange", onSeen);

  return {
    schedule,
    stop() {
      stopped = true;
      drop();
      settling.clear();
      ear.removeEventListener("beforeunload", onBeforeUnload, true);
      ear.removeEventListener("pagehide", onPageHide, true);
      ear.removeEventListener("pageshow", onPageShow, true);
      ear.removeEventListener("focus", onFocus, true);
      seen?.removeEventListener("visibilitychange", onSeen);
    },
  };
}
