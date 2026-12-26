// The small pieces every screen of the setup guide shares: icons, the lanes mark, the pane a step stands in, and the
// way the guide moves between its screens.

import { For, Show, createSignal, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { SegmentedControl, SegmentedControlItem } from "@ui-sdk/solid/segmented-control";
import { Ic } from "../ui";
import { go, place } from "../route";
import type { OnboardingStep } from "./data";

/**
 * The guide's one narrow width, as its stylesheet draws it (`@media (max-width:699px)`): the steps fold into lanes and
 * a Menu, the actions stand at the foot, the miniature becomes a phone. The app's own phone width (600) is not used, so
 * no width between draws half of each.
 */
const NARROW = typeof matchMedia === "function" ? matchMedia("(max-width: 699px)") : null;
const [narrow, setNarrow] = createSignal(!!NARROW?.matches, { ownedWrite: true });
NARROW?.addEventListener("change", (e) => setNarrow(e.matches));
export { narrow };

/** An icon from the app's sprite, at the guide's sizes (`s`: 14px). */
export function I(props: { i: string; s?: boolean }): JSX.Element {
  return <Ic i={props.i} class={props.s ? "onb-ic s" : "onb-ic"} />;
}

/** The lanes mark: one short bar per part. `d` done, `c` current, `` still to come. */
export function Lanes(props: { states: string[]; label: string }): JSX.Element {
  return (
    <div class="onb-lanes" role="img" aria-label={props.label}>
      <For each={props.states}>{(s) => <i class={s || undefined} />}</For>
    </div>
  );
}
/** Lane states for part `n` (from 1) of `count`. */
export const upTo = (n: number, count = 5): string[] => Array.from({ length: count }, (_, i) => (i + 1 < n ? "d" : i + 1 === n ? "c" : ""));

/** The address of a screen of the guide, as an `href`. */
export function hrefOf(step: OnboardingStep, beat?: number): string {
  const project = place().project;
  const head = project ? `#/p/${encodeURIComponent(project)}/` : "#/";
  if (step === "welcome") return `${head}onboarding`;
  if (step === "how") return `${head}onboarding/how/${beat ?? 1}`;
  return `${head}onboarding/${step}`;
}

/** Opens a screen of the guide (and the guide itself when it is closed), in the project shown. */
export function openOnboarding(step: OnboardingStep = "welcome", beat?: number, opts?: { replace?: boolean }): void {
  go({ project: place().project, screen: { kind: "onboarding", step, ...(step === "how" ? { beat: beat ?? 1 } : {}) } }, opts);
}

/** A link to a screen of the guide: a real address, moved to in place. */
export function Go(props: { step: OnboardingStep; beat?: number; class?: string; current?: boolean; label?: string; children: JSX.Element }): JSX.Element {
  return (
    <a
      class={props.class}
      href={hrefOf(props.step, props.beat)}
      aria-current={props.current ? "step" : undefined}
      aria-label={props.label}
      onClick={(e) => {
        if (e.metaKey || e.ctrlKey || e.shiftKey || e.altKey || e.button !== 0) return;
        e.preventDefault();
        openOnboarding(props.step, props.beat);
      }}
    >
      {props.children}
    </a>
  );
}

/** A segmented choice, one radio group: arrow keys move through it. */
export function Seg(props: { label: string; value: string; options: ReadonlyArray<readonly [string, string]>; onPick: (v: string) => void; class?: string; disabled?: boolean }): JSX.Element {
  return (
    <SegmentedControl class={props.class ?? "onb-seg"} aria-label={props.label} value={props.value} readOnly={props.disabled} onValueChange={(v: string | null) => v && v !== props.value && props.onPick(v)}>
      <For each={props.options}>{(o) => <SegmentedControlItem value={o[0]}>{o[1]}</SegmentedControlItem>}</For>
    </SegmentedControl>
  );
}

/**
 * The pane a step stands in: what sits above the heading (`band`), the heading and its lede, what there is to do, the
 * step's actions and one quiet line under them (`after`). The heading is the guide's one `h1`, focused on each move.
 */
export function Pane(props: { h: string; lede: string; /** Over the heading: what the last step has just finished. */ seal?: () => JSX.Element; band?: JSX.Element; acts: JSX.Element; after?: JSX.Element; children?: JSX.Element; label?: string }): JSX.Element {
  return (
    <section class="onb-pane" aria-labelledby="onb-h">
      <div class="onb-band">{props.band}</div>
      <div class="onb-body">
        <Show when={props.seal}>{(seal) => <div class="onb-seal">{untrack(seal)()}</div>}</Show>
        <h1 class="onb-h" id="onb-h" tabindex="-1">
          {props.h}
        </h1>
        <p class="onb-lede">{props.lede}</p>
        {props.children}
      </div>
      <div class="onb-acts">{props.acts}</div>
      <Show when={props.after}>
        <div class="onb-after">{props.after}</div>
      </Show>
    </section>
  );
}

/** A label that sits above what it names and starts on the same edge. */
export const Lab = (props: { id?: string; children: JSX.Element }) => (
  <span class="onb-lab" id={props.id}>
    {props.children}
  </span>
);
