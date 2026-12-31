// One task (board 10e, "A task"; UNIFIED_SPEC 7.10): beside the outcome's
// list from 600px of pane, the whole pane under that and on a phone. In
// order: its title; its state and round; the brief; the facts (who holds it,
// what closes it, what it waits on, its proof, what asks first, where it runs,
// where it came from), each drawn only when it has a value; "Working on it";
// then "Past threads". What a person can do: give it to someone else, put it
// off, move it, drop it, say it's done (when it closes on his word), reopen it.

import { For, Show, createMemo, createSignal, onSettled, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { Listbox, ListboxItem } from "@ui-sdk/solid/listbox";
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@ui-sdk/solid/menu";
import { Popover, PopoverContent, PopoverTrigger } from "@ui-sdk/solid/popover";
import { grow } from "../asks/AskCard";
import { go, openThread, place, taskPlace } from "../route";
import { useCrumbName } from "../shell/crumbNames";
import { send, status, useRow, useRows, useRowsOf, useWholeThread } from "../sync";
import { sendSaid } from "../shell/sendSaid";
import { Ic, Pg, cap, harnessName, str } from "../ui";
import { refuseOurs } from "../attach/drag";
import { ProjectMark, away, stand } from "./Outcome";
import { CopyIdButton } from "../CopyId";
import { copyEntityId } from "../clipboard";
// The four gates every project has, in the words Ask before uses; a project's own gates by their names.
import { GATES } from "../gates";
import { ExecWhere, TargetBadge } from "../thread/ExecBadge";
import { Row as KitRow } from "../kit";
import { ago } from "../kit/say";
import { PastThreads } from "./PastThreads";
import { agoInLine, pastRole } from "./past";
import { pastClaimsOf } from "../model";
import { ChildThreadList } from "../thread/SubagentCard";
import { LongText } from "./Long";
import { closesText, parseTaskTitle } from "./title";
import { FindBar, FindButton } from "../thread/search/FindBar";
import { FoundList } from "../thread/search/SearchSidePanel";
import { useThreadSearch } from "../thread/search/useThreadSearch";
import { searchableThread } from "../thread/search/model";
import { roundWords } from "./past";
import { outcomeLabel, pickableOutcomes } from "./pickable";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/outcomes";
import { localeNow } from "../i18n/current";
import { joinFacts } from "../i18n/join";

const holderOf = (i: Row) => (i.holder ?? {}) as Row;
const waitsOf = (i: Row) => ((i.waits_on as Row[] | undefined) ?? []).filter((w) => !w.resolved);

export function when(at: number): string {
  const d = new Date(at);
  const today = new Date();
  const locale = localeNow();
  if (d.toDateString() === today.toDateString()) return t("outcomes.today", { time: d.toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" }) });
  if (locale !== "en") return d.toLocaleDateString(locale, { weekday: "short", day: "numeric", month: "short" });
  return d.toLocaleDateString("en-GB", { weekday: "short", day: "numeric", month: "short" }).replace(",", "");
}

// What closes it, in words (`title.ts`, read by the unit tests as it is).
export { closesText };

/** What closed it, in words. */
export function proofText(i: Row): string {
  const p = (i.proof ?? null) as Row | null;
  if (!p) return i.state === "dropped" ? str(i.drop_note) : "";
  const w = (p.what ?? {}) as Row;
    if (w.kind === "manual") return str(w.note);
  if (w.kind === "answer") return t("outcomes.proof.answered");
  if (w.kind === "check") return p.version ? t("outcomes.proof.passedOn", { name: str(w.name), version: str(p.version) }) : t("outcomes.proof.passed", { name: str(w.name) });
  if (w.kind === "event") return p.version ? t("outcomes.proof.on", { name: str(w.name), version: str(p.version) }) : str(w.name);
  return "";
}


const WORD: Record<string, string> = { get you() { return t("outcomes.stand.you"); }, get moving() { return t("outcomes.stand.moving"); }, get waiting() { return t("outcomes.stand.waiting"); }, get stuck() { return t("outcomes.stand.stuck"); }, get next() { return t("outcomes.stand.next"); } };

/** One fact of the task: a row of the ledger, its name in the label column, its value beside it, on every screen. `cr`:
 *  its value is a control (Holder's chip), said on the row (`data-has-cr`) for the ledger's rules, never found by a
 *  `:has()` left of its label (css-has-perf.test.mjs). */
function Field(props: { name: string; cr?: boolean; children: JSX.Element }): JSX.Element {
  return (
    <div class="tkfd" data-has-cr={props.cr ? "" : undefined}>
      <dt>{props.name}</dt>
      <dd class="fv">{props.children}</dd>
    </div>
  );
}

/** Who holds it, in words. */
function useHolder(i: () => Row): () => string {
  const h = () => holderOf(i());
  const member = useRow("member", () => (h().kind === "member" ? str(h().member) : null));
  const role = useRow("role", () => (h().kind === "agent" ? str(h().role) || null : null));
  return () => {
    const x = h();
    if (x.kind === "member") return x.member === (status()?.member ?? null) ? t("outcomes.w.you") : str(member()?.name);
    if (x.kind === "agent") return cap(str(role()?.name)) || t("outcomes.holder.any");
    if (x.kind === "outside") return str(x.who);
    if (x.kind === "system") return str(x.name);
    if (x.kind === "time") return t("outcomes.holder.until", { when: when(Number(x.until)) });
    return t("outcomes.holder.nobody");
  };
}

/** The value of the holder's own row where the list offers none for it (`Holder`): picked, nothing changes. */
const UNLISTED = "held";

/** Give it to someone else (board 10e: the chip opens a list): the
 * workspace's member, each of the project's roles (and the workspace's),
 * or any agent. Each with its mark: a role's harness. */
function Holder(props: { i: Row }): JSX.Element {
  const roles = useRows("role", () => ({ kind: "role" }));
  const members = useRows("member", () => ({ kind: "member" }));
  const name = useHolder(() => props.i);
  const me = () => status()?.member ?? null;
  const mine = createMemo(() => roles().filter((r) => !r.built_in && (((r.scope ?? {}) as Row).kind === "workspace" || ((r.scope ?? {}) as Row).project === props.i.project)));
  const h = () => holderOf(props.i);
  const role = () => (h().kind === "agent" && h().role ? mine().find((r) => r.id === h().role) : undefined);
  // Someone outside, or a system, is held by name alone, and nobody it can be given to: listed first while it holds the task,
  // so a name cut short on the chip is read whole on any screen.
  const unlisted = () => (h().kind === "outside" || h().kind === "system" ? name() : "");
  const value = () => {
    const x = h();
    if (x.kind === "member") return `m:${str(x.member)}`;
    if (x.kind === "agent") return x.role ? `r:${str(x.role)}` : "agent";
    return unlisted() ? UNLISTED : "";
  };
  const [open, setOpen] = createSignal(false);
  const give = (v: string | null) => {
    if (!v || v === value()) return setOpen(false);
    const holder = v.startsWith("m:") ? { kind: "member", member: v.slice(2) } : v.startsWith("r:") ? { kind: "agent", role: v.slice(2) } : { kind: "agent" };
    sendSaid("item.hold", { item: str(props.i.id), holder }, t("outcomes.couldnt.hold"));
    setOpen(false);
  };
  return (
    <div class="cr">
      <Popover open={open()} onOpenChange={setOpen}>
        <PopoverTrigger class="chip" aria-haspopup="listbox" aria-label={role() ? t("outcomes.holder.giveIn", { name: name(), harness: harnessName(str(role()!.harness)) }) : t("outcomes.holder.give", { name: name() })}>
          <Show when={role()?.harness}>
            <Pg harness={str(role()!.harness)} />
          </Show>
          <Show when={h().kind && h().kind !== "none"} fallback={<b>{t("outcomes.holder.nobody")}</b>}>
            <span class="hdn">{name()}</span>
          </Show>
          <Ic i="i-down" class="ic s" />
        </PopoverTrigger>
        <PopoverContent class="pkp plp hdp upop" side="bottom" align="start" sideOffset={4} collisionPadding={8} aria-label={t("outcomes.holder.name")}>
          <div class="pkr plr">
            <section class="pkpl">
              <Listbox class="pkl pklp" aria-label={t("outcomes.holder.name")} value={value()} onValueChange={give}>
                <Show when={unlisted()}>
                  <ListboxItem value={UNLISTED}>
                    <span class="pkn">{unlisted()}</span>
                  </ListboxItem>
                </Show>
                <For each={members()}>
                  {(m) => (
                    <ListboxItem value={`m:${str(m.id)}`}>
                      <span class="pkn">{m.id === me() ? t("outcomes.w.you") : str(m.name)}</span>
                    </ListboxItem>
                  )}
                </For>
                <For each={mine()}>
                  {(r) => (
                    <ListboxItem value={`r:${str(r.id)}`}>
                      <span class="pkn">
                        <Pg harness={str(r.harness)} />
                        {cap(str(r.name))}
                      </span>
                      <span class="pka">{harnessName(str(r.harness))}</span>
                    </ListboxItem>
                  )}
                </For>
                <ListboxItem value="agent">
                  <span class="pkn">{t("outcomes.holder.any")}</span>
                </ListboxItem>
              </Listbox>
            </section>
          </div>
        </PopoverContent>
      </Popover>
    </div>
  );
}

function WaitLine(props: { w: Row; i: Row }): JSX.Element {
  const on = () => (props.w.on ?? {}) as Row;
  const item = useRow("item", () => (on().kind === "item" ? str(on().item) : null));
  // Another project's task: that project named before it, and it opens there.
  const elsewhere = () => away(props.i, item());
  const project = useRow("project", () => str(elsewhere()?.project) || null);
  const openThere = () => {
    const it = elsewhere();
    // On its outcome's page, or its project's "Other" when it is in none.
    const to = it && taskPlace(str(it.project), str(it.id), str(it.outcome) || null);
    if (to) go(to);
  };
  const hold = useRow("hold", () => (on().kind === "hold" ? str(on().hold) : null));
  const text = () => {
    const o = on();
    if (o.kind === "item") return str(item()?.title);
    if (o.kind === "hold") return str(hold()?.reason) || t("outcomes.aHold");
    if (o.kind === "time") return when(Number(o.at));
    if (o.kind === "event") return str(o.pattern);
    return t("outcomes.freePlace");
  };
  return (
    <span class="v2">
      <Show
        when={Number(props.w.failed_looks ?? 0) >= 3}
        fallback={
          <Show when={elsewhere() && str(elsewhere()!.project)} fallback={<span>{text()}</span>}>
            <button type="button" class="ln wk xpl" aria-label={t("outcomes.openThere", { text: text(), project: str(project()?.name) })} onClick={openThere}>
              <ProjectMark project={project()} />
              <span>
                {joinFacts([str(project()?.name), text()])}
              </span>
            </button>
          </Show>
        }
      >
        <span>
          <span class="st bad">{t("outcomes.cannotCheck", { what: text() })}</span>
        </span>
      </Show>
      <Show when={props.w.stuck_after}>
        <span class="q num">{t("outcomes.stuckAfter", { when: when(Number(props.w.stuck_after)) })}</span>
      </Show>
    </span>
  );
}

/**
 * "Working on it" ("Worked on it" once closed): one row that opens the thread that has it: its role, "On <machine>,
 * started <ago>" (the machine gives way, the time stays whole; the machine is the shipped place badge, drawn only
 * where there is more than one place it could run, as everywhere else), its state word ("Running", "Queued", "Idle",
 * "Finished"; ruling 33), its harness's mark first and a chevron last on every screen (it opens the thread). "Nobody yet" only when no
 * thread has claimed it; a claimed task whose thread is not on the device yet (or cannot be read) is "Agent" until it
 * is. Closed, the hub has cleared the claim, so the row is the thread whose claim finished it, the newest `finished`
 * of its past threads, "ended <ago>"; with none, no section. The roles and helpers it called stay a tap away under it.
 */
function Working(props: { i: Row; closed: boolean }): JSX.Element {
  const claim = () => (props.i.claim ?? null) as Row | null;
  const ended = createMemo(() => (props.closed && !str(claim()?.thread) ? (pastClaimsOf(props.i).find((c) => c.ended_how === "finished") ?? null) : null));
  const id = () => str(claim()?.thread) || ended()?.thread || null;
  const thread = useRow("thread", id);
  // Where it runs ("On <place>", while it works on it) is in the thread's whole row (`target`, `node`), not the cut
  // one a list holds: a worker at rest is never filled in on its own. Read as not in while still cut (`whole`), so the
  // badge never says where its role or project runs for a moment first.
  const whole = useWholeThread(() => (props.closed ? null : str(claim()?.thread) || null));
  const role = useRow("role", () => str(thread()?.role) || null);
  const state = () => str(thread()?.state);
  const who = () => cap(str(role()?.name)) || (ended() ? pastRole(ended()!, cap) : t("outcomes.w.agent"));
  // Its state word once its thread is read; while the thread is still on its way, none (Review 2, R1): "Idle" said then
  // would be a guess, and could be wrong for a thread already running.
  const said = () => (props.closed ? t("outcomes.w.finished") : !thread() ? "" : state() === "running" ? t("outcomes.w.running") : state() === "queued" ? t("outcomes.stand.next") : t("outcomes.w.idle"));
  const since = () => (props.closed ? (ended()?.ended_at ?? null) : Number(claim()?.claimed_at ?? 0) || Number(thread()?.running_since ?? 0) || null);
  const when = () => {
    const a = agoInLine(ago(since()));
    return a ? t(props.closed ? "outcomes.ended" : "outcomes.started", { ago: a }) : "";
  };
  const heading = () => (props.closed ? t("outcomes.workedOn") : t("outcomes.workingOn"));
  return (
    <Show
      when={id()}
      fallback={
        <Show when={!props.closed}>
          <section class="u-sec tkwo" aria-labelledby="tkwo-h">
            <h3 id="tkwo-h">{heading()}</h3>
            <p class="tknone">{t("outcomes.nobodyYet")}</p>
          </section>
        </Show>
      }
    >
      <section class="u-sec tkwo" aria-labelledby="tkwo-h" data-has-list="">
        <h3 id="tkwo-h">{heading()}</h3>
        <ul class="u-list">
          <li>
            <KitRow
              icon={<Pg harness={str(thread()?.harness)} />}
              name={who()}
              second={
                <span class="tks">
                  <Show when={!props.closed && thread()}>
                    <ExecWhere thread={thread()} item={props.i} whole={whole()}>
                      {(badge) => (
                        <span class="tkcut">
                          {t("outcomes.on")} {badge}
                          {when() ? <span class="tk-cm">{t("outcomes.comma")}</span> : ""}
                        </span>
                      )}
                    </ExecWhere>
                  </Show>
                  <Show when={when()}>
                    <span class="tkkeep">{when()}</span>
                  </Show>
                </span>
              }
              trail={said() ? <span class="tkw">{said()}</span> : undefined}
              chevron
              label={t("outcomes.openThread", { who: who() })}
              onClick={() => openThread(id()!, str(thread()?.project) || str(props.i.project) || null)}
            />
          </li>
        </ul>
        {/* The roles and helpers it called, and the ones they called in turn: each a tap from here. */}
        <ChildThreadList parent={id()!} ancestors={new Set([id()!])} label={t("outcomes.startedBy", { who: who() })} from={who()} class="tkn" />
      </section>
    </Show>
  );
}

/**
 * Where a task runs. Set for it alone (`item.target`, a one-off for the thread that takes it, ahead of its role's, its
 * project's and the workspace's): while no thread has claimed it, that target as a badge under "Where it runs" with a
 * quiet "One-off"; once one has, the thread's own place says where it runs (under who works on it), so the task's own
 * target is said apart as "One-off target", never as where it runs now. With none set: while unclaimed, where it will
 * run (its place, else its project's or the workspace's target), when that is worth saying.
 */
function RunsOn(props: { i: Row }): JSX.Element {
  const claimed = () => !!str(((props.i.claim ?? null) as Row | null)?.thread);
  return (
    <Show
      when={!str(props.i.target)}
      fallback={
        <Show
          when={!claimed()}
          fallback={
            <Field name={t("outcomes.oneOffTarget")}>
              <span class="v2 tk-target" data-target-once="claimed">
                <TargetBadge target={str(props.i.target)} />
              </span>
            </Field>
          }
        >
          <Field name={t("outcomes.whereRuns")}>
            <span class="v2 tk-target" data-target-once="">
              <TargetBadge target={str(props.i.target)} />
              <span class="tk-once">{t("outcomes.oneOff")}</span>
            </span>
          </Field>
        </Show>
      }
    >
      <RunsOnInherited i={props.i} />
    </Show>
  );
}

function RunsOnInherited(props: { i: Row }): JSX.Element {
  return (
    <Show when={!str(((props.i.claim ?? null) as Row | null)?.thread)}>
      <ExecWhere item={props.i}>
        {(badge) => (
          <Field name={t("outcomes.runsOn")}>
            <span class="v2">{badge}</span>
          </Field>
        )}
      </ExecWhere>
    </Show>
  );
}

function From(props: { s: Row }): JSX.Element {
  const f = () => (props.s.from ?? {}) as Row;
  const thread = useRow("thread", () => (f().kind === "thread" ? str(f().thread) : null));
  const role = useRow("role", () => str(thread()?.role) || null);
  const item = useRow("item", () => (f().kind === "item" ? str(f().item) : null));
  const member = useRow("member", () => (f().kind === "member" ? str(f().member) : null));
  const text = () => {
    const x = f();
    if (x.kind === "thread") return cap(str(role()?.name)) || str(thread()?.title) || t("outcomes.from.thread");
    if (x.kind === "message") return t("outcomes.from.message", { channel: str(x.channel) });
    if (x.kind === "item") return str(item()?.title);
    if (x.kind === "member") return x.member === status()?.member ? t("outcomes.w.you") : str(member()?.name);
    if (x.kind === "run") return t("outcomes.from.run");
    return t("outcomes.from.note");
  };
  return (
    <li class="lr">
      <span>{text()}</span>
      <span class="q num">{when(Number(props.s.at))}</span>
    </li>
  );
}

type Mode = null | "drop" | "reopen";

/** The task whose note field asks why it is dropped (chosen from its menu). */
const [dropping, setDropping] = createSignal<string | null>(null, { ownedWrite: true });

/**
 * A task's menu: Copy task ID, whatever state it is in (a closed or dropped task too, where that is all it holds);
 * then, while it is owed, put it off, move it to another outcome, or drop it.
 */
export function TaskMenu(props: { id: string; class?: string }): JSX.Element {
  const i = useRow("item", () => props.id);
  // Where it can move: the project's open outcomes, then those put off for later; never a settled one.
  const outcomeRows = useRows("outcome", () => (i() ? { kind: "outcome", where: { project: str(i()!.project) }, order: [{ field: "rank" }, { field: "created_rev" }] } : null));
  const outcomes = () => pickableOutcomes(outcomeRows());
  const owed = () => i()?.state === "open" || i()?.state === "later";
  const act = (v: string) => {
    const id = props.id;
    const day = 24 * 3600_000;
    if (v === "copy") void copyEntityId("task", id);
    else if (v === "tomorrow") sendSaid("item.park", { item: id, until: Date.now() + day }, t("outcomes.couldnt.later"));
    else if (v === "week") sendSaid("item.park", { item: id, until: Date.now() + 7 * day }, t("outcomes.couldnt.later"));
    else if (v === "drop") setDropping(id);
    else if (v.startsWith("out_")) sendSaid("item.move", { item: id, outcome: v }, t("outcomes.couldnt.move"));
  };
  return (
    <span class={props.class ? `mw mr ${props.class}` : "mw mr"}>
      <Menu onAction={act}>
        <MenuTrigger class="ib" data-tip={t("outcomes.w.more")} aria-label={t("outcomes.taskMenu")}>
          <Ic i="i-more" />
        </MenuTrigger>
        <MenuContent class="pop upop" side="bottom" align="end" sideOffset={4} collisionPadding={8}>
          <MenuItem class="mi" value="copy">
            {t("outcomes.copyTaskId")}
          </MenuItem>
          <Show when={owed()}>
            <MenuItem class="mi sep" value="tomorrow">
              {t("outcomes.laterTomorrow")}
            </MenuItem>
            <MenuItem class="mi" value="week">
              {t("outcomes.laterWeek")}
            </MenuItem>
            <For each={outcomes().filter((o) => o.id !== i()?.outcome)} keyed={(o) => str(o.id)}>
              {(o) => (
                <MenuItem class="mi" value={str(o().id)}>
                  {t("outcomes.moveTo", { outcome: outcomeLabel(str(o().title), o().state) })}
                </MenuItem>
              )}
            </For>
            <MenuItem class="mi" value="drop" destructive>
              {t("outcomes.drop")}
            </MenuItem>
          </Show>
        </MenuContent>
      </Menu>
    </span>
  );
}

export function TaskPanel(props: { id: string; row?: Row; wide: boolean; onClose: () => void }): JSX.Element {
  // A closed task is not held on the device: its row as the outcome gives it, the closed list's or, while that is asked
  // again for a task that just left the device, the one it had (`shownTask`), so the panel stays mounted across it.
  const held = useRow("item", () => props.id);
  const i = () => held() ?? props.row;
  // Closed, it leaves the device's copy: a crumb and a Back to it read the title said here.
  useCrumbName(
    (id) => ({ kind: "outcome", id: "", item: id }),
    () => [str(i()?.id), parseTaskTitle(str(i()?.title)).title],
  );
  const [reopening, setReopening] = createSignal(false);
  const mode = (): Mode => (dropping() === props.id ? "drop" : reopening() ? "reopen" : null);
  const setMode = (m: Mode) => {
    setReopening(m === "reopen");
    setDropping(m === "drop" ? props.id : null);
  };
  let note: HTMLTextAreaElement | undefined;
  let heading: HTMLHeadingElement | undefined;
  // Find (Wave F): the thread that has the task (or had it last) and every thread that had it before, asked of the hub
  // as one; their matches listed in place, the task's own words painted.
  let art: HTMLElement | undefined;
  // Only threads the member can see, watched here (a row comes for each one they may read): one deleted or sealed
  // would refuse the whole read (Review 1 P2-10).
  const claimIds = createMemo(
    () => [...new Set([str(((i()?.claim ?? null) as Row | null)?.thread), ...pastClaimsOf(i()).map((c) => c.thread)].filter(Boolean))],
    { equals: (a, b) => a.length === b.length && a.every((x, n) => x === b[n]) },
  );
  const claimRows = useRowsOf("thread", claimIds);
  // Rows the member may search: a hidden check-in the hub opened with Hive is refused by the hub (Step 4d).
  const visible = createMemo(() => new Set(claimRows().filter(searchableThread).map((r) => str(r.id))));
  const seen = (t: string | null | undefined): t is string => !!t && visible().has(t);
  const claimThread = () => {
    const now = str(((i()?.claim ?? null) as Row | null)?.thread);
    return seen(now) ? now : (pastClaimsOf(i()).map((c) => c.thread).find(seen) ?? null);
  };
  const find = useThreadSearch({
    key: `task-${props.id}`,
    thread: () => `task:${props.id}`,
    origin: claimThread,
    extra: () => pastClaimsOf(i()).map((c) => c.thread).filter(seen),
    title: () => str(i()?.title),
    // Its matches are listed under the bar, never painted on the task's own title and facts (Step 3 V-P1-3).
    scroller: () => undefined,
    root: () => art,
    countAll: true,
    openThread: (t) => openThread(t, str(i()?.project) || null),
    here: () => {
      const at = place();
      return () => go(at);
    },
  });
  // Opening a task moves the focus to its title (ruling 11), in every frame: its own heading where it is drawn; under
  // 600px of pane that heading is hidden and the bar above carries the title, so the bar's takes it. "Close task" and
  // Escape hand it back to its row.
  onSettled(() => {
    const own = heading && heading.getClientRects().length ? heading : null;
    (own ?? heading?.closest(".s10e")?.querySelector<HTMLElement>(".lh .tt"))?.focus();
  });
  const owed = () => i()?.state === "open" || i()?.state === "later";
  const s = () => (i() ? stand(i()!, status()?.member ?? null) : "next");
  const word = () => {
    const x = i();
    if (!x) return "";
    if (x.state === "closed") return t("outcomes.w.closed");
    if (x.state === "dropped") return t("outcomes.dropped");
    if (x.state === "later") return t("outcomes.w.later");
    return WORD[s()];
  };
  const behind = () => Number(i()?.behind ?? 0);
  // A thread has it now, or (closed) one finished it: "Working on it" then leads the task.
  const claimed = () => !!str(((i()?.claim ?? null) as Row | null)?.thread) || (!owed() && pastClaimsOf(i()).some((c) => c.ended_how === "finished"));
  const done = () => owed() && s() === "you" && ((i()?.closes_on ?? {}) as Row).kind === "manual";
  const submit = (e: SubmitEvent) => {
    e.preventDefault();
    const text = note?.value.trim();
    if (!text) return note?.focus();
    if (mode() === "drop") sendSaid("item.drop", { item: props.id, note: text }, t("outcomes.couldnt.drop"));
    else if (mode() === "reopen") send("item.reopen", { item: props.id, note: text });
    else sendSaid("item.close", { item: props.id, proof: { kind: "manual", note: text } }, t("outcomes.couldnt.closeTask"));
    note!.value = "";
    setMode(null);
  };
  // A short code the title opens with (`[DUR-4] …`) is a badge beside its state; the heading is the words after it, the
  // whole title as written its tooltip.
  const parsed = () => parseTaskTitle(str(i()?.title));
  const title = () => parsed().title;
  return (
    <Show when={i()}>
      {(x) => (
        <article
          class="itm tkd"
          aria-labelledby="itm-t"
          ref={(el) => (art = el)}
          data-find-host=""
          onKeyDown={(e) => {
            // Escape closes the task beside the list, unless something inside it (a menu, a field) takes it first.
            if (e.key !== "Escape" || !props.wide || e.defaultPrevented || mode()) return;
            if ((e.target as HTMLElement).closest("input, textarea, [role=menu], [role=listbox], [role=dialog]")) return;
            e.preventDefault();
            props.onClose();
          }}
        >
          <Show when={props.wide}>
            <div class="tkbar">
              <span class="tkbn">{t("outcomes.w.task")}</span>
              <button type="button" class="ib xb" aria-label={t("outcomes.closeTask")} onClick={() => props.onClose()}>
                <Ic i="i-x" />
              </button>
            </div>
          </Show>
          <header class="ih" data-has-find={claimThread() && !find.open() ? "" : undefined}>
            <h2 class="itt" id="itm-t" tabindex="-1" ref={(el) => (heading = el)} title={parsed().code ? str(x().title) : undefined}>
              {title()}
            </h2>
            {/* Find (Wave F): a tool of the head, beside the title, in every frame (under 600px of pane beside a list,
                where the head is the bar's, it alone stays, at the end of the state's line: outcome-ledger.css). */}
            <Show when={claimThread() && !find.open()}>
              <FindButton find={find} class="tf-task" />
            </Show>
            <Show when={props.wide}>
              <CopyIdButton id={props.id} kind="task" class="ib" />
              <TaskMenu id={props.id} />
            </Show>
          </header>
          <Show when={find.open()}>
            <div class="tf-inline">
              <FindBar find={find} what="task" linked={false} steps={false} />
              <div class="tf-hits" data-find-skip="">
                <FoundList find={find} thread={null} />
              </div>
            </div>
          </Show>
          <p class="num stl tkc">
            <span class={s() === "you" || s() === "stuck" ? (owed() ? "u-chip st bad" : "u-chip st") : "u-chip st"}>{word()}</span>
            <Show when={parsed().code}>{(code) => <span class="tk-code">{code()}</span>}</Show>
            <Show when={Number(x().round ?? 0) > 0}>
              <span class="u-chip">{roundWords(Number(x().round))}</span>
            </Show>
            <Show when={str(x().repo)}>{(repo) => <span class="trepo">{repo()}</span>}</Show>
            <Show when={owed()} fallback={<Show when={x().proof}>{(p) => <span class="q">{when(Number((p() as Row).at))}</span>}</Show>}>
              <Show when={behind() > 0}>
                <span class="q">{t("outcomes.behind", { n: behind() })}</span>
              </Show>
            </Show>
          </p>
          <Show when={owed() && str(((x().stuck ?? {}) as Row).reason)}>
            <p class="why">{str(((x().stuck ?? {}) as Row).reason)}</p>
          </Show>
          {/* Claimed (or finished), the thread on it leads: one tap into the live run, under the title and its state.
              Unclaimed, the facts and the brief lead and "Nobody yet" follows them. */}
          <Show when={claimed()}>
            <Working i={x()} closed={!owed()} />
          </Show>
          <Show when={owed() && str(x().body)}>{(body) => <LongText class="ibd" text={body()} />}</Show>
          <dl class="u-facts tkf">
            <Show when={owed()}>
              <Field name={t("outcomes.holder.name")} cr>
                <Holder i={x()} />
              </Field>
              <Show when={closesText(x())}>
                <Field name={t("outcomes.field.closes")}>
                  <span class="v2">
                    <span>{closesText(x(), status()?.member ?? null)}</span>
                  </span>
                </Field>
              </Show>
              <For each={waitsOf(x())}>
                {(w) => (
                  <Field name={t("outcomes.field.waitsOn")}>
                    <WaitLine w={w} i={x()} />
                  </Field>
                )}
              </For>
            </Show>
            <Show when={!owed() && proofText(x())}>
              <Field name={t(x().state === "dropped" ? "outcomes.why" : "outcomes.proof")}>
                <span class="v2">
                  <span>{proofText(x())}</span>
                </span>
              </Field>
            </Show>
            <Show when={owed()}>
              <Show when={((x().gate as string[] | undefined) ?? []).length}>
                <Field name={t("outcomes.field.askBefore")}>
                  <span class="v2">
                    <For each={(x().gate as string[]) ?? []}>{(g) => <span>{GATES[g]?.name ?? cap(g.replace(/_/g, " "))}</span>}</For>
                  </span>
                </Field>
              </Show>
              <RunsOn i={x()} />
            </Show>
            <Show when={((x().sources as Row[] | undefined) ?? []).length}>
              <Field name={t("outcomes.field.created")}>
                <ul class="vl">
                  <For each={(x().sources as Row[]) ?? []}>{(src) => <From s={src} />}</For>
                </ul>
              </Field>
            </Show>
          </dl>
          <Show when={!claimed()}>
            <Working i={x()} closed={!owed()} />
          </Show>
          <PastThreads item={x()} />
          <Show when={done() || mode() || !owed()}>
            <Show
              when={done() || mode()}
              fallback={
                <div class="acts">
                  <button type="button" class="btn" onClick={() => setMode("reopen")}>
                    {t("outcomes.reopen")}
                  </button>
                </div>
              }
            >
              <form class="nf" onSubmit={submit}>
                <div class="comp">
                  <label class="sr" for="itm-n">
                    {mode() === "drop" ? t("outcomes.whyDrop") : mode() === "reopen" ? t("outcomes.whatIsLeft") : t("outcomes.note")}
                  </label>
                  <div class="comp-t">
                    <textarea id="itm-n" rows="1" {...refuseOurs()} placeholder={mode() === "drop" ? t("outcomes.whyDrop") : mode() === "reopen" ? t("outcomes.whatIsLeft") : t("outcomes.note")} ref={(el) => (note = el)} onInput={(e) => grow(e.currentTarget)} />
                  </div>
                </div>
                <div class="acts">
                  <button type="submit" class="btn pri">
                    {mode() === "drop" ? t("outcomes.drop") : mode() === "reopen" ? t("outcomes.reopen") : t("outcomes.finish")}
                  </button>
                  <Show when={mode()}>
                    <button type="button" class="btn" onClick={() => setMode(null)}>
                      {t("outcomes.w.cancel")}
                    </button>
                  </Show>
                </div>
              </form>
            </Show>
          </Show>
        </article>
      )}
    </Show>
  );
}
