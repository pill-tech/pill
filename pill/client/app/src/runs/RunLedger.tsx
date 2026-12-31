// Routines 5, the runs of a routine: newest first, each under the day it began, a stretch its check skipped folded into
// one line. A run opens in place on the desktop and as its own screen on the phone, and goes straight to the discussion
// (or the thread) it woke. A failed one says its error on its own line, and offers the two things to do about it.

import { For, Show, createEffect, createMemo, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { openThread, phone, place } from "../route";
import type { Above } from "../shell/breadcrumbs";
import { ScreenTrail } from "../shell/ScreenTrail";
import { useListLoaded, useRow, useRowsSettled } from "../sync";
import { Ic, iso, str } from "../ui";
import { Btn, IconBtn } from "../kit/Button";
import { Page } from "../kit/Page";
import { Row as KitRow } from "../kit/Row";
import { Empty, Fail, Live, Skeleton } from "../kit/States";
import { targetOf } from "./target";
import { Block, KeyedFacts, OUTCOME_ICON } from "./RoutineParts";
import { runClock, runDays, wokeOf } from "./standing";
import type { One, Skips } from "./standing";
import { LEDGER_PAGE, SHOW_MORE, at, ledgerCount, ledgerTotal, outcome, runDetail, runError, setOffShort, took } from "./words";
import type { Names } from "./words";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/jobs";

/** A list that has not answered in this long did not load (ruling 30). */
const LOAD_MS = 8_000;

/** The thread each run woke, by the run's id; none for a run that woke nobody. */
export type ThreadOf = (run: Row) => string | null;

/**
 * Which thread each of a routine's runs woke. A kept or a named thread is the same for all; one opened for a run was made
 * as that run ended (`wokeOf`: a list's thread rows say no more of the run than their ids do).
 */
export function useThreadOf(r: () => Row): ThreadOf {
  const own = () => targetOf(r().does)?.kind === "new_thread";
  const keys = useListLoaded(() => (own() ? { kind: "thread", where: { "origin.kind": "routine", "origin.routine": str(r().id) }, order: [{ field: "created_rev", desc: true }], limit: 40 } : null));
  return (run) => {
    // A test run is marked as one that went ahead, and woke nobody.
    if (run.result !== "ok" || str(((run.outcome ?? {}) as Row).kind) !== "triggered") return null;
    const t = targetOf(r().does);
    if (t?.kind === "thread") return t.thread ?? null;
    if (t?.kind === "same_thread") return str(r().last_thread) || null;
    return t?.kind === "new_thread" ? wokeOf(run, keys() ?? []) : null;
  };
}

/**
 * A routine's runs, newest first, `n` of them and one more to know there are more. While a larger list is read, the
 * runs already read stay (`loading`), so the ledger never empties under the focus. `known`: the list is in and so is each
 * of its runs, so one with none to show has none.
 */
function useRunsOf(routine: () => string, n: () => number): { rows: () => Row[]; count: () => number; loading: () => boolean; known: () => boolean } {
  const keys = useListLoaded(() => ({ kind: "run", where: { routine: routine() }, order: [{ field: "started", desc: true }], limit: n() }));
  let held: string[] = [];
  const shown = () => {
    const k = keys();
    if (k !== undefined) held = k;
    return held;
  };
  const { rows, settled } = useRowsSettled("run", shown);
  return { rows, count: () => shown().length, loading: () => keys() === undefined, known: () => keys() !== undefined && settled() };
}

export interface LedgerProps {
  r: Row;
  names: Names;
  threadOf: ThreadOf;
  push: (run: string) => void;
  shown: () => number;
  setShown: (n: number) => void;
  again: () => void;
}

const openIt = (r: Row, thread: string) => openThread(thread, str(((r.scope ?? {}) as Row).project) || null);

export function Ledger(props: LedgerProps): JSX.Element {
  // How many it shows is the page's: back from a run's own screen (the phone), the rows shown before are there again.
  const shown = props.shown;
  const setShown = props.setShown;
  // The count is said once, after "Show 10 more" brought more in; never again on every new run.
  const [counted, setCounted] = createSignal("");
  const read = useRunsOf(() => str(props.r.id), () => shown() + 1);
  const listed = () => read.rows().slice(0, shown());
  const days = createMemo(() => runDays(listed()));
  const more = () => read.loading() || read.count() > shown();
  const total = () => ledgerTotal(props.r, read.count());
  // The run opened, one at a time; and apart from it the skipped stretches unfolded, so opening a run in one keeps it so.
  const [open, setOpen] = createSignal<string | null>(null);
  const [openSkips, setOpenSkips] = createSignal<ReadonlySet<string>>(new Set<string>());
  let list: HTMLDivElement | undefined;
  let moreBtn: HTMLButtonElement | undefined;
  // "Show 10 more" pressed: where the first new run lands. The focus stays on the button while there are more; once
  // the last runs are in and the button goes, it moves to the first of them.
  let from: number | null = null;
  createEffect(
    () => (read.loading() ? -2 : more() ? -1 : listed().length),
    (n) => {
      if (from === null || n === -2) return;
      if (n === -1) {
        from = null;
        setCounted(ledgerCount(listed().length, total()));
        requestAnimationFrame(() => moreBtn?.focus());
        return;
      }
      if (n <= from) return;
      const i = from;
      from = null;
      setCounted(ledgerCount(listed().length, total()));
      requestAnimationFrame(() => list?.querySelectorAll<HTMLElement>(".rt-run, .u-row")[i]?.focus());
    },
  );
  // The opened row keeps the focus (it is the same button, drawn again in place).
  const refocus = (id: string, el: HTMLElement) => void requestAnimationFrame(() => (el.isConnected ? el : list?.querySelector<HTMLElement>(`[data-k="${CSS.escape(id)}"]`))?.focus());
  const toggle = (id: string, el: HTMLElement) => {
    setOpen(open() === id ? null : id);
    refocus(id, el);
  };
  const toggleSkips = (key: string, el: HTMLElement) => {
    const next = new Set(openSkips());
    if (!next.delete(key)) next.add(key);
    setOpenSkips(next);
    refocus(key, el);
  };
  const line = (run: () => Row, within = false) => <RunLine {...props} run={run()} open={open() === str(run().id)} toggle={toggle} within={within} />;
  return (
    <>
      <Show when={listed().length} fallback={<Show when={read.known()} fallback={<Skeleton lines={3} />}><p class="rt-none">{t("jobs.screen.notRunYet")}</p></Show>}>
        <div class={listed().some((x) => props.threadOf(x)) ? "rt-days-l rt-linked" : "rt-days-l"} ref={(el: HTMLDivElement) => (list = el)}>
          <For each={days()} keyed={(d) => d.key}>
            {(d) => (
              <section class="rt-day" aria-label={d().title}>
                <h3 class="rt-day-h">{d().title}</h3>
                <ul class={phone() ? "u-list rt-led" : "rt-led"}>
                  <For each={d().entries} keyed={(e) => e.key}>
                    {(e) => (
                      <Show when={e().kind === "skips"} fallback={line(() => (e() as One).run ?? {})}>
                        <SkipLines runs={(e() as Skips).runs ?? []} open={openSkips().has(e().key)} toggle={(el) => toggleSkips(e().key, el)} id={e().key} line={line} />
                      </Show>
                    )}
                  </For>
                </ul>
              </section>
            )}
          </For>
        </div>
        <div class="rt-more">
          <Show when={more()}>
            <Btn
              ref={(el) => (moreBtn = el)}
              aria-busy={read.loading() ? "true" : undefined}
              onClick={() => {
                if (read.loading()) return;
                from = listed().length;
                setShown(shown() + LEDGER_PAGE);
              }}
            >
              {SHOW_MORE()}
            </Btn>
          </Show>
          <span class="rt-q">{iso(ledgerCount(listed().length, total()))}</span>
          <Live text={counted()} />
        </div>
      </Show>
    </>
  );
}

/** Runs its check skipped, one after another: how many, since when; opened, each on its own line, set in under it. */
function SkipLines(props: { runs: Row[]; open: boolean; toggle: (el: HTMLElement) => void; id: string; line: (run: () => Row, within: boolean) => JSX.Element }): JSX.Element {
  const first = () => props.runs[props.runs.length - 1];
  return (
    <>
      <li class={props.open ? "rt-skips open" : "rt-skips"}>
        <Show
          when={!phone()}
          fallback={
            <button type="button" class="u-row" data-k={props.id} aria-expanded={props.open ? "true" : "false"} onClick={(e) => props.toggle(e.currentTarget)}>
              <span class="rt-ri">
                <Ic i="i-minus" class="u-ic" />
              </span>
              <span class="u-row-t">
                <span class="u-row-n">{iso(t("jobs.screen.skipped", { n: props.runs.length }))}</span>
              </span>
              <span class="u-row-e">
                <span class="num">{t("jobs.screen.since", { time: runClock(first()?.started) })}</span>
                <Ic i="i-chev" class="u-ic rt-chev" />
              </span>
            </button>
          }
        >
          <button type="button" class="rt-run" data-k={props.id} aria-expanded={props.open ? "true" : "false"} onClick={(e) => props.toggle(e.currentTarget)}>
            <span class="rt-rw num">{runClock(props.runs[0]?.started)}</span>
            <span class="rt-ro">
              <Ic i="i-minus" class="u-ic" />
              <span>{iso(t("jobs.screen.skipped", { n: props.runs.length }))}</span>
            </span>
            <span class="rt-rs num">{t("jobs.screen.since", { time: runClock(first()?.started) })}</span>
            <Ic i="i-chev" class="u-ic rt-chev" />
          </button>
        </Show>
      </li>
      <Show when={props.open}>
        <For each={props.runs} keyed={(x) => str(x.id)}>
          {(x) => props.line(x, true)}
        </For>
      </Show>
    </>
  );
}

/** `within`: one of a stretch of skipped runs, under the line that says so: its clock and the check's own reason are what it adds. */
function RunLine(props: LedgerProps & { run: Row; open: boolean; toggle: (id: string, el: HTMLElement) => void; within?: boolean }): JSX.Element {
  const x = () => props.run;
  const id = () => str(x().id);
  const o = () => outcome(x(), props.r, props.names);
  const thread = () => props.threadOf(x());
  const did = () => `rt-rd-${id()}`;
  return (
    <Show
      when={!phone()}
      fallback={
        <li class={props.within ? "rt-in" : undefined}>
          <KitRow
            id={`rt-run-${id()}`}
            onClick={() => props.push(id())}
            icon={<span data-fault={o().fault ? "icon" : undefined} class="rt-ri"><Show when={!props.within}><Ic i={OUTCOME_ICON[o().icon]} class="u-ic" /></Show></span>}
            name={o().line}
            second={(!props.within && (o().detail || setOffShort(x(), props.r))) || undefined}
            trail={<span class="num">{runClock(x().started)}</span>}
            chevron
          />
        </li>
      }
    >
      <li class={[props.within && "rt-in", props.open && "open"].filter(Boolean).join(" ") || undefined}>
        <div class="rt-rl">
          <button type="button" class="rt-run" data-k={id()} aria-expanded={props.open ? "true" : "false"} aria-controls={props.open ? did() : undefined} onClick={(e) => props.toggle(id(), e.currentTarget)}>
            <span class="rt-rw num">{runClock(x().started)}</span>
            <span class="rt-ro" data-fault={o().fault ? "icon" : undefined}>
              <Show when={!props.within}>
                <Ic i={OUTCOME_ICON[o().icon]} class="u-ic" />
              </Show>
              <span>{iso(o().line)}</span>
              {/* Opened, its error is said once: in the Error block under it. */}
              <Show when={o().detail && !props.within && !(props.open && runError(x()))}>
                <span class="rt-q">{iso(o().detail)}</span>
              </Show>
            </span>
            <span class="rt-rs num">{iso([setOffShort(x(), props.r), lasted(x())].filter(Boolean).join(" \u00b7 "))}</span>
            <Ic i="i-chev" class="u-ic rt-chev" />
          </button>
          <Show when={thread()} fallback={<span class="rt-go" />}>
            {(t) => <IconBtn icon="i-bubble" label={openLabel(props.r)} class="rt-go" onClick={() => openIt(props.r, t())} />}
          </Show>
        </div>
        <Show when={props.open}>
          <div id={did()}>
            <RunDetailView run={x()} r={props.r} names={props.names} thread={thread()} again={props.again} />
          </div>
        </Show>
      </li>
    </Show>
  );
}

/** "Open discussion" in a project, "Open thread" at Home. */
const openLabel = (r: Row): string => (str(((r.scope ?? {}) as Row).project) ? t("jobs.screen.openDiscussion") : t("jobs.screen.openThread"));

/** How long a run took, where it took long enough to tell: a wake is sent at once, and says nothing. */
function lasted(run: Row): string {
  const ms = Number(run.ended) - Number(run.started);
  return Number.isFinite(ms) && ms >= 1000 ? took(ms) : "";
}

/**
 * One run, opened: its facts, then its blocks (what the check printed, the error, what set it off), then what to do.
 * Keyed by name, so the run updating under it (it ends, it is given its output) keeps an opened block as it is.
 */
type DetailRow = { label: string; value?: string; text?: string; caption?: string; copy?: string };
/** `edit`: a run on a screen of its own offers the program that failed too; in the ledger the page's own panel has it. */
export function RunDetailView(props: { run: Row; r: Row; names: Names; thread: string | null; edit?: (part: string) => void; again: () => void }): JSX.Element {
  const d = createMemo(() => runDetail(props.run, props.r, props.names));
  const rows = createMemo((): DetailRow[] => [...d().facts.map((f) => ({ label: f.label, value: f.value })), ...d().blocks]);
  const failed = () => !!outcome(props.run, props.r, props.names).fault;
  // The program that failed: the check or the script, by the stage the run stopped at.
  const part = () => {
    const stage = str(((props.run.outcome ?? {}) as Row).stage);
    return failed() && (stage === "gate" || stage === "script") ? (stage === "gate" ? "check" : "script") : "";
  };
  return (
    <div class="rt-det">
      <Show when={d().next}>
        <p class="rt-next">{d().next}</p>
      </Show>
      <KeyedFacts
        items={rows()}
        key={(x) => x.label}
        long={(x) => x.text !== undefined}
        label={t("jobs.screen.thisRun")}
        value={(x) => (
          <Show when={x().text !== undefined} fallback={<>{iso(x().value)}</>}>
            <Block text={x().text ?? ""} caption={x().caption ?? ""} copy={x().copy ?? t("jobs.screen.copy")} name={x().label} wrap={x().text === runError(props.run)} />
          </Show>
        )}
      />
      <Show when={props.thread || failed()}>
        <div class="rt-acts rt-det-a">
          <Show when={props.thread}>
            {(t) => (
              <Btn icon="i-bubble" onClick={() => openIt(props.r, t())}>
                {openLabel(props.r)}
              </Btn>
            )}
          </Show>
          <Show when={part() && props.edit}>
            <Btn icon="i-edit" onClick={() => props.edit!(part())}>
              {part() === "check" ? t("jobs.screen.editCheck") : t("jobs.screen.editScript")}
            </Btn>
          </Show>
          <Show when={failed()}>
            <Btn icon="i-play" aria-disabled={props.r.running ? "true" : undefined} onClick={() => props.again()}>
              {t("jobs.screen.runAgain")}
            </Btn>
          </Show>
        </div>
      </Show>
    </div>
  );
}

/** What is drawn in place over a routine's page (a run, its form) has no address of its own: the way back to the page. */
export const routineStep = (r: Row, run: () => void): Above => ({ to: { project: place().project, screen: { kind: "runs", id: str(r.id) } }, run, label: str(r.name) || t("jobs.screen.routine") });

/** One run as a screen of its own (the phone's step in from the ledger): how it went leads, then the facts, what to do. */
export function RunScreen(props: { r: Row; run: string; names: Names; back: () => void; threadOf: ThreadOf; edit?: (part: string) => void; again: () => void }): JSX.Element {
  const run = useRow("run", () => props.run);
  const o = () => (run() ? outcome(run()!, props.r, props.names) : null);
  // A run that has not answered in this long did not load: the same shape as a routine's (ruling 30).
  const [attempt, setAttempt] = createSignal(0);
  const [late, setLate] = createSignal(false);
  createEffect(
    () => [attempt(), run() !== undefined] as const,
    ([, done]) => {
      setLate(false);
      if (done) return;
      const t = setTimeout(() => setLate(true), LOAD_MS);
      return () => clearTimeout(t);
    },
  );
  // Back puts the focus on the run it came from.
  onCleanup(() => requestAnimationFrame(() => document.getElementById(`rt-run-${props.run}`)?.focus()));
  return (
    <Page title={run() ? t("jobs.screen.runAt", { time: at(run()!.started) }) : t("jobs.screen.run")} layout="reading" class="rt-pane rt-runpg" trail={<ScreenTrail here={() => [routineStep(props.r, props.back)]} />}>
      <Show when={run() !== undefined} fallback={<Show when={!late()} fallback={<Fail text={t("jobs.screen.runNotLoaded")} onRetry={() => setAttempt(attempt() + 1)} />}><Skeleton lines={4} /></Show>}>
        <Show when={o()} fallback={<Empty icon="i-rout" title={t("jobs.screen.runNotFound")} text={t("jobs.screen.runNotFoundText")} />}>
          {(x) => (
            <>
              <div class="rt-lead">
                <div class="rt-lead-h" data-fault={x().fault ? "icon" : undefined}>
                  <Ic i={OUTCOME_ICON[x().icon]} class="u-ic" />
                  <h2>{x().line}</h2>
                </div>
                {/* The run's facts are right under it: its error is said once, in the Error block. */}
                <Show when={x().detail && !runError(run()!)}>
                  <p class="rt-q">{x().detail}</p>
                </Show>
              </div>
              <RunDetailView run={run()!} r={props.r} names={props.names} thread={props.threadOf(run()!)} edit={props.edit} again={props.again} />
            </>
          )}
        </Show>
      </Show>
    </Page>
  );
}
