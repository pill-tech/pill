// Routines 3, the list (`#/runs`). What a person comes for, in this order: is something wrong, what runs next, what is
// paused. So the rows stand in three groups in a fixed order (Needs attention, On, Paused), each soonest first, and a
// row reads: what sets it off and how often, what it does and where that lands, how its last run went, when it runs next.
//
// A row is one link to the routine's page, with its menu (`…`) beside the link, never inside it: shown on hover or focus
// under a mouse, always under a finger. A right click opens the same menu at the pointer.
//
// Where the order comes from is read as the list opens and held while it is on screen: a run that starts under the
// pointer moves no row. A routine that turns bad or good does change group at once.
//
// At Home the list can show every project's routines too (`everywhere`), each row naming its project.

import { For, Show, createMemo, createSignal, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { go, hashOf, phone } from "../route";
import { ScreenTrail } from "../shell/ScreenTrail";
import { keepListScroll } from "../shell/listScroll";
import { Ic, iso, str } from "../ui";
import { Btn, IconBtn } from "../kit/Button";
import { Seg } from "../kit/Field";
import { Menu } from "../kit/Menu";
import type { MenuChoice } from "../kit/Menu";
import { openContextMenu } from "../kit/ContextMenu";
import { Page } from "../kit/Page";
import { ago } from "../kit/say";
import { Empty, Fail, Skeleton } from "../kit/States";
import { ActSheets, actLines, useActs } from "./RoutineActs";
import { Steps } from "./RoutineParts";
import { KIND_ICON, KIND_NAME, cadence, grouped, kindOf, lands, lastCell, nextCell, place, standing, whose } from "./standing";
import type { Kind } from "./standing";
import { put } from "./words";
import type { Names } from "./words";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/jobs";

/** The fewest routines worth filtering by what sets them off. */
const FILTER_FROM = 6;

const projectOf = (r: Row): string => str(((r.scope ?? {}) as Row).project);

export interface RoutineListProps {
  project: string | null;
  rows: Row[];
  runsOf: (id: string) => Row[];
  names: Names;
  /** Their runs are in, or known to be none: before, no row says how it stands. */
  ran: boolean;
  loaded: boolean;
  failed: boolean;
  retry: () => void;
  make: () => void;
  edit: (r: Row) => void;
  duplicate: (r: Row) => void;
  /** Home only: every project's routines, not Home's alone; null where there is nothing to choose. */
  everywhere: boolean | null;
  setEverywhere: (on: boolean) => void;
}

export function RoutineList(props: RoutineListProps): JSX.Element {
  const all = createMemo(() => (props.ran ? props.rows : []).map((r) => ({ r, s: standing(r, props.runsOf(str(r.id)), props.names), name: put(r.name, t("jobs.screen.untitled")) })));
  // What sets them off, where there is more than one way to choose between.
  const [kind, setKind] = createSignal<Kind | "all">("all");
  const kinds = createMemo(() => (["schedule", "event", "watch", "hand"] as Kind[]).filter((k) => props.rows.some((r) => kindOf(r) === k)));
  const filters = () => props.rows.length >= FILTER_FROM && kinds().length > 1;
  const picked = () => (filters() && kind() !== "all" && kinds().includes(kind() as Kind) ? kind() : "all");
  // Each row's place in its group, as it was first seen here.
  const held = new Map<string, number>();
  const placeOf = (x: { r: Row; s: ReturnType<typeof standing> }): number => {
    const key = `${x.s.group}:${str(x.r.id)}`;
    if (!held.has(key)) held.set(key, place(x.r, x.s));
    return held.get(key)!;
  };
  const groups = createMemo(() => grouped(all().filter((x) => picked() === "all" || kindOf(x.r) === picked()), placeOf));
  const acts = useActs({ edit: props.edit, duplicate: props.duplicate });
  const addr = (r: Row) => hashOf({ project: projectOf(r) || null, screen: { kind: "runs", id: str(r.id) } });
  const open = (e: MouseEvent, r: Row) => {
    if (e.metaKey || e.ctrlKey || e.shiftKey || e.button > 0) return;
    e.preventDefault();
    go({ project: projectOf(r) || null, screen: { kind: "runs", id: str(r.id) } });
  };
  const context = (e: MouseEvent, r: Row) => {
    // With Shift the browser's own menu, as everywhere; a held finger scrolls and swipes, its menu is the row's button.
    if (e.shiftKey || phone() || !matchMedia("(hover: hover)").matches) return;
    e.preventDefault();
    openContextMenu({
      label: t("jobs.screen.routineActions"),
      x: e.clientX,
      y: e.clientY,
      lines: actLines(r, "list").map((l) => (l === "-" ? l : { id: (l as MenuChoice).value, label: (l as MenuChoice).label, icon: (l as MenuChoice).icon, danger: (l as MenuChoice).danger, disabled: (l as MenuChoice).disabled, run: () => acts.press((l as MenuChoice).value, r) })),
    });
  };
  const scopes = () => props.everywhere !== null;
  // Back from a routine finds the list where it was scrolled.
  const kept = keepListScroll(`runs ${untrack(() => props.project) ?? ""}`);
  return (
    <Page
      title={t("jobs.screen.routines")}
      titleId="b-h"
      layout="wide"
      class="rt-pane rt-listpg"
      trail={<ScreenTrail />}
      tools={
        <Show when={phone()} fallback={<Btn icon="i-plus" onClick={props.make}>{t("jobs.screen.newRoutine")}</Btn>}>
          <IconBtn icon="i-plus" label={t("jobs.screen.newRoutine")} onClick={props.make} />
        </Show>
      }
    >
      <Show when={!props.failed} fallback={<Fail text={t("jobs.screen.listNotLoaded")} onRetry={props.retry} />}>
        <Show when={scopes() || filters()}>
          <div class="rt-tools">
            <Show when={scopes()}>
              <Seg label={t("jobs.screen.where")} value={props.everywhere ? "all" : "home"} options={[{ value: "home", name: t("jobs.screen.home") }, { value: "all", name: t("jobs.screen.allProjects") }]} onChange={(v) => props.setEverywhere(v === "all")} />
            </Show>
            <Show when={filters()}>
              <Seg label={t("jobs.screen.starts")} value={picked()} options={[{ value: "all" as Kind | "all", name: t("jobs.screen.any") }, ...kinds().map((k) => ({ value: k as Kind | "all", name: KIND_NAME[k] }))]} onChange={(v) => setKind(v)} />
            </Show>
          </div>
        </Show>
        <Show when={props.loaded || (props.ran && props.rows.length > 0)} fallback={<Skeleton lines={6} />}>
          <Show
            when={props.rows.length > 0}
            fallback={
              <Empty
                icon="i-rout"
                title={t("jobs.screen.none")}
                text={t("jobs.screen.noneText")}
                actions={
                  <Btn kind={phone() ? "pri" : ""} icon="i-plus" onClick={props.make}>
                    {t("jobs.screen.newRoutine")}
                  </Btn>
                }
              />
            }
          >
            <div class="rt-head" aria-hidden="true">
              <span />
              <span>{t("jobs.screen.routine")}</span>
              <span>{t("jobs.screen.does")}</span>
              <span>{t("jobs.screen.lastRun")}</span>
              <span>{t("jobs.screen.nextRun")}</span>
            </div>
            <div ref={(el: HTMLDivElement) => kept(el)}>
              <For each={groups()} keyed={(g) => g.key}>
                {(g) => (
                  <section class="rt-grp" data-group={g().key} aria-labelledby={`rt-g-${g().key}`}>
                    <h2 class="rt-gh" id={`rt-g-${g().key}`}>
                      {g().title} <span class="num">{g().rows.length}</span>
                    </h2>
                    <ul class="rl rt-list" aria-labelledby={`rt-g-${g().key}`}>
                      <For each={g().rows} keyed={(x) => str(x.r.id)}>
                        {(x) => {
                          const r = () => x().r;
                          const last = () => lastCell(r(), props.runsOf(str(r().id)), (ms) => ago(ms), props.names);
                          const next = () => nextCell(r(), props.names);
                          const byClock = () => next().at != null || kindOf(r()) === "watch";
                          const from = () => (props.everywhere ? whose(r(), props.names) : "");
                          // What a narrow row ends with: the trouble it is in, else when it runs next; its last run where no
                          // clock says when the next is (an event's, one run by hand).
                          const end = () => (x().s.trouble ? { word: x().s.word, sub: x().s.detail || last().sub, fault: x().s.fault } : r().state === "off" ? { word: t("jobs.screen.paused"), sub: "", fault: false } : { word: (byClock() ? next() : last()).word, sub: (byClock() ? next() : last()).sub, fault: false });
                          return (
                            <li class="rt-li" data-s={str(r().state)} data-trouble={x().s.trouble ?? undefined}>
                              <a class="rt-row" href={addr(r())} onClick={(e) => open(e, r())} onContextMenu={(e) => context(e, r())}>
                                <Ic i={KIND_ICON[kindOf(r())]} class="u-ic rt-kind" />
                                <span class="rt-c1">
                                  <span class="rt-n">
                                    <span class="rn">{x().name}</span>
                                  </span>
                                  <span class="rt-q rt-1l">{iso([from(), cadence(r())].filter(Boolean).join(" \u00b7 "))}</span>
                                </span>
                                <span class="rt-c2">
                                  <span class="u-sr">{t("jobs.screen.doesIs")} </span>
                                  <Steps r={r()} names={props.names} />
                                  <Show when={lands(r(), props.names)}>{(w) => <span class="rt-q rt-1l">{iso(w())}</span>}</Show>
                                </span>
                                <span class="rt-c3">
                                  <span class="rt-1l" data-fault={last().fault ? "word" : undefined} data-none={last().quiet ? "" : undefined}>
                                    <span class="u-sr">{t("jobs.screen.lastRunIs")} </span>
                                    {last().word}
                                  </span>
                                  <Show when={last().sub}>
                                    <span class="rt-q rt-1l num">{iso(last().sub)}</span>
                                  </Show>
                                </span>
                                <span class="rt-c4">
                                  <span class="rt-1l num" data-none={next().quiet ? "" : undefined}>
                                    <span class="u-sr">{t("jobs.screen.nextRunIs")} </span>
                                    {iso(next().word)}
                                  </span>
                                  <Show when={next().sub}>
                                    <span class="rt-q rt-1l num">{iso(next().sub)}</span>
                                  </Show>
                                </span>
                                <span class="rt-c5">
                                  <span class="rt-1l num" data-fault={end().fault ? "word" : undefined}>
                                    {iso(end().word)}
                                  </span>
                                  <Show when={end().sub}>
                                    <span class="rt-q rt-1l num">{iso(end().sub)}</span>
                                  </Show>
                                </span>
                              </a>
                              <span class="rt-m">
                                <Menu label={t("jobs.screen.actionsFor", { name: x().name })} trigger={<Ic i="i-more" class="u-ic" />} align="end" items={actLines(r(), "list")} onSelect={(v) => acts.press(v, r())} />
                              </span>
                            </li>
                          );
                        }}
                      </For>
                    </ul>
                  </section>
                )}
              </For>
            </div>
          </Show>
        </Show>
      </Show>
      <ActSheets asking={acts.asking()} now={(id) => props.rows.find((r) => str(r.id) === id)} names={props.names} close={acts.close} removed={acts.removed} />
    </Page>
  );
}
