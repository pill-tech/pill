// How full each of a project's roles is, counted as the hub counts it when it admits a turn
// (`pill_record::hub::running_in_role`): a role's threads running now, except a member's own turn with Hive, which
// never takes any of Hive's room; and the turns queued for the role's room (`waits_for: { kind: "role" }`). No page
// here, so the unit tests read it.

import type { Row } from "@pill/sync";

export interface RoleLoad {
  role: string;
  /** Its threads running now, as the hub counts them against `at_once`. */
  used: number;
  /** Its `at_once`; none: no limit. */
  atOnce: number | null;
  /** Turns waiting for its room. */
  waiting: number;
  /** As many running as it allows. */
  full: boolean;
}

const s = (v: unknown) => (typeof v === "string" ? v : "");

/** Hive's role: a member talking with Hive takes none of its room. */
export const isHive = (role: Row) => role.project_role === "hive";

/** A turn a member's own message started (`members_turn`). */
export const membersTurn = (thread: Row) => s((thread.turn_by as Row | null | undefined)?.kind) === "member";

/** A role's limit: a whole number from one up, else none. */
export const atOnceOf = (role: Row): number | null => (typeof role.at_once === "number" && role.at_once >= 1 ? role.at_once : null);

/** Whether the hub starts the ready tasks held for a role by itself (`auto_dispatch`, on when left out). Off: Hive places each. */
export const startsItself = (role: Row): boolean => role.auto_dispatch !== false;

/** Whether a thread takes some of its role's room now: it runs, and it is not a member's own turn with Hive. */
export const takesRoom = (role: Row, thread: Row): boolean => thread.state === "running" && !(isHive(role) && membersTurn(thread));

/** Since when a thread has run; never, for one that does not say (none, or 0). */
const runsSince = (t: Row): number => (typeof t.running_since === "number" && t.running_since > 0 ? t.running_since : Infinity);

/** Threads at work in order, the longest first; any that does not say since when after all that do. */
export const longestFirst = (a: Row, b: Row): number => {
  const [x, y] = [runsSince(a), runsSince(b)];
  return x === y ? 0 : x - y;
};

/** The threads whose turn waits for this role's room, in the queue's order. */
export const waitingIn = (role: string, queue: Row[]): string[] =>
  queue
    .filter((e) => {
      const w = (e.waits_for ?? {}) as Row;
      return w.kind === "role" && s(w.role) === role;
    })
    .map((e) => s((e.who as Row | null | undefined)?.thread))
    .filter(Boolean);

/** Each role's load, by its id: `threads` and `queue` may be the whole workspace's; only these roles' are counted. */
export function roleLoads(roles: Row[], threads: Row[], queue: Row[]): Map<string, RoleLoad> {
  const out = new Map<string, RoleLoad>();
  const byId = new Map(roles.map((r) => [s(r.id), r]));
  for (const r of roles) {
    const atOnce = atOnceOf(r);
    out.set(s(r.id), { role: s(r.id), used: 0, atOnce, waiting: 0, full: false });
  }
  for (const t of threads) {
    const role = byId.get(s(t.role));
    if (!role || !takesRoom(role, t)) continue;
    out.get(s(t.role))!.used++;
  }
  for (const e of queue) {
    const w = (e.waits_for ?? {}) as Row;
    if (w.kind !== "role") continue;
    const load = out.get(s(w.role));
    if (load) load.waiting++;
  }
  for (const load of out.values()) load.full = load.atOnce !== null && load.used >= load.atOnce;
  return out;
}

export interface Starved {
  /** Turns waiting for a role's room, every role's together. */
  waiting: number;
  /** The starved roles, named with their counts (`Workhorse 6/6, 3 waiting`), one per line: for a pointer's hover. */
  title: string;
  /** The same in words a screen reader says well (`Workhorse 6 of 6 active, 3 waiting`), one sentence. */
  said: string;
}

/**
 * What the Roles row in the sidebar says: only roles with turns waiting for their room. A role that is full with
 * nothing waiting is not starved, so it says nothing. A role with no limit (a wait left from before its limit was
 * cleared) says how many run, not a limit it has not got.
 */
export function starved(roles: Row[], loads: Map<string, RoleLoad>, name: (role: Row) => string): Starved {
  const shown: string[] = [];
  const spoken: string[] = [];
  let waiting = 0;
  for (const r of roles) {
    const load = loads.get(s(r.id));
    if (!load || load.waiting === 0) continue;
    waiting += load.waiting;
    const wait = `${load.waiting} waiting`;
    shown.push(`${name(r)} ${load.atOnce === null ? `${load.used} active` : `${load.used}/${load.atOnce}`}, ${wait}`);
    spoken.push(`${name(r)} ${load.atOnce === null ? load.used : `${load.used} of ${load.atOnce}`} active, ${wait}`);
  }
  return { waiting, title: shown.join("\n"), said: spoken.join("; ") };
}

/** The bar's fill, from 0 to 1: none for a role with no limit. */
export const fill = (load: RoleLoad): number | null => (load.atOnce === null ? null : Math.min(1, load.used / load.atOnce));

/**
 * The limit a step up sets on a role with none yet: one more than runs now, so a step never cuts a busy role short.
 * No limit is the field's floor (− at 1 steps to it): nothing steps down from it, so it never loops back to a limit.
 */
export const stepUpFromNoLimit = (used: number): number => Math.max(0, used) + 1;

/**
 * Whether a key steps a role's limit up from no limit: ArrowUp and PageUp. Down keys (ArrowDown, PageDown, Home) stay
 * at the floor, as − does; End (the field's maximum is no limit a person means) and any other key step nowhere.
 */
export const keyStepsUp = (key: string | undefined): boolean => key === "ArrowUp" || key === "PageUp";
