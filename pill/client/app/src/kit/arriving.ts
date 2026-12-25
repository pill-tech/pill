// When a move is seen (Wave N9d-2): the twin of kit/leaving.ts. An effect's first half runs before anything of the change
// is written to the page, so the marks and the screens still stand as they were drawn; the next frame, before it is drawn,
// has them as they are now. What moves then is kit/navMotion.ts's.

import { createEffect, onCleanup, untrack } from "solid-js";
import { hasOrigin, reducedMotion } from "../shell/spatialTransition";
import type { NavDir } from "../shell/spatialTransition";
import { justLanded } from "../shell/behind";
import { morphing } from "../shell/morph";
import { hashOf, phone } from "../route";
import type { Place } from "../route";
import { handingOver } from "./handoff";
import { arriveView, handEl, handled } from "./motion";
import { NOWHERE, moveMarks, seeMarks, seeScreens, showScreens } from "./navMotion";
import type { Marks, Screens, Way } from "./navMotion";

/** How long after a press a move still answers it: a screen may wait on its rows, or its code, for a moment. */
const ANSWER_MS = 1500;
/** How many frames a screen whose code is still loading is waited for. */
const WAIT_FRAMES = 12;

/**
 * Whether the screen a move goes to comes up in its place. Not where another motion shows it already: a phone's push or
 * pop, a swipe the finger or the browser carried (`carried`), a file growing from its card, an ask handed on to the next
 * (`handing`, kit/handoff.ts: said before the move, taken by the ask that comes); nor a new thread's own first
 * message (`sending`: the hand is on the composer), whose words growing from it are what is seen, wherever it is sent from
 * (a new discussion, Home, a project's overview): a screen coming up under them would dim them as they come.
 */
export function comesUp(m: { dir: NavDir; carried: boolean; from: Place; to: Place; sending: boolean; handing?: boolean }, origin = hasOrigin()): boolean {
  if (m.dir !== "none" || m.carried || m.handing || origin) return false;
  return !(m.sending && m.from.screen.kind !== "thread" && m.to.screen.kind === "thread");
}

/**
 * A part that turns to another place where it stands, its words written over the last ones or read a moment later (the
 * Board's name and its messages, as another channel is picked beside them): it comes up as they are drawn, if a hand asked
 * for it. Not on a phone, which slides the whole screen.
 */
export function turned(el: Element | undefined): void {
  if (el && !untrack(phone) && handled(ANSWER_MS) && !reducedMotion()) arriveView(el);
}

export interface Arriving {
  /** Told of every move as it is made (`onNavTransition`), before the page changes. */
  move(dir: NavDir, from: Place, to: Place, carried: boolean): void;
}

/** Watches the address and the screen drawn, over the app's frame. `place`: the address now; `shown`: the screen drawn. */
export function useArriving(frame: () => Element | undefined, place: () => Place, shown: () => Place, phone: () => boolean): Arriving {
  let moved: { ok: boolean } | null = null;
  let marks: Marks | null = null;
  let screens: Screens | null = null;
  let way: Way = NOWHERE;
  let at = 0;
  const later = () => {
    if (!at) at = requestAnimationFrame(() => look(0));
  };
  const look = (tries: number) => {
    at = 0;
    const app = frame();
    if (!app) return void (marks = screens = null);
    // The marks first: the screen comes from the side they went to.
    if (marks) way = moveMarks(marks);
    marks = null;
    if (!screens) return;
    // A file closing onto its card, or a sheet or a window going away, already shows what it was over; one carried to the
    // Side Panel, Full screen or Compare (shell/morph.ts), or put back in its card by a finger, is the move itself.
    if (!morphing() && !justLanded() && !document.querySelector(".u-tx-ghost, [data-u-leave]") && !showScreens(app, screens, untrack(shown).project, { way, phone: untrack(phone) }) && tries < WAIT_FRAMES) return void (at = requestAnimationFrame(() => look(tries + 1)));
    screens = null;
    way = NOWHERE;
  };
  const answers = (): boolean => handled(ANSWER_MS) && !reducedMotion();
  // What was there is what was last drawn: a second move in the same frame keeps the first one's look.
  const key = (p: Place): string => hashOf(p);
  let here: string | undefined;
  createEffect(
    () => {
      const now = key(place());
      if (here !== undefined && here !== now) untrack(() => {
        const app = frame();
        if (app && answers()) (marks ??= seeMarks(app)), later();
      });
      return (here = now);
    },
    () => {},
  );
  let on: Place | undefined;
  createEffect(
    () => {
      const now = shown();
      if (on && key(on) !== key(now)) untrack(() => {
        const app = frame();
        if (app && moved?.ok && answers()) (screens ??= seeScreens(app, on!.project)), later();
        moved = null;
      });
      on = now;
      return key(now);
    },
    () => {},
  );
  onCleanup(() => {
    if (at) cancelAnimationFrame(at);
    marks = screens = null;
  });
  return { move: (dir, from, to, carried) => void (moved = { ok: comesUp({ dir, from, to, carried, sending: !!handEl()?.closest(".comp, .cmp"), handing: handingOver() !== null }) }) };
}
