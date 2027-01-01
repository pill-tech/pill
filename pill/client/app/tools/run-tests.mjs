#!/usr/bin/env node
// Runs the web app's test files (test/*.test.mjs, and the src/**/*.test.mjs
// none of those imports) in three passes: those that drive no browser and start
// no hub (tools/list-unit-tests.mjs picks them)
// side by side; then, one at a time, those of them that read the clock, whose
// budgets (`assert.ok(ms < 50)`) a busy machine would fail; then the rest,
// which share Chrome and a hub's memory, one at a time as ever. Each pass runs
// whatever the ones before it did, so one run says everything that is red; any
// red fails it. Nothing is retried.
//
//   node tools/run-tests.mjs [unit|browser] [--shard K/N]
//
// runs the first two, or the last (default: all); with --shard the K-th of N
// parts of their files (test-shard.mjs: each file is in exactly one).
//
// It tests the dist/ that is there: `npm test` builds one first, `npm run
// test:built` only when the one there is not of these sources (built-dist.mjs).
// PILL_APP_UNIT_CONCURRENCY sets how many unit files run at once.
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { availableParallelism, tmpdir, totalmem } from "node:os";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { classify, lex } from "./list-unit-tests.mjs";
import { runDirectly } from "./run-directly.mjs";
import { parseShard, shardPasses } from "./test-shard.mjs";

const SELF = fileURLToPath(import.meta.url);
const APP = resolve(dirname(SELF), "..");
const GiB = 1024 ** 3;

/** How many unit files at once: half the CPUs, as each file's own process keeps more than one busy, and one per GiB. */
export function unitConcurrency({ cpus = availableParallelism(), memory = memoryLimit(), env = process.env } = {}) {
  const asked = env.PILL_APP_UNIT_CONCURRENCY;
  if (asked) {
    if (!/^[1-9]\d{0,3}$/.test(asked)) throw new Error(`PILL_APP_UNIT_CONCURRENCY is a whole number from 1, not ${asked}`);
    return Number(asked);
  }
  return Math.max(1, Math.min(Math.floor(cpus / 2), Math.floor(memory / GiB)));
}

/** The machine's memory, or the container's limit when lower. */
function memoryLimit() {
  const held = process.constrainedMemory?.() ?? 0;
  return held > 0 ? Math.min(held, totalmem()) : totalmem();
}

/**
 * The longest files, half the unit files' time between them, first in the side-by-side pass so none is left running
 * alone at its end. They read the clock too, but hold nothing to a time a busy machine would miss: a date, a wait's
 * deadline, or (office-calc-po2b) the product's own 5 s. A file that gets a tight limit of its own leaves this list.
 */
export const LONG = ["office-calc-po2b", "drafts-journal", "virtual", "integrations-remote-mcp-oauth", "unified-back-nav", "stock-views-design-creative"].map((n) => `test/${n}.test.mjs`);

/** The browser files full-chrome-tests.mjs runs again in a full Chrome. Kept here: a test that imports that tool is a browser test itself. */
export const FULL_CHROME = ["phone-root-back", "swipe-back-fidelity", "swipe-back-parity"].map((n) => `test/${n}-browser.test.mjs`);

/** Whether a test's code (not its comments or strings) reads the real clock, so may hold what it tests to a time. */
export const readsClock = (src) => /\b(?:inTime\s*\(|performance\s*\.\s*now\b|Date\s*\.\s*now\b|process\s*\.\s*(?:hrtime|cpuUsage)\b)/.test(lex(src).code);

/** The passes to run: every test file in exactly one of the three. */
export function passes(which, { unit, excluded }, concurrency, timed = (file) => readsClock(readFileSync(join(APP, file), "utf8"))) {
  const long = LONG.filter((f) => unit.includes(f));
  const clocked = new Set(unit.filter((f) => !long.includes(f) && timed(f)));
  const all = [
    { name: "unit", of: "unit", files: [...long, ...unit.filter((f) => !clocked.has(f) && !long.includes(f))], concurrency },
    { name: "unit (timed)", of: "unit", files: [...clocked], concurrency: 1 },
    { name: "browser", of: "browser", files: excluded.map((e) => e.file), concurrency: 1 },
  ];
  return which ? all.filter((p) => p.of === which) : all;
}

/** As a node:test reporter: a line for each test that failed itself (not for a test one inside it failed), with its file. */
export default async function* failures(source) {
  for await (const { type, data } of source) {
    if (type !== "test:fail" || data.details?.error?.failureType === "subtestsFailed") continue;
    if (data.skip !== undefined || data.todo !== undefined) continue;
    yield `${data.file ? relative(APP, data.file) : "?"}: ${data.name}\n`;
  }
}

/** Runs each pass whatever the ones before it did, then says last what failed, so the end of a long log names it. */
export function runPasses(list) {
  const scratch = mkdtempSync(join(tmpdir(), "pill-app-tests-"));
  let results;
  try {
    results = list.map((p) => run(p, scratch));
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
  for (const r of results) {
    for (const n of r.names.slice(0, 40)) console.log(`run-tests: FAILED ${n}`);
    if (r.names.length > 40) console.log(`run-tests: and ${r.names.length - 40} more failed`);
    console.log(`run-tests: ${r.name} ${r.ok ? "passed" : `FAILED (${r.how})`} in ${r.seconds}s`);
  }
  return results.every((r) => r.ok);
}

function run({ name, files, concurrency }, scratch) {
  if (files.length === 0) throw new Error(`no ${name} test files found`);
  console.log(`run-tests: ${name}: ${files.length} files, ${concurrency} at a time`);
  const failed = join(scratch, `${name}.failed`);
  const env = { ...process.env, PILL_DSF_STRICT: process.env.PILL_DSF_STRICT || "1" };
  // Set, node takes this for a test file's own process and runs nothing.
  delete env.NODE_TEST_CONTEXT;
  const began = Date.now();
  const args = ["--test", `--test-concurrency=${concurrency}`, "--test-timeout=180000", "--test-reporter=spec", "--test-reporter-destination=stdout", `--test-reporter=${SELF}`, `--test-reporter-destination=${failed}`];
  const { status, signal, error } = spawnSync(process.execPath, [...args, ...files], { cwd: APP, env, stdio: "inherit" });
  if (error) throw error;
  let names = [];
  try {
    names = readFileSync(failed, "utf8").split("\n").filter(Boolean);
  } catch {}
  return { name, ok: status === 0, how: signal ?? `exit ${status}`, names, seconds: Math.round((Date.now() - began) / 1000) };
}

if (runDirectly(import.meta.url)) {
  const args = process.argv.slice(2);
  const which = args[0] === "unit" || args[0] === "browser" ? args.shift() : undefined;
  if (args.length && (args[0] !== "--shard" || args.length > 2)) {
    console.error("usage: node tools/run-tests.mjs [unit|browser] [--shard K/N]");
    process.exit(2);
  }
  // What is wrong with the shard asked for is said in a line; any other error, as classify()'s, is thrown whole, stack and cause.
  const asked = (what) => {
    try {
      return what();
    } catch (e) {
      console.error(`run-tests: ${e.message}`);
      process.exit(2);
    }
  };
  const shard = args.length ? asked(() => parseShard(args[1])) : null;
  let list = passes(which, classify(), unitConcurrency());
  if (shard) {
    const count = (ps) => ps.reduce((sum, p) => sum + p.files.length, 0);
    const all = count(list);
    list = asked(() => shardPasses(list, shard));
    console.log(`run-tests: shard ${shard.k}/${shard.n}: ${count(list)} of ${all} files`);
  }
  process.exit(runPasses(list) ? 0 : 1);
}
