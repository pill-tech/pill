// The helpers a turn started, in one card: a row each, named by the work it was given (its thread's title), then who
// does it (its role and model), its latest line and where it stands. A role says who, never what: three Workhorses at
// work read as three jobs, not three times the same name. More than one: a head counts them and says how they stand.
//
// The whole row opens the thread. Copy ID waits at its end for a pointer or the keyboard (a finger has it in the thread's
// own More), and Stop stands there only while the helper holds this turn, so no row carries a foot of its own.

import { For, Show, createMemo } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { useModel } from "../model";
import { openThread, phone, place } from "../route";
import { send, useRow, useRowsOf } from "../sync";
import { cap, now, ran, str } from "../ui";
import { CopyIdButton } from "../CopyId";
import { StaticAvatar } from "../board/RoleBotAvatar";
import { crafted } from "../craft/which";
import { palSeedOf } from "../board/pillPal/traits";
import { runsNow } from "../shell/grouping";
import { modelWords } from "./modelWords";
import { Inline } from "../md/inline";
import { OPEN_THREAD, helperMode } from "./blocks";
import type { HelperBlock } from "./crew";
import { ChildThreadList, Status, activityOf, cardStateOf, statusTitle, threadTimes } from "./SubagentCard";
import type { CardState, Folds } from "./SubagentCard";
import { isStopping, requestStop } from "./stopping";

const STATE_WORD: Record<CardState, string> = { running: "Running", queued: "Queued", stuck: "Stuck", failed: "Failed", done: "Done" };
/** What a crew's head says, what wants the reader first. */
const HEAD_ORDER: readonly CardState[] = ["failed", "stuck", "running", "queued", "done"];

/** A helper's state in a word, with how long it has run while it runs. `short` (a phone's row): the time alone, beside the orbit that says it runs. */
export function crewStateWords(state: CardState, from: number, clock: number, short = false): string {
  if (state !== "running" || !from) return STATE_WORD[state];
  return short ? ran(clock - from) : `Running ${ran(clock - from)}`;
}

/** How a crew stands, a token a state: "1 running", "2 done". Nothing while every one stands alike: each row says it. */
export function crewTally(states: readonly CardState[]): { state: CardState; words: string }[] {
  const tally = HEAD_ORDER.flatMap((s) => {
    const n = states.filter((x) => x === s).length;
    return n ? [{ state: s, words: `${n} ${STATE_WORD[s].toLowerCase()}` }] : [];
  });
  return tally.length > 1 ? tally : [];
}

function CrewRow(props: { block: HelperBlock; folds: Folds; parent: Row | null | undefined; waitingByAction: boolean; crew: ReadonlySet<string> }): JSX.Element {
  const m = useModel();
  const id = () => props.block.thread;
  const t = useRow("thread", id);
  const role = useRow("role", () => str(t()?.role) || null);
  const who = () => cap(str(role()?.name));
  const name = () => str(t()?.title).trim() || who() || "Helper";
  const model = () => modelWords(str(t()?.model), m.models());
  const palRole = () => str(role()?.name) || str(t()?.handle).replace(/-[0-9a-z]+$/, "") || "workhorse";
  const state = () => cardStateOf(t(), props.block.state);
  const times = () => threadTimes(state(), t(), props.block.at, props.block.end);
  const words = () => crewStateWords(state(), times().from, now());
  const line = () => activityOf(t(), name());
  // A thread made for another role is one the parent did not start as its helper (`parent.as`).
  const made = () => !!t() && str((t()!.parent as Row | null | undefined)?.as) !== "helper" && !!str(t()!.role) && str(t()!.role) !== str(props.parent?.role) && role()?.project_role !== "hive";
  const modeState = () => {
    const r = t();
    if (!r) return props.block.state;
    if ((r.quiet as Row | null | undefined)?.stuck_at) return "stuck";
    if (r.state === "queued") return "queued";
    return runsNow(r) ? "running" : "done";
  };
  const mode = () => helperMode(id(), modeState(), props.parent, props.waitingByAction);
  const stopping = () => isStopping(id(), state() === "running", str(t()?.turn) || null, null);
  // Never drawn under it: the way back up, and a helper with a row of its own in this card.
  const skip = createMemo(() => {
    const up = new Set([id(), ...props.crew]);
    for (const k of ["parent", "origin"]) {
      const link = t()?.[k] as { thread?: unknown } | null | undefined;
      if (typeof link?.thread === "string") up.add(link.thread);
    }
    return up as ReadonlySet<string>;
  });
  const title = () => statusTitle(state(), words(), times().from, times().to);
  return (
    <li class="crw-r" data-kind={made() ? "made" : "helper"} data-mode={mode() ?? undefined} data-mc-key={props.block.key} data-state={state()}>
      <div class="crw-f">
        <button
          type="button"
          class="crw-hit"
          aria-label={`${OPEN_THREAD}: ${name()}. ${[who(), model(), words()].filter(Boolean).join(", ")}`}
          title={title()}
          onClick={() => openThread(id(), t() ? str(t()!.project) || null : place().project)}
        />
        <span class="crw-p" aria-hidden="true">
          <StaticAvatar role={palRole()} handle={str(t()?.handle) || undefined} hue={t()?.hue === undefined || t()?.hue === null ? null : Number(t()!.hue)} harness={str(t()?.harness) || str(role()?.harness) || null} seed={palSeedOf(t(), palRole())} size={phone() ? 32 : 40} facing="right" />
        </span>
        <span class="crw-b">
          <span class="crw-w">
            <b class="crw-n">{name()}</b>
            <Show when={who() && who() !== name()}>
              <span class="crw-m">{who()}</span>
            </Show>
            <Show when={model()}>
              <span class="crw-m crw-mo">{model()}</span>
            </Show>
          </span>
          <Show when={line()}>
            <span class="crw-t">
              <Inline text={line()} />
            </span>
          </Show>
        </span>
        <span class="crw-e">
          <span class="crw-cp">
            <CopyIdButton id={id()} kind="thread" label={`Copy ID for ${name()}`} />
          </span>
          <Show when={mode() === "holds" && state() === "running" && !phone()}>
            <button type="button" class="btn crw-stop" aria-label={`Stop ${name()}`} disabled={stopping()} aria-busy={stopping() ? "true" : undefined} onClick={() => void requestStop(id(), str(t()?.turn) || null, send)}>
              {stopping() ? "Stopping" : "Stop"}
            </button>
          </Show>
          <Status class="crw-s" state={state()} words={crewStateWords(state(), times().from, now(), phone())} from={times().from} to={times().to} />
        </span>
      </div>
      <Show when={!phone()}>
        <ChildThreadList parent={id()} ancestors={skip()} label={`Started by ${name()}`} from={name()} class="crw-kids" folds={props.folds} scope={props.block.key} byWork />
      </Show>
    </li>
  );
}

export function CrewCard(props: { members: readonly HelperBlock[]; folds: Folds; parent: Row | null | undefined; waitingByAction: boolean }): JSX.Element {
  const ids = createMemo(() => props.members.map((b) => b.thread), { equals: (a, b) => a.length === b.length && a.every((x, i) => x === b[i]) });
  const crew = createMemo(() => new Set(ids()) as ReadonlySet<string>);
  const rows = useRowsOf("thread", ids);
  const tally = createMemo(() => {
    const by = new Map(rows().map((r) => [str(r.id), r] as const));
    return crewTally(props.members.map((b) => cardStateOf(by.get(b.thread), b.state)));
  });
  return (
    <section class="crw" aria-label={props.members.length > 1 ? "Helpers" : "Helper"} data-many={props.members.length > 1 ? "" : undefined} data-marks={crafted() ? "" : undefined}>
      <Show when={props.members.length > 1}>
        <p class="crw-h num">
          <b>Helpers</b>
          <span>{props.members.length}</span>
          <span class="crw-ty">
            <For each={tally()} keyed={(x) => x.state}>
              {(x) => <span data-state={x().state}>{x().words}</span>}
            </For>
          </span>
        </p>
      </Show>
      <ul class="crw-l">
        <For each={props.members} keyed={(b) => b.key}>
          {(b) => <CrewRow block={b()} folds={props.folds} parent={props.parent} waitingByAction={props.waitingByAction} crew={crew()} />}
        </For>
      </ul>
    </section>
  );
}
