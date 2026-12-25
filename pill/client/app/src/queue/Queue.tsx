// The queue (board 10h, "Queue"): a place's own. What runs now, by place,
// with how full each place is, and by cloud sandbox provider, how many run
// there; then what is queued, by what it waits for (a place, a role, a model
// that is down, a resource), first to run on top.
// An entry opens in place to its outcome and two actions: Run next, Take out
// of the queue. Opened from the project's menu, or from search.
// A running entry says how long its turn has run (`running_since`).
// From Home it is Home's own queue, and with All projects every project's,
// each entry saying which.

import { For, Show, createMemo, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { back, openThread, phone, place } from "../route";
import { backLabel } from "../shell/backLabel";
import { Switch } from "@ui-sdk/solid/switch";
import { useRows } from "../sync";
import { sendSaid } from "../shell/sendSaid";
import { Ic, Pg, cap, iso, now, ran, str } from "../ui";
import { everywhere, setEverywhere } from "./scope";
import { entryIn, groupRunning, jobEntries, queueOrder, sandboxRoom, waitsFor as waitsForOf, waitsKey } from "./waits";
import { useSandboxNow } from "./sandboxNow";
import { runningSandboxOf } from "../thread/execLocation";
import { CopyIdButton } from "../CopyId";
import { SyncChromeStatus, SyncOfflineBar } from "../shell/InitialSync";
import type { WaitFacts } from "./waits";

const SHOWN = 5;

function Fold(props: { id: string; open: boolean; head: JSX.Element; children: JSX.Element; ordered?: boolean }): JSX.Element {
  // Follows its open prop until it is opened or closed by hand. Running groups always start open; queued groups open
  // only while first, so a group drawn second while the queue is still arriving, then left first, opens.
  const [chosen, setChosen] = createSignal<boolean | null>(null);
  const open = () => chosen() ?? props.open;
  const setOpen = (v: boolean) => setChosen(v);
  return (
    <li class="qg">
      <button type="button" class="qh" aria-expanded={open() ? "true" : "false"} aria-controls={props.id} onClick={() => setOpen(!open())}>
        {props.head}
      </button>
      <Show when={open()}>{props.ordered ? <ol class="qes" id={props.id}>{props.children}</ol> : <ul class="qes" id={props.id}>{props.children}</ul>}</Show>
    </li>
  );
}

/** `by`: what each is, so a row written anew (its turn moved, said to run next) stays the one it is, open and focused. */
function More<T>(props: { items: T[]; by: (t: T) => string; children: (t: () => T) => JSX.Element }): JSX.Element {
  const [all, setAll] = createSignal(false);
  return (
    <>
      <For each={all() ? props.items : props.items.slice(0, SHOWN)} keyed={(t) => props.by(t)}>
        {(t) => props.children(t)}
      </For>
      <Show when={!all() && props.items.length > SHOWN}>
        <li class="qe mo">
          <button type="button" class="qm" onClick={() => setAll(true)}>
            All {props.items.length.toLocaleString("en-US")}
          </button>
        </li>
      </Show>
    </>
  );
}

/** Who an entry is for: the thread or the job that waits. */
const whoOf = (e: Row): string => {
  const w = (e.who ?? {}) as Row;
  return `${str(w.kind)}:${str(w.thread ?? w.job)}`;
};

function Entry(props: { e: Row; thread: Row | undefined; outcome: string; project?: string; id: string }): JSX.Element {
  const [open, setOpen] = createSignal(false);
  const who = () => props.e.who as Row;
  const queued = () => Math.max(0, now() - Number(props.e.entered_at ?? now()));
  const thread = () => (who().kind === "thread" ? str(who().thread) || null : null);
  return (
    <li class={thread() ? "qe cpw" : "qe"}>
      <button type="button" class="qeb" aria-expanded={open() ? "true" : "false"} aria-controls={props.id} onClick={() => setOpen(!open())}>
        <span class="qn">
          <Ic i="i-chev" class="ic s cv" />
          <span class="one">{iso(str(props.thread?.title) || str(props.e.title) || "A job")}</span>
        </span>
        <span class="qw one">
          <Show
            when={props.project === undefined}
            fallback={
              <>
                <span class="sr">, in </span>
                {iso(props.project)}
              </>
            }
          >
            <Show when={props.outcome} fallback={<span class="q">No outcome</span>}>
              <span class="sr">, for </span>
              {iso(props.outcome)}
            </Show>
          </Show>
        </span>
        <span class="qa num">
          <span class="sr">, queued for </span>
          <bdi>{ran(queued())}</bdi>
        </span>
      </button>
      <Show when={thread()}>{(id) => <CopyIdButton id={id()} kind="thread" class="ib cpr" small label={str(props.thread?.title) ? `Copy ID for ${str(props.thread?.title)}` : undefined} />}</Show>
      <Show when={open()}>
        <div class="qd" id={props.id}>
          <Show when={props.outcome || props.project !== undefined}>
            <dl class="lv qdo">
              <Show when={props.project !== undefined}>
                <dt class="qnf">Project</dt>
                <dd class="qnf">{iso(props.project)}</dd>
              </Show>
              <Show when={props.outcome}>
                <dt>Outcome</dt>
                <dd>{iso(props.outcome)}</dd>
              </Show>
            </dl>
          </Show>
          <p class="qda">
            {/* One button, as a thread's own wait has it (thread/SlotWait.tsx): the focus stays on it once it is said. */}
            <button type="button" class="btn ton qb" aria-disabled={props.e.run_next ? "true" : undefined} onClick={() => !props.e.run_next && sendSaid("queue.run_next", { who: who() }, "Couldn't run it next")}>
              {props.e.run_next ? "Up next" : "Run next"}
            </button>
            <button type="button" class="btn ton qx" onClick={() => sendSaid("queue.cancel", { who: who() }, "Couldn't take it out of the queue")}>
              Take out of the queue
            </button>
          </p>
        </div>
      </Show>
    </li>
  );
}

/** `project`: the one the frame shows it under (App's `shownProject`), so a move still waiting on its thread never redraws this one for the next project. */
export function Queue(props: { project?: string | null } = {}): JSX.Element {
  const project = () => (props.project === undefined ? place().project : props.project);
  const threads = useRows("thread", () => ({ kind: "thread" }));
  const entries = useRows("queue_entry", () => ({ kind: "queue_entry" }));
  const places = useRows("place", () => ({ kind: "place" }));
  const roles = useRows("role", () => ({ kind: "role" }));
  const models = useRows("model", () => ({ kind: "model" }));
  const resources = useRows("resource", () => ({ kind: "resource" }));
  const accounts = useRows("account", () => ({ kind: "account" }));
  const workspace = useRows("workspace", () => ({ kind: "workspace" }));
  const outcomes = useRows("outcome", () => ({ kind: "outcome" }));
  const projects = useRows("project", () => ({ kind: "project" }));
  const nodes = useRows("node", () => ({ kind: "node" }));
  const byId = (rows: () => Row[]) => createMemo(() => new Map(rows().map((r) => [str(r.id), r])));
  const thread = byId(threads);
  const placeOf = byId(places);
  const nodeOf = byId(nodes);
  const projectOf = byId(projects);
  const roleOf = byId(roles);
  const outcomeOf = byId(outcomes);
  // Home's own, or with All projects every project's.
  const all = () => !project() && everywhere();
  const here = (t: Row | undefined) => all() || (str(t?.project) || null) === project();
  const jobs = useRows("job", () => ({ kind: "job", where: { state: "queued" } }));
  // How full the providers are: only while a thread runs or work waits in one.
  const sandboxNow = useSandboxNow(() => ((workspace()[0]?.sandbox_providers as Row[] | undefined) ?? []).length > 0 && (jobs().some((j) => j.sandbox) || entries().some((e) => (e.waits_for as Row | undefined)?.kind === "sandbox") || threads().some((t) => t.state === "running" && !t.place)));
  const compartments = useRows("compartment", () => ({ kind: "compartment" }));
  const projectName = (id: unknown) => str(projects().find((p) => p.id === id)?.name) || "Home";
  const running = createMemo(() => threads().filter((t) => t.state === "running"));
  // Running now, by place with how full each place is (every project's threads count), and in cloud sandboxes by
  // provider, where the badge says it runs. With All projects a group's threads take turns by project, so its first
  // few rows show each project at work there, not the busiest one's alone.
  const runs = createMemo(() =>
    groupRunning(running().filter(here), running(), { places: placeOf(), nodes: nodeOf(), projects: projectOf(), roles: roleOf(), workspace: workspace()[0], sandboxOf: runningSandboxOf, roomOf: (id) => sandboxRoom(sandboxNow(), id) }, all()),
  );
  // Sandbox jobs waiting for a slot stand after what waits in the queue itself: their line is the hub's scheduler's.
  const queued = createMemo(() => {
    const mine = (e: Row) => all() || entryIn(e, project());
    const by = new Map<string, Row[]>();
    for (const e of [...queueOrder(entries().filter(mine)), ...jobEntries(jobs(), (id) => (thread().has(id) ? (thread().get(id)!.project ?? null) : undefined)).filter(mine)]) by.set(waitsKey(e), [...(by.get(waitsKey(e)) ?? []), e]);
    return [...by.values()];
  });
  const count = createMemo(() => queued().reduce((n, g) => n + g.length, 0));
  const threadOf = (e: Row) => {
    const w = e.who as Row;
    return w.kind === "thread" ? thread().get(str(w.thread)) : undefined;
  };
  const outcomeTitle = (t: Row | undefined) => str(outcomeOf().get(str(((t?.outcomes as string[] | undefined) ?? [])[0]))?.title);
  /** What a queued group waits for, its name and the quiet word beside it. */
  const facts = (): WaitFacts => ({
    places: placeOf(),
    roles: roleOf(),
    models: models(),
    resources: resources(),
    compartments: compartments(),
    accounts: accounts(),
    hubState: str(workspace()[0]?.hub_state),
    projectState: (id) => str(projects().find((p) => p.id === id)?.state),
    running: running(),
    ownAssistant: str(workspace()[0]?.assistant_thread) || null,
    projectName,
    sandboxes: (workspace()[0]?.sandbox_providers as Row[] | undefined) ?? [],
    sandboxNow: sandboxNow(),
  });
  const waitsFor = (e: Row) => waitsForOf(e, facts());
  const where = () => (project() ? str(projects().find((p) => p.id === project())?.name) : "Home");
  const everyProject = () => (
    <Show when={!project()}>
      <span class="mhs">
        <span id="q-all-l">All projects</span>
        <Switch class="u-switch" checked={everywhere()} aria-labelledby="q-all-l" onCheckedChange={(v: boolean) => setEverywhere(v)}>
          <i />
        </Switch>
      </span>
    </Show>
  );
  // What the middle column says: the role in a project; from Home its model, or with every project the project.
  const middle = () => (all() ? "Project" : project() ? "Role" : "Model");
  // A flat ledger section's head: one h2 on desktop and phone alike, its count beside it in tabular figures.
  const heading = (id: string, name: string, n: number) => (
    <h2 id={id} class="q-sh">
      {name}
      <Show when={n > 0}>
        <span class="ct num">{n.toLocaleString("en-US")}</span>
      </Show>
    </h2>
  );
  return (
    <div class="main s10h">
      <Show
        when={!phone()}
        fallback={
          <header class="pgh">
            <button type="button" class="ib" aria-label={backLabel()} title={backLabel()} onClick={() => void back()}>
              <Ic i="i-back" />
            </button>
            <div class="who">
              <h1>Queue</h1>
              <p class="sub">
                <span>{where()}</span>
              </p>
            </div>
            {/* One end for the bar: the sync word and All projects side by side, never drawn over one another. */}
            <span class="pgh-end">
              <SyncChromeStatus />
              {everyProject()}
            </span>
          </header>
        }
      >
        <header class="mh">
          <h1>Queue</h1>
          <SyncChromeStatus />
          {everyProject()}
        </header>
      </Show>
      <SyncOfflineBar />
      <section class="q-sec" aria-labelledby="q-rh">
        {heading("q-rh", "Running", runs().reduce((n, g) => n + g.threads.length, 0))}
        <Show when={runs().length} fallback={<p class="nil">Nothing running</p>}>
          <ul class="qgs qrn">
            <For each={runs()} keyed={(g) => g.key}>
              {(g, n) => (
                <Fold
                  id={`q-r-${n()}`}
                  // What runs now is never folded away: a machine full of threads sends the next to another, so
                  // running work spreads over places, and each place's list is short (its first few, then All).
                  open
                  head={
                    <>
                      <span class="qhn">
                        <Ic i="i-chev" class="ic s cv" />
                        <b class="one">{iso(g().name)}</b>
                      </span>
                      <Show when={g().kind}>
                        <span class="qf q one">{g().kind}</span>
                      </Show>
                      <span class="ct num">
                        <bdi>{g().sandbox && !g().slots ? `${g().threads.length.toLocaleString("en-US")} running` : `${g().used} of ${g().slots} slots`}</bdi>
                      </span>
                    </>
                  }
                >
                  <li class="qhd" aria-hidden="true">
                    <span>Thread</span>
                    <span>{middle()}</span>
                    <span>Running</span>
                  </li>
                  <More items={g().threads} by={(t) => str(t.id)}>
                    {(t) => (
                      <li class="qe rn cpw">
                        <span class="qn">
                          <button type="button" class="qo one" onClick={() => openThread(str(t().id), str(t().project) || null)}>
                            {iso(str(t().title))}
                          </button>
                        </span>
                        <Show
                          when={!all()}
                          fallback={
                            <span class="qr q one">
                              <span class="sr">, in </span>
                              {iso(projectName(t().project))}
                            </span>
                          }
                        >
                          <span class="qr one">
                            <Pg harness={str(t().harness)} />
                            {iso((project() && cap(str(roleOf().get(str(t().role))?.name))) || str(t().model) || "Agent")}
                          </span>
                        </Show>
                        <span class="qa num">
                          <Show when={t().running_since}>
                            <span class="sr">, for </span>
                            <bdi>{ran(now() - Number(t().running_since))}</bdi>
                          </Show>
                        </span>
                        <CopyIdButton id={str(t().id)} kind="thread" class="ib cpr" small label={str(t().title) ? `Copy ID for ${str(t().title)}` : undefined} />
                      </li>
                    )}
                  </More>
                </Fold>
              )}
            </For>
          </ul>
        </Show>
      </section>
      <section class="q-sec" aria-labelledby="q-qh">
        {heading("q-qh", "Queued", count())}
        <Show when={count()} fallback={<p class="nil">Nothing queued</p>}>
          <ol class="qgs">
            <For each={queued()} keyed={(g) => waitsKey(g[0]!)}>
              {(g, n) => {
                const w = () => waitsFor(g()[0]!);
                return (
                  <Fold
                    id={`q-q-${n()}`}
                    open={n() === 0}
                    ordered
                    head={
                      <>
                        <span class="qhn">
                          <Ic i="i-chev" class="ic s cv" />
                          <b class="one">{iso(w()[0])}</b>
                        </span>
                        <Show when={w()[1]}>
                          <span class={w()[2] ? "qf ms one" : "qf q one"}>{iso(w()[1])}</span>
                        </Show>
                        <span class="ct num">
                          <bdi>{g().length.toLocaleString("en-US")} queued</bdi>
                        </span>
                      </>
                    }
                  >
                    <li class="qhd" aria-hidden="true">
                      <span>{(g()[0]!.who as Row).kind === "job" ? "Job" : "Thread"}</span>
                      <span>{all() ? "Project" : "Outcome"}</span>
                      <span>Waiting</span>
                    </li>
                    <More items={g()} by={whoOf}>
                      {(e) => {
                        // Read in the props, so a thread that comes after its entry is still named.
                        return <Entry e={e()} thread={threadOf(e())} outcome={outcomeTitle(threadOf(e()))} project={all() ? (e().placed === false ? "" : projectName(e().project ?? threadOf(e())?.project)) : undefined} id={`q-e-${str((e().who as Row).thread ?? (e().who as Row).job)}`} />;
                      }}
                    </More>
                  </Fold>
                );
              }}
            </For>
          </ol>
        </Show>
      </section>
    </div>
  );
}
