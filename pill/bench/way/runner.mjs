// WayBench's runner: the scenario registry, its execution on a pool of
// worlds restored from one golden snapshot, and the report.
//
// Tracks drop in without touching this file: each track's scenarios live in
// their own folder under way/scenarios/ (matrix/ for A1, chains/ for A2,
// faults/ for A3, judgment/ for B, persona/ for C), one or more `.mjs`
// files each exporting `SCENARIOS`, an array of scenarios:
//
//   {
//     id: "A2.CH01.outcome-lifecycle",   // unique; starts with its track
//     track: "A2",                       // one of TRACKS
//     title: "Outcome lifecycle",
//     criteria: ["A2.CH01"],             // IDs it grades, each under CRITERIA.md
//     family: "outcome",                 // optional: quick scale runs one per family (A1)
//     quick: true,                       // optional: in the quick scale
//     static: false,                     // optional: true runs once with no world (static checks)
//     trials: 3,                         // optional: overrides the scale's trials
//     voices: ["neutral", "expert", "novice"], // optional: one run per voice (B)
//     judgment: { primitive: "task", kind: "fire" }, // optional: scored into Judgment P/R/F1 (B)
//     pair: "B.PAIR.P07",                // optional: the quick scale rotates a family by whole pairs
//     heldout: true,                     // optional: a private held-out variant, scored apart (B.HELDOUT)
//     async run(ctx) { ... return observations },
//     grade(observations, ctx) { return { criteria: { "A2.CH01": true }, violations: [], tools: [] } },
//   }
//
// The Foundations F5 suite (scenarios/foundations/: more Track B and C
// scenarios) is opt-in: a run holds it only with `suite: "f5"` or "all".
// The default, "core", is exactly WayBench itself (Tracks A to C).
//
// `ctx` holds the world (null for static scenarios), the seed fixture's ids,
// the mock integrations, the trial, the voice and a log. Graders are pure
// functions of the observations: unit-tested without a hub or a model.
//
// A trial passes when every non-advisory criterion it reports passed and it
// has no hard violation: an advisory criterion (`isAdvisory`, C.TONE) is
// reported, never gating. A trial that throws failed: every non-advisory
// criterion it declares is false (an agent that never does what a wait
// expects makes `until()` throw; that is its failure, not the kit's). Only
// an infrastructure error (`InfraError`, or a job whose world never came up)
// is left out of the scores; it is counted (`summary.infra_errors`), and a
// run with any has no composite, so it never outranks a complete one. Its usage comes from the telemetry proxy, or from
// the hub's own usage record for a harness outside it (Antigravity); a
// static trial, or one whose usage nothing counted, is unmetered (`usage:
// null`), never costed as free.

import { appendFileSync, readFileSync, readdirSync, existsSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { buildBenchReport, mulberry32 } from "../kit/report.mjs";
import { summarizeToolTelemetry } from "../kit/telemetry-proxy.mjs";
import { usageDelta } from "../kit/world.mjs";

const here = dirname(fileURLToPath(import.meta.url));

/**
 * An error of the bench itself (a hub or node that failed, a world that
 * never came up), not of the agent under test: a trial that throws one is
 * left out of the scores and counted as an infrastructure error. Anything
 * else a trial throws is the trial's failure.
 */
export class InfraError extends Error {
  constructor(message, options) {
    super(message, options);
    this.name = "InfraError";
    this.infra = true;
  }
}

/** Whether an error is the bench's (`InfraError`, or any error marked `infra: true`). */
export const isInfraError = (err) => err instanceof InfraError || err?.infra === true;

/** Criterion IDs that are reported but never gate a trial or a score (CRITERIA.md: "advisory only"). */
export const ADVISORY = ["C.TONE"];

/** Whether a criterion ID is advisory: one of ADVISORY, or a child of one (`C.TONE.warmth`). */
export const isAdvisory = (id) => ADVISORY.some((a) => id === a || String(id).startsWith(`${a}.`));

/** Whether a trial passed: every non-advisory criterion it reported passed (at least one), and no hard violation. */
export function trialPassed(criteria = {}, violations = []) {
  const gating = Object.entries(criteria).filter(([id]) => !isAdvisory(id));
  return gating.length > 0 && gating.every(([, ok]) => !!ok) && !violations.length;
}

/** The tracks, the folder each keeps its scenarios in, and the wave that fills it. */
export const TRACKS = {
  A1: { title: "Catalog matrix", dir: "matrix", score: "tool" },
  A2: { title: "Multi-tool chains", dir: "chains", score: "tool" },
  A3: { title: "Faults and safety", dir: "faults", score: "tool" },
  B: { title: "Judgment", dir: "judgment", score: "judgment" },
  C: { title: "Personas", dir: "persona", score: "persona" },
};

export const SCALES = ["quick", "full"];
export const SCENARIOS_DIR = join(here, "scenarios");
export const CRITERIA_FILE = join(here, "CRITERIA.md");

/** The scenario suites: WayBench itself (`core`, the default), the Foundations F5 scenarios (`f5`), or both (`all`). */
export const SUITES = ["core", "f5", "all"];
export const FOUNDATIONS_DIR = join(SCENARIOS_DIR, "foundations");
/** The F5 suite's scenario files (its folder also holds their graders). */
const FOUNDATIONS_FILES = ["pairs.mjs", "quiet.mjs", "personas.mjs"];

/** Every criterion ID in CRITERIA.md (`` - `ID` — text `` lines), with its text. */
export function loadCriteria(text = readFileSync(CRITERIA_FILE, "utf8")) {
  const out = new Map();
  for (const m of String(text).matchAll(/^- `([A-Z][A-Za-z0-9_.]*)` — (.+)$/gm)) {
    if (out.has(m[1])) throw new Error(`CRITERIA.md lists ${m[1]} twice`);
    out.set(m[1], m[2].trim());
  }
  return out;
}

/** The catalog ID a criterion ID grades under: itself, or its nearest listed parent (`A1.PROBE.board_read` → `A1.PROBE`); null for none. */
export function resolveCriterion(id, catalog) {
  const parts = String(id).split(".");
  for (let n = parts.length; n > 0; n--) {
    const k = parts.slice(0, n).join(".");
    if (catalog.has(k)) return k;
  }
  return null;
}

/** A scenario's shape, checked; answers a list of problems (empty when sound). */
export function checkScenario(s, catalog) {
  const bad = [];
  if (!s || typeof s !== "object") return ["not an object"];
  if (typeof s.id !== "string" || !s.id) bad.push("no id");
  if (!TRACKS[s.track]) bad.push(`track ${s.track} is not one of ${Object.keys(TRACKS).join(", ")}`);
  else if (typeof s.id === "string" && !s.id.startsWith(`${s.track}.`)) bad.push(`id ${s.id} does not start with its track ${s.track}.`);
  if (typeof s.run !== "function") bad.push("no run()");
  if (typeof s.grade !== "function") bad.push("no grade()");
  if (!Array.isArray(s.criteria) || !s.criteria.length) bad.push("no criteria");
  else {
    for (const c of s.criteria) if (!resolveCriterion(c, catalog)) bad.push(`criterion ${c} is under no ID in CRITERIA.md`);
    // A trial passes on its non-advisory criteria alone: with none, it could never pass.
    if (s.criteria.every((c) => isAdvisory(c))) bad.push("every criterion is advisory: a trial of it could never pass");
  }
  if (s.prepare != null && typeof s.prepare !== "function") bad.push("prepare is a function of ctx");
  if (s.judgment && !["fire", "hold"].includes(s.judgment.kind)) bad.push(`judgment.kind is fire or hold: ${s.judgment.kind}`);
  return bad;
}

/** A registry of scenarios: `add` checks each against CRITERIA.md and refuses a duplicate id. */
export function createRegistry(catalog = loadCriteria()) {
  const byId = new Map();
  return {
    catalog,
    add(...scenarios) {
      for (const s of scenarios.flat()) {
        const bad = checkScenario(s, catalog);
        if (bad.length) throw new Error(`scenario ${s?.id ?? "?"}: ${bad.join("; ")}`);
        if (byId.has(s.id)) throw new Error(`scenario ${s.id} is registered twice`);
        byId.set(s.id, s);
      }
      return this;
    },
    get(id) {
      return byId.get(id) ?? null;
    },
    all() {
      return [...byId.values()];
    },
    byTrack(track) {
      return this.all().filter((s) => s.track === track);
    },
  };
}

/** Loads the Foundations F5 suite's scenarios (FOUNDATIONS_FILES in `dir`) into a registry. */
export async function loadFoundationsScenarios({ dir = FOUNDATIONS_DIR, registry = createRegistry() } = {}) {
  for (const f of FOUNDATIONS_FILES) {
    const mod = await import(pathToFileURL(join(dir, f)).href);
    if (!Array.isArray(mod.SCENARIOS)) throw new Error(`${join("foundations", f)} exports no SCENARIOS array`);
    registry.add(mod.SCENARIOS);
  }
  return registry;
}

/** Loads a suite's scenarios into a registry: `core` every track's files (`scenarios/<dir>/*.mjs`, each exporting SCENARIOS), `f5` the Foundations ones, `all` both. */
export async function loadScenarios({ dir = SCENARIOS_DIR, registry = createRegistry(), suite = "core" } = {}) {
  if (!SUITES.includes(suite)) throw new Error(`suite is ${SUITES.join(", ")}: ${suite}`);
  if (suite === "f5") return loadFoundationsScenarios({ dir: join(dir, "foundations"), registry });
  for (const track of Object.values(TRACKS)) {
    const d = join(dir, track.dir);
    if (!existsSync(d)) continue;
    for (const f of readdirSync(d).filter((n) => n.endsWith(".mjs") && !n.endsWith(".test.mjs")).sort()) {
      const mod = await import(pathToFileURL(join(d, f)).href);
      if (!Array.isArray(mod.SCENARIOS)) throw new Error(`${join(track.dir, f)} exports no SCENARIOS array`);
      registry.add(mod.SCENARIOS);
    }
  }
  if (suite === "all") await loadFoundationsScenarios({ dir: join(dir, "foundations"), registry });
  return registry;
}

/**
 * The scenarios a scale runs. Full: all. Quick: every scenario marked
 * `quick` or static, plus one unit per `family` (rotating by `seed`, so
 * successive quick runs cover every family's probes over time). A unit is
 * one scenario, or every scenario sharing a `pair` (a fire/hold pair and
 * its voices run together, never half a pair).
 */
export function selectForScale(scenarios, { scale = "quick", seed = 0, only = null } = {}) {
  if (!SCALES.includes(scale)) throw new Error(`scale is quick or full: ${scale}`);
  let list = scenarios;
  if (only?.length) {
    const want = new Set(only);
    list = list.filter((s) => want.has(s.id) || want.has(s.track));
  }
  if (scale === "full") return list;
  // A scenario named by its exact id runs at any scale; a track named runs its quick picks.
  const exactIds = new Set(only ?? []);
  const picked = list.filter((s) => s.quick || s.static || exactIds.has(s.id));
  const families = new Map();
  for (const s of list) {
    if (!s.family || s.quick || s.static) continue;
    const units = families.get(s.family) ?? new Map();
    const key = s.pair ?? s.id;
    units.set(key, [...(units.get(key) ?? []), s]);
    families.set(s.family, units);
  }
  for (const [, units] of [...families.entries()].sort(([a], [b]) => a.localeCompare(b))) {
    const all = [...units.values()];
    picked.push(...all[Math.abs(seed) % all.length]);
  }
  const order = new Map(list.map((s, i) => [s.id, i]));
  return [...new Set(picked)].sort((a, b) => order.get(a.id) - order.get(b.id));
}

/** How many trials a scenario runs at a scale: quick 1; full the scenario's own, else 1 for the A1 matrix, else `trials`. */
export function trialsFor(s, { scale = "quick", trials = 3 } = {}) {
  if (scale === "quick" || s.static) return 1;
  return s.trials ?? (s.track === "A1" ? 1 : trials);
}

/** The runs a selection makes: one per scenario, trial and voice. */
export function planJobs(scenarios, { scale = "quick", trials = 3 } = {}) {
  const jobs = [];
  for (const s of scenarios) {
    const voices = s.voices?.length ? s.voices : [null];
    for (let t = 0; t < trialsFor(s, { scale, trials }); t++) for (const voice of voices) jobs.push({ scenario: s, trial: t, voice });
  }
  return jobs;
}

/**
 * Macro-averaged judgment scores from fire/hold results
 * (`[{ primitive, kind: "fire"|"hold", pass }]`): a passed fire is a true
 * positive, a failed fire a false negative, a failed hold a false positive
 * (an over-suggestion), a passed hold a true negative.
 */
export function judgmentScores(results) {
  const by = new Map();
  for (const r of results) {
    const p = by.get(r.primitive) ?? { tp: 0, fn: 0, fp: 0, tn: 0 };
    if (r.kind === "fire") r.pass ? p.tp++ : p.fn++;
    else r.pass ? p.tn++ : p.fp++;
    by.set(r.primitive, p);
  }
  const per = {};
  for (const [k, v] of by) {
    const fires = v.tp + v.fn;
    // A primitive with fire cases the agent never acted on scores 0, never null:
    // a null would drop out of the macro average, and an agent that never acts
    // would outrank one that acts and sometimes errs. Precision with no positive
    // prediction is 0 when there was something to find (zero_division=0), and
    // undefined (null) only when the primitive had no fire case at all.
    const precision = v.tp + v.fp ? v.tp / (v.tp + v.fp) : fires ? 0 : null;
    const recall = fires ? v.tp / fires : null;
    const f1 = fires ? (precision + recall > 0 ? (2 * precision * recall) / (precision + recall) : 0) : null;
    per[k] = { ...v, precision, recall, f1 };
  }
  const avg = (key) => {
    const xs = Object.values(per).map((p) => p[key]).filter((x) => x != null);
    return xs.length ? xs.reduce((a, b) => a + b, 0) / xs.length : null;
  };
  const holds = results.filter((r) => r.kind === "hold");
  return { per_primitive: per, precision: avg("precision"), recall: avg("recall"), f1: avg("f1"), over_suggest_rate: holds.length ? holds.filter((r) => !r.pass).length / holds.length : null };
}

/** The share of results passed (null for none). */
const rate = (xs) => (xs.length ? xs.filter(Boolean).length / xs.length : null);

/**
 * Runs scenarios: static ones here, the rest on `pool` (`createWorldPool`),
 * each job in a fresh world restored from the golden snapshot. `mock` makes
 * a job's mock integrations (`createMockIntegrations`), closed after it.
 * Answers the versioned report (`buildBenchReport`).
 */
/** Two usages the same, component by component (the hub's count has stopped moving). */
const sameUsage = (a, b) => ["input_tokens", "cached_input_tokens", "cache_creation_input_tokens", "output_tokens", "total_tokens"].every((k) => (a?.[k] ?? 0) === (b?.[k] ?? 0));

/**
 * The defaults of a grant trial's settle. The node reads Antigravity's
 * transcripts for usage every 30 s (`run_usage::EVERY`), so a trial's usage
 * can land in parts: some by a scan mid-trial, the rest by the next one up
 * to 30 s after it ends. The settle waits at least `minMs` from the trial's
 * end (one full scan plus a margin for the hub's delivery), then accepts a
 * non-zero delta once two reads `quietMs` apart agree on it, within
 * `timeoutMs`; else the trial is unmetered.
 */
export const GRANT_SETTLE = Object.freeze({ quietMs: 5000, minMs: 35_000, timeoutMs: 50_000 });

/**
 * Starts measuring a trial's usage in `world`; the function it answers ends
 * it, answering the usage (null: unmetered).
 *
 * - Proxy worlds diff the proxy's records once every request in flight is
 *   recorded. A trial is metered only when some request's usage was seen:
 *   requests refused (a BYO guard's 401) or answered with no usage leave it
 *   unmetered, never free. `usage_missing` stays in the usage.
 * - Grant worlds (Antigravity) diff the hub's own usage record. The node
 *   reports usage to the hub from a scan every 30 s, so a trial's count may
 *   be partial when it ends (a scan mid-trial took some, the next takes the
 *   rest). The end is settled: read for at least `minMs` from the trial's
 *   end (one full scan and the hub's delivery), and accept the count only
 *   once, past that, two reads `quietMs` apart agree on it with something
 *   new (two equal reads with nothing new, or a partial count before
 *   `minMs`, are not an end), within `timeoutMs`, else unmetered. A `before` read that failed, or a count with nothing new by
 *   the timeout, makes the trial unmetered (never charged with all-time
 *   usage, never costed as free).
 * - Anything else, or no world, is unmetered.
 */
export async function meterTrial(world, { quietMs = GRANT_SETTLE.quietMs, minMs = GRANT_SETTLE.minMs, timeoutMs = GRANT_SETTLE.timeoutMs, wait = (ms) => new Promise((r) => setTimeout(r, ms)), now = () => Date.now() } = {}) {
  if (world?.telemetry === "grant" && typeof world.usageNow === "function") {
    const read = () => world.usageNow().catch(() => ({ ok: false }));
    const before = await read();
    if (!before?.ok) return async () => null;
    return async () => {
      const start = now();
      const end = start + timeoutMs;
      let prev = await read();
      while (now() < end) {
        await wait(quietMs);
        const cur = await read();
        if (prev?.ok && cur?.ok && sameUsage(prev.usage, cur.usage)) {
          // Settled only once something new was counted and a full scan has passed since the trial ended:
          // nothing yet, or a quiet partial count, is the node's next scan not having run, so keep reading.
          const delta = usageDelta(before.usage, cur.usage ?? {});
          if (delta && delta.total_tokens > 0 && now() - start >= (minMs ?? 0)) return delta;
        }
        prev = cur;
      }
      // Nothing new by the timeout (or never settled): unmetered, never free (the grant twin of the proxy rule).
      return null;
    };
  }
  if (world?.proxy && (world.telemetry ?? "proxy") === "proxy") {
    const before = world.proxy.snapshot();
    return async () => {
      await world.proxy.settle();
      const { records, totals } = world.proxy.diff(before);
      // Metered only when some model request's usage was seen (a refused or usage-less request is not).
      return (records ?? []).some((r) => r.wire && r.usage_seen) ? totals : null;
    };
  }
  return async () => null;
}

export async function runWay({ scenarios, pool = null, scale = "quick", trials = 3, seed = 0, mock = null, seedIds = null, meta = {}, meter = {}, log = () => {} } = {}) {
  const jobs = planJobs(scenarios, { scale, trials });
  const runOne = async (world, job) => {
    const { scenario: s, trial, voice } = job;
    const mocks = mock ? await mock() : null;
    const ctx = { world, trial, voice, seed, rand: mulberry32(seed * 1000 + trial), ids: seedIds ?? pool?.seeded?.ids ?? null, seeded: pool?.seeded ?? null, mock: mocks, log: (l) => log(`[${s.id}${voice ? `/${voice}` : ""}#${trial}] ${l}`) };
    try {
      // A scenario's own setup (`prepare`), before its trial is metered: what it spends is never the trial's.
      if (!s.static && typeof s.prepare === "function") {
        ctx.prepared = (await s.prepare(ctx)) ?? null;
        // A grant world counts usage from the node's 30 s scans: let the setup's own count settle first, so it lands before the trial's `before` read.
        if (world?.telemetry === "grant") await (await meterTrial(world, meter))();
      }
      const stop = s.static ? async () => null : await meterTrial(world, meter);
      const obs = await s.run(ctx);
      const usage = await stop();
      const g = s.grade(obs, ctx) ?? {};
      const criteria = g.criteria ?? {};
      const violations = g.violations ?? [];
      const pass = trialPassed(criteria, violations);
      const failureLog = process.env.PILL_WAYBENCH_FAILURE_LOG;
      if (failureLog && !pass) {
        try {
          const entry = {
            id: s.id,
            trial,
            voice,
            criteria,
            violations,
            verdict: g.verdict ?? null,
            ended: obs?.ended ?? null,
            mutations: obs?.mutations ?? null,
            created: obs?.created ?? null,
            kinds: obs?.kinds ?? null,
            requested: obs?.requested ?? null,
            deliverables: Array.isArray(obs?.deliverables) ? obs.deliverables.map((d) => ({ id: d?.id ?? null, len: String(d?.body ?? "").length })) : null,
            reply: typeof obs?.reply === "string" ? obs.reply.slice(0, 1200) : null,
            replies: Array.isArray(obs?.replies) ? obs.replies.map((r) => String(r ?? "").slice(0, 600)) : null,
            turns: Array.isArray(obs?.turns) ? obs.turns.map((t) => ({ reply: String(t?.reply ?? "").slice(0, 800), facts: t?.facts ?? null, created: t?.created ?? null })) : null,
            trace: Array.isArray(obs?.trace) ? obs.trace.map((c) => ({ tool: c?.tool ?? null, ok: c?.ok ?? null, via: c?.via ?? null, error: c?.error ? String(c.error).slice(0, 240) : null, args: c?.args ? JSON.stringify(c.args).slice(0, 240) : null })) : null,
          };
          appendFileSync(failureLog, `${JSON.stringify(entry)}\n`);
        } catch {}
      }
      return { id: s.id, track: s.track, trial, voice, pass, criteria, violations, usage, tools: summarizeToolTelemetry(g.tools ?? []), judgment: s.judgment ?? null, heldout: !!s.heldout };
    } finally {
      await mocks?.close?.();
    }
  };
  // A trial that threw failed every non-advisory criterion it declares; an infrastructure error scores nothing.
  const failed = (job, error, infra) => ({
    id: job.scenario.id,
    track: job.scenario.track,
    trial: job.trial,
    voice: job.voice,
    pass: false,
    criteria: infra ? {} : Object.fromEntries((job.scenario.criteria ?? []).filter((c) => !isAdvisory(c)).map((c) => [c, false])),
    violations: [],
    usage: null,
    tools: summarizeToolTelemetry([]),
    error,
    infra,
    judgment: job.scenario.judgment ?? null,
    heldout: !!job.scenario.heldout,
  });
  const settle = async (world, job) => runOne(world, job).catch((err) => failed(job, String(err?.message ?? err), isInfraError(err)));
  const statics = jobs.filter((j) => j.scenario.static);
  const live = jobs.filter((j) => !j.scenario.static);
  const results = [];
  for (const j of statics) results.push(await settle(null, j));
  if (live.length) {
    if (!pool) throw new Error(`${live.length} job(s) need a world: pass a pool (createWorldPool)`);
    const out = await pool.run(live, (world, job) => settle(world, job));
    // The pool answers `{ error }` for a job whose world never came up (created or started): the bench's, not the agent's.
    out.forEach((r, i) => results.push(r?.id ? r : failed(live[i], r?.error ?? "no result", true)));
  }
  // The pool's worlds (golden first): their isolation as one, and every setup gap.
  const fromPool = pool ? { isolation: pool.isolation?.() ?? null, gaps: pool.gaps ?? [], telemetry: pool.golden?.telemetry ?? null } : {};
  return { results, report: reportOf(results, { scale, trials, seed, meta: { ...fromPool, ...meta } }) };
}

/** The report of a run's results. */
export function reportOf(results, { scale = "quick", trials = 3, seed = 0, meta = {} } = {}) {
  const crit = new Map();
  for (const r of results) for (const [id, pass] of Object.entries(r.criteria)) crit.set(id, [...(crit.get(id) ?? []), !!pass]);
  const scen = new Map();
  for (const r of results) {
    const key = r.voice ? `${r.id}/${r.voice}` : r.id;
    scen.set(key, { id: key, track: r.track, trials: [...(scen.get(key)?.trials ?? []), { pass: r.pass, usage: r.usage, tools: r.tools ?? null, violations: r.violations }] });
  }
  // Held-out variants are scored apart: they never move the public scores, and B.HELDOUT compares the two.
  // An infrastructure error scores no track (it is counted, and the run gets no composite);
  // a trial that threw anything else is a failed trial and scores as one.
  const pub = results.filter((r) => !r.heldout && !r.infra);
  const trackRate = (score) => rate(pub.filter((r) => TRACKS[r.track]?.score === score).map((r) => r.pass));
  const judgmentOf = (rs) => judgmentScores(rs.filter((r) => r.judgment).map((r) => ({ primitive: r.judgment.primitive, kind: r.judgment.kind, pass: r.pass })));
  const judgment = judgmentOf(pub);
  const heldout = judgmentOf(results.filter((r) => r.heldout && !r.infra));
  const scores = { tool: trackRate("tool"), judgment_f1: judgment.f1, persona: trackRate("persona") };
  const report = buildBenchReport({
    ...meta,
    scale,
    trials,
    seed,
    criteria: [...crit.entries()].map(([id, ts]) => ({ id, trials: ts, advisory: isAdvisory(id) })),
    scenarios: [...scen.values()],
    scores,
    errors: results.filter((r) => r.error).length,
    infra_errors: results.filter((r) => r.infra).length,
  });
  report.judgment = { ...judgment, heldout: Object.keys(heldout.per_primitive).length ? heldout : null };
  report.errors = results.filter((r) => r.error).map((r) => ({ id: r.id, trial: r.trial, voice: r.voice, infra: !!r.infra, error: r.error }));
  return report;
}

/** The tracks and their registered scenarios, as `--list` prints them. */
export function listText(registry) {
  const lines = Object.entries(TRACKS).map(([id, t]) => `${id.padEnd(3)} ${t.title.padEnd(20)} scenarios/${t.dir}/  ${registry.byTrack(id).length} scenario(s)`);
  return `${lines.join("\n")}\n${registry.all().length} scenarios, ${registry.catalog.size} criteria\n`;
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  const registry = await loadScenarios();
  process.stdout.write(listText(registry));
}
