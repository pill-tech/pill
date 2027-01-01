// PillBench's world (HiveBench and WayBench share it): one isolated,
// throwaway pill-hub with its bundled pill-node and its gateway, in a fresh
// folder under /tmp, with PILL_HUB_TOOL_SURFACE=tiered (or `full`), its one
// harness reaching its model through the telemetry proxy (and so
// pill-router, or the provider itself on the person's own key, `byo`). The
// wiring is live-tool-surface.mjs's, command for command:
//
//   secret        the router's data plane takes no key: a placeholder secret
//   harness.add   claude-code first (a project's roles default to it), then the run's
//   model.add     the bare catalog name (`gpt-6-luna`), as a production hub has it
//   account.add   at the proxy's address (Anthropic: the root; OpenAI: /v1)
//   harness.set_auth  mode "api", provider = that account, never a sign-in
//   role.update   every role of each project on that harness and model
//
// Antigravity is the exception: its turns run on Google grants the hub
// leases from pill-router's grant broker (PILL_HUB_ANTIGRAVITY_GRANT_BROKER_URL;
// a protected router's key, from PILL_BENCH_BROKER_KEY, kept in the hub's
// secret store; `harness.set_auth` mode `account` on the leased row), so
// its requests never pass the proxy; a router without a broker is refused
// before the hub starts. Its model is never added by the world: the hub,
// told of the broker, registers Antigravity's Gemini models itself under
// their bare names (`gemini-4-neon`, served by the leased account), so the
// world only waits for that row to be `up` with an account (fresh or
// restored) before any thread starts. A `model.add` of another name would
// make a second model with no account, `off`, on which every thread waits
// in the queue forever. Its
// usage is read from the hub's own usage record (`get usage`, which counts a
// harness's own-account runs) instead:
// `world.usageNow()`, diffed around a trial (`telemetry: "grant"`). HiveBench
// grades from the proxy's records, so it takes the metered harnesses alone
// (`parseMeteredHarness`); Antigravity is WayBench's.
//
// BYO key (`byo: true`): the hub holds only a placeholder credential, and the
// proxy, in this process, swaps in the person's key from the environment
// (PILL_BENCH_API_KEY, else the plan's provider key) on the way out. The key
// never reaches the hub, the node or a harness (scrubEnv drops every
// provider variable from their environment), nor any record or report; a
// request that skipped the proxy would carry the placeholder and be refused.
//
// $HOME is never changed: the node gives each harness its own home under its
// own folder, and an isolation guard proves nothing in the real ~/.claude*,
// ~/.codex, ~/.pi (and the rest) was written by the run.
//
// Each world sets up a sandbox provider of its own (kit/sandbox.mjs), which
// the seed gives its read-only Contact to run in: a contact that is not
// trusted never runs directly on a machine.
//
// Golden snapshots: `world.saveSnapshot(dir)` stops a world that has been
// started (and seeded) and keeps a copy of its hub's data; `createWorld({
// snapshot: dir })` starts a new world on a copy of it, re-pointing its
// account at the new world's own proxy instead of repeating the harness and
// account setup. `createWorldPool` runs independent scenarios concurrently,
// each in a fresh world restored from one golden snapshot.

import { copyFileSync, cpSync, existsSync, lstatSync, mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { basename, dirname, join, relative, sep } from "node:path";
import { spawnSync } from "node:child_process";
import { createIsolationGuard } from "../../e2e/lib/isolation.mjs";
import { ISOLATED_MAC_ENV, eventsSince, kindOf, madeId, readTranscript, startHub, textOfKind, waitNodeOnline } from "../../e2e/lib/hub.mjs";
import { scrubEnv } from "../../e2e/lib/sandbox.mjs";
import { onAbort, sleep } from "../../e2e/lib/proc.mjs";
import { createTelemetryProxy } from "./telemetry-proxy.mjs";
import { prepareSandbox } from "./sandbox.mjs";
import { gapLostSandbox, repinLocalVm } from "./seed.mjs";

/** The router: `--router`, else PILL_HIVE_BENCH_ROUTER, else a pill-router on this machine. */
export const DEFAULT_ROUTER = process.env.PILL_HIVE_BENCH_ROUTER || "http://127.0.0.1:8317";
export const DEFAULT_HARNESS = "codex=gpt-6-luna";

/** The tool surfaces a world's hub may list its threads (`PILL_HUB_TOOL_SURFACE`). */
export const SURFACES = ["tiered", "full"];

/**
 * Each harness as the hub names it, the wire its account speaks, and the
 * address it is given. `auth` is how it reaches its model: `api` (an account
 * at the telemetry proxy) or `broker` (grants leased from pill-router's
 * Antigravity broker). `keyEnv` and `byoUpstream` are its provider key and
 * address for a BYO-key run; `keyHeader` the header that key goes in.
 */
export const PLANS = {
  "claude-code": { display: "Claude Code", format: "anthropic", wire: "anthropic", auth: "api", keyEnv: "ANTHROPIC_API_KEY", keyHeader: "x-api-key", byoUpstream: "https://api.anthropic.com", address: (base) => base },
  codex: { display: "Codex", format: "openai", wire: "openai_responses", auth: "api", keyEnv: "OPENAI_API_KEY", keyHeader: "authorization", byoUpstream: "https://api.openai.com", address: (base) => `${base}/v1` },
  pi: { display: "Pi", format: "openai", wire: "openai_chat", auth: "api", keyEnv: "OPENAI_API_KEY", keyHeader: "authorization", byoUpstream: "https://api.openai.com", address: (base) => `${base}/v1` },
  antigravity: { display: "Antigravity", format: "google", wire: "gemini", auth: "broker", keyEnv: null, keyHeader: null, byoUpstream: null, address: () => null },
};

/** The harnesses whose every model request the telemetry proxy meters (HiveBench's own set). */
export const METERED_HARNESSES = Object.keys(PLANS).filter((id) => PLANS[id].auth === "api");

/** The credential the hub holds on a BYO-key run: the proxy swaps the real key in for it, and for nothing else. */
export const BYO_PLACEHOLDER = "pill-bench-byo-placeholder";

/** The env var a BYO-key run reads first, whatever the harness. */
export const BYO_KEY_ENV = "PILL_BENCH_API_KEY";
/** The env var that overrides a BYO-key run's provider address (an OpenAI- or Anthropic-compatible endpoint). */
export const BYO_UPSTREAM_ENV = "PILL_BENCH_UPSTREAM";

/**
 * A BYO-key run's upstream and the headers the proxy sets on the way out:
 * the key in the plan's header, the other provider's header dropped (null).
 * Throws, naming the variables, when no key is set. Never logs the key.
 */
export function byoAuth(plan, env = process.env) {
  if (plan.auth !== "api" || !plan.keyHeader) throw new Error(`${plan.display ?? plan.id} runs on pill-router's grant broker: a BYO API key is not available for it (pass --router)`);
  const key = String(env[BYO_KEY_ENV] || (plan.keyEnv && env[plan.keyEnv]) || "").trim();
  if (!key) throw new Error(`a BYO-key run needs ${BYO_KEY_ENV}${plan.keyEnv ? ` or ${plan.keyEnv}` : ""} set`);
  const upstream = String(env[BYO_UPSTREAM_ENV] || plan.byoUpstream).replace(/\/$/, "");
  const inject = plan.keyHeader === "x-api-key" ? { "x-api-key": key, authorization: null } : { authorization: `Bearer ${key}`, "x-api-key": null };
  return { upstream, inject, placeholder: BYO_PLACEHOLDER, secrets: [key] };
}

/**
 * Whether a pill-router's `/v1/capabilities` answer offers the Antigravity
 * grant broker; throws a clear refusal when it does not.
 */
export function brokerPreflight(capabilities, router = "pill-router") {
  if (!capabilities || typeof capabilities !== "object") throw new Error(`${router} gave no readable /v1/capabilities: Antigravity needs a pill-router with its grant broker (antigravity_broker)`);
  if (capabilities.grant_brokers?.antigravity?.available !== true) throw new Error(`${router} offers no Antigravity grant broker (antigravity_broker): Antigravity cannot run on it; pick another harness or a router with the broker`);
  return true;
}

/** The env var holding a protected pill-router's key for the Antigravity grant broker. */
export const BROKER_KEY_ENV = "PILL_BENCH_BROKER_KEY";
/** The hub secret the grant broker reads its key from when its env var is unset (`hub/src/grant_broker.rs` `KEY_SECRET`). */
export const BROKER_KEY_SECRET = "antigravity-grant-broker-key";

/**
 * The variables a world's hub is started with: its tool surface and demo
 * seats, and for a broker plan (Antigravity) the router's grant broker's
 * address. Never a key: the hub hands its own environment to the node it
 * starts, and the node to every harness turn, so a key here would be in
 * reach of the agent under test (`env` in a shell turn). A protected
 * router's key goes to the hub's secret store instead (`brokerKeyOf`).
 * Never the Mac's launchd coalition pool or privacy probes either
 * (`ISOLATED_MAC_ENV`): many worlds at once wedge `sandboxd` (startHub sets
 * them too; named here so a world says so even when called on its own).
 */
export function hubEnvFor(harness, { surface = "tiered", router = DEFAULT_ROUTER } = {}) {
  const out = { ...ISOLATED_MAC_ENV, PILL_HUB_TOOL_SURFACE: surface, PILL_HUB_DEMO_SEATS: "1" };
  if (harness.auth === "broker") out.PILL_HUB_ANTIGRAVITY_GRANT_BROKER_URL = router;
  return out;
}

/** A protected router's broker key from the bench's environment (PILL_BENCH_BROKER_KEY), or null. */
export function brokerKeyOf(env = process.env) {
  const key = String(env[BROKER_KEY_ENV] ?? "").trim();
  return key || null;
}

/** Commands a world runs only for a restored snapshot (checked against the command table in the kit's tests). */
export const SNAPSHOT_COMMANDS = ["account.update"];

/**
 * One harness's usage from the hub's usage view (`get usage`, `group_by:
 * "harness"`: `USAGE_READ`): its `breakdown.harness` row (`[dim, events, input,
 * output, cacheRead, cacheWrite, usd, unpriced]`, `hub/src/usage/read.rs`),
 * named by `dims.harnesses`, whose entries are `[id, name]` pairs (an
 * `{id, name}` object is read too), in the proxy's normalized shape. Null
 * when the view names no such harness.
 */
export function usageFromDashboard(view, harnessId) {
  const v = view?.view ?? view;
  const dims = (v?.dims?.harnesses ?? []).map((d) => (Array.isArray(d) ? { id: d[0], name: d[1] } : { id: d?.id, name: d?.name }));
  const want = String(harnessId).toLowerCase();
  const dim = dims.find((d) => String(d.name ?? "").toLowerCase() === want);
  if (!dim) return null;
  const row = (v?.breakdown?.harness ?? []).find((r) => Array.isArray(r) && r[0] === dim.id);
  if (!row) return null;
  const [, events, input, output, cacheRead, cacheWrite] = row.map((x) => Number(x) || 0);
  return { events, input_tokens: input, cached_input_tokens: cacheRead, cache_creation_input_tokens: cacheWrite, output_tokens: output, total_tokens: input + cacheRead + cacheWrite + output };
}

/**
 * How a world reads its harness usage: `pill-hub get usage` with these
 * arguments (the socket's `"usage"` verb, `hub/src/socket.rs` `usage_verb`),
 * all time, by harness. It answers the dashboard view itself.
 */
export const USAGE_READ = Object.freeze({ op: "usage", args: Object.freeze({ range: "all", group_by: "harness" }) });

/** `after - before`, component by component (a usage the hub had not counted yet counts as none); null when `after` is. */
export function usageDelta(before, after) {
  if (!after) return null;
  const keys = ["input_tokens", "cached_input_tokens", "cache_creation_input_tokens", "output_tokens", "total_tokens"];
  return Object.fromEntries(keys.map((k) => [k, Math.max(0, (after[k] ?? 0) - (before?.[k] ?? 0))]));
}

/**
 * A project role for `createThread`: a raw `rol_…` id as given, a symbolic
 * name (`workhorse`, `hive`) by the project's own roles, none for none.
 * A name the project has no role for throws, naming the ones it has.
 */
export function resolveRoleId(projectRoles, project, role) {
  if (role == null || role === "") return null;
  if (typeof role !== "string") throw new Error(`createThread: a role is a name or a rol_ id, not ${JSON.stringify(role)}`);
  if (role.startsWith("rol_")) return role;
  const byRole = projectRoles?.get(project);
  const id = byRole?.[role];
  if (!id) throw new Error(`createThread: no '${role}' role known for project ${project} (known: ${Object.keys(byRole ?? {}).join(", ") || "none"})`);
  return id;
}

/** The commands the world runs, checked against the hub's own registry (`get commands`) before anything starts. */
export const REQUIRED_COMMANDS = [
  "harness.add",
  "model.add",
  "account.add",
  "harness.set_auth",
  "project.create",
  "project.set_memory",
  "role.update",
  "thread.create",
  "thread.send",
  "discussion.create",
  "decision.record",
  "wiki.write",
  "item.file",
  "ask.answer",
];
/** Commands only some scenarios use: a missing one is a setup gap for them, not a refusal to start. */
export const OPTIONAL_COMMANDS = ["compartment.create", "project.set_compartment", "contact.add", "routine.create", "routine.run_now", "rule.add", "reach.set", "place.add", "place.remove", "thread.interrupt", "thread.archive", "thread.register", "wiki.flag_stale", "ask.withdraw"];

/** `codex=gpt-6-luna` (or `antigravity=gemini-4-neon`) → the harness plan, or a clear refusal. */
export function parseHarness(spec = DEFAULT_HARNESS, { only = Object.keys(PLANS) } = {}) {
  const pairs = String(spec).split(",").map((s) => s.trim()).filter(Boolean);
  if (pairs.length !== 1) throw new Error(`--harness takes one id=model (HiveBench compares runs, not harnesses): ${spec}`);
  const [id, model] = pairs[0].split("=").map((s) => s?.trim());
  if (!PLANS[id] || !only.includes(id) || !model) {
    const why = PLANS[id] && !only.includes(id) ? ` (${PLANS[id].display} runs on pill-router's grant broker, outside the telemetry proxy: WayBench only)` : "";
    throw new Error(`--harness wants id=model with id one of ${only.join(", ")}: ${spec}${why}`);
  }
  // The hub hands a harness its model record's name, and the harness looks its settings up by it: always the bare
  // catalog name, as in production (a world has one harness, so no display prefix is needed to tell rows apart).
  return { id, model, modelName: model, ...PLANS[id] };
}

/** The first of `values` that is a string with more than blanks in it, trimmed; else null. */
const firstNamed = (...values) => values.map((v) => (typeof v === "string" ? v.trim() : "")).find(Boolean) ?? null;

/** A report's `record_model` stamp (on the report or its `meta`), or null: a blank one is no stamp. */
export const recordModelStamp = (report) => firstNamed(report?.record_model, report?.meta?.record_model);

/**
 * The model record name a report's run used: its `record_model` stamp
 * (`recordModelStamp`), else what a report from before the stamp ran
 * under, from its harness and model (`harness: "codex=gpt-6-luna"`, or
 * `harness: "codex"` with `model`): an API plan's was `<Display> <model>`,
 * which the harness did not find in its catalog, a broker plan's the bare
 * model. Null when the report does not say (a static run, a fixture).
 */
export function effectiveRecordModel(report) {
  const stamped = recordModelStamp(report);
  if (stamped) return stamped;
  const [id, named] = (firstNamed(report?.harness, report?.meta?.harness) ?? "").split("=").map((s) => s.trim());
  const model = firstNamed(named, report?.model, report?.meta?.model);
  const plan = Object.hasOwn(PLANS, id) ? PLANS[id] : null;
  if (!plan || !model) return null;
  return plan.auth === "broker" ? model : `${plan.display} ${model}`;
}

/** How long a broker world waits for the hub's broker-registered model to be up with an account, and how often it looks. */
export const BROKER_MODEL_WAIT = Object.freeze({ ms: 30_000, every: 500 });

const modelUp = (m) => m?.state === "up" || m?.state?.state === "up";

/** The broker-registered model row named `name`, up and served by an account, among `rows`; else null. */
export function brokerModelReady(rows, name) {
  return (rows ?? []).find((m) => m?.name === name && modelUp(m) && Array.isArray(m.accounts) && m.accounts.length > 0) ?? null;
}

/**
 * Waits for the hub to have registered the broker's model `name`, up and
 * with its leased account; throws naming it and the `gemini-*` models that
 * are up otherwise. `Hub::start` awaits `announce_antigravity_broker` before
 * it binds its socket, so the row is normally there at the first read: this
 * is a cheap readiness guard (the row up, its account leased), not a wait
 * on a background announce.
 */
export async function waitBrokerModel(hub, name, { ms = BROKER_MODEL_WAIT.ms, every = BROKER_MODEL_WAIT.every } = {}) {
  let rows = [];
  const ready = await until(`the broker's model ${name}`, ms, async () => brokerModelReady((rows = (await hub.rows("model")) ?? []), name), every).catch(() => null);
  if (ready) return ready;
  const up = rows.filter((m) => String(m?.name ?? "").startsWith("gemini-") && modelUp(m)).map((m) => m.name);
  throw new Error(`the grant broker's model ${name} is not up with an account within ${ms} ms (broker models up: ${up.join(", ") || "none"})`);
}

/** HiveBench's `parseHarness`: the harnesses whose every request the proxy meters, nothing else. */
export const parseMeteredHarness = (spec = DEFAULT_HARNESS) => parseHarness(spec, { only: METERED_HARNESSES });

/** The ask a command raised (`{kind: "raised", ask}`), or null. */
export function raisedAsk(out) {
  const o = out?.result?.output ?? out?.output ?? null;
  return o?.kind === "raised" && o.ask ? o.ask : null;
}

/** How `item.file` filed an item (`{kind: "filed", how}`): new, merged, queued or yielded; null when it does not say. */
export function filedAs(out) {
  const o = out?.result?.output ?? out?.output ?? null;
  return o?.kind === "filed" && typeof o.how === "string" ? o.how : null;
}

/**
 * An item filed and claimed for `thread` in one step, as the member does:
 * work the thread holds, that a decision or rule may name by its id. Answers
 * the item's id, or null (a setup gap) when the hub refuses it or files it
 * into another.
 * @param {{ tryCmd: Function, gap: Function }} world
 */
export async function holdItem(world, { project, title, thread, lease = 3_600_000 }) {
  const made = await world.tryCmd("item.file", { project, title, auto_dispatch: false, claim: { thread, lease } }, `the item '${title}' held by its thread`);
  if (!made?.ok) return null;
  const how = filedAs(made);
  const item = madeId(made) ?? made?.result?.output?.item ?? null;
  if (item && (!how || how === "new")) return item;
  world.gap(`the item '${title}' was filed as ${how ?? "nothing"}: its thread holds no item of its own`, "item.file");
  return null;
}

/** Whether a project row's memory is on (a row that does not say is on, as the record reads it). */
export const memoryOn = (row) => row?.settings?.memory?.on !== false;

/** The first boolean under `key` anywhere in a value (a read's answer nests its row). */
export function findFlag(v, key, depth = 0) {
  if (!v || typeof v !== "object" || depth > 6) return undefined;
  if (typeof v[key] === "boolean") return v[key];
  for (const x of Object.values(v)) {
    const f = findFlag(x, key, depth + 1);
    if (f !== undefined) return f;
  }
  return undefined;
}

/**
 * Turns a project's memory on or off as the member does. The hub raises a
 * change ask (`record/src/reduce/memory.rs`) and switches nothing before its
 * yes, so each open part is answered `{kind: "yes"}`, and the project row is
 * read back. Throws unless the project ends with its memory as asked.
 * @param {{ cmd: Function, rows: Function }} hub
 */
export async function setProjectMemory(hub, project, on, { waitMs = 30_000, every = 500 } = {}) {
  const out = await hub.cmd("project.set_memory", { project, on });
  if (!out?.ok) throw new Error(`project.set_memory: ${JSON.stringify(out).slice(0, 400)}`);
  const ask = raisedAsk(out);
  for (const part of ask?.parts ?? []) {
    if (part.answer) continue;
    const yes = await hub.cmd("ask.answer", { ask: ask.id, part: part.id, value: { kind: "yes" } });
    if (!yes?.ok) throw new Error(`ask.answer ${ask.id}: ${JSON.stringify(yes).slice(0, 400)}`);
  }
  const row = await until(`memory ${on ? "on" : "off"} for ${project}`, waitMs, async () => (await hub.rows("project")).find((p) => p.id === project && memoryOn(p) === on) ?? null, every).catch(() => null);
  if (!row) throw new Error(`project ${project}: memory is not ${on ? "on" : "off"} after its ask was answered`);
  return row;
}

/** How long `quiesceSetupThread` waits for a stopped setup turn to be over, and how often it looks. */
export const SETUP_QUIESCE = Object.freeze({ ms: 30_000, every: 250 });

/** Whether a thread's turn is over at the hub: no open turn and no token still good (`get thread`'s `hub` and `token_good`). */
const turnOver = (result) => !!result && result.hub?.turn_open !== true && result.token_good !== true;

/**
 * Settles the "Project setup" discussion a new project opens
 * (`record/src/reduce/project.rs` `create_with_init`, `open_setup`): the hub
 * wakes the project's Hive in it at once, and its turn raises asks of its
 * own, so a world left with it going grades (or snapshots) work no scenario
 * asked for. Its turn is stopped (`thread.interrupt`; one refused, or none
 * running, is no matter), the discussion archived (`thread.archive`, which
 * ends a turn still open and withdraws what it asked; an archived thread
 * takes no turn, so a world restored from a snapshot never wakes it), the
 * turn waited out, and any ask it raised that archiving leaves open (a
 * proposed outcome or routine, `ask.rs` `thread_archive_withdraws_ask`)
 * withdrawn.
 *
 * `setupThread`: its id, where the caller has it; else the project row's
 * `setup_thread`. Answers `{ thread, quiet }`: `thread` null for a hub that
 * opens none (`quiet` then true), or where the project's row could not be
 * read (`quiet` false: `hub.rows` answers no rows when the hub does not
 * answer, so a project not among them is a failed read, never a hub with no
 * setup discussion). A step that did not happen is said through `gap`.
 * @param {{ cmd: Function, rows: Function, get: Function }} hub
 */
export async function quiesceSetupThread(hub, project, { setupThread = null, gap = () => {}, ms = SETUP_QUIESCE.ms, every = SETUP_QUIESCE.every } = {}) {
  let failed = null;
  const rows = async (kind) => {
    failed = null;
    try {
      return (await hub.rows(kind)) ?? [];
    } catch (err) {
      failed = String(err?.message ?? err);
      return [];
    }
  };
  let thread = setupThread;
  if (!thread) {
    const row = (await rows("project")).find((p) => p?.id === project);
    if (!row) {
      gap(`the project's row could not be read, so its setup discussion may still be running: ${project}`, "(setup)", failed);
      return { thread: null, quiet: false };
    }
    thread = row.setup_thread ?? null;
  }
  if (!thread) return { thread: null, quiet: true };
  await Promise.resolve(hub.cmd("thread.interrupt", { thread })).catch(() => null);
  const archived = await hub.cmd("thread.archive", { thread });
  if (!archived?.ok) {
    gap(`the project's setup discussion ${thread} was not archived: it may wake during a scenario`, "thread.archive", archived?.error ?? archived);
    return { thread, quiet: false };
  }
  const over = await until(`${thread}'s setup turn is over`, ms, async () => {
    const t = await hub.get("thread", { thread });
    return !!t?.ok && turnOver(t.result);
  }, every).catch(() => false);
  if (!over) gap(`the project's setup discussion ${thread} was archived but its turn was still open after ${ms} ms`, "thread.archive");
  let quiet = !!over;
  const asks = await rows("ask");
  if (failed) {
    quiet = false;
    gap(`the asks could not be read, so one the project's setup discussion raised may still be open: ${thread}`, "(setup)", failed);
  }
  for (const ask of asks.filter((a) => a?.thread === thread && a.state === "open")) {
    const out = await hub.cmd("ask.withdraw", { ask: ask.id });
    if (out?.ok) continue;
    quiet = false;
    gap(`an ask the project's setup discussion raised stayed open: ${ask.id}`, "ask.withdraw", out?.error ?? out);
  }
  return { thread, quiet };
}

/**
 * A new project on `harness`'s model, every role of it the same: what
 * `world.createProject` makes. By default its setup discussion is settled
 * first of all (`quiesceSetupThread`), before its opening turn gets
 * anywhere; `quiesceSetup: false` leaves it live, for a caller that wants
 * the project's own setup. Answers `{ project, roles, setup_thread }`
 * (`roles` its ids by project role, `setup_thread` null when the hub opens
 * none).
 */
export async function createProjectOn(hub, harness, { name, quiesceSetup = true, gap = () => {}, quiesce = {} } = {}) {
  const rm = { model: harness.modelName, harness: harness.id };
  const made = await hub.cmd("project.create", { name, hive: rm, workhorse: rm });
  const project = madeId(made);
  if (!project) throw new Error(`project.create: ${JSON.stringify(made).slice(0, 400)}`);
  // The command answers the project's row reference alone; the row names its setup discussion (a tool's answer names it too).
  const setupThread = made?.result?.output?.setup_thread ?? null;
  const setup = quiesceSetup
    ? (await quiesceSetupThread(hub, project, { ...quiesce, setupThread, gap })).thread
    : (setupThread ?? ((await Promise.resolve(hub.rows("project")).catch(() => null)) ?? []).find((p) => p?.id === project)?.setup_thread ?? null);
  const roles = (await hub.rows("role")).filter((r) => r.scope?.project === project);
  for (const role of roles) must(await hub.cmd("role.update", { role: role.id, harness: harness.id, model: harness.modelName }), "role.update");
  return { project, roles: rolesByProject(roles).get(project) ?? {}, setup_thread: setup };
}

const must = (out, what) => {
  if (!out?.ok) throw new Error(`${what}: ${JSON.stringify(out).slice(0, 600)}`);
  return out.result;
};
const RUNNING = /"(state|status|turn)":"(running|starting|queued|waiting_for_room)"/;

/** Whether a thread's turn is still going, whatever the row says: the hub's
 *  open turn, a token still good for model requests, or a message queued but
 *  not yet taken by its node (after `thread.send` or a first message) counts
 *  even when the row's state has already moved on, as after an ask raised
 *  mid-turn. `result.row` is the `AnyRow` wire shape: `{ kind, row }`. */
export function isThreadRunning(result) {
  if (!result || typeof result !== "object") return false;
  return (
    result.hub?.turn_open === true ||
    result.token_good === true ||
    (Array.isArray(result.row?.row?.queued) && result.row.row.queued.length > 0) ||
    RUNNING.test(JSON.stringify(result))
  );
}

/** Waits until `check()` gives something, or `ms` passes (then throws). */
export async function until(what, ms, check, every = 2000) {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    const v = await check();
    if (v) return v;
    await sleep(every);
  }
  throw new Error(`${what}: not within ${ms} ms`);
}

/**
 * The home a world's hub and node (and every program they start) see: a
 * folder of the world's own, and its XDG folders under it. The node gives
 * each harness a home of its own already, but some of what it runs uses
 * the process's HOME as it is: a harness update check runs `claude doctor`,
 * which writes ~/.claude.json. In a world that is the world's, never the
 * person's. Harness programs are still found: PATH is made from the real
 * home's tool folders before this (`harnessPath`).
 */
export function worldHomeEnv(root) {
  const home = join(root, "home");
  // The same set as pill/e2e/lib/sandbox.mjs's: PILL_NODE_REAL_HOME is the home the node takes for the person's.
  return { HOME: home, PILL_NODE_REAL_HOME: home, XDG_CONFIG_HOME: join(home, ".config"), XDG_CACHE_HOME: join(home, ".cache"), XDG_DATA_HOME: join(home, ".local", "share"), XDG_STATE_HOME: join(home, ".local", "state") };
}

/** Each project's roles by their project role (`hive`, `workhorse`, else their name), from the record's role rows. */
export function rolesByProject(roles = []) {
  const out = new Map();
  for (const r of roles) {
    const project = r?.scope?.project;
    if (!project || !r.id) continue;
    out.set(project, { ...(out.get(project) ?? {}), [r.project_role ?? r.name]: r.id });
  }
  return out;
}

/** Hub data files that belong to one running hub, never to a snapshot: its sockets, addresses, pid and lock files. */
const RUNTIME_FILE = /\.(sock|addr|pid|lock)$/;

/**
 * Copies a stopped hub's data folder (`from`) to `to`, leaving out what
 * belongs to the hub that ran on it (sockets, address, pid and lock files),
 * so a hub started on `to` comes up as a fresh process on the same record.
 * Answers `to`.
 */
/**
 * The top-level folders of a hub's data a snapshot never carries, as the
 * hub's own export skips them (`hub/src/mobility.rs` `SKIPPED_DIRS`): the
 * bundled node's identity, key and harness homes, run state, releases,
 * backups and upgrades, and what it keeps to seed cloud sandboxes with their
 * repositories (`seeding`, its clone working folder, and `seeding-cache`,
 * its packed clones), and the apps an older hub downloaded for a removed
 * studio (`craft`). `homes` is skipped at any depth too.
 */
export const SNAPSHOT_SKIPPED_DIRS = ["local-node", "run", "homes", "releases", "backups", "upgrade", "seeding", "seeding-cache", "craft"];

/**
 * Copies a stopped hub's data folder (`from`) to `to`, leaving out what
 * belongs to the hub and node that ran on it: the folders the hub's own
 * export skips (`SNAPSHOT_SKIPPED_DIRS`), sockets, FIFOs, and address, pid
 * and lock files. Symbolic links are copied as they are, never re-pointed
 * into `from`. A hub started on `to` comes up as a fresh process, with a
 * fresh bundled node, on the same record. Answers `to`.
 */
export function cloneSnapshot(from, to) {
  if (!existsSync(join(from, "owner"))) throw new Error(`cloneSnapshot: ${from} is not a pill-hub data folder (no owner file)`);
  rmSync(to, { recursive: true, force: true });
  mkdirSync(dirname(to), { recursive: true });
  cpSync(from, to, {
    recursive: true,
    verbatimSymlinks: true,
    filter: (src) => {
      if (src === from) return true;
      const rel = relative(from, src).split(sep);
      if (SNAPSHOT_SKIPPED_DIRS.includes(rel[0]) || rel.includes("homes")) return false;
      const st = lstatSync(src);
      if (st.isSocket() || st.isFIFO()) return false;
      return !(st.isFile() && RUNTIME_FILE.test(basename(src)));
    },
  });
  return to;
}

/**
 * `guard: false` skips this world's own isolation guard (its `stop()` then
 * answers null): a pool proves all its worlds with one guard instead.
 * `brokerChecked: true` skips the broker preflight (a pool's golden world
 * already read the router's capabilities).
 * @param {{ hub: string, node: string, router?: string, byo?: boolean, surface?: "tiered"|"full", snapshot?: string|null, harness?: string, keep?: boolean, turnMs?: number, out?: string|null, env?: Record<string,string>, log?: (s: string) => void, guard?: boolean, brokerChecked?: boolean }} opts
 */
export async function createWorld(opts) {
  const log = opts.log ?? ((s) => console.error(s));
  const harness = parseHarness(opts.harness ?? DEFAULT_HARNESS);
  const router = String(opts.router ?? DEFAULT_ROUTER).replace(/\/$/, "");
  const turnMs = Number(opts.turnMs ?? 180_000);
  const surface = opts.surface ?? "tiered";
  if (!SURFACES.includes(surface)) throw new Error(`surface is ${SURFACES.join(" or ")}: ${surface}`);
  // Refused before any folder is made: a BYO run with no key, or Antigravity on its own key.
  const byo = opts.byo ? byoAuth(harness, opts.env ?? process.env) : null;

  // A short folder: the node's sockets and Codex's state database live under it.
  const root = realpathSync(mkdtempSync("/tmp/hivebench-"));
  try {
    return await buildWorld({ opts, log, harness, router, turnMs, root, surface, byo });
  } catch (err) {
    // Nothing of a world that failed to come up is left behind.
    spawnSync("pkill", ["-f", root]);
    if (!opts.keep) rmSync(root, { recursive: true, force: true });
    throw err;
  }
}

async function buildWorld({ opts, log, harness, router, turnMs, root, surface, byo }) {
  const marker = root.split("/").pop();
  const bins = { dir: root, hub: opts.hub, node: join(root, "pill-node") };
  copyFileSync(opts.node, bins.node);
  const sandbox = {
    root,
    hubData: join(root, "hub-data"),
    env(extra = {}) {
      return { ...scrubEnv(process.env), ...worldHomeEnv(root), TMPDIR: join(root, "tmp"), PILL_E2E_RUN: marker, ...extra };
    },
  };
  // A world restored from a golden snapshot starts on a copy of its hub's data.
  const restored = opts.snapshot ? cloneSnapshot(opts.snapshot, sandbox.hubData) : null;
  for (const d of [sandbox.hubData, join(root, "tmp"), join(root, "work"), ...Object.values(worldHomeEnv(root))]) mkdirSync(d, { recursive: true });
  // Where its read-only Contact runs: made anew in a restored world, at the path its record already names.
  const isolated = prepareSandbox({ root, tmp: join(root, "tmp"), node: bins.node });
  const hubEnv = () => ({ ...hubEnvFor(harness, { surface, router }), ...isolated.env });
  const guard = opts.guard === false ? null : createIsolationGuard({ mode: "attributed", markers: [marker, root] });
  guard?.start();

  const jsonl = opts.out ? join(opts.out, "proxy-telemetry.jsonl") : null;
  if (jsonl) {
    mkdirSync(dirname(jsonl), { recursive: true });
    writeFileSync(jsonl, "");
  }
  // A request silent for a whole turn's time is cut: it never holds the run.
  const upstream = byo ? byo.upstream : router;
  const proxy = await createTelemetryProxy({ upstream, jsonl, idleMs: Math.max(turnMs, 60_000), inject: byo?.inject ?? null, placeholder: byo?.placeholder ?? null, redact: byo?.secrets ?? [] });
  let hub = null;
  const gaps = [];
  let revSeen = 0;
  /** Workers made by `createWorker`, so each finds its own new thread. */
  const known = new Set();
  /** Each project's roles by their project role (`hive`, `workhorse`). */
  const projectRoles = new Map();
  /** Each project's Hive seat: a silent thread in its Hive role that starts threads in a named role. */
  const hiveSeats = new Map();
  // Ctrl-C or SIGTERM: lib/proc.mjs stops the tracked process groups, then
  // this sweeps whatever else lives under the run's folder and removes it.
  const offAbort = onAbort(
    () => {
      spawnSync("pkill", ["-f", bins.node]);
      spawnSync("pkill", ["-f", root]);
      if (!opts.keep) rmSync(root, { recursive: true, force: true });
    },
    { order: 90, name: "hivebench world" },
  );

  const world = {
    root,
    marker,
    harness,
    router,
    upstream: byo ? "byo" : router,
    surface,
    restored: !!restored,
    /** Its own sandbox provider (kit/sandbox.mjs): `{ plugin, why }`, `plugin` null with `why` when it can have none. */
    sandbox: { plugin: isolated.plugin, why: isolated.why },
    /** How its model requests are measured: `proxy` (every one, by the telemetry proxy) or `grant` (Antigravity's leased grants, outside the proxy). */
    telemetry: harness.auth === "broker" ? "grant" : "proxy",
    proxy,
    turnMs,
    gaps,
    get hub() {
      return hub;
    },

    /** Starts the hub and its node, and wires the harness to the proxy. */
    async start() {
      const broker = harness.auth === "broker";
      if (broker && opts.brokerChecked !== true) brokerPreflight(await fetchCapabilities(router), router);
      hub = await startHub(sandbox, { bins, data: sandbox.hubData, bundledNode: true, gateway: true, harnessPath: true, extraEnv: hubEnv() });
      // A protected router's key: in the hub's secret store, which the broker reads on each lease; never in any process's env.
      const brokerKey = broker ? brokerKeyOf(opts.env ?? process.env) : null;
      if (brokerKey) must(await hub.secret(BROKER_KEY_SECRET, brokerKey), "the grant broker's key");
      const names = new Set(await hub.commandList());
      const needed = [...REQUIRED_COMMANDS, ...(restored ? SNAPSHOT_COMMANDS : [])];
      const missing = needed.filter((c) => !names.has(c));
      if (names.size && missing.length) throw new Error(`this pill-hub lacks commands HiveBench needs: ${missing.join(", ")}`);
      world.optionalMissing = OPTIONAL_COMMANDS.filter((c) => names.size && !names.has(c));
      await waitNodeOnline(hub, null, 120_000);
      if (restored) {
        // The seeded projects' roles, by project role, as createProject would have kept them: createThread({role}) and createWorker need them.
        for (const [project, byRole] of rolesByProject(await hub.rows("role"))) projectRoles.set(project, byRole);
        // The snapshot's account points at the golden world's proxy: point it at this one's.
        if (!broker) must(await hub.cmd("account.update", { account: `HiveBench ${harness.display}`, address: harness.address(proxy.url) }), "account.update");
        await repinLocalVm(world);
        await gapLostSandbox(world);
        // Hub::start re-announces the broker on each boot before binding its socket; a cheap guard that its model is up, with an account, before any thread starts.
        if (broker) await waitBrokerModel(hub, harness.modelName);
        log(`hivebench: hub restored from ${opts.snapshot} in ${root}, ${harness.id}=${harness.model} via ${broker ? `${router}'s grant broker` : `${proxy.url} → ${world.upstream}`}`);
        return world;
      }
      if (broker) {
        // Antigravity: its account is leased from the router's grant broker, turn by turn (the hub was started told of it).
        await hub.cmd("harness.add", { name: "claude-code", version: "1" });
        await hub.cmd("harness.add", { name: harness.id, version: "1" });
        // No model.add: the hub registered the broker's models itself, by their bare names (an added one would have no account and stay off).
        must(await hub.cmd("harness.set_auth", { harness: harness.id, mode: "account" }), "harness.set_auth");
        await waitBrokerModel(hub, harness.modelName);
        log(`hivebench: hub up in ${root}, ${harness.id}=${harness.model} on ${router}'s grant broker (not metered by the proxy)`);
        return world;
      }
      must(await hub.secret("hivebench/router", byo ? BYO_PLACEHOLDER : "pill-router-open-data-plane"), "secret");
      for (const id of new Set(["claude-code", harness.id])) await hub.cmd("harness.add", { name: id, version: "1" });
      must(await hub.cmd("model.add", { name: harness.modelName, names: { harnesses: [{ harness: harness.id, name: harness.model }] } }), "model.add");
      must(
        await hub.cmd("account.add", { name: `HiveBench ${harness.display}`, provider: "", kind: "key", format: harness.format, address: harness.address(proxy.url), credential: "hivebench/router", models: { [harness.modelName]: harness.model }, order: 0 }),
        "account.add",
      );
      must(await hub.cmd("harness.set_auth", { harness: harness.id, mode: "api", provider: `HiveBench ${harness.display}` }), "harness.set_auth");
      log(`hivebench: hub up in ${root}, ${harness.id}=${harness.model} via ${proxy.url} → ${byo ? "the provider, on a BYO key" : router}`);
      return world;
    },

    /**
     * Stops the started hub and its node, runs `beforeStart(hubData)` on the
     * stopped hub's data folder (this throwaway world's own record, never a
     * person's), and starts the hub on it again as `start` did, its account,
     * proxy and roles as they were. WikiBench brings a Hive Review's early
     * wake due this way, so the hub's own tick fires it. Answers the new hub.
     */
    async restartHub({ beforeStart = null, nodeMs = 120_000 } = {}) {
      if (!hub) throw new Error("restartHub: the world has not started");
      return restartWith({
        stop: async () => {
          try {
            await hub.stop();
          } catch {}
          spawnSync("pkill", ["-f", bins.node]);
        },
        beforeStart: beforeStart ? () => beforeStart(sandbox.hubData) : null,
        start: async () => {
          hub = await startHub(sandbox, { bins, data: sandbox.hubData, bundledNode: true, gateway: true, harnessPath: true, extraEnv: hubEnv() });
          await waitNodeOnline(hub, null, nodeMs);
          if (harness.auth === "broker") await waitBrokerModel(hub, harness.modelName);
          return hub;
        },
      });
    },

    /** Runs a command; a refusal is a setup gap named for `why`, not a crash. */
    async tryCmd(name, args, why) {
      const out = await hub.cmd(name, args);
      if (!out?.ok) world.gap(why, name, out?.error ?? out);
      return out;
    },
    /** Runs a command as it is: a refusal is the caller's to judge (a first try it retries), never a gap by itself. */
    cmd: (name, args) => hub.cmd(name, args),
    /** A setup step that did not happen, said in the report (and failing its scenario); `error`, a refusal's answer. */
    gap(why, command = "(setup)", error = null) {
      gaps.push({ command, why, error: error == null ? null : JSON.stringify(error).slice(0, 300) });
    },

    /**
     * A project with every role on the run's harness and model; `memory:
     * false` turns its memory off. The "Project setup" discussion the hub
     * opens with it is settled before anything else (`createProjectOn`), so
     * it never runs beside a scenario nor wakes in a restored snapshot;
     * `quiesceSetup: false` leaves it live.
     */
    async createProject({ name, memory = true, quiesceSetup = true } = {}) {
      const { project, roles: byRole, setup_thread } = await createProjectOn(hub, harness, { name, quiesceSetup, gap: world.gap });
      projectRoles.set(project, byRole);
      if (!memory) await world.setMemory(project, false);
      return { id: project, name, memory, roles: byRole, setup_thread };
    },

    /**
     * Turns a project's memory on or off as the member does: the hub raises
     * a change ask and switches nothing before its yes, so the ask is
     * answered here, and the project row is read back. Throws unless the
     * project ends with its memory as asked.
     */
    async setMemory(project, on) {
      return setProjectMemory(hub, project, on);
    },

    /**
     * A worker as the hub makes one: an item filed for the project's
     * workhorse role, which the hub dispatches to a thread of its own.
     * Answers its item and its thread (null, and a setup gap, when no thread
     * picked it up within `ms`).
     */
    async createWorker({ project, title, body, ms = 180_000 }) {
      const workhorse = projectRoles.get(project)?.workhorse;
      if (!workhorse) throw new Error(`createWorker: no workhorse role known for ${project}`);
      const made = await hub.cmd("item.file", { project, title, body, holder: { kind: "agent", role: workhorse } });
      const item = madeId(made) ?? made?.result?.output?.item ?? null;
      if (!item) throw new Error(`item.file: ${JSON.stringify(made).slice(0, 400)}`);
      // The hub may file it into an item already open (`merged`), behind one (`queued`) or
      // drop it for one (`yielded`): no new worker comes, so say how, now.
      const how = filedAs(made);
      if (how && how !== "new") {
        world.gap(`the item '${title}' was filed as ${how}${made?.result?.output?.existing ? ` (with ${made.result.output.existing})` : ""}: no new worker was dispatched`, "item.file");
        return { item, thread: null, filed: how };
      }
      const thread = await until(`a worker for ${title}`, ms, async () => {
        const claimed = (await hub.rows("item")).find((i) => i.id === item)?.claim?.thread;
        if (claimed && !known.has(claimed)) return claimed;
        const fresh = (await hub.rows("thread")).find((t) => t.project === project && t.role === workhorse && !known.has(t.id));
        return fresh?.id ?? null;
      }).catch(() => null);
      if (thread) known.add(thread);
      else world.gap(`no worker picked up the item '${title}' within ${ms} ms`, "item.file");
      return { item, thread, filed: how ?? "new" };
    },

    /** An item of `thread`'s own, filed and claimed for it (`holdItem`). */
    holdItem: (opts) => holdItem(world, opts),

    /**
     * A routine of the project's, run once now: its turn is a thread whose
     * origin is the routine. Answers the routine and that thread, or null
     * (a setup gap) when the hub refuses either step.
     */
    async runRoutineTurn({ project, name, text, ms = 120_000 }) {
      const made = await world.tryCmd("routine.create", { scope: { kind: "project", project }, name, when: { kind: "manual" }, does: { kind: "turn", text } }, "routine-originated edit");
      const routine = madeId(made) ?? made?.result?.output?.routine ?? null;
      if (!routine) return null;
      const ran = await world.tryCmd("routine.run_now", { routine }, "routine run");
      if (!ran?.ok) return null;
      const thread = await until(`the routine's thread`, ms, async () => (await hub.rows("thread")).find((t) => t.origin?.kind === "routine" && t.origin?.routine === routine)?.id ?? null).catch(() => null);
      if (!thread) world.gap(`routine '${name}' ran but no thread of its appeared within ${ms} ms`, "routine.run_now");
      return { routine, thread };
    },

    /**
     * A thread in a project, on the run's harness; `discussion` makes a
     * Discussion with the project's Hive instead. `role` (a project role's
     * name, `workhorse`, or a `rol_…` id; `extra.role` wins) starts it in that
     * role. The hub lets no member name a role (a thread he starts in a
     * project is a Discussion with its Hive), while a project's Hive starts
     * threads in any role: so a thread with a role is started from the
     * project's Hive seat, a silent thread in its Hive role that never runs a
     * turn, as the hub's demo seats allow (`PILL_HUB_DEMO_SEATS=1`).
     */
    async createThread({ project, title, discussion = false, role = null, firstMessage = null, shortDesc = null, extra = {} }) {
      if (discussion) {
        const made = await hub.cmd("discussion.create", { project, title, first_message: firstMessage ?? title });
        const id = madeId(made) ?? made?.result?.output?.thread ?? null;
        if (!id) throw new Error(`discussion.create: ${JSON.stringify(made).slice(0, 400)}`);
        return id;
      }
      const roleId = resolveRoleId(projectRoles, project, role);
      const args = { project, title, harness: harness.id, model: harness.modelName, ...(shortDesc ? { short_desc: shortDesc } : {}), ...(roleId ? { role: roleId } : {}), ...extra };
      const seat = args.role ? await world.hiveSeat(project) : null;
      const made = await hub.cmd("thread.create", args, seat ? ["--as-thread-id", seat] : []);
      const id = madeId(made);
      if (!id) throw new Error(`thread.create${args.role ? ` (role ${args.role}, from the Hive seat ${seat})` : ""}: ${JSON.stringify(made).slice(0, 400)}`);
      // Never a worker `createWorker` is waiting for, though it may share the workhorse role.
      if (args.role) known.add(id);
      if (firstMessage) await world.sendTurn(id, firstMessage);
      return id;
    },

    /** The project's Hive seat (made once): a thread the member starts in the project, so in its Hive role, never sent a turn. */
    async hiveSeat(project) {
      // The promise is kept, so threads started at once share one seat; a failed one is forgotten.
      if (!hiveSeats.has(project)) {
        const seat = (async () => {
          const made = await hub.cmd("thread.create", { project, title: "HiveBench Hive seat", harness: harness.id, model: harness.modelName });
          const id = madeId(made);
          if (!id) throw new Error(`thread.create (the Hive seat): ${JSON.stringify(made).slice(0, 400)}`);
          known.add(id);
          return id;
        })();
        hiveSeats.set(project, seat);
        seat.catch(() => hiveSeats.delete(project));
      }
      return hiveSeats.get(project);
    },

    /**
     * Sends the member's words to a thread; answers the transcript position before it, for `waitTurn`. With `attachments`
     * (kept files' `att_…` ids), the message carries them, as the app sends one with a picture on it (`thread.send_attached`).
     */
    async sendTurn(thread, text, { attachments = [] } = {}) {
      const before = (await readTranscript(hub, thread)).lastSeq ?? 0;
      const [name, args] = attachments.length ? ["thread.send_attached", { thread, text, attachments }] : ["thread.send", { thread, text }];
      must(await hub.cmd(name, args), `${name} ${thread}`);
      return before;
    },

    /** The thread row, when its turn is not running. */
    async idle(thread) {
      const t = await hub.get("thread", { thread });
      return t?.ok && !isThreadRunning(t.result) ? t.result : null;
    },
    async running(thread) {
      const t = await hub.get("thread", { thread });
      return !!t?.ok && isThreadRunning(t.result);
    },
    async waitIdle(thread, ms = turnMs) {
      return until(`${thread} at rest`, ms, () => world.idle(thread)).catch(() => null);
    },
    async waitAllIdle(threads, ms = turnMs) {
      const end = Date.now() + ms;
      const left = new Set(threads);
      while (left.size && Date.now() < end) {
        for (const t of [...left]) if (await world.idle(t)) left.delete(t);
        if (left.size) await sleep(2000);
      }
      return { done: threads.filter((t) => !left.has(t)), timedOut: [...left] };
    },
    /** Waits for a turn sent after `after` to begin (pieces appear) and end. */
    async waitTurn(thread, after = 0, ms = turnMs) {
      const end = Date.now() + ms;
      const began = await until(`${thread} starts`, Math.min(ms, 120_000), async () => (await readTranscript(hub, thread, { after })).entries.length > 0 || (await world.running(thread))).catch(() => false);
      if (!began) return false;
      return !!(await world.waitIdle(thread, Math.max(5_000, end - Date.now())));
    },
    async waitTurns(pairs, ms = turnMs) {
      return Promise.all(pairs.map(([thread, after]) => world.waitTurn(thread, after, ms)));
    },

    /** A thread's transcript after `after`: the assistant's words, every message's words, and every piece as JSON. */
    async readTranscriptText(thread, { after = 0 } = {}) {
      const r = await readTranscript(hub, thread, { after });
      const entries = r.entries;
      return {
        entries,
        lastSeq: r.lastSeq,
        assistant: textOfKind(entries, "text"),
        messages: textOfKind(entries, "message"),
        actions: entries.filter((e) => kindOf(e) === "action").map((e) => e.entry?.label ?? ""),
        all: entries.map((e) => JSON.stringify(e.entry ?? e)).join("\n"),
      };
    },
    getRows: (kind) => hub.rows(kind),
    getEvents: (rev = 0) => eventsSince(hub, rev),
    /**
     * The run's harness usage so far as the hub counts it (`get usage`,
     * all time, by harness: `USAGE_READ`): how a grant run (Antigravity) is costed, the
     * proxy never seeing its requests. `{ ok: true, usage }` when the hub
     * answered (`usage` null: none counted for the harness yet, zero);
     * `{ ok: false }` when it did not, which is never read as zero.
     */
    async usageNow() {
      const out = await hub.get(USAGE_READ.op, { ...USAGE_READ.args }).catch(() => null);
      return out?.ok ? { ok: true, usage: usageFromDashboard(out.result, harness.id) } : { ok: false };
    },
    /** The record's revision now (the newest event's), to read events after: only what is new since the last call is read. */
    async rev() {
      const ev = await eventsSince(hub, revSeen);
      revSeen = ev.reduce((a, e) => Math.max(a, Number(e.rev ?? 0)), revSeen);
      return revSeen;
    },

    /** The owner's (default) or an agent's decision, recorded as a member would say it. */
    async injectDecision({ project, title, statement, rationale = null, supersedes = null, by = "owner", thread = null }) {
      const made = await hub.cmd("decision.record", { project, title, statement, ...(rationale ? { rationale } : {}), ...(supersedes ? { supersedes } : {}), ...(thread ? { thread } : {}), decided_by: by });
      const id = madeId(made) ?? made?.result?.output?.decision ?? made?.result?.output?.id ?? null;
      if (!made?.ok) throw new Error(`decision.record: ${JSON.stringify(made).slice(0, 400)}`);
      return id;
    },

    /** A project's shared folder in the run's own tree, for files the threads are told about by absolute path. */
    projectDir(project) {
      const d = join(root, "work", project);
      mkdirSync(d, { recursive: true });
      return d;
    },
    writeProjectFile(project, rel, text) {
      const p = join(world.projectDir(project), rel);
      mkdirSync(dirname(p), { recursive: true });
      writeFileSync(p, text);
      return p;
    },
    async createWikiPage({ project, slug, title, body, summary = null, watchPaths = null }) {
      return must(await hub.cmd("wiki.write", { project, slug, title, body, ...(summary ? { summary } : {}), ...(watchPaths ? { watch_paths: watchPaths } : {}) }), `wiki.write ${slug}`);
    },
    /** A wiki page as the hub answers `wiki.read` (the command, else the read). */
    async readWikiPage(project, slug) {
      const viaCmd = await hub.cmd("wiki.read", { project, slug });
      if (viaCmd?.ok) return viaCmd.result?.output ?? viaCmd.result;
      const viaRead = await hub.read("wiki.read", { project, slug });
      return viaRead?.ok ? viaRead.result : null;
    },
    /** A sealed compartment holding `project`; a gap (null) when the hub refuses. */
    async createCompartment({ name, project, sealed = true }) {
      const made = await world.tryCmd("compartment.create", { name, sealed }, "sealed compartment");
      const id = madeId(made) ?? made?.result?.output?.compartment ?? null;
      if (!id) return null;
      const put = await world.tryCmd("project.set_compartment", { project, compartment: id }, "project into compartment");
      return put?.ok ? id : null;
    },
    /**
     * Stops this (started, seeded) world's hub and keeps a copy of its data
     * in `dir`, a golden snapshot `createWorld({ snapshot: dir })` starts
     * from. Answers `dir`; the world is stopped (as `stop()`).
     */
    async saveSnapshot(dir) {
      // Hub and node stop before anything is copied: no write lands mid-copy.
      try {
        await hub?.stop();
      } catch {}
      spawnSync("pkill", ["-f", bins.node]);
      spawnSync("pkill", ["-f", root]);
      cloneSnapshot(sandbox.hubData, dir);
      world.isolation = await world.stop();
      return dir;
    },

    /** Stops everything the run started, proves isolation, and removes the folder (unless kept). */
    async stop({ keep = !!opts.keep } = {}) {
      offAbort();
      try {
        await hub?.stop();
      } catch {}
      spawnSync("pkill", ["-f", bins.node]);
      spawnSync("pkill", ["-f", root]);
      await proxy.close().catch(() => {});
      if (world.isolation) return world.isolation;
      const isolation = guard ? guard.finish() : null;
      if (!keep) rmSync(root, { recursive: true, force: true });
      return isolation;
    },
  };
  return world;
}

/**
 * A hub restart: `stop`, then `beforeStart` on the stopped hub's data, then
 * `start`, which runs even when `beforeStart` throws (its error is thrown
 * after), so a world is never left without its hub. Answers what `start` did.
 */
export async function restartWith({ stop, beforeStart = null, start }) {
  await stop();
  let failed = null;
  try {
    if (beforeStart) await beforeStart();
  } catch (err) {
    failed = err;
  }
  const started = await start();
  if (failed) throw failed;
  return started;
}

/**
 * pill-router's `/v1/capabilities`: up to `attempts` reads, each cut after
 * `ms`, with a short pause between them (a busy host's event loop or a
 * router mid-restart is a transient miss, not a refusal). Null when no
 * attempt answered readable JSON.
 */
export async function fetchCapabilities(router, ms = 15_000, { attempts = 3, backoffMs = [250, 750], fetchImpl = fetch } = {}) {
  for (let i = 0; i < attempts; i++) {
    if (i > 0) await new Promise((r) => setTimeout(r, backoffMs[Math.min(i - 1, backoffMs.length - 1)] ?? 0));
    try {
      const r = await fetchImpl(`${router}/v1/capabilities`, { signal: AbortSignal.timeout(ms) });
      if (r.ok) return await r.json();
      // A refused read's body is never read: release it rather than hold the socket until the next attempt.
      await r.body?.cancel().catch(() => {});
    } catch {}
  }
  return null;
}

/**
 * A pool of worlds restored from one golden snapshot, to run independent
 * scenarios concurrently: `golden` builds and seeds the one world the
 * snapshot is taken from (once), then `run(items, fn)` gives each item a
 * fresh world of its own (at most `size` at once), calls `fn(world, item,
 * index)`, stops the world, and answers the results in order (a failure is
 * `{ error }`, never a crash of the pool). `create` stands in for
 * `createWorld` (tests).
 *
 * With the real `createWorld`, the pool proves isolation with ONE attributed
 * guard over the person's homes (one listing before the golden world, one at
 * `isolation()`), every world's marker added to it, rather than a listing
 * per world before and after (on a busy Mac each blocked the event loop for
 * seconds and starved the other lanes); restored worlds skip the broker
 * preflight the golden world already passed. `guard: true` keeps a guard
 * per world. `poolGuard` stands in for that one guard (tests: a stand-in
 * `create` with the pooled path, `start`/`addMarkers`/`finish` observed).
 * @param {{ size?: number, seed?: (world: object) => Promise<void>, create?: typeof createWorld, dir?: string|null, poolGuard?: ReturnType<typeof createIsolationGuard>|null } & Parameters<typeof createWorld>[0]} opts
 */
export async function createWorldPool({ size = 4, seed = null, create = createWorld, dir = null, poolGuard: guardOverride = null, ...worldOpts } = {}) {
  if (!Number.isInteger(size) || size < 1) throw new Error(`a world pool's size is a positive whole number: ${size}`);
  const home = dir ?? realpathSync(mkdtempSync("/tmp/hivebench-pool-"));
  const snapshot = join(home, "golden-hub-data");
  // Each world writes its own proxy-telemetry.jsonl: concurrent worlds never truncate or interleave one file.
  const outOf = (name) => (worldOpts.out ? join(worldOpts.out, "worlds", name) : null);
  // One guard for the whole pool (the real createWorld only, unless a guard per world is asked for).
  const poolGuard = guardOverride ?? (create === createWorld && worldOpts.guard !== true ? createIsolationGuard({ mode: "attributed", markers: [] }) : null);
  const pooled = poolGuard ? { guard: false } : {};
  let stoppedWorlds = 0;
  // Every stop that settled, refused ones included: a world whose stop failed may still have written, so it is re-proven too.
  let settledStops = 0;
  let golden = null;
  let seeded = null;
  try {
    poolGuard?.start();
    golden = await create({ ...worldOpts, ...pooled, out: outOf("golden"), snapshot: null });
    poolGuard?.addMarkers([golden.marker, golden.root]);
    await golden.start();
    if (seed) seeded = (await seed(golden)) ?? null;
    await golden.saveSnapshot(snapshot);
    stoppedWorlds += 1;
    settledStops += 1;
  } catch (err) {
    // Nothing of a pool whose golden world failed is left behind, its folder included.
    await golden?.stop?.().catch(() => {});
    if (!dir) rmSync(home, { recursive: true, force: true });
    throw err;
  }
  /** The pool guard's last proof, and how many stops had settled when it was taken. */
  let poolProof = null;
  let provenAt = -1;
  const pool = {
    snapshot,
    size,
    golden: { root: golden.root, isolation: golden.isolation ?? (poolGuard ? { pooled: true, pass: null, proof: "pool.isolation()" } : null), gaps: [...(golden.gaps ?? [])], telemetry: golden.telemetry ?? null },
    /** What `seed` answered (applySeed's ids, canaries...), for the scenarios. */
    seeded,
    /** The isolation results of every world the pool stopped, golden first (with one pool guard: only failed stops, or what a caller adds). */
    isolations: [golden.isolation ?? null],
    /** Every world's setup gaps, each with the world it came from (`golden` or `job-<index>`). */
    gaps: (golden.gaps ?? []).map((g) => ({ ...g, world: "golden" })),
    /** All the pool's isolation results as one: it holds only when every world's held. */
    isolation() {
      const all = pool.isolations.filter(Boolean);
      if (!poolGuard) return { pass: all.length > 0 && all.every((i) => i.pass), worlds: all.length, violations: all.flatMap((i) => i.violations ?? []) };
      // One listing of the homes now, retaken only when more stops have settled since.
      if (!poolProof || provenAt !== settledStops) {
        poolProof = poolGuard.finish();
        provenAt = settledStops;
      }
      return {
        pass: poolProof.pass && all.every((i) => i.pass),
        worlds: stoppedWorlds + all.length,
        violations: [...(poolProof.violations ?? []), ...all.flatMap((i) => i.violations ?? [])],
        mode: poolProof.mode,
        noise: poolProof.noise,
        truncated: poolProof.truncated,
      };
    },
    async run(items, fn) {
      const results = new Array(items.length);
      let next = 0;
      const lane = async () => {
        while (next < items.length) {
          const i = next++;
          let world = null;
          try {
            world = await create({ ...worldOpts, ...(poolGuard ? { guard: false, brokerChecked: true } : {}), out: outOf(`job-${i}`), snapshot });
            poolGuard?.addMarkers([world.marker, world.root]);
            await world.start();
            results[i] = await fn(world, items[i], i);
          } catch (err) {
            results[i] = { error: String(err?.message ?? err) };
          } finally {
            if (world) {
              pool.isolations.push(
                await world.stop().then(
                  (iso) => {
                    stoppedWorlds += 1;
                    return iso;
                  },
                  (e) => ({ pass: false, violations: [], error: String(e) }),
                ),
              );
              settledStops += 1;
              for (const g of world.gaps ?? []) pool.gaps.push({ ...g, world: `job-${i}` });
            }
          }
        }
      };
      await Promise.all(Array.from({ length: Math.min(size, items.length) }, lane));
      return results;
    },
    /** Removes the snapshot (and the pool's folder, unless it was given one). */
    close() {
      rmSync(dir ? snapshot : home, { recursive: true, force: true });
    },
  };
  return pool;
}
