// A thread's files, one after another, while one is Expanded (waves/active #64956): the way to the one before and the one
// after, in the surface's bar and, while the next one is still opening, in the bar that stands in for it. Each file is a
// page and a surface of its own, so what a step carries over is the page's to hand on (`DeliverablePage.tsx`): the list
// it was walking, and the keyboard's place on the button pressed.

import { Show } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Ic } from "../ui";

export type StepDir = 1 | -1;

/** What the control pressed says of the step. */
export interface StepFrom {
  /** The keyboard was on it, so it is put back there on the file stepped to. */
  held: boolean;
  /** The room after the two buttons in their bar (px): kept while the next file opens, so they stay under the pointer. */
  end: number;
}

/** The files this one was delivered among, and where it is in them. */
export interface FileSiblings {
  at: number;
  total: number;
  /** A long thread's list is cut at its newest: a place counted in it would be wrong, so none is said. */
  counted: boolean;
  /** This file's name, as the list has it: said before the file itself is read. */
  name: string;
  /** Reached by a step from another of them: the way on stays drawn while this one opens. */
  stepped: boolean;
  /** The room after the buttons on the file this one was stepped to from (`StepFrom.end`). */
  end: number;
  onStep: (dir: StepDir, from: StepFrom) => void;
  /** The step this file was reached by, while the keyboard is still to be put back; `done` once it is. */
  heldStep: (done: boolean) => StepDir | null;
}

export const hasBefore = (s: FileSiblings | null | undefined): boolean => !!s && s.at > 0;
export const hasAfter = (s: FileSiblings | null | undefined): boolean => !!s && s.at < s.total - 1;
/** `5 of 14`; "" where the list is cut short, so no place in it is known. */
export const placeAmong = (s: FileSiblings | null | undefined): string => (s?.counted ? `${s.at + 1} of ${s.total}` : "");

/** The room between `el` and the end of the bar's slot it is in, whichever way the page reads. */
function roomAfter(el: Element | null): number {
  const slot = el?.closest(".dlv-bar-slot")?.getBoundingClientRect();
  if (!el || !slot) return 0;
  const box = el.getBoundingClientRect();
  return Math.max(0, getComputedStyle(el).direction === "rtl" ? box.left - slot.left : slot.right - box.right);
}

export function FileSteps(props: { siblings: FileSiblings; onStep: (dir: StepDir, from: StepFrom) => void; end?: number }): JSX.Element {
  const press = (dir: StepDir) => (e: MouseEvent) => {
    const b = e.currentTarget as HTMLElement;
    props.onStep(dir, { held: document.activeElement === b, end: roomAfter(b.closest(".dlv-sibs")) });
  };
  return (
    <span class="dlv-sibs" role="group" aria-label="Files in this thread" style={props.end === undefined ? undefined : { "margin-inline-end": `${props.end}px` }}>
      <button type="button" class="dlv-icon-btn" data-step="-1" aria-label="Previous file" title="Previous file" disabled={!hasBefore(props.siblings)} onClick={press(-1)}>
        <Ic i="i-upc" />
      </button>
      <Show when={placeAmong(props.siblings)}>
        <span class="dlv-sibs-n num">{placeAmong(props.siblings)}</span>
      </Show>
      <button type="button" class="dlv-icon-btn" data-step="1" aria-label="Next file" title="Next file" disabled={!hasAfter(props.siblings)} onClick={press(1)}>
        <Ic i="i-down" />
      </button>
    </span>
  );
}

/**
 * The keyboard put back in `bar` after a step: on the button that was pressed, on the other one at an end of the list, or
 * on More where the bar has no room for them. Never taken from anything the reader has moved to since.
 */
export function focusStep(bar: ParentNode | null | undefined, dir: StepDir): void {
  const on = document.activeElement;
  if (!bar || (on && on !== document.body)) return;
  const at = (sel: string) => bar.querySelector<HTMLButtonElement>(sel);
  const drawn = (b: HTMLButtonElement | null) => !!b && !b.disabled && b.getClientRects().length > 0;
  [at(`.dlv-sibs [data-step="${dir}"]`), at(`.dlv-sibs [data-step="${-dir}"]`), at('.dlv-bar-slot[data-slot=right] [aria-label="More"]')].find(drawn)?.focus({ preventScroll: true });
}
