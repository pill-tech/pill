// Where the reader is in a long discussion, on one line over the top of its messages: the question being answered, once
// its own bubble has gone above the top (the bubble, docked: the same side, one line). A press goes back to it. In flow
// it takes no room, so nothing moves as it comes and goes.
//
// It lies over the messages and is no part of their scroller (a grid: a sticky row of one never leaves its own cell), so
// it must never stop a scroll that begins on it. Where a finger is the main pointer it lets the touch through (discussions.css),
// so a swipe is the messages' own, and the tap that lands on them where it stands is taken here. A mouse's wheel over it
// is handed on.

import { Show, createEffect } from "solid-js";
import type { JSX } from "@solidjs/web";

/** How far past the line a finger's tap still counts (px): 44 tall in all, as its `::after` reaches. */
const REACH = 4;
/** How far a press may move and still be a tap (px): more is a drag, a mouse's selection of the words under it. */
const SLOP = 10;
/** What a wheel's step is worth where it counts lines, not pixels. */
const LINE = 16;

export function ReadingDock(props: { question: string | null; gutter: number; scroller: () => HTMLElement | undefined; onQuestion: () => void }): JSX.Element {
  let pill: HTMLButtonElement | undefined;
  createEffect(
    () => !!props.question,
    (docked) => {
      const el = docked ? props.scroller() : undefined;
      if (!el) return;
      let from: { x: number; y: number } | null = null;
      const press = (e: PointerEvent) => void (from = { x: e.clientX, y: e.clientY });
      const tap = (e: MouseEvent) => {
        const at = from;
        from = null;
        // A press of the keyboard or a screen reader has no place on the screen.
        if (!pill || e.detail === 0) return;
        // Words selected up to where it stands: the click that ends the drag is none of its own.
        if (!at || Math.hypot(e.clientX - at.x, e.clientY - at.y) > SLOP) return;
        const r = pill.getBoundingClientRect();
        if (e.clientX < r.left || e.clientX > r.right || e.clientY < r.top - REACH || e.clientY > r.bottom + REACH) return;
        e.preventDefault();
        e.stopPropagation();
        props.onQuestion();
      };
      el.addEventListener("pointerdown", press, true);
      el.addEventListener("click", tap, true);
      return () => {
        el.removeEventListener("pointerdown", press, true);
        el.removeEventListener("click", tap, true);
      };
    },
  );
  const wheel = (e: WheelEvent) => {
    const el = props.scroller();
    if (!el || e.ctrlKey || !e.deltaY) return;
    // Told to the messages as the reader's own, as one over them is (follow.ts), then scrolled as it would have.
    el.dispatchEvent(new WheelEvent("wheel", { deltaX: e.deltaX, deltaY: e.deltaY, deltaMode: e.deltaMode, bubbles: true }));
    el.scrollTop += e.deltaMode === 1 ? e.deltaY * LINE : e.deltaMode === 2 ? e.deltaY * el.clientHeight : e.deltaY;
  };
  return (
    <div class="rdk" data-on={props.question ? "" : undefined} style={{ "--rdk-e": `${props.gutter}px` }}>
      <div class="rdk-in">
        <Show when={props.question}>
          {(q) => (
            <button type="button" ref={(el) => (pill = el)} class="rdk-q" aria-label={`Answering: ${q().replace(/[.?!…]+$/, "")}. Go to the question`} title={q()} onWheel={wheel} onClick={() => props.onQuestion()}>
              <span class="rdk-t">{q()}</span>
            </button>
          )}
        </Show>
      </div>
    </div>
  );
}
