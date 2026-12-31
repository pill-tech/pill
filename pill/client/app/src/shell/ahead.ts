// The parts of the app that come after its first screen (`App.tsx` lists them): when each is fetched, so opening one
// later draws at once, and launching never waits on any. Between them they are some 5 MB of scripts and sheets: read in
// one go as the first screen was painted, they held the page for a second just as the member began to type. So they
// come one after another, the page let go between two, never while the member is typing or pressing, and in the app not
// before its launch is over. What the member reaches for sooner is fetched then, by itself (`wakeOn`).

import { isImeComposing } from "../kit/ime";
import { LINK_ZONE, NATIVE_ZONE, findTarget, mayHijack } from "../kit/contextMenuTargets";

/** A part from a chunk of its own (`kit/later.tsx`). */
export interface Part {
  /** Asks for it, or gives the ask already out; one that failed is asked for again. */
  preload: () => Promise<unknown>;
  /** Whether it is in, so it draws at once. */
  here: () => boolean;
}

/** After the first paint, how long the app is left to its launch before the first part: ms. */
export const LAUNCH_MS = 1200;
/** Then until its first sync has settled, this long at most. */
export const SETTLE_MOST = 3000;
/** Under the tests, which wait for every part: a moment, so a measured launch is over its first paint. */
export const TEST_MS = 200;
/** A key or a press this recent holds the next part back, this long at most. */
export const QUIET_MS = 400;
export const QUIET_MOST = 4000;

const sleep = (ms: number) => new Promise<void>((done) => setTimeout(done, ms));
/** Resolves when the page has nothing else to do, `most` ms on at the latest (no idle callback: after `without`). */
const idle = (most: number, without: number) =>
  new Promise<void>((done) => {
    const w = globalThis as { requestIdleCallback?: (cb: () => void, o?: { timeout: number }) => number };
    if (w.requestIdleCallback) w.requestIdleCallback(() => done(), { timeout: most });
    else setTimeout(done, without);
  });

export interface Ahead {
  /** Fetches the parts: `soon` one after another, then `later`. Called once, as the first screen is on the page. */
  start: () => void;
  /** The member is reaching past the first screen: what is left of `soon` comes now, still one after another. */
  rush: () => void;
  /** A key or a press, now: the next part waits until the member has paused. */
  busy: () => void;
  /** Resolves once `soon` is in (or failed to come), and once every part is. */
  soonIn: Promise<void>;
  allIn: Promise<void>;
}

export function ahead(o: { soon: () => readonly Part[]; later: () => readonly Part[]; test: boolean; settled: () => boolean; painted: () => Promise<void> }): Ahead {
  let last = -Infinity;
  let rushed = false;
  let rush = () => {};
  const rushing = new Promise<void>((done) => (rush = () => ((rushed = true), done())));
  let soonDone = () => {};
  let allDone = () => {};
  const soonIn = new Promise<void>((done) => (soonDone = done));
  const allIn = new Promise<void>((done) => (allDone = done));
  /** A wait a rush ends. */
  const wait = (p: Promise<void>) => (rushed ? Promise.resolve() : Promise.race([p, rushing]));

  const quiet = async () => {
    const from = Date.now();
    while (!rushed && Date.now() - last < QUIET_MS && Date.now() - from < QUIET_MOST) await wait(sleep(50));
  };
  const each = async (parts: readonly Part[]) => {
    for (const part of parts) {
      if (part.here()) continue;
      await quiet();
      await part.preload().catch(() => undefined);
      // The page is let go: a key pressed meanwhile is heard, and drawn, before the next.
      await sleep(0);
    }
  };
  const run = async () => {
    await o.painted();
    if (o.test) await wait(sleep(TEST_MS));
    else {
      await wait(sleep(LAUNCH_MS));
      const from = Date.now();
      while (!rushed && !o.settled() && Date.now() - from < SETTLE_MOST) await wait(sleep(100));
      await wait(idle(2000, 0));
    }
    await each(o.soon());
    soonDone();
    if (!o.test) await idle(4000, 1500);
    await each(o.later());
    allDone();
  };
  return { start: () => void run(), rush: () => rush(), busy: () => void (last = Date.now()), soonIn, allIn };
}

/** The words the first screen is there to take: pressing or typing in them reaches for nothing else. */
const COMPOSER = ".cmp";
/** What a thread is opened from: a row of the sidebar, of Home, a card or a link that names one. */
const THREAD = "li.trw, li.swr, [data-thread-id], [data-entity][data-kind='thread']";
const CHIP = "[data-entity]";

const on = (e: Event): Element | null => (e.target instanceof Element ? e.target : null);

/**
 * What the member does that a part still on its way is for. Pointing at a thread, or sending one, asks for the thread's
 * pane; pointing at a chip, for its hover card; a right click, for the menu, which opens as it lands. Any other press or
 * key past the composer asks for the rest (`Ahead.rush`). Typing in the composer, or pressing it, asks for nothing.
 */
export function wakeOn(doc: Document, a: Pick<Ahead, "rush" | "busy">, parts: { thread: Part; hover: Part; menu: Part }): () => void {
  const ask = (part: Part) => part.preload().catch(() => undefined);
  let presses = 0;
  /** What was selected as the right button went down: a Mac picks the word under the pointer before it sends the menu. */
  let held: Range[] | null = null;
  let over: Element | null = null;

  const ranges = (): Range[] => {
    const s = doc.getSelection();
    return s && !s.isCollapsed ? Array.from({ length: s.rangeCount }, (_, i) => s.getRangeAt(i).cloneRange()) : [];
  };
  const select = (to: Range[]) => {
    const s = doc.getSelection();
    s?.removeAllRanges();
    for (const r of to) if (r.startContainer.isConnected) s?.addRange(r);
  };

  const onDown = (e: PointerEvent) => {
    a.busy();
    presses++;
    held = e.button === 2 || (e.button === 0 && e.ctrlKey) ? ranges() : null;
    const t = on(e);
    if (t?.closest(THREAD)) void ask(parts.thread);
    if (!t?.closest(COMPOSER)) a.rush();
  };
  const onKey = (e: KeyboardEvent) => {
    a.busy();
    presses++;
    if (on(e)?.closest(COMPOSER)) {
      // Sent: a new thread opens on its pane.
      if (e.key === "Enter" && !e.shiftKey && !isImeComposing(e)) void ask(parts.thread);
      return;
    }
    // Tab, an arrow, Enter: walking the page. A letter or a modifier alone is not.
    if (e.key.length > 1 && !["Shift", "Control", "Alt", "Meta", "CapsLock"].includes(e.key)) a.rush();
  };
  const onOver = (e: PointerEvent) => {
    if (e.pointerType === "touch") return;
    const t = on(e);
    if (t?.closest(THREAD)) void ask(parts.thread);
    over = t?.closest(CHIP) ?? null;
    if (!over || parts.hover.here()) return;
    const chip = over;
    const { clientX, clientY, pointerType } = e;
    // Said again once the card can hear it, while the pointer still rests there.
    void ask(parts.hover).then(() => setTimeout(() => over === chip && chip.isConnected && t!.dispatchEvent(new PointerEvent("pointerover", { bubbles: true, clientX, clientY, pointerType })), 0));
  };
  const onMenu = (e: MouseEvent) => {
    const t = on(e);
    // A finger's hold is the device's own until the menu is in.
    if (!t || parts.menu.here() || (e as PointerEvent).pointerType === "touch") return;
    const hit = findTarget(t);
    if (!hit || t.closest(".dlc-live")) return;
    const was = held ?? ranges();
    held = null;
    const facts = {
      shift: e.shiftKey,
      native: !!t.closest(NATIVE_ZONE),
      selected: was.some((r) => r.intersectsNode(hit.el)),
      link: (hit.kind === "message" || hit.kind === "deliverable") && !!t.closest(LINK_ZONE),
      taken: e.defaultPrevented,
    };
    if (!mayHijack(facts)) return;
    e.preventDefault();
    const at = presses;
    const { clientX, clientY, screenX, screenY, button, buttons, ctrlKey } = e;
    void ask(parts.menu).then(() =>
      setTimeout(() => {
        // Pressed or typed since, or what it was on is gone: that menu is no longer wanted.
        if (at !== presses || !t.isConnected || !parts.menu.here()) return;
        select(was);
        t.dispatchEvent(new PointerEvent("contextmenu", { bubbles: true, cancelable: true, view: doc.defaultView, clientX, clientY, screenX, screenY, button, buttons, ctrlKey, pointerType: "mouse" }));
      }, 0),
    );
  };

  const o = { capture: true, passive: true } as const;
  doc.addEventListener("pointerdown", onDown, o);
  doc.addEventListener("keydown", onKey, o);
  doc.addEventListener("pointerover", onOver, o);
  doc.addEventListener("contextmenu", onMenu, true);
  return () => {
    doc.removeEventListener("pointerdown", onDown, o);
    doc.removeEventListener("keydown", onKey, o);
    doc.removeEventListener("pointerover", onOver, o);
    doc.removeEventListener("contextmenu", onMenu, true);
  };
}
