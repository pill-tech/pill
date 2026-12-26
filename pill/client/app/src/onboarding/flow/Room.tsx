// What the guide's screens stand in: the take's canvas behind them, the room beside or over their words, and the bar.
// It reads nothing of a hub, so the first screen and the connect screen are drawn with none too (`Choosing.tsx`).

import { Show, createEffect, createSignal } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import { announce } from "../../shell/Announcer";
import { mode, setTheme } from "../../theme";
import { LOCKUP } from "../../ui";
import { I, openOnboarding } from "../parts";
import { Backdrop } from "./Backdrop";
import type { Take } from "./take";

const MARK = LOCKUP.replace(/(id="|url\(#)(lk[dl][bc])/g, "$1ofl-$2");
/** Wide enough for the words to stand beside the capsule; flow.css has the same width. */
const WIDE = matchMedia("(min-width: 1000px)");
const [wide, setWide] = createSignal(WIDE.matches, { ownedWrite: true });
WIDE.addEventListener("change", (e) => setWide(e.matches));
export { wide };

/**
 * One screen of the guide. `shown`: which it is, null while none is drawn; `title`, its window's; `said`, what a screen
 * reader hears of a move on a narrow window, where the bar does not list the steps.
 */
export function Room(props: { take: Take; step: string; shown: Accessor<string | null>; title: (shown: string) => string; said?: () => string; children: JSX.Element }): JSX.Element {
  const [frame, setFrame] = createSignal<HTMLDivElement | undefined>(undefined, { ownedWrite: true });
  const [room, setRoom] = createSignal<HTMLElement | undefined>(undefined, { ownedWrite: true });
  // Each move: the screen at its top, and the keyboard on its heading, the guide's one h1.
  let moves = 0;
  createEffect(
    () => props.shown(),
    (st) => {
      if (!st) return;
      const said = moves++ > 0 && !wide() ? props.said?.() : "";
      if (said) announce(said);
      let over = false;
      const toHeading = () => {
        const h = frame()?.querySelector<HTMLElement>("#onb-h");
        if (h && document.activeElement !== h) h.focus({ preventScroll: true });
      };
      requestAnimationFrame(() =>
        requestAnimationFrame(() => {
          // on to another screen meanwhile: that one's heading, never this one's
          if (over) return;
          frame()?.scrollTo({ top: 0 });
          frame()?.querySelector(".ofl-pane")?.scrollTo({ top: 0 });
          toHeading();
          requestAnimationFrame(() => {
            if (over) return;
            const a = document.activeElement;
            if (!a || a === document.body || !frame()?.closest(".onb")?.contains(a)) toHeading();
          });
        }),
      );
      document.title = props.title(st);
      return () => {
        over = true;
        document.title = "pill.dev";
      };
    },
  );
  return (
    <div ref={(el: HTMLDivElement) => setFrame(el)} class="ofl-main" data-step={props.step}>
      <Backdrop take={props.take} page={frame} room={room} wide={wide} />
      {props.children}
      <div class="ofl-room" ref={(el: HTMLDivElement) => setRoom(el)} aria-hidden="true" />
    </div>
  );
}

/**
 * The guide's bar: the logo, or Back on a narrow window; what stands in its middle; the theme; and what it ends with.
 * `still`: this screen is on its way to another and is not to be left, so nothing in the bar takes a press.
 */
export function Bar(props: { first: boolean; still?: boolean; onBack: () => void; children?: JSX.Element; end?: JSX.Element }): JSX.Element {
  return (
    <header class="ofl-bar" inert={props.still ? true : undefined}>
      <Show
        when={props.first || wide()}
        fallback={
          <Show when={!props.still}>
            <button type="button" class="ofl-ib" aria-label="Back" onClick={() => props.onBack()}>
              <I i="i-back" />
            </button>
          </Show>
        }
      >
        <button type="button" class="onb-logo" aria-label="Pill setup, back to the start" onClick={() => openOnboarding("welcome")}>
          <span class="wmk" innerHTML={MARK} />
        </button>
      </Show>
      {props.children}
      <span class="ofl-sp" />
      <Show when={props.first || wide()}>
        <button type="button" class="ofl-ib" aria-label={mode() === "paper" ? "Switch to dark theme" : "Switch to light theme"} onClick={() => setTheme(mode() === "paper" ? "dark" : "light")}>
          <I i={mode() === "paper" ? "i-moon" : "i-sun"} />
        </button>
      </Show>
      {props.end}
    </header>
  );
}
