// A folder of the demo's workspace with routines worth looking at, for the pictures of Routines
// (routines-ux-shots.mjs): one project with every kind and every state (failing, stopped, on test, waiting, paused), a
// few elsewhere, and ten days of runs behind them.
//
// The routines and their threads are made by the hub's own program. The hub dates a run as it happens, so the history is
// written into the record of the copy each picture is taken on, before its hub starts, as the rows it would have written
// itself: dated from then, so "9 min ago" reads the same in every picture.
//
//   node test/routines-ux-seed.mjs <folder>            seeds <folder> (a new or an empty one)
//   node test/routines-ux-seed.mjs --serve <demo args> openApp's `demoScript`: the demo on a copy of $ROUTINES_SEED

import { spawn } from "node:child_process";
import { cpSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { fileURLToPath } from "node:url";
import { cmd, rows } from "./deliverables-seed.mjs";
import { hubGone, hubPid } from "./hub-pid.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const DEMO = resolve(here, "../demo/run.mjs");
const J = JSON.stringify;
const MIN = 60_000;
const HOUR = 60 * MIN;
const DAY = 24 * HOUR;

// ------------------------------------------------------------------------------------------------ the routines

const bash = (content) => ({ kind: "inline", interpreter: "bash", content });
const INVOICE_CHECK = `#!/usr/bin/env bash
set -euo pipefail
# Goes ahead only when last night's invoice run left errors.
psql "$BILLING_DB" --no-align --tuples-only \\
  --command "select id, customer, error from invoice_runs
             where run_date = current_date and error is not null"`;
const BACKUP = `#!/usr/bin/env bash
set -euo pipefail
latest=$(restic snapshots --latest 1 --json | jq -r '.[0].time')
echo "Newest snapshot: $latest"
restic check --read-data-subset=5%`;
const QUEUE_CHECK = `#!/usr/bin/env bash
depth=$(curl -fsS https://queue.example.com/depth | jq .waiting)
[ "$depth" -gt 200 ] && echo "$depth jobs are waiting"`;
const DEPLOY_WATCH = `#!/usr/bin/env bash
journalctl --follow --unit gateway --output cat | grep --line-buffered -E 'rollout|failed'`;

/** Routines of the first project, each with its state and its runs (`h`: hours ago). */
const PROJECT = (where) => [
  {
    name: "Invoice run check",
    when: { kind: "at", at: { times: [480], days: ["mon", "tue", "wed", "thu", "fri", "sat", "sun"] } },
    gate: { script: bash(INVOICE_CHECK), env_keys: ["BILLING_DB"], ...where },
    does: { kind: "turn", text: "Go through the invoices that failed last night. For each one say what went wrong, whether the customer was charged, and what puts it right. File a task for anything that needs a change in the billing engine.", to: { kind: "new_thread" } },
    failures: 2,
    runs: "daily 08:00: failed-gate failed-gate ok skip ok skip skip ok ok ok",
    error: "the gate exited with code 2: psql: error: connection to server at \"billing-db.example.com\", port 5432 failed: timeout expired",
    ok: "Two invoices failed on an expired card",
  },
  {
    name: "Backup freshness",
    when: { kind: "every", interval: 6 * HOUR },
    does: { kind: "script", script: bash(BACKUP), env_keys: ["RESTIC_PASSWORD"], on_error: { prompt: "The nightly backup check failed. Find out why and say what is at risk." }, ...where },
    state: "off",
    failures: 3,
    runs: "every 6: failed-script failed-script failed-script script script script script script script script",
    error: "the script exited with code 1: Fatal: unable to open repository at s3:backups.example.com/cobalt: context deadline exceeded",
    ok: "Newest snapshot: 02:14",
  },
  { name: "Dependency audit", when: { kind: "at", at: { times: [600], days: ["mon"] } }, does: { kind: "turn", text: "Audit the dependencies for known issues and list what to upgrade first.", to: { kind: "new_thread" } }, state: "test", runs: "daily 10:00: test ok", ok: "Three packages need an upgrade" },
  { name: "Release readiness", when: { kind: "at", at: { times: [540], days: ["mon", "tue", "wed", "thu", "fri"] } }, does: { kind: "turn", text: "Say what still blocks the release: open tasks, failing checks, changes without a review.", to: { kind: "new_thread" } }, runs: "daily 09:00: ok ok ok ok ok ok ok ok ok ok", ok: "Two tasks still block the release" },
  { name: "Queue depth alert", when: { kind: "every", interval: 15 * MIN }, gate: { script: bash(QUEUE_CHECK), ...where }, does: { kind: "turn", text: "The queue is filling up. Find which job type is behind and whether it clears by itself.", to: { kind: "same_thread" } }, runs: "every 0.25: skip skip skip skip skip ok skip skip skip skip", ok: "312 jobs were waiting on image resizes", skips: 41 },
  { name: "Triage new tasks", when: { kind: "on", event: "item.filed", filter: { labels: ["bug"] }, coalesce: true }, does: { kind: "turn", text: "Read the new task. Set who it is for and what it blocks.", to: { kind: "same_thread" } }, runs: "every 5: ok ok ok ok ok ok ok ok ok ok", event: "item.filed", ok: "Sorted three new tasks" },
  { name: "Changelog drafts", when: { kind: "on", event: "item.closed", coalesce: true }, does: { kind: "turn", text: "Write one line for the changelog when the closed task changed something people see.", to: { kind: "same_thread" } }, runs: "every 9: ok ok ok ok ok ok", event: "item.closed", ok: "One line added" },
  { name: "Gateway rollouts", when: { kind: "watch", script: bash(DEPLOY_WATCH), ...where, coalesce: true }, does: { kind: "turn", text: "Say whether the rollout went through, and roll back if it did not.", to: { kind: "new_thread" } }, runs: "every 17: ok ok ok ok", event: "watch", ok: "Rollout finished in 4 min", watch: "running" },
  { name: "Weekly cost report", when: { kind: "at", at: { times: [960], days: ["fri"] } }, does: { kind: "turn", text: "Break down last week's cloud spend by team and flag anything up more than 10%.", to: { kind: "new_task" } }, runs: "daily 16:00: ok", ok: "Filed the cost report" },
  { name: "Load test on staging", when: { kind: "manual" }, does: { kind: "turn", text: "Run the load test on staging and compare it with last time.", to: { kind: "new_thread" } }, runs: "every 70: ok ok", asked: true, ok: "P95 is 12% lower than last time" },
  { name: "Old metrics export", when: { kind: "every", interval: DAY }, does: { kind: "turn", text: "Export yesterday's metrics to the old dashboard.", to: { kind: "same_thread" } }, state: "off", runs: "daily 05:00: ok ok ok", ago: 9, ok: "Exported" },
];
const ELSEWHERE = [
  { project: "Billing Engine", name: "Payout reconciliation", when: { kind: "at", at: { times: [390], days: [] } }, does: { kind: "turn", text: "Reconcile yesterday's payouts against the bank files and list anything unmatched.", to: { kind: "new_thread" } }, runs: "daily 06:30: ok ok ok ok", ok: "Everything matched" },
  { project: "Design System", name: "Contrast sweep", when: { kind: "at", at: { times: [660], days: ["wed"] } }, does: { kind: "turn", text: "Check every component's contrast in Dark and Light.", to: { kind: "new_task" } }, runs: "daily 11:00: failed-dispatch ok", error: "the run had nowhere to go: no machine that serves the project is connected", failures: 1, ok: "No findings" },
  { project: null, name: "Morning summary", when: { kind: "at", at: { times: [465], days: ["mon", "tue", "wed", "thu", "fri"] } }, does: { kind: "turn", text: "Sum up what changed overnight and what needs me.", to: { kind: "same_thread" } }, runs: "daily 07:45: ok ok ok ok ok ok", ok: "Four things need you" },
  { project: null, name: "Flat listings", when: { kind: "every", interval: 2 * HOUR }, does: { kind: "turn", text: "Look for new two-bedroom flats near the office and send me the good ones.", to: { kind: "same_thread" } }, runs: "every 2: ok ok ok ok ok ok ok", ok: "One new flat worth a look" },
];

// ------------------------------------------------------------------------------------------------ the runs

const ALPHA = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/** An id as the record makes one: the time first, so they sort as they were made. */
function ulid(prefix, at, n) {
  let t = "";
  for (let i = 0, x = at; i < 10; i++, x = Math.floor(x / 32)) t = ALPHA[x % 32] + t;
  let tail = "";
  for (let i = 0, x = n * 7919 + 13; i < 16; i++, x = (x * 1103515245 + 12345) % 2147483648) tail += ALPHA[x % 32];
  return `${prefix}_${t}${tail}`;
}

/** When each of a routine's runs began, newest first, from its `runs` words: "daily 08:00: …" (on the days it runs), "every 6: …" (hours). */
function starts(words, n, now, ago = 0, days = []) {
  const m = /^(daily (\d+):(\d+)|every ([\d.]+)): /.exec(words);
  if (m[4]) return Array.from({ length: n }, (_, i) => now - (i + 0.4) * Number(m[4]) * HOUR);
  const d = new Date(now);
  d.setHours(Number(m[2]), Number(m[3]), 0, 0);
  let first = d.getTime() - ago * DAY;
  if (first > now) first -= DAY;
  const on = (at) => !days.length || days.includes(["sun", "mon", "tue", "wed", "thu", "fri", "sat"][new Date(at).getDay()]);
  const out = [];
  for (let at = first; out.length < n; at -= DAY) if (on(at)) out.push(at);
  return out;
}

function runRows(spec, routine, rev, now, at = null) {
  const kinds = spec.runs.slice(spec.runs.indexOf(": ") + 2).split(" ");
  at ??= starts(spec.runs, kinds.length, now, spec.ago, spec.when.at?.days);
  return kinds.map((kind, i) => {
    const started = Math.round(at[i]);
    const [what, stage] = kind.split("-");
    const gate = spec.gate ? 640 + i * 37 : 0;
    const took = what === "script" || stage === "script" ? 41_000 + i * 3_100 : stage === "gate" ? 30_000 : gate + 90;
    const base = { id: ulid("run", started, i + routine.charCodeAt(12) * 31), routine, started, ended: started + took, counts: { looked_at: 0, filed: 0, joined: 0, skipped: 0 }, summary: "", error: null, items: [], rev, created_rev: rev };
    if (spec.asked) base.asked = true;
    if (spec.event) base.trigger = { event: spec.event, payloads: [spec.event === "watch" ? "rollout finished: gateway 4 of 4 up" : J({ title: "Retry the export when the bank answers late" })], ...(i % 3 === 0 ? { coalesced: 2 } : {}) };
    if (what === "ok") return { ...base, result: "ok", outcome: { kind: "triggered" }, summary: spec.ok, ...(spec.gate ? { gate_output: "2 rows" } : {}) };
    if (what === "script") return { ...base, result: "ok", outcome: { kind: "script_ok", duration_ms: took, summary: spec.ok } };
    if (what === "skip") return { ...base, result: "skipped", outcome: { kind: "skipped", gate_ms: gate, reason: "nothing new" } };
    if (what === "test") return { ...base, result: "test", summary: "a test run: it would have woken Hive" };
    return { ...base, result: "failed", error: spec.error, outcome: { kind: "error", stage, message: spec.error } };
  });
}

// ------------------------------------------------------------------------------------------------ the folder

/** The demo's own program on `dir`: `line` is called with each line it says; stopped by `stop()`. */
function demo(dir, args, line) {
  const p = spawn(process.execPath, [DEMO, "--port", "0", "--dir", dir, ...args], { stdio: ["ignore", "pipe", "inherit"] });
  let text = "";
  p.stdout.on("data", (d) => {
    text += d;
    const parts = text.split("\n");
    text = parts.pop();
    for (const l of parts) line(l);
  });
  return { stop: () => new Promise((res) => (p.once("exit", res), p.kill("SIGTERM"))), gone: new Promise((res) => p.once("exit", res)) };
}

const recordOf = (dir) => join(dir, "hub", "record.db");

/** What a hub works out for itself as it starts (a watcher's health), said again once it is up. */
function restate(dir, watching) {
  const db = new DatabaseSync(recordOf(dir));
  db.exec("PRAGMA busy_timeout = 5000");
  for (const [id, watch] of Object.entries(watching)) {
    const row = db.prepare("SELECT body FROM r_routine WHERE id = ?").get(id);
    if (row) db.prepare("UPDATE r_routine SET body = ? WHERE id = ?").run(J({ ...JSON.parse(row.body), watch }), id);
  }
  db.close();
}

async function seed(dir) {
  mkdirSync(dir, { recursive: true });
  let ready;
  const up = new Promise((res) => (ready = res));
  const d = demo(dir, ["--threads", "0", "--realistic", "--quiet"], (l) => {
    console.log(l);
    if (l.startsWith("realistic: settled")) ready();
  });
  await Promise.race([up, d.gone.then(() => Promise.reject(new Error("the demo stopped before it was seeded")))]);
  const hub = join(dir, "hub");
  const projects = rows(hub, "project");
  const cobalt = projects.find((p) => p.name === "Cobalt").id;
  const home = rows(hub, "node").find((n) => n.name === "Home server") ?? rows(hub, "node")[0];
  const where = home ? { runs_on: { kind: "node", node: home.id } } : {};
  // Room for the pictures' own names: the seed's two and the realistic one beside them stay.
  const made = [];
  for (const spec of [...PROJECT(where).map((s) => ({ ...s, project: "Cobalt" })), ...ELSEWHERE]) {
    const project = spec.project && projects.find((p) => p.name === spec.project)?.id;
    if (spec.project && !project) throw new Error(`no project ${spec.project}`);
    const out = cmd(hub, "routine.create", { scope: project ? { kind: "project", project } : { kind: "workspace" }, name: spec.name, when: spec.when, does: spec.does, settings: { ends: { kind: "never" }, limits: { per_day: spec.gate ? 96 : 24 } }, ...(spec.gate ? { gate: spec.gate } : {}) });
    const id = out.result.output.row.id;
    if (rows(hub, "routine").find((r) => r.id === id).state !== "on") cmd(hub, "routine.turn_on", { routine: id });
    if (spec.state === "off") cmd(hub, "routine.turn_off", { routine: id });
    if (spec.state === "test") cmd(hub, "routine.test", { routine: id });
    // The threads its newest runs woke, oldest first; the pictures open them from the runs.
    const to = spec.does.to?.kind;
    const count = to === "new_thread" ? Math.min(4, spec.runs.split(" ").filter((x) => x === "ok").length) : to === "same_thread" ? 1 : 0;
    // A thread opened for a run is made as that run ends, which its id says: its runs keep these times (`at`).
    const at = to === "new_thread" ? runRows(spec, id, 0, Date.now()) : null;
    const woke = at?.filter((x) => x.outcome?.kind === "triggered");
    const threads = [];
    // Oldest first, as they would have been; kept newest first, as the runs are.
    for (let i = count - 1; i >= 0; i--) threads.unshift(cmd(hub, "thread.create", { ...(woke ? { id: ulid("thr", woke[i].ended, i + made.length * 17) } : {}), ...(project ? { project } : {}), title: spec.name, ...(project ? {} : { harness: "claude-code" }), origin: { kind: "routine", routine: id } }).result.output.row.id);
    made.push({ spec, id, threads, at: at?.map((x) => x.started) });
  }
  await new Promise((r) => setTimeout(r, 1500));
  // The demo does not wait for the hub it stops, and a copy of the folder fails on a database's `-wal` or `-shm` that goes
  // as the hub closes it: seeded once the hub is gone. Looked up first, so a hub that cannot be seen is not taken for gone.
  hubPid(hub);
  await d.stop();
  await hubGone(hub);

  writeFileSync(join(dir, "routines-ux.json"), J({ cobalt, made, routines: Object.fromEntries(made.map((m) => [m.spec.name, m.id])) }));
  console.log(`seeded ${made.length} routines in ${dir}`);
}

/** Writes every routine's runs into a stopped hub's record, dated from now; answers the watchers' health, by routine. */
function history(dir, made) {
  const db = new DatabaseSync(recordOf(dir));
  const now = Date.now();
  const body = (table, id) => JSON.parse(db.prepare(`SELECT body FROM ${table} WHERE id = ?`).get(id).body);
  const put = (table, id, b) => db.prepare(`UPDATE ${table} SET body = ? WHERE id = ?`).run(J(b), id);
  const watching = {};
  db.exec("BEGIN");
  for (const { spec, id, threads, at } of made) {
    const r = body("r_routine", id);
    const rev = r.rev;
    const runs = runRows(spec, id, rev, now, at);
    for (const run of runs) db.prepare("INSERT INTO r_run (id, rev, created_rev, gone, body) VALUES (?, ?, ?, 0, ?)").run(run.id, rev, rev, J(run));
    r.last_started = runs[0].started;
    r.runs = runs.filter((x) => !["test", "skipped"].includes(x.result)).length + 34;
    if (spec.failures) r.failures = spec.failures;
    if (spec.skips) r.skips_today = spec.skips;
    // An interval goes on from its last run.
    if (r.state === "on" && spec.when.kind === "every") r.next_at = runs[0].started + spec.when.interval;
    if (threads.length === 1 && spec.does.to.kind === "same_thread") r.last_thread = threads[0];
    if (spec.watch) watching[id] = r.watch = { status: { state: spec.watch, node: spec.when.runs_on?.node, started_at: now - 3 * DAY }, consecutive_failures: 0, updated_at: now };
    put("r_routine", id, r);
    // Newest first, as the runs are: each was last heard of a little after its run.
    const woke = runs.filter((x) => x.outcome?.kind === "triggered");
    threads.forEach((t, i) => put("r_thread", t, { ...body("r_thread", t), last_at: woke[i].started + 4 * MIN }));
  }
  db.exec("COMMIT");
  db.close();
  return watching;
}

// ------------------------------------------------------------------------------------------------ served

function serve(argv) {
  const from = process.env.ROUTINES_SEED;
  const dir = argv[argv.indexOf("--dir") + 1];
  if (!from || !existsSync(join(from, "routines-ux.json"))) throw new Error("ROUTINES_SEED names no seeded folder");
  cpSync(from, dir, { recursive: true, filter: (p) => !/\.sock$/.test(p) });
  const watching = history(dir, JSON.parse(readFileSync(join(dir, "routines-ux.json"), "utf8")).made);
  const p = spawn(process.execPath, [DEMO, ...argv], { stdio: ["ignore", "pipe", "inherit"] });
  for (const s of ["SIGTERM", "SIGINT"]) process.on(s, () => p.kill(s));
  p.on("exit", (c) => process.exit(c ?? 0));
  // The page opens on the address the demo says: held until the watchers read as they did.
  let text = "";
  p.stdout.on("data", (d) => {
    text += d;
    const parts = text.split("\n");
    text = parts.pop();
    for (const l of parts) {
      if (/^app: /.test(l))
        setTimeout(() => {
          restate(dir, watching);
          console.log(l);
        }, 2_500);
      else console.log(l);
    }
  });
}

const args = process.argv.slice(2);
// openApp runs a demo with the demo's own flags (`--port … --dir …`); seeding is asked with a folder alone.
if (args.includes("--dir")) serve(args.filter((a) => a !== "--serve"));
else if (args[0]) await seed(resolve(args[0]));
else console.error("node test/routines-ux-seed.mjs <folder>");
