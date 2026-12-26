#!/usr/bin/env node
// WayBench's command line: lists, runs and compares WayBench runs.
//
// A run builds one golden world (an isolated pill-hub with its bundled
// pill-node and gateway, ../kit/world.mjs), seeds it (../kit/seed.mjs),
// snapshots it, and runs every selected scenario in a fresh world restored
// from that snapshot (`--concurrency` at once), with local mock services
// (../kit/mock-integrations.mjs) per job. It writes `report.json` and
// `scorecard.md` to `--out`. Static checks (A1.COVERAGE, A2.FAMILY_TWICE)
// need no world: `--static-only` runs them alone.
//
// A full, unfiltered run also grades A1.INVOKED: every tool coverage.json
// maps had at least one successful call somewhere in the run.
//
// `--suite` picks the scenarios: `core` (the default) is WayBench itself,
// `f5` the Foundations F5 scenarios alone (Tracks B and C, no A1.INVOKED),
// `all` both. A report of any but `core` says so (`suite_profile`).
//
// Tracks B and C read replies through the fact extractor (extractor/): a run
// that picks a live B or C scenario sets it up before any world boots, and
// stops (exit 2) when it is off or misconfigured. Track A and static runs
// never need it. Every report carries the extractor's hash
// (`extractor_hash`), and the panel (`extractor_panel`) when B or C ran.
// Held-out variants (`*.private.mjs`, graders/heldout.mjs) load from
// way/heldout/, or from `--heldout <dir>`.
//
//   node pill/e2e/way-bench.mjs --hub <pill-hub> --node <pill-node> \
//     [--router <url> | --byo] [--harness codex=gpt-6-luna | --harness codex --model gpt-6-luna] \
//     [--suite core|f5|all] [--scale quick|full] [--trials N] [--only A1,A2.CH01.outcome-lifecycle] \
//     [--surface tiered|full] [--concurrency N] [--seed N] [--out <dir>] \
//     [--heldout <dir>] [--keep] [--turn-ms 180000]
//   node pill/e2e/way-bench.mjs --static-only
//   node pill/e2e/way-bench.mjs --list [--suite core|f5|all]
//   node pill/e2e/way-bench.mjs --compare <baseline.json> <current.json>
//   node pill/e2e/way-bench.mjs --leaderboard [results-dir]

import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { DEFAULT_HARNESS, DEFAULT_ROUTER, SURFACES, createWorldPool, parseHarness } from "../kit/world.mjs";
import { applySeed, goldenFixture } from "../kit/seed.mjs";
import { createMockIntegrations } from "../kit/mock-integrations.mjs";
import { RESULTS_DIR, pairedCostCompare, renderBenchCompare, renderBenchScorecard, writeLeaderboard } from "../kit/report.mjs";
import { SCALES, SUITES, TRACKS, createRegistry, listText, loadScenarios, runWay, selectForScale } from "./runner.mjs";
import { invokedCheck, loadCoverage } from "./coverage.mjs";
import { EXTRACTOR_HASH, sharedExtractor } from "./extractor/index.mjs";
import { loadHeldout } from "./graders/heldout.mjs";

const here = dirname(fileURLToPath(import.meta.url));

export const USAGE = `usage:
  way-bench --hub <pill-hub> --node <pill-node> [--router <url> | --byo] [--harness <id=model> | --harness <id> --model <model>]
            [--suite core|f5|all] [--scale quick|full] [--trials N] [--only <ids or tracks>] [--surface tiered|full] [--concurrency N]
            [--seed N] [--out <dir>] [--heldout <dir>] [--keep] [--turn-ms <ms>]
  way-bench --static-only [--out <dir>]
  way-bench --list [--suite core|f5|all]
  way-bench --compare <baseline.json> <current.json>
  way-bench --leaderboard [results-dir]`;

const VALUE = new Set(["hub", "node", "router", "harness", "model", "suite", "scale", "trials", "only", "surface", "concurrency", "seed", "out", "heldout", "turn-ms"]);
const BOOLEAN = new Set(["byo", "list", "static-only", "keep", "help"]);

/** A whole number at least `least`, or a refusal naming the flag. */
const whole = (name, v, least) => {
  const n = Number(v);
  if (!Number.isInteger(n) || n < least) throw new Error(`--${name} wants a whole number of at least ${least}: ${v}`);
  return n;
};

/** The command line as options, or a refusal naming what is wrong. */
export function parseArgs(argv) {
  const o = { hub: null, node: null, router: DEFAULT_ROUTER, harness: DEFAULT_HARNESS, model: null, byo: false, suite: "core", scale: "quick", trials: 3, only: null, surface: "tiered", concurrency: 4, seed: 0, out: null, heldout: null, keep: false, turnMs: 180_000, list: false, staticOnly: false, compare: null, leaderboard: null, help: false };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (!a.startsWith("--")) throw new Error(`unexpected argument: ${a}`);
    const name = a.slice(2);
    if (name === "compare") {
      const [b, c] = [argv[i + 1], argv[i + 2]];
      if (!b || !c || b.startsWith("--") || c.startsWith("--")) throw new Error("--compare takes <baseline.json> <current.json>");
      o.compare = [b, c];
      i += 2;
      continue;
    }
    if (name === "leaderboard") {
      const d = argv[i + 1];
      o.leaderboard = d && !d.startsWith("--") ? (i++, d) : RESULTS_DIR;
      continue;
    }
    if (BOOLEAN.has(name)) {
      o[name === "static-only" ? "staticOnly" : name] = true;
      continue;
    }
    if (!VALUE.has(name)) throw new Error(`unknown flag --${name}`);
    const v = argv[i + 1];
    if (v === undefined || v.startsWith("--")) throw new Error(`--${name} needs a value`);
    i++;
    if (name === "trials") o.trials = whole(name, v, 1);
    else if (name === "concurrency") o.concurrency = whole(name, v, 1);
    else if (name === "seed") o.seed = whole(name, v, 0);
    else if (name === "turn-ms") o.turnMs = whole(name, v, 1);
    else if (name === "only") o.only = v.split(",").map((s) => s.trim()).filter(Boolean);
    else o[name] = v;
  }
  o.router = String(o.router).replace(/\/$/, "");
  if (o.byo && argv.includes("--router")) throw new Error("--byo and --router are exclusive: --byo goes straight to the provider on your own key");
  if (o.model) {
    if (String(o.harness).includes("=")) throw new Error("--model goes with a bare --harness id (codex), not --harness id=model");
    o.harness = `${o.harness}=${o.model}`;
  }
  if (!SUITES.includes(o.suite)) throw new Error(`--suite is ${SUITES.join(", ")}: ${o.suite}`);
  if (o.help || o.list || o.compare || o.leaderboard) return o;
  if (!SCALES.includes(o.scale)) throw new Error(`--scale is quick or full: ${o.scale}`);
  if (!SURFACES.includes(o.surface)) throw new Error(`--surface is ${SURFACES.join(" or ")}: ${o.surface}`);
  if (o.heldout && !existsSync(o.heldout)) throw new Error(`--heldout: no such folder ${o.heldout}`);
  if (o.staticOnly) return o;
  parseHarness(o.harness);
  if (!o.hub || !o.node) throw new Error("--hub <pill-hub> and --node <pill-node> are required (or --static-only, --list, --compare, --leaderboard)");
  return o;
}

/**
 * Loads the held-out variants from `dir` (graders/heldout.mjs `loadHeldout`:
 * only `*.private.mjs` files, every scenario in them marked `heldout`) into
 * `registry`. Answers how many were added.
 */
export async function addHeldout(registry, dir) {
  return loadHeldout(registry, { dir: resolve(dir) });
}

/**
 * Loads the held-out variants (`loadHeldout`'s `opts`) of a suite into
 * `registry`: a private F5 pair (`B.HELDOUT.F5_nn`) never runs in `core`,
 * nor a core one in `f5`. Answers how many were added.
 */
export async function addSuiteHeldout(registry, suite, opts = {}) {
  const found = createRegistry(registry.catalog);
  await loadHeldout(found, opts);
  const own = found.all().filter((s) => suite === "all" || s.id.startsWith("B.HELDOUT.F5_") === (suite === "f5"));
  registry.add(own);
  return own.length;
}

/** Whether `scenarios` hold a live Track B or C scenario: those read replies through the fact extractor. */
export const needsExtractor = (scenarios) => scenarios.some((s) => !s.static && (s.track === "B" || s.track === "C"));

/**
 * The fact extractor a run with live Track B/C scenarios needs, set up
 * before any world boots: answers it, or throws (a refusal naming the
 * setting) when it is off or misconfigured.
 */
export function extractorFor(env = process.env, make = sharedExtractor) {
  let ex;
  try {
    ex = make(env);
  } catch (e) {
    throw new Error(`Tracks B and C need the fact extractor, and it is misconfigured: ${String(e?.message ?? e).slice(0, 400)}`);
  }
  if (!ex) throw new Error("Tracks B and C need the fact extractor, and PILL_BENCH_EXTRACTOR is off: set it up, or run Track A alone (--only A1,A2,A3) or --static-only");
  return ex;
}

/** The selection a run makes: the scale's, of `--only` when given; `--static-only` keeps the static checks alone. */
export function selection(registry, o) {
  const all = registry.all();
  if (o.staticOnly) return all.filter((s) => s.static && (!o.only?.length || o.only.includes(s.id) || o.only.includes(s.track)));
  return selectForScale(all, { scale: o.scale, seed: o.seed, only: o.only });
}

/** Why a selection came out empty, for the person who asked for it: the suite that holds what `--only` named, when another does. */
export async function emptySelection(o) {
  const what = o.only?.length ? `--only ${o.only.join(",")}` : o.staticOnly ? "--static-only" : "this run";
  const at = { ...o, suite: "all" };
  const elsewhere = o.suite === "all" ? [] : selection(await loadScenarios({ suite: at.suite }), at);
  const hint = elsewhere.length ? `; --suite ${o.suite === "core" ? "f5" : "core"} has ${elsewhere.length}` : "; --list shows what there is";
  return `${what} matches no scenario in --suite ${o.suite}${hint}`;
}

/**
 * Wraps each scenario's grade to keep the calls it saw, for A1.INVOKED (the
 * runner keeps only their summary). Answers the wrapped scenarios and the
 * list the calls go into.
 */
export function recordCalls(scenarios) {
  const calls = [];
  const wrapped = scenarios.map((s) => ({
    ...s,
    grade(obs, ctx) {
      const g = s.grade(obs, ctx) ?? {};
      for (const c of g.tools ?? []) calls.push({ tool: c.tool, ok: c.ok, args: c.args });
      return g;
    },
  }));
  return { scenarios: wrapped, calls };
}

/** A live run's report names the model record its harness ran on (`--compare`'s record model check); a static run has none. */
export function stampRecordModel(report, { staticOnly = false, harness }) {
  if (!staticOnly) report.record_model = parseHarness(harness).modelName;
  return report;
}

/**
 * A1.INVOKED into a report: graded only on a full, unfiltered run (every
 * mapped tool had its chance); else said not graded. Its criterion is one
 * trial, the run's.
 */
export function withInvoked(report, { calls, coverage, graded, harness = null, surface = null }) {
  if (!graded) {
    report.coverage = { invoked: null, why: "A1.INVOKED is graded on a full, unfiltered run only" };
    return report;
  }
  const r = invokedCheck({ coverage, calls, harness, surface });
  report.coverage = { invoked: r };
  report.criteria = [...(report.criteria ?? []).filter((c) => c.id !== "A1.INVOKED"), { id: "A1.INVOKED", track: "A1", advisory: false, trials: [r.pass], passed: r.pass ? 1 : 0, pass_at_k: { 1: r.pass ? 1 : 0 }, pass_pow_k: { 1: r.pass ? 1 : 0 } }];
  return report;
}

/** The commit of the Pill tree the bench runs from, or null. */
function pillCommit() {
  const r = spawnSync("git", ["rev-parse", "HEAD"], { cwd: here, encoding: "utf8" });
  return r.status === 0 ? r.stdout.trim() || null : null;
}

/** The default output folder: a timestamped folder under `outRoot`. */
export function defaultOut(outRoot = join(here, "..", "out", "way")) {
  return join(outRoot, new Date().toISOString().replace(/[:.]/g, "-"));
}

/** The track list with the scale's selection counts. */
export function listWithScale(registry, o = { scale: "quick", seed: 0 }) {
  const picked = selectForScale(registry.all(), { scale: o.scale, seed: o.seed });
  const byTrack = Object.keys(TRACKS).map((t) => `${t}: ${picked.filter((s) => s.track === t).length}`).join(", ");
  return `${listText(registry)}${o.scale} scale picks ${picked.length} (${byTrack})\n`;
}

/**
 * Runs the CLI; answers its exit code (0 ok; 1 a failed run, static check,
 * isolation, or A1.INVOKED on a full unfiltered run; 2 a bad command line,
 * a selection of no scenario,
 * a --heldout folder with no *.private.mjs variants, or live Track B/C
 * scenarios with no working fact extractor). `env`,
 * `extractor` and `createPool` are the environment, the extractor maker and
 * the world pool maker (tests swap them).
 */
export async function main(argv, { outRoot, env = process.env, extractor: makeExtractor = sharedExtractor, createPool = createWorldPool } = {}) {
  let o;
  try {
    o = parseArgs(argv);
  } catch (err) {
    console.error(`${err.message}\n${USAGE}`);
    return 2;
  }
  if (o.help) {
    console.log(USAGE);
    return 0;
  }
  if (o.compare) {
    const [b, c] = o.compare.map((p) => JSON.parse(readFileSync(p, "utf8")));
    const diff = pairedCostCompare(b, c);
    process.stdout.write(renderBenchCompare(diff));
    return 0;
  }
  if (o.leaderboard) {
    writeLeaderboard(o.leaderboard);
    console.error(`wrote ${join(o.leaderboard, "LEADERBOARD.md")}`);
    return 0;
  }
  const registry = await loadScenarios({ suite: o.suite });
  // An explicit --heldout folder must hold private variants: one that loads none would score held-out as not run.
  const held = await addSuiteHeldout(registry, o.suite, o.heldout ? { dir: resolve(o.heldout) } : {});
  if (o.heldout && held === 0) {
    console.error(`waybench: --heldout ${o.heldout} holds no held-out variants for --suite ${o.suite}: only *.private.mjs files load (graders/heldout.mjs)`);
    return 2;
  }
  if (held > 0) console.error(`waybench: ${held} held-out variant(s) loaded`);
  if (o.list) {
    process.stdout.write(listWithScale(registry, o));
    return 0;
  }

  const picked = selection(registry, o);
  // Nothing to run is a mistyped command line, never a clean run.
  if (!picked.length) {
    console.error(`waybench: ${await emptySelection(o)}`);
    return 2;
  }
  // Fail before any world boots: live Tracks B/C cannot be graded without the extractor.
  let ex = null;
  if (!o.staticOnly && needsExtractor(picked)) {
    try {
      ex = extractorFor(env, makeExtractor);
    } catch (err) {
      console.error(`waybench: ${err.message}`);
      return 2;
    }
  }
  const out = o.out ? resolve(o.out) : o.staticOnly ? null : resolve(defaultOut(outRoot));
  if (out) mkdirSync(out, { recursive: true });
  const { scenarios, calls } = recordCalls(picked);
  const meta = { suite: "waybench", pill_commit: pillCommit(), harness: o.staticOnly ? null : parseHarness(o.harness).id, model: o.staticOnly ? null : parseHarness(o.harness).model, surface: o.surface, extractor_hash: ex?.hash ?? EXTRACTOR_HASH, started: new Date().toISOString() };
  let pool = null;
  let report = null;
  let failed = false;
  try {
    if (!o.staticOnly) {
      pool = await createPool({ size: o.concurrency, hub: o.hub, node: o.node, router: o.router, byo: o.byo, surface: o.surface, harness: o.harness, keep: o.keep, turnMs: o.turnMs, out, seed: (world) => applySeed(world, goldenFixture()) });
    }
    const run = await runWay({ scenarios, pool, scale: o.scale, trials: o.trials, seed: o.seed, mock: o.staticOnly ? null : () => createMockIntegrations(), meta: { ...meta, finished: null }, log: (l) => console.error(l) });
    report = withInvoked(run.report, { calls, coverage: loadCoverage(), graded: !o.staticOnly && o.scale === "full" && !o.only?.length && o.suite !== "f5", harness: meta.harness, surface: o.surface });
    report.finished = new Date().toISOString();
    if (ex) report.extractor_panel = ex.panel ?? null;
    // The report's builder is the core suite's and keeps only the fields it knows; a static core report stays as it was.
    if (o.suite !== "core") report.suite_profile = o.suite;
    stampRecordModel(report, o);
    if (o.staticOnly) {
      for (const r of run.results) console.error(`${r.pass ? "PASS" : "FAIL"} ${r.id}${r.error ? `: ${r.error}` : ""}`);
      failed = run.results.length === 0 || run.results.some((r) => !r.pass);
    } else {
      // A full, unfiltered run fails when a mapped tool was never invoked (A1.INVOKED), as an isolation breach does.
      failed = (!!report.isolation && report.isolation.pass === false) || report.coverage?.invoked?.pass === false;
      if (report.coverage?.invoked?.pass === false) console.error(`waybench: A1.INVOKED failed: never invoked ${report.coverage.invoked.never.join(", ")}`);
    }
  } catch (err) {
    failed = true;
    console.error(`waybench: ${String(err?.message ?? err).slice(0, 800)}`);
  } finally {
    pool?.close?.();
  }
  if (report && out) {
    writeFileSync(join(out, "report.json"), JSON.stringify(report, null, 2));
    writeFileSync(join(out, "scorecard.md"), renderBenchScorecard(report));
    console.error(`waybench: ${join(out, "scorecard.md")}`);
  }
  return failed ? 1 : 0;
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  main(process.argv.slice(2)).then((code) => process.exit(code));
}
