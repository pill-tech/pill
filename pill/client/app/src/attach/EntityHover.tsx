// One hover card for every entity chip in the app (`[data-entity][data-kind]`:
// a sent message's chips, a reference bar's, and the chips an agent's words
// are marked with), mounted once: a pause on a chip with a mouse or a pen, or
// keyboard focus on one, shows a short overview of what it names. A task: where
// it stands, who has it, what it waits on. A thread: its kind, its live state,
// when it last spoke and what. An outcome: its tasks by where they stand. And a
// project's, an ask's, a notice's, a wiki page's, a page's, a routine's and a
// board post's few facts. Drawn at once from the device's own rows, the hub's answer
// (`entities.resolve`, asked as the pointer arrives) filling in what they lack.
// A tap never opens it: on a touch screen a chip opens what it names.

import { For, Match, Show, Switch, createEffect, createMemo, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import { HoverCard, HoverCardContent, createHoverCardController } from "@ui-sdk/solid/hover-card";
import type { Row } from "@pill/sync";
import { place } from "../route";
import { TASK_WORDS } from "../board/words";
import { useModel } from "../model";
import { modelWords } from "../thread/Thread";
import { status, useRow, warm } from "../sync";
import { Ic, Pg, ProjectIcon, harnessName, now, str } from "../ui";
import { entityDetail, entityOf, resolveEntityDetail, titleNow } from "./entities";
import { noticeSheetParts } from "../asks/mobileInbox";
import type { Entity } from "./entityIds";
import {
  KIND_LABEL,
  NO_COUNTS,
  THREAD_LOOK,
  TASK_LOOK,
  agoWords,
  askStateLabel,
  capName,
  cleanWords,
  countCells,
  dayWords,
  fullTime,
  lastAt,
  noticeStateLabel,
  outcomeStateLabel,
  projectStateLabel,
  routineStateLabel,
  scheduleWords,
  taskStatusOf,
  threadKindLabel,
  threadKindOf,
  threadLive,
  wikiStateLabel,
} from "./entityMeta";
import type { OutcomeCounts, StateLook } from "./entityMeta";

/** What the card is open on: the chip, by its kind and id. */
interface Target {
  kind: string;
  id: string;
  el: HTMLElement;
}

/** How long a pause opens the card, from closed; moving straight to another chip while open; leaving closes it. */
const OPEN_MS = 260;
const SWITCH_MS = 80;
const CLOSE_MS = 160;
const FOCUS_MS = 320;
/** How long a pause on a chip asks the hub for its card, ahead of opening: a pointer sweeping past chips asks nothing. */
const PREFETCH_MS = 120;

const CHIP = "[data-entity][data-kind]";

const n = (v: unknown): number => (typeof v === "number" && Number.isFinite(v) ? v : 0);
const words = (text: unknown) => cleanWords(str(text), (id) => titleNow(id));

/** The kind as the rows spell it: a reference's `task` is an item. */
const rowKind = (kind: string) => (kind === "task" ? "item" : kind);

export function EntityHoverHost(): JSX.Element {
  const card = createHoverCardController<Target>();
  // What the card shows, held here: its rows are watched under this host, never inside the card's render function,
  // which runs where nothing it watches would wake it.
  const [shown, setShown] = createSignal<Target | null>(null, { ownedWrite: true });
  let current: Target | null = null;
  let opening: ReturnType<typeof setTimeout> | undefined;
  let asking: ReturnType<typeof setTimeout> | undefined;
  let closing: ReturnType<typeof setTimeout> | undefined;
  let pending: HTMLElement | null = null;
  let held: HTMLElement | null = null;
  /** The card's element while it is drawn. */
  const card$ = (): HTMLElement | null => (held?.isConnected ? held : (held = document.querySelector<HTMLElement>('[data-slot="hover-card-content"].ehc')));
  const stopOpening = () => {
    clearTimeout(opening);
    opening = undefined;
    clearTimeout(asking);
    asking = undefined;
    pending = null;
  };
  const stopClosing = () => {
    clearTimeout(closing);
    closing = undefined;
  };
  const close = () => {
    stopOpening();
    stopClosing();
    if (card.isOpen()) card.close();
    current = null;
  };
  const chipOf = (t: EventTarget | null): HTMLElement | null => {
    const el = (t as Element | null)?.closest?.<HTMLElement>(CHIP) ?? null;
    // A chip inside the card itself (none today) never opens another over it.
    return el && !card$()?.contains(el) && el.dataset.entity ? el : null;
  };
  const show = (el: HTMLElement, after: number) => {
    stopOpening();
    stopClosing();
    const target: Target = { kind: rowKind(el.dataset.kind!), id: el.dataset.entity!, el };
    pending = el;
    // Asked once the pointer pauses, ahead of the card: the answer is usually here before it opens, so nothing moves
    // once it has. A kept answer the chip's own live state has moved past is asked again.
    asking = setTimeout(() => {
      asking = undefined;
      const kept = entityDetail(target.id);
      const stale = !!kept && !!el.dataset.state && !!kept.task_status && kept.task_status !== el.dataset.state;
      void resolveEntityDetail(target.id, Date.now(), stale);
      if (target.kind === "thread") warm(target.id);
    }, Math.min(PREFETCH_MS, after));
    opening = setTimeout(() => {
      opening = undefined;
      pending = null;
      if (!el.isConnected) return;
      current = target;
      const r = el.getBoundingClientRect();
      at = { x: r.left, y: r.top };
      setShown(target);
      void card.open({ payload: target, anchor: el });
    }, after);
  };
  const leave = () => {
    stopOpening();
    if (!card.isOpen()) return;
    stopClosing();
    closing = setTimeout(close, CLOSE_MS);
  };

  const onOver = (e: PointerEvent) => {
    if (e.pointerType === "touch") return;
    if (card$()?.contains(e.target as Node)) {
      stopClosing();
      return;
    }
    const el = chipOf(e.target);
    if (!el) {
      // Its chip was redrawn under the pointer (a sent message, as the hub's copy lands): no `pointerout` ever came from
      // it, so the pointer resting on anything else is what says it left.
      if (current && !current.el.isConnected && !closing) leave();
      return;
    }
    if (current?.el === el && card.isOpen()) {
      stopClosing();
      return;
    }
    if (opening && pending === el) return;
    show(el, card.isOpen() ? SWITCH_MS : OPEN_MS);
  };
  const onOut = (e: PointerEvent) => {
    if (e.pointerType === "touch") return;
    const from = chipOf(e.target);
    const to = e.relatedTarget as Node | null;
    if (from) {
      if (to && from.contains(to)) return;
      if (to && card$()?.contains(to)) return;
      leave();
      return;
    }
    if (card$()?.contains(e.target as Node) && !(to && (card$()!.contains(to) || current?.el.contains(to)))) leave();
  };
  // A press anywhere (the chip's own opens what it names) closes the card at once, and a pending one never opens.
  const onDown = (e: PointerEvent) => {
    if (card$()?.contains(e.target as Node)) return;
    close();
  };
  const onFocusIn = (e: FocusEvent) => {
    const el = chipOf(e.target);
    if (!el) {
      // Focus gone anywhere else (a dialog a shortcut opened, a field): the card closes, so it never keeps Escape from
      // what has the focus now.
      if ((card.isOpen() || opening) && !card$()?.contains(e.target as Node) && !current?.el.contains(e.target as Node)) close();
      return;
    }
    // Only keyboard focus: a click focuses a chip too.
    const keyboard = document.documentElement.dataset.kbd === "1" || el.matches(":focus-visible");
    if (keyboard) show(el, FOCUS_MS);
  };
  const onFocusOut = (e: FocusEvent) => {
    const to = e.relatedTarget as Node | null;
    if (to && (card$()?.contains(to) || current?.el.contains(to))) return;
    if (chipOf(e.target) || card$()?.contains(e.target as Node)) close();
  };
  // Escape closes the card first, and only the card: a chip inside a sheet or a dialog keeps it open.
  const onKey = (e: KeyboardEvent) => {
    if (e.key !== "Escape") return;
    if (card.isOpen()) {
      e.preventDefault();
      e.stopPropagation();
      close();
    } else if (opening) close();
  };
  // A card never drifts from a chip scrolled away: a scroll of anything holding the chip that moves it closes it.
  let at: { x: number; y: number } | null = null;
  const onScroll = (e: Event) => {
    if (!card.isOpen() || !current) return;
    const t = e.target;
    if (!(t === document || (t instanceof Node && t.contains(current.el)))) return;
    const r = current.el.getBoundingClientRect();
    if (!at || Math.abs(r.top - at.y) > 2 || Math.abs(r.left - at.x) > 2) close();
  };
  if (typeof document !== "undefined") {
    document.addEventListener("pointerover", onOver);
    document.addEventListener("pointerout", onOut);
    document.addEventListener("pointerdown", onDown, true);
    document.addEventListener("focusin", onFocusIn);
    document.addEventListener("focusout", onFocusOut);
    document.addEventListener("keydown", onKey, true);
    document.addEventListener("scroll", onScroll, { capture: true, passive: true });
    window.addEventListener("blur", close);
  }
  // Said in the body, not from `onSettled`, which never runs for an owner dropped before it settles.
  onCleanup(() => {
    close();
    document.removeEventListener("pointerover", onOver);
    document.removeEventListener("pointerout", onOut);
    document.removeEventListener("pointerdown", onDown, true);
    document.removeEventListener("focusin", onFocusIn);
    document.removeEventListener("focusout", onFocusOut);
    document.removeEventListener("keydown", onKey, true);
    document.removeEventListener("scroll", onScroll, { capture: true });
    window.removeEventListener("blur", close);
  });
  // Going anywhere closes it.
  createEffect(
    () => JSON.stringify(place()),
    () => close(),
  );

  return (
    <HoverCard controller={card} onOpenChange={(open: boolean) => void (!open && (current = null))}>
      <HoverCardContent<Target>
        class="ehc"
        side="top"
        align="start"
        sideOffset={6}
        collisionPadding={12}
        onPointerEnter={(e: PointerEvent) => e.pointerType !== "touch" && stopClosing()}
        onPointerLeave={(e: PointerEvent) => {
          if (e.pointerType === "touch") return;
          const to = e.relatedTarget as Node | null;
          if (to && current?.el.contains(to)) return;
          leave();
        }}
      >
        <Show when={shown()} keyed>
          {(t) => <CardBody kind={t.kind} id={t.id} />}
        </Show>
      </HoverCardContent>
    </HoverCard>
  );
}

/** The card's insides, by what it names. */
function CardBody(props: { kind: string; id: string }): JSX.Element {
  const detail = () => entityDetail(props.id) ?? null;
  const known = () => entityOf(props.id) ?? null;
  return (
    <div class="ehb" data-kind={props.kind}>
      <Switch fallback={<Plain kind={props.kind} id={props.id} detail={detail()} known={known()} />}>
        <Match when={props.kind === "item"}>
          <TaskCard id={props.id} detail={detail()} known={known()} />
        </Match>
        <Match when={props.kind === "thread"}>
          <ThreadCard id={props.id} detail={detail()} known={known()} />
        </Match>
        <Match when={props.kind === "outcome"}>
          <OutcomeCard id={props.id} detail={detail()} known={known()} />
        </Match>
        <Match when={props.kind === "project"}>
          <ProjectCard id={props.id} detail={detail()} known={known()} />
        </Match>
        <Match when={props.kind === "ask"}>
          <AskCard id={props.id} detail={detail()} known={known()} />
        </Match>
        <Match when={props.kind === "notice"}>
          <NoticeCard id={props.id} detail={detail()} known={known()} />
        </Match>
        <Match when={props.kind === "wiki"}>
          <WikiCard id={props.id} detail={detail()} known={known()} />
        </Match>
        <Match when={props.kind === "routine"}>
          <RoutineCard id={props.id} detail={detail()} known={known()} />
        </Match>
        <Match when={props.kind === "board_post"}>
          <BoardCard id={props.id} detail={detail()} known={known()} />
        </Match>
      </Switch>
    </div>
  );
}

type Known = { id: string; detail: Entity | null; known: Entity | null };

/** A state's mark: the ring of something running now, else its icon. */
function Mark(props: { look: StateLook }): JSX.Element {
  return (
    <Show when={props.look.icon !== null} fallback={<span class="run mv" aria-hidden="true"><i /></span>}>
      <Ic i={props.look.icon!} class="ic s" />
    </Show>
  );
}

/** The card's first line: what it is, the project it is in, and where it stands. */
function Head(props: { kind: string; project?: string | null; projectRow?: Row | null; state?: { label: string; tone: string; look?: StateLook } | null }): JSX.Element {
  return (
    <div class="ehh">
      <span class="ehk">{props.kind}</span>
      <Show when={props.project}>
        <span class="ehp">
          <Show when={props.projectRow}>{(p) => <ProjectIcon name={str(p().name)} icon={p().icon} class="s" />}</Show>
          <span class="ehpn">{props.project}</span>
        </span>
      </Show>
      <Show when={props.state?.label}>
        <span class="ehs" data-tone={props.state!.tone}>
          <Show when={props.state!.look}>{(l) => <Mark look={l()} />}</Show>
          {props.state!.label}
        </span>
      </Show>
    </div>
  );
}

/** A labelled fact, on its own row. */
function Fact(props: { label: string; children: JSX.Element; title?: string }): JSX.Element {
  return (
    <div class="ehf">
      <dt>{props.label}</dt>
      <dd title={props.title}>{props.children}</dd>
    </div>
  );
}

/** A time in words, its full moment on hover: "Just now" where it opens the fact, as pages and lists say it. */
function When(props: { at: number; prefix?: string }): JSX.Element {
  const said = () => {
    const words = agoWords(props.at, now());
    return props.prefix ? words : words.replace(/^just/, "Just");
  };
  return (
    <time datetime={new Date(props.at).toISOString()} title={fullTime(props.at)}>
      {props.prefix ? `${props.prefix} ` : ""}
      {said()}
    </time>
  );
}

/** The project an entity is in: its row on the device, else the name the hub gave. */
function useProject(id: () => string | null | undefined, fallbackName: () => string | null | undefined) {
  const row = useRow("project", () => id() || null);
  return { row, name: () => str(row()?.name) || str(fallbackName()) || null };
}

function TaskCard(props: Known): JSX.Element {
  const row = useRow("item", () => props.id);
  const me = () => status()?.member ?? null;
  const st = createMemo(() => taskStatusOf(row(), props.detail ?? props.known, me()));
  const look = () => (st() ? TASK_LOOK[st()!] : null);
  const project = useProject(
    () => str(row()?.project) || props.detail?.project || props.known?.project,
    () => props.detail?.project_name ?? props.known?.project_name,
  );
  const claim = () => (row()?.claim ?? null) as Row | null;
  const claimer = useRow("thread", () => str(claim()?.thread) || null);
  const holder = () => (row()?.holder ?? null) as Row | null;
  const role = useRow("role", () => str(claimer()?.role) || str(holder()?.role) || null);
  const outcome = useRow("outcome", () => str(row()?.outcome) || null);
  const firstWait = () => (((row()?.waits_on as Row[] | undefined) ?? []).find((w) => !w.resolved)?.on ?? null) as Row | null;
  const waited = useRow("item", () => (firstWait()?.kind === "item" ? str(firstWait()!.item) : null));
  const title = () => str(row()?.title) || props.detail?.title || props.known?.title || "Task";
  // Who has it: from the row while the device holds it (it is live), else as the hub said.
  const holderWords = () => {
    const h = holder();
    if (!h) return words(props.detail?.holder);
    if (h.kind === "member") return h.member === me() || !me() ? "You" : words(props.detail?.holder) || "A member";
    if (h.kind === "agent") return capName(str(role()?.name)) || words(props.detail?.holder) || (h.role ? "An agent" : "Any agent");
    if (h.kind === "outside") return words(h.who);
    if (h.kind === "system") return words(h.name);
    return "Nobody";
  };
  const harness = () => str(claimer()?.harness) || props.detail?.harness || "";
  const working = () => (claimer() ? str(claimer()!.state) : str(props.detail?.claim_state));
  const waitWords = () => {
    const w = firstWait();
    if (w?.kind === "item" && waited()) return words(waited()!.title);
    if (w?.kind === "time" && n(w.at)) return `Until ${dayWords(n(w.at), now())}`;
    if (!w && holder()?.kind === "time" && n(holder()!.until)) return `Until ${dayWords(n(holder()!.until), now())}`;
    const said = words(props.detail?.wait_summary);
    if (said === "A date" && props.detail?.wait_at) return `Until ${dayWords(props.detail.wait_at, now())}`;
    return said || (w?.kind === "hold" ? "A hold" : w?.kind === "capacity" ? "A free place" : "");
  };
  const stuckWords = () => words(((row()?.stuck ?? null) as Row | null)?.reason) || words(props.detail?.wait_summary);
  const proof = () => {
    const p = (row()?.proof ?? null) as Row | null;
    const what = (p?.what ?? null) as Row | null;
    if (st() === "dropped") return words(row()?.drop_note) || words(props.detail?.proof_summary);
    return (what?.kind === "manual" ? words(what.note) : "") || words(props.detail?.proof_summary);
  };
  const closedAt = () => n(((row()?.proof ?? null) as Row | null)?.at) || n(props.detail?.closed_at);
  const outcomeTitle = () => str(outcome()?.title) || props.detail?.outcome_title || "";
  const behind = () => n(row()?.behind) || n(props.detail?.behind);
  const repo = () => str(row()?.repo) || props.detail?.repo || "";
  return (
    <>
      <Head kind="Task" project={project.name()} projectRow={project.row()} state={look() ? { label: look()!.label, tone: look()!.tone, look: look()! } : null} />
      <p class="eht ehl3">{title()}</p>
      <dl class="ehd">
        <Show when={holderWords() && holderWords() !== "Nobody" && st() !== "closed" && st() !== "dropped"}>
          <Fact label={st() === "in_progress" ? "Worked on by" : "Held by"}>
            <span class="ehw">
              <Show when={harness()}>
                <Pg harness={harness()} />
              </Show>
              <span>{holderWords()}</span>
              <Show when={st() === "in_progress" && working() === "running"}>
                <span class="ehq">Running now</span>
              </Show>
            </span>
          </Fact>
        </Show>
        <Show when={st() === "stuck" && stuckWords()}>
          <Fact label="Stuck on">{stuckWords()}</Fact>
        </Show>
        <Show when={st() === "waiting" && waitWords()}>
          <Fact label="Waiting on">{waitWords()}</Fact>
        </Show>
        <Show when={(st() === "closed" || st() === "dropped") && closedAt()}>
          <Fact label={st() === "closed" ? "Closed" : "Dropped"}>
            <When at={closedAt()} />
          </Fact>
        </Show>
        <Show when={(st() === "closed" || st() === "dropped") && proof()}>
          <Fact label={st() === "closed" ? "Proof" : "Why"}>
            <span class="ehl2">{proof()}</span>
          </Fact>
        </Show>
        <Show when={outcomeTitle()}>
          <Fact label="Outcome">{outcomeTitle()}</Fact>
        </Show>
        <Show when={repo()}>
          <Fact label="Repo">
            <code>{repo()}</code>
          </Fact>
        </Show>
        <Show when={behind() > 0 && st() !== "closed" && st() !== "dropped"}>
          <Fact label="Behind it">
            <span class="num">{behind() === 1 ? "1 task waiting" : `${behind()} tasks waiting`}</span>
          </Fact>
        </Show>
      </dl>
    </>
  );
}

function ThreadCard(props: Known): JSX.Element {
  const row = useRow("thread", () => props.id);
  const role = useRow("role", () => str(row()?.role) || null);
  const project = useProject(
    () => str(row()?.project) || props.detail?.project || props.known?.project,
    () => props.detail?.project_name ?? props.known?.project_name,
  );
  const kind = () => (row() ? threadKindOf(row()!, role()) : (props.detail?.thread_kind as "discussion" | "worker" | "thread" | undefined) ?? "thread");
  const roleName = () => str(role()?.name) || str(props.detail?.role_name);
  const state = () => (row() ? str(row()!.state) : str(props.detail?.state ?? props.known?.state));
  const live = () => threadLive(state(), !!props.detail?.needs_you);
  const look = () => THREAD_LOOK[live()];
  const at = () => (row() ? lastAt(row()!) : n(props.detail?.last_at));
  const since = () => n(row()?.running_since) || n(props.detail?.running_since);
  const harness = () => str(row()?.harness) || str(props.detail?.harness);
  const models = useModel();
  // A model as a person reads it (`Claude Opus 5.5`), never its raw id.
  const model = () => modelWords(str(row()?.model) || str(props.detail?.model), models.models());
  const line = () => words(row() ? row()!.last_line : props.detail?.last_line);
  const title = () => str(row()?.title) || props.detail?.title || props.known?.title || "New thread";
  return (
    <>
      <Head kind={threadKindLabel(kind(), roleName())} project={project.name()} projectRow={project.row()} state={{ label: look().label, tone: look().tone, look: look() }} />
      <p class="eht ehl2">{title()}</p>
      <dl class="ehd">
        <Fact label={live() === "running" ? "Started" : "Last message"}>
          <Switch fallback={<span class="ehq">No messages yet</span>}>
            <Match when={live() === "running" && since()}>
              <When at={since()} />
            </Match>
            <Match when={live() === "running"}>Now</Match>
            <Match when={at()}>
              <When at={at()} />
            </Match>
          </Switch>
        </Fact>
        <Show when={harness() || model() || roleName()}>
          <Fact label="Runs on">
            <span class="ehw">
              <Show when={harness()}>
                <Pg harness={harness()} />
              </Show>
              <span>{model() || harnessName(harness()) || capName(roleName())}</span>
            </span>
          </Fact>
        </Show>
      </dl>
      <Show when={line()}>
        <p class="ehx ehl2">{line()}</p>
      </Show>
    </>
  );
}

function Counts(props: { counts: OutcomeCounts | null }): JSX.Element {
  const cells = () => (props.counts ? countCells(props.counts) : null);
  return (
    <Show when={cells()} fallback={<ul class="ehn num" aria-hidden="true" data-waiting>{["In progress", "Queued", "Waiting", "Stuck", "Closed"].map((l) => <li><b>&nbsp;</b><span>{l}</span></li>)}</ul>}>
      {(c) => (
        <Show when={c().length} fallback={<p class="ehq">No tasks yet</p>}>
          <ul class="ehn num" aria-label="Tasks">
            <For each={c()}>
              {(cell) => (
                <li data-key={cell.key} data-strong={cell.strong ? "" : undefined}>
                  <b>{cell.value.toLocaleString("en-US")}</b>
                  <span>{cell.label}</span>
                </li>
              )}
            </For>
          </ul>
        </Show>
      )}
    </Show>
  );
}

function OutcomeCard(props: Known): JSX.Element {
  const row = useRow("outcome", () => props.id);
  const project = useProject(
    () => str(row()?.project) || props.detail?.project || props.known?.project,
    () => props.detail?.project_name ?? props.known?.project_name,
  );
  const state = () => outcomeStateLabel(str(row()?.state) || str(props.detail?.state ?? props.known?.state));
  const counts = (): OutcomeCounts | null => {
    const c = props.detail?.counts;
    return c ? { ...NO_COUNTS, ...(c as Partial<OutcomeCounts>) } : null;
  };
  const statement = () => words(((row()?.statement ?? null) as Row | null)?.text) || words(props.detail?.statement);
  const title = () => str(row()?.title) || props.detail?.title || props.known?.title || "Outcome";
  return (
    <>
      <Head kind="Outcome" project={project.name()} projectRow={project.row()} state={state() ? { label: state(), tone: state() === "Closed" ? "done" : "muted" } : null} />
      <p class="eht ehl2">{title()}</p>
      <Counts counts={counts()} />
      <Show when={statement()}>
        <p class="ehx ehl2">{statement()}</p>
      </Show>
    </>
  );
}

function ProjectCard(props: Known): JSX.Element {
  const row = useRow("project", () => props.id);
  const name = () => str(row()?.name) || props.detail?.title || props.known?.title || "Project";
  const state = () => projectStateLabel(str(row()?.state) || str(props.detail?.state ?? props.known?.state));
  const c = () => props.detail?.counts ?? null;
  const cells = () => {
    const x = c();
    if (!x) return null;
    return [
      { label: "Open outcomes", value: n(x.outcomes_open) },
      { label: "Running", value: n(x.threads_running) },
      { label: "Inbox", value: n(x.asks_open) },
    ];
  };
  return (
    <>
      <Head kind="Project" state={state() ? { label: state(), tone: state() === "Active" ? "muted" : "done" } : null} />
      <p class="eht ehl2 ehpt">
        <ProjectIcon name={name()} icon={row()?.icon} class="s" />
        <span>{name()}</span>
      </p>
      <Show when={cells()} fallback={<ul class="ehn num" aria-hidden="true" data-waiting>{["Open outcomes", "Running", "Inbox"].map((l) => <li><b>&nbsp;</b><span>{l}</span></li>)}</ul>}>
        {(cs) => (
          <ul class="ehn num" aria-label="Open work">
            <For each={cs()}>
              {(cell) => (
                <li data-strong={cell.label === "Inbox" && cell.value > 0 ? "" : undefined}>
                  <b>{cell.value.toLocaleString("en-US")}</b>
                  <span>{cell.label}</span>
                </li>
              )}
            </For>
          </ul>
        )}
      </Show>
    </>
  );
}

function AskCard(props: Known): JSX.Element {
  const row = useRow("ask", () => props.id);
  const project = useProject(
    () => str(row()?.project) || props.detail?.project || props.known?.project,
    () => props.detail?.project_name ?? props.known?.project_name,
  );
  const stateWord = () => str(row()?.state) || str(props.detail?.state ?? props.known?.state);
  const state = () => askStateLabel(stateWord());
  const summary = () => words(props.detail?.summary) || words(((row()?.brief ?? null) as Row | null)?.context) || words(row()?.context);
  const at = () => n(((row()?.raised ?? null) as Row | null)?.at) || n(props.detail?.created_at);
  const answered = () => n(props.detail?.answered_at);
  const title = () => str(row()?.title) || props.detail?.title || props.known?.title || "Ask";
  return (
    <>
      <Head kind="Ask" project={project.name()} projectRow={project.row()} state={state() ? { label: state(), tone: stateWord() === "open" ? "attention" : "done", look: stateWord() === "open" ? THREAD_LOOK.needs : undefined } : null} />
      <p class="eht ehl2">{title()}</p>
      <Show when={summary()}>
        <p class="ehx ehl2">{summary()}</p>
      </Show>
      <dl class="ehd">
        <Show when={answered()}>
          <Fact label="Answered">
            <When at={answered()} />
          </Fact>
        </Show>
        <Show when={!answered() && at()}>
          <Fact label="Asked">
            <When at={at()} />
          </Fact>
        </Show>
      </dl>
    </>
  );
}

function NoticeCard(props: Known): JSX.Element {
  const row = useRow("notice", () => props.id);
  const d = () => props.detail ?? props.known;
  const poster = useRow("thread", () => str(((row()?.from ?? null) as Row | null)?.thread) || null);
  const about = useRow("thread", () => str(row()?.thread) || null);
  // As the Inbox files it (`noticeProject.ts`): its own project, else that of who posted it, else (no thread did) of the one
  // it is about.
  const filedBy = () => (str(((row()?.from ?? null) as Row | null)?.thread) ? poster() : about());
  const project = useProject(
    () => str(row()?.project) || str(filedBy()?.project) || d()?.project,
    () => d()?.project_name,
  );
  const parts = createMemo(() => (row() ? noticeSheetParts(str(row()!.text)) : null));
  const stateWord = () => (row() ? (row()!.past ? "dismissed" : "active") : str(d()?.state));
  const title = () => parts()?.title || d()?.title || "Notice";
  const summary = () => words(parts() ? parts()!.body : props.detail?.summary);
  const thread = () => words((about() ?? poster())?.title) || words(props.detail?.thread_title);
  const at = () => n(row()?.at) || n(props.detail?.created_at);
  const files = () => n(row()?.pinned_deliverables_count) || n(props.detail?.deliverables_count);
  return (
    <>
      <Head kind="Notice" project={project.name()} projectRow={project.row()} state={noticeStateLabel(stateWord()) ? { label: noticeStateLabel(stateWord()), tone: "done" } : null} />
      <p class="eht ehl2">{title()}</p>
      <Show when={summary()}>
        <p class="ehx ehl2">{summary()}</p>
      </Show>
      <dl class="ehd">
        <Show when={props.detail?.author}>
          <Fact label="From">{props.detail!.author}</Fact>
        </Show>
        <Show when={thread()}>
          <Fact label="Thread">{thread()}</Fact>
        </Show>
        <Show when={at()}>
          <Fact label="Sent">
            <When at={at()} />
          </Fact>
        </Show>
        <Show when={files() > 0}>
          <Fact label="Deliverables">
            <span class="num">{files()}</span>
          </Fact>
        </Show>
      </dl>
    </>
  );
}

function WikiCard(props: Known): JSX.Element {
  const row = useRow("wiki", () => props.id);
  const project = useProject(
    () => str(row()?.project) || props.detail?.project || props.known?.project,
    () => props.detail?.project_name ?? props.known?.project_name,
  );
  const state = () =>
    wikiStateLabel(
      row()
        ? { pinned: !!row()!.pinned, stale: !!row()!.stale_reason, needs_review: !!row()!.needs_review, version: n(row()!.version) }
        : { pinned: props.detail?.pinned, stale: props.detail?.stale, needs_review: props.detail?.needs_review, version: props.detail?.version },
    );
  const summary = () => words(row()?.summary) || words(props.detail?.summary);
  const updated = () => n(row()?.updated_at) || n(props.detail?.updated_at);
  const title = () => str(row()?.title) || props.detail?.title || props.known?.title || "Wiki doc";
  return (
    <>
      <Head kind="Wiki" project={project.name()} projectRow={project.row()} state={state() ? { label: state(), tone: state() === "Stale" || state() === "Needs review" ? "attention" : "muted" } : null} />
      <p class="eht ehl2">{title()}</p>
      <Show when={summary()}>
        <p class="ehx ehl2">{summary()}</p>
      </Show>
      <Show when={updated()}>
        <dl class="ehd">
          <Fact label="Updated">
            <When at={updated()} />
          </Fact>
        </dl>
      </Show>
    </>
  );
}

function RoutineCard(props: Known): JSX.Element {
  const row = useRow("routine", () => props.id);
  const projectId = () => str(((row()?.scope ?? null) as Row | null)?.project) || props.detail?.project || props.known?.project;
  const project = useProject(projectId, () => props.detail?.project_name ?? props.known?.project_name);
  const stateWord = () => str(row()?.state) || str(props.detail?.state ?? props.known?.state);
  const state = () => routineStateLabel(stateWord());
  const schedule = () => (row() ? scheduleWords(row()!.when as Row) : "") || words(props.detail?.schedule_summary);
  const last = () => n(row()?.last_started) || n(props.detail?.last_run_at);
  const running = () => !!row()?.running || !!props.detail?.running;
  const title = () => str(row()?.name) || props.detail?.title || props.known?.title || "Routine";
  return (
    <>
      <Head kind="Routine" project={project.name() ?? "Workspace"} projectRow={project.row()} state={running() ? { label: "Running", tone: "active", look: THREAD_LOOK.running } : state() ? { label: state(), tone: stateWord() === "on" ? "muted" : "done" } : null} />
      <p class="eht ehl2">{title()}</p>
      <dl class="ehd">
        <Show when={schedule()}>
          <Fact label="Runs">{schedule()}</Fact>
        </Show>
        <Fact label="Last run">
          <Show when={last()} fallback={<span class="ehq">Not yet</span>}>
            <When at={last()} />
          </Show>
        </Fact>
      </dl>
    </>
  );
}

function BoardCard(props: Known): JSX.Element {
  const d = () => props.detail ?? props.known;
  const project = useProject(() => d()?.project, () => d()?.project_name);
  // A board post's title starts with its number (`#12 ...`): the number goes in the head, the words stay the title.
  const title = () => str(d()?.title).replace(/^#\d+\s*/, "") || "Board post";
  // A board task's state as the hub keeps it (`TaskState`: waiting, ready, claimed, blocked, completed, failed,
  // canceled), in the board's own words.
  const task = () => str(d()?.state);
  const taskLabel = () => TASK_WORDS[task()] ?? "";
  const taskTone = () => (task() === "blocked" || task() === "failed" ? "bad" : task() === "completed" || task() === "canceled" ? "done" : task() === "claimed" ? "active" : "muted");
  return (
    <>
      <Head kind="Board" project={project.name()} projectRow={project.row()} state={taskLabel() ? { label: taskLabel(), tone: taskTone() } : null} />
      <Show when={d()?.channel}>
        <p class="ehm num">
          <span>{d()!.channel}</span>
          <Show when={d()?.seq}>
            <span>#{d()!.seq}</span>
          </Show>
        </p>
      </Show>
      <p class="eht ehl2">{title()}</p>
      <dl class="ehd">
        <Show when={d()?.author || d()?.created_at}>
          <Fact label="Posted">
            <span class="ehw">
              <Show when={d()?.author}>
                <span>{d()!.author}</span>
              </Show>
              <Show when={d()?.created_at}>
                <span class="ehq">
                  <When at={n(d()!.created_at)} />
                </span>
              </Show>
            </span>
          </Fact>
        </Show>
      </dl>
      <Show when={words(d()?.summary)}>
        <p class="ehx ehl2">{words(d()?.summary)}</p>
      </Show>
    </>
  );
}

/** A page, or anything else a chip names: its kind, project and title, and when it was last written. */
function Plain(props: { kind: string; id: string; detail: Entity | null; known: Entity | null }): JSX.Element {
  const d = () => props.detail ?? props.known;
  const project = useProject(() => d()?.project, () => d()?.project_name);
  const version = () => n(props.detail?.version);
  const updated = () => n(props.detail?.updated_at);
  return (
    <>
      <Head kind={KIND_LABEL[props.kind] ?? "Reference"} project={project.name()} projectRow={project.row()} state={version() ? { label: `v${version()}`, tone: "muted" } : null} />
      <p class="eht ehl2">{str(d()?.title) || titleNow(props.id) || KIND_LABEL[props.kind] || "Reference"}</p>
      <Show when={updated()}>
        <dl class="ehd">
          <Fact label="Updated">
            <When at={updated()} />
          </Fact>
        </dl>
      </Show>
    </>
  );
}

// For the tests only: the card's controller state.
if ((globalThis as { __PILL_TEST__?: boolean }).__PILL_TEST__) {
  (globalThis as { __pillHover?: unknown }).__pillHover = { OPEN_MS, SWITCH_MS, CLOSE_MS, FOCUS_MS, PREFETCH_MS };
}
