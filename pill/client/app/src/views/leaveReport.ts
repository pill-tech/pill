// When a View's own `leave` is told against it. Its frame hears the app's window go as the app does (closed, reloaded, sent
// elsewhere) and says `leave`, which may be heard before the app's own `beforeunload` or `pagehide`, or with neither ever
// heard (a window closed at once): it looks like a page that navigated. The frame is ended either way, at once
// (sidebar-pages/sandbox.ts). Only the report waits, `UNLOAD_SETTLE_MS`, and goes only if the app is still here by then.

import { UNLOAD_SETTLE_MS, type GuardClock } from "../shell/frameGuard";

const realClock: GuardClock = {
  set: (fn, ms) => setTimeout(fn, ms),
  clear: (t) => clearTimeout(t as ReturnType<typeof setTimeout>),
};

export interface LeaveReport {
  /** Sends in `UNLOAD_SETTLE_MS`, unless the app's window is going, or goes before then. */
  schedule(send: () => void): void;
  /** Hears no more; what waits is never sent. */
  stop(): void;
}

/**
 * Only the app's own window (`ear`) says it goes, never the frame. A tab only hidden is not one going: a View that
 * navigates in the background is told on all the same.
 */
export function makeLeaveReport(o: { ear: Pick<Window, "addEventListener" | "removeEventListener">; clock?: GuardClock }): LeaveReport {
  const { ear } = o;
  // A window's own; an `ear` that is no window may have none.
  const doc = (ear as { document?: Document }).document;
  const clock = o.clock ?? realClock;
  const held = new Set<unknown>();
  let settling: unknown = null;
  let unloading = false;
  let stopped = false;

  const drop = () => {
    for (const t of held) clock.clear(t);
    held.clear();
  };
  const unsettle = () => {
    if (settling !== null) clock.clear(settling);
    settling = null;
  };
  // Counted from the app's next turn, as `watchUnload` does: a "Leave site?" dialog holds the app's timers, and what came
  // due while it was open would run at once as it closes.
  const settle = () => {
    unsettle();
    settling = clock.set(() => {
      settling = clock.set(() => {
        settling = null;
        unloading = false;
      }, UNLOAD_SETTLE_MS);
    }, 0);
  };

  // The app's own window alone: a capture listener there also hears what is dispatched at any element in the page.
  const ours = (e: Event) => !e.target || e.target === ear || e.target === doc;
  const onBeforeUnload = (e: Event) => {
    if (!ours(e)) return;
    unloading = true;
    drop();
    // It may yet stay (cancelled, a download).
    settle();
  };
  const onPageHide = (e: Event) => {
    if (!ours(e)) return;
    unloading = true;
    drop();
    // Gone until `pageshow`, if it is ever back (the back/forward cache).
    unsettle();
  };
  const onPageShow = (e: Event) => {
    if (ours(e) && unloading) settle();
  };
  ear.addEventListener("beforeunload", onBeforeUnload, true);
  ear.addEventListener("pagehide", onPageHide, true);
  ear.addEventListener("pageshow", onPageShow, true);

  return {
    schedule(send) {
      if (stopped || unloading) return;
      const t = clock.set(() => {
        held.delete(t);
        send();
      }, UNLOAD_SETTLE_MS);
      held.add(t);
    },
    stop() {
      stopped = true;
      drop();
      unsettle();
      ear.removeEventListener("beforeunload", onBeforeUnload, true);
      ear.removeEventListener("pagehide", onPageHide, true);
      ear.removeEventListener("pageshow", onPageShow, true);
    },
  };
}
