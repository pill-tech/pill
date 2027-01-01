// The first sync, in the Capsule direction: the capsule over the wait's own words and line; and as the app is ready, on
// to the logo, the app coming in round it.

import { Show, createEffect, createMemo, createSignal, onSettled } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import { canDraw, warm } from "./engine";
import { Stage } from "./stage";
import { LOGO, Tumble } from "./launch";
import { after, less } from "./clock";
import { sendCapsule } from "./flight";
import { axis, mul } from "./math";
import { letGo } from "./letgo";
import { offered } from "./which";
import { showSyncState } from "../shell/hub";
import { phone } from "../route";

const [up, setUp] = createSignal(false, { ownedWrite: true });
/** Plays the wait and its end, for review: a sync of a made-up length. */
export function playLaunch(ms = 3600): void {
  const total = 10_240;
  let t = 0;
  const step = () => {
    t += 90;
    if (t >= ms) return showSyncState(null);
    showSyncState({ phase: "syncing" as never, rows: Math.round(total * Math.min(0.99, (t / ms) ** 0.8)), totalRows: total });
    after(90, step);
  };
  showSyncState({ phase: "syncing" as never, rows: 1, totalRows: total });
  after(90, step);
}

/** How long a wait is before it is worth covering. */
const WAIT_MS = 500;
/** However its end goes, the app is on screen by then (by the clock on the wall, not by frames). */
const END_MS = 5_000;
const page = document.documentElement.dataset;
export function LaunchLayer(props: { gate: Accessor<boolean> }): JSX.Element {
  // Through a memo: the sync says how far it is many times a second, and each would start the wait over.
  const waiting = createMemo(() => props.gate() && offered());
  createEffect(
    () => waiting(),
    (on) => {
      // only for a wait that is one: a start that is ready at once has nothing to cover
      if (!on || less()) return;
      let over = false;
      // what draws it is made while the words are up, and it comes when that is there
      const off = after(WAIT_MS, () => warm(() => !over && canDraw() && setUp(true)));
      return () => ((over = true), off());
    },
  );
  return (
    <Show when={up()}>
      <Launch gate={props.gate} />
    </Show>
  );
}
const SIZE = 320;
/** How the logo's own capsule stands. */
export const STAND = mul(axis(0, 0, 1, -0.21), axis(0, 1, 0, 0.4));
function Launch(props: { gate: Accessor<boolean> }): JSX.Element {
  let cv: HTMLCanvasElement | undefined;
  const t = new Tumble();
  let stage: Stage | null = null;
  let over = false;
  let gate: HTMLElement | null = null;
  let lockup: DOMRect | null = null;
  let late: ReturnType<typeof setTimeout> | undefined;
  let hop: (() => void) | undefined;
  /** The app on screen, whatever became of the capsule. */
  const show = () => {
    clearTimeout(late);
    hop?.();
    delete page.launch;
    setUp(false);
  };
  onSettled(() => {
    if (!cv) return;
    gate = document.querySelector<HTMLElement>(".isg");
    lockup = gate?.querySelector(".wmk")?.getBoundingClientRect() ?? null;
    // a phone's wait says its words at the top: there it comes under them, and they stay where they are (craft.css)
    const place = () => {
      const words = phone() ? gate?.querySelector(".isgc")?.getBoundingClientRect() : null;
      cv!.style.top = words?.height ? `${Math.round(words.bottom - 24)}px` : "";
    };
    place();
    addEventListener("resize", place);
    page.launch = "wait";
    // the page is busy with the sync: a late frame is not the drawing's
    stage = new Stage(cv, SIZE, SIZE, t.play, { busy: true, lost: show });
    return () => {
      removeEventListener("resize", place);
      hop?.();
      stage?.dispose();
      // on its way to the logo it says itself when it is there
      if (page.launch === "in") return;
      clearTimeout(late);
      delete page.launch;
    };
  });
  createEffect(
    () => props.gate(),
    (on) => {
      if (on || over) return;
      over = true;
      if (!stage || less()) return show();
      late = setTimeout(show, END_MS);
      t.onStill = () =>
        (hop = after(160, () => {
          const r = cv!.getBoundingClientRect();
          const k = (1 / Math.tan((8.7 * Math.PI) / 180) / 13) * (SIZE / 2);
          page.launch = "in";
          sendCapsule({
            finish: LOGO,
            lean: STAND,
            rest: STAND,
            from: { x: r.left + SIZE / 2, y: r.top + SIZE / 2 - 0.12 * k, len: 2.5 * k },
            to: logo,
            secs: 0.98,
            landed: show,
          });
          setUp(false);
          enter();
        }));
      t.end();
      page.launch = "last";
      // the wait's own words and line; its logo is the app's by now
      letGo(gate, 240, ".gth");
      stage.wake();
      carry(lockup);
    },
  );
  return <canvas ref={(el) => (cv = el)} class="cft-launch" aria-hidden="true" />;
}
/** The logo's own capsule, in the lockup at the head of the column. */
export function logo(): { x: number; y: number; len: number } | null {
  for (const s of document.querySelectorAll<SVGElement>(".scr.app .wmk svg")) {
    const r = s.getBoundingClientRect();
    if (r.width > 0 && r.height > 0) return { x: r.left + r.width * 0.1233, y: r.top + r.height * 0.51, len: r.height * 0.794 };
  }
  return null;
}
/** The logo is on screen all along: the wait's, then the app's, which starts from where that one stood. */
function carry(was: DOMRect | null): void {
  const el = [...document.querySelectorAll<HTMLElement>(".scr.app .wmk")].find((x) => x.getBoundingClientRect().width > 0);
  const now = el?.getBoundingClientRect();
  if (!el || !now || !was?.width) return;
  const [ms, easing] = soft();
  el.animate([{ transform: `translate(${was.left - now.left}px,${was.top - now.top}px)` }, { transform: "none" }], { duration: ms, easing });
}
/** The soft spring (craft.css), as the Web Animations take it; a plain ease where a browser knows no `linear()` (Safari
 *  before 17.2), which throws at one. */
function soft(): [ms: number, easing: string] {
  if (!globalThis.CSS?.supports?.("transition-timing-function", "linear(0, 1)")) return [700, "cubic-bezier(0.22, 1, 0.36, 1)"];
  const css = getComputedStyle(document.documentElement).getPropertyValue("--cft-soft").trim();
  return [parseFloat(css), css.slice(css.indexOf(" ") + 1)];
}
/** The app comes in round it: the rail, the column, then the page, each from a little below. */
export function enter(): void {
  const app = document.querySelector(".scr.app");
  if (!app) return;
  const [duration, easing] = soft();
  // the logo's own row stays: only what stands beside it comes in
  const parts = [":scope>.rail,.sh>:not(.wmk)", ":scope>.col,:scope>.sft", ":scope>:is(.main,.th):not([data-parked])"];
  parts.forEach((sel, i) => {
    for (const part of app.querySelectorAll<HTMLElement>(sel)) {
      for (const el of part.querySelector(":scope>.sh") ? ([...part.children] as HTMLElement[]).filter((x) => !x.matches(".sh")) : [part]) {
        el.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 420, delay: 80 + i * 90, easing: "ease-out", fill: "backwards" });
        if (!el.closest(".sh")) el.animate([{ transform: `translateY(${14 + i * 8}px)` }, { transform: "none" }], { duration, delay: 80 + i * 90, easing, fill: "backwards" });
      }
    }
  });
}
