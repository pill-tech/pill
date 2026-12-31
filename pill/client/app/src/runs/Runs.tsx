// Routines (spec 7.11; Routines 3 to 7 and N6 of section 9). What runs without being asked: on a schedule, on an
// event, or when a watching program says so. Four screens in one pane, each on the pane's own width (ruling 4):
//
// - The list (`#/runs`, RoutineList.tsx): what needs a look, what is on and when each runs next, what is paused.
// - A routine's page (`#/runs/<routine>`): what is wrong if something is, the switch and the actions, a band that says
//   when it runs next and how it has been going; then its runs (RunLedger.tsx) beside what it is set to do. A narrow
//   pane shows one of the two at a time. Every fact the shipped page showed stays (the owner's point F): a value that is
//   not set is a word or its row is left out, never a dash (`words.ts`).
// - The form, made, copied or changed, with each refusal at its field; and for a new routine that runs programs, the
//   review step (N6): every program shown word for word in the script approval card (N4's, `asks/ReviewBlocks.tsx`),
//   whose "Approve and turn on" (on from the start, nothing to read first) is what sends `routine.create`.
//
// A thread a routine opens for itself is never among Threads or Discussions, so it is read here: its page lists them
// under Runs, headed "Threads", as the shipped page did (`RunThreads`, also the Assistant's).

import { For, Show, createEffect, createMemo, createRoot, createSignal, onCleanup, onSettled, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Json, Row } from "@pill/sync";
import { isMachine } from "@pill/sync";
import { go, openThread, phone, place } from "../route";
import { shownScreen } from "../shell/shownPlace";
import { onHubSwitch } from "../shell/hubSwitch";
import type { Place } from "../route";
import { hasFeature } from "../features";
import type { Above } from "../shell/breadcrumbs";
import { ScreenTrail } from "../shell/ScreenTrail";
import { uid, useAct } from "../settings/Form";
import { useWorkspaceZone } from "../settings/workspaceZone";
import { formatZone } from "../settings/zoneList";
import { link, status, useListLoaded, usePage, useRow, useRows, useRowsAnswered, useRowsLoaded, useRowsOf } from "../sync";
import { sendSaid } from "../shell/sendSaid";
import { hubExhaustion } from "../paging";
import { Ic, iso, str } from "../ui";
import { useModel } from "../model";
import { Picker } from "../thread/Picker";
import type { Choice } from "../thread/Picker";
import { hubCheckIn } from "../thread/messageable";
import { dragProps, refuseOurs } from "../attach/drag";
import { ThreadActions, restore, settleSaid, snoozedUntil, wakeLabel } from "../shell/settle";
import { closeSwipedRow, swipeable } from "../shell/swipe";
import { wakeNow } from "../shell/wake";
import { runsNow } from "../shell/grouping";
import { Page } from "../kit/Page";
import { PhoneFoot } from "../kit/PhoneFoot";
import { Btn, Chip } from "../kit/Button";
import { Empty, Fail, Live, Skeleton } from "../kit/States";
import { Seg, Toggle } from "../kit/Field";
import { Menu } from "../kit/Menu";
import { Confirm } from "../kit/Sheet";
import { toast } from "../kit/Toast";
import { ago } from "../kit/say";
import { Select } from "../Select";
import { ScriptCard, usePlaces } from "../asks/ReviewBlocks";
import { programsOf } from "../asks/sweepApprove";
import { failing, runsOf } from "./model";
import {
  CHECK_HINT,
  INTERPRETERS,
  REVIEW_NEXT,
  createArgs,
  doesLine,
  draftArgs,
  draftOf,
  draftSlots,
  listedRoutine,
  refusals,
  rotateHint,
  rotateLabel,
  rotates,
  runsOnOf,
  saveLabel,
  scheduleWords,
  targetOf,
  targetWords,
  toFix,
  turnOf,
} from "./target";
import type { Draft, ProgDraft, Refusal, Slot, Target, TargetKind } from "./target";
import { ACTORS, EVENTS, LEDGER_PAGE, eventWords, hubText, lastRun, noWake, outcome, pageSections, where } from "./words";
import type { Names, PageNames } from "./words";
import { KeyedFacts, PickRow, Section, Steps, asideId, hintId, invalid } from "./RoutineParts";
import { ActSheets, actLines, changeable, useActs, whySaid } from "./RoutineActs";
import { RoutineList } from "./RoutineList";
import { Ledger, RunScreen, routineStep, useThreadOf } from "./RunLedger";
import type { ThreadOf } from "./RunLedger";
import { Days, Interval, Preview, Times } from "./SchedulePicker";
import { bandNext, cadence, lands, standing, tally, tallyLabel, troubleFacts } from "./standing";
import type { Standing } from "./standing";
import "./runs2.css";
import { outcomeLabel, pickableOutcomes } from "../outcome/pickable";
import { dayWords, timeWords } from "../i18n/timeWords";
import { activeLocale } from "../i18n/store";
import { t, t as say } from "../i18n/t";
import "../i18n/catalogs/en/jobs";
import type { Key } from "../i18n/types";

/** When it runs, as the board writes it (`scheduleWords`, shared with an entity's hover card). */
export function when(r: Row): string {
  return scheduleWords(r.when);
}

/** A list that has not answered in this long did not load (ruling 30). */
const LOAD_MS = 8_000;

/** The words the screens name things by, from the device's copy: machines, places, projects, roles, connections. */
function useNames(): () => PageNames {
  const m = useModel();
  const nodes = useRows("node", () => ({ kind: "node", order: [{ field: "name" }] }));
  const roles = useRows("role", () => ({ kind: "role" }));
  const connections = useRows("connection", () => ({ kind: "connection" }));
  const byId = (rows: () => Row[]) => createMemo(() => new Map(rows().map((x) => [str(x.id), str(x.name) || str(x.title)])));
  const node = byId(nodes);
  const role = byId(roles);
  const conn = byId(connections);
  const plc = byId(m.places);
  const proj = byId(m.projects);
  return () => ({
    machine: (id) => node().get(id) || undefined,
    place: (id) => plc().get(id) || undefined,
    project: (id) => proj().get(id) || undefined,
    role: (id) => role().get(id) || undefined,
    connection: (id) => conn().get(id) || undefined,
  });
}

/** The list in the place shown. */
const listPlace = (): Place => ({ project: place().project, screen: { kind: "runs" } });
/**
 * To the list in place of a routine that is gone (removed, or never found): written over its entry, a step back when
 * the list is right behind it, so Back never opens it again.
 */
const toList = () => go(listPlace(), { replace: true });
/** The form is drawn in place over the list, with no address of its own: the way back to it. */
const listStep = (run: () => void): Above => ({ to: listPlace(), run });

/** Where a program runs, from the form's picker value, in words with a capital: "Any Mac", "Sam's Mac Studio". */
function runsOnWordsOf(v: string, scope: Row, n: Names): string {
  const w = where(runsOnOf(v), { scope }, n);
  return w.charAt(0).toUpperCase() + w.slice(1);
}


/** Whether a routine's runs go to threads it opens itself (a new one each run, or the same one kept): read from here, never listed with the member's threads. */
export function ownsThreads(r: Row): boolean {
  const k = targetOf(r.does)?.kind;
  return k === "new_thread" || k === "same_thread";
}

/**
 * The newest threads a routine opened, newest first, `n` of them (none when `routine` is null). A larger `n` is a
 * new list the worker has not answered yet: until it does, the threads already read stay (`loading` says so), so a
 * page of them never empties and takes the focus with it while the next is read.
 */
function useRunThreads(routine: () => string | null, n: () => number): { rows: () => Row[]; count: () => number; loading: () => boolean; hubMore: () => boolean; readMore: () => void } {
  // On a working set (Wave S3b) the threads routines opened are read a page at a time: once every one held is shown,
  // Show more reads the next page. A hub that narrows pages (Wave S3c, `threadsPageFilters`) is asked for this routine's
  // threads alone (`routinePage`); an older one is read through the `agent` bucket of the routine's project or Home's.
  const r = useRow("routine", routine);
  const filtered = () => status()?.threadsPageFilters === true;
  const page = usePage("threads", () => {
    if (filtered() || !routine() || !r()) return null;
    const project = str((r()?.scope as Row | undefined)?.project);
    return project ? { project, bucket: "agent" as const } : { homeOnly: true, bucket: "agent" as const };
  });
  const keys = useListLoaded(() => {
    const id = routine();
    return id ? { kind: "thread", where: { "origin.kind": "routine", "origin.routine": id }, order: [{ field: "created_rev", desc: true }], limit: n() } : null;
  });
  let held: { routine: string | null; keys: string[] } = { routine: null, keys: [] };
  const shown = () => {
    const k = keys();
    const id = routine();
    if (k !== undefined || held.routine !== id) held = { routine: id, keys: k ?? [] };
    return held.keys;
  };
  // The bucket holds every agent thread of the place, not only this routine's: a press that read on and brought none of
  // its threads ends the hub path for this routine on this line (`hubExhaustion`), and Show more goes.
  const target = () => `${link()}\u0000${routine() ?? ""}`;
  const spent = hubExhaustion();
  const [spentAt, setSpentAt] = createSignal("", { ownedWrite: true });
  const reading = createMemo(() => page.state().loading);
  createEffect(
    reading,
    (on) => {
      const k = untrack(target);
      if (spent.loading(k, on) !== "settle") return;
      // The rows a page brought land in the copy a moment after it is read.
      const t = setTimeout(() => {
        if (spent.settle(k, untrack(shown).length)) setSpentAt(k);
      }, 400);
      return () => clearTimeout(t);
    },
  );
  // This routine's threads alone, every state, of its project or Home's: Show more goes once every one the hub counts
  // is held.
  const routinePage = usePage(
    "threads",
    () => {
      if (!filtered() || !routine() || !r()) return null;
      const project = str((r()?.scope as Row | undefined)?.project);
      return { ...(project ? { project } : { homeOnly: true }), bucket: "all" as const, routine: routine()! };
    },
    { held: () => shown().length },
  );
  // `count`: how many the list holds, its rows still coming in or not.
  return {
    rows: useRowsOf("thread", shown),
    count: () => shown().length,
    loading: () => !!routine() && keys() === undefined,
    hubMore: () => (filtered() ? routinePage.hasMore() : spentAt() !== target() && page.hasMore()),
    readMore: () => {
      if (filtered()) return routinePage.more();
      spent.pressed(target(), shown().length);
      page.more();
    },
  };
}

export { failing, runsOf };

/** A time today by its clock, another day with its date. */
function stamp(at: number): string {
  const d = new Date(at);
  const today = d.toDateString() === new Date().toDateString();
  const clock = d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", hour12: false });
  const say = timeWords(activeLocale());
  return today ? clock : `${say ? dayWords(say, d, false) : d.toLocaleDateString("en-GB", { day: "numeric", month: "short" })} ${clock}`;
}

/** How many of a routine's threads it lists when open, and how many more each Show more adds. */
export const RUN_THREADS = 8;
export const MORE_THREADS = 16;

/** One of a routine's threads: running ones say so, it opens its thread, and it settles or snoozes as any thread does. */
function RunThread(props: { t: Row }): JSX.Element {
  const t = () => props.t;
  const wake = () => snoozedUntil(t(), wakeNow());
  const settled = () => t().state === "archived";
  // The row stays listed as its thread settles or comes back, Restore where Settle stood: left swiped, or still under
  // the finger, it closes, so letting go never undoes what just happened.
  let swiped: HTMLElement | undefined;
  createEffect(settled, (is, was) => {
    if (swiped && was !== undefined && is !== was) closeSwipedRow(swiped);
  });
  return (
    <li
      class="swr"
      data-held={settled() ? "settled" : wake() ? "snoozed" : undefined}
      {...dragProps(() => ({ kind: "thread", id: str(t().id), title: str(t().title) || say("jobs.screen.run") }))}
      ref={(li: HTMLLIElement) => {
        swiped = li;
        swipeable(li, { full: () => (settled() ? restore(str(t().id)) : settleSaid(str(t().id))) });
      }}
    >
      <button type="button" class="rtr" data-thread-id={str(t().id)} onClick={() => openThread(str(t().id), str(t().project) || null)}>
        {/* A run waiting in the queue for a slot is not running yet. */}
        <Show when={runsNow(t())}>
          <span class="run mv" role="img" aria-label={say("jobs.screen.runningNow")}>
            <i />
          </span>
        </Show>
        <span class="one">{str(t().title) || say("jobs.screen.run")}</span>
        <Show when={settled()}>
          <span class="q">{say("jobs.screen.settled")}</span>
        </Show>
        <Show when={!settled() && wake()} fallback={<Show when={!settled() && Number(t().last_at)}>{(at) => <span class="q num">{stamp(at() as number)}</span>}</Show>}>
          {(w) => (
            <span class="q num rwk">
              <Ic i="i-clock" class="ic s" />
              <span class="sr">{say("jobs.screen.snoozedUntil")} </span>
              {wakeLabel(w(), wakeNow())}
            </span>
          )}
        </Show>
      </button>
      <ThreadActions id={str(t().id)} project={str(t().project) || null} name={str(t().title) || say("jobs.screen.run")} wake={wake()} settled={settled()} />
    </li>
  );
}

/**
 * The threads a routine opened, newest first. For a routine that still opens its own, the newest is its Latest and
 * the rest its History; for one that now goes elsewhere, all of them are History. `RUN_THREADS` at first, then
 * `MORE_THREADS` more at each Show more, till every one is in: one more than shown is read to know there are more.
 * While the next page is read, the threads shown stay and so does Show more, the focus on it; the last page read,
 * Show more goes and the focus moves to the first thread it brought. Nothing at all before its first thread.
 * `class` joins the wrapper's (the Assistant's section); `heading` names the block "Threads" (a routine's page, under its runs).
 */
export function RunThreads(props: { routine: string; owns: boolean; class?: string; heading?: boolean }): JSX.Element {
  const [shown, setShown] = createSignal(RUN_THREADS);
  const read = useRunThreads(() => props.routine, () => shown() + 1);
  const threads = read.rows;
  const listed = () => threads().slice(0, shown());
  const more = () => read.loading() || read.count() > shown() || read.hubMore();
  // Show more pressed: how many were shown, the first new one's place. Once the last page is read and that thread
  // is in, the focus goes to it (Show more is gone); while there are more, it stays on Show more.
  let from: number | null = null;
  let box: HTMLDivElement | undefined;
  createEffect(
    () => (read.loading() ? -2 : more() ? -1 : listed().length),
    (n) => {
      if (n === -1) from = null;
      if (from === null || n <= from) return;
      const at = from;
      from = null;
      requestAnimationFrame(() => box?.querySelectorAll<HTMLElement>(".rtr")[at]?.focus());
    },
  );
  // One row or none, its thread's own as History's are: a run that starts while it is swiped open brings a new row, so
  // Settle never lands on a run that was not there when the finger went down.
  const latest = () => (props.owns ? listed().slice(0, 1) : []);
  const history = () => (props.owns ? listed().slice(1) : listed());
  const ids = { latest: uid("rtl"), history: uid("rth") };
  return (
    <Show when={listed().length}>
      <div class={props.class ? `rth ${props.class}` : "rth"} ref={(el: HTMLDivElement) => (box = el)}>
        <Show when={props.heading}>
          <h3 class="rt-th-h">{t("jobs.screen.threads")}</h3>
        </Show>
        <Show when={latest().length}>
          <p class="rtk" id={ids.latest}>
            {t("jobs.screen.latest")}
          </p>
          <ul class="rtu" aria-labelledby={ids.latest}>
            <For each={latest()} keyed={(t) => str(t.id)}>
              {(t) => <RunThread t={t()} />}
            </For>
          </ul>
        </Show>
        <Show when={history().length}>
          <p class="rtk" id={ids.history}>
            {t("jobs.screen.history")}
          </p>
          <ul class="rtu" aria-labelledby={ids.history}>
            <For each={history()} keyed={(t) => str(t.id)}>
              {(t) => <RunThread t={t()} />}
            </For>
          </ul>
        </Show>
        <Show when={more()}>
          <button
            type="button"
            class="rmo"
            aria-busy={read.loading() ? "true" : undefined}
            onClick={() => {
              if (read.loading()) return;
              from = listed().length;
              // Every thread held is shown: the hub's next page first (a working set).
              if (read.count() <= shown() && read.hubMore()) read.readMore();
              setShown(shown() + MORE_THREADS);
            }}
          >
            {t("jobs.screen.showMore")}
          </button>
        </Show>
      </div>
    </Show>
  );
}


// ------------------------------------------------------------------------------------------------- the screen

/** Home's list with every project's routines in it, as it was last left. */
const [everywhere, setEverywhere] = createSignal(false, { ownedWrite: true });

/** What the form is up for: a routine changed (`r`), one made as another is (`from`), or a new one; `at`: where it opens. */
interface Forming {
  r?: Row;
  from?: Row;
  at?: string;
}

/** `project`: the one it is shown in (App's `shownProject`; left out, the place's), as the Queue's. */
export function Runs(props: { project?: string | null } = {}): JSX.Element {
  const project = () => (props.project === undefined ? place().project : props.project);
  // "Try again" waits on the list again from the start: the copy answers it as soon as the connection is back (an equal
  // spec is the same read, so it is not sent twice).
  const [attempt, setAttempt] = createSignal(0);
  const routines = useRowsLoaded("routine", () => {
    attempt();
    return { kind: "routine", where: project() ? { "scope.project": project() } : ({} as Record<string, Json>) };
  });
  // Nothing else keeps the runs whole, so they come after the routines: until they have, a failing routine would read as
  // one that never ran, and stand under On (`ran`; with no network the device's copy answers just the same).
  const { rows: runs, answered: ran } = useRowsAnswered("run", () => ({ kind: "run" }));
  const byRoutine = createMemo(() => {
    const out = new Map<string, Row[]>();
    for (const x of runs()) {
      const key = str(x.routine);
      const at = out.get(key);
      if (at) at.push(x);
      else out.set(key, [x]);
    }
    for (const xs of out.values()) xs.sort((a, b) => Number(b.started) - Number(a.started));
    return out;
  });
  const names = useNames();
  const [forming, setForming] = createSignal<Forming | null>(null);
  // At Home, the routines outside projects.
  const shown = () => routines.rows().filter((r) => listedRoutine(r, project()));
  // Home may show every project's beside its own: only on a hub that offers it, and where a project has any.
  const m = useModel();
  const live = createMemo(() => new Set(m.projects().filter((p) => p.state !== "archived").map((p) => str(p.id))));
  const others = createMemo(() => (hasFeature("routines_ux_v2") && project() == null ? routines.rows().filter((r) => r.state !== "proposed" && live().has(str(((r.scope ?? {}) as Row).project))) : []));
  const listed = () => (others().length && everywhere() ? [...shown(), ...others()] : shown());
  const opened = () => {
    const s = shownScreen();
    return s.kind === "runs" && s.id ? s.id : null;
  };
  // The form closes when the address moves on (a routine opened, the list again).
  createEffect(opened, () => void setForming(null));
  const loaded = () => status()?.caughtUp === true && routines.loaded() && ran();
  const [late, setLate] = createSignal(false);
  createEffect(
    () => [attempt(), loaded()] as const,
    ([, done]) => {
      setLate(false);
      if (done) return;
      const t = setTimeout(() => setLate(true), LOAD_MS);
      return () => clearTimeout(t);
    },
  );
  const failed = () => late() && !loaded() && (listed().length === 0 || !ran());
  const retry = () => void setAttempt(attempt() + 1);
  return (
    <div class="main rt-host">
      <Show
        when={forming()}
        keyed
        fallback={
          <Show
            when={opened()}
            keyed
            fallback={
              <RoutineList
                project={project()}
                rows={listed()}
                runsOf={(id) => byRoutine().get(id) ?? []}
                names={names()}
                ran={ran()}
                loaded={loaded()}
                failed={failed()}
                retry={retry}
                make={() => setForming({})}
                edit={(r) => setForming({ r })}
                duplicate={(from) => setForming({ from })}
                everywhere={others().length ? everywhere() : null}
                setEverywhere={setEverywhere}
              />
            }
          >
            {(id) => (
              <RoutinePage
                id={id}
                routines={routines.rows()}
                runs={byRoutine().get(id) ?? []}
                ran={ran()}
                loaded={loaded()}
                failed={failed()}
                retry={retry}
                names={names()}
                edit={(r, at) => setForming({ r, at })}
                duplicate={(from) => setForming({ from })}
              />
            )}
          </Show>
        }
      >
        {(f) => <RoutineForm project={project()} r={f.r} from={f.from} at={f.at} done={() => setForming(null)} />}
      </Show>
    </div>
  );
}

// --------------------------------------------------------------------------------------------- Routines 4: the page

/** "Goes to" with the titles of what it names (a thread, a task, an outcome), as the shipped page said it. */
function useGoesTo(r: () => Row | undefined): { words: (x: Row) => string; tag: () => string; has: (id: string) => boolean } {
  const to = () => targetOf(r()?.does);
  const thread = useRow("thread", () => to()?.thread ?? null);
  const item = useRow("item", () => to()?.item ?? null);
  const outcome_ = useRow("outcome", () => to()?.outcome ?? null);
  const names = (id: string) => (id === to()?.thread ? str(thread()?.title) : id === to()?.item ? str(item()?.title) : id === to()?.outcome ? str(outcome_()?.title) : "");
  return {
    words: (x) => targetWords(targetOf(x.does), !!str(((x.scope ?? {}) as Row).project), names),
    // A task filed in an outcome put off for later waits there: said beside its name, as the pickers say it.
    tag: () => (outcome_()?.state === "later" ? t("jobs.screen.later") : ""),
    // A thread that is gone is said, never linked.
    has: (id) => id === to()?.thread && !!thread(),
  };
}

function RoutinePage(props: { id: string; routines: Row[]; runs: Row[]; ran: boolean; loaded: boolean; failed: boolean; retry: () => void; names: PageNames; edit: (r: Row, at?: string) => void; duplicate: (r: Row) => void }): JSX.Element {
  const r = () => (props.ran ? props.routines.find((x) => str(x.id) === props.id) : undefined);
  const [runOpen, setRunOpen] = createSignal<string | null>(null);
  const [ledgerShown, setLedgerShown] = createSignal(LEDGER_PAGE);
  return (
    <Show
      when={r()}
      fallback={
        <Page title={t("jobs.screen.routine")} layout="wide" class="rt-pane" trail={<ScreenTrail />}>
          <Show when={!props.failed} fallback={<Fail text={t("jobs.screen.notLoaded")} onRetry={props.retry} />}>
            <Show when={props.loaded} fallback={<Skeleton lines={6} />}>
              <Empty icon="i-rout" title={t("jobs.screen.notFound")} text={t("jobs.screen.notFoundText")} actions={<Btn onClick={toList}>{t("jobs.screen.backToRoutines")}</Btn>} />
            </Show>
          </Show>
        </Page>
      }
    >
      {(row) => {
        const threadOf = useThreadOf(row);
        const edit = (at?: string) => props.edit(row(), at);
        const again = () => void sendSaid("routine.run_now", { routine: props.id } as Record<string, Json>, t("jobs.screen.notRun"));
        return (
          <Show
            when={runOpen()}
            keyed
            fallback={<RoutineView r={row()} runs={props.runs} names={props.names} edit={edit} duplicate={() => props.duplicate(row())} push={setRunOpen} shown={ledgerShown} setShown={setLedgerShown} threadOf={threadOf} />}
          >
            {(run) => <RunScreen r={row()} run={run} names={props.names} back={() => setRunOpen(null)} threadOf={threadOf} edit={changeable(row()) ? edit : undefined} again={again} />}
          </Show>
        );
      }}
    </Show>
  );
}

interface ViewProps {
  r: Row;
  runs: Row[];
  names: PageNames;
  edit: (at?: string) => void;
  duplicate: () => void;
  push: (run: string) => void;
  shown: () => number;
  setShown: (n: number) => void;
  threadOf: ThreadOf;
}

function RoutineView(props: ViewProps): JSX.Element {
  const id = () => str(props.r.id);
  const goes = useGoesTo(() => props.r);
  const sections = createMemo(() => pageSections(props.r, { ...props.names, goesTo: goes.words, goesToTag: goes.tag, hasThread: goes.has }));
  const on = () => props.r.state === "on";
  const stands = createMemo(() => standing(props.r, props.runs, props.names));
  const [said, setSaid] = createSignal("");
  // A narrow pane shows its runs or its setup; a wide one both, side by side.
  const [tab, setTab] = createSignal<"runs" | "setup">("runs");
  const run = useAct("jobs.screen.notRun", (why) => hubText(why));
  const act = useAct("jobs.screen.notDone", (why) => hubText(why));
  const stayOnTest = () => void act.act("routine.test", { routine: id() }).then((ok) => ok && setSaid(t("jobs.screen.onTest")));
  const acts = useActs({ edit: () => props.edit(), duplicate: props.duplicate, stayOnTest, removed: toList });
  const busyId = uid("rt-busy");
  // While a run is going: what it is doing, beside the buttons ("Running the check").
  const going = () => (props.r.running ? outcome({ id: str(((props.r.running ?? {}) as Row).run), ended: null }, props.r, props.names).line : "");
  const turn = (v: boolean) => {
    setSaid(v ? t("jobs.screen.resumed") : t("jobs.screen.paused"));
    void sendSaid(v ? "routine.turn_on" : "routine.turn_off", { routine: id() } as Record<string, Json>, v ? t("jobs.screen.notResumed") : t("jobs.screen.notPaused"));
  };
  const runNow = () => {
    if (props.r.running) return toast(t("jobs.screen.running"));
    // Waiting on the hub: the button keeps the focus (K21) and a second press sends nothing.
    if (run.busy()) return;
    void run.act("routine.run_now", { routine: id() });
  };
  // A crashed watcher starts again when its routine is turned off and on: on only once off was taken, and said once
  // both were; a refusal of either is said on the page.
  const restart = async () => {
    if (act.busy()) return;
    if (!(await act.act("routine.turn_off", { routine: id() }))) return;
    if (await act.act("routine.turn_on", { routine: id() })) setSaid(t("jobs.screen.watcherRestarted"));
  };
  const ids = { trigger: uid("rt-s"), check: uid("rt-s"), script: uid("rt-s"), wakes: uid("rt-s"), limits: uid("rt-s"), runs: uid("rt-s"), says: uid("rt-s"), none: uid("rt-s") } as const;
  const buttons = () => (
    <div class="rt-acts">
      <Btn icon="i-play" onClick={runNow} aria-disabled={props.r.running || run.busy() ? "true" : undefined} aria-busy={run.busy() ? "true" : undefined} aria-describedby={props.r.running ? busyId : undefined}>
        {t("jobs.screen.runNow")}
      </Btn>
      <Show when={changeable(props.r)}>
        <Btn icon="i-edit" onClick={() => props.edit()}>
          {t("jobs.screen.edit")}
        </Btn>
      </Show>
      <Menu label={t("jobs.screen.more")} trigger={<Ic i="i-more" class="u-ic" />} align="end" items={actLines(props.r, "page")} onSelect={(v) => acts.press(v, props.r)} />
    </div>
  );
  const busy = () => (
    <Show when={going()}>
      <p class="rt-q rt-busy" id={busyId}>
        {going()}
      </p>
    </Show>
  );
  // What it is told is a section of its own, first: it is what the routine is for. When it runs next is the band's.
  const says = () => sections().find((s) => s.key === "wakes")?.rows.find((x) => x.value.kind === "quote");
  const setup = createMemo(() => sections().map((s) => ({ ...s, rows: s.rows.filter((x) => !(s.key === "wakes" && x.value.kind === "quote") && !(s.key === "trigger" && x.is === "next")) })));
  const used = () => setup().filter((s) => s.rows.length > 0);
  const unused = () => setup().filter((s) => !s.rows.length);
  return (
    <Page title={str(props.r.name) || t("jobs.screen.routine")} layout="wide" class="rt-pane rt-pg" trail={<ScreenTrail />}>
      <Show when={str(props.r.note).trim()}>
        <p class="rt-note">{str(props.r.note)}</p>
      </Show>
      <div class="rt-top">
        <Toggle label={t("jobs.screen.on")} checked={on()} onChange={turn} />
        <Show when={phone()} fallback={<>{busy()}{buttons()}</>}>
          {buttons()}
          {busy()}
        </Show>
      </div>
      <Live text={said()} />
      <Show when={run.why() || act.why()}>
        <p class="u-note fault" role="alert">
          <Ic i="i-fault" class="u-ic" />
          <span>{whySaid(run.why(), "jobs.screen.notRun") || whySaid(act.why(), "jobs.screen.notDone")}</span>
        </p>
      </Show>
      <Show when={stands().trouble}>
        <Trouble r={props.r} s={stands()} runs={props.runs} names={props.names} resume={() => turn(true)} restart={() => void restart()} edit={changeable(props.r) ? props.edit : undefined} />
      </Show>
      <Band r={props.r} runs={props.runs} names={props.names} off={stands().word} />
      <div class="rt-tabs">
        <Seg label={t("jobs.screen.show")} value={tab()} options={[{ value: "runs", name: t("jobs.screen.runs") }, { value: "setup", name: t("jobs.screen.setup") }]} onChange={setTab} />
      </div>
      <div class="rt-cols" data-tab={tab()}>
        <section class="u-sec rt-sec rt-col-runs" data-sec="runs" aria-labelledby={ids.runs}>
          <h2 id={ids.runs}>{t("jobs.screen.runs")}</h2>
          <Ledger r={props.r} names={props.names} push={props.push} shown={props.shown} setShown={props.setShown} threadOf={props.threadOf} again={runNow} />
          <RunThreads routine={id()} owns={ownsThreads(props.r)} class="rt-threads" heading />
        </section>
        <div class="rt-col-setup">
          <Show when={says()}>
            {(s) => (
              <section class="u-sec rt-sec" data-sec="says" aria-labelledby={ids.says}>
                <h2 id={ids.says}>{t("jobs.screen.instructions")}</h2>
                <Said text={(s().value as { text?: string }).text ?? ""} />
              </section>
            )}
          </Show>
          {/* Keyed by section: a routine that changes under the page (a run, the watcher) keeps what is open in it. */}
          <For each={used()} keyed={(s) => s.key}>
            {(s) => <Section section={s()} id={ids[s().key]} open={(t) => openThread(t, str(((props.r.scope ?? {}) as Row).project) || null)} />}
          </For>
          <Show when={unused().length}>
            <section class="u-sec rt-sec" data-sec="none" aria-labelledby={ids.none}>
              <h2 id={ids.none}>{t("jobs.screen.notUsed")}</h2>
              <KeyedFacts items={unused()} key={(s) => s.title} value={(s) => <>{NOT_USED[s().key]?.(props.r) ?? t("jobs.screen.unused.none")}</>} label={t("jobs.screen.notUsed")} />
            </section>
          </Show>
        </div>
      </div>
      <ActSheets asking={acts.asking()} now={() => props.r} names={props.names} close={acts.close} removed={acts.removed} quiet />
    </Page>
  );
}

/** What a part of the setup that holds nothing comes to, as a token: nobody woken, or only when its script fails. */
const NOT_USED: Partial<Record<string, (r: Row) => string>> = {
  check: () => t("jobs.screen.unused.check"),
  script: () => t("jobs.screen.unused.none"),
  wakes: (r) => ((noWake(r)?.length ?? 0) > 1 ? t("jobs.screen.unused.ifFails") : t("jobs.screen.unused.nobody")),
};

/** What an agent is told, whole when short; a long one folds at ten lines, opened by its own button. */
function Said(props: { text: string }): JSX.Element {
  const [open, setOpen] = createSignal(false);
  const long = () => props.text.length > 700 || props.text.split("\n").length > 12;
  return (
    <div class="rt-said">
      <blockquote class="rt-say" data-cut={long() && !open() ? "" : undefined}>
        {props.text}
      </blockquote>
      <Show when={long()}>
        <Btn kind="quiet" aria-expanded={open() ? "true" : "false"} onClick={() => setOpen(!open())}>
          {open() ? t("jobs.screen.showLess") : t("jobs.screen.showAll")}
        </Btn>
      </Show>
    </div>
  );
}

/**
 * What is wrong, over everything else: the word, how many in a row and since when, the error's first line, and the one
 * press that answers it. On test and waiting are said here too: a routine that does nothing is never quiet about it.
 */
function Trouble(props: { r: Row; s: Standing; runs: Row[]; names: Names; resume: () => void; restart: () => void; edit?: (at?: string) => void }): JSX.Element {
  const s = () => props.s;
  const facts = () => troubleFacts(props.r, s());
  // The program its last failure stopped at, to change it from here.
  const part = () => {
    const last = props.runs.find((x) => x.ended && x.result === "failed" && x.infra !== true);
    const stage = str(((last?.outcome ?? {}) as Row).stage);
    return stage === "gate" ? "check" : stage === "script" ? "script" : "";
  };
  return (
    <section class="rt-trouble" data-trouble={s().trouble ?? undefined} role="status" aria-label={s().word}>
      <Ic i={s().fault ? "i-fault" : s().trouble === "held" ? "i-pause" : "i-pass"} class="u-ic" />
      <div class="rt-trouble-t">
        <p class="rt-trouble-h">
          <b>{s().word}</b>
          <span class="rt-facts rt-q num">
            <For each={facts()}>{(f) => <span>{iso(f)}</span>}</For>
          </span>
        </p>
        <Show when={s().error}>
          <p class="rt-trouble-e">{s().error.split("\n")[0]}</p>
        </Show>
      </div>
      <div class="rt-acts">
        <Show when={part() && props.edit && s().fault && s().trouble !== "crashed"}>
          <Btn icon="i-edit" onClick={() => props.edit!(part())}>
            {part() === "check" ? t("jobs.screen.editCheck") : t("jobs.screen.editScript")}
          </Btn>
        </Show>
        <Show when={s().trouble === "crashed"}>
          <Btn icon="i-power" onClick={props.restart}>
            {t("jobs.screen.restartWatcher")}
          </Btn>
        </Show>
        <Show when={s().trouble === "stopped" || s().trouble === "testing"}>
          <Btn icon="i-power" onClick={props.resume}>
            {t("jobs.screen.resume")}
          </Btn>
        </Show>
      </div>
    </section>
  );
}

/** What some of the newest runs came to: "2 failed". */
const tallied = (x: { n: number; word: string }): string => t("jobs.screen.tally", { n: x.n, word: x.word });

/** The band: when it runs next, how its last run went, what the newest runs came to. */
function Band(props: { r: Row; runs: Row[]; names: Names; off: string }): JSX.Element {
  const next = () => bandNext(props.r, props.names);
  const last = () => lastRun(props.r, props.runs, props.names);
  const ended = () => props.runs.filter((x) => x.ended).slice(0, LEDGER_PAGE);
  const came = () => tally(ended(), props.r, props.names);
  return (
    <dl class="rt-band">
      <div>
        <dt>{t("jobs.screen.nextRun")}</dt>
        <dd class="num">{iso(next().word)}</dd>
        <dd class="rt-q num">{iso(next().sub || (props.r.state === "off" ? props.off : cadence(props.r)))}</dd>
      </div>
      <div>
        <dt>{t("jobs.screen.lastRun")}</dt>
        <dd>{last().word}</dd>
        <Show when={last().started && !props.r.running}>
          <dd class="rt-q num">{iso(ago(last().started))}</dd>
        </Show>
      </div>
      {/* One run is the last run, said already. */}
      <Show when={ended().length > 1 && came().length}>
        <div>
          <dt>{iso(tallyLabel(ended().length))}</dt>
          <dd class="num">{iso(tallied(came()[0]!))}</dd>
          <Show when={came().length > 1}>
            <dd class="rt-q num">{iso(came().slice(1).map(tallied).join(" \u00b7 "))}</dd>
          </Show>
        </div>
      </Show>
    </dl>
  );
}

// ------------------------------------------------------------------------------------- Routines 7: the form, and N6

/** Where a project's routine can send each run, in the form's order. */
const PROJECT_TARGETS = [
  ["same_task", "jobs.screen.to.sameTask"],
  ["task", "jobs.screen.to.task"],
  ["thread", "jobs.screen.to.discussion"],
  ["same_thread", "jobs.screen.to.sameDiscussion"],
  ["new_thread", "jobs.screen.to.newDiscussion"],
  ["new_task", "jobs.screen.to.newTask"],
] as const satisfies ReadonlyArray<readonly [TargetKind, Key]>;

const SLOT_NAME = { watcher: "jobs.screen.slot.watcher", check: "jobs.screen.slot.check", script: "jobs.screen.slot.script" } as const satisfies Record<Slot, Key>;

// ---- The form's fields: components, so a value is a lazy prop and a keystroke never draws a field again ----

/** What every field of one form shares: its ids and its refusals. */
interface FormCtx {
  idOf: (fid: string) => string;
  err: (fid: string) => string | undefined;
}

/**
 * Sets `aria-invalid` and adds the refusal's line to `aria-describedby` on the control inside `box` (a switch or a
 * picker the kit draws, which takes neither as a prop), and takes them off again when the refusal goes. Where the
 * refusal is said in the hint's own place (`keep`: a picker with a hint, such as "Runs on"), the line is the hint's,
 * and it stays described by it with no refusal (Review 2, Minor 1).
 */
function markInvalid(box: () => HTMLElement | undefined, error: () => string | undefined, line: () => string, control: string, keep?: () => boolean): void {
  createEffect(
    () => [box(), error()] as const,
    ([el, e]) => {
      const c = el?.querySelector<HTMLElement>(control);
      if (!c) return;
      const by = (c.getAttribute("aria-describedby") ?? "").split(/\s+/).filter((x) => x && x !== line());
      if (e) {
        c.setAttribute("aria-invalid", "true");
        c.setAttribute("aria-describedby", [...by, line()].join(" "));
      } else {
        c.removeAttribute("aria-invalid");
        const rest = keep?.() ? [...by, line()] : by;
        if (rest.length) c.setAttribute("aria-describedby", rest.join(" "));
        else c.removeAttribute("aria-describedby");
      }
    },
  );
}

/** A typed field: one line or several, its hint, or its refusal in the hint's place. */
function TextField(props: {
  ctx: FormCtx;
  fid: string;
  label: string;
  value: string;
  onInput: (v: string) => void;
  hint?: string;
  placeholder?: string;
  mono?: boolean;
  multiline?: number;
  type?: "text" | "number";
  narrow?: boolean;
}): JSX.Element {
  const id = () => props.ctx.idOf(props.fid);
  const error = () => props.ctx.err(props.fid);
  const described = () => (props.hint || error() ? hintId(id()) : undefined);
  return (
    <PickRow id={id()} label={props.label} hint={props.hint} error={error()} class={props.narrow ? "rt-narrow" : undefined}>
      <div data-field={props.fid} class="rt-ctl">
        <Show
          when={props.multiline}
          fallback={
            <input
              id={id()}
              class={props.mono ? "u-input mono" : "u-input"}
              type={props.type ?? "text"}
              inputmode={props.type === "number" ? "numeric" : undefined}
              value={props.value}
              placeholder={props.placeholder}
              autocorrect="off"
              spellcheck="false"
              autocomplete="off"
              aria-describedby={described()}
              aria-invalid={invalid(error())}
              onInput={(e) => props.onInput(e.currentTarget.value)}
            />
          }
        >
          <textarea
            id={id()}
            class={props.mono ? "u-input mono" : "u-input"}
            rows={props.multiline}
            value={props.value}
            placeholder={props.placeholder}
            autocorrect={props.mono ? "off" : undefined}
            spellcheck="false"
            aria-describedby={described()}
            aria-invalid={invalid(error())}
            {...refuseOurs()}
            onInput={(e) => props.onInput(e.currentTarget.value)}
          />
        </Show>
      </div>
    </PickRow>
  );
}

/** One value from a list: the native select (ruling 41). A saved value the list no longer offers is named by `missing`. */
function PickField(props: {
  ctx: FormCtx;
  fid: string;
  label: string;
  value: string;
  options: ReadonlyArray<{ value: string; name: string }>;
  onChange: (v: string) => void;
  hint?: string;
  none?: string;
  placeholder?: string;
  missing?: (value: string) => string;
}): JSX.Element {
  const id = () => props.ctx.idOf(props.fid);
  const error = () => props.ctx.err(props.fid);
  const gone = () => {
    const v = props.value;
    if (!v || props.none || props.options.some((o) => o.value === v)) return undefined;
    return { value: v, name: props.missing?.(v) || t("jobs.screen.notOffered") };
  };
  let box: HTMLDivElement | undefined;
  const [el, setEl] = createSignal<HTMLDivElement | undefined>(undefined);
  markInvalid(el, error, () => hintId(id()), "select", () => !!props.hint);
  return (
    <PickRow id={id()} label={props.label} hint={props.hint} error={error()}>
      <div
        data-field={props.fid}
        class="rt-ctl"
        ref={(x: HTMLDivElement) => {
          box = x;
          setEl(box);
        }}
      >
        <Select
          id={id()}
          value={props.value}
          options={props.options}
          none={props.none}
          placeholder={props.placeholder}
          missing={gone()}
          aria-describedby={props.hint && !error() ? hintId(id()) : undefined}
          fault={!!error()}
          onChange={(v) => props.onChange(v)}
        />
      </div>
    </PickRow>
  );
}

/** A choice of two or three parts that fit on a line: the kit's segmented control. */
function SegField<T extends string>(props: { ctx: FormCtx; fid: string; label: string; value: T; options: ReadonlyArray<{ value: T; name: string }>; onChange: (v: T) => void; hint?: string }): JSX.Element {
  return (
    <PickRow id={props.ctx.idOf(props.fid)} label={props.label} hint={props.hint} group>
      <div data-field={props.fid} class="rt-ctl rt-segs">
        <Seg label={props.label} value={props.value} options={props.options} onChange={props.onChange} />
      </div>
    </PickRow>
  );
}

/** A section of the form: its head, then its fields. */
function FormSec(props: { title: string; sec: string; children: JSX.Element }): JSX.Element {
  return (
    <section class="u-sec rt-fsec" data-sec={props.sec} aria-label={props.title}>
      <h2>{props.title}</h2>
      <div class="rt-form">{props.children}</div>
    </section>
  );
}

/** One program's editor: the same for the watcher, the check and the script. */
function ProgEditor(props: { ctx: FormCtx; slot: Slot; prog: ProgDraft; set: (patch: Partial<ProgDraft>) => void; machines: ReadonlyArray<{ value: string; name: string }>; machine: (value: string) => string }): JSX.Element {
  const interpreters = () => {
    const now = props.prog.interpreter;
    const known: string[] = [...INTERPRETERS];
    return [...(now && !known.includes(now) ? [now] : []), ...known].map((x) => ({ value: x, name: x }));
  };
  const f = (key: string) => `${props.slot}.${key}`;
  return (
    <div class="rt-prog" data-slot={props.slot}>
      <SegField ctx={props.ctx} fid={f("kind")} label={t("jobs.screen.kind")} value={props.prog.kind} options={[{ value: "inline", name: t("jobs.screen.slot.script") }, { value: "argv", name: t("jobs.screen.program") }]} onChange={(v) => props.set({ kind: v })} />
      <Show
        when={props.prog.kind === "inline"}
        fallback={
          <>
            <TextField ctx={props.ctx} fid={f("program")} label={t("jobs.screen.program")} value={props.prog.program} onInput={(v) => props.set({ program: v })} hint={t("jobs.screen.programHint")} placeholder="/usr/local/bin/backup" mono />
            <TextField ctx={props.ctx} fid={f("args")} label={t("jobs.screen.arguments")} value={props.prog.args} onInput={(v) => props.set({ args: v })} hint={t("jobs.screen.argumentsHint")} mono multiline={4} />
            <TextField ctx={props.ctx} fid={f("cwd")} label={t("jobs.screen.folder")} value={props.prog.cwd} onInput={(v) => props.set({ cwd: v })} placeholder={t("jobs.screen.ownFolder")} mono />
          </>
        }
      >
        <PickField ctx={props.ctx} fid={f("interpreter")} label={t("jobs.screen.writtenIn")} value={props.prog.interpreter} options={interpreters()} onChange={(v) => props.set({ interpreter: v })} />
        <TextField ctx={props.ctx} fid={f("content")} label={t(SLOT_NAME[props.slot])} value={props.prog.content} onInput={(v) => props.set({ content: v })} hint={t("jobs.screen.scriptHint")} placeholder="#!/usr/bin/env bash" mono multiline={10} />
      </Show>
      <PickField ctx={props.ctx} fid={f("runsOn")} label={t("jobs.screen.runsOn")} value={props.prog.runsOn} options={props.machines} missing={props.machine} onChange={(v) => props.set({ runsOn: v })} hint={t("jobs.screen.runsOnHint")} />
      <TextField ctx={props.ctx} fid={f("canRead")} label={t("jobs.screen.canRead")} value={props.prog.canRead} onInput={(v) => props.set({ canRead: v })} hint={t("jobs.screen.canReadHint")} placeholder="REPORT_TOKEN" mono />
      <Show when={props.slot !== "watcher"}>
        <TextField ctx={props.ctx} fid={f("stopAfter")} label={t("jobs.screen.stopAfter")} value={props.prog.stopAfter} onInput={(v) => props.set({ stopAfter: v })} hint={t("jobs.screen.stopAfterHint")} placeholder={props.slot === "check" ? "30" : "60"} type="number" narrow />
      </Show>
    </div>
  );
}

/** How an event or a watcher waits for more, and what comes meanwhile. */
function WaitRows(props: { ctx: FormCtx; what: "event" | "line"; wait: string; join: boolean; set: (patch: Partial<Draft>) => void }): JSX.Element {
  return (
    <>
      <TextField ctx={props.ctx} fid="wait" label={t("jobs.screen.wait")} value={props.wait} onInput={(v) => props.set({ wait: v })} hint={props.what === "event" ? t("jobs.screen.waitEvent") : t("jobs.screen.waitLine")} placeholder="5" type="number" narrow />
      <SegField
        ctx={props.ctx}
        fid="join"
        label={t("jobs.screen.meanwhile")}
        value={props.join ? "join" : "drop"}
        options={[{ value: "join", name: t("jobs.screen.joinRuns") }, { value: "drop", name: t("jobs.screen.dropRest") }]}
        onChange={(v) => props.set({ join: v === "join" })}
      />
    </>
  );
}

/** A form left with changes in it, kept until the app closes: opened again, it goes on from them. */
interface Kept {
  d: Draft;
  target: Target;
  choice: Choice;
}
/** `start`: what each opened with, so one is never put over a routine that has been changed elsewhere since. */
const keptForms = new Map<string, Kept & { start: string }>();
/** Which hub's forms these are: another hub's are none of them, one still open as the app moves to it neither. */
let keptFor = 0;
onHubSwitch(() => {
  keptFor++;
  keptForms.clear();
  setEverywhere(false);
});
// The same hub no longer offering it, wherever the app is then: neither is there again should it be offered later. Not
// before a hub has said what it offers.
if (typeof window !== "undefined")
  createRoot(() =>
    createEffect(
      () => !!status()?.features && !hasFeature("routines_ux_v2"),
      (gone) => {
        if (!gone) return;
        keptForms.clear();
        setEverywhere(false);
      },
    ),
  );

/** What a run does, as the form's one choice: the draft's two switches, never both off. */
type Does = "agent" | "script" | "both";
const doesOf = (d: Draft): Does => (d.script ? (d.wake ? "both" : "script") : "agent");

/**
 * A routine made (`routine.create`), made as another is (`from`) or changed (`routine.update`). What a person has in
 * mind comes first: its name, what it does and is told, when; then what few set: a check, its limit. A refused save puts
 * each refusal under its field, counts them in the foot and moves the focus to the first. A new routine that runs
 * programs goes on to the review step, whose "Approve and turn on" is what sends `routine.create`.
 *
 * On a hub that offers it (`feat:routines_ux_v2`) nothing typed is lost by leaving: Cancel and Back ask once there are
 * changes, and a form left any other way (another routine opened, the sidebar) is kept and goes on where it was.
 * Elsewhere Cancel closes it, and nothing is kept or read back.
 */
function RoutineForm(props: { r?: Row; from?: Row; at?: string; project?: string | null; done: () => void }): JSX.Element {
  // The routine as it was when the form opened: what the form starts from. `base`: it, or the one this is made as.
  const r = untrack(() => props.r);
  const base = r ?? untrack(() => props.from);
  const does = (base?.does ?? {}) as Row;
  const settings = (base?.settings ?? {}) as Row;
  // A copy keeps the note its page shows; a change leaves it where it is.
  const note = r ? "" : str(base?.note);
  // A new one is made in the project its screen is shown in (`Runs`'s), never the place a move is on its way to.
  const project = () => (base ? str(((base.scope ?? {}) as Row).project) : props.project === undefined ? place().project : props.project) || null;
  const first = targetOf(does) ?? { kind: "new_thread" as TargetKind };
  const start: Kept = {
    d: { ...draftOf(base), ...(base && !r ? { name: untrack(() => t("jobs.screen.copyName", { name: str(base.name) })) } : {}) },
    target: first,
    choice: {
      model: str(does.model) || null,
      harness: str(does.harness) || null,
      effort: str(does.effort) || null,
      speed: str(does.speed) || null,
      place: str(settings.place) || null,
      target: str(settings.target) || null,
    },
  };
  const key = r ? `change:${str(r.id)}` : base ? `copy:${str(base.id)}` : `new:${untrack(project) ?? ""}`;
  const opened = JSON.stringify(start);
  const keeps = () => hasFeature("routines_ux_v2");
  const hub = keptFor;
  const held = untrack(keeps) ? keptForms.get(key) : undefined;
  const was = held?.start === opened ? held : undefined;
  const from: Kept = was ?? start;
  const [d, setD] = createSignal<Draft>(from.d);
  const [restored, setRestored] = createSignal(!!was);
  const set = (patch: Partial<Draft>) => setD((x) => ({ ...x, ...patch }));
  const setProg = (slot: Slot, patch: Partial<ProgDraft>) => setD((x) => (slot === "watcher" ? { ...x, watcher: { ...x.watcher, ...patch } } : slot === "check" ? { ...x, gate: { ...x.gate, ...patch } } : { ...x, prog: { ...x.prog, ...patch } }));
  const [target, setTarget] = createSignal<Target>(from.target);
  // Outside a project, a thread it was set to turn in is kept unless another choice is made here.
  const named = first.kind === "thread" ? first.thread : undefined;
  const namedRow = useRow("thread", () => (named && !project() ? named : null));
  const [choice, setChoice] = createSignal<Choice>(from.choice);
  // Whether anything differs from what it opened with; once saved or let go of, nothing is kept.
  const now = (): Kept => ({ d: d(), target: target(), choice: choice() });
  const dirty = createMemo(() => JSON.stringify(now()) !== opened);
  let settled = false;
  const [leaving, setLeaving] = createSignal(false);
  const finish = () => {
    settled = true;
    keptForms.delete(key);
    props.done();
  };
  const leave = () => (keeps() && dirty() ? setLeaving(true) : finish());
  // What the form is drawn over: the page of the routine it is about, which its trail then names, else the list. Left
  // from the review step, it asks as the form does.
  const shownId = untrack(() => {
    const s = shownScreen();
    return s.kind === "runs" ? (s.id ?? null) : null;
  });
  const up = () => {
    setReviewing(false);
    leave();
  };
  const over = (): Above => (base && shownId === str(base.id) ? routineStep(base, up) : listStep(up));
  onCleanup(() => {
    if (settled) return;
    if (hub !== keptFor) return;
    if (untrack(keeps) && untrack(dirty)) keptForms.set(key, { ...untrack(now), start: opened });
    else keptForms.delete(key);
  });
  const startOver = () => {
    setD(start.d);
    setTarget(start.target);
    setChoice(start.choice);
    setRestored(false);
  };
  // A refusal the hub gives that the form did not foresee: word for word ("the check" for its "gate").
  const { why, busy, act, setWhy } = useAct(r ? "jobs.screen.notSaved" : "jobs.screen.notMade", (reason) => hubText(reason));
  const [tried, setTried] = createSignal(false);
  const [reviewing, setReviewing] = createSignal(false);
  const id = uid("rtf");
  const names = useNames();
  // The one zone every routine's times are read in, said beside them; it is set in Settings, General.
  const zone = useWorkspaceZone();
  let form: HTMLDivElement | undefined;

  // A project's tasks, outcomes and discussions with Hive, for the pickers.
  const hive = useRows("role", () => (project() ? { kind: "role", where: { "scope.project": project()!, project_role: "hive" } } : null));
  const discussions = useRows("thread", () => {
    const p = project();
    const role = str(hive()[0]?.id);
    return p && role ? { kind: "thread", where: { project: p, role }, order: [{ field: "last_at", desc: true }] } : null;
  });
  const items = useRows("item", () => (project() ? { kind: "item", where: { project: project()! }, order: [{ field: "created_rev", desc: true }] } : null));
  // On a working set (Wave S3b) the chosen project's open tasks are read a page at a time, for a routine's task target.
  usePage("items", () => (project() ? { project: project()! } : null));
  const outcomes = useRows("outcome", () => (project() ? { kind: "outcome", where: { project: project()! }, order: [{ field: "rank" }, { field: "created_rev" }] } : null));
  const nodes = useRows("node", () => ({ kind: "node", order: [{ field: "name" }] }));
  const live = (t: Row) => {
    const origin = (t.origin ?? {}) as Row;
    if (str(origin.kind) === "routine" || hubCheckIn(origin.hidden)) return false;
    return str(t.state) !== "archived" && str(((t.parent ?? {}) as Row).as) !== "helper";
  };
  const threadOptions = createMemo(() => discussions().filter(live).map((x) => ({ value: str(x.id), name: str(x.title) || t("jobs.screen.untitledDiscussion") })));
  const itemOptions = createMemo(() => items().filter((i) => str(i.state) !== "dropped").map((i) => ({ value: str(i.id), name: str(i.title) })));
  // The open outcomes, then those put off for later (each said so); never a settled one.
  const outcomeOptions = createMemo(() => pickableOutcomes(outcomes()).map((o) => ({ value: str(o.id), name: outcomeLabel(str(o.title), o.state) })));
  const machines = createMemo(() => [
    { value: "default", name: runsOnWordsOf("default", project() ? { kind: "project", project: project()! } : { kind: "workspace" }, names()) },
    ...nodes()
      .filter(isMachine)
      .map((n) => ({ value: `node:${str(n.id)}`, name: str(n.name) || t("jobs.screen.aMachine") })),
    { value: "kind:mac", name: t("jobs.screen.anyMac") },
    { value: "kind:linux", name: t("jobs.screen.anyLinux") },
  ]);

  const pickKind = (kind: TargetKind) =>
    setTarget((t) => (kind === "thread" && !project() ? { kind, thread: named } : { kind, outcome: kind === "new_task" || kind === "same_task" ? t.outcome : undefined }));

  const found = createMemo(() => refusals(d(), { target: target(), inProject: !!project(), creating: !r }));
  const shownRefusals = () => (tried() ? found() : []);
  const err = (field: string) => shownRefusals().find((x) => x.field === field)?.text;
  const foot = () => shownRefusals().find((x) => x.field === "foot")?.text;

  /** The wire's arguments for the form as it stands. */
  const args = () => {
    const c = choice();
    const turn = turnOf(target(), c, base ?? null, !!project());
    // Settings as they were, with where its threads run as chosen here.
    const kept: Row = { ...settings };
    if (!project()) {
      delete kept.place;
      delete kept.target;
      if (c.place) kept.place = c.place;
      if (c.target) kept.target = c.target;
    }
    return draftArgs(d(), turn, kept, base ?? null);
  };

  /** Focus on the first refused field on the page (or the foot's alert, for a refusal of the whole). */
  const focusFirst = (list: Refusal[]) =>
    requestAnimationFrame(() => {
      if (!form) return;
      const at = list
        .filter((x) => x.field !== "foot")
        .map((x) => form!.querySelector<HTMLElement>(`[data-field="${CSS.escape(x.field)}"]`))
        .filter((x): x is HTMLElement => !!x)
        .sort((a, b) => (a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING ? -1 : 1))[0];
      const control = at ? at.querySelector<HTMLElement>("input, textarea, select, button:not([disabled]), [role=switch], [role=radio]") : (form.closest(".u-page") ?? form).querySelector<HTMLElement>(".rt-foot [role=alert]");
      control?.focus();
      control?.scrollIntoView?.({ block: "center" });
    });

  /** `resume`: a paused routine, or one on test, goes back on its schedule once its changes are in. */
  const save = async (resume = false) => {
    // A press while the last one is out sends nothing: two quick presses never make two routines.
    if (busy()) return;
    setWhy("");
    const list = found();
    if (list.length) {
      setTried(true);
      focusFirst(list);
      return;
    }
    // A new routine that runs programs: the member reviews them first (N6).
    if (!r && draftSlots(d()).length) return void setReviewing(true);
    const a = args();
    const ok = r
      ? await act("routine.update", { routine: str(r.id), name: a.name, when: a.when, does: a.does, settings: a.settings, gate: a.gate })
      : await act("routine.create", createArgs(a, scope(), note));
    if (!ok) return;
    // Made from another's page: said, as that page does not show it.
    if (!r && base) toast({ text: t("jobs.screen.made"), subtitle: a.name });
    if (r && resume) void sendSaid("routine.turn_on", { routine: str(r.id) } as Record<string, Json>, t("jobs.screen.savedNotResumed"));
    finish();
  };

  const ctx: FormCtx = { idOf: (fid) => `${id}-${fid.replace(/\./g, "-")}`, err };
  const scope = (): Row => (project() ? { kind: "project", project: project()! } : { kind: "workspace" });
  /** A machine the form does not offer (a place, a kind it has no row for), named, never its wire value. */
  const machine = (v: string) => runsOnWordsOf(v, scope(), names());

  // Opened at one part (a failed run's "Edit check"): that part in sight, its program under the caret.
  onSettled(() => {
    const at = untrack(() => props.at);
    if (!at) return;
    requestAnimationFrame(() => {
      const part = form?.querySelector<HTMLElement>(`[data-sec="${CSS.escape(at)}"]`);
      part?.scrollIntoView({ block: "start" });
      part?.querySelector<HTMLElement>("textarea, input")?.focus({ preventScroll: true });
    });
  });

  const paused = () => !!r && (r.state === "off" || r.state === "test");
  /** What the form comes to, as the list will say it: when, what, where it lands. */
  const sums = createMemo(() => {
    const a = args();
    const row: Row = { scope: scope(), when: a.when, does: a.does, ...(a.gate ? { gate: a.gate } : {}) };
    return { when: cadence(row), row, lands: lands(row, names()) };
  });
  // The foot: what stops a save, then Save. It stays at the pane's end under the form (the page's own foot, outside what
  // scrolls, so no field is ever drawn under it), on the desktop beside what the form comes to. On the phone it is the
  // kit's flow foot (K20), so the dock goes away while the form is up (ruling 9).
  const footBar = () => (
    <div class="rt-foot">
      <Show when={shownRefusals().length}>
        <p class="rt-err" role="alert" tabindex={-1}>
          <Ic i="i-fault" class="u-ic" />
          <span>{foot() ? t("jobs.screen.toFixWhy", { count: toFix(shownRefusals().length), why: foot()! }) : toFix(shownRefusals().length)}</span>
        </p>
      </Show>
      <Show when={why()}>
        <p class="rt-err" role="alert">
          <Ic i="i-fault" class="u-ic" />
          <span>{whySaid(why(), r ? "jobs.screen.notSaved" : "jobs.screen.notMade")}</span>
        </p>
      </Show>
      <div class="rt-foot-b">
        <Btn kind="pri" wide={phone()} onClick={() => void save()} aria-disabled={busy() ? "true" : undefined} aria-busy={busy() ? "true" : undefined}>
          {saveLabel(d(), !!r)}
        </Btn>
        <Show when={paused()}>
          <Btn wide={phone()} onClick={() => void save(true)} aria-disabled={busy() ? "true" : undefined}>
            {t("jobs.screen.saveAndResume")}
          </Btn>
        </Show>
        <Show when={!phone()}>
          <Btn onClick={leave}>{t("jobs.screen.cancel")}</Btn>
          <p class="rt-sum rt-q">
            <span class="num">{iso(sums().when)}</span>
            <Steps r={sums().row} names={names()} />
            <Show when={sums().lands}>
              <span>{iso(sums().lands)}</span>
            </Show>
          </p>
        </Show>
      </div>
    </div>
  );
  /** Where each run lands: a component, so nothing it reads draws the form's other fields again. */
  const GoesTo = (): JSX.Element => (
    <Show
      when={project()}
      fallback={
        <>
          <Show
            when={named}
            fallback={
              <SegField ctx={ctx} fid="target" label={t("jobs.screen.goesTo")} value={target().kind === "same_thread" ? "same_thread" : "new_thread"} options={[{ value: "new_thread", name: t("jobs.screen.to.newThread") }, { value: "same_thread", name: t("jobs.screen.to.sameThread") }]} onChange={(v) => pickKind(v as TargetKind)} />
            }
          >
            <PickField
              ctx={ctx}
              fid="target"
              label={t("jobs.screen.goesTo")}
              value={target().kind}
              options={[
                { value: "thread", name: str(namedRow()?.title) || t("jobs.screen.to.itsThread") },
                { value: "new_thread", name: t("jobs.screen.to.newThread") },
                { value: "same_thread", name: t("jobs.screen.to.sameThread") },
              ]}
              onChange={(v) => pickKind(v as TargetKind)}
            />
          </Show>
          <Show when={rotates(d(), target())}>
            <TextField ctx={ctx} fid="maxContext" label={rotateLabel(false)} value={d().maxContext} onInput={(v) => set({ maxContext: v })} hint={rotateHint(false)} placeholder={t("jobs.screen.automatic")} narrow />
          </Show>
        </>
      }
    >
      <PickField ctx={ctx} fid="goes" label={t("jobs.screen.goesTo")} value={target().kind} options={PROJECT_TARGETS.map(([value, words]) => ({ value, name: t(words) }))} onChange={(v) => pickKind(v as TargetKind)} />
      <Show when={target().kind === "task"}>
        <PickField ctx={ctx} fid="target" label={t("jobs.screen.task")} value={target().item ?? ""} options={itemOptions()} placeholder={t("jobs.screen.chooseTask")} onChange={(v) => setTarget({ kind: "task", item: v || undefined })} />
      </Show>
      <Show when={target().kind === "thread"}>
        <PickField ctx={ctx} fid="target" label={t("jobs.screen.discussion")} value={target().thread ?? ""} options={threadOptions()} placeholder={t("jobs.screen.chooseDiscussion")} onChange={(v) => setTarget({ kind: "thread", thread: v || undefined })} />
      </Show>
      <Show when={rotates(d(), target())}>
        <TextField ctx={ctx} fid="maxContext" label={rotateLabel(true)} value={d().maxContext} onInput={(v) => set({ maxContext: v })} hint={rotateHint(true)} placeholder={t("jobs.screen.automatic")} narrow />
      </Show>
      <Show when={target().kind === "new_task" || target().kind === "same_task"}>
        <PickField ctx={ctx} fid="outcome" label={t("jobs.screen.outcome")} value={target().outcome ?? ""} options={outcomeOptions()} none={t("jobs.screen.noOutcome")} onChange={(v) => setTarget((t) => ({ kind: t.kind, outcome: v || undefined }))} />
      </Show>
    </Show>
  );
  return (
    <Show when={!reviewing()} fallback={<Review draft={d()} args={args()} note={note} project={project()} over={over} back={() => setReviewing(false)} done={finish} />}>
      <Page title={!r ? t("jobs.screen.newRoutine") : shownId !== str(r.id) && str(r.name) ? t("jobs.screen.editNamed", { name: str(r.name) }) : t("jobs.screen.editRoutine")} layout="reading" class="rt-pane rt-formpg" trail={<ScreenTrail here={() => [over()]} />} foot={<Show when={phone()} fallback={footBar()}><PhoneFoot label={t("jobs.screen.actions")}>{footBar()}</PhoneFoot></Show>}>
        <div class="rt-form" ref={(el) => (form = el)}>
          <Show when={keeps() && restored()}>
            <div class="rt-kept" role="status">
              <Ic i="i-undo" class="u-ic" />
              <span>{t("jobs.screen.restored")}</span>
              <Btn onClick={startOver}>{t("jobs.screen.startOver")}</Btn>
            </div>
          </Show>
          <TextField ctx={ctx} fid="name" label={t("jobs.screen.name")} value={d().name} onInput={(v) => set({ name: v })} placeholder={t("jobs.screen.namePlaceholder")} />
          <FormSec title={t("jobs.screen.does")} sec="wakes">
            <SegField ctx={ctx} fid="does" label={t("jobs.screen.eachRun")} value={doesOf(d())} options={[{ value: "agent", name: t("jobs.screen.wakeAgent") }, { value: "script", name: t("jobs.screen.runScript") }, { value: "both", name: t("jobs.screen.scriptThenAgent") }]} onChange={(v) => set({ script: v !== "agent", wake: v !== "script" })} hint={doesOf(d()) === "both" ? doesLine(d()) : undefined} />
            <Show when={d().script}>
              <div class="rt-form" data-sec="script">
                <ProgEditor ctx={ctx} slot="script" prog={d().prog} set={(p) => setProg("script", p)} machines={machines()} machine={machine} />
              </div>
            </Show>
            <Show when={d().wake}>
              <Says ctx={ctx} label={d().script ? t("jobs.screen.toldOnFail") : t("jobs.screen.instructions")} value={d().says} onInput={(v) => set({ says: v })}>
                <Show when={project()} fallback={<Show when={!d().script}><div data-field="model" class="rt-ctl"><Picker value={choice()} onChange={setChoice} where={{ project: null, thread: null }} side="bottom" clear={t("jobs.screen.defaultModel")} none={t("jobs.screen.defaultModel")} /></div></Show>}>
                  <Chip icon="i-bubble">Hive</Chip>
                </Show>
              </Says>
              <Show when={!d().script}>
                <GoesTo />
              </Show>
            </Show>
          </FormSec>
          <FormSec title={t("jobs.screen.when")} sec="trigger">
            <SegField ctx={ctx} fid="starts" label={t("jobs.screen.starts")} value={d().starts} options={[{ value: "schedule", name: t("jobs.screen.schedule") }, { value: "event", name: t("jobs.screen.event") }, { value: "watch", name: t("jobs.screen.slot.watcher") }]} onChange={(v) => set({ starts: v })} />
            <Show when={d().starts === "schedule"}>
              <SegField ctx={ctx} fid="runs" label={t("jobs.screen.runsWhen")} value={d().runs} options={[{ value: "at", name: t("jobs.screen.setTimes") }, { value: "every", name: t("jobs.screen.interval") }, { value: "manual", name: t("jobs.screen.byHand") }]} onChange={(v) => set({ runs: v })} />
              <Show when={d().runs === "at"}>
                <PickRow id={ctx.idOf("days")} label={t("jobs.screen.days")} group>
                  <div data-field="days">
                    <Days value={d().days} onChange={(v) => set({ days: v })} />
                  </div>
                </PickRow>
                <PickRow id={ctx.idOf("times")} label={t("jobs.screen.times")} aside={formatZone(zone())} asideName={t("jobs.screen.timeZone")} error={err("times")}>
                  <div data-field="times">
                    <Times id={ctx.idOf("times")} value={d().times} onInput={(v) => set({ times: v })} invalid={!!err("times")} describedby={[zone() ? asideId(ctx.idOf("times")) : "", err("times") ? hintId(ctx.idOf("times")) : ""].filter(Boolean).join(" ") || undefined} />
                  </div>
                </PickRow>
              </Show>
              <Show when={d().runs === "every"}>
                <PickRow id={ctx.idOf("every")} label={t("jobs.screen.every")} error={err("every")}>
                  <div data-field="every">
                    <Interval id={ctx.idOf("every")} value={d().every} onInput={(v) => set({ every: v })} invalid={!!err("every")} describedby={err("every") ? hintId(ctx.idOf("every")) : undefined} />
                  </div>
                </PickRow>
              </Show>
              <Show when={hasFeature("routines_ux_v2")}>
                <Preview draft={d()} zone={zone()} setLimit={(perDay) => set({ perDay })} />
              </Show>
            </Show>
            <Show when={d().starts === "event"}>
              <PickField
                ctx={ctx}
                fid="event"
                label={t("jobs.screen.whenEvent")}
                value={d().event}
                options={Object.entries(EVENTS).map(([value, [now]]) => ({ value, name: now.charAt(0).toUpperCase() + now.slice(1) }))}
                missing={(v) => { const w = eventWords(v); return w.charAt(0).toUpperCase() + w.slice(1); }}
                onChange={(v) => set({ event: v })}
              />
              <TextField ctx={ctx} fid="labels" label={t("jobs.screen.everyLabel")} value={d().labels} onInput={(v) => set({ labels: v })} hint={t("jobs.screen.everyLabelHint")} />
              <TextField ctx={ctx} fid="state" label={t("jobs.screen.inState")} value={d().state} onInput={(v) => set({ state: v })} />
              <PickField ctx={ctx} fid="actor" label={t("jobs.screen.doneBy")} value={d().actor} options={Object.entries(ACTORS).map(([value, name]) => ({ value, name }))} none={t("jobs.screen.anyone")} onChange={(v) => set({ actor: v })} />
              <TextField ctx={ctx} fid="channel" label={t("jobs.screen.fromChannel")} value={d().channel} onInput={(v) => set({ channel: v })} hint={t("jobs.screen.fromChannelHint")} />
              <WaitRows ctx={ctx} what="event" wait={d().wait} join={d().join} set={set} />
            </Show>
            <Show when={d().starts === "watch"}>
              <p class="rt-told">{t("jobs.screen.watcherText")}</p>
              <ProgEditor ctx={ctx} slot="watcher" prog={d().watcher} set={(p) => setProg("watcher", p)} machines={machines()} machine={machine} />
              <WaitRows ctx={ctx} what="line" wait={d().wait} join={d().join} set={set} />
            </Show>
          </FormSec>
          <FormSec title={t("jobs.screen.checkFirst")} sec="check">
            <Toggle label={t("jobs.screen.checkEach")} hint={CHECK_HINT()} checked={d().check} onChange={(v) => set({ check: v })} />
            <Show when={d().check}>
              <SegField ctx={ctx} fid="mode" label={t("jobs.screen.goesAhead")} value={d().mode} options={[{ value: "output", name: t("jobs.screen.printsSomething") }, { value: "exit_code", name: t("jobs.screen.exitsZero") }]} onChange={(v) => set({ mode: v })} />
              <ProgEditor ctx={ctx} slot="check" prog={d().gate} set={(p) => setProg("check", p)} machines={machines()} machine={machine} />
            </Show>
          </FormSec>
          <FormSec title={t("jobs.screen.limits")} sec="limits">
            <TextField ctx={ctx} fid="perDay" label={t("jobs.screen.perDay")} value={d().perDay} onInput={(v) => set({ perDay: v })} hint={t("jobs.screen.perDayHint")} type="number" narrow />
          </FormSec>
          <Show when={!r && draftSlots(d()).length}>
            <p class="rt-told">{REVIEW_NEXT()}</p>
          </Show>
        </div>
        <Confirm open={keeps() && leaving()} title={t("jobs.screen.discardAsk")} lead="" ok={t("jobs.screen.discard")} safe={t("jobs.screen.keepEditing")} danger onOk={() => (setLeaving(false), finish())} onCancel={() => setLeaving(false)} />
      </Page>
    </Show>
  );
}

/** What the agent is told, one container: the words over who they go to (its model and place, or a project's Hive). */
function Says(props: { ctx: FormCtx; label: string; value: string; onInput: (v: string) => void; children: JSX.Element }): JSX.Element {
  const id = () => props.ctx.idOf("says");
  const error = () => props.ctx.err("says");
  return (
    <PickRow id={id()} label={props.label} error={error()}>
      <div class="rt-comp" data-field="says">
        <textarea
          id={id()}
          rows={3}
          value={props.value}
          placeholder={t("jobs.screen.saysPlaceholder")}
          spellcheck="false"
          aria-describedby={error() ? hintId(id()) : undefined}
          aria-invalid={invalid(error())}
          {...refuseOurs()}
          onInput={(e) => props.onInput(e.currentTarget.value)}
        />
        <div class="rt-comp-f">{props.children}</div>
      </div>
    </PickRow>
  );
}

/**
 * N6, the review step: every program a new routine runs, shown word for word in the script approval card of the Inbox
 * (N4), for whoever wants to read them. "Approve and turn on" is on from the start (only off while it sends), and it is
 * what sends `routine.create`: a routine with programs cannot be made without passing here.
 */
function Review(props: { draft: Draft; args: ReturnType<typeof draftArgs>; note: string; project: string | null; over: () => Above; back: () => void; done: () => void }): JSX.Element {
  const routine = createMemo<Row>(() => createArgs(props.args, props.project ? { kind: "project", project: props.project } : { kind: "workspace" }, props.note));
  const programs = createMemo(() => programsOf(routine() as Record<string, unknown>));
  const places = usePlaces(() => props.project);
  const { why, busy, act } = useAct("jobs.screen.notMade", (r) => hubText(r));
  const approve = async () => {
    if (busy()) return;
    const ok = await act("routine.create", routine());
    if (ok) props.done();
  };
  return (
    <Page title={programs().length === 1 ? t("jobs.screen.reviewOne") : t("jobs.screen.reviewMany")} sub={props.args.name} layout="reading" class="rt-pane rt-review" trail={<ScreenTrail here={() => [props.over(), { to: null, key: "form", run: props.back, label: t("jobs.screen.newRoutine") }]} />}>
      <p class="rt-note">{t("jobs.screen.reviewNote")}</p>
      <ScriptCard routine={routine()} programs={programs()} places={places()} id="rt-review" />
      <div class="rt-foot rt-foot-flow">
        <Show when={why()}>
          <p class="rt-err" role="alert">
            <Ic i="i-fault" class="u-ic" />
            <span>{whySaid(why(), "jobs.screen.notMade")}</span>
          </p>
        </Show>
        <div class="rt-foot-b">
          <Btn kind="pri" wide={phone()} onClick={() => void approve()} aria-disabled={busy() ? "true" : undefined} aria-busy={busy() ? "true" : undefined}>
            {t("jobs.screen.approveAndTurnOn")}
          </Btn>
          <Show when={!phone()}>
            <Btn onClick={props.back}>{t("jobs.screen.change")}</Btn>
          </Show>
        </div>
      </div>
    </Page>
  );
}
