// The work cards for the agents a thread started, as thread/v11.html draws them: the `.hb` card, and under it the
// agents that one started in turn as a nested `ul.hb-n`, to any depth. Two kinds: a Pill helper or role thread (the
// threads it started are read from the record, `parent.thread` and `origin.thread`), and a harness's own subagent
// (the ones it started are on its call, `SubagentRun.children`). A thread's Outcome task draws the same nested list
// under the thread working on it.

import { For, Show, createEffect, createMemo, createSignal, untrack } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { useModel } from "../model";
import { openThread, place } from "../route";
import { STARTED_BY_MOST, hydrator, link, send, threadsStartedBy, useRow, useRowsLoaded, workingSetActive } from "../sync";
import { directChildrenMissing } from "../paging";
import { indexThread } from "./lineage";
import type { IndexThread } from "./lineage";
import { Ic, Pg, ago, cap, isoTime, markOf, now, ran, spanTitle, str } from "../ui";
import { CopyIdButton } from "../CopyId";
import { StaticAvatar } from "../board/RoleBotAvatar";
import { palSeedOf } from "../board/pillPal/traits";
import { threadMark } from "../shell/grouping";
import { modelWords } from "./modelWords";
import { Inline, plain } from "../md/inline";
import type { Mode, SubagentRun, WorkItem } from "./blocks";
import { MindCard } from "./MindCard";
import { isStopping, requestStop } from "./stopping";
import { cleanActionLabel } from "./actionLanguage";

/** The nested lists drawn open: depth 1 (what the card's agent started) and 2. A deeper list waits behind its fold. */
export const OPEN_DEPTH = 2;
/** How many agents a list shows before the rest wait behind `Show N more`. */
export const SHOWN_KIDS = 4;
/** The deepest list stepped in from the one above it. Deeper lists stand flat, under a line naming who started them. */
export const INDENT_DEPTH = 3;
/** The deepest list drawn at all: a record that nests deeper than this (or loops) stops here. */
export const TREE_DEPTH = 12;

/** How a card says where its agent stands. */
export type CardState = "running" | "queued" | "failed" | "stuck" | "done";

const NO_NEEDS: ReadonlySet<string> = new Set();

/**
 * Where the cards keep what the reader opened (Details, Show nested, Show N more), by a key unique in the thread: the
 * pane's, so a turn the virtual list draws again keeps them (`Thread.tsx`'s `openWork`). Left out (a task's list), each
 * fold keeps its own.
 */
export interface Folds {
  isOpen(key: string): boolean;
  toggle(key: string): void;
}

/** A fold's open state and its toggle: the pane's when it keeps them (`folds`), else this fold's own. */
export function useFold(folds: () => Folds | undefined, key: () => string): [Accessor<boolean>, () => void] {
  const [own, setOwn] = createSignal(false);
  const open = () => {
    const f = folds();
    return f ? f.isOpen(key()) : own();
  };
  const toggle = () => {
    const f = folds();
    if (f) f.toggle(key());
    else setOwn(!own());
  };
  return [open, toggle];
}

/** A thread's state as its card says it, from its row (the hub's own reading); `fallback` until the row is here. */
export function cardStateOf(t: Row | null | undefined, fallback: string | null = null): CardState {
  if (t) {
    const m = threadMark(t, NO_NEEDS as Set<string>);
    // Its sandbox is being updated for the turn that runs now: the card says it runs.
    if (m === "updating") return "running";
    return m === "running" || m === "queued" || m === "failed" || m === "stuck" ? m : "done";
  }
  return fallback === "running" || fallback === "queued" || fallback === "failed" ? fallback : "done";
}

/**
 * What a run does now or did last, for its card: cleaned when it comes from before the node narrated it (a stale
 * "Running " on a run that ended, a thread's folder in a path, a raw tool name). Its state is the card's
 * (`runStateOf`): a run from before the node said one reads as its call does. "" when it says nothing.
 */
export function lastSaid(run: SubagentRun, item?: WorkItem | null): string {
  return run.last ? cleanActionLabel(run.last, runStateOf(run, item)) : "";
}

/** A harness subagent's state: its own when the node says it, else its call's. */
export function runStateOf(run: SubagentRun, item?: WorkItem | null): CardState {
  const s = str(run.state) || str(item?.state);
  return s === "running" || s === "queued" || s === "failed" ? s : "done";
}

/** How far a harness subagent has got, in words: its steps, and how many failed. "" before its first. */
export function stepsWords(run: SubagentRun): string {
  if (run.steps <= 0) return run.failed > 0 ? `${run.failed} failed` : "";
  const steps = `${run.steps} ${run.steps === 1 ? "step" : "steps"}`;
  return run.failed > 0 ? `${steps}, ${run.failed} failed` : steps;
}

/**
 * When a thread's card dates it from: since it started running (`running_since`, else `at`, when its card's block
 * began), or when it last moved (its last turn's end, its last line, else `end`, its block's newest piece).
 */
export function threadTimes(state: CardState, t: Row | null | undefined, at: number, end: number): { from: number; to: number | null } {
  // Running or stuck (a stuck turn still runs): since it started. Queued: not finished either, so no end.
  if (state === "running" || state === "stuck") return { from: Number(t?.running_since) || at, to: null };
  if (state === "queued") return { from: at, to: null };
  const last = t?.last_turn as Row | null | undefined;
  return { from: at, to: Number(last?.at) || Number(t?.last_at) || end || null };
}

/** A thread's state in a card's words: how long it has run, Queued, Failed, Stuck, or how long ago it last spoke. */
export function threadStatusWords(state: CardState, t: Row | null | undefined, at: number, end: number, clock: number): string {
  const { from, to } = threadTimes(state, t, at, end);
  if (state === "running") return from ? `Running ${ran(clock - from)}` : "Running";
  if (state === "queued") return "Queued";
  if (state === "failed") return "Failed";
  if (state === "stuck") return "Stuck";
  return ago(to || from, clock);
}

/** A harness subagent's state in a card's words. `top`: the card itself, which says Done rather than nothing. */
export function runStatusWords(state: CardState, run: SubagentRun, top: boolean): string {
  if (state === "failed") return "Failed";
  if (state === "queued") return "Queued";
  const steps = stepsWords(run);
  if (state === "running") return steps || "Running";
  return steps || (top ? "Done" : "");
}

/** What a thread is doing, in a line: its latest line, else its title where that says more than its name. */
export function activityOf(t: Row | null | undefined, name: string): string {
  const line = str(t?.last_line).trim();
  if (line) return line;
  const title = str(t?.title).trim();
  return title && title !== name ? title : "";
}

/** The model a thread runs on and the effort it asks, in words: `Opus 5.5, high effort`. */
function modelSaid(t: Row | null | undefined, models: Row[]): string {
  const model = modelWords(str(t?.model), models);
  const effort = str(t?.effort).trim();
  return model && effort ? `${model}, ${effort} effort` : model;
}

/** A thread's name on its card: its role's, else its title. */
function nameOf(t: Row | null | undefined, role: Row | null | undefined, fallback: string): string {
  return cap(str(role?.name)) || str(t?.title) || fallback;
}

/** Where a state sorts in a list of children: what runs or wants the reader first, what is done last. */
const STATE_RANK: Record<CardState, number> = { running: 0, queued: 1, stuck: 2, failed: 3, done: 4 };

/** Two threads in a list of children: live and needing attention first, then the newest first. */
export function childOrder(a: Row, b: Row): number {
  const s = STATE_RANK[cardStateOf(a)] - STATE_RANK[cardStateOf(b)];
  if (s) return s;
  const made = (Number(b.created_rev) || 0) - (Number(a.created_rev) || 0);
  if (made) return made;
  const moved = (Number(b.last_at) || 0) - (Number(a.last_at) || 0);
  if (moved) return moved;
  const x = str(a.id), y = str(b.id);
  return x < y ? 1 : x > y ? -1 : 0;
}

/** `threads.index` by `parent_thread` per thread, read once a line and shared by every card (and the thread's own flow). */
const startedBy = { line: -1, reads: new Map<string, Promise<IndexThread[]>>() };

/**
 * On a working set (Wave S3b) a thread's direct children asleep long enough to be outside it are brought in: the threads
 * it started (`threadsStartedBy`: one page, `STARTED_BY_MOST` at most, never every depth), read once a line per thread
 * and shared by every card, those the card does not list already (`listed`) asked for by id (`hydrator`, 8 a time).
 * Archived ones too with `archived` (a thread's flow pairs its discussion lines with settled ones). Nothing on a hub that
 * holds every row.
 */
export function useHydrateChildren(id: () => string | null, listed: () => ReadonlySet<string>, opts: { archived?: boolean } = {}): void {
  // Through a memo: an effect runs again on every run of its compute, even for the same key (status moves often).
  const key = createMemo(() => {
    const t = id();
    return t && workingSetActive() ? `${link()}\u0000${t}` : "";
  });
  createEffect(
    key,
    (key) => {
      if (!key) return;
      const at = key.indexOf("\u0000");
      const line = Number(key.slice(0, at));
      const thread = key.slice(at + 1);
      if (startedBy.line !== line) {
        startedBy.line = line;
        startedBy.reads.clear();
      }
      let read = startedBy.reads.get(thread);
      if (!read) {
        read = threadsStartedBy(thread)
          // Asked by `parent_thread`, every entry is a child of this thread, whatever lineage it says.
          .then((entries) => entries.map(indexThread).filter((t): t is IndexThread => !!t).map((t) => ({ ...t, parent: thread })))
          .catch(() => {
            startedBy.reads.delete(thread);
            return [];
          });
        startedBy.reads.set(thread, read);
      }
      let live = true;
      void read.then((children) => {
        if (!live) return;
        for (const child of directChildrenMissing(children, thread, untrack(listed), { archived: opts.archived === true, most: STARTED_BY_MOST })) hydrator.want("thread", child);
      });
      return () => {
        live = false;
      };
    },
  );
}

/**
 * The threads a thread started, from the record: its helpers and the work it handed on, never one of `ancestors`.
 * Both lists merged in one order (`childOrder`), so what the fold keeps in view is what runs now and the newest. On a
 * working set the direct children the copy does not hold are asked for (`useHydrateChildren`).
 */
export function useChildThreads(id: () => string | null, ancestors: () => ReadonlySet<string>): Accessor<Row[]> {
  return useChildThreadsLoaded(id, ancestors).rows;
}

/** The threads under a thread, as `useChildThreads`, and whether both lists they come from have loaded (`useRowsLoaded`). */
export function useChildThreadsLoaded(id: () => string | null, ancestors: () => ReadonlySet<string>): { rows: Accessor<Row[]>; loaded: Accessor<boolean> } {
  const under = useRowsLoaded("thread", () => (id() ? { kind: "thread", where: { "parent.thread": id()! } } : null));
  const from = useRowsLoaded("thread", () => (id() ? { kind: "thread", where: { "origin.thread": id()! } } : null));
  useHydrateChildren(id, () => new Set([...under.rows(), ...from.rows()].map((t) => str(t.id))));
  const rows = createMemo(() => {
    const self = id();
    const skip = ancestors();
    const seen = new Set<string>();
    const out: Row[] = [];
    for (const t of [...under.rows(), ...from.rows()]) {
      const k = str(t.id);
      if (!k || k === self || skip.has(k) || seen.has(k) || t.state === "archived") continue;
      seen.add(k);
      out.push(t);
    }
    return out.sort(childOrder);
  });
  return { rows, loaded: () => under.loaded() && from.loaded() };
}

let made = 0;
const nextId = (p: string) => `${p}-${++made}`;

/**
 * What a card's status says on hover, its start known: when it started, and how long it took or has run (`spanTitle`).
 * Nothing without words or a start, as `Status` draws no `<time>` then.
 */
function statusTitle(state: CardState, words: string, from: number | null | undefined, to: number | null | undefined): string | undefined {
  return words && from ? spanTitle(from, state === "running" ? null : (to ?? null), state === "running", now()) : undefined;
}

/**
 * A card's status: the orbit while it runs, the outline fault mark when it failed or is stuck, then its words. With
 * its start known (`from`) it is a `<time>`, whose hover says when it started and how long it took or has run, as a
 * line of work's does.
 */
function Status(props: { state: CardState; words: string; class: string; from?: number | null; to?: number | null }): JSX.Element {
  // The card's face (`.mc-hit`) carries the same hover (`statusTitle`): it lies over this one and opens the card.
  const bad = () => props.state === "failed" || props.state === "stuck";
  const cls = () => `${props.class} num${bad() ? " bad" : ""}`;
  const inner = () => (
    <>
      <Show when={props.state === "running"}>
        <span class="run mv" aria-hidden="true">
          <i />
        </span>
      </Show>
      <Show when={bad()}>
        <Ic i={props.state === "failed" ? "i-fault" : "i-fail"} class="ic fi" />
      </Show>
      {props.words}
    </>
  );
  return (
    <Show when={props.words}>
      <Show when={props.from} fallback={<span class={cls()}>{inner()}</span>}>
        {(from) => (
          <time class={cls()} datetime={isoTime(props.state === "done" ? props.to || from() : from())} title={statusTitle(props.state, props.words, from(), props.to)}>
            {inner()}
          </time>
        )}
      </Show>
    </Show>
  );
}

/** A harness's mark, else the fork for a subagent whose harness is not known. */
function Mark(props: { harness: string | null | undefined }): JSX.Element {
  return (
    <Show when={markOf(props.harness)} fallback={<Ic i="i-fork" class="ic hbi" />}>
      <Pg harness={props.harness} />
    </Show>
  );
}

/**
 * One nested list: its first few agents, the rest behind `Show N more`. A list deeper than `INDENT_DEPTH` stands
 * flat under the one above it and names who started it, so a phone never crushes its rows to a few words.
 */
function Nest<T>(props: { id: string; items: T[]; keyOf: (t: T) => string; depth: number; label: string; from: string; class?: string; folds?: Folds; fold: string; children: (t: Accessor<T>) => JSX.Element }): JSX.Element {
  const [all, toggleAll] = useFold(
    () => props.folds,
    () => props.fold,
  );
  const rest = () => props.items.length - SHOWN_KIDS;
  // Back to a few or fewer: nothing left to show, so the next time there is it starts folded.
  createEffect(
    () => rest() <= 0,
    (none) => void (none && all() && toggleAll()),
  );
  const shown = () => (all() || rest() <= 0 ? props.items : props.items.slice(0, SHOWN_KIDS));
  const flat = () => props.depth > INDENT_DEPTH;
  const byId = `${props.id}-by`;
  return (
    <>
      <Show when={flat()}>
        <span class="hb-by" id={byId}>
          Started by {props.from}
        </span>
      </Show>
      <ul
        class={props.class ? `hb-n ${props.class}` : "hb-n"}
        id={props.id}
        data-depth={props.depth}
        data-flat={flat() ? "" : undefined}
        aria-label={flat() ? undefined : props.label}
        aria-labelledby={flat() ? byId : undefined}
      >
        <For each={shown()} keyed={props.keyOf}>
          {(t) => props.children(t)}
        </For>
        <Show when={rest() > 0}>
          <li class="hb-mo">
            <button type="button" class="lk hb-f" aria-expanded={all() ? "true" : "false"} aria-controls={props.id} onClick={() => toggleAll()}>
              {all() ? "Show less" : `Show ${rest()} more`}
            </button>
          </li>
        </Show>
      </ul>
    </>
  );
}

/**
 * What a nested agent started, under its row: open to `OPEN_DEPTH`, deeper behind `Show nested (N)`. Nothing past
 * `TREE_DEPTH`: every agent there is still a tap away, in the thread of the one that started it.
 */
function Branch(props: { count: number; depth: number; folds?: Folds; fold: string; render: (id: string) => JSX.Element }): JSX.Element {
  const [open, toggle] = useFold(
    () => props.folds,
    () => props.fold,
  );
  const id = nextId("hbn");
  const folds = () => props.depth > OPEN_DEPTH;
  return (
    <Show when={props.count > 0 && props.depth <= TREE_DEPTH}>
      <Show when={folds()}>
        <button type="button" class="lk hb-f" aria-expanded={open() ? "true" : "false"} aria-controls={open() ? id : undefined} onClick={() => toggle()}>
          <Ic i="i-chev" class="ic s chv" />
          {open() ? "Hide nested" : `Show nested (${props.count})`}
        </button>
      </Show>
      <Show when={!folds() || open()}>{props.render(id)}</Show>
    </Show>
  );
}

/** The threads `parent` started, each with the ones it started in turn: a card's or a task's nested list. */
/**
 * The threads `parent` started, each with the ones it started in turn: a card's or a task's nested list. `folds` and
 * `scope` (its card's block key) keep what the reader opened across redraws; left out, each fold keeps its own.
 */
export function ChildThreadList(props: { parent: string; ancestors: ReadonlySet<string>; depth?: number; label: string; from: string; class?: string; folds?: Folds; scope?: string }): JSX.Element {
  const depth = () => props.depth ?? 1;
  const kids = useChildThreads(
    () => (depth() <= TREE_DEPTH ? props.parent : null),
    () => props.ancestors,
  );
  const roles = useSiblingRoles(kids);
  const scope = () => props.scope ?? props.parent;
  const id = nextId("hbn");
  return (
    <Show when={kids().length > 0}>
      <Nest id={id} items={kids()} keyOf={(t) => str(t.id)} depth={depth()} label={props.label} from={props.from} class={props.class} folds={props.folds} fold={`${scope()}:m:`}>
        {(t) => <ChildThread t={t()} depth={depth()} ancestors={props.ancestors} folds={props.folds} scope={scope()} path={str(t().id)} shared={roles()} />}
      </Nest>
    </Show>
  );
}

/** How many of a list's threads share each role: a role two of them share does not tell them apart. */
function useSiblingRoles(kids: Accessor<Row[]>): Accessor<ReadonlyMap<string, number>> {
  return createMemo(() => {
    const n = new Map<string, number>();
    for (const t of kids()) {
      const r = str(t.role);
      if (r) n.set(r, (n.get(r) ?? 0) + 1);
    }
    return n;
  });
}

/** One thread in a nested list: its harness, who it is, where it stands, its latest line; a tap opens it. */
function ChildThread(props: { t: Row; depth: number; ancestors: ReadonlySet<string>; folds?: Folds; scope: string; path: string; shared: ReadonlyMap<string, number> }): JSX.Element {
  const m = useModel();
  const id = () => str(props.t.id);
  const role = useRow("role", () => str(props.t.role) || null);
  // Its role, unless a sibling is in the same role too: then its title tells them apart (as the lineage crumbs do).
  const name = () => {
    const r = str(props.t.role);
    const title = str(props.t.title).trim();
    return r && (props.shared.get(r) ?? 0) > 1 && title ? title : nameOf(props.t, role(), "Helper");
  };
  const state = () => cardStateOf(props.t);
  const times = () => threadTimes(state(), props.t, 0, Number(props.t.last_at) || 0);
  const words = () => threadStatusWords(state(), props.t, 0, Number(props.t.last_at) || 0, now());
  const line = () => activityOf(props.t, name());
  const model = () => modelSaid(props.t, m.models());
  const below = createMemo(() => new Set([...props.ancestors, id()]));
  const kids = useChildThreads(
    () => (props.depth < TREE_DEPTH ? id() : null),
    below,
  );
  const roles = useSiblingRoles(kids);
  return (
    <li data-state={state()}>
      <button type="button" class="hb-r" aria-label={`${name()}, ${words()}. Open thread`} onClick={() => openThread(id(), str(props.t.project) || null)}>
        <Mark harness={str(props.t.harness)} />
        <span class="hb-w">
          <b>{name()}</b>
          <Show when={model()}>
            <span class="q">{model()}</span>
          </Show>
        </span>
        <Status class="rt" state={state()} words={words()} from={times().from || times().to} to={times().from ? times().to : null} />
      </button>
      <Show when={line()}>
        <span class="hb-l">
          <Inline text={line()} />
        </span>
      </Show>
      <Branch
        count={kids().length}
        depth={props.depth + 1}
        folds={props.folds}
        fold={`${props.scope}:b:${props.path}`}
        render={(nid) => (
          <Nest id={nid} items={kids()} keyOf={(t) => str(t.id)} depth={props.depth + 1} label={`Started by ${name()}`} from={name()} folds={props.folds} fold={`${props.scope}:m:${props.path}`}>
            {(t) => <ChildThread t={t()} depth={props.depth + 1} ancestors={below()} folds={props.folds} scope={props.scope} path={`${props.path}/${str(t().id)}`} shared={roles()} />}
          </Nest>
        )}
      />
    </li>
  );
}

/**
 * A helper or role thread this turn started: its own pal in the card's left bay, who it is, what it runs on, where it
 * stands, its latest line and the way into its thread; then the threads it started, to any depth. It is part of the
 * timeline, so it scrolls away with the turn and never follows the reader.
 */
export function HelperCard(props: { thread: string; state: string; at: number; end: number; folds?: Folds; scope?: string; mode?: Mode | null; made?: boolean }): JSX.Element {
  const t = useRow("thread", () => props.thread);
  const role = useRow("role", () => str(t()?.role) || null);
  const m = useModel();
  const palRole = () => str(role()?.name) || str(t()?.handle).replace(/-[0-9a-z]+$/, "") || "workhorse";
  const name = () => nameOf(t(), role(), "Helper");
  const hue = () => (t()?.hue === undefined || t()?.hue === null ? null : Number(t()!.hue));
  const state = () => cardStateOf(t(), props.state);
  const times = () => threadTimes(state(), t(), props.at, props.end);
  const words = () => threadStatusWords(state(), t(), props.at, props.end, now());
  const line = () => activityOf(t(), name());
  const model = () => modelSaid(t(), m.models());
  // The way back up is never drawn as a child: the helper itself and the thread(s) it came from.
  const ancestors = createMemo(() => {
    const up = new Set([props.thread]);
    for (const k of ["parent", "origin"]) {
      const link = t()?.[k] as { thread?: unknown } | null | undefined;
      if (typeof link?.thread === "string") up.add(link.thread);
    }
    return up as ReadonlySet<string>;
  });
  const open = () => openThread(props.thread, t() ? str(t()!.project) || null : place().project);
  // Stop thread: the helper's own turn (`thread.interrupt` with its id), on the desktop while it holds this turn.
  const stopping = () => isStopping(props.thread, state() === "running", str(t()?.turn) || null, null);
  return (
    <MindCard
      kind={props.made ? "made" : "helper"}
      mode={props.mode ?? null}
      label={`${props.made ? "Thread for another role" : "Helper thread"}: ${name()}`}
      name={name()}
      line={plain(line()) || words()}
      state={words()}
      onOpen={open}
      onStop={state() === "running" ? () => void requestStop(props.thread, str(t()?.turn) || null, send) : undefined}
      stopping={stopping()}
      title={statusTitle(state(), words(), times().from, times().to)}
      scope={props.scope}
      actions={<CopyIdButton id={props.thread} kind="thread" label={`Copy ID for ${name()}`} />}
    >
    <div class="hb hbp" data-running={state() === "running" ? "" : undefined} data-state={state()}>
      <span class="hb-pal" aria-hidden="true">
        <StaticAvatar
          role={palRole()}
          handle={str(t()?.handle) || undefined}
          hue={hue()}
          harness={str(t()?.harness) || str(role()?.harness) || null}
          seed={palSeedOf(t(), palRole())}
          size={40}
          facing="right"
        />
      </span>
      <div class="hb-bd">
        <span class="hb-w">
          <b>{name()}</b>
          <Show when={model()}>
            <span class="hb-m q">{model()}</span>
          </Show>
        </span>
        <Show when={line()}>
          <span class="hb-l">
            <Inline text={line()} />
          </span>
        </Show>
      </div>
      <Status class="hb-t" state={state()} words={words()} from={times().from} to={times().to} />
      <ChildThreadList parent={props.thread} ancestors={ancestors()} label={`Started by ${name()}`} from={name()} folds={props.folds} scope={props.scope} />
    </div>
    </MindCard>
  );
}

type Keyed = { key: string; run: SubagentRun };
const keyedRuns = (runs: SubagentRun[] | undefined): Keyed[] => (runs ?? []).map((run, i) => ({ key: run.id ? `id:${run.id}` : `at:${i}`, run }));

/** Opens a harness subagent's run as a thread (`…/in/<run>`, T8): the card's own (`null`) or one in its tree, by its id. */
export type OpenRun = (target: string | null) => void;

/**
 * One of a harness subagent's own subagents: who it is, where it stands, what it does now, and the ones it started. A
 * tap opens its run as a thread (`onOpen`), as a helper's row opens its thread; one with no id says nothing more.
 */
function RunRow(props: { run: SubagentRun; depth: number; harness: string | null; folds?: Folds; scope: string; path: string; onOpen?: OpenRun }): JSX.Element {
  const m = useModel();
  const state = () => runStateOf(props.run);
  const name = () => props.run.task || "Subagent";
  const kids = createMemo(() => keyedRuns(props.run.children));
  const words = () => runStatusWords(state(), props.run, false);
  const inner = () => (
    <>
      <Mark harness={props.harness} />
      <span class="hb-w">
        <b>{name()}</b>
        <Show when={props.run.model}>
          <span class="q">{modelWords(props.run.model, m.models())}</span>
        </Show>
      </span>
      <Status class="rt" state={state()} words={words()} />
    </>
  );
  return (
    <li data-state={state()}>
      <Show when={props.onOpen && props.run.id} fallback={<span class="hb-r">{inner()}</span>}>
        <button
          type="button"
          class="hb-r"
          aria-label={`${name()}${words() ? `, ${words()}` : ""}. Open thread`}
          onClick={() => props.onOpen!(props.run.id ?? null)}
        >
          {inner()}
        </button>
      </Show>
      <Show when={lastSaid(props.run)}>
        <span class="hb-l">{lastSaid(props.run)}</span>
      </Show>
      <Branch
        count={kids().length}
        depth={props.depth + 1}
        folds={props.folds}
        fold={`${props.scope}:b:${props.path}`}
        render={(id) => (
          <Nest id={id} items={kids()} keyOf={(k) => k.key} depth={props.depth + 1} label={`Started by ${name()}`} from={name()} folds={props.folds} fold={`${props.scope}:m:${props.path}`}>
            {(k) => <RunRow run={k().run} depth={props.depth + 1} harness={props.harness} folds={props.folds} scope={props.scope} path={`${props.path}/${k().key}`} onOpen={props.onOpen} />}
          </Nest>
        )}
      />
    </li>
  );
}

/**
 * A subagent of the harness's own, as a work card, live from its start and never folded away: what it was asked, the
 * model it runs on, how far it has got, what it does now, and the subagents it started, to any depth. "Open thread"
 * opens its run as a thread at `…/in/<run>` (T8), live while it runs; a nested one's row opens that one.
 */
export function HarnessSubagentCard(props: {
  run: SubagentRun;
  item: WorkItem;
  harness: string | null;
  /** Opens its run, or one in its tree, as a thread. */
  onOpen: OpenRun;
  /** The pane's folds and this card's block key: what the reader opened in its tree outlasts a redraw. */
  folds?: Folds;
  scope: string;
  /** Its mode now (`subagentMode`), for the shell's `data-mode` only (no word). "Stop sub-agent" waits for the wire (A7). */
  mode?: Mode | null;
}): JSX.Element {
  const m = useModel();
  const state = () => runStateOf(props.run, props.item);
  const name = () => props.run.task || "Subagent";
  const kids = createMemo(() => keyedRuns(props.run.children));
  const listId = nextId("hbn");
  return (
    <MindCard
      kind="subagent"
      mode={props.mode ?? null}
      label={`Sub-agent: ${name()}`}
      name={name()}
      line={lastSaid(props.run, props.item) || runStatusWords(state(), props.run, true)}
      state={runStatusWords(state(), props.run, true)}
      onOpen={() => props.onOpen(null)}
      title={statusTitle(state(), runStatusWords(state(), props.run, true), props.item.at, props.item.end)}
      scope={props.scope}
    >
    <div class="hb sab" data-state={props.item.state || undefined}>
      <Mark harness={props.harness} />
      <div class="hb-bd">
        <span class="hb-w">
          <b>{name()}</b>
          <Show when={props.run.model}>
            <span class="q">{modelWords(props.run.model, m.models())}</span>
          </Show>
        </span>
        <Show when={lastSaid(props.run, props.item)}>
          <span class="hb-l">{lastSaid(props.run, props.item)}</span>
        </Show>
      </div>
      <Status class="hb-t" state={state()} words={runStatusWords(state(), props.run, true)} from={props.item.at} to={props.item.end} />
      <Show when={kids().length > 0}>
        <Nest id={listId} items={kids()} keyOf={(k) => k.key} depth={1} label={`Started by ${name()}`} from={name()} folds={props.folds} fold={`${props.scope}:m:`}>
          {(k) => <RunRow run={k().run} depth={1} harness={props.harness} folds={props.folds} scope={props.scope} path={k().key} onOpen={props.onOpen} />}
        </Nest>
      </Show>
    </div>
    </MindCard>
  );
}
