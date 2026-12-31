// An outcome (board 10e): its title, the counts of its tasks, the statement
// of what done means, then every task in it, its parts' too, by where it
// stands: In progress (with the role each is in), Queued, Waiting (stuck, on
// you, or on what) and Closed. What needs you lives in Needs you, so it is a
// kind of waiting here, never a lane of its own. A task in a part carries the
// part's name as a tag, and a filter narrows the list to one part. A task row
// says who has it or what it waits on, and how many tasks wait behind it (the
// hub's `behind`). A task that waits on another project's task is grouped
// on its own and names that project before the task (round 39); the waited
// task's project is read from its own row, as the wait does not carry it.
// A task that threads had and let go says how many on its row (UNIFIED_SPEC
// 7.10, Task 4), and the outcome's own Hive check-ins are one fold at the
// foot of the list (`CheckIns.tsx`, Task 5). Nothing here makes a new part
// (R15): the parts an outcome has keep their filter and "Open part".
// A project's tasks in no outcome are listed here too, as "Other"
// (`#/p/<project>/o/other`): the same groups, find and task panel, with
// nothing of an outcome's own (its grip, ID, menu, statement or parts).

import { For, Match, Show, Switch, createContext, createEffect, createMemo, createSignal, flush, onSettled, untrack, useContext } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { closeTo, go, isOtherOutcome, parentOf, phone, place, type Place } from "../route";
import { shownPlace, shownScreen } from "../shell/shownPlace";
import { ScreenTrail } from "../shell/ScreenTrail";
import { paneWidth } from "../shell/viewport";
import { keepListScroll } from "../shell/listScroll";
import { Menu, MenuContent, MenuItem, MenuItemIndicator, MenuRadioGroup, MenuRadioItem, MenuSeparator, MenuTrigger } from "@ui-sdk/solid/menu";
import { itemsPageNoOutcome, link, paging, status, the, useOtherItemCount, usePage, usePicks, useRow, useRows, useRowsLoaded, useRowsOf, workingSetActive } from "../sync";
import { sendSaid } from "../shell/sendSaid";
import { Ic, Pg, ProjectIcon, cap, str } from "../ui";
import { dragProps } from "../attach/drag";
import { TaskMenu, TaskPanel, proofText, when } from "./Task";
import { CopyIdButton } from "../CopyId";
import { copyEntityId } from "../clipboard";
import { ExecEnvContext, ItemExecWhere, makeExecEnv } from "../thread/ExecBadge";
import { LongText, lines } from "./Long";
import { outcomeSubtree, workersForOther, workersForOutcome } from "../thread/hive-activity";
import { isOutcomeId, isTypedId } from "../ids";
import { pastCountOf } from "../model";
import { CheckIns, useHiveWorkers } from "./CheckIns";
import { pastWords, roundWords } from "./past";
import { type ShownTask, applyClosed, askClosed, closedAsks, shownTask } from "./task-shown";
import { parseTaskTitle } from "./title";
import { type Stand, holder, openWaits, stand } from "./stand";
import { SyncChromeStatus, SyncOfflineBar } from "../shell/InitialSync";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/outcomes";
import { factGap, nameGap } from "../i18n/join";
import { localeNow } from "../i18n/current";

export { stand };

const SHOWN = 5;
/** The part filter's value for the tasks in the outcome itself, in none of its parts. */
const SELF = "self";
/** The part filter's value for every part. */
const ALL = "all";
/** Closed tasks: a page at a time, newest first. */
const CLOSED_STEP = 10;

/** A lane the strip can narrow the list to. */
type Lane = "moving" | "next" | "waiting" | "closed";
type Wait = "item" | "project" | "capacity" | "time" | "outside" | "hold";
/** What a task in Waiting waits on: stuck and on you first, then what the hub says. */
type WaitGroup = "stuck" | "you" | Wait;

const waitKind = (w: Row): Wait => {
  const k = str(((w.on ?? {}) as Row).kind);
  return k === "item" ? "item" : k === "capacity" ? "capacity" : k === "time" ? "time" : k === "hold" ? "hold" : "outside";
};

const WAITS = [
  ["stuck", "outcomes.wait.stuck"],
  ["you", "outcomes.wait.you"],
  ["item", "outcomes.wait.item"],
  ["project", "outcomes.wait.project"],
  ["capacity", "outcomes.wait.capacity"],
  ["time", "outcomes.wait.time"],
  ["outside", "outcomes.wait.outside"],
  ["hold", "outcomes.wait.hold"],
] as const satisfies ReadonlyArray<readonly [WaitGroup, string]>;

/** A project's mark, quiet, as the rail draws it: its icon, or its first letter. */
export function ProjectMark(props: { project: Row | null | undefined }): JSX.Element {
  return <ProjectIcon name={str(props.project?.name)} icon={props.project?.icon} class="s" />;
}

/** The task this one waits on first, when it waits on a task. */
const waitedItem = (i: Row): string | null => {
  const w = openWaits(i)[0];
  return w && waitKind(w) === "item" ? str((w.on as Row).item) || null : null;
};
/** The waited task's row, when it is in another project than the task. */
export const away = (i: Row, on: Row | null | undefined): Row | null => (on && on.project && on.project !== i.project ? on : null);

function waitOf(i: Row, on: (id: string) => Row | undefined): Wait {
  const w = openWaits(i)[0];
  if (w && waitKind(w) === "item" && away(i, on(str((w.on as Row).item)))) return "project";
  if (w) return waitKind(w);
  const h = str(holder(i).kind);
  return h === "time" ? "time" : "outside";
}

const day = (at: number) => {
  const locale = localeNow();
  const said = new Date(at).toLocaleDateString(locale === "en" ? "en-GB" : locale, { weekday: "short", day: "numeric", month: "short" });
  return locale === "en" ? said.replace(",", "") : said;
};

/** What the task's second line says: who has it, or what it waits on (the row's `l2` holds it). */
function Second(props: { i: Row; s: Stand }): JSX.Element {
  const claim = () => (props.i.claim ?? null) as Row | null;
  const thread = useRow("thread", () => str(claim()?.thread) || null);
  const role = useRow("role", () => str(thread()?.role) || str(holder(props.i).role) || null);
  const w = () => (openWaits(props.i)[0]?.on ?? null) as Row | null;
  const on = useRow("item", () => (w()?.kind === "item" ? str(w()!.item) : null));
  const hold = useRow("hold", () => (w()?.kind === "hold" ? str(w()!.hold) : null));
  const project = useRow("project", () => str(away(props.i, on())?.project) || null);
  return (
    <>
      <Show when={props.s === "moving" || (props.s === "next" && str(holder(props.i).kind) === "agent")}>
        <span class="ho">
          <Pg harness={str(thread()?.harness)} />
          {cap(str(role()?.name)) || t("outcomes.w.agent")}
        </span>
      </Show>
      <Show when={props.s === "waiting"}>
        <Show when={w()?.kind === "item" && !away(props.i, on())}>{str(on()?.title)}</Show>
        <Show when={w()?.kind === "item" && away(props.i, on())}>
          <span class="xpj">
            <ProjectMark project={project()} />
            <span>
              {str(project()?.name)}
              <span class="xit">{factGap()}{str(on()?.title)}</span>
            </span>
          </span>
        </Show>
        <Show when={w()?.kind === "hold"}>{str(hold()?.reason)}</Show>
        <Show when={w()?.kind === "time"}>
          <span class="ho">{day(Number(w()!.at))}</span>
        </Show>
        <Show when={!w() && holder(props.i).kind === "time"}>
          <span class="ho">{day(Number(holder(props.i).until))}</span>
        </Show>
        <Show when={!w() && ["outside", "system"].includes(str(holder(props.i).kind))}>
          <span class="ho">{str(holder(props.i).who) || str(holder(props.i).name)}</span>
        </Show>
        <Show when={w() && !["item", "hold", "time"].includes(str(w()!.kind))}>
          <span class="ho">{str(w()!.pattern) || t("outcomes.freePlace")}</span>
        </Show>
      </Show>
      <Show when={props.s === "stuck"}>
        <span class="st">{str(((props.i.stuck ?? {}) as Row).reason) || t("outcomes.w.stuck")}</span>
      </Show>
    </>
  );
}

/** Whether the second line says anything before the phone's count: so the comma before it is only there when it does. */
const secondSays = (i: Row, s: Stand, closed: boolean): boolean =>
  closed ? !!proofText(i) : s === "moving" || s === "waiting" || s === "stuck" || (s === "next" && str(holder(i).kind) === "agent");

/**
 * What the screen's folds and "Show more" are kept under: the outcome's id, or for "Other" (the same id in every
 * project) its project's too, so one project's "Other" never opens another's groups.
 */
function placeKey(): string {
  const p = shownPlace();
  const s = p.screen as { id?: string };
  return isOtherOutcome(s.id) ? `${p.project ?? ""}:${s.id}` : `${s.id}`;
}
/**
 * The screen's key as its Outcome gives it (its own id and the project it is shown in), so a group drawn while a move
 * waits on its thread never keys itself on the next place. Read while a component is made (`screenKey()` then).
 */
const ScreenKey = createContext<() => string>(placeKey);
const screenKey = (): string => useContext(ScreenKey)();

/** The fold button of the group that last listed each task: where the focus goes back to when its row is not drawn. */
const homeOf = new Map<string, string>();

/**
 * Opens a task beside the list (the whole screen on a phone); closing one hands the focus back to its row (ruling 11),
 * or, when its row is not drawn (its group closed, the row moved on), to the head of the group that listed it, else
 * to the page's title, so the focus never falls to the page itself.
 */
function openTask(item: string | null): void {
  const p = place();
  if (p.screen.kind !== "outcome") return;
  const was = p.screen.item ?? null;
  // A task opened from the list is an entry of its own; another task picked while one is open, or the task closed,
  // writes over it (stepping back to the list when that is the entry behind), so Back never replays tasks or loops.
  go({ project: p.project, screen: { kind: "outcome", id: p.screen.id, item: item ?? undefined } }, was ? { replace: true } : undefined);
  if (!item && was && typeof document !== "undefined")
    requestAnimationFrame(() => {
      const row = document.querySelector<HTMLElement>(`.s10e .ar.ot[data-item="${CSS.escape(was)}"]`);
      const head = homeOf.get(was);
      (row ?? (head ? document.getElementById(head) : null) ?? document.querySelector<HTMLElement>(".s10e h1.tt"))?.focus();
    });
}
// The route's task as the hub parses it: a malformed one (a hand-typed or outside link) opens no task and asks the hub
// nothing, since `useRow("item", …)`, the task panel and its menu send typed frames a bad id would drop the line of.
const opened = () => {
  const s = shownScreen();
  const item = s.kind === "outcome" ? (s.item ?? null) : null;
  return isTypedId("itm", item) ? item : null;
};

function Task(props: { i: Row; s: Stand; behind: number; part?: string | null }): JSX.Element {
  const closed = () => props.i.state === "closed" || props.i.state === "dropped";
  const at = () => Number(((props.i.proof ?? {}) as Row).at ?? 0);
  const on = useRow("item", () => (props.s === "waiting" && !closed() ? waitedItem(props.i) : null));
  const elsewhere = () => away(props.i, on());
  const project = useRow("project", () => str(elsewhere()?.project) || null);
  // Its past threads: a chip in the title's line under a pointer, the end of the second line on the phone; never cut.
  const past = () => pastCountOf(props.i);
  // Its round, under a pointer, from the second on (7.10); the phone's row ends in its chevron, the round on the task.
  const round = () => (!phone() && !closed() ? Number(props.i.round ?? 0) : 0);
  // A short code the title opens with (`[DUR-4] …`) is a badge before its words; the whole title stays its tooltip and
  // what Find matches.
  const parsed = () => parseTaskTitle(str(props.i.title));
  const code = () => parsed().code;
  const words = () => (
    <>
      <Show when={code()}>{(c) => <span class="tk-code">{c()}</span>}</Show>
      {parsed().title}
    </>
  );
  const l2 = (words: JSX.Element, says: () => boolean) => (
    <Show when={phone() && past() > 0} fallback={<span class="l2">{words}</span>}>
      <span class="l2 tks">
        <Show when={says()}>
          <span class="tkcut">{words}{factGap().trimEnd()}</span>
        </Show>
        <span class="tkkeep">{pastWords(past())}</span>
      </span>
    </Show>
  );
  return (
    <li class="cpw" data-cur={opened() === props.i.id ? "" : undefined} {...dragProps(() => ({ kind: "item", id: str(props.i.id), title: str(props.i.title) }))}>
      {/* `ot`: an outcome's task row, laid out by its own areas (r5a-work.css): its title, who has it or what it waits
          on, how many wait behind it, then its repo, part and where it runs, side by side under them. */}
      <button
        type="button"
        class={props.s === "you" || closed() ? "ar ot" : "ar ot hb"}
        data-item={str(props.i.id)}
        aria-current={opened() === props.i.id ? "true" : undefined}
        aria-label={elsewhere() ? t("outcomes.waitsOnIn", { title: str(props.i.title), on: str(on()?.title), project: str(project()?.name) }) : undefined}
        title={code() ? lines(str(props.i.title)) : undefined}
        onClick={() => openTask(str(props.i.id))}
      >
        <Show when={!phone() && past() > 0} fallback={<span class="l1">{words()}</span>}>
          <span class="l1 tkl1">
            <span class="tkt">{words()}</span>
            <span class="u-chip tkpc">{pastWords(past())}</span>
          </span>
        </Show>
        {l2(
          <Show when={!closed()} fallback={proofText(props.i)}>
            <Second i={props.i} s={props.s} />
          </Show>,
          () => secondSays(props.i, props.s, closed()),
        )}
        <Show when={round() > 0 || props.behind > 0}>
          <span class="bn num tkb">
            <Show when={round() > 0}>
              <span>{roundWords(round())}</span>
            </Show>
            <Show when={props.behind > 0}>
              <span>{t("outcomes.behind", { n: props.behind })}</span>
            </Show>
          </span>
        </Show>
        <Show when={closed() && at()}>
          <span class="bn num">{when(at())}</span>
        </Show>
        <span class="ax">
          <Show when={str(props.i.repo)}>{(repo) => <span class="trepo">{repo()}</span>}</Show>
          <Show when={props.part}>{(p) => <span class="ptg">{p()}</span>}</Show>
          <ItemExecWhere item={props.i} compact />
        </span>
        <Show when={phone()}>
          <Ic i="i-chev" class="ic s tkv" />
        </Show>
      </button>
      <CopyIdButton id={str(props.i.id)} kind="task" class="ib cpr" small label={t("outcomes.copyIdFor", { title: str(props.i.title) })} />
    </li>
  );
}

/** How much of each group "Show N more" has shown, kept while the screen moves between the list alone and the list
 * beside a task, as the folds are. */
const more = new Map<string, { all: boolean; limit: number }>();

/** The part a task is in, by name, when it is in one of the outcome's parts and the list shows every part. */
type PartOf = (i: Row) => string | null;

/**
 * A group's tasks. `step`: shown a page at a time, with Show more (Closed); otherwise the first few, then Show all.
 */
function List(props: { items: Row[]; s: Stand; behind: (i: Row) => number; part?: PartOf; step?: number; home: string }): JSX.Element {
  // What "Show N more" showed is kept, as the folds are, so closing a task finds its row where it was; a task opened
  // past the cut is shown with the rows before it.
  const key = untrack(() => `${screenKey()}:${props.home}`);
  const at = untrack(() => props.items.findIndex((i) => i.id === opened()));
  const kept = more.get(key);
  const [all, setAll0] = createSignal(untrack(() => kept?.all ?? (!props.step && at >= SHOWN)));
  const [limit, setLimit0] = createSignal(untrack(() => Math.max(kept?.limit ?? 0, props.step ?? SHOWN, props.step && at >= 0 ? Math.ceil((at + 1) / props.step) * props.step : 0)));
  const setAll = (v: boolean) => (more.set(key, { all: v, limit: limit() }), setAll0(v));
  const setLimit = (f: (n: number) => number) => {
    const next = f(limit());
    more.set(key, { all: all(), limit: next });
    setLimit0(next);
  };
  createEffect(
    () => props.items.map((i) => str(i.id)),
    (ids) => {
      for (const id of ids) homeOf.set(id, props.home);
    },
  );
  const shown = () => (props.step ? props.items.slice(0, limit()) : all() ? props.items : props.items.slice(0, SHOWN));
  const left = () => Math.max(0, props.items.length - shown().length);
  return (
    <>
      <ul class="al">
        <For each={shown()} keyed={(i) => str(i.id)}>
          {(i) => <Task i={i()} s={props.s} behind={props.behind(i())} part={props.part?.(i()) ?? null} />}
        </For>
      </ul>
      {/* Ruling 15: "Show N more", N being what the press adds: ten a press for Closed, the rest at once elsewhere. */}
      <Show when={props.step && left() > 0}>
        <button type="button" class="lk sa smr num" onClick={() => setLimit((n) => n + props.step!)}>
          {t("outcomes.showN", { n: Math.min(props.step!, left()) })}
        </button>
      </Show>
      <Show when={!props.step && !all() && props.items.length > SHOWN}>
        <button type="button" class="lk sa num" onClick={() => setAll(true)}>
          {t("outcomes.showN", { n: props.items.length - SHOWN })}
        </button>
      </Show>
    </>
  );
}

/** Which groups are open, kept while the screen moves between the list alone and the list beside a task. */
const folds = new Map<string, boolean>();

/**
 * A lane of tasks under its heading, folded or open as it was left. `picked`: the lane the strip narrowed the list to,
 * opened as it is picked; its fold still folds it after that.
 */
function Group(props: { id: string; name: string; items: Row[]; open: boolean; s: Stand; behind: (i: Row) => number; part?: PartOf; step?: number; picked?: boolean; count?: boolean; children?: JSX.Element }): JSX.Element {
  const key = untrack(() => `${screenKey()}:${props.id}`);
  const holds = untrack(() => props.items.some((i) => i.id === opened()));
  if (holds && !folds.has(key)) folds.set(key, true);
  const [open, setOpen0] = createSignal(untrack(() => !!props.picked || (folds.get(key) ?? props.open)));
  const setOpen = (v: boolean) => (folds.set(key, v), setOpen0(v));
  // Picked on the strip, the lane opens; never held open after, so its fold does what it says.
  let was = untrack(() => !!props.picked);
  createEffect(
    () => !!props.picked,
    (p) => {
      if (p && !was) setOpen(true);
      was = p;
    },
  );
  const H = phone() ? "h3" : "h2";
  return (
    <section class="gp" aria-labelledby={`${props.id}-h`}>
      {H === "h2" ? (
        <h2 id={`${props.id}-h`}>
          <button type="button" class="fw" id={`${props.id}-b`} aria-expanded={open() ? "true" : "false"} aria-controls={props.id} onClick={() => setOpen(!open())}>
            <span class="one">
              {props.name}
              <Show when={props.count}>
                {" "}
                <span class="ct num">{props.items.length.toLocaleString("en-US")}</span>
              </Show>
            </span>
            <Ic i="i-chev" class="ic s" />
          </button>
        </h2>
      ) : (
        <h3 id={`${props.id}-h`}>
          <button type="button" class="fw" id={`${props.id}-b`} aria-expanded={open() ? "true" : "false"} aria-controls={props.id} onClick={() => setOpen(!open())}>
            <span class="one">
              {props.name}
              <Show when={props.count}>
                {" "}
                <span class="ct num">{props.items.length.toLocaleString("en-US")}</span>
              </Show>
            </span>
            <Ic i="i-chev" class="ic s" />
          </button>
        </h3>
      )}
      <Show when={open()}>
        <div id={props.id}>{props.children ?? <List items={props.items} s={props.s} behind={props.behind} part={props.part} step={props.step} home={`${props.id}-b`} />}</div>
      </Show>
    </section>
  );
}

function Waits(props: { items: Row[]; behind: (i: Row) => number; part?: PartOf }): JSX.Element {
  // The tasks waited on, wherever they are: the open collection holds every project's.
  const ids = createMemo(() => [...new Set(props.items.map(waitedItem).filter((x): x is string => !!x))]);
  const waited = useRowsOf("item", ids);
  const on = (id: string) => waited().find((r) => r.id === id);
  const kindOf = (i: Row): WaitGroup => {
    const s = stand(i, status()?.member ?? null);
    return s === "stuck" ? "stuck" : s === "you" ? "you" : waitOf(i, on);
  };
  const by = createMemo(() => WAITS.map(([k, name]) => ({ k, name: t(name), items: props.items.filter((i) => kindOf(i) === k) })).filter((g) => g.items.length));
  const standOf = (k: WaitGroup): Stand => (k === "stuck" ? "stuck" : k === "you" ? "you" : "waiting");
  return (
    <For each={by()} keyed={(g) => g.k}>
      {(g, n) => {
        const key = untrack(() => `${screenKey()}:ow-${g().k}`);
        const holds = untrack(() => g().items.some((i) => i.id === opened()));
        if (holds && !folds.has(key)) folds.set(key, true);
        const [open, setOpen0] = createSignal(untrack(() => folds.get(key) ?? (n() === 0 || g().k === "stuck")));
        const setOpen = (v: boolean) => (folds.set(key, v), setOpen0(v));
        return (
          <div class="wg">
            <button type="button" class="fold sa num" id={`ow-${g().k}-b`} aria-expanded={open() ? "true" : "false"} aria-controls={`ow-${g().k}`} onClick={() => setOpen(!open())}>
              <span>
                {g().name}{" "}
                <span class="ct num">{g().items.length.toLocaleString("en-US")}</span>
              </span>
              <Ic i="i-chev" class="ic s" />
            </button>
            <Show when={open()}>
              <div id={`ow-${g().k}`}>
                <List items={g().items} s={standOf(g().k)} behind={props.behind} part={props.part} home={`ow-${g().k}-b`} />
              </div>
            </Show>
          </div>
        );
      }}
    </For>
  );
}

/**
 * `project`: the one it is shown in (App's `shownProject`), so a move still waiting on its thread never re-reads this
 * screen for the next project; left out, the place's.
 */
export function Outcome(props: { id: string; project?: string | null }): JSX.Element {
  const project = () => (props.project === undefined ? place().project : props.project);
  // Where each task runs is read from the rows once for the whole list and the open task, never per row.
  const execEnv = makeExecEnv();
  // "Other": the project's tasks in no outcome. No outcome row, parent or parts is ever asked for it.
  const isOther = () => isOtherOutcome(props.id);
  // An outcome's id from the route as the hub parses it: a malformed one (a hand-typed link) asks the hub nothing, since a
  // frame naming an id it cannot parse drops the whole line.
  const real = () => !isOther() && isOutcomeId(props.id);
  const o = useRow("outcome", () => (real() ? props.id : null));
  const parent = useRow("outcome", () => str(o()?.parent) || null);
  const parts = useRows("outcome", () => (isOther() ? null : { kind: "outcome", where: { parent: props.id }, order: [{ field: "rank" }, { field: "created_rev" }] }));
  const { rows: all, loaded: itemsLoaded } = useRowsLoaded("item", () => ({ kind: "item", where: { project: project() } }));
  const ids = createMemo(() => new Set([props.id, ...parts().map((p) => str(p.id))]));
  /** Whether a task is listed here: in the outcome or one of its parts, or for "Other" in none. */
  const listed = (i: Row) => (isOther() ? !str(i.outcome) : ids().has(str(i.outcome)));
  const owedHere = (i: Row) => i.state === "open" || i.state === "later";
  const mine = createMemo(() => all().filter((i) => listed(i) && owedHere(i)));
  // What "Other" pages against: its own tasks, which the hub pages alone; on an older hub, which has no page of them
  // alone, every task the project owes (they come from the project's own pages, as on the project's page).
  const otherOwed = () => (itemsPageNoOutcome() ? mine().length : all().filter(owedHere).length);
  // On a working set (Wave S3b) the outcome's open tasks are read a page at a time as it opens, then "Load more". The
  // hub's page holds this outcome's own tasks alone (never its parts'), so it counts against them alone; each open part
  // reads its own first page beside it, so an outcome opened by its link lists its parts' tasks too. A task it waits on
  // in another project is asked for by id as its row is read (`useRow`).
  const own = createMemo(() => mine().filter((i) => str(i.outcome) === props.id).length);
  const itemsPage = usePage(
    "items",
    () => {
      const p = project();
      if (!p) return null;
      // Never `outcome: "other"`, nor an id the hub cannot parse: the hub reads `outcome` as an outcome's id.
      if (isOther()) return itemsPageNoOutcome() ? { project: p, noOutcome: true } : { project: p };
      return real() ? { project: p, outcome: props.id } : null;
    },
    untrack(isOther) ? { pages: 4, held: otherOwed } : { held: own },
  );
  // Through a memo: the parts' rows change on every hub update, and an effect runs again on every run of its compute.
  const partsKey = createMemo(() => {
    const p = project();
    if (!p || !workingSetActive()) return "";
    const open = parts().filter((o) => o.state === "open" || o.state === "later").map((o) => str(o.id));
    return open.length ? `${link()}\u0000${p}\u0000${open.join("\u0001")}` : "";
  });
  createEffect(
    partsKey,
    (key) => {
      if (!key) return;
      const [, project, list] = key.split("\u0000") as [string, string, string];
      // Each part's page is subscribed while it shows: one asked before the line is ready is read at the ready edge, and
      // read again on a new line (`paging.ready`, `relink` read only the lists a screen listens to).
      const stops = list.split("\u0001").map((outcome) => {
        const q = { project, outcome };
        const stop = paging.subscribe("items", q, () => {});
        void paging.ensure("items", q);
        return stop;
      });
      return () => {
        for (const stop of stops) stop();
      };
    },
  );
  const hubOtherCount = useOtherItemCount(() => (isOther() ? project() : null));
  /** Open tasks in all: those held, and those of this outcome the hub still holds past the pages read. */
  const openCount = () => {
    // "Other" on a hub that counts it: that count, current with every change.
    const said = hubOtherCount();
    if (said !== null) return said;
    // On an older hub "Other" pages the whole project: what the hub holds past the pages is not all in no outcome.
    if (isOther() && !itemsPageNoOutcome()) return mine().length;
    const st = itemsPage.state();
    const unread = itemsPage.hasMore() && st.total !== null ? Math.max(0, st.total - Math.max(st.loaded, isOther() ? mine().length : own())) : 0;
    return mine().length + unread;
  };
  // Items no longer owed are not held on the device: asked for, newest first, when the page opens, and again when a line
  // to the hub opens (one asked before it opened came back refused), when the project changes, when the owed tasks here
  // change as a set (a close and a file in one batch; never a change to a task's fields), and once each time the open
  // task's panel starts keeping its row, so the keeping always ends (`askClosed`). An answer older than one already
  // applied is never applied over it (`applyClosed`).
  const [gone, setGone] = createSignal<Row[]>([]);
  // The asks sent for it, and the newest answered (or failed): the open task's panel keeps its row until one sent after
  // the task left the device is answered (`shownTask`).
  const asks = closedAsks();
  const [answered, setAnswered] = createSignal(0);
  const held = useRow("item", opened);
  const shown = createMemo<ShownTask | undefined>((prev) => shownTask(prev, opened(), held(), gone(), asks.sent, answered()));
  let live = true;
  onSettled(() => () => void (live = false));
  createEffect(
    () => ({ line: link(), project: project(), owed: mine().map((i) => str(i.id)), keep: shown()?.since ?? -1 }),
    ({ line, project, owed, keep }) => {
      const n = askClosed(asks, line, project, owed, keep);
      if (!n || !project) return;
      const done = () => live && setAnswered((a) => Math.max(a, n));
      the()
        .closedItems(project)
        .then((got) => {
          if (!live) return;
          if (applyClosed(asks, n)) setGone(got.rows.map((r) => r.row));
          done();
        })
        .catch(done);
    },
  );
  const closed = createMemo(() => {
    const open = new Set(mine().map((i) => str(i.id)));
    return gone()
      .filter((i) => listed(i) && !open.has(str(i.id)))
      .sort((a, b) => Number(b.rev ?? 0) - Number(a.rev ?? 0));
  });
  // The hidden workers Hive ran for this outcome, its parts or any of their tasks (open or closed).
  // On a hub that scopes pages, this outcome's own are read from the hub (never "Other": it pages the project's).
  const projectWorkers = useHiveWorkers(
    () => project(),
    () => (real() ? props.id : null),
  );
  // The outcomes whose check-ins are this one's: it and its parts at any depth, as the hub scopes its page
  // (`Mirror::outcome_subtree`), so a part's part's check-ins the page holds are drawn too. The task list keeps `ids()`.
  // Only their parents are read: one subscription for the list, never one watch per outcome.
  const projectOutcomes = usePicks(() => (isOther() || !project() ? null : { kind: "outcome", where: { project: project() } }), ["parent"]);
  const checkInOutcomeIds = createMemo(() => {
    const { keys, picked } = projectOutcomes();
    return outcomeSubtree(keys.map((id) => ({ id, parent: picked[id]?.parent ?? null })), props.id);
  }, {
    equals: (a, b) => a.size === b.size && [...a].every((id) => b.has(id)),
  });
  const hiveWorkers = createMemo(() => {
    if (isOther()) return workersForOther(projectWorkers(), new Set([...gone(), ...all()].filter(listed).map((i) => str(i.id))));
    const outcomeOf = new Map<string, string>();
    for (const i of [...gone(), ...all()]) outcomeOf.set(str(i.id), str(i.outcome));
    return workersForOutcome(projectWorkers(), checkInOutcomeIds(), (item) => outcomeOf.get(item) || null);
  });
  // What waits behind a task, directly or through others: the hub's count on the row, the one Needs you shows.
  const behind = (i: Row) => Number(i.behind ?? 0);
  const [find, setFind] = createSignal("");
  // On a phone Find folds behind its icon in the bar; it opens again by itself while it holds words.
  const [searching, setSearching] = createSignal(false);
  const findOpen = () => searching() || find().trim() !== "";
  const [form, setForm] = createSignal<"rename" | null>(null);
  // The check-ins fold: closed when the page first opens, then kept as the member left it, as the groups are.
  const checksKey = () => `${isOther() ? `${project() ?? ""}:` : ""}${props.id}:checkins`;
  const [checksOpen, setChecksOpen0] = createSignal(untrack(() => folds.get(checksKey()) ?? false));
  const setChecksOpen = (v: boolean) => (folds.set(checksKey(), v), setChecksOpen0(v));
  // Which part the list is narrowed to: "" for every part, SELF for the tasks in the outcome itself.
  const [part, setPart] = createSignal("");
  // The lane the strip narrowed the list to (none: every lane). A tap on it again shows them all.
  const [lane, setLane] = createSignal<Lane | null>(null);
  createEffect(
    () => props.id,
    () => {
      setFind("");
      setSearching(false);
      setLane(null);
      setForm(null);
      setPart("");
      setChecksOpen0(folds.get(checksKey()) ?? false);
    },
  );
  // A part that goes (closed, or moved out) takes its filter with it.
  createEffect(
    () => parts().map((p) => str(p.id)).join(),
    () => {
      const p = part();
      if (p && p !== SELF && !parts().some((x) => x.id === p)) setPart("");
    },
  );
  const partTitle = (id: string) => str(parts().find((p) => p.id === id)?.title);
  /** A task's part, by name: only while the list shows every part, and only for a task in one. */
  const partTag: PartOf = (i) => (part() || str(i.outcome) === props.id ? null : partTitle(str(i.outcome)) || null);
  const inPart = (i: Row) => {
    const p = part();
    return !p || (p === SELF ? str(i.outcome) === props.id : str(i.outcome) === p);
  };
  const matches = (i: Row) => {
    const needle = find().trim().toLowerCase();
    return inPart(i) && (!needle || str(i.title).toLowerCase().includes(needle));
  };
  const shownOpen = createMemo(() => mine().filter(matches));
  const shownClosed = createMemo(() => closed().filter(matches));
  const by = createMemo(() => {
    const me = status()?.member ?? null;
    const g: Record<Stand, Row[]> = { you: [], moving: [], waiting: [], stuck: [], next: [] };
    for (const i of shownOpen()) g[stand(i, me)].push(i);
    for (const k of Object.keys(g) as Stand[]) g[k].sort((a, b) => behind(b) - behind(a));
    return g;
  });
  // Waiting holds what is stuck and what is on you too, each in its own group inside it.
  const waiting = createMemo(() => [...by().stuck, ...by().you, ...by().waiting]);
  // The strip's counts: every task here, whatever Find or the part filter shows (the lanes below count what they list).
  const tally = createMemo(() => {
    const me = status()?.member ?? null;
    const n = { moving: 0, next: 0, waiting: 0, stuck: 0 };
    for (const i of mine()) {
      const s = stand(i, me);
      if (s === "moving") n.moving++;
      else if (s === "next") n.next++;
      else {
        n.waiting++;
        if (s === "stuck") n.stuck++;
      }
    }
    return n;
  });
  const shows = (l: Lane) => !lane() || lane() === l;
  const lanes = (): Array<{ k: Lane; name: string; n: number; flag?: string }> => [
    { k: "moving", name: t("outcomes.w.inProgress"), n: tally().moving },
    { k: "next", name: t("outcomes.w.queued"), n: tally().next },
    { k: "waiting", name: t("outcomes.w.waiting"), n: tally().waiting, flag: tally().stuck > 0 ? t("outcomes.stuckCount", { n: tally().stuck }) : undefined },
    { k: "closed", name: t("outcomes.w.closed"), n: closed().length },
  ];
  /** The rows the picked lane lists, after Find and the part filter: none drawn says so in words. */
  const laneRows = () => {
    const l = lane();
    return l === "moving" ? by().moving.length : l === "next" ? by().next.length : l === "waiting" ? waiting().length : l === "closed" ? shownClosed().length : 0;
  };
  // A picked lane that empties (its last task moved on or closed) lets go, so the list never strands on nothing.
  createEffect(
    () => {
      const l = lane();
      return l ? lanes().find((x) => x.k === l)!.n : -1;
    },
    (n) => {
      if (n === 0) setLane(null);
    },
  );
  const openIn = (id: string) => mine().filter((i) => str(i.outcome) === id).length;
  const title = () => (isOther() ? t("outcomes.other") : lines(str(o()?.title)));
  const task = () => shown()?.row;
  // "Other" is no outcome: nothing of an outcome's own (its ID, menu, statement, parts or rename) is drawn on it.
  const outcomeId = (cls: string) => (
    <Show when={!isOther()}>
      <CopyIdButton id={props.id} kind="outcome" class={cls} />
    </Show>
  );
  /** The list this task is open on. */
  const listPlace = (): Place => ({ project: project(), screen: { kind: "outcome", id: props.id } });
  /** Beside its list a task keeps the outcome's head and trail; under 600px of pane (copy-id.css) both are the task's. */
  const besideList = () => paneWidth() === 0 || paneWidth() >= 600;
  // The strip: Active, Queued, Waiting (and how many of those are stuck) and Closed, four even cells; a tap narrows the
  // list to that lane, open, and a tap again shows every lane. No tasks at all (a parked outcome, a finished one): no
  // strip, not an empty one holding its row. Until the tasks have loaded its row is held, so an outcome with tasks
  // never drops its statement when they arrive.
  const cnt = () => (
    <Show when={!(itemsLoaded() && openCount() === 0 && closed().length === 0)}>
      <ul class="cnt num hl oc-strip" aria-label={t("outcomes.lanes")}>
        <For each={lanes()} keyed={(l) => l.k}>
          {(l) => (
            <li>
              <button
                type="button"
                class="oc-cell"
                aria-pressed={lane() === l().k ? "true" : "false"}
                disabled={l().n === 0 && lane() !== l().k}
                aria-label={t(lane() === l().k ? "outcomes.lane.showAll" : "outcomes.lane.showOne", { lane: l().flag ? t("outcomes.lane.flagged", { name: l().name, n: l().n, flag: l().flag! }) : t("outcomes.lane.one", { name: l().name, n: l().n }) })}
                onClick={() => setLane(lane() === l().k ? null : l().k)}
              >
                <span class="oc-k">{l().name}</span>
                <span class="oc-v">
                  <b>{l().n.toLocaleString("en-US")}</b>
                  <Show when={l().flag}>{(f) => <span class="oc-flag">{f()}</span>}</Show>
                </span>
              </button>
            </li>
          )}
        </For>
      </ul>
    </Show>
  );
  /** Narrowed by Find or a part, a group says its own count: the strip's is every task's. */
  const narrowed = () => !!find().trim() || !!part();
  const groups = () => (
    <ExecEnvContext value={execEnv}>
      <Show when={lane() && !laneRows()}>
        <p class="nil">{t("outcomes.noMatch")}</p>
      </Show>
      <Show when={lane() !== "closed" && !(lane() && !laneRows())}>
        <Show when={shownOpen().length} fallback={<p class="nil">{find().trim() || part() ? t("outcomes.noMatch") : t("outcomes.nothingOpen")}</p>}>
          <div class="oc-ng ng" role="group" aria-label={t("outcomes.byStatus")}>
            {/* In progress, then what waits (open when something is stuck or on you), then what is queued. */}
            <Show when={shows("moving") && by().moving.length}>
              <Group id="og-moving" name={t("outcomes.w.inProgress")} items={by().moving} s="moving" open picked={lane() === "moving"} behind={behind} part={partTag} count={narrowed()} />
            </Show>
            <Show when={shows("waiting") && waiting().length}>
              <Group id="og-waiting" name={t("outcomes.w.waiting")} items={waiting()} s="waiting" open={by().stuck.length > 0 || by().you.length > 0} picked={lane() === "waiting"} behind={behind} part={partTag} count={narrowed()}>
                <Waits items={waiting()} behind={behind} part={partTag} />
              </Group>
            </Show>
            <Show when={shows("next") && by().next.length}>
              <Group id="og-next" name={t("outcomes.w.queued")} items={by().next} s="next" open={false} picked={lane() === "next"} behind={behind} part={partTag} count={narrowed()} />
            </Show>
          </div>
        </Show>
      </Show>
      <Show when={lane() !== "closed" && itemsPage.hasMore()}>
        <button type="button" class="lk pgm num" aria-busy={itemsPage.state().loading ? "true" : undefined} onClick={() => itemsPage.more()}>
          {isOther() ? (itemsPage.state().loading ? t("outcomes.w.loading") : t("outcomes.w.loadMore")) : itemsPage.label()}
        </button>
      </Show>
      <Show when={shows("closed") && shownClosed().length}>
        <div class="oc-ng ng ngc">
          <Group id="og-closed" name={t("outcomes.w.closed")} items={shownClosed()} s="next" open={false} picked={lane() === "closed"} behind={() => 0} part={partTag} count={narrowed()} step={CLOSED_STEP} />
        </div>
      </Show>
      <Show when={project()}>{(p) => <CheckIns project={p()} outcome={props.id} rows={hiveWorkers()} held={projectWorkers.held()} open={checksOpen()} onOpenChange={setChecksOpen} />}</Show>
    </ExecEnvContext>
  );
  // Every part's tasks are in the one list above, each tagged with its part. This narrows it to one, and from a
  // part on its own, opens that part's page (its statement, and its own parts).
  const partLabel = () => (part() === SELF ? t("outcomes.part.none") : part() ? partTitle(part()) : t("outcomes.part.all"));
  const partFilter = () => (
    <Show when={!isOther() && parts().length}>
      <div class="pfl">
        <Menu>
          <MenuTrigger class="btn pfb" aria-label={t("outcomes.part.label", { part: partLabel() })}>
            <span class="one">{partLabel()}</span>
            <Ic i="i-down" class="ic s" />
          </MenuTrigger>
          <MenuContent class="pop upop pfm" side="bottom" align="start" sideOffset={4} collisionPadding={8}>
            <MenuRadioGroup value={part() || ALL} onValueChange={(v: string) => setPart(v === ALL ? "" : v)}>
              <MenuRadioItem class="mi pfi" value={ALL} label={t("outcomes.part.all")} closeOnSelect>
                <MenuItemIndicator class="pfx" keepMounted>
                  <Ic i="i-check" class="ic s" />
                </MenuItemIndicator>
                <span class="one">{t("outcomes.part.all")}</span>
                <span class="q num">{mine().length}</span>
              </MenuRadioItem>
              <MenuSeparator class="sep" />
              <For each={parts()} keyed={(p) => str(p.id)}>
                {(p) => (
                  <MenuRadioItem class="mi pfi" value={str(p().id)} label={str(p().title)} closeOnSelect>
                    <MenuItemIndicator class="pfx" keepMounted>
                      <Ic i="i-check" class="ic s" />
                    </MenuItemIndicator>
                    <span class="one">{str(p().title)}</span>
                    <span class="q num">{openIn(str(p().id))}</span>
                  </MenuRadioItem>
                )}
              </For>
              <Show when={openIn(props.id) > 0}>
                <MenuRadioItem class="mi pfi" value={SELF} label={t("outcomes.part.none")} closeOnSelect>
                  <MenuItemIndicator class="pfx" keepMounted>
                    <Ic i="i-check" class="ic s" />
                  </MenuItemIndicator>
                  <span class="one">{t("outcomes.part.none")}</span>
                  <span class="q num">{openIn(props.id)}</span>
                </MenuRadioItem>
              </Show>
            </MenuRadioGroup>
          </MenuContent>
        </Menu>
        <Show when={part() && part() !== SELF}>
          <button type="button" class="ln pfo" onClick={() => go({ project: project(), screen: { kind: "outcome", id: part() } })}>
            {t("outcomes.part.open")}
          </button>
        </Show>
      </div>
    </Show>
  );
  const statement = () => (
    <Show when={!isOther() && str(((o()?.statement ?? {}) as Row).text)}>{(text) => <LongText class="stm" text={text()} reset={props.id} foldHeight={80} slack={24} />}</Show>
  );
  const parked = () => o()?.state === "later";
  const outcomeMenu = (cls = "") => (
    <Show when={!isOther()}>
      <Menu
        onAction={(v) => {
          if (v === "copy") void copyEntityId("outcome", props.id);
          if (v === "rename") setForm("rename");
          if (v === "park") sendSaid("outcome.park", { outcome: props.id }, t("outcomes.couldnt.later"));
          if (v === "resume") sendSaid("outcome.resume", { outcome: props.id }, t("outcomes.couldnt.resume"));
          if (v === "close") {
            sendSaid("outcome.close", { outcome: props.id }, t("outcomes.couldnt.close"));
            // Closed: its screen and the tasks opened on it are stepped back over at once when the screen above is the
            // entry behind them (else written over), so Back never opens it again.
            const up = parent();
            const at = project();
            closeTo(up ? { project: at, screen: { kind: "outcome", id: str(up.id) } } : parentOf({ project: at, screen: { kind: "outcome", id: props.id } })!, (p) => p.project === at && p.screen.kind === "outcome" && p.screen.id === props.id);
          }
        }}
      >
        <MenuTrigger class={cls ? `ib omb ${cls}` : "ib omb"} aria-label={t("outcomes.w.more")}>
          <Ic i="i-more" />
        </MenuTrigger>
        <MenuContent class="pop upop" side="bottom" align="end" sideOffset={4} collisionPadding={8}>
          <MenuItem class="mi" value="rename">
            {t("outcomes.w.rename")}
          </MenuItem>
          <MenuItem class="mi" value="copy">
            {t("outcomes.copyOutcomeId")}
          </MenuItem>
          <MenuItem class="mi" value={parked() ? "resume" : "park"}>
            {parked() ? t("outcomes.resume") : t("outcomes.moveToLater")}
          </MenuItem>
          <MenuItem class="mi sep" value="close">
            {t("outcomes.w.close")}
          </MenuItem>
        </MenuContent>
      </Menu>
    </Show>
  );
  const inlineForm = () => (
    <Show when={!isOther() && form()}>
      <form
        class="adff omf"
        onSubmit={(e) => {
          e.preventDefault();
          // A title keeps the lines it was written in (each trimmed, empty ones dropped), never run together.
          const val = lines((e.currentTarget.elements.namedItem("title") as HTMLTextAreaElement).value);
          if (val) sendSaid("outcome.rename", { outcome: props.id, title: val }, t("outcomes.couldnt.rename"));
          setForm(null);
        }}
      >
        {/* A title can run to more than one line: Enter starts a new one, Cmd or Ctrl+Enter saves. */}
        <textarea
          class="fdi omt"
          name="title"
          rows={2}
          aria-label={t("outcomes.renameOutcome")}
          placeholder={t("outcomes.outcomeTitle")}
          value={title()}
          autofocus
          onKeyDown={(e) => {
            if (e.key === "Escape") setForm(null);
            else if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
              e.preventDefault();
              e.currentTarget.form?.requestSubmit();
            }
          }}
        />
        <button type="submit" class="btn pri">
          {t("outcomes.w.save")}
        </button>
        <button type="button" class="btn" onClick={() => setForm(null)}>
          {t("outcomes.w.cancel")}
        </button>
      </form>
    </Show>
  );
  const findBox = () => (
    <label class="srch">
      <Ic i="i-search" class="ic s" />
      <input type="search" autocorrect="off" spellcheck="false" aria-label={isOther() ? t("outcomes.find.inOther") : t("outcomes.find.inOutcome")} placeholder={t("outcomes.find.name")} value={find()} onInput={(e) => setFind(e.currentTarget.value)} />
    </label>
  );
  // The phone's Find: an icon in the bar that opens the field under it, focused, with a way to clear it.
  let drawerInput: HTMLInputElement | undefined;
  let findButton: HTMLButtonElement | undefined;
  /** Find folded away and emptied, the focus back on its icon rather than lost with the field. */
  const closeFind = () => {
    setFind("");
    setSearching(false);
    findButton?.focus();
  };
  const findToggle = () => (
    <button
      type="button"
      class="ib oc-fb"
      ref={(el) => (findButton = el)}
      aria-label={isOther() ? t("outcomes.find.inOther") : t("outcomes.find.inOutcome")}
      aria-pressed={findOpen() ? "true" : "false"}
      aria-controls={findOpen() ? "oc-srch" : undefined}
      onClick={() => {
        if (findOpen()) return closeFind();
        setSearching(true);
        // Drawn and focused inside the tap itself: iOS raises the keys only for a focus the tap makes, never one a frame
        // later (as PdfAdapter.tsx's Find, Sidebar.tsx's rename).
        flush();
        drawerInput?.focus();
      }}
    >
      <Ic i="i-search" />
    </button>
  );
  const findDrawer = () => (
    <Show when={findOpen()}>
      <div class="oc-srch-drawer" id="oc-srch">
        <label class="srch">
          <Ic i="i-search" class="ic s" />
          <input
            type="search"
            autocorrect="off"
            spellcheck="false"
            ref={(el) => (drawerInput = el)}
            aria-label={isOther() ? t("outcomes.find.inOther") : t("outcomes.find.inOutcome")}
            placeholder={t("outcomes.find.name")}
            value={find()}
            onInput={(e) => setFind(e.currentTarget.value)}
            onKeyDown={(e) => {
              if (e.key !== "Escape") return;
              e.preventDefault();
              closeFind();
            }}
          />
          <Show when={find()}>
            <button type="button" class="ib oc-clr" aria-label={t("outcomes.w.clear")} onClick={() => (setFind(""), drawerInput?.focus())}>
              <Ic i="i-x" />
            </button>
          </Show>
        </label>
      </div>
    </Show>
  );
  const key = () => (isOther() ? `${project() ?? ""}:${props.id}` : props.id);
  // Back from a task or a thread opened here finds the list where it was scrolled.
  const kept = keepListScroll(`outcome ${untrack(key)}`);
  return (
    <ScreenKey value={key}>
      <Switch>
        <Match when={phone() && opened()}>
          <div class="main s10e">
            <header class="pgh wrh">
              <ScreenTrail />
              {/* The bar names the screen; the task's own title heads the task under it (7.10). */}
              <div class="who wr">
                <h1>{t("outcomes.w.task")}</h1>
                <Show when={parseTaskTitle(str(task()?.title)).code}>{(c) => <span class="tk-code tk-bar-code">{c()}</span>}</Show>
              </div>
              <SyncChromeStatus />
              <CopyIdButton id={opened()!} kind="task" class="ib" />
              <TaskMenu id={opened()!} />
            </header>
            <SyncOfflineBar />
            <Show when={opened()} keyed>
              {(id) => (
                <ExecEnvContext value={execEnv}>
                  <TaskPanel id={id} row={shown()?.row} wide={false} onClose={() => openTask(null)} />
                </ExecEnvContext>
              )}
            </Show>
          </div>
        </Match>
        <Match when={phone()}>
          <div class="main nar s10e" ref={(el: HTMLDivElement) => kept(el)}>
            <header class="pgh wrh u-trail-h">
              <ScreenTrail shape={isOther() ? "inline" : "stacked"} />
              <h1 class={{ tt: true, who: true, "u-trail-who": true, "u-trail-fixed": isOther() }} tabindex="-1" title={title()}>
                {title()}
              </h1>
              <SyncChromeStatus />
              {findToggle()}
              {outcomeId("ib omc")}
              {outcomeMenu()}
            </header>
            {findDrawer()}
            <SyncOfflineBar />
            {cnt()}
            {inlineForm()}
            {statement()}
            {partFilter()}
            {groups()}
          </div>
        </Match>
        <Match when={opened()}>
          <div class="main s10e tko">
            <ScreenTrail shape="stacked" at={() => (besideList() ? listPlace() : null)} />
            <div class="mh lh omh">
              {/* Under 600px of pane this title is the task's (its own head is hidden): it takes the focus when the task
                  opens, and Escape on it closes the task, as on the task's own head. */}
              <h1
                class="tt"
                tabindex="-1"
                onKeyDown={(e) => {
                  if (e.key !== "Escape" || e.defaultPrevented) return;
                  e.preventDefault();
                  openTask(null);
                }}
              >
                <span class="ta">{title()}</span>
                <span class="tb">{parseTaskTitle(str(task()?.title)).title}</span>
              </h1>
              {/* Narrow, this header is the task's (its title, the task panel's own header hidden): its copy is the task's. */}
              <CopyIdButton id={opened()!} kind="task" class="ib omc tbc" />
              {outcomeId("ib omc tac")}
              {/* Narrow, the menu is the task's too (`tbm`, as its copy); wide, the outcome's own (`tam`). */}
              <TaskMenu id={opened()!} class="omb tbm" />
              {outcomeMenu("tam")}
              <SyncChromeStatus />
              {cnt()}
            </div>
            <SyncOfflineBar />
            {inlineForm()}
            <div class="sp">
              <div class="pn ls">
                {partFilter()}
                {groups()}
              </div>
              <div class="pn it">
                <Show when={opened()} keyed>
                  {(id) => (
                    <ExecEnvContext value={execEnv}>
                      <TaskPanel id={id} row={shown()?.row} wide onClose={() => openTask(null)} />
                    </ExecEnvContext>
                  )}
                </Show>
              </div>
            </div>
          </div>
        </Match>
        <Match when={true}>
          {/* The list alone fills the pane from gutter to gutter: a list beside a task has no measure of its own (ruling 25). */}
          <div class="main s10e ocl">
            <ScreenTrail shape="stacked" />
            <div class="mh omh" ref={(el: HTMLDivElement) => kept(el)}>
              <h1 class="tt" tabindex="-1">
                {title()}
              </h1>
              {findBox()}
              {outcomeId("ib omc")}
              {outcomeMenu()}
              <SyncChromeStatus />
              {cnt()}
            </div>
            <SyncOfflineBar />
            {inlineForm()}
            {statement()}
            {partFilter()}
            {groups()}
          </div>
        </Match>
      </Switch>
    </ScreenKey>
  );
}
