// The parts a pull request's card and its Compare are drawn from (NI-W2): its state's glyph, a disc that says one thing, a
// person as two letters with their verdict on the edge, a count beside its glyph, a diff's figures and its bar, the ring
// of checks. Every hue is a role of pr-card.css (`--fpr-go`, `--fpr-stop`, `--fpr-run`, `--fpr-done`, or the second ink at
// rest), and never the only thing that says a state: a glyph, a place or a word says it too. What Git and a forge write (a
// branch, a commit, `+344`) reads left to right wherever it stands (`dir="ltr"`).

import { For, Match, Show, Switch, createMemo, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Ic } from "../../ui";
import { addedToken, checkStateLabel, figure, filesToken, prStateLabel, removedToken, verdictLabel, type PrCheckSnapshot, type PrCheckState, type PrReviewSnapshot, type PrState, type PrVerdict, type PullRequestSnapshotV1 } from "./prTypes";
import { checkScore, checkTrack, diffShares, initials, type PrTally, type PrTone } from "./prVisual";

/** A role of the drawing: passed or added, failed or removed, running, merged, or at rest. */
export type Hue = "go" | "stop" | "run" | "done" | "rest";

export const TONE_HUE: Readonly<Record<PrTone, Hue>> = { ready: "go", open: "go", waiting: "run", blocked: "stop", draft: "rest", merged: "done", closed: "stop" };
const STATE_HUE: Readonly<Record<PrState, Hue>> = { open: "go", draft: "rest", merged: "done", closed: "stop" };
export const CHECK_HUE: Readonly<Record<PrCheckState, Hue>> = { passed: "go", failed: "stop", running: "run", queued: "rest", cancelled: "rest", skipped: "rest" };
export const VERDICT_HUE: Readonly<Record<PrVerdict, Hue>> = { approved: "go", changes_requested: "stop", commented: "rest" };

/** Marks on a 24 grid, each one path so that a line of any weight draws it. */
const MARKS = {
  check: "m6 12.500 4 4 8-9",
  x: "m7.500 7.500 9 9M16.500 7.500l-9 9",
  bar: "M7 12h10",
  clock: "M12 4.500a7.500 7.500 0 1 0 0 15 7.500 7.500 0 0 0 0-15ZM12 8v4.250l2.750 1.500",
  hands: "M12 6v6.500l4 2.500",
  run: "M12 5.500a6.500 6.500 0 1 1-6.500 6.500",
  skip: "m7 7 5 5-5 5M16 7v10",
  words: "M7 9.500h10M7 14h6",
  up: "M12 17V7M7.500 11.500 12 7l4.500 4.500",
  merge: "M8 5.750a2 2 0 1 0 0 4 2 2 0 0 0 0-4ZM16 13.500a2 2 0 1 0 0 4 2 2 0 0 0 0-4ZM8 9.750v8.500M8 9.750c.250 3.500 2.500 5.750 6 5.750",
} as const;
export type Mark = keyof typeof MARKS;

export const CHECK_MARK: Readonly<Record<PrCheckState, Mark>> = { passed: "check", failed: "x", running: "run", queued: "clock", cancelled: "bar", skipped: "skip" };
const VERDICT_MARK: Readonly<Record<PrVerdict, Mark>> = { approved: "check", changes_requested: "x", commented: "words" };

/** One mark in the text's colour. */
function MarkIc(props: { m: Mark; size: number; weight: number }): JSX.Element {
  return (
    <svg class="fpr-mk" data-m={props.m} viewBox="0 0 24 24" width={props.size} height={props.size} stroke-width={props.weight} aria-hidden="true">
      <path d={MARKS[props.m]} />
    </svg>
  );
}

/** A disc in a role's hue with its mark cut out of it: what a gate, a verdict or a check says. */
export function Disc(props: { hue: Hue; m: Mark; size?: number; class?: string }): JSX.Element {
  return (
    <svg class={["fpr-disc", props.class ?? ""]} data-hue={props.hue} viewBox="0 0 24 24" width={props.size ?? 20} height={props.size ?? 20} aria-hidden="true">
      <path class="fpr-disc-g" d="M12 0a12 12 0 1 0 0 24 12 12 0 0 0 0-24Z" />
      <path class="fpr-disc-m" data-m={props.m} d={MARKS[props.m]} />
    </svg>
  );
}

/** A pull request's state as Git draws it: a branch that comes to its base, one that joined it, one not asking yet, one shut. */
export function StateGlyph(props: { state: PrState; size?: number; weight?: number }): JSX.Element {
  return (
    <svg class="fpr-glyph" data-state={props.state} viewBox="0 0 24 24" width={props.size ?? 16} height={props.size ?? 16} stroke-width={props.weight ?? 2} aria-hidden="true">
      <circle cx="6" cy="6" r="3" />
      <Switch>
        <Match when={props.state === "open"}>
          <path d="M6 9v12M13 6h3a2 2 0 0 1 2 2v7M15.500 3.500 13 6l2.500 2.500" />
          <circle cx="18" cy="18" r="3" />
        </Match>
        <Match when={props.state === "draft"}>
          <path d="M6 9v12M18 6V5M18 11v-1" />
          <circle cx="18" cy="18" r="3" />
        </Match>
        <Match when={props.state === "merged"}>
          <path d="M6 21V9a9 9 0 0 0 9 9" />
          <circle cx="18" cy="18" r="3" />
        </Match>
        <Match when={props.state === "closed"}>
          <path d="M6 9v12M21 3l-6 6M21 9l-6-6M18 11.500V15" />
          <circle cx="18" cy="18" r="3" />
        </Match>
      </Switch>
    </svg>
  );
}

/** Its state's glyph and word on the state's own tint. */
export function StatePill(props: { state: PrState }): JSX.Element {
  return (
    <span class="fpr-badge" data-hue={STATE_HUE[props.state]} data-state={props.state}>
      <StateGlyph state={props.state} size={14} weight={2.25} />
      {prStateLabel(props.state)}
    </span>
  );
}

/** A person: their two letters on their own hue; with a verdict, its disc on their edge. Its size its own, or that of the faces it is among. */
export function Face(props: { name: string; hue: number | undefined; verdict?: PrVerdict; size?: number }): JSX.Element {
  return (
    <span class="fpr-face" style={{ "--fpr-p": `var(--u${props.hue ?? 6})`, ...(props.size ? { "--s": `${props.size}px` } : {}) }} title={props.verdict ? `${props.name}: ${verdictLabel(props.verdict)}` : props.name} data-verdict={props.verdict}>
      <span class="fpr-face-l" aria-hidden="true">
        {initials(props.name)}
      </span>
      <Show when={props.verdict}>{(v) => <Disc class="fpr-face-v" hue={VERDICT_HUE[v()]} m={VERDICT_MARK[v()]} />}</Show>
    </span>
  );
}

/**
 * Its reviewers, each over the one before; past `most`, how many more. None yet: an empty seat. Each `size` across, or
 * (`fit`, in a container) as large as all of them have room for.
 */
export function Faces(props: { reviews: readonly PrReviewSnapshot[]; hues: ReadonlyMap<string, number>; size: number; most: number; fit?: boolean }): JSX.Element {
  const shown = () => (props.reviews.length > props.most ? props.reviews.slice(0, props.most - 1) : props.reviews);
  const more = () => props.reviews.length - shown().length;
  /** Four pixels each for the ground they are cut out of, and what a verdict's disc reaches past the last one. */
  const size = () => (props.fit ? `min(${props.size}px, calc((100cqi - 4px) / ${Math.max(1, shown().length + (more() > 0 ? 1 : 0))} - 4px))` : `${props.size}px`);
  return (
    <span class="fpr-faces" style={{ "--s": size() }}>
      <For each={shown()}>{(r) => <Face name={r.author} hue={props.hues.get(r.author)} verdict={r.verdict} />}</For>
      <Show when={more() > 0}>
        <span class="fpr-face fpr-face-more num" dir="ltr">
          {`+${more()}`}
        </span>
      </Show>
      <Show when={!props.reviews.length}>
        <span class="fpr-seat" aria-hidden="true">
          <svg viewBox="0 0 28 28" width={props.size} height={props.size}>
            <circle cx="14" cy="14" r="12.500" />
            <path d="M14 8.500a2.750 2.750 0 1 0 0 5.500 2.750 2.750 0 0 0 0-5.500ZM8.750 19.500c.600-2.500 2.700-3.500 5.250-3.500s4.650 1 5.250 3.500" />
          </svg>
        </span>
      </Show>
    </span>
  );
}

const TALLY_HUE: Readonly<Record<PrTally["key"], Hue>> = { ...CHECK_HUE, ...VERDICT_HUE, files: "rest", commits: "rest" };

/** A count beside its glyph; its words for a reader and a pointer. */
export function Tally(props: { t: PrTally }): JSX.Element {
  const key = () => props.t.key;
  return (
    <span class="fpr-tally" data-hue={TALLY_HUE[key()]} title={props.t.words}>
      <Switch fallback={<MarkIc m={(CHECK_MARK as Record<string, Mark>)[key()] ?? (VERDICT_MARK as Record<string, Mark>)[key()] ?? "bar"} size={14} weight={2.5} />}>
        <Match when={key() === "files"}>
          <Ic i="i-doc" class="u-ic s" />
        </Match>
        <Match when={key() === "commits"}>
          <Ic i="i-commit" class="u-ic s" />
        </Match>
      </Switch>
      <span class="num" aria-hidden="true">
        {figure(props.t.n)}
      </span>
      <span class="u-sr">{props.t.words}</span>
    </span>
  );
}

/** The figures of a diff, a side with no line left out; what it says where it has none. */
export function DiffFigure(props: { s: PullRequestSnapshotV1 }): JSX.Element {
  return (
    <span class="fpr-diff num" dir="ltr">
      <Show when={addedToken(props.s.additions)}>
        <span data-hue="go">{addedToken(props.s.additions)}</span>
      </Show>
      <Show when={removedToken(props.s.deletions)}>
        <span data-hue="stop">{removedToken(props.s.deletions)}</span>
      </Show>
      <Show when={!props.s.additions && !props.s.deletions}>
        <span class="fpr-2">{filesToken(props.s)}</span>
      </Show>
    </span>
  );
}

/** So many of so many: the first in the text's ink, the rest quiet. */
export function Score(props: { n: number; of: number; noun: string }): JSX.Element {
  return (
    <span class="fpr-score num">
      <span dir="ltr">
        {props.n}
        <span class="fpr-2">{`/${props.of}`}</span>
      </span>
      <span class="fpr-noun">{props.noun}</span>
    </span>
  );
}

/** A diff in proportion: what it adds, then what it removes, drawn against the longer of Compare's two sides (`of`). */
export function Ribbon(props: { additions: number; deletions: number; of: number }): JSX.Element {
  const shares = () => diffShares(props.additions, props.deletions);
  const all = () => props.additions + props.deletions;
  return (
    <span class="fpr-ribbon" style={{ "--fpr-len": String(all() / props.of) }}>
      <Show when={all() > 0} fallback={<span class="fpr-rib" data-hue="rest" style={{ "flex-grow": "1" }} />}>
        <Show when={shares().add > 0}>
          <span class="fpr-rib" data-hue="go" style={{ "flex-grow": String(shares().add) }} />
        </Show>
        <Show when={shares().del > 0}>
          <span class="fpr-rib" data-hue="stop" style={{ "flex-grow": String(shares().del) }} />
        </Show>
      </Show>
    </span>
  );
}

/** The checks as a ring, an arc each from the top round (one alone the whole circle: an arc that ends where it starts draws nothing), and how many passed in its middle. */
export function Ring(props: { checks: readonly PrCheckSnapshot[]; size?: number }): JSX.Element {
  const R = 33;
  const W = 10;
  const all = createMemo(() => checkTrack(props.checks));
  const score = () => checkScore(props.checks);
  /** Rounded ends where an arc is long enough to hold them; else plain ones and a hairline between. */
  const round = () => all().length <= 12;
  const arc = (i: number) => {
    const n = all().length;
    const step = (2 * Math.PI) / n;
    const gap = (round() ? W + 3.5 : 1.75) / R;
    const from = i * step + gap / 2 - Math.PI / 2;
    const to = (i + 1) * step - gap / 2 - Math.PI / 2;
    const at = (a: number) => `${(40 + R * Math.cos(a)).toFixed(2)} ${(40 + R * Math.sin(a)).toFixed(2)}`;
    return `M${at(from)}A${R} ${R} 0 ${to - from > Math.PI ? 1 : 0} 1 ${at(to)}`;
  };
  return (
    <span class="fpr-ring" style={{ "--s": `${props.size ?? 84}px` }} aria-hidden="true">
      <svg viewBox="0 0 80 80" data-round={round() ? "true" : undefined}>
        <Show when={all().length} fallback={<circle class="fpr-arc" data-hue="rest" cx="40" cy="40" r={R} />}>
          <For each={all()}>
            {(c, i) => (
              <Show
                when={all().length > 1}
                fallback={
                  <circle class="fpr-arc" data-hue={CHECK_HUE[c.state]} data-state={c.state} cx="40" cy="40" r={R}>
                    <title>{`${c.name}: ${checkStateLabel(c.state)}`}</title>
                  </circle>
                }
              >
                <path class="fpr-arc" data-hue={CHECK_HUE[c.state]} data-state={c.state} d={arc(i())}>
                  <title>{`${c.name}: ${checkStateLabel(c.state)}`}</title>
                </path>
              </Show>
            )}
          </For>
        </Show>
      </svg>
      <span class="fpr-ring-n num" dir="ltr">
        <Show when={score().of} fallback={"\u2014"}>
          {score().passed}
          <span class="fpr-2">{`/${score().of}`}</span>
        </Show>
      </span>
    </span>
  );
}

/** The room an element is drawn in, kept as it changes: none until it is on the page. */
export function useRoom(): [room: () => { w: number; h: number }, ref: (el: HTMLElement) => void] {
  const [room, setRoom] = createSignal({ w: 0, h: 0 }, { ownedWrite: true });
  const sizes =
    typeof ResizeObserver === "undefined"
      ? null
      : new ResizeObserver((all) => {
          const r = all[all.length - 1]!.contentRect;
          setRoom({ w: Math.round(r.width), h: Math.round(r.height) });
        });
  onCleanup(() => sizes?.disconnect());
  return [room, (el) => sizes?.observe(el)];
}
