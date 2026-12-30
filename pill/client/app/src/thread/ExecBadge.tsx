// Where a thread, a discussion or a task runs, said quietly beside it (execLocation.ts): Local, a node's name, an
// Isolated VM or a cloud sandbox, with the whole of it on hover. Drawn only where it tells something: there is more
// than one target, or it runs isolated. Read from the rows every client holds, so a list of tasks reads nothing more.

import { Show, createContext, createMemo, useContext } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { useModel } from "../model";
import { useHealth, useRow, useRows, useRowsLoaded, useWholeThread } from "../sync";
import { Ic, str } from "../ui";
import { effectiveThreadRole, execWhereLocation, hasMultipleTargetsFromRows, sameLocation, showExecIndicator, targetWords } from "./execLocation";
import type { AgentManagedAt, ExecLocation } from "./execLocation";
import { FailoverBadge } from "./FailoverBadge";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/composer";

/** What every indicator on a screen reads: the nodes, places and workspace, and whether there is a choice of where. */
export interface ExecEnv {
  projects: Accessor<Row[]>;
  /** Every role: a thread's own target comes before its project's. */
  roles: Accessor<Row[]>;
  /** Whether every role is read: until then a thread's role may only not be in yet (none says not read). */
  rolesLoaded?: Accessor<boolean>;
  nodes: Accessor<Row[]>;
  places: Accessor<Row[]>;
  workspace: Accessor<Row | undefined>;
  /** The nodes the health row says are not connected now. */
  offline: Accessor<ReadonlySet<string>>;
  multiple: Accessor<boolean>;
}

// Null where no screen shares one: Solid 2 throws on a context with no value and no default.
export const ExecEnvContext = createContext<ExecEnv | null>(null);

/** The rows read once for a screen; a list of tasks shares them through `ExecEnvContext`. */
export function makeExecEnv(): ExecEnv {
  const m = useModel();
  const nodes = useRows("node", () => ({ kind: "node" }));
  const { rows: roles, loaded: rolesLoaded } = useRowsLoaded("role", () => ({ kind: "role" }));
  const health = useHealth();
  const offline = createMemo(() => {
    const ps = (health()?.places as Row[] | undefined) ?? [];
    return new Set(ps.filter((x) => x && x.kind === "node" && x.up === false).map((x) => str(x.id)));
  });
  const multiple = createMemo(() => hasMultipleTargetsFromRows(nodes(), m.workspace(), offline()));
  return { projects: m.projects, roles, rolesLoaded, nodes, places: m.places, workspace: m.workspace, offline, multiple };
}

export function useExecEnv(): ExecEnv {
  return useContext(ExecEnvContext) ?? makeExecEnv();
}

/**
 * The indicator itself: an outline mark and short words, the whole of it as its name and tooltip. An Agent-Managed
 * server says its integration, the server and the `Agent Managed` chip, each its own span (never a mid-dot between).
 */
export function ExecBadge(props: { loc: ExecLocation; compact?: boolean }): JSX.Element {
  return (
    <Show
      when={props.loc.agentManaged}
      fallback={
        <span class={props.compact ? "exl exl-c" : "exl"} role="img" title={props.loc.detail} aria-label={props.loc.detail} data-exec={props.loc.kind}>
          <Ic i={props.loc.icon} class="ic s" />
          <span class="exl-t">{props.loc.label}</span>
        </span>
      }
    >
      {(am) => <AgentManagedPill at={am()} detail={props.loc.detail} compact={props.compact} />}
    </Show>
  );
}

/**
 * Where an Agent-Managed thread runs, as a pill that is never a control: the cloud mark, the integration's name, the
 * server's label and the `Agent Managed` chip. Short of room the integration's name steps out, then the label is cut
 * short, never the chip (exec-location.css; the label and the chip are one part, `.exl-g`, for that). `chip`: drawn
 * where a place picker would stand (the composer).
 */
export function AgentManagedPill(props: { at: AgentManagedAt; detail: string; compact?: boolean; chip?: boolean }): JSX.Element {
  return (
    <span class={`exl exl-am${props.compact ? " exl-c" : ""}${props.chip ? " exl-chip" : ""}`} role="img" title={props.detail} aria-label={props.detail} data-exec="agent-managed">
      <Ic i="i-cloud" class="ic s" />
      <span class="exl-i" aria-hidden="true">
        {props.at.integrationName}
      </span>
      <span class="exl-g" aria-hidden="true">
        <span class="exl-t">{props.at.label}</span>
        <span class="exl-b">{t("composer.place.managed")}</span>
      </span>
    </span>
  );
}

/**
 * Where this thread (or task) runs, when that is worth saying. `env`: shared rows, when a screen draws many.
 * `whole`: false while the thread's row is still held cut (`useWholeThread`), read as not in yet.
 * `children`: what to wrap the indicator in, drawn only with it.
 */
export function ExecWhere(props: { thread?: Row | null; item?: Row | null; project?: Row | null; whole?: boolean; compact?: boolean; env?: ExecEnv; children?: (badge: JSX.Element) => JSX.Element }): JSX.Element {
  const env = props.env ?? useExecEnv();
  const project = () => {
    if (props.project) return props.project;
    const id = str(props.thread?.project) || str(props.item?.project);
    return id ? env.projects().find((p) => p.id === id) : undefined;
  };
  // Its own role; a member's new discussion the hub has not answered yet, its project's Hive (the hub assigns it), so
  // it never says the project's target first; a task no thread has claimed, the role it is held for (its worker runs
  // as it). The same words worked out again (a node's heartbeat) redraw nothing.
  const role = () => effectiveThreadRole(props.thread, str(project()?.id) || str(props.thread?.project), env.roles(), props.item);
  // Nothing while where it runs is not read yet (`execWhereLocation`): its thread's row still held cut (`whole`), or a
  // role it waits on not read yet (the screen's roles still coming in as it opens).
  const loc = createMemo(
    () => execWhereLocation({ thread: props.thread, role: role(), item: props.item, project: project(), workspace: env.workspace(), nodes: env.nodes(), places: env.places(), whole: props.whole, rolesLoaded: env.rolesLoaded?.() }),
    { equals: sameLocation },
  );
  return (
    <Show when={showExecIndicator(loc(), env.multiple()) ? loc() : null}>
      {(l) => {
        const badge = <ExecBadge loc={l()} compact={props.compact} />;
        return props.children ? props.children(badge) : badge;
      }}
    </Show>
  );
}

/**
 * Where a task runs: the thread that claimed it; unclaimed, the target it names, else the machine whose place it must
 * run at (bar an Isolated VM it inherits), else the target its role, its project (or the workspace) sets, as its
 * worker would run. Nothing for a closed or dropped task, or one that nothing places.
 */
export function ItemExecWhere(props: { item: Row; compact?: boolean; children?: (badge: JSX.Element) => JSX.Element }): JSX.Element {
  const env = useExecEnv();
  const active = () => props.item.state !== "closed" && props.item.state !== "dropped";
  const claimed = () => (active() ? str(((props.item.claim ?? null) as Row | null)?.thread) || null : null);
  const thread = useRow("thread", claimed);
  // Where its thread runs is in its whole row (`target`, `node`), not the cut one a list holds: held whole while drawn,
  // and read as not in while still cut (a worker at rest, its row cut again by a reconnect's catch-up).
  const whole = useWholeThread(claimed);
  // Claimed, its thread's row first: until it is in, nothing rather than where the task alone would run.
  const shown = () => active() && (!claimed() || !!thread());
  return (
    <Show when={shown()}>
      <ExecWhere thread={claimed() ? thread() : null} item={props.item} whole={whole()} compact={props.compact} env={env} children={props.children} />
    </Show>
  );
}

/**
 * A task's one-off target (`item.target`) as a badge (its field names it "Where it runs", so the badge says only where): the machine's name, `<Machine> · Isolated VM`, `Cloud sandbox`
 * or the provider's name (`targetWords`), with its outline mark. Several providers tried in order: the first and how
 * many stand behind it, the whole order its name and tooltip. Never an id. Nothing for a target it cannot read.
 */
export function TargetBadge(props: { target: string; env?: ExecEnv }): JSX.Element {
  const env = props.env ?? useExecEnv();
  const said = createMemo(() => targetWords(props.target, env.nodes(), env.workspace()), { equals: (a, b) => a?.words === b?.words && a?.kind === b?.kind });
  return (
    <Show when={said()}>
      {(w) => (
        <span class="exl exl-once" role="img" title={w().words} aria-label={w().words} data-exec={w().kind}>
          <Ic i={w().icon} class="ic s" />
          <span class="exl-t">{w().chain?.primary ?? w().words}</span>
          <Show when={w().chain}>{(c) => <FailoverBadge count={c().count} />}</Show>
        </span>
      )}
    </Show>
  );
}
