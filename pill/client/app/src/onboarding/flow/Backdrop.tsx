// What the guide's take is drawn on: one canvas behind the words, from the first screen to the last. Where it cannot be
// drawn (no graphics, or too slow for it) the same capsules stand in the same places as flat ones, their words on them.

import { For, Show, createSignal, onCleanup, onSettled, untrack } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Stage, gauge } from "../../craft/stage";
import { cannotDraw, canDraw, reprint, warm } from "../../craft/engine";
import { LONG } from "./take";
import type { Body, Take } from "./take";

/** How long the drawing may take to be ready before the flat ones stand in. */
const WAIT_MS = 3000;
/** The most that measuring this device's drawing may hold the first of it up: the words are there meanwhile. One that
 *  looks too slow is waited for: it is flat, or drawn, by what is found. */
const GAUGE_MS = 300;

export function Backdrop(props: { take: Take; page: Accessor<HTMLElement | undefined>; room: Accessor<HTMLElement | undefined>; wide: Accessor<boolean> }): JSX.Element {
  let cv: HTMLCanvasElement | undefined;
  let stage: Stage | null = null;
  const take = props.take;
  const [how, setHow] = createSignal<"wait" | "drawn" | "flat">("wait", { ownedWrite: true });
  const [turn, setTurn] = createSignal(0, { ownedWrite: true });
  const lay = () => {
    const page = props.page();
    const room = props.room();
    if (!page || !room || !cv) return;
    const p = page.getBoundingClientRect();
    const r = room.getBoundingClientRect();
    if (!p.width || !p.height) return;
    const [w, h] = [page.clientWidth, page.clientHeight];
    const resized = cv.style.height !== "" && cv.style.height !== `${h}px`;
    cv.style.height = `${h}px`;
    take.lay({ w, h, room: { x: r.left - p.left, y: r.top - p.top + page.scrollTop, w: r.width, h: r.height }, wide: props.wide() });
    stage?.size(w, h);
    // in the frame it changes size in (a phone's keyboard coming up): never seen in its old shape
    if (resized) stage?.now();
  };
  onSettled(() => {
    const page = props.page();
    const room = props.room();
    if (!page || !room || !cv) return;
    let gone = false;
    let go: ReturnType<typeof setTimeout> | undefined;
    const lost = () => {
      stage?.dispose();
      stage = null;
      flat();
    };
    take.onWake = () => stage?.wake();
    take.onSet = () => queueMicrotask(() => !gone && setTurn((n) => n + 1));
    const flat = () => {
      if (gone || stage) return;
      take.still();
      setHow("flat");
    };
    const begin = () => {
      if (gone || stage || !cv) return;
      if (!canDraw()) return void flat();
      // the flat ones are there already (it took long to be ready): drawn where they stand, in the frame they go in
      const late = untrack(how) === "flat";
      if (late) take.drawn();
      setHow("drawn");
      lay();
      stage = new Stage(cv, page.clientWidth, page.clientHeight, take.play, { busy: true, climb: true, lost });
      if (late) stage.now();
      void document.fonts?.ready.then(() => (reprint(), stage?.wake()));
    };
    lay();
    warm(() => {
      if (gone) return;
      go = setTimeout(begin, GAUGE_MS);
      void gauge(() => !gone && !stage, () => clearTimeout(go)).then(() => (clearTimeout(go), begin()));
    });
    if (cannotDraw()) flat();
    const late = setTimeout(flat, WAIT_MS);
    const ro = new ResizeObserver(lay);
    ro.observe(page);
    ro.observe(room);
    const off = hand(room, take);
    return () => {
      gone = true;
      clearTimeout(late);
      clearTimeout(go);
      off();
      ro.disconnect();
      take.onWake = take.onSet = null;
      stage?.dispose();
    };
  });
  onCleanup(() => stage?.dispose());
  const bodies = () => (turn(), [...take.others, take.twin, take.pill]);
  // the place for the second one: there from when it can come until it has
  const seat = () => {
    turn();
    const p = take.seat();
    const thick = p.len / LONG;
    return { width: `${p.len}px`, height: `${thick}px`, transform: `translate(${p.x - p.len / 2}px,${p.y - thick / 2}px) rotate(${(-p.tilt * 180) / Math.PI}deg)` };
  };
  return (
    <>
      <i class="ofl-seat" aria-hidden="true" data-on={(turn(), take.vacant) ? "" : undefined} data-left={(turn(), take.act !== "join" && take.act !== "phone") ? "" : undefined} style={seat()} />
      <canvas ref={(el) => (cv = el)} class="ofl-cv" aria-hidden="true" data-u-pic="" data-on={how() === "drawn" ? "" : undefined} />
      <Show when={how() === "flat"}>
        <div class="ofl-flats" aria-hidden="true" data-contrast-skip="">
          <For each={bodies()}>{(b) => <Flat of={b} turn={turn} />}</For>
        </div>
      </Show>
    </>
  );
}

/** The hand on them: pressed, one turns; held, it rolls under the finger; the pointer near, it leans that way. Gives
 *  what takes it off again. */
function hand(room: HTMLElement, take: Take): () => void {
  const off = new AbortController();
  const { signal } = off;
  let last: { x: number; y: number; t: number; far: number } | null = null;
  const at = (e: PointerEvent) => {
    // not laid out (the page going, or hidden): nowhere on it
    const page = room.offsetParent;
    if (!page) return null;
    const p = page.getBoundingClientRect();
    return [e.clientX - p.left, e.clientY - p.top + page.scrollTop] as const;
  };
  room.addEventListener("pointerdown", (e) => {
    const p = at(e);
    if (!p || e.button !== 0 || !take.grab(...p)) return;
    room.setPointerCapture(e.pointerId);
    last = { x: e.clientX, y: e.clientY, t: e.timeStamp, far: 0 };
  }, { signal });
  room.addEventListener("pointermove", (e) => {
    if (!last) {
      const p = e.pointerType === "mouse" ? at(e) : null;
      if (!p) return;
      room.style.cursor = take.over(...p) ? "grab" : "";
      return take.lean(...p);
    }
    const [dx, dy] = [e.clientX - last.x, e.clientY - last.y];
    take.drag(dx, dy, (e.timeStamp - last.t) / 1000);
    last = { x: e.clientX, y: e.clientY, t: e.timeStamp, far: last.far + Math.hypot(dx, dy) };
  }, { signal });
  const end = (tap: boolean) => {
    if (!last) return;
    take.free(tap && last.far < 4);
    last = null;
  };
  room.addEventListener("pointerup", () => end(true), { signal });
  room.addEventListener("pointercancel", () => end(false), { signal });
  room.addEventListener("pointerleave", () => !last && take.lean(null), { signal });
  return () => off.abort();
}

/** One of them, flat: the logo's own drawing, in its two colours, where the drawn one would come to rest. */
function Flat(props: { of: Body; turn: Accessor<number> }): JSX.Element {
  const b = props.of;
  const at = () => {
    props.turn();
    const len = b.len.to;
    const thick = len / LONG;
    return {
      width: `${len}px`,
      height: `${thick}px`,
      // Its half, less where the words start (flow.css, `.ofl-flat>span`): a whole name is on it, never cut.
      "font-size": `${Math.min(thick * 0.27, (len * 0.32) / Math.max(4, b.says.length * 0.54))}px`,
      transform: `translate(${b.x.to - len / 2}px,${b.y.to - thick / 2}px) rotate(${(-b.tilt.to * 180) / Math.PI}deg)`,
      opacity: String(b.fade.to),
      "--ofl-cap": b.finish.id === "logo" ? "#ff4019" : b.finish.flat.cap,
      "--ofl-body": b.finish.id === "logo" ? "#f7f6f1" : b.finish.flat.body,
      "--ofl-ink": inkOf(b.finish.ink),
      "--ofl-gap": `${(b.gap.to * len) / LONG}px`,
    };
  };
  return (
    <div class="ofl-flat" style={at()}>
      <span>{(props.turn(), b.says)}</span>
      <i />
    </div>
  );
}
const inkOf = (v: readonly number[]): string => `rgb(${v.map((c) => Math.round(255 * (c <= 0.0031308 ? c * 12.92 : 1.055 * c ** (1 / 2.4) - 0.055))).join(" ")})`;
