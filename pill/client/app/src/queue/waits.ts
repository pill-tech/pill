// What a queued turn waits for, in plain words: the pure part the Queue (Queue.tsx) and a thread's slot-wait line
// (thread/SlotWait.tsx) share, so a wait reads the same in both. No page: the rows it reads are passed in.

import type { Row } from "@pill/sync";
import { roleLoads } from "../roles/capacity";
import { runningOnPlace } from "./placeLoad";
// Its type only: the resolver itself is handed in (`RunContext.sandboxOf`), so this module still loads with no
// `@pill/sync` (which execLocation reads its targets from) for the tests that read it with no page.
import type { RunningSandbox, runningSandboxOf } from "../thread/execLocation";

const str = (v: unknown): string => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));
const cap = (name: string): string => (name ? name.charAt(0).toUpperCase() + name.slice(1) : name);

/** What the wait words read beyond the entry: the device's rows, by kind. */
export interface WaitFacts {
  places: Map<string, Row>;
  roles: Map<string, Row>;
  models: Row[];
  resources: Row[];
  compartments: Row[];
  accounts: Row[];
  /** The workspace's `hub_state` (`running`, `paused`, `off`); empty is running. */
  hubState: string;
  /** A project's state (`active`, `paused`, `stopped`, `archived`): read only for an entry no hub has weighed yet. */
  projectState: (id: unknown) => string;
  /** Threads running now, every project's: how full a place or a role is. */
  running: Row[];
  /**
   * The owner's assistant thread (`workspace.assistant_thread`): a top-level assistant main thread takes none of a
   * place's room (`runningOnPlace`). Null: only contacts' channel conversations are left out.
   */
  ownAssistant: string | null;
  /** A project's name ("Home" for none). */
  projectName: (id: unknown) => string;
  /** The workspace's cloud sandbox providers, for their names. */
  sandboxes?: Row[];
  /** Their live counts and limits (`places.list`'s `sandbox_jobs`); null or left out until read. */
  sandboxNow?: Row | null;
}

/**
 * How full cloud sandboxes are, at one provider (`id`) or in all (none): the limit that is reached, threads' own or
 * jobs' and threads' together, else the one nearer to it. Null while neither is a number, or nothing was read.
 */
export function sandboxRoom(now: Row | null | undefined, id?: string): { used: number; limit: number } | null {
  const at = id ? ((now?.providers as Row[] | undefined) ?? []).find((p) => p.id === id) : now;
  if (!at) return null;
  const room = (used: unknown, limit: unknown) => (typeof limit === "number" && limit > 0 ? [{ used: Math.max(0, Number(used ?? 0) || 0), limit }] : []);
  const caps = [...room(at.thread_vms, id ? at.max_threads : at.threads_max), ...room(at.live_sandboxes, id ? at.max_sandboxes : at.sandboxes_max)];
  return caps.sort((a, b) => a.limit - a.used - (b.limit - b.used))[0] ?? null;
}

/**
 * How full what a sandbox job waits for is, in words: the limit on jobs ("8 of 10 jobs"), or the one on jobs' and
 * threads' sandboxes together ("50 of 50") where that is the nearer to full, as it then is what holds the job back.
 * "Jobs" until the counts are read.
 */
export function jobRoom(now: Row | null | undefined, id?: string): string {
  const at = id ? ((now?.providers as Row[] | undefined) ?? []).find((p) => p.id === id) : now;
  if (!at) return "Jobs";
  const count = (v: unknown) => Math.max(0, Number(v ?? 0) || 0);
  const left = (used: number, most: unknown) => (typeof most === "number" ? Math.max(0, most - used) : Infinity);
  const [jobs, live, both] = [count(at.running), count(at.live_sandboxes), id ? at.max_sandboxes : at.sandboxes_max];
  if (left(live, both) < left(jobs, at.max)) return `${live} of ${both as number}`;
  return typeof at.max === "number" ? `${jobs} of ${at.max} jobs` : `${jobs} jobs`;
}

/** What a wait for a cloud sandbox is for: its provider's name, or "Cloud sandboxes" for the limit across them all. */
const sandboxName = (f: Pick<WaitFacts, "sandboxes">, id: unknown): string => (id ? str((f.sandboxes ?? []).find((p) => p.id === id)?.name) : "") || "Cloud sandboxes";

/** Entries waiting for the same thing share this key (a place, a role, a model, a resource, a reach). */
export const waitsKey = (e: Row): string => {
  const w = (e.waits_for ?? {}) as Row;
  if (w.kind === "reach") return `reach:${str(w.needs)}:${str(w.compartment ?? w.project)}`;
  return `${str(w.kind)}:${str(w.place ?? w.role ?? w.model ?? w.resource ?? w.account ?? w.provider)}`;
};

/**
 * First to run first, as the record admits them (`order_queue`): said to run
 * next (the latest first), then a person waiting, then the rest, a parent
 * back from its helper ahead within each. Work waiting for a place is one
 * line across projects, by age. Within a project: Hive's maintenance before
 * an agent calling on it, then the outcome's rank (none last), then age; the
 * projects take turns.
 */
export function queueOrder(entries: Row[]): Row[] {
  const forPlace = (e: Row) => str((e.waits_for as Row | undefined)?.kind) === "place";
  const tier = (e: Row) => (e.run_next ? 0 : e.person_waiting ? 1 : 2) * 2 + (e.resuming ? 0 : 1);
  const who = (e: Row) => {
    const w = (e.who ?? {}) as Row;
    return `${str(w.kind)}:${str(w.thread ?? w.job)}`;
  };
  const rank = (e: Row) => str(e.outcome_rank);
  // The record's (priority, no rank, rank, age, who); for a place, (0, no, none, age, who).
  const tuple = (e: Row): Array<number | string> => {
    const age = Number(e.entered_at ?? 0);
    if (forPlace(e)) return [0, 0, "", age, who(e)];
    const priority = e.priority === null || e.priority === undefined ? 1 : Number(e.priority);
    return [priority, rank(e) ? 0 : 1, rank(e), age, who(e)];
  };
  const within = (a: Row, b: Row) => {
    const [x, y] = [tuple(a), tuple(b)];
    for (let i = 0; i < x.length; i++) if (x[i] !== y[i]) return x[i]! < y[i]! ? -1 : 1;
    return 0;
  };
  const groups = new Map<string, Row[]>();
  for (const e of entries) {
    const key = `${tier(e)}|${forPlace(e) ? "place" : `p:${str(e.project)}`}`;
    groups.set(key, [...(groups.get(key) ?? []), e]);
  }
  const keyed: Array<{ tier: number; said: number; turn: number; e: Row }> = [];
  for (const group of groups.values()) {
    group.sort(within);
    group.forEach((e, turn) => keyed.push({ tier: tier(e), said: -Number(e.run_next ?? 0), turn: tier(e) === 0 ? 0 : turn, e }));
  }
  keyed.sort((a, b) => a.tier - b.tier || a.said - b.said || a.turn - b.turn || within(a.e, b.e));
  return keyed.map((k) => k.e);
}

/** A thread's queue entry, when its turn waits in the queue. */
export function entryOf(entries: Row[], thread: string): Row | undefined {
  return entries.find((e) => {
    const w = (e.who ?? {}) as Row;
    return w.kind === "thread" && str(w.thread) === thread;
  });
}

/**
 * The quiet word beside a place the Queue's Running groups name, in the locked glossary (Place / Machine, never
 * "Node"): the hub's own place, a virtual machine, and any other a machine. Empty with no place. A thread in a cloud
 * sandbox runs at no place of the hub's, so it is not named here: its group says Sandbox (`groupRunning`).
 */
export function placeKind(p: Row | undefined): string {
  if (!p) return "";
  if (str(p.kind) === "hub") return "Hub";
  if (str(p.where) === "vm") return "VM";
  return "Machine";
}

/** How full a place is, as the hub counts it (`queue/placeLoad.ts`): every running thread but an assistant main thread. */
export { isAssistantMainThread, runningOnPlace, takesPlaceRoom } from "./placeLoad";

/** Threads taking turns by project: each project's first, then each one's second, keeping their order within it. */
export function byTurns(ts: Row[]): Row[] {
  const by = new Map<string, Row[]>();
  for (const t of ts) by.set(str(t.project), [...(by.get(str(t.project)) ?? []), t]);
  const lists = [...by.values()];
  const out: Row[] = [];
  for (let i = 0; out.length < ts.length; i++) for (const l of lists) if (i < l.length) out.push(l[i]!);
  return out;
}

/** One of the Queue's Running groups: a place with how full it is, or a cloud sandbox provider with how many run. */
export interface RunGroup {
  /** `place:<id>`, or the sandbox's (`sandbox:<provider id>`, or `sandbox` for the one "Cloud sandbox"). */
  key: string;
  sandbox: boolean;
  /** The place's id; empty for a sandbox. */
  place: string;
  name: string;
  /**
   * The quiet word beside it: Machine, VM or Hub (`placeKind`); Sandbox for a named provider; none for the one
   * "Cloud sandbox", whose name already says it.
   */
  kind: string;
  threads: Row[];
  /**
   * How many run there now, every project's. A place's, as the hub counts its slots (`runningOnPlace`): every running
   * thread at it but a top-level assistant main thread, so it reads as Queued's wait does. A run in a cloud sandbox,
   * its own or a provider's pool, is at no place and takes none of them.
   * A sandbox's, and the no-place group's, by where each runs (`runningSandboxOf`).
   */
  used: number;
  /** How many the place may run at once, or a provider's sandboxes where they are limited; 0 for a sandbox with no limit. */
  slots: number;
}

/** The rows the Running groups read, and where a thread's sandbox is (`runningSandboxOf`, the badge's own). */
export interface RunContext {
  places: ReadonlyMap<string, Row>;
  nodes: ReadonlyMap<string, Row>;
  projects: ReadonlyMap<string, Row>;
  /** A thread's role, whose own target comes before its project's. */
  roles?: ReadonlyMap<string, Row>;
  workspace: Row | undefined;
  sandboxOf: typeof runningSandboxOf;
  /** A provider's threads' sandboxes awake and how many may be (`sandboxRoom`); null or left out where nothing limits them. */
  roomOf?: (provider: string) => { used: number; limit: number } | null;
}

/**
 * What runs now, by where it runs, in the order first met: a thread in a cloud sandbox (on a provider's node, or in one
 * of its own with no node) under its provider, whatever place its row still names (one from before the hub let go of it);
 * any other under its place. `used` reads `allRunning` (every project's): a place's counts every thread at it but a
 * top-level assistant main thread, as the hub fills its slots (`runningOnPlace`, the count Queued's wait reads); a
 * cloud sandbox's run, a pool's too, is at no place, so it takes no machine's slot;
 * a sandbox's, and the no-place group's, count the threads grouped the same, so a run in a sandbox of its own (no
 * place) never fills "A place". `interleave` (All projects): each group's threads take turns by project.
 */
export function groupRunning(visible: Row[], allRunning: Row[], ctx: RunContext, interleave: boolean): RunGroup[] {
  const sandboxOf = (t: Row): RunningSandbox | null => ctx.sandboxOf({ thread: t, role: ctx.roles?.get(str(t.role)), project: ctx.projects.get(str(t.project)), workspace: ctx.workspace, nodes: ctx.nodes });
  const keyOf = (t: Row) => sandboxOf(t)?.key ?? `place:${str(t.place)}`;
  const groups = new Map<string, RunGroup>();
  for (const t of visible) {
    const sb = sandboxOf(t);
    const key = sb?.key ?? `place:${str(t.place)}`;
    let g = groups.get(key);
    if (!g) {
      if (sb) g = { key, sandbox: true, place: "", name: sb.name, kind: sb.key === "sandbox" ? "" : "Sandbox", threads: [], used: 0, slots: 0 };
      else {
        const p = ctx.places.get(str(t.place));
        g = { key, sandbox: false, place: str(t.place), name: str(p?.name) || "A place", kind: placeKind(p), threads: [], used: 0, slots: Number(p?.at_once ?? 0) };
      }
      groups.set(key, g);
    }
    g.threads.push(t);
  }
  // By where each runs, only when a group counts so: a sandbox's, or the no-place group's.
  const byKey = new Map<string, number>();
  if ([...groups.values()].some((g) => g.sandbox || !g.place)) {
    for (const t of allRunning) {
      const key = keyOf(t);
      byKey.set(key, (byKey.get(key) ?? 0) + 1);
    }
  }
  return [...groups.values()].map((g) => {
    const threads = interleave ? byTurns(g.threads) : g.threads;
    if (!g.sandbox && g.place) return { ...g, threads, used: runningOnPlace(allRunning, g.place, str(ctx.workspace?.assistant_thread) || null) };
    // A provider whose sandboxes are limited: how full it is as the hub counts it, a sandbox awake between turns too.
    const room = g.sandbox && g.key !== "sandbox" ? ctx.roomOf?.(g.key.slice("sandbox:".length)) : null;
    return room ? { ...g, threads, used: room.used, slots: room.limit } : { ...g, threads, used: byKey.get(g.key) ?? 0 };
  });
}

/**
 * Sandbox jobs waiting for a slot, drawn as the queue's entries are: the hub's scheduler has their line, and no
 * `queue_entry` is kept of one. Under the provider each named, else all together; those said to run next first, the
 * latest said first, then the longest waiting. `projectOf`: a thread's project (null: Home's), undefined while its row
 * is not here yet, and the entry then says `placed: false`: whose it is is not known, never Home's.
 */
export function jobEntries(jobs: Row[], projectOf: (thread: string) => unknown): Row[] {
  const said = (e: Row) => Number(e.run_next ?? 0);
  return jobs
    .filter((j) => j.state === "queued" && j.sandbox)
    .map((j) => {
      const project = projectOf(str(j.thread));
      return {
        who: { kind: "job", job: j.id },
        waits_for: { kind: "sandbox_job", provider: (j.sandbox as Row).provider ?? null },
        project: project ?? null,
        ...(project === undefined ? { placed: false } : {}),
        entered_at: j.at,
        ...(j.run_next ? { run_next: j.run_next } : {}),
        title: str(j.command).trim().split("\n")[0],
      } as unknown as Row;
    })
    .sort((a, b) => said(b) - said(a) || Number(a.entered_at ?? 0) - Number(b.entered_at ?? 0));
}

/** Whether an entry is `project`'s own (null: Home's): never one whose thread is not known yet. */
export const entryIn = (e: Row, project: string | null): boolean => e.placed !== false && (str(e.project) || null) === project;

/** Where an entry stands among those waiting for the same thing: 1 runs first. 0 when it is not there. */
export function placeInQueue(entries: Row[], entry: Row): number {
  const key = waitsKey(entry);
  const who = (e: Row) => `${str((e.who as Row | undefined)?.kind)}:${str((e.who as Row | undefined)?.thread ?? (e.who as Row | undefined)?.job)}`;
  const mine = who(entry);
  return queueOrder(entries.filter((e) => waitsKey(e) === key)).findIndex((e) => who(e) === mine) + 1;
}

/** Threads running on a place, every project's, as the hub counts its slots. */
const usedOn = (f: WaitFacts, place: string): number => runningOnPlace(f.running, place, f.ownAssistant);

/**
 * How many a place or a role runs of how many it may. A role's is its load as the Roles page counts it (`roleLoads`,
 * the hub's `running_in_role`): a member's own turn with Hive takes none of its room, and a limit under one is none.
 */
function fullness(f: WaitFacts, kind: "place" | "role", id: string): { used: number; limit: number | null } {
  if (kind === "place") return { used: usedOn(f, id), limit: Number(f.places.get(id)?.at_once ?? 0) };
  const role = f.roles.get(id);
  const load = role ? roleLoads([role], f.running, []).get(id) : undefined;
  return { used: load?.used ?? 0, limit: load?.atOnce ?? null };
}

/** What a model that is not up says, by its state. */
function modelSaid(f: WaitFacts, model: string): string {
  const m = f.models.find((x) => x.name === model);
  const st = (m?.state ?? {}) as Row;
  const at = (ms: number) => new Date(ms).toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });
  const said: Record<string, string> = { down: st.since ? `Down since ${at(Number(st.since))}` : "Model down", limited: "At rate limit", sign_in: "Needs sign-in", off: "Model disabled" };
  return said[str(st.state)] ?? "";
}

/** Nothing it may use reaches its compartment or project: said as "No place reaches CBP". */
function reachSaid(f: WaitFacts, w: Row): string {
  const of = w.compartment ? str(f.compartments.find((c) => c.id === w.compartment)?.name) : w.project ? f.projectName(w.project) : "Personal & Home";
  return `No ${w.needs === "account" ? "account" : "place"} reaches ${of}`;
}

/** An account a wait names, by its name (the capacity carries its id). */
const accountName = (f: WaitFacts, w: Row): string => {
  const a = f.accounts.find((x) => x.id === w.account || x.name === w.account);
  return str(a?.name);
};

/** What a queued group waits for (the Queue's group heading): its name, the quiet words beside it, and whether those words are a fault. */
export function waitsFor(e: Row, f: WaitFacts): [string, string, boolean] {
  const w = (e.waits_for ?? {}) as Row;
  if (w.kind === "place") {
    const p = f.places.get(str(w.place));
    return [str(p?.name), `${usedOn(f, str(w.place))} of ${Number(p?.at_once ?? 0)}`, false];
  }
  if (w.kind === "role") return [cap(str(f.roles.get(str(w.role))?.name)), "", false];
  if (w.kind === "model") return [str(w.model), modelSaid(f, str(w.model)), true];
  if (w.kind === "reach") return [reachSaid(f, w), "", true];
  if (w.kind === "account") return [accountName(f, w) || "An account", "", false];
  if (w.kind === "sandbox") {
    const room = sandboxRoom(f.sandboxNow, str(w.provider));
    return [sandboxName(f, w.provider), room ? `${room.used} of ${room.limit}` : "", false];
  }
  if (w.kind === "sandbox_job") return [sandboxName(f, w.provider), jobRoom(f.sandboxNow, str(w.provider)), false];
  return [str(f.resources.find((r) => r.id === w.resource)?.name), "", false];
}

/**
 * A thread's wait in plain words: why it waits (`reason`), what for with how full it is (`what`), and whether running
 * it next can help (`runNext`: not while the hub or its project holds every turn, nor when nothing reaches it or
 * nothing is full).
 */
export interface SlotWords {
  reason: string;
  what: string;
  runNext: boolean;
}

/** Said while nothing it waits for is full: the hub holds it for a reason the client cannot see (no place it may use). */
export const WAITING = "Waiting to start";

/**
 * What holds a turn back, as its entry says (`held`): the hub paused or off, or its project paused or stopped. An
 * entry with no `why` was written before the hub weighed it so (an older hub, or one not weighed since): its project's
 * state is read instead, as it was before entries said.
 */
function heldSaid(e: Row, f: WaitFacts): SlotWords | null {
  const held = (e.held ?? null) as Row | null;
  const hub = held?.by === "hub" ? str(held.state) : str(f.hubState) || "running";
  if (hub !== "running") return { reason: hub === "off" ? "Hub off" : "Hub paused", what: "", runNext: false };
  const said = (state: unknown, project: unknown): SlotWords => ({ reason: state === "stopped" ? "Project stopped" : "Project paused", what: f.projectName(project), runNext: false });
  if (held?.by === "project") return said(held.state, held.project);
  if (str(e.why) || !str(e.project)) return null;
  const state = f.projectState(e.project);
  return state === "paused" || state === "stopped" ? said(state, e.project) : null;
}

/**
 * The words of a thread's slot-wait line. What holds it back whatever the queue says it waits for is said first: the
 * hub paused or off holds every turn, its project paused or stopped one it does not keep, as the hub weighed it (a
 * kept thread is not held, and waits only for room). A place or a role waits for a slot only when it is full, said
 * with how full it is; a model says why it is not up; nothing reaching the work says so; an account or a resource, by
 * its name. Otherwise it is only waiting to start.
 */
export function slotWords(e: Row, f: WaitFacts): SlotWords {
  const w = (e.waits_for ?? {}) as Row;
  const held = heldSaid(e, f);
  if (held) return held;
  if (w.kind === "place" || w.kind === "role") {
    const id = str(w.kind === "place" ? w.place : w.role);
    const row = w.kind === "place" ? f.places.get(id) : f.roles.get(id);
    const name = w.kind === "place" ? str(row?.name) : cap(str(row?.name));
    const { used, limit } = fullness(f, w.kind, id);
    const full = limit !== null && used >= limit;
    const what = name ? (limit === null ? name : `${name} (${used} of ${limit})`) : "";
    return full ? { reason: "Waiting for a slot", what, runNext: true } : { reason: WAITING, what: "", runNext: false };
  }
  if (w.kind === "model") {
    const said = modelSaid(f, str(w.model));
    return said ? { reason: said, what: str(w.model), runNext: true } : { reason: WAITING, what: "", runNext: false };
  }
  if (w.kind === "reach") return { reason: reachSaid(f, w), what: "", runNext: false };
  if (w.kind === "sandbox") {
    const room = sandboxRoom(f.sandboxNow, str(w.provider));
    const name = sandboxName(f, w.provider);
    return { reason: "Waiting for a sandbox slot", what: room ? `${name} (${room.used} of ${room.limit})` : name, runNext: true };
  }
  if (w.kind === "account") return { reason: "Waiting for an account", what: accountName(f, w), runNext: true };
  return { reason: "Waiting for a resource", what: str(f.resources.find((r) => r.id === w.resource)?.name), runNext: true };
}
