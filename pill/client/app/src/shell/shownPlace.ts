// The place the main pane shows, as `useShown` (App.tsx) publishes it. A move to a thread the device does not hold yet
// keeps the screen that was there until the thread's first window (at most 150ms); a screen that read its own part of
// the address (a Board's channel, a wiki doc, an open task, a routine, a Settings page, a View's params) or its Back
// from the live `place()` meanwhile redrew itself for the thread being moved to, then the thread took its place. Read
// from here, a screen and its Back stay as they were until the swap.
//
// The frame is one value (the place, the entry behind it, whether it was a jump, what it was opened under), the main pane's
// own screen read from it, so a Back or a trail never pairs one screen with another's history. It is worked out as the address moves: every move but
// one to a thread not held yet reads the same as the live place, in the same step. With no main pane mounted (a unit
// test, a screen drawn alone) each reader is the live one.
//
// What is drawn reads from here; what is written (`replacePlace`, `go`) still checks the live `place()`, so a click on
// the old screen during the wait never writes over the move under way.

import { createSignal, type Accessor } from "solid-js";
import { canGoBackHistory, currentEntryIsJump, currentUnder, hashOf, place, previousPlace, upOf, type Place, type Screen, type Under } from "../route";

/** What the main pane shows: its place, the entry behind it in this session, whether it was opened by a jump, and what under. */
export interface ShownFrame {
  place: Place;
  previous: Place | null;
  jump: boolean;
  /** Left out when it is its default parent. */
  under?: Under;
}

const key = (p: Place | null): string => (p ? hashOf(p) : "");

/** What a screen was opened under, as the addresses it holds. */
const underKey = (u: Under | null | undefined): string => (u ? `${key(u.at)} ${underKey(u.under)}` : "");

/** Two frames that would draw the same: one address, one entry behind, one way in, opened under the same. */
export function sameShownFrame(a: ShownFrame, b: ShownFrame): boolean {
  return key(a.place) === key(b.place) && key(a.previous) === key(b.previous) && a.jump === b.jump && underKey(a.under) === underKey(b.under);
}

const [host, setHost] = createSignal<{ owner: object; frame: Accessor<ShownFrame> } | null>(null, { ownedWrite: true });
const held = (): { frame: ShownFrame } | null => {
  const h = host();
  return h ? { frame: h.frame() } : null;
};

/** The main pane's host says where what it shows is read (once, as it is made). */
export function publishShownFrame(owner: object, frame: Accessor<ShownFrame>): void {
  setHost({ owner, frame });
}

/** The host is gone: the readers are the live ones again. Another host's frame is left as it is. */
export function clearShownFrame(owner: object): void {
  setHost((h) => (h && h.owner !== owner ? h : null));
}

/** The place the main pane shows (the live `place()` with none mounted). */
export function shownPlace(): Place {
  return held()?.frame.place ?? place();
}

/** The screen the main pane shows: what a screen reads its own part of the address from. */
export function shownScreen(): Screen {
  return shownPlace().screen;
}

/** The entry behind the one shown, in this session (`previousPlace`). */
export function shownPreviousPlace(): Place | null {
  const h = held();
  return h ? h.frame.previous : previousPlace();
}

/** Whether the screen shown was opened by a jump across the app (`currentEntryIsJump`). */
export function shownEntryIsJump(): boolean {
  const h = held();
  return h ? h.frame.jump : currentEntryIsJump();
}

/** What the screen shown was opened under, when that is not its default parent (`currentUnder`). */
export function shownUnder(): Under | null {
  const h = held();
  return h ? (h.frame.under ?? null) : currentUnder();
}

/**
 * The screen above the one shown (`upOf`). A screen says its own (`setUpPlace`) once it is drawn, which only moves the
 * stack's tick: it is heard here (`canGoBackHistory` reads the tick) without the shown place moving with the live one.
 */
export function shownUpOf(): Place | null {
  canGoBackHistory();
  return upOf(shownPlace(), shownUnder());
}

// For the tests only.
if ((globalThis as { __PILL_TEST__?: boolean }).__PILL_TEST__) {
  (globalThis as { __pillShown?: unknown }).__pillShown = { shownPlace, shownPreviousPlace, shownEntryIsJump, shownUnder };
}
