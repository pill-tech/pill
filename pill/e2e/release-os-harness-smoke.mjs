#!/usr/bin/env node
// The pre-publish gate of a release, one operating system at a time: the
// packaged pill-hub, with the pill-node and pill-gateway beside it, says a
// live "Hi" on every harness pill-router serves.
//
//   1. each program given says its version (one that crashes is named with
//      its signal);
//   2. a fresh hub starts in a short temp folder with its bundled node, and
//      `pill-node install-harness` installs each harness at its pinned build
//      in that folder;
//   3. the hub is connected to pill-router (`pill_router.connect`), and each
//      harness is put on it (`harness.set_auth`, mode `pill_router`);
//   4. each harness runs one real turn, in a thread of its own, on a small
//      model pill-router serves it now and the hub lets it run. Which model
//      it ran is read from its usage, never from what it was asked.
//
// A program that crashes fails the run, whether or not a turn felt it: the
// hub starts its node and gateway again by itself. So does a process still
// there once the hub has stopped.
//
// A person's own harness homes and Pill data are never written: an isolation
// guard lists them before and after. On Linux the run has a home of its own.
// On macOS HOME is left as it is (the rule for harnesses there); the node
// gives each harness its own home under the run's folder.
//
//   node e2e/release-os-harness-smoke.mjs --hub <pill-hub> --node <pill-node> --router http://127.0.0.1:8317

import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { spawnSync } from "node:child_process";
import { availableParallelism, release, tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { eventsSince, madeId, readTranscript, startHub, textOfKind, kindOf, waitNodeOnline } from "./lib/hub.mjs";
import { createIsolationGuard } from "./lib/isolation.mjs";
import { onAbort, runCommand, sleep } from "./lib/proc.mjs";
import { createTracker, listProcesses } from "./lib/processes.mjs";
import { PROMPT, USAGE, candidateModels, checkModel, crashesIn, evidenceOf, failedTries, isolationSaid, judgeTurn, modelsNoted, parseArgs, pooled, settleMs, settledModels, verdict, whyFailed } from "./lib/release-smoke.mjs";
import { assertNotProtected, scrubEnv } from "./lib/sandbox.mjs";

let opts;
try {
  opts = parseArgs(process.argv.slice(2));
  if (opts.help) {
    console.log(USAGE);
    process.exit(0);
  }
  for (const name of ["hub", "node", "pill"]) {
    if (!opts[name]) continue;
    if (!existsSync(opts[name])) throw new Error(`--${name}: no file at ${opts[name]}`);
    opts[name] = realpathSync(opts[name]);
  }
  if (process.getuid?.() === 0 && opts.harnesses.includes("claude-code")) throw new Error("run it as an ordinary user: Claude Code takes no full access as root, so its turn would fail for that alone");
} catch (err) {
  console.error(`${err.message}\n${USAGE}`);
  process.exit(2);
}

/** What happens, as it does; the summary alone goes to standard output. */
const log = (line) => console.error(line);
const mac = process.platform === "darwin";
/** Harnesses installed, then turned, at once: a machine's cores, kept from being swamped. */
const WIDTH = Math.max(2, Math.min(4, Math.floor(availableParallelism() / 2)));

// ------------------------------------------------------------ the run's world

// Short: the node's sockets live under it, and macOS's own temp folder is too deep for a socket's path.
const root = realpathSync(mkdtempSync(join(mac ? "/tmp" : tmpdir(), "pill-rel-")));
assertNotProtected(root);
const marker = root.split("/").pop();
const home = join(root, "home");
const harnessesDir = join(root, "harnesses");
const adaptersDir = join(root, "adapters");
const ownHome = mac ? {} : { HOME: home, PILL_NODE_REAL_HOME: home, XDG_CONFIG_HOME: join(home, ".config"), XDG_CACHE_HOME: join(home, ".cache"), XDG_DATA_HOME: join(home, ".local/share"), XDG_STATE_HOME: join(home, ".local/state") };
const sandbox = {
  root,
  hubData: join(root, "hub"),
  env(extra = {}) {
    return {
      ...scrubEnv(process.env),
      ...ownHome,
      TMPDIR: join(root, "tmp"),
      // The person's npm settings are not the release's: one holding back new packages (`min-release-age`) refuses a fresh pin.
      npm_config_cache: join(root, "npm-cache"),
      npm_config_userconfig: join(root, "npmrc"),
      // Harnesses are installed and looked for in the run's folder alone: none from the person's login shell, or an image's.
      PATH: [join(harnessesDir, "bin"), "/usr/bin", "/bin", "/usr/sbin", "/sbin"].join(":"),
      ZERON_NO_LOGIN_SHELL: "1",
      PILL_HARNESSES_DIR: harnessesDir,
      ZERON_ADAPTERS_DIR: adaptersDir,
      PILL_SYSTEM_HARNESSES_DIR: join(root, "none"),
      // The hub's master key in its own folder: never the person's keychain (which the hub would ask, this TMPDIR not holding its data).
      PILL_KEYCHAIN: "0",
      PILL_E2E_RUN: marker,
      ...extra,
    };
  },
};
for (const d of [sandbox.hubData, join(root, "tmp"), home, harnessesDir, adaptersDir]) mkdirSync(d, { recursive: true });

const report = {
  schema: 1,
  label: opts.label,
  platform: `${process.platform}-${process.arch}`,
  os_release: release(),
  router: opts.router,
  started: new Date().toISOString(),
  programs: {},
  pill_router: null,
  harnesses: [],
  hub_exit: null,
  gateway_stop: null,
  supervised: null,
  crashes: [],
  leftovers: null,
  process_error: null,
  isolation: null,
  error: null,
  why: [],
  complete: false,
  pass: false,
};
/** Written first as a run that never finished, so a bad path is known at once and an older report never passes for this one's. */
const writeReport = (more = {}) => opts.out && writeFileSync(opts.out, `${JSON.stringify({ ...report, ...more }, null, 2)}\n`);
try {
  if (opts.out) mkdirSync(dirname(resolve(opts.out)), { recursive: true });
  writeReport({ error: "the run did not finish" });
} catch (err) {
  rmSync(root, { recursive: true, force: true });
  console.error(`--out: ${err.message}`);
  process.exit(2);
}
const guard = createIsolationGuard({ mode: opts.guard, markers: [marker, root] });

const must = (out, what) => {
  if (!out?.ok) throw new Error(`${what}: ${JSON.stringify(out).slice(0, 600)}`);
  return out.result;
};

/** Waits until `check()` answers something, or null once `ms` passed. */
async function until(ms, check, every = 1000) {
  for (const end = Date.now() + ms; ; ) {
    const got = await check();
    if (got) return got;
    if (Date.now() >= end) return null;
    await sleep(every);
  }
}

/** The run's processes, followed from the hub's start: some name the run's folder nowhere a listing shows. */
const tracker = createTracker({ list: () => listProcesses({ mark: `PILL_E2E_RUN=${marker}` }), folder: root });
const LOOK_EVERY = 2000;
/** Those there now; null, and why in the report, when they could not be listed. */
function running() {
  try {
    return tracker.look();
  } catch (err) {
    report.process_error ??= String(err.message || err).slice(0, 600);
    return null;
  }
}
function killLeft() {
  for (const { pid } of running() ?? []) {
    try {
      process.kill(pid, "SIGKILL");
    } catch {}
  }
}
const removeRoot = () => rmSync(root, { recursive: true, force: true, maxRetries: 10, retryDelay: 300 });
onAbort(
  (sig) => {
    killLeft();
    try {
      writeReport({ error: `stopped by ${sig}` });
    } catch {}
    if (!opts.keep) removeRoot();
  },
  { order: 90, name: "release smoke" },
);

/** `<program> --version`: what it said, or how it died. */
function versionOf(program) {
  const r = spawnSync(program, ["--version"], { env: sandbox.env(), encoding: "utf8", timeout: 60_000 });
  return { path: program, version: (r.stdout ?? "").trim() || null, exit: r.status, signal: r.signal, stderr: (r.stderr ?? "").trim().slice(-800) || null, error: r.error?.message ?? null, pass: r.status === 0 && !!r.stdout?.trim() };
}

/** The last of the log files the hub and its node keep under the run's folder. */
function logTails(most = 4000) {
  const tails = {};
  const walk = (dir, depth) => {
    if (depth > 5) return;
    for (const e of readdirSync(dir, { withFileTypes: true })) {
      const p = join(dir, e.name);
      if (e.isDirectory()) {
        if (!["homes", "threads", "node_modules"].includes(e.name)) walk(p, depth + 1);
      } else if (e.name.endsWith(".log")) tails[p.slice(root.length + 1)] = readFileSync(p, "utf8").slice(-most);
    }
  };
  walk(sandbox.hubData, 0);
  return tails;
}

let hub = null;

/** The models of a thread's usage so far, by the names the hub keeps them under. */
async function modelsUsed(thread) {
  const out = await hub.read("usage.thread", { thread });
  return (out?.result?.threads?.[0]?.byModel ?? []).map((m) => m.model);
}
/** How long usage may take to come: the node reads Antigravity's session files every 30 s, the gateway sends its records at once. */
const usageMs = (harness) => (harness === "antigravity" ? 75_000 : 20_000);

/** One live turn of `harness` in a thread of its own, on the first of `models` the hub lets it run. */
async function turn(harness, models) {
  const row = { model: null, refused: [], models_noted: [], models_used: [], model_verified: false, model_evidence: null, thread: null, elapsed_ms: null, ended: null, reply: null, failed_tries: [], pass: false, why: null };
  const started = Date.now();
  try {
    // The hub keeps rules of its own over pill-router's (`runs_family`): it is asked, never second-guessed.
    for (const model of models) {
      const made = await hub.cmd("thread.create", { title: `Hi ${harness}`, harness, model });
      row.thread = madeId(made);
      if (row.thread) {
        row.model = model;
        break;
      }
      if (made?.rejected?.why !== "harness_needed") {
        row.model = model;
        throw new Error(`thread.create: ${JSON.stringify(made).slice(0, 600)}`);
      }
      row.refused.push({ model, error: made.error });
    }
    if (!row.thread) throw new Error(`the hub lets it run none of the ${models.length} models pill-router serves it (${models.slice(0, 6).join(", ")}): ${row.refused[0].error}`);
    must(await hub.cmd("thread.send", { thread: row.thread, text: PROMPT }), "thread.send");
    row.ended = await until(opts.turnMs, async () => {
      if (hub.proc.exited) throw new Error(`pill-hub stopped mid-turn: ${JSON.stringify(hub.proc.exited)}`);
      const ends = (await eventsSince(hub)).filter((e) => e.kind === "thread.turn_ended" && e.row?.id === row.thread);
      return ends.at(-1)?.detail ?? null;
    });
    row.elapsed_ms = Date.now() - started;
    const { entries } = await readTranscript(hub, row.thread);
    row.reply = textOfKind(entries).trim().slice(0, 400);
    const actions = [...new Set(entries.filter((e) => kindOf(e) === "action").map((e) => e.block))];
    row.models_noted = modelsNoted(entries);
    row.failed_tries = failedTries(entries);
    Object.assign(row, judgeTurn({ ended: row.ended, reply: row.reply, actions }));
    const read = () => modelsUsed(row.thread);
    const first = await until(row.pass ? usageMs(harness) : 0, async () => {
      const used = await read();
      return used.length ? used : null;
    });
    row.models_used = await settledModels(first, read, () => sleep(row.pass ? settleMs(harness) : 0));
    const { verified, wrong } = checkModel(harness, row.model, { used: row.models_used, noted: row.models_noted });
    row.model_verified = verified;
    row.model_evidence = row.models_used.length ? evidenceOf(harness) : null;
    if (wrong) Object.assign(row, { pass: false, why: [wrong, row.why].filter(Boolean).join("; ") });
    if (!row.ended && row.failed_tries.length) row.why += `; its last try failed: ${row.failed_tries.at(-1).slice(0, 400)}`;
    if (!row.pass) row.last_entries = entries.slice(-8);
  } catch (err) {
    row.why = String(err.message || err).slice(0, 1000);
  }
  row.elapsed_ms ??= Date.now() - started;
  if (!row.pass && row.thread) row.thread_row = (await hub.get("thread", { thread: row.thread }))?.result ?? null;
  return row;
}

/** One turn in a line: its model, whether that is proved, its reply, and the tries that failed before it. */
function turnSaid(t) {
  const model = t.model ? `${t.model} (${t.model_verified ? "verified" : "not verified"})` : "no model";
  const tries = t.failed_tries.length ? `; ${t.failed_tries.length} failed ${t.failed_tries.length === 1 ? "try" : "tries"} first: ${t.failed_tries[0].slice(0, 200)}` : "";
  const refused = t.model && t.refused.length ? `; the hub refused it ${t.refused.map((r) => r.model).join(", ")}` : "";
  return `${t.pass ? "PASS" : "FAIL"} ${model} ${t.elapsed_ms} ms ${JSON.stringify(t.reply)}${t.why ? ` (${t.why})` : ""}${tries}${refused}`;
}

/** The hub's own process, whether or not it got ready. */
let hubProc = null;
let looking = null;

try {
  guard.start();
  // Asked before anything starts: a run whose processes cannot be seen could never say that none was left.
  if (!running()) throw new Error(report.process_error);
  for (const name of ["hub", "node", "pill"]) {
    if (!opts[name]) continue;
    const said = versionOf(opts[name]);
    report.programs[name] = said;
    log(`${name}: ${said.pass ? said.version : `FAIL exit=${said.exit} signal=${said.signal} ${said.stderr ?? said.error ?? ""}`}`);
  }
  if (Object.values(report.programs).some((p) => !p.pass)) throw new Error("a packaged program does not run");

  // Installed before the hub starts, so its node carries them from its first hello.
  report.harnesses = await pooled(opts.harnesses, WIDTH, async (harness) => {
    const started = Date.now();
    const r = await runCommand(opts.node, ["install-harness", harness], { env: sandbox.env(), timeoutMs: 900_000 });
    const row = { harness, install: { ok: r.code === 0, exit: r.code, elapsed_ms: Date.now() - started, said: `${r.stdout}\n${r.stderr}`.trim().slice(-800) }, carried: null, turn: null, second_try: null, pass: false, why: null };
    if (r.code !== 0) row.why = "pill-node install-harness failed";
    log(`${harness}: ${row.install.ok ? "installed" : `NOT INSTALLED exit=${r.code} ${row.install.said}`} (${row.install.elapsed_ms} ms)`);
    return row;
  });

  hub = await startHub(sandbox, { bins: { dir: dirname(opts.hub), hub: opts.hub, node: opts.node }, bundledNode: true, gateway: true, workspace: "release-smoke", owner: "Release smoke", keep: 4_000_000, onSpawn: (proc) => {
    hubProc = proc;
    tracker.follow(proc.pid);
    running();
    looking = setInterval(running, LOOK_EVERY);
  } });
  await waitNodeOnline(hub, null, 120_000);

  must(await hub.cmd("pill_router.connect", { url: opts.router }), "pill_router.connect");
  const synced = await until(60_000, async () => {
    const pr = (await hub.rows("workspace"))[0]?.pill_router;
    return pr?.status?.ok && Object.keys(pr.models ?? {}).length ? pr : null;
  });
  if (!synced) throw new Error(`pill-router did not sync: ${JSON.stringify((await hub.rows("workspace"))[0]?.pill_router ?? null).slice(0, 600)}`);
  report.pill_router = { version: synced.status.version ?? null, antigravity_broker: !!synced.status.antigravity_broker, models: Object.keys(synced.models).length };
  log(`pill-router ${report.pill_router.version}: ${report.pill_router.models} models`);
  // The hub keeps neither which harness a model is for nor whether it is dry now.
  const asked = await fetch(`${opts.router}/v1/capabilities`, { signal: AbortSignal.timeout(20_000) });
  if (!asked.ok) throw new Error(`pill-router's /v1/capabilities answered ${asked.status}: ${(await asked.text()).slice(0, 300)}`);
  const capabilities = await asked.json();

  const ready = report.harnesses.filter((r) => r.install.ok);
  for (const { harness } of ready) {
    const added = await hub.cmd("harness.add", { name: harness, version: "1" });
    if (!added?.ok) log(`${harness}: harness.add: ${JSON.stringify(added).slice(0, 300)}`);
    must(await hub.cmd("harness.set_auth", { harness, mode: "pill_router" }), `harness.set_auth ${harness}`);
  }
  await pooled(ready, WIDTH, async (row) => {
    const { models, why } = candidateModels(row.harness, capabilities, Object.keys(synced.models));
    if (!models.length) {
      row.why = why;
      log(`${row.harness}: FAIL ${why}`);
      return;
    }
    row.turn = await turn(row.harness, models);
    log(`${row.harness}: ${turnSaid(row.turn)}`);
    Object.assign(row, { pass: row.turn.pass, why: row.turn.why });
    // A second model tells a provider that is down from a harness that is broken. The harness has failed all the same.
    const others = row.turn.thread ? models.slice(models.indexOf(row.turn.model) + 1) : [];
    if (!row.pass && others.length && !hub.proc.exited) {
      row.second_try = await turn(row.harness, others);
      log(`${row.harness}: second try, for the report alone: ${turnSaid(row.second_try)}`);
    }
  });
  if (hub.proc.exited) throw new Error(`pill-hub stopped by itself: ${JSON.stringify(hub.proc.exited)}`);
  // What the node says it has: the version each harness reports of itself.
  const nodes = (await hub.get("nodes"))?.result?.nodes ?? [];
  const carried = nodes.flatMap((n) => n.carries?.harnesses ?? []);
  for (const row of report.harnesses) row.carried = carried.find((h) => h.name === row.harness || h.name.toLowerCase().replaceAll(" ", "-") === row.harness) ?? null;
} catch (err) {
  report.error = String(err.message || err).slice(0, 2000);
  // A hub that never got ready is stopped by then, its gateway too.
  report.hub_exit = err.hub ?? null;
  log(`the run: ${report.error}`);
} finally {
  if (hub) {
    // As the hub has them while it still runs them.
    const [nodes, gateway] = [await hub.get("nodes"), await hub.get("gateway")];
    const kept = (p) => p && { pid: p.pid, starts: p.starts, last_exit: p.last_exit, ...(p.recycled === undefined ? {} : { recycled: p.recycled }) };
    report.supervised = { node: kept(nodes?.result?.local) ?? null, gateway: kept(gateway?.result?.process) ?? null };
    running();
    const before = hub.proc.exited;
    report.hub_exit = { by_itself: !!before, ...(await hub.stop(30_000)) };
    // The gateway outlives its hub on purpose, and a running hub starts it again: ended last, as a person ends it.
    report.gateway_stop = await hub.cli(["gateway", "stop"]);
  }
  clearInterval(looking);
  report.crashes = crashesIn(hubProc?.stderr);
  // The node ends with its hub; what is still there after a moment is said, then stopped.
  await until(10_000, async () => !running()?.length, 500);
  report.leftovers = running();
  killLeft();
  try {
    report.isolation = guard.finish();
  } catch (err) {
    log(`isolation: ${err.message}`);
  }
  report.finished = new Date().toISOString();
  Object.assign(report, verdict(report, { harnesses: opts.harnesses, strictIsolation: opts.strictIsolation }));
  if (!report.pass) {
    try {
      report.logs = logTails();
    } catch {}
    if (hubProc) report.hub_output = `${hubProc.stdout.slice(-4000)}\n${hubProc.stderr.slice(-8000)}`;
  }
  // Before the folder goes: a report that cannot be written leaves what it is of.
  let unwritten = null;
  try {
    writeReport();
  } catch (err) {
    unwritten = err;
  }
  if (opts.keep || unwritten) log(`kept: ${root}`);
  else removeRoot();
  const passed = report.harnesses.filter((h) => h.pass);
  for (const row of report.harnesses) console.log(`${row.harness}: ${row.turn ? turnSaid(row.turn) : `FAIL ${whyFailed(row)}`}`);
  console.log(`models: ${passed.filter((h) => h.turn.model_verified).length} of ${passed.length} passed turns verified by their usage`);
  console.log(`programs: ${report.crashes.length ? report.crashes.map((c) => `${c.program} CRASHED (${c.said})`).join("; ") : "no crash seen"}; hub exit: ${JSON.stringify(report.hub_exit)}; leftovers: ${report.leftovers ? report.leftovers.length : `NOT KNOWN (${report.process_error})`}`);
  console.log(`isolation: ${isolationSaid(report.isolation)}, ${report.isolation?.violations.length ?? "?"} violations, ${opts.guard}`);
  if (!report.complete) console.log(`complete: false (${opts.harnesses.length} harnesses asked for, not all)`);
  for (const why of report.why) console.log(`fails: ${why}`);
  console.log(`${report.pass ? "PASS" : "FAIL"} ${passed.length}/${opts.harnesses.length} on ${report.platform}${opts.out ? `; report: ${opts.out}` : ""}`);
  if (unwritten) {
    console.error(`the report could not be written: ${unwritten.message}`);
    process.exit(1);
  }
}
process.exit(report.pass ? 0 : 1);
