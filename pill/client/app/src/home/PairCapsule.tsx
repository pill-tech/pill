// The sign-in page's capsule: the one the first sync draws (craft/LaunchLayer.tsx), met a screen earlier with its cap
// off. Open, this screen has no hub. As it pairs the cap comes down, and while a signed-in device decides it lies with
// this screen's name on it, a hair from shut. Decoration alone: every state it shows is said in words beside it, and
// where it cannot be drawn a flat one stands in its place. At rest it draws nothing (craft/stage.ts).

import { Show, createEffect, createSignal, onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import { canDraw, reprint, shrink, warm } from "../craft/engine";
import { Stage } from "../craft/stage";
import { Pose } from "./capPose";
import type { CapStage } from "./capPose";

/** With nothing drawn by then (ms), the flat one comes; it goes again if the drawing is only late, as on a slow phone. */
const FLAT_MS = 1_600;
/** In less room than this (px) there is none: the words and the keyboard need it more. */
const SMALLEST = 132;

/** One for the page: a pairing opens where the sign-in page left it, so its cap is never seen to start over. */
let pose: Pose | null = null;
/** The flat one was what there was: the next screen begins with it, not with a gap. */
let flat = false;

export function PairCapsule(props: { at: CapStage; name: string }): JSX.Element {
  let box: HTMLDivElement | undefined;
  let cv: HTMLCanvasElement | undefined;
  let stage: Stage | null = null;
  const [how, setHow] = createSignal<"" | "drawn" | "flat">(flat ? "flat" : "", { ownedWrite: true });
  const its = (pose ??= new Pose());
  onSettled(() => {
    let over = false;
    const plain = () => {
      flat = true;
      setHow("flat");
    };
    /** As large as its place: square, and past its sides, where there is only air. */
    const fit = () => {
      if (!cv || !box) return;
      const h = box.clientHeight;
      const s = h < SMALLEST ? 0 : Math.round(Math.min(h * 1.12, box.clientWidth * 1.3, 460));
      cv.style.width = cv.style.height = `${s}px`;
      box.toggleAttribute("data-none", !s);
      if (s) stage?.size(s, s);
    };
    const wait = setTimeout(() => !stage && plain(), FLAT_MS);
    const ro = new ResizeObserver(fit);
    if (box) ro.observe(box);
    fit();
    warm(() => {
      if (over || stage || !cv) return;
      if (!canDraw()) return plain();
      stage = new Stage(cv, 1, 1, its.play(props.name), { unsure: true, lost: plain });
      fit();
      // on this screen's first paint already, where the one before it had it drawn
      stage.now();
      flat = false;
      setHow("drawn");
      void document.fonts?.ready.then(() => (reprint(), stage?.wake()));
    });
    return () => {
      over = true;
      clearTimeout(wait);
      ro.disconnect();
      stage?.dispose();
      shrink();
    };
  });
  createEffect(
    () => props.at,
    (at) => {
      its.to(at);
      stage?.wake();
    },
  );
  return (
    <div class="gcp" ref={(el) => (box = el)} data-cap={props.at} data-how={how()} aria-hidden="true">
      <canvas ref={(el) => (cv = el)} />
      <Show when={how() === "flat"}>
        <span class="gcf">
          <i />
          <i>
            <b>{props.name}</b>
          </i>
        </span>
      </Show>
    </div>
  );
}
