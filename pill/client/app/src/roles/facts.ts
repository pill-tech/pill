// What a role is set to, in the words its page says them in. No page here, so the unit tests read it.

import type { Row } from "@pill/sync";

const str = (v: unknown): string => (typeof v === "string" ? v : "");

/** How much a role's harness asks before it acts, least first, as Settings names each (Settings, General, Approvals). */
export const APPROVALS: ReadonlyArray<readonly [value: string, name: string]> = [
  ["nothing", "Accept everything"],
  ["escalated", "Ask when escalated"],
  ["commands", "Ask before commands"],
  ["everything", "Ask before everything"],
];

const approvalName = (v: string): string => APPROVALS.find(([value]) => value === v)?.[1] ?? "";

/** What a role with no approval level of its own asks: the workspace's level, by name. */
export const inheritedApprovals = (workspace: Row | null | undefined): string => approvalName(str(workspace?.asks_first) || "nothing");

/** The `role.update` that sets how much a role's harness asks, or clears it back to the workspace's. */
export const approvalArgs = (role: string, v: string): Record<string, unknown> => (v ? { role, asks_first: v } : { role, clear: ["asks_first"] });

/** Tokens as the hub says them: `150k`, or the whole number where it is no round thousand. */
const tokens = (n: number): string => (n % 1000 ? String(n) : `${n / 1000}k`);

/** The source a role runs its model on (`Role::source`), by name. */
const sourceName = (v: string): string => (v === "account" ? "Account" : v === "pill_router" ? "pill-router" : v.replace(/^api:/, ""));

/** How long its prompt cache is kept (`Role::prompt_cache_ttl`). An hour's costs more to write, so it is never left unsaid. */
const CACHED: Readonly<Record<string, string>> = { "5m": "5 minutes", "1h": "1 hour" };

/** The settings that belong to a role's model, by field: another model picked for a copy leaves them behind. */
const OF_MODEL: ReadonlySet<string> = new Set(["source", "context_window", "prompt_cache_ttl"]);

/** A setting said as a fact: its name, and what it is set to. */
export type Fact = readonly [label: string, value: string];
/** A role's facts by the group of its page each stands in, after that group's own rows. */
export interface Facts {
  engine: Fact[];
  execution: Fact[];
  access: Fact[];
}

/** The settings with a control where the hub offers it (`token_efficiency_settings_ui`): under Advanced, in RolePage.tsx and AddRole.tsx. */
export type Tuned = "prompt_cache_ttl" | "auto_rotate_over";
/** Both of them: what the Add sheet sets itself, never what a copy takes along unasked. */
export const TUNED: readonly Tuned[] = ["prompt_cache_ttl", "auto_rotate_over"];

/**
 * The model's own settings a role is set to, in words. `sourced`: its model picker picks the source, so no fact says it
 * too. `drawn`: the settings with a control beside the facts, which says them.
 */
function modelFacts(role: Row, sourced = false, drawn: readonly Tuned[] = []): Fact[] {
  const out: Fact[] = [];
  if (str(role.source) && !sourced) out.push(["Source", sourceName(str(role.source))]);
  const window = str(role.context_window);
  if (window && window !== "default") out.push(["Context window", `${window} tokens`]);
  const cache = str(role.prompt_cache_ttl);
  if (cache && !drawn.includes("prompt_cache_ttl")) out.push(["Prompt cache lifetime", CACHED[cache] ?? cache]);
  return out;
}

const only = (list: unknown, one: string, many: string) => (Array.isArray(list) && list.length ? `${list.length} ${list.length === 1 ? one : many}` : "");

/**
 * What a role is set to that its page has no control for, as the hub names each (`asks/proposalFacts.ts`): said, so
 * nothing that changes how it runs is hidden. A role left at the usual says none. Engine: what its model runs on, and
 * how its context is kept; Execution: which tasks it takes, and when one gone quiet is stuck; Access: what it may use
 * and decide. `sourced`: the source is the model picker's to say (several are offered: `settings/sourcesOn.ts`).
 * `drawn`: the settings drawn as controls beside them, so never said twice.
 */
export function factsOf(role: Row, sourced = false, drawn: readonly Tuned[] = []): Facts {
  const engine = modelFacts(role, sourced, drawn);
  if (role.compact === "ask" || role.compact === "never") engine.push(["Context compaction", role.compact === "ask" ? "Asks first" : "Never"]);
  if (typeof role.auto_compact_cold_over === "number") engine.push(["Compact when idle over", `${tokens(role.auto_compact_cold_over)} tokens`]);
  if (typeof role.auto_rotate_over === "number" && !drawn.includes("auto_rotate_over")) engine.push(["Fresh session when idle over", `${tokens(role.auto_rotate_over)} tokens`]);
  const execution: Fact[] = [];
  if (typeof role.stuck_if_silent === "number") execution.push(["Quiet timeout", `${role.stuck_if_silent} min`]);
  const picks = (role.picks_up ?? {}) as Row;
  const from = only(picks.outcomes, "outcome", "outcomes");
  if (from) execution.push(["Takes tasks from", from]);
  const closes = Array.isArray(picks.closes_on) ? picks.closes_on.filter((k): k is string => typeof k === "string" && !!k) : [];
  if (closes.length) execution.push(["Takes tasks closing on", closes.join(", ")]);
  const access: Fact[] = [];
  if (role.drafts_outward === true) access.push(["Drafts outward messages", "On"]);
  const gates = Array.isArray(role.may_decide) ? role.may_decide.filter((g) => typeof g === "string" && g) : [];
  if (gates.length) access.push(["Can approve", gates.map((g) => String(g).replace(/_/g, " ")).join(", ")]);
  const may = (role.may_use ?? {}) as Row;
  const use = [only(may.connections, "integration", "integrations"), only(may.places, "place", "places")].filter(Boolean).join(", ");
  if (use) access.push(["Limited to", use]);
  return { engine, execution, access };
}

/** The fields of a role a copy of it takes as they are: all it is set to, but its name and what is its alone. */
const COPIED = ["source", "picks_up", "may_use", "drafts_outward", "compact", "context_window", "auto_compact_cold_over", "auto_rotate_over", "prompt_cache_ttl", "stuck_if_silent"] as const;

/**
 * What the Add sheet says a copy takes along that it has no row to change (`carried`, in words): `factsOf`' own, but
 * what it may approve, and under another model (`sameModel`) what was the role's model's alone. `drawn`: as `carried`'s.
 */
export function alsoCopied(role: Row, sameModel = true, sourced = false, drawn: readonly Tuned[] = []): Facts {
  const { engine, execution, access } = factsOf(role, sourced, drawn);
  const left = new Set(sameModel ? [] : modelFacts(role).map(([label]) => label));
  return { engine: engine.filter(([k]) => !left.has(k)), execution, access: access.filter(([k]) => k !== "Can approve") };
}

/**
 * What a copy of `role` carries besides what the Add sheet shows: the settings the sheet has no row for. Left at the
 * usual, a setting is left out. `sameModel`: the copy keeps the role's own model. Never its approvals, neither the ones
 * it may give (`may_decide`: a project hands each of those to one role) nor the level of its own it asks at
 * (`asks_first`): those are set on the copy's page, and the sheet says the copy starts at the workspace's. `drawn`: the
 * settings the sheet has a control for, which alone says what the copy is given.
 */
export function carried(role: Row | null | undefined, sameModel = true, drawn: readonly Tuned[] = []): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  if (!role) return out;
  for (const k of COPIED) {
    if ((OF_MODEL.has(k) && !sameModel) || drawn.some((d) => d === k)) continue;
    const v = role[k];
    if (v === null || v === undefined || v === false || v === "" || v === "auto" || v === "default") continue;
    if (typeof v === "object" && Object.values(v as Row).every((x) => Array.isArray(x) && !x.length)) continue;
    out[k] = v;
  }
  return out;
}

/** A copy's name: `Reviewer copy`, then `Reviewer copy 2`, never one the project's roles have, whatever its case. */
export function copyName(name: string, taken: readonly string[]): string {
  const has = new Set(taken.map((n) => n.toLowerCase()));
  const first = `${name} copy`;
  for (let i = 1; ; i++) {
    const next = i === 1 ? first : `${first} ${i}`;
    if (!has.has(next.toLowerCase())) return next;
  }
}

/** What keeps a role from being removed, as the hub refused it (`role_remove_checked`): the first thing it found. */
export type Held = { kind: "threads"; n: number } | { kind: "tasks"; n: number } | { kind: "approval"; gate: string };

/** The hub's refusal read into what holds the role; null for one that says something else, shown in its own words. */
export function heldBy(reason: string): Held | null {
  const threads = /^(\d+) threads? (?:is|are) in this role/.exec(reason);
  if (threads) return { kind: "threads", n: Number(threads[1]) };
  const tasks = /^(\d+) items? (?:is|are) held for this role/.exec(reason);
  if (tasks) return { kind: "tasks", n: Number(tasks[1]) };
  const gate = / hands `([^`]+)` to this role/.exec(reason);
  return gate ? { kind: "approval", gate: gate[1]!.replace(/_/g, " ") } : null;
}
