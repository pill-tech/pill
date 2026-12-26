// A project's Agent discussions (UNIFIED_SPEC 7.5; slice S5), at `#/p/<project>/agents`, from the first item of the
// project's menu: every discussion an agent or Pill opened in the project, joined or not, helpers left out, last
// active first. A row opens the thread to read or reply in, and opening never lists it among Discussions; Pin does
// (`thread.pin`), and its toast says where the thread went.
//
// From 640px of the screen's own width the list is a table (Discussion, Started by, State, Last active, and Pin read
// out, not drawn); under it, and on the phone, each row folds to two lines. 60 rows are drawn, then "Show 60 more" (or
// what is left). The whole role is told apart, counted and ordered from one list snapshot (`usePicks`), so an old
// discussion that runs now is never out of reach; only the rows on screen are read whole (gap G29 until the hub gives
// one paged list).

import { For, Show, createEffect, createMemo, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { SegmentedControl, SegmentedControlItem } from "@ui-sdk/solid/segmented-control";
import { nameDir } from "../hive/provenance";
import { useModel } from "../model";
import { goBack, openThread, phone, type Place } from "../route";
import { liveNames, placeLabel } from "../shell/backLabel";
import { shownPreviousPlace } from "../shell/shownPlace";
import { listBack } from "../shell/wideBack";
import { send, status, useListLoaded, usePage, usePicks, useRow, useRowsLoaded } from "../sync";
import { Ic, cap, now, str } from "../ui";
import { shortAgo, lastTurnTitle } from "../shell/threadOrder";
import { Page } from "../kit/Page";
import { Btn } from "../kit/Button";
import { Empty, Fail, Skeleton } from "../kit/States";
import { toast } from "../kit/Toast";
import { pinSaid } from "../thread/messageable";
import { ThreadActions, restore, settleSaid } from "../shell/settle";
import { closeSwipedRow, swipeable } from "../shell/swipe";
import { SwipeLead, swipeLeadFull } from "../kit/SwipeLead";
import { hapticTick } from "../platform/haptics";
import {
  AGENTS_FAILED,
  AGENTS_FILTERS,
  AGENTS_LOAD_MS,
  AGENTS_PAGE,
  AGENTS_PICKED,
  AGENTS_TABLE_AT,
  agentsRows,
  countWords,
  emptyWords,
  faultWord,
  filterAgents,
  inDiscussions,
  lastActive,
  moreWords,
  startedBy,
  stateWord,
  titleOf,
} from "./agents";
import type { AgentsFilter } from "./agents";
import "./agents.css";

/** The thread a row was opened from (`origin.thread`), read for its title and its role's name alone: never its id. */
function useOpener(row: () => Row): () => { title?: string; role?: string } | null {
  const from = useRow("thread", () => {
    const o = row().origin as Row | null | undefined;
    return str(o?.kind) === "thread" ? str(o?.thread) || null : null;
  });
  const role = useRow("role", () => str(from()?.role) || null);
  return () => {
    const f = from();
    if (!f) return null;
    return { title: str(f.title), role: cap(str(role()?.name)) };
  };
}

/** Pin for one row: pressed while the thread is pinned; its toast says what the press did. */
function PinButton(props: { id: string; row: Row; title: string; class?: string }): JSX.Element {
  const on = () => props.row.pinned === true;
  const [busy, setBusy] = createSignal(false);
  const press = () => {
    if (busy()) return;
    const next = !on();
    const hidden = (props.row.origin as Row | null | undefined)?.hidden === true;
    const wrote = inDiscussions({ ...props.row, pinned: false });
    setBusy(true);
    void send("thread.pin", { thread: props.id, on: next })
      .answer.then((a: { ok: boolean }) => {
        toast(a.ok ? pinSaid(next, wrote, hidden) : next ? "Could not pin it. Try again." : "Could not unpin it. Try again.");
      })
      .finally(() => setBusy(false));
  };
  return (
    <button
      type="button"
      class={props.class ? `u-ib ags-pin ${props.class}` : "u-ib ags-pin"}
      aria-label={`Pin ${props.title}`}
      title={on() ? "Unpin" : "Pin"}
      aria-pressed={on() ? "true" : "false"}
      aria-busy={busy() ? "true" : undefined}
      onClick={press}
    >
      <Ic i="i-pin" class="u-ic" />
    </button>
  );
}

/** One row, its thread read whole by id (title, origin), drawn from its picked fields until that comes. */
function AgentRow(props: { id: string; picked: Row; project: string; needs: ReadonlySet<string>; table: boolean }): JSX.Element {
  const full = useRow("thread", () => props.id);
  const row = (): Row => {
    const f = full();
    // The picked fields are the newer while the whole row is still read; the whole row's title and origin once it is.
    if (!f) return props.picked;
    const merged: Row = { ...f, ...props.picked };
    if (f.origin !== undefined) merged.origin = f.origin;
    return merged;
  };
  const opener = useOpener(row);
  const title = () => titleOf(row());
  const by = () => startedBy(row(), opener());
  const word = () => stateWord(row(), props.needs);
  const at = () => lastActive(row());
  const when = () => shortAgo(at(), now());
  const settled = () => str(row().state) === "archived";
  // The row stays listed as its thread settles or comes back, its trays changed under it (no Pin and Unread once
  // settled, Restore where Settle stood): left swiped, it closes.
  let swiped: HTMLElement | undefined;
  createEffect(settled, (is, was) => {
    if (swiped && was !== undefined && is !== was) closeSwipedRow(swiped);
  });
  const open = (e: MouseEvent) => {
    e.preventDefault();
    openThread(props.id, props.project);
  };
  const href = () => `#/p/${encodeURIComponent(props.project)}/t/${encodeURIComponent(props.id)}`;
  return (
    <Show
      when={props.table}
      fallback={
        // Two lines: the title, then who started it and when; the state word is the one thing at the row's end. On the
        // phone Pin is on the thread's own screen, so the row has none; a narrow desktop pane keeps it (7.5).
        // Swiped (a finger or a pen): right for Pin and Unread, left for More and Settle (Restore once settled), as the
        // sidebar's rows; a long swipe takes the first or the last.
        <li
          class="ags-r ags-r2 swr"
          data-id={props.id}
          ref={(li: HTMLLIElement) => {
            swiped = li;
            swipeable(li, {
              full: () => (settled() ? restore(props.id) : settleSaid(props.id, title())),
              fullLead: () => (settled() ? undefined : swipeLeadFull({ thread: props.id, name: title(), pinned: row().pinned === true, row: row() })),
            });
          }}
        >
          <Show when={!settled()}>
            <SwipeLead thread={props.id} name={title()} pinned={row().pinned === true} row={row()} />
          </Show>
          <a class="ags-a" href={href()} onClick={open}>
            <span class="ags-t" dir={nameDir(title())}>{title()}</span>
            {/* The line runs its words' way as a whole, so when it last moved comes after who started it. The comma between
                them is `.ags-by`'s own (agents.css), so a long one cut short takes it along. */}
            <span class="ags-l2" dir={nameDir(by())}>
              <span class="ags-by">{by()}</span>
              <Show when={when()}>
                <span class="ags-at num">
                  {" "}
                  <bdi>{when()}</bdi>
                </span>
              </Show>
            </span>
          </a>
          <span class={faultWord(word()) ? "ags-w fault" : "ags-w"}>{word()}</span>
          <Show when={!phone()}>
            <PinButton id={props.id} row={row()} title={title()} />
          </Show>
          <ThreadActions id={props.id} project={str(row().project) || null} name={title()} settled={settled()} pinned={settled() ? undefined : row().pinned === true} />
        </li>
      }
    >
      <tr class="ags-r" data-id={props.id}>
        <td class="ags-c ags-c1" dir={nameDir(title())}>
          <a class="ags-a ags-t" href={href()} onClick={open}>
            {title()}
          </a>
        </td>
        <td class="ags-c ags-c2" dir={nameDir(by())}>{by()}</td>
        <td class={faultWord(word()) ? "ags-c ags-c3 fault" : "ags-c ags-c3"}>{word()}</td>
        <td class="ags-c ags-c4 num">
          <Show when={at()}>{(t) => <time title={lastTurnTitle(t())}><bdi>{when()}</bdi></time>}</Show>
        </td>
        <td class="ags-c ags-c5">
          <PinButton id={props.id} row={row()} title={title()} />
        </td>
      </tr>
    </Show>
  );
}

export function AgentDiscussions(props: { project: string }): JSX.Element {
  const m = useModel();
  const hiveRoles = useRowsLoaded("role", () => ({ kind: "role", where: { "scope.project": props.project, project_role: "hive" } }));
  const hive = () => str(hiveRoles.rows()[0]?.id) || null;
  // A press of "Try again" reads the list again from the start.
  const [attempt, setAttempt] = createSignal(0);
  const spec = () => {
    attempt();
    const h = hive();
    return props.project && h ? { kind: "thread", where: { project: props.project, role: h } } : null;
  };
  const picks = usePicks(spec, AGENTS_PICKED);
  // On a working set (Wave S3b) the project's threads outside Discussions (`agent`: what agents and Pill opened,
  // workers, check-ins), last active first as this page orders them, are read a page at a time; the role's filter
  // above picks this page's rows from them.
  // Archived ones are listed too (Settled), and a Hive check-in that is a discussion sits in the hub's `settled` bucket
  // once settled: both buckets are read. Neither total is this page's (the `agent` bucket holds every worker, helper and
  // routine run), so "Load more" says no count, and it stays offered while either has more, the empty state included.
  const agentPage = usePage("threads", () => (props.project ? { project: props.project, bucket: "agent" as const } : null));
  const settledPage = usePage("threads", () => (props.project ? { project: props.project, bucket: "settled" as const } : null));
  const page = {
    hasMore: () => agentPage.hasMore() || settledPage.hasMore(),
    loading: () => agentPage.state().loading || settledPage.state().loading,
    more: () => {
      if (agentPage.hasMore()) agentPage.more();
      if (settledPage.hasMore()) settledPage.more();
    },
  };
  const listed = useListLoaded(spec);
  const rows = createMemo(() => {
    const { keys, picked } = picks();
    return agentsRows(keys, picked, hive());
  });
  const needs = () => m.needsThread();
  const [filter, setFilter] = createSignal<AgentsFilter>("all");
  const shown = createMemo(() => filterAgents(rows(), filter(), needs()));
  const [pages, setPages] = createSignal(1);
  createEffect(
    () => filter(),
    () => void setPages(1),
  );
  const visible = createMemo(() => shown().slice(0, pages() * AGENTS_PAGE));
  const more = () => moreWords(shown().length - visible().length);
  // Loaded: the copy has caught up and the list is in, or the project is known to have no Hive role.
  const loaded = () => status()?.caughtUp === true && ((hiveRoles.loaded() && !hive()) || listed() !== undefined);
  // A list that has not answered in 8 seconds did not load.
  const [late, setLate] = createSignal(false);
  createEffect(
    () => [attempt(), loaded()] as const,
    ([, done]) => {
      setLate(false);
      if (done) return;
      const t = setTimeout(() => setLate(true), AGENTS_LOAD_MS);
      return () => clearTimeout(t);
    },
  );
  // Rows already drawn stay: only a list that never answered says it did not load (an 8-second lag of the copy's
  // catching up is not a failure once rows are on screen).
  const failed = () => late() && !loaded() && rows().length === 0;
  const nothing = () => loaded() && rows().length === 0;
  // The screen's own width decides the table (ruling 4: the pane, never the window).
  const [wide, setWide] = createSignal(!phone());
  let host: HTMLElement | undefined;
  createEffect(
    () => phone(),
    (p) => {
      if (p || !host || typeof ResizeObserver === "undefined") return void setWide(!p);
      const ro = new ResizeObserver(([e]) => setWide((e?.contentRect.width ?? 0) >= AGENTS_TABLE_AT));
      ro.observe(host);
      setWide(host.getBoundingClientRect().width >= AGENTS_TABLE_AT);
      return () => ro.disconnect();
    },
  );
  const table = () => wide() && !phone();
  const count = () => countWords(shown().length, filter());
  // "None running" and "No check-ins" are said, not drawn: the empty state shows the words.
  const countDrawn = () => shown().length > 0;
  // Back to where Agent Activity was opened from; with nothing behind it in this session, the project's page.
  const up = (): Place => ({ project: props.project, screen: { kind: "none" } });
  const back = () => void goBack(up());
  const backTo = () => placeLabel(shownPreviousPlace() ?? up(), liveNames);
  return (
    <div class="main ags" ref={(el) => (host = el)}>
      <Page title="Agent Activity" titleId="ags-h" back={back} backLabel={backTo()} deskBack={listBack()} layout="wide" class="ags-page">
        <Show when={!failed()} fallback={<Fail text={AGENTS_FAILED} onRetry={() => setAttempt(attempt() + 1)} />}>
          <Show when={loaded() || rows().length > 0} fallback={<Skeleton lines={8} />}>
            <Show
              when={!nothing()}
              fallback={
                <Empty
                  title={emptyWords("all").title}
                  text={emptyWords("all").text}
                  icon="i-bubble"
                  actions={
                    page.hasMore() ? (
                      <Btn aria-busy={page.loading() ? "true" : undefined} onClick={() => page.more()}>
                        Load more
                      </Btn>
                    ) : undefined
                  }
                />
              }
            >
              <div class="ags-tools">
                <SegmentedControl
                  class="u-seg ags-seg"
                  aria-label="Show"
                  value={filter()}
                  onValueChange={(v: string | null) => {
                    if (!v) return;
                    // A segment chosen clicks under the finger, as a picker's wheel does.
                    hapticTick();
                    setFilter(v as AgentsFilter);
                  }}
                >
                  <For each={[...AGENTS_FILTERS]}>{([value, words]) => <SegmentedControlItem value={value}>{words}</SegmentedControlItem>}</For>
                </SegmentedControl>
                <span class="ags-n num" role="status" aria-live="polite">
                  <Show when={countDrawn()} fallback={<span class="u-sr">{count()}</span>}>
                    <bdi>{count()}</bdi>
                  </Show>
                </span>
              </div>
              <Show
                when={shown().length > 0}
                fallback={
                  <Empty
                    title={emptyWords(filter()).title}
                    text={emptyWords(filter()).text}
                    actions={<Btn onClick={() => setFilter("all")}>Show all</Btn>}
                  />
                }
              >
                <Show
                  when={table()}
                  fallback={
                    <ul class="ags-l" aria-labelledby="ags-h">
                      <For each={visible()} keyed={(r) => str(r.id)}>
                        {(row) => <AgentRow id={str(row().id)} picked={row()} project={props.project} needs={needs()} table={false} />}
                      </For>
                    </ul>
                  }
                >
                  <table class="ags-tbl" aria-labelledby="ags-h">
                    <thead>
                      <tr class="ags-hd">
                        <th scope="col" class="ags-c">Discussion</th>
                        <th scope="col" class="ags-c">Started by</th>
                        <th scope="col" class="ags-c">State</th>
                        <th scope="col" class="ags-c">Last active</th>
                        <th scope="col" class="ags-c">
                          <span class="u-sr">Pin</span>
                        </th>
                      </tr>
                    </thead>
                    <tbody>
                      <For each={visible()} keyed={(r) => str(r.id)}>
                        {(row) => <AgentRow id={str(row().id)} picked={row()} project={props.project} needs={needs()} table />}
                      </For>
                    </tbody>
                  </table>
                </Show>
                <Show when={more()}>
                  {(words) => (
                    <div class="ags-more">
                      <Btn onClick={() => setPages(pages() + 1)}>{words()}</Btn>
                    </div>
                  )}
                </Show>
                {/* Every row read is drawn and the hub holds more: the next page. */}
                <Show when={!more() && page.hasMore()}>
                  <div class="ags-more">
                    <Btn aria-busy={page.loading() ? "true" : undefined} onClick={() => page.more()}>
                      Load more
                    </Btn>
                  </div>
                </Show>
              </Show>
            </Show>
          </Show>
        </Show>
      </Page>
    </div>
  );
}
