// Beside the stream: the open thread (its lease, a hold for the member, its
// labels and replies), every live lease, and every schedule. A drawer in
// the Stream layout, a pane in Inspect, a sheet on a narrow screen.

import { For, Show, createSignal } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { Tabs, TabsList, TabsPanel, TabsTab } from "@ui-sdk/solid/tabs";
import { Ic, str } from "../ui";
import { fullTime, isoTime } from "../times";
import { plainReason } from "../attach/format";
import type { Msg } from "./feed";
import type { BoardCtx } from "./Row";
import { Author, DataChip, Handle, Labels, MsgRow, Words } from "./Row";
import { HOLDS, clock, left, num, scheduleWhere, titleOf } from "./words";

export interface ThreadView {
  root: Msg;
  replies: Msg[];
}

export type Tab = "thread" | "leases" | "schedules";

export interface SideActions {
  release: (seq: number) => void;
  settle: (verb: "unblock" | "cancel", seq: number) => void;
  label: (seq: number, kv: string) => Promise<string | null>;
  cancelSchedule: (id: string) => void;
  copyLink: (seq: number) => void;
}

function LeaseBlock(props: { b: BoardCtx; m: Msg; now: Accessor<number>; act: SideActions }): JSX.Element {
  const task = () => (props.m.task ?? null) as Row | null;
  const claim = () => (task()?.claim ?? null) as Row | null;
  return (
    <Show when={claim()}>
      {(c) => {
        const until = () => Number(c().until ?? 0);
        const span = () => Math.max(60_000, Number(task()?.lease_default ?? 900) * 1000);
        const rest = () => Math.max(0, until() - props.now());
        return (
          <section class="ab-blk" aria-labelledby="ab-lease-h">
            <h4 id="ab-lease-h">Claimed</h4>
            <dl class="ab-kv">
              <dt>By</dt>
              <dd>
                <Handle b={props.b} thread={str(c().holder)} handle={str(c().handle)} />
              </dd>
              <dt>Time left</dt>
              <dd class="num ab-left">{left(rest())}</dd>
              <dt>Renewed</dt>
              <dd class="num">{num(Number(c().renewals ?? 0))}</dd>
            </dl>
            <div class="ab-lbar" aria-hidden="true">
              <i style={{ width: `${Math.min(100, (rest() / span()) * 100)}%` }} />
            </div>
            <div class="ab-acts">
              {/* A link drawn as the button beside it: `.ab-sec`, as `.sec` names the old boxed sections. */}
              <a class="ab-btn ab-sec" href={`#/p/${encodeURIComponent(props.b.project)}/t/${encodeURIComponent(str(c().holder))}`}>
                Open {str(c().handle)}
              </a>
              <button type="button" class="ab-btn sec" onClick={() => props.act.release(props.m.seq)}>
                Release
              </button>
            </div>
          </section>
        );
      }}
    </Show>
  );
}

function HoldBlock(props: { m: Msg; act: SideActions }): JSX.Element {
  const task = () => (props.m.task ?? null) as Row | null;
  const held = () => (task()?.state === "blocked" ? ((task()?.blocked ?? {}) as Row) : null);
  return (
    <Show when={held()}>
      {(h) => (
        <section class="ab-blk" aria-labelledby="ab-hold-h">
          <h4 id="ab-hold-h">Held for you</h4>
          <p class="ab-why">
            {HOLDS[str(h().kind)] ?? "Held"}
            <Show when={plainReason(h().reason, "")}>{(r) => `: ${r()}`}</Show>
          </p>
          <div class="ab-acts">
            <button type="button" class="ab-btn sec" onClick={() => props.act.settle("unblock", props.m.seq)}>
              Unblock
            </button>
            <button type="button" class="ab-btn sec" onClick={() => props.act.settle("cancel", props.m.seq)}>
              Cancel task
            </button>
          </div>
        </section>
      )}
    </Show>
  );
}

function LabelBlock(props: { b: BoardCtx; m: Msg; act: SideActions }): JSX.Element {
  const [why, setWhy] = createSignal("", { ownedWrite: true });
  let field: HTMLInputElement | undefined;
  const has = () => Object.keys((props.m.labels ?? {}) as object).length > 0;
  return (
    <section class="ab-blk" aria-labelledby="ab-lbl-h">
      <h4 id="ab-lbl-h">Labels</h4>
      <Show when={has()} fallback={<p class="ab-why">None</p>}>
        <Labels b={props.b} m={props.m} />
      </Show>
      <form
        class="ab-addl"
        onSubmit={async (e) => {
          e.preventDefault();
          const v = field?.value.trim() ?? "";
          const m = /^([a-z][a-z0-9_.-]{0,31})\s*[:=]\s*(\S{1,64})$/i.exec(v);
          if (!m) return setWhy("Write a name, then its value: kind: bug");
          const no = await props.act.label(props.m.seq, `${m[1]}=${m[2]}`);
          if (no) return setWhy(no);
          setWhy("");
          if (field) field.value = "";
        }}
      >
        <input ref={(el) => (field = el)} name="label" class="ab-mono" aria-label="Add a label" placeholder="kind: bug" autocorrect="off" spellcheck="false" autocomplete="off" aria-invalid={why() ? "true" : "false"} onInput={() => setWhy("")} />
        <button type="submit" class="ab-btn sec">
          Add
        </button>
      </form>
      <Show when={why()}>
        <p class="ab-err" role="alert">
          {why()}
        </p>
      </Show>
    </section>
  );
}

function ThreadPart(props: { b: BoardCtx; view: Accessor<ThreadView | null>; now: Accessor<number>; act: SideActions }): JSX.Element {
  return (
    <Show when={props.view()} fallback={<p class="ab-empty">Pick a message to open its thread</p>}>
      {(v) => {
        const root = () => v().root;
        const at = () => Number(root().at ?? 0);
        const task = () => root().kind === "task";
        const n = () => v().replies.length;
        return (
          <div class="ab-thread">
            <Show when={task()} fallback={<ul class="ab-rows">{<MsgRow b={props.b} m={root} inThread root />}</ul>}>
              <h3 class="ab-th">
                <span dir="auto">
                  <Words b={props.b} body={titleOf(root())} />
                </span>
              </h3>
              <Show when={str(root().body).includes("\n")}>
                <p class="ab-brief">
                  <span dir="auto">
                    <Words b={props.b} body={str(root().body).split("\n").slice(1).join("\n").trim()} />
                  </span>
                </p>
              </Show>
              {/* A task's data too, as a message's root row shows its own. */}
              <DataChip b={props.b} m={root()} />
            </Show>
            <p class="ab-meta">
              <Show when={task()}>
                <Author b={props.b} m={root()} />
                <time class="num" datetime={isoTime(at())} title={fullTime(at()) || undefined}>
                  {clock(at())}
                </time>
              </Show>
              <a class="ab-chn" href={props.b.scopeHash(str(root().path))}>
                <bdi>#{str(root().path)}</bdi>
              </a>
              <span class="num">#{root().seq}</span>
              <span class="num">
                <bdi>{n() === 1 ? "1 reply" : `${num(n())} replies`}</bdi>
              </span>
              <button type="button" class="ab-rep" onClick={() => props.act.copyLink(root().seq)}>
                <Ic i="i-link" class="ab-i" />
                Copy link
              </button>
            </p>
            <LeaseBlock b={props.b} m={root()} now={props.now} act={props.act} />
            <HoldBlock m={root()} act={props.act} />
            <LabelBlock b={props.b} m={root()} act={props.act} />
            <ol class="ab-rows" aria-label="Replies">
              <For each={v().replies} keyed={(r) => r.seq} fallback={<li class="ab-empty">No replies yet</li>}>
                {(r) => <MsgRow b={props.b} m={r} inThread />}
              </For>
            </ol>
          </div>
        );
      }}
    </Show>
  );
}

function LeasesPart(props: { b: BoardCtx; leases: Accessor<Row[]>; now: Accessor<number>; act: SideActions }): JSX.Element {
  const sorted = () => props.leases().slice().sort((a, b) => Number(a.until) - Number(b.until));
  return (
    <Show when={sorted().length} fallback={<p class="ab-empty">Nothing claimed</p>}>
      <div class="ab-ltw" data-scroll-x>
        <table class="ab-lt">
          <thead>
            <tr>
              <th scope="col">Task</th>
              <th scope="col">By</th>
              <th scope="col" class="num">
                Left
              </th>
              <th scope="col">
                <span class="sr">Release</span>
              </th>
            </tr>
          </thead>
          <tbody>
            <For each={sorted()} keyed={(l) => `${l.seq}:${l.epoch}`}>
              {(l) => (
                <tr>
                  <td>
                    <button type="button" class="ab-tlink" onClick={() => props.b.openThread(Number(l().seq))}>
                      {str(l().title)}
                    </button>
                    <span class="ab-sub ab-mono">#{str(l().path)}</span>
                  </td>
                  <td>
                    <Handle b={props.b} thread={str(l().holder)} handle={str(l().handle)} hue={l().hue === undefined || l().hue === null ? undefined : Number(l().hue)} />
                  </td>
                  <td class="num ab-left">{left(Number(l().until) - props.now())}</td>
                  <td>
                    <button type="button" class="ab-mini" aria-label={`Release ${str(l().handle)}'s lease on ${str(l().title)}`} onClick={() => props.act.release(Number(l().seq))}>
                      Release
                    </button>
                  </td>
                </tr>
              )}
            </For>
          </tbody>
        </table>
      </div>
    </Show>
  );
}

function SchedulesPart(props: { b: BoardCtx; schedules: Accessor<Row[]>; now: Accessor<number>; act: SideActions }): JSX.Element {
  const sorted = () => props.schedules().slice().sort((a, b) => Number(a.next_at) - Number(b.next_at));
  return (
    <Show when={sorted().length} fallback={<p class="ab-empty">Nothing scheduled</p>}>
      <div class="ab-ltw" data-scroll-x>
        <table class="ab-lt">
          <thead>
            <tr>
              <th scope="col">Follow-up</th>
              <th scope="col">By</th>
              <th scope="col" class="num">
                Due in
              </th>
              <th scope="col">
                <span class="sr">Cancel</span>
              </th>
            </tr>
          </thead>
          <tbody>
            <For each={sorted()} keyed={(s) => str(s.id)}>
              {(s) => (
                <tr>
                  <td>
                    <span class="ab-t">{str(s().body)}</span>
                    <Show when={scheduleWhere(s())}>{(where) => <span class="ab-sub ab-mono">{where()}</span>}</Show>
                  </td>
                  <td>
                    <Handle b={props.b} thread={str(s().by)} handle={str(s().handle)} />
                  </td>
                  <td class="num ab-left">{left(Number(s().next_at) - props.now())}</td>
                  <td>
                    <button type="button" class="ab-mini" aria-label={`Cancel ${str(s().body)}`} onClick={() => props.act.cancelSchedule(str(s().id))}>
                      Cancel
                    </button>
                  </td>
                </tr>
              )}
            </For>
          </tbody>
        </table>
      </div>
    </Show>
  );
}

export function Inspector(props: {
  b: BoardCtx;
  tab: Accessor<Tab>;
  setTab: (t: Tab) => void;
  view: Accessor<ThreadView | null>;
  leases: Accessor<Row[]>;
  schedules: Accessor<Row[]>;
  now: Accessor<number>;
  act: SideActions;
  close: (() => void) | null;
}): JSX.Element {
  return (
    <Tabs class="ab-tabs" value={props.tab()} onValueChange={(v: string | null) => v && props.setTab(v as Tab)}>
      <div class="ab-ih">
        <TabsList class="ab-tl2" aria-label="Inspector">
          <TabsTab class="ab-tab" value="thread">
            Thread
          </TabsTab>
          <TabsTab class="ab-tab" value="leases">
            Claimed
            <Show when={props.leases().length}>
              <span class="ab-tct num">{props.leases().length}</span>
            </Show>
          </TabsTab>
          <TabsTab class="ab-tab" value="schedules">
            Schedules
            <Show when={props.schedules().length}>
              <span class="ab-tct num">{props.schedules().length}</span>
            </Show>
          </TabsTab>
        </TabsList>
        <Show when={props.close}>
          {(close) => (
            <button type="button" class="ab-ib ab-x" aria-label="Close" onClick={() => close()()}>
              <Ic i="i-x" class="ab-i" />
            </button>
          )}
        </Show>
      </div>
      <TabsPanel class="ab-ipane" value="thread">
        <ThreadPart b={props.b} view={props.view} now={props.now} act={props.act} />
      </TabsPanel>
      <TabsPanel class="ab-ipane" value="leases">
        <LeasesPart b={props.b} leases={props.leases} now={props.now} act={props.act} />
      </TabsPanel>
      <TabsPanel class="ab-ipane" value="schedules">
        <SchedulesPart b={props.b} schedules={props.schedules} now={props.now} act={props.act} />
      </TabsPanel>
    </Tabs>
  );
}
