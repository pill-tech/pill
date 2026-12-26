// Compare, drawn (NI-W2): what moved between two snapshots of one pull request, over the card itself. A board of tiles,
// one a field that moved (`prDeltas`, which Compare's stepper walks too), each the drawing its card uses twice: the
// earlier one faded, an arrow, the later one in full. What did not move is on the card under it. A reader hears both
// sides in words. Never raw JSON.

import { For, Match, Show, Switch, createMemo } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Ic } from "../../ui";
import { DiffFigure, Disc, Faces, Ribbon, Ring, StatePill, TONE_HUE, Tally, type Mark } from "./prParts";
import { addedToken, prDeltas, removedToken, shortSha, type PrDelta, type PullRequestSnapshotV1 } from "./prTypes";
import { checkTallies, mergeWords, peopleHues, peopleOn, prTone, sizeTallies, type PrTone } from "./prVisual";

type Side = "before" | "after";
interface Sides {
  before: PullRequestSnapshotV1;
  after: PullRequestSnapshotV1;
}

/** What stands between a small capsule's halves. */
const MARK: Readonly<Record<PrTone, Mark>> = { ready: "check", merged: "merge", blocked: "bar", waiting: "clock", closed: "x", open: "up", draft: "bar" };
const lines = (s: PullRequestSnapshotV1) => s.additions + s.deletions;

/** A small capsule: the card's own two halves without their words, apart, touching or sealed. */
function Halves(props: { s: PullRequestSnapshotV1 }): JSX.Element {
  const tone = () => prTone(props.s);
  return (
    <span class="fpr-mini" data-tone={tone()}>
      <i class="fpr-mini-f" />
      <Disc hue={TONE_HUE[tone()]} m={MARK[tone()]} size={24} />
      <i class="fpr-mini-t" />
    </span>
  );
}

/** One side of a field: its words for a reader, its drawing for the rest. */
function Drawn(props: Sides & { d: PrDelta; side: Side; hues: ReadonlyMap<string, number> }): JSX.Element {
  const s = () => props[props.side];
  /** Both sides' bars on one measure: the longer diff fills its side. */
  const longest = () => Math.max(1, lines(props.before), lines(props.after));
  /** What the Merge tile says of this side, drawn and read alike. */
  const merges = () => mergeWords(props.before, props.after, props.d)[props.side];
  return (
    <span class="fpr-side" data-side={props.side}>
      <span class="u-sr">{props.d.key === "mergeable" ? merges() : props.d[props.side].join(", ")}</span>
      <span class="fpr-side-g" aria-hidden="true">
        <Switch>
          <Match when={props.d.key === "state"}>
            <StatePill state={s().state} />
          </Match>
          <Match when={props.d.key === "head"}>
            <span class="fpr-commit" dir="ltr">
              {shortSha(s().head_sha) || "\u2014"}
            </span>
          </Match>
          <Match when={props.d.key === "diff"}>
            <span class="fpr-stack">
              <span class="fpr-sum">
                <DiffFigure s={s()} />
                {/* A file more or fewer is a move of its own: a rename or a picture changes no line. */}
                <For each={sizeTallies(s()).filter((t) => t.key === "files")}>{(t) => <Tally t={t} />}</For>
              </span>
              <Ribbon additions={s().additions} deletions={s().deletions} of={longest()} />
            </span>
          </Match>
          <Match when={props.d.key === "checks"}>
            <Ring checks={s().checks} size={72} />
          </Match>
          <Match when={props.d.key === "reviews"}>
            <Faces reviews={s().reviews} hues={props.hues} size={32} most={3} />
          </Match>
          <Match when={props.d.key === "mergeable"}>
            <span class="fpr-stack fpr-mid">
              <Halves s={s()} />
              <span class="fpr-gate" data-hue={TONE_HUE[prTone(s())]}>
                {merges()}
              </span>
            </span>
          </Match>
        </Switch>
      </span>
    </span>
  );
}

/** A field that moved: a tile, the earlier drawing, an arrow, the later one. */
function MoveTile(props: Sides & { d: PrDelta; hues: ReadonlyMap<string, number> }): JSX.Element {
  /** The lines it has grown by, each side alone; one that shrank says nothing here, its figures say it. */
  const grew = () => [addedToken(props.after.additions - props.before.additions), removedToken(props.after.deletions - props.before.deletions)].filter(Boolean);
  return (
    <li class="fpr-tile fpr-move" data-key={props.d.key}>
      <div class="fpr-tile-h">
        <span class="fpr-k">{props.d.label}</span>
        <Show when={props.d.key === "checks"}>
          <span class="fpr-size">
            <For each={checkTallies(props.after.checks)}>{(t) => <Tally t={t} />}</For>
          </span>
        </Show>
        <Show when={props.d.key === "diff" && grew().length}>
          <span class="fpr-size fpr-grew num" dir="ltr" title="Since the earlier revision">
            <For each={grew()}>{(t) => <span data-hue={t.startsWith("+") ? "go" : "stop"}>{t}</span>}</For>
          </span>
        </Show>
      </div>
      <div class="fpr-pair">
        <Drawn before={props.before} after={props.after} d={props.d} side="before" hues={props.hues} />
        <span class="fpr-then" aria-hidden="true">
          <Ic i="i-forward" class="u-ic" />
        </span>
        <Drawn before={props.before} after={props.after} d={props.d} side="after" hues={props.hues} />
      </div>
    </li>
  );
}

/** What moved, most telling first: whether it can merge, what holds it, then its size. */
const ORDER: readonly PrDelta["key"][] = ["state", "mergeable", "checks", "diff", "reviews", "head"];

export function PullRequestCompare(props: Sides): JSX.Element {
  const moved = createMemo(() => prDeltas(props.before, props.after).filter((d) => d.changed).sort((a, b) => ORDER.indexOf(a.key) - ORDER.indexOf(b.key)));
  const hues = createMemo(() => peopleHues([...peopleOn(props.after), ...peopleOn(props.before)]));
  return (
    <section class="fpr-delta" data-kind="pull-request" aria-label="What changed">
      <p class="fpr-revs num">
        <span class="fpr-2">{`Rev ${props.before.revision}`}</span>
        <Ic i="i-forward" class="u-ic s" />
        <span>{`Rev ${props.after.revision}`}</span>
      </p>
      <ul class="fpr-moves">
        <For each={moved()}>{(d) => <MoveTile before={props.before} after={props.after} d={d} hues={hues()} />}</For>
      </ul>
    </section>
  );
}
