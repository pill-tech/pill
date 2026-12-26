// A count stepped or typed in place: how many of a role's threads run at once (ui-sdk number-input). Shared by the Roles
// page (each role's card) and New project, as a part that keeps no state of its own: it shows `value` and tells
// `onChange`, and its caller decides when to save. − and + beside a short number, then "at once"; empty reads
// "No limit", which is its floor: − is off there, and + from it gives 1. A step or a typed number is a whole number from
// 1 to 999; a number typed under one is no limit again. A value set above 999 elsewhere (the CLI, an agent) is shown as
// it is, with + off, until it is stepped or typed. Drawn by `design/stepper.css` (`.nst`). A caller that saves each
// change to the hub (the Roles page) tells only settled values (`tell="commit"`): a held step sends its last number,
// not every one between.

import { createEffect, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { NumberInput, NumberInputControl, NumberInputDecrement, NumberInputGroup, NumberInputIncrement } from "@ui-sdk/solid/number-input";
import { Ic } from "../ui";
import { keyStepsUp, stepUpFromNoLimit } from "../roles/capacity";
import { AtOnceEcho, StepPress } from "../settings/atOnce";

/** The most a role may run at once. */
export const AT_ONCE_MOST = 999;

/** A count as ui-sdk's number input writes it in its box: the page's locale, grouped ("1,500" in English). The
 *  13px figure a finger reads at rest over the box (`.nst-v`) is drawn with it, so it never differs from what the box
 *  shows once focused or under a mouse. */
const countFormat = new Intl.NumberFormat();
export const countText = (n: number): string => countFormat.format(n);

/** A number as it stands: none, or under one, is no limit; else a whole number, however large. */
const asSet = (v: number | null | undefined): number | null => (v == null || !Number.isFinite(v) || v < 1 ? null : Math.round(v));

/** A number as a limit: none, or under one, is no limit; else a whole number no more than the most. */
export const atOnceLimit = (v: number | null | undefined): number | null => {
  const n = asSet(v);
  return n === null ? null : Math.min(AT_ONCE_MOST, n);
};

export interface AtOnceStepperProps {
  /** The limit shown: null is no limit. */
  value: number | null;
  /** Each settled change: a step, or a typed number once the field is left. A caller that saves it elsewhere may
   *  answer whether it was taken: `false`, a refusal, shows its value again. */
  onChange: (next: number | null) => unknown;
  /** The role's name as it is read: "Hive", "Workhorse". */
  label: string;
  /** What a step up from no limit starts from: the role's threads running now (none for a role not made yet). */
  used?: number;
  disabled?: boolean;
  /** When a step is told: at once (`step`, the default: a form's own state), or once the press or key is let go
   *  (`commit`: a hub save, one per settled value). A step up from no limit is told at once either way, and so is a
   *  step whose press ends in the same event (a finger or pen tap, on `pointerup`; a click with no pointer, from a key
   *  or a screen reader): its release commits before the step has landed, so it would tell nothing. */
  tell?: "step" | "commit";
  /** The least it may be (1): no "No limit", where a limit can't be left unset (a proposed workhorse, whose limit
   *  left out reads back as its usual). − is off there, and a number typed under it, or cleared, is that number. */
  floor?: 1;
  class?: string;
}

export function AtOnceStepper(props: AtOnceStepperProps): JSX.Element {
  /** A limit as this stepper keeps it: never under its floor, where it has one. */
  const kept = (v: number | null): number | null => (props.floor && (v === null || v < props.floor) ? props.floor : v);
  // What the field shows while it is stepped or typed in; the caller's value again whenever that changes. A value set
  // above the most elsewhere is shown as it is, not cut to 999 beside "N of 1500 active".
  const [shown, setShown] = createSignal<number | null>(asSet(props.value), { ownedWrite: true });
  // What the empty box says, and what a finger reads over it at rest (the number as the box writes it, or that).
  const empty = () => (props.floor ? String(props.floor) : "No limit");
  const atRest = () => {
    const n = shown();
    return n === null ? empty() : countText(n);
  };
  // A step told in this event: ui-sdk's commit in that same event reads the field from before the step (a number typed
  // and not yet left, or the step's own start), so it is not told. Set whether or not the step itself was a change, and
  // kept for that event alone.
  let stepped = false;
  // The press whose steps are landing (`settings/atOnce.ts`, `StepPress`): a tap heard late is its first step alone, a
  // swipe or a slide off the button heard late none.
  const press = new StepPress(({ value }) => {
    setShown(value);
    tell(value);
  });
  // The values told whose change has not come back as the caller's value yet, and the caller's value as last taken in
  // (`settings/atOnce.ts`, `AtOnceEcho`): a told value coming back is no news to the field, any other is shown.
  const echo = new AtOnceEcho(
    () => asSet(props.value),
    (v) => {
      press.dropped();
      setShown(v);
    },
  );
  createEffect(
    () => asSet(props.value),
    (v) => echo.heard(v),
  );
  const tell = (next: number | null) => echo.tell(next, (n) => props.onChange(n));
  const tellStep = (n: number | null) => {
    stepped = true;
    queueMicrotask(() => (stepped = false));
    tell(n);
  };
  const change = (next: number | null, d: { reason: string; event?: Event; cancel: () => void }) => {
    const pressed = d.reason === "increment-press" || d.reason === "decrement-press";
    // ui-sdk steps an empty field from 0: from no limit, + or an up key steps to what runs now plus one instead, told at
    // once. Nothing steps down from it: − is off there, and down keys and End stay.
    if (shown() === null && (pressed || d.reason === "step-key")) {
      d.cancel();
      const up = pressed ? d.reason === "increment-press" : keyStepsUp((d.event as KeyboardEvent | undefined)?.key);
      if (!up) return;
      const n = stepUpFromNoLimit(props.used ?? 0);
      if (pressed) press.stepped(d.event, kept(null), n, true);
      setShown(n);
      return tellStep(n);
    }
    const n = kept(atOnceLimit(next));
    if (pressed) press.stepped(d.event, kept(shown()), n);
    setShown(n);
    // A step is a choice made: told at once, unless the caller waits for its release. A press that ends in this same
    // event (a tap's `pointerup`, a click with no pointer) is its own release: ui-sdk commits it in this handler, while
    // the field still reads the value from before this step (Solid applies `setShown` at its next flush): no change, or
    // a number typed and not yet left. The step is told here and that commit not at all (`stepped`), so a tap after
    // typing 7 sends 8 alone, never 8 then 7. Typing waits for the field to be left (the commit).
    const settled = pressed && (d.event?.type === "pointerup" || d.event?.type === "click");
    if ((pressed || d.reason === "step-key") && (props.tell !== "commit" || settled)) tellStep(n);
  };
  return (
    <NumberInput
      class={["nst", props.class ?? ""].filter(Boolean).join(" ")}
      value={shown()}
      min={0}
      max={AT_ONCE_MOST}
      disabled={props.disabled}
      onValueChange={change}
      onValueCommit={(v: number | null, d: { event?: Event }) => {
        if (stepped) return;
        const late = press.ended(d.event);
        const n = late ? late.value : kept(atOnceLimit(v));
        // Cleared or typed under the floor, or a tap or a swipe stepped on: the field shows what is told.
        if (n !== atOnceLimit(v)) setShown(n);
        tell(n);
      }}
    >
      <NumberInputGroup class="nst-g">
        <NumberInputDecrement class="nst-b" onPointerDown={(e: PointerEvent) => press.pressed(e)} disabled={props.disabled || shown() === null || (!!props.floor && (shown() ?? 0) <= props.floor)} aria-label={`Fewer ${props.label} threads at once`}>
          <Ic i="i-minus" class="ic s" />
        </NumberInputDecrement>
        <NumberInputControl class="num" aria-label={`${props.label}: threads at once`} placeholder={empty()} />
        {/* Under a finger, at rest, what it holds is drawn here, centred between the buttons. */}
        <span class="nst-v" aria-hidden="true" data-empty={shown() === null ? "" : undefined}>
          {atRest()}
        </span>
        <NumberInputIncrement class="nst-b" onPointerDown={(e: PointerEvent) => press.pressed(e)} disabled={props.disabled || (shown() ?? 0) >= AT_ONCE_MOST} aria-label={`More ${props.label} threads at once`}>
          <Ic i="i-plus" class="ic s" />
        </NumberInputIncrement>
      </NumberInputGroup>
      <span class="q" aria-hidden="true">
        at once
      </span>
    </NumberInput>
  );
}
