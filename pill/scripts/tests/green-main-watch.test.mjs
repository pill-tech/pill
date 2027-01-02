// Offline tests of pill/scripts/green-main-watch.mjs. Real git in throwaway
// repositories (a bare `origin`, a `dev` clone that lands merge-train style
// merges on main, a `runner` clone the watcher works in) and an in-memory
// board keeping the hub's compare-and-set rules. No network, no hub.
//
//   node --test pill/scripts/tests/green-main-watch.test.mjs

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

import {
  BUILTIN_STEPS,
  BoardState,
  DryBoard,
  FileState,
  HOSTED_WORKFLOWS,
  HubBoard,
  MAX_STEP_INCIDENTS,
  MemoryState,
  STATE_KEYS,
  UsageError,
  bisectFirstRed,
  culpritInfo,
  decodeIncident,
  encodeIncident,
  firstParentRange,
  fullSuite,
  githubRepo,
  hostedRunsFor,
  hostedTarget,
  hostedVerdict,
  laneOf,
  legacyOf,
  makeHostedRuns,
  makeRevert,
  makeSuiteVerifier,
  needsOf,
  parseArgs,
  pruneLogs,
  pruneLoopLogs,
  releaseMainPush,
  parseStep,
  runTick,
  seqOf,
  slugOf,
  stepsFor,
  suiteEnv,
} from "../green-main-watch.mjs";
import { COMPILED_IN_GUARD, LOCKS, MOBILE_READS_GUARD, makeGit, makeWorktree, planVerification, run, treeFs } from "../pill-merge-train.mjs";

const SCRIPT = resolve(dirname(fileURLToPath(import.meta.url)), "../green-main-watch.mjs");

Object.assign(process.env, {
  GIT_CONFIG_GLOBAL: "/dev/null",
  GIT_CONFIG_NOSYSTEM: "1",
  GIT_AUTHOR_NAME: "Test",
  GIT_AUTHOR_EMAIL: "test@example.com",
  GIT_COMMITTER_NAME: "Test",
  GIT_COMMITTER_EMAIL: "test@example.com",
  GIT_TERMINAL_PROMPT: "0",
});
for (const k of ["PILL_GREEN_MAIN_HOLDER", "PILL_GREEN_MAIN_STATE_SEQ", "PILL_GREEN_MAIN_VERIFY_CMD", "PILL_THREAD", "PILL_THREAD_TOKEN", "PILL_PROJECT"]) delete process.env[k];

// ---------------------------------------------------------------------------
// Fixtures

function sh(dir, ...args) {
  return execFileSync("git", args, { cwd: dir, encoding: "utf8", stdio: ["pipe", "pipe", "pipe"] }).trim();
}

function write(dir, files) {
  for (const [path, content] of Object.entries(files)) {
    const full = join(dir, path);
    if (content === null) rmSync(full, { force: true });
    else {
      mkdirSync(dirname(full), { recursive: true });
      writeFileSync(full, content);
    }
  }
}

function fixture(t) {
  const root = mkdtempSync(join(tmpdir(), "green-main-watch-test-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const origin = join(root, "origin.git");
  const dev = join(root, "dev");
  const runner = join(root, "runner");
  execFileSync("git", ["init", "--quiet", "--bare", "-b", "main", origin]);
  execFileSync("git", ["init", "--quiet", "-b", "main", dev]);
  write(dev, { "README.md": "readme\n", "shared.txt": "one\ntwo\nthree\n" });
  sh(dev, "add", "-A");
  sh(dev, "commit", "--quiet", "-m", "base");
  sh(dev, "remote", "add", "origin", origin);
  sh(dev, "push", "--quiet", "origin", "main");
  execFileSync("git", ["clone", "--quiet", origin, runner]);
  let seq = 16300;
  return {
    root,
    origin,
    dev,
    runner,
    /** A merge as the train lands it: a branch off main, `Merge branch '<b>' (#seq)` with its trailer, pushed. */
    merge(branch, files, { lane = "A", item = null } = {}) {
      sh(dev, "fetch", "--quiet", "origin", "main");
      sh(dev, "checkout", "--quiet", "-B", "main", "origin/main");
      sh(dev, "checkout", "--quiet", "-B", branch);
      write(dev, files);
      sh(dev, "add", "-A");
      sh(dev, "commit", "--quiet", "-m", `change on ${branch}`);
      const reviewed = sh(dev, "rev-parse", "HEAD");
      sh(dev, "checkout", "--quiet", "main");
      const n = ++seq;
      const trailer = `merge-train: lane ${lane}${item ? `, item ${item}` : ""}, reviewed ${reviewed.slice(0, 10)} (#${n})`;
      sh(dev, "merge", "--quiet", "--no-ff", "-m", `Merge branch '${branch}' (#${n})\n\n${trailer}`, branch);
      sh(dev, "push", "--quiet", "origin", "main");
      return { sha: sh(dev, "rev-parse", "HEAD"), seq: n, reviewed };
    },
    /** A plain commit straight onto main (another lane, a hand push). */
    land(files, message = "another lane") {
      sh(dev, "fetch", "--quiet", "origin", "main");
      sh(dev, "checkout", "--quiet", "-B", "main", "origin/main");
      write(dev, files);
      sh(dev, "add", "-A");
      sh(dev, "commit", "--quiet", "-m", message);
      sh(dev, "push", "--quiet", "origin", "main");
      return sh(dev, "rev-parse", "HEAD");
    },
    originMain: () => sh(origin, "rev-parse", "refs/heads/main"),
    originRef: (ref) => spawnSync("git", ["rev-parse", "--verify", "--quiet", ref], { cwd: origin, encoding: "utf8" }).stdout.trim() || null,
    has: (rev, path) => spawnSync("git", ["cat-file", "-e", `${rev}:${path}`], { cwd: origin }).status === 0,
    log: (rev = "main") => sh(origin, "log", "--first-parent", "--format=%s", rev).split("\n"),
  };
}

class MockBoard {
  constructor() {
    this.msgs = new Map();
    this.next = 20000;
    for (const seq of Object.values(LOCKS)) this.msgs.set(seq, { seq, channel: "ops/deploys", labels: { kind: "merge-lock", lock: "free" }, replies: [] });
    this.state = this.add("ops/deploys", "state", { kind: "green-main-watch", lock: "free" });
    this.writes = [];
  }
  add(channel, body, labels) {
    const seq = ++this.next;
    this.msgs.set(seq, { seq, channel, body, labels: { ...labels }, replies: [] });
    return seq;
  }
  addRoot(seq, labels) {
    this.msgs.set(seq, { seq, channel: "waves/merges", body: "", labels: { ...labels }, replies: [] });
  }
  readMessage(seq) {
    const m = this.msgs.get(seq);
    return m ? { seq, labels: { ...m.labels } } : null;
  }
  label(seq, { if: cond = {}, ifUnset = [], set = {}, unset = [] }) {
    this.writes.push({ label: seq, if: cond, set, unset });
    const m = this.msgs.get(seq);
    if (!m) return { ok: false, error: `no message #${seq}` };
    for (const [k, v] of Object.entries(cond)) if (m.labels[k] !== String(v)) return { ok: false, error: `label ${k} is ${m.labels[k] ?? "unset"}, not ${v}` };
    for (const k of ifUnset) if (k in m.labels) return { ok: false, error: `label ${k} is set` };
    for (const [k, v] of Object.entries(set)) m.labels[k] = String(v);
    for (const k of unset) delete m.labels[k];
    return { ok: true };
  }
  post(channel, body, labels = {}) {
    this.writes.push({ post: channel });
    return { ok: true, seq: this.add(channel, body, labels) };
  }
  reply(seq, body) {
    this.writes.push({ reply: seq });
    const m = this.msgs.get(seq);
    if (!m) return { ok: false, error: `no message #${seq}` };
    m.replies.push(body);
    return { ok: true };
  }
  posts(channel, kind) {
    return [...this.msgs.values()].filter((m) => m.channel === channel && m.seq > 20000 && m.seq !== this.state && (!kind || m.labels.kind === kind));
  }
  labels(seq) {
    return this.msgs.get(seq).labels;
  }
}

/** Red while any top-level file named BROKEN* is in the tree; `flakyOnce` makes the first red answer for a sha green on the next run. */
function mockVerifier(fx, { infraAt = null, alwaysRed = false, flaky = null, onCall = null } = {}) {
  const git = makeGit(fx.runner);
  const calls = [];
  const seen = new Map();
  const verify = ({ tip, onlyStep = null }) => {
    calls.push({ tip, onlyStep });
    if (onCall) onCall({ tip, onlyStep, n: calls.length });
    if (infraAt && infraAt({ tip, onlyStep })) return { ok: false, failed: "mock check", infra: true, code: 137, signal: "SIGKILL", tail: "killed" };
    const names = git(["ls-tree", "--name-only", tip]).split("\n");
    const bad = names.filter((n) => n.startsWith("BROKEN"));
    let red = alwaysRed || bad.length > 0;
    if (red && flaky === tip) {
      const n = (seen.get(tip) || 0) + 1;
      seen.set(tip, n);
      if (n > 1) red = false;
    }
    return red ? { ok: false, failed: "mock check", tail: `found ${bad.join(",") || "nothing (always red)"}`, logFile: null, steps: [{ name: "mock check" }] } : { ok: true, steps: [{ name: "mock check" }] };
  };
  verify.calls = calls;
  return verify;
}

function opts(fx, extra = {}) {
  return { remote: "origin", main: "main", holder: "thr_WATCH", revert: "off", incidentChannel: "ops/deploys", gitTimeoutMs: 60_000, lockRetries: 0, lockWaitMs: 0, dryRun: false, logDir: mkdtempSync(join(fx.root, "logs-")), ...extra };
}

function setup(t, extra = {}) {
  const fx = fixture(t);
  const board = new MockBoard();
  const state = new BoardState(board, board.state, "thr_WATCH");
  const git = makeGit(fx.runner);
  const tick = (verify, o = {}) => runTick(opts(fx, o), { git, board, state, verify, log: () => {}, sleep: () => {} });
  return { fx, board, state, git, tick, ...extra };
}

// ---------------------------------------------------------------------------
// Pure parts

test("parseArgs: live runs need a holder and a state; validation; dry run makes a holder up", () => {
  assert.throws(() => parseArgs(["--state-seq", "5"], {}), /stable holder/);
  assert.throws(() => parseArgs(["--holder", "thr_X"], {}), /needs a state/);
  assert.throws(() => parseArgs(["--holder", "thr_X", "--state-seq", "5", "--state-file", "f"], {}), /one state/);
  assert.throws(() => parseArgs(["--holder", "thr_X", "--state-seq", "5", "--revert", "maybe"], {}), /--revert is one of/);
  assert.throws(() => parseArgs(["--holder", "thr_X", "--state-seq", "5", "--suite", "rust-pill,bogus"], {}), /unknown bogus/);
  assert.throws(() => parseArgs(["--holder", "thr_X", "--state-seq", "x"], {}), UsageError);
  assert.throws(() => parseArgs(["--holder", "thr_X", "--state-seq", "5", "--last-green", "not-a-sha"], {}), /commit sha/);
  assert.throws(() => parseArgs(["--bogus"], {}), /unknown argument/);
  const o = parseArgs(["--holder=thr_X", "--state-seq", "#16400", "--revert", "queue", "--suite", "rust-pill,e2e", "--step", "lint@pill=npm run lint", "--once"], {});
  assert.equal(o.stateSeq, 16400);
  assert.equal(o.revert, "queue");
  assert.deepEqual(o.suite, ["rust-pill", "e2e"]);
  assert.deepEqual(o.steps, [{ name: "lint", cwd: "pill", cmd: "npm run lint" }]);
  assert.equal(o.once, true);
  const env = parseArgs([], { PILL_THREAD: "thr_ENV", PILL_GREEN_MAIN_STATE_SEQ: "77", PILL_GREEN_MAIN_VERIFY_CMD: "true" });
  assert.equal(env.holder, "thr_ENV");
  assert.equal(env.stateSeq, 77);
  assert.equal(env.verifyCmd, "true");
  assert.match(parseArgs(["--dry-run"], {}).holder, /^green-main-watch@/);
  assert.deepEqual(parseStep("a=b=c"), { name: "a", cwd: ".", cmd: "b=c" });
  assert.throws(() => parseStep("nocmd"), /NAME=CMD/);
});

test("bisectFirstRed: finds the first red commit in at most ceil(log2 n) probes, wherever it is", () => {
  for (const n of [1, 2, 3, 7, 16, 33]) {
    const commits = Array.from({ length: n }, (_, i) => `c${i}`);
    for (let bad = 0; bad < n; bad++) {
      const found = bisectFirstRed(commits, (sha) => Number(sha.slice(1)) >= bad);
      assert.equal(found.sha, `c${bad}`, `n=${n} bad=${bad}`);
      assert.equal(found.index, bad);
      assert.ok(found.tested.length <= Math.ceil(Math.log2(n)), `n=${n}: ${found.tested.length} probes`);
      assert.ok(!found.tested.some(([sha]) => sha === `c${n - 1}`), "the known red head is never run again");
    }
  }
  assert.throws(() => bisectFirstRed([], () => true), /nothing between/);
});

test("fullSuite / stepsFor: the CI's Boat + Chrome suites by what the tree has; --suite, --step, --verify-cmd; needs", () => {
  const has = (paths) => ({ exists: (p) => paths.includes(p) });
  const all = has(["pill/Cargo.toml", "pill/.config/nextest.toml", "pill/crates/node/Cargo.toml", "pill/client/app/package.json", "pill/e2e/scripts/offbox-verify.sh"]);
  const steps = fullSuite(all);
  assert.deepEqual(
    steps.map((s) => s.name),
    ["rust: pill workspace nextest", "rust: pill workspace doc tests", "rust: pill-node workspace nextest", "rust: pill-node workspace doc tests", "e2e: build", "e2e: build pill-node", "client/app: npm test (Chrome)", "e2e: pill-e2e --fast (Chrome)"],
  );
  assert.match(steps[0].cmd, /boat-rust-env\.sh && .*cargo nextest run --locked --profile boat --no-fail-fast/);
  assert.equal(steps[0].cwd, "pill");
  assert.equal(steps[2].cwd, "pill/crates/node");
  // P1-2: the release pill-hub the app's tests start is built first, and Chrome is found as offbox-verify.sh finds it.
  const app = steps[6];
  assert.deepEqual(app.needs, ["e2e: build"]);
  assert.deepEqual(app.uses, ["e2e: build pill-node"]);
  assert.equal(app.pkg, undefined, "the build's npm ci is the install");
  assert.equal(app.cwd, "pill/client/app");
  assert.match(app.cmd, /CHROME="\$\{CHROME:-\$\{PILL_CHROME_BIN:-\$\(sh \.\.\/sync\/bench\/chrome\.sh\)\}\}".*PILL_CHROME_BIN="\$CHROME".* && npm test$/);
  // The dist/ `e2e: build` just made is tested, not built again; a commit from before `test:built` still runs npm test.
  const runner = "pill/client/app/tools/run-tests.mjs";
  const appOf = (paths) => fullSuite(has(paths)).find((s) => s.name === "client/app: npm test (Chrome)");
  assert.match(appOf(["pill/client/app/package.json", "pill/e2e/scripts/offbox-verify.sh", runner]).cmd, /PILL_CHROME_BIN="\$CHROME".* && npm run test:built$/);
  assert.match(appOf(["pill/client/app/package.json", runner]).cmd, / && npm test$/, "nothing built it: npm test does");
  const noBuild = fullSuite(has(["pill/client/app/package.json"]));
  assert.deepEqual(noBuild.map((s) => [s.name, s.pkg, s.needs]), [["client/app: npm test (Chrome)", "pill/client/app", undefined]], "no e2e script: the verifier installs");
  assert.ok(!fullSuite(has(["pill/Cargo.toml"]))[0].cmd.includes("--profile"), "no nextest profile file: no --profile");
  assert.deepEqual(fullSuite(all, { suite: ["e2e"] }).map((s) => s.suite), ["e2e", "e2e", "e2e"]);
  const appOnly = fullSuite(all, { suite: ["app"] });
  assert.deepEqual(appOnly.map((s) => s.name), ["e2e: build", "e2e: build pill-node", "client/app: npm test (Chrome)"], "--suite app still builds first");
  assert.deepEqual(stepsFor(appOnly, "client/app: npm test (Chrome)").map((s) => s.name), ["e2e: build", "e2e: build pill-node", "client/app: npm test (Chrome)"]);
  assert.deepEqual(fullSuite(has([])), []);
  assert.deepEqual(fullSuite(all, { verifyCmd: "make ci" }), [{ name: "verify-cmd", suite: "custom", cwd: ".", cmd: "make ci" }]);
  const extra = fullSuite(has(["pill/Cargo.toml"]), { extra: [{ name: "lint", cwd: ".", cmd: "true" }] });
  assert.equal(extra.at(-1).suite, "custom");
  assert.deepEqual(stepsFor(steps, "e2e: pill-e2e --fast (Chrome)").map((s) => s.name), ["e2e: build", "e2e: build pill-node", "e2e: pill-e2e --fast (Chrome)"]);
  assert.deepEqual(stepsFor(steps, "client/app: npm test (Chrome)").map((s) => s.name), ["e2e: build", "e2e: build pill-node", "client/app: npm test (Chrome)"], "a bisect probe of app builds the hub and pill-node first");
  assert.deepEqual(stepsFor(steps, "rust: pill workspace doc tests").map((s) => s.name), ["rust: pill workspace doc tests"]);
  assert.deepEqual(stepsFor(steps, "not planned"), [], "not planned at this commit: nothing to run");

  // N-a: with the boot gate's tests in the tree, they run on the app e2e: build built, Chrome required, before npm test.
  const gated = has(["pill/Cargo.toml", "pill/client/app/package.json", "pill/e2e/scripts/offbox-verify.sh", "pill/scripts/tests/app-boot-gate.sh"]);
  const withGate = fullSuite(gated);
  assert.deepEqual(withGate.map((s) => s.name).slice(-4), ["e2e: build", "client/app: boot gate (Chrome)", "client/app: npm test (Chrome)", "e2e: pill-e2e --fast (Chrome)"]);
  const gate = withGate.find((s) => s.name === "client/app: boot gate (Chrome)");
  assert.equal(gate.suite, "app");
  assert.equal(gate.cwd, ".");
  assert.deepEqual(gate.needs, ["e2e: build"]);
  assert.match(gate.cmd, /CHROME="\$\{CHROME:-\$\{PILL_CHROME_BIN:-\$\(sh pill\/client\/sync\/bench\/chrome\.sh\)\}\}" && export CHROME && /);
  assert.match(gate.cmd, /APP_BOOT_GATE_REQUIRED=1 APP_BOOT_GATE_DIST=pill\/client\/app\/dist bash pill\/scripts\/tests\/app-boot-gate\.sh$/);
  assert.deepEqual(stepsFor(withGate, "client/app: boot gate (Chrome)").map((s) => s.name), ["e2e: build", "client/app: boot gate (Chrome)"], "a bisect probe of the gate builds first");
  assert.deepEqual(fullSuite(gated, { suite: ["app"] }).map((s) => s.name), ["e2e: build", "client/app: boot gate (Chrome)", "client/app: npm test (Chrome)"]);
  assert.ok(!fullSuite(gated, { suite: ["e2e"] }).some((s) => s.name.includes("boot gate")), "--suite e2e: not the app's gate");
  assert.ok(!fullSuite(has(["pill/client/app/package.json", "pill/scripts/tests/app-boot-gate.sh"])).some((s) => s.name.includes("boot gate")), "no build, no dist: no gate");
  assert.equal(slugOf("client/app: boot gate (Chrome)"), "client-app-boot-gate-chrome");

  // The swipe-back suites again in a full Chrome: chrome.sh's headless shell has no overscroll Back of its own to catch.
  const full = "client/app: swipe-back (full Chrome)";
  const fullRunner = "pill/client/app/tools/full-chrome-tests.mjs";
  const swiped = has(["pill/client/app/package.json", "pill/e2e/scripts/offbox-verify.sh", runner, fullRunner]);
  assert.deepEqual(fullSuite(swiped).map((s) => s.name), ["e2e: build", "client/app: npm test (Chrome)", full, "e2e: pill-e2e --fast (Chrome)"]);
  const { needs, cwd, cmd, suite } = fullSuite(swiped).find((s) => s.name === full);
  assert.deepEqual({ needs, cwd, cmd, suite }, { needs: ["e2e: build"], cwd: "pill/client/app", cmd: "npm run test:full-chrome", suite: "app" });
  assert.deepEqual(stepsFor(fullSuite(swiped), full).map((s) => s.name), ["e2e: build", full], "a bisect probe of it builds first, and runs no other suite");
  assert.ok(!fullSuite(swiped, { suite: ["e2e"] }).some((s) => s.name === full), "--suite e2e: not the app's");
  assert.ok(!fullSuite(all).some((s) => s.name === full), "a commit from before the runner: its chrome.sh knows no --full");
  assert.ok(!fullSuite(has(["pill/client/app/package.json", fullRunner])).some((s) => s.name === full), "no build, no hub: the suites would skip themselves");
  assert.equal(slugOf(full), "client-app-swipe-back-full-chrome");
  // The script it names, and the runner that goes by.
  const root = resolve(dirname(fileURLToPath(import.meta.url)), "../../..");
  assert.match(JSON.parse(readFileSync(join(root, "pill/client/app/package.json"), "utf8")).scripts["test:full-chrome"], /node tools\/full-chrome-tests\.mjs$/);
  assert.ok(existsSync(join(root, fullRunner)));
});

test("--suite app-unit, app-browser: app in parts, for several boxes; a browser shard is a step of its own", () => {
  const has = (paths) => ({ exists: (p) => paths.includes(p) });
  const app = "pill/client/app";
  const before = [`${app}/package.json`, "pill/e2e/scripts/offbox-verify.sh", "pill/scripts/tests/app-boot-gate.sh", `${app}/tools/run-tests.mjs`, `${app}/tools/full-chrome-tests.mjs`];
  const tree = has([...before, `${app}/tools/test-shard.mjs`]);
  const names = (suite, over = {}) => fullSuite(tree, { suite, ...over }).map((s) => s.name);
  const gate = "client/app: boot gate (Chrome)";
  const swipe = "client/app: swipe-back (full Chrome)";
  const whole = ["e2e: build", gate, "client/app: npm test (Chrome)", swipe];

  assert.deepEqual(names(["app-unit"]), ["e2e: build", gate, "client/app: test:unit", swipe]);
  assert.deepEqual(names(["app-browser"]), ["e2e: build", "client/app: test:browser (Chrome)"]);
  assert.deepEqual(names(["app-unit", "app-browser"]), ["e2e: build", gate, "client/app: test:unit", "client/app: test:browser (Chrome)", swipe]);
  assert.deepEqual(names(["app"]), whole);
  assert.deepEqual(names(["app", "app-unit", "app-browser"]), whole, "app is the whole: nothing twice");
  assert.deepEqual(names(null), [...whole, "e2e: pill-e2e --fast (Chrome)"], "neither is in the default");

  const stepOf = (suite, name, fs = tree, browserShard = null) => fullSuite(fs, { suite, browserShard }).find((s) => s.name === name);
  const unit = stepOf(["app-unit"], "client/app: test:unit");
  assert.deepEqual([unit.cwd, unit.needs, unit.cmd], [app, ["e2e: build"], "node tools/built-dist.mjs && node tools/run-tests.mjs unit"]);
  const all = stepOf(["app-browser"], "client/app: test:browser (Chrome)");
  assert.deepEqual([all.cwd, all.needs], [app, ["e2e: build"]]);
  assert.match(all.cmd, /PILL_CHROME_BIN="\$CHROME".* && node tools\/built-dist\.mjs && node tools\/run-tests\.mjs browser$/);

  const third = "client/app: test:browser 3/8 (Chrome)";
  assert.deepEqual(names(["app-browser"], { browserShard: "3/8" }), ["e2e: build", third]);
  assert.match(stepOf(["app-browser"], third, tree, "3/8").cmd, / && node tools\/run-tests\.mjs browser --shard 3\/8$/);
  assert.match(stepOf(["app-browser"], third, has(before), "3/8").cmd, / && node tools\/run-tests\.mjs browser$/, "a commit from before shards: all of them, under the same name");
  assert.deepEqual(fullSuite(has([`${app}/package.json`]), { suite: ["app-unit", "app-browser"] }), [], "a commit from before the runner has no parts");
  assert.deepEqual(fullSuite(has([`${app}/package.json`, `${app}/tools/run-tests.mjs`]), { suite: ["app-unit", "app-browser"] }).map((s) => [s.name, s.pkg, s.needs]), [["client/app: test:unit", app, undefined], ["client/app: test:browser (Chrome)", app, undefined]], "no e2e script: the verifier installs");

  const slugs = ["client/app: npm test (Chrome)", "client/app: test:unit", "client/app: test:browser (Chrome)", ...["1/12", "11/2", "1/2", "2/2", "3/8"].map((s) => `client/app: test:browser ${s} (Chrome)`)].map(slugOf);
  assert.equal(new Set(slugs).size, slugs.length, "no two share an incident");
  for (const s of slugs) assert.match(`inc.${s}`, /^[a-z][a-z0-9_.-]{0,63}$/);

  // The runner takes what the steps give it: told here, where it runs nothing, by a shard it refuses as one.
  const root = resolve(dirname(SCRIPT), "../..");
  for (const f of ["run-tests", "test-shard", "built-dist"]) assert.ok(existsSync(join(root, app, `tools/${f}.mjs`)), f);
  const r = spawnSync(process.execPath, ["tools/run-tests.mjs", "browser", "--shard", "9/8"], { cwd: join(root, app), encoding: "utf8" });
  assert.equal(r.status, 2);
  assert.match(r.stderr, /--shard is K\/N/);
});

test("parseArgs: --browser-shard goes with app-browser alone; --hosted-repo is a repository's name", () => {
  const parse = (...args) => parseArgs(["--dry-run", ...args], {});
  const o = parse("--suite", "app-unit,app-browser", "--browser-shard", "3/8", "--hosted-repo=pill-tech/pill");
  assert.deepEqual([o.suite, o.browserShard, o.hostedRepo], [["app-unit", "app-browser"], "3/8", "pill-tech/pill"]);
  assert.deepEqual([parse().browserShard, parse().hostedRepo], [null, null]);
  for (const bad of ["", "3", "0/8", "9/8", "01/8", "1/8;id", "a/b"]) assert.throws(() => parse("--suite", "app-browser", `--browser-shard=${bad}`), (e) => e instanceof UsageError && /K\/N/.test(e.message), bad);
  for (const suite of [[], ["--suite", "app"], ["--suite", "app,app-browser"], ["--suite", "app-unit"]]) assert.throws(() => parse(...suite, "--browser-shard", "1/8"), /for --suite app-browser/, suite.join(" "));
  for (const bad of ["", "pill", "https://github.com/pill-tech/pill", "a/b/c", "../x", "a/b?c"]) assert.throws(() => parse(`--hosted-repo=${bad}`), /OWNER\/NAME/, bad);
  assert.throws(() => parse("--hosted-repo", "o/r", "--verify-cmd", "true"), /--verify-cmd/);
});

test("the verifier runs the shard it was given, and a bisect probe of it builds first", (t) => {
  const fx = fixture(t);
  const app = "pill/client/app";
  fx.land({ "pill/e2e/scripts/offbox-verify.sh": "", [`${app}/package.json`]: "{}", [`${app}/tools/run-tests.mjs`]: "", [`${app}/tools/test-shard.mjs`]: "" });
  const git = makeGit(fx.runner);
  sh(fx.runner, "fetch", "--quiet", "origin");
  const o = opts(fx, { suite: ["app-browser"], browserShard: "2/4", steps: [], stepTimeoutMs: 60_000 });
  const worktree = makeWorktree(git, o.logDir);
  t.after(() => worktree.dispose());
  const ran = [];
  const verify = makeSuiteVerifier({ git, worktree, opts: o, fsOf: treeFs, runStep: (step) => (ran.push(step), { code: 0, stdout: "", stderr: "" }) });
  const step = "client/app: test:browser 2/4 (Chrome)";
  assert.equal(verify({ tip: fx.originMain() }).ok, true);
  assert.equal(verify({ tip: fx.originMain(), onlyStep: step }).ok, true);
  assert.deepEqual(ran.map((s) => s.name), ["e2e: build", step, "e2e: build", step]);
  assert.match(ran[1].cmd, /browser --shard 2\/4$/);
});

test("laneOf: the wiki's lanes, heaviest wins", () => {
  assert.equal(laneOf(["pill/client/app/src/x.ts", "pill/scripts/a.mjs", "docs/x.md"]), "A");
  assert.equal(laneOf(["pill/client/app/src/x.ts", "pill/crates/node/src/lib.rs"]), "B");
  assert.equal(laneOf(["crates/harness/src/lib.rs"]), "B");
  assert.equal(laneOf(["pill/crates/node/src/lib.rs", "pill/crates/hub/src/lib.rs"]), "C");
  assert.equal(laneOf(["pill/crates/sandbox-boat/src/lib.rs"]), "C");
});

test("culpritInfo: merge-train merges, squashes with the trailer, plain (#N) commits, and nothing", (t) => {
  const fx = fixture(t);
  const git = makeGit(fx.dev);
  const m = fx.merge("feat/a", { "a.txt": "a\n" }, { lane: "B", item: "itm_01ABC" });
  const info = culpritInfo(git, m.sha);
  assert.deepEqual({ seq: info.seq, branch: info.branch, lane: info.lane, item: info.item, merge: info.merge, subject: info.subject }, { seq: m.seq, branch: "feat/a", lane: "B", item: "itm_01ABC", merge: true, subject: `Merge branch 'feat/a' (#${m.seq})` });
  assert.ok(m.reviewed.startsWith(info.reviewed));
  const squash = fx.land({ "b.txt": "b\n" }, "feat: thing\n\nbody\n\nmerge-train: lane C, reviewed abcdef0123 (#16555)");
  assert.deepEqual((({ seq, lane, branch }) => ({ seq, lane, branch }))(culpritInfo(git, squash)), { seq: 16555, lane: "C", branch: null });
  const pr = fx.land({ "c.txt": "c\n" }, "fix: x (#9926)");
  assert.equal(culpritInfo(git, pr).seq, 9926);
  const bare = culpritInfo(git, fx.land({ "d.txt": "d\n" }, "chore: y"));
  assert.equal(bare.seq, null);
  assert.equal(bare.author, "Test <test@example.com>");
});

// ---------------------------------------------------------------------------
// Ticks

test("seed: no state and a green head records last_green; the next tick at the same head is idle and runs nothing", (t) => {
  const { fx, board, tick } = setup(t);
  const v = mockVerifier(fx);
  const s = tick(v);
  assert.equal(s.status, "seeded");
  assert.equal(board.labels(board.state).last_green, fx.originMain());
  assert.equal(board.labels(board.state).lock, "free", "lock given back");
  assert.equal(board.labels(board.state).head, fx.originMain());
  const again = tick(v);
  assert.equal(again.status, "idle");
  assert.equal(v.calls.length, 1);
  assert.equal(board.posts("ops/deploys", "incident").length, 0);
});

test("green advance: new merges on a green main move last_green to head with one full-suite run", (t) => {
  const { fx, board, tick } = setup(t);
  const v = mockVerifier(fx);
  tick(v);
  fx.merge("feat/a", { "a.txt": "a\n" });
  fx.merge("feat/b", { "b.txt": "b\n" });
  const s = tick(v);
  assert.equal(s.status, "green");
  assert.equal(board.labels(board.state).last_green, fx.originMain());
  assert.equal(v.calls.length, 2);
  assert.equal(v.calls[1].onlyStep, null);
});

test("red: bisected over first-parent merges to the exact culprit; P0 incident on ops/deploys; reply on its waves/merges root", (t) => {
  const { fx, board, tick, git } = setup(t);
  const v = mockVerifier(fx);
  tick(v);
  const green = fx.originMain();
  fx.merge("feat/a", { "a.txt": "a\n" });
  const bad = fx.merge("feat/bad", { "BROKEN.txt": "x\n", "c.txt": "c\n" }, { item: "itm_BAD" });
  fx.merge("feat/d", { "d.txt": "d\n" });
  fx.merge("feat/e", { "e.txt": "e\n" });
  board.addRoot(bad.seq, { status: "merged", lane: "A", branch: "feat/bad" });
  v.calls.length = 0;
  const s = tick(v);
  assert.equal(s.status, "red");
  assert.equal(s.culprit, bad.sha);
  assert.equal(s.culpritInfo.seq, bad.seq);
  // The bisect only ever builds main's own (first-parent) commits.
  const range = firstParentRange(git, green, fx.originMain());
  assert.equal(range.length, 4);
  for (const c of v.calls) assert.ok(c.tip === green || range.includes(c.tip) , `ran ${c.tip}`);
  assert.equal(v.calls[0].onlyStep, null, "full suite first");
  assert.deepEqual(v.calls[1], { tip: green, onlyStep: "mock check" }, "then last green on the failing step");
  assert.ok(v.calls.slice(1).every((c) => c.onlyStep === "mock check"), "bisect runs the failing step alone");
  assert.equal(v.calls.filter((c) => c.tip === bad.sha).length, 2, "culprit confirmed by a second run");
  const [inc] = board.posts("ops/deploys", "incident");
  assert.ok(inc, "incident filed");
  assert.deepEqual(
    (({ kind, severity, status, source, culprit, last_green, red_head, step, merge_seq }) => ({ kind, severity, status, source, culprit, last_green, red_head, step, merge_seq }))(inc.labels),
    { kind: "incident", severity: "p0", status: "open", source: "green-main-watch", culprit: bad.sha, last_green: green, red_head: fx.originMain(), step: "mock check", merge_seq: String(bad.seq) },
  );
  assert.match(inc.body, /P0 green-main-watch/);
  assert.match(inc.body, /found BROKEN\.txt/);
  assert.match(inc.body, /itm_BAD/);
  assert.match(board.msgs.get(bad.seq).replies[0], /turned main red.*\. Fix it, then enqueue again\.$/);
  assert.match(board.msgs.get(bad.seq).replies[0], new RegExp(`#${inc.seq}`));
  const st = board.labels(board.state);
  assert.equal(st.last_green, green, "last_green stays at the green commit");
  assert.equal(st.culprit, bad.sha);
  assert.equal(st.incident, String(inc.seq));
  assert.equal(st.red_step, "mock check");
  assert.equal(st.lock, "free");
  assert.equal(fx.originMain(), board.labels(board.state).red_head, "no revert by default: main untouched");
});

test("still red: one reply per new head on the open incident, no second bisect; the same red head again runs nothing", (t) => {
  const { fx, board, tick } = setup(t);
  const v = mockVerifier(fx);
  tick(v);
  fx.merge("feat/bad", { "BROKEN.txt": "x\n" });
  tick(v);
  const [inc] = board.posts("ops/deploys", "incident");
  fx.merge("feat/more", { "more.txt": "m\n" });
  v.calls.length = 0;
  const s = tick(v);
  assert.equal(s.status, "still-red");
  assert.equal(v.calls.length, 1, "full suite only");
  assert.equal(board.posts("ops/deploys", "incident").length, 1);
  assert.match(inc.replies.at(-1), /still red/);
  v.calls.length = 0;
  assert.equal(tick(v).status, "still-red");
  assert.equal(v.calls.length, 0, "a head already found red is not run again");
  assert.equal(inc.replies.length, 1);
});

test("recovered: a fix lands, main is green again, the incident is resolved and the state cleared", (t) => {
  const { fx, board, tick } = setup(t);
  const v = mockVerifier(fx);
  tick(v);
  fx.merge("feat/bad", { "BROKEN.txt": "x\n" });
  tick(v);
  const [inc] = board.posts("ops/deploys", "incident");
  fx.merge("fix/bad", { "BROKEN.txt": null });
  const s = tick(v);
  assert.equal(s.status, "recovered");
  assert.equal(inc.labels.status, "resolved");
  assert.equal(inc.labels.green, fx.originMain());
  assert.match(inc.replies.at(-1), /resolved.*passes at/);
  const st = board.labels(board.state);
  assert.equal(st.last_green, fx.originMain());
  for (const k of ["incident", "culprit", "red_head", "red_step", "revert"]) assert.equal(st[k], undefined, k);
});

test("a second, different red step while an incident is open is bisected and filed on its own", (t) => {
  const { fx, board, tick } = setup(t);
  let step = "mock check";
  const v0 = mockVerifier(fx);
  const v = (a) => {
    const r = v0(a);
    return r.ok ? r : { ...r, failed: step };
  };
  tick(v);
  fx.merge("feat/bad", { "BROKEN.txt": "x\n" });
  tick(v);
  fx.merge("feat/bad2", { "BROKEN2.txt": "x\n" });
  step = "other check";
  const s = tick(v);
  assert.equal(s.status, "red");
  assert.equal(board.posts("ops/deploys", "incident").length, 2);
});

test("base-red: the last green fails the same step now (flaky test or a changed box): P1, nobody blamed, nothing bisected", (t) => {
  const { fx, board, tick } = setup(t);
  tick(mockVerifier(fx));
  fx.merge("feat/a", { "a.txt": "a\n" });
  fx.merge("feat/b", { "b.txt": "b\n" });
  const v = mockVerifier(fx, { alwaysRed: true });
  const s = tick(v);
  assert.equal(s.status, "base-red");
  assert.equal(v.calls.length, 2, "head, then last green; no bisect");
  const [inc] = board.posts("ops/deploys", "incident");
  assert.equal(inc.labels.severity, "p1");
  assert.equal(inc.labels.culprit, "none");
});

test("flaky: the culprit passes when run again: P1 flaky incident, nothing reverted even with --revert main", (t) => {
  const { fx, board, tick } = setup(t);
  tick(mockVerifier(fx));
  const bad = fx.merge("feat/bad", { "BROKEN.txt": "x\n" });
  fx.merge("feat/x", { "x.txt": "x\n" });
  const before = fx.originMain();
  const s = tick(mockVerifier(fx, { flaky: bad.sha }), { revert: "main" });
  assert.equal(s.status, "flaky");
  const [inc] = board.posts("ops/deploys", "incident");
  assert.equal(inc.labels.severity, "p1");
  assert.equal(inc.labels.flaky, "true");
  assert.equal(fx.originMain(), before);
});

test("infra: a check killed twice stops the tick as infra-error: no incident, lock given back, retried next tick", (t) => {
  const { fx, board, tick } = setup(t);
  tick(mockVerifier(fx));
  fx.merge("feat/a", { "a.txt": "a\n" });
  const v = mockVerifier(fx, { infraAt: () => true });
  const s = tick(v);
  assert.equal(s.status, "infra-error");
  assert.equal(v.calls.length, 2, "killed, run once more, killed again");
  assert.equal(board.posts("ops/deploys", "incident").length, 0);
  assert.equal(board.labels(board.state).lock, "free");
  assert.equal(board.labels(board.state).last_checked, fx.originMain());
  assert.equal(tick(mockVerifier(fx)).status, "green", "not mistaken for an already-red head");
});

test("last green: a git merge-base that does not start stops the tick (no P0, last green kept, lock free); the next one finds the culprit", (t) => {
  const { fx, board, state, git, tick } = setup(t);
  tick(mockVerifier(fx));
  const green = fx.originMain();
  const bad = fx.merge("feat/bad", { "BROKEN.txt": "x\n" });
  const unstarted = Object.assign((args, o) => git(args, o), git, { try: (args, o = {}) => git.try(args, args.includes("--is-ancestor") ? { ...o, cwd: join(fx.root, "gone") } : o) });
  const v = mockVerifier(fx);
  assert.throws(() => runTick(opts(fx), { git: unstarted, board, state, verify: v, log: () => {}, sleep: () => {} }), /git merge-base --is-ancestor .* failed: .*ENOENT/);
  assert.equal(v.calls.length, 0);
  assert.equal(board.posts("ops/deploys", "incident").length, 0);
  assert.equal(board.labels(board.state).last_green, green);
  assert.equal(board.labels(board.state).lock, "free");
  const s = tick(mockVerifier(fx));
  assert.deepEqual([s.status, s.culprit], ["red", bad.sha]);
});

test("no baseline: a red head with nothing known green files a P0 with no culprit; --last-green seeds a bisect instead", (t) => {
  const { fx, board, tick } = setup(t);
  const green = fx.originMain();
  const bad = fx.merge("feat/bad", { "BROKEN.txt": "x\n" });
  const s = tick(mockVerifier(fx));
  assert.equal(s.status, "no-baseline-red");
  assert.equal(board.posts("ops/deploys", "incident")[0].labels.culprit, "unknown");

  const other = setup(t);
  other.fx.merge("feat/ok", { "ok.txt": "1\n" });
  const g2 = other.fx.originMain();
  const b2 = other.fx.merge("feat/bad", { "BROKEN.txt": "x\n" });
  const s2 = other.tick(mockVerifier(other.fx), { lastGreen: g2 });
  assert.equal(s2.status, "red");
  assert.equal(s2.culprit, b2.sha);
  assert.ok(green && bad);
});

test("history rewritten: a last_green no longer on main's history starts over from head", (t) => {
  const { fx, board, tick } = setup(t);
  board.label(board.state, { set: { last_green: "0123456789abcdef0123456789abcdef01234567" } });
  const s = tick(mockVerifier(fx));
  assert.equal(s.status, "seeded");
  assert.match(s.notes.join("\n"), /not in this clone/);
});

test("heartbeat: every verify run refreshes the claim; a lock taken away mid-tick stops the tick", (t) => {
  const { fx, board, tick } = setup(t);
  tick(mockVerifier(fx));
  fx.merge("feat/bad", { "BROKEN.txt": "x\n" });
  const beats = () => board.writes.filter((w) => w.label === board.state && w.set.claimed_at && !w.set.lock).length;
  const v = mockVerifier(fx);
  const before = beats();
  tick(v);
  assert.ok(beats() - before >= v.calls.length, "a heartbeat after each verify run (the real verifier beats inside it too)");
  fx.merge("feat/more", { "m.txt": "m\n" });
  fx.merge("feat/bad2", { "BROKEN2.txt": "x\n" });
  const steal = mockVerifier(fx, { onCall: ({ n }) => n === 1 && board.label(board.state, { set: { holder: "thr_THIEF", run: "run_T" } }) });
  const posts = board.writes.filter((w) => w.post || w.reply).length;
  assert.throws(() => tick((a) => steal(a)), /state lock lost/);
  assert.equal(board.writes.filter((w) => w.post || w.reply).length, posts, "nothing posted after the claim was lost");
  assert.equal(board.labels(board.state).holder, "thr_THIEF", "the new holder's lock is left alone");
});

test("lock busy: another watcher's claim keeps everything untouched (exit 3 path)", (t) => {
  const { fx, board, tick } = setup(t);
  board.label(board.state, { set: { lock: "claimed", holder: "thr_OTHER", run: "run_1", claimed_at: String(Date.now()) } });
  const v = mockVerifier(fx);
  const s = tick(v);
  assert.equal(s.status, "lock-busy");
  assert.equal(s.lockHolder, "thr_OTHER");
  assert.equal(v.calls.length, 0);
  assert.equal(board.labels(board.state).holder, "thr_OTHER");
});

// ---------------------------------------------------------------------------
// Reverts

test("makeRevert: a merge reverted with plumbing (first parent), later changes kept; a conflicting revert says so", (t) => {
  const fx = fixture(t);
  const git = makeGit(fx.runner);
  const bad = fx.merge("feat/bad", { "BROKEN.txt": "x\n", "shared.txt": "one\nTWO\nthree\n" });
  fx.merge("feat/later", { "later.txt": "l\n" });
  sh(fx.runner, "fetch", "--quiet", "origin");
  const head = sh(fx.runner, "rev-parse", "origin/main");
  const r = makeRevert(git, bad.sha, head, { why: "because" });
  assert.equal(r.ok, true);
  assert.deepEqual(r.files.sort(), ["BROKEN.txt", "shared.txt"]);
  assert.equal(sh(fx.runner, "show", `${r.commit}:shared.txt`), "one\ntwo\nthree");
  assert.equal(sh(fx.runner, "show", `${r.commit}:later.txt`), "l");
  assert.equal(sh(fx.runner, "rev-parse", `${r.commit}^`), head);
  assert.match(sh(fx.runner, "log", "-1", "--format=%B", r.commit), new RegExp(`^Revert "Merge branch 'feat/bad' \\(#${bad.seq}\\)"\\n\\nThis reverts commit ${bad.sha}\\.\\n\\nbecause`));

  fx.merge("feat/clash", { "shared.txt": "one\nTWO-and-more\nthree\n" });
  sh(fx.runner, "fetch", "--quiet", "origin");
  const c = makeRevert(git, bad.sha, sh(fx.runner, "rev-parse", "origin/main"));
  assert.equal(c.ok, false);
  assert.deepEqual(c.conflicts, ["shared.txt"]);

  // A merge-tree that does not start is code 1 as well, and no conflict.
  const unstarted = Object.assign((args, o) => git(args, o), git, { try: (args, o = {}) => git.try(args, args[0] === "merge-tree" ? { ...o, cwd: join(fx.root, "gone") } : o) });
  assert.throws(() => makeRevert(unstarted, bad.sha, head), /git merge-tree .* failed: .*ENOENT/);
});

test("--revert main: the culprit is reverted on main under main-push, fast-forward; incident and state say so", (t) => {
  const { fx, board, tick } = setup(t);
  tick(mockVerifier(fx));
  const bad = fx.merge("feat/bad", { "BROKEN.txt": "x\n" });
  board.addRoot(bad.seq, { status: "merged", lane: "A", branch: "feat/bad" });
  fx.merge("feat/ok", { "ok.txt": "ok\n" });
  const redHead = fx.originMain();
  const s = tick(mockVerifier(fx), { revert: "main" });
  assert.equal(s.status, "red");
  assert.equal(s.revert.pushed, "main");
  const main = fx.originMain();
  assert.equal(sh(fx.origin, "rev-parse", "main^"), redHead, "fast-forward onto the red head");
  assert.ok(!fx.has(main, "BROKEN.txt"));
  assert.ok(fx.has(main, "ok.txt"), "the later merge is kept");
  assert.match(fx.log()[0], /^Revert "Merge branch 'feat\/bad'/);
  const [inc] = board.posts("ops/deploys", "incident");
  assert.equal(inc.labels.revert, main);
  assert.match(inc.replies.at(-1), /Reverted on main/);
  assert.equal(decodeIncident(board.labels(board.state)[`inc.${slugOf(inc.labels.step)}`]).revert, main);
  assert.equal(board.labels(LOCKS["main-push"]).lock, "free");
  assert.ok(board.writes.some((w) => w.label === LOCKS["main-push"] && w.set.lock === "claimed"));
  assert.match(board.msgs.get(bad.seq).replies[0], /turned main red.*Reverted in/s);
  // Next tick: main (with the revert) is green; the incident is resolved.
  assert.equal(tick(mockVerifier(fx)).status, "recovered");
  assert.equal(inc.labels.status, "resolved");
});

test("--revert main: main moved during the revert check: main-push let go, made again, checked again, then pushed fast-forward", (t) => {
  const { fx, board, tick } = setup(t);
  tick(mockVerifier(fx));
  fx.merge("feat/bad", { "BROKEN.txt": "x\n" });
  let landed = null;
  const revertChecks = [];
  const v = mockVerifier(fx, {
    onCall: ({ tip }) => {
      // A revert's own check: the tip is a commit main has never had.
      if (spawnSync("git", ["merge-base", "--is-ancestor", tip, "main"], { cwd: fx.origin }).status === 0) return;
      revertChecks.push({ tip, mainPush: { ...board.labels(LOCKS["main-push"]) } });
      if (!landed) landed = fx.land({ "other-lane.txt": "o\n" });
    },
  });
  const s = tick(v, { revert: "main" });
  assert.equal(s.revert.pushed, "main");
  assert.equal(s.revert.onto, landed);
  assert.equal(s.revert.attempts, 2);
  assert.equal(sh(fx.origin, "rev-parse", "main^"), landed);
  assert.ok(fx.has("main", "other-lane.txt") && !fx.has("main", "BROKEN.txt"));
  // P2-4: the re-made revert was checked, with main-push free while it ran, and that very commit is what landed.
  assert.equal(revertChecks.length, 2, "the first revert and the re-made one");
  assert.equal(revertChecks[1].tip, fx.originMain());
  for (const c of revertChecks) assert.equal(c.mainPush.lock, "free", "main-push is never held across a check");
  assert.equal(board.labels(LOCKS["main-push"]).lock, "free");
  assert.equal(board.labels(LOCKS["main-push"]).head, fx.originMain(), "released with the pushed revert as head");
  assert.match(board.posts("ops/deploys", "incident")[0].replies.at(-1), /Reverted on main .*checked on the main it was pushed onto/);
});

test("--revert main: main moved and the re-made revert is red: nothing pushed, main-push free, the incident says why", (t) => {
  const { fx, board, tick } = setup(t);
  tick(mockVerifier(fx));
  fx.merge("feat/bad", { "BROKEN.txt": "x\n" });
  let landed = null;
  const v = mockVerifier(fx, {
    onCall: ({ tip }) => {
      if (!landed && spawnSync("git", ["merge-base", "--is-ancestor", tip, "main"], { cwd: fx.origin }).status !== 0) landed = fx.land({ "BROKEN-other.txt": "o\n" }, "a second regression lands meanwhile");
    },
  });
  const s = tick(v, { revert: "main" });
  assert.equal(s.revert.pushed, undefined);
  assert.match(s.revert.reason, /main moved to .* still red with the revert/);
  assert.equal(fx.originMain(), landed, "main untouched by the watcher");
  assert.equal(board.labels(LOCKS["main-push"]).lock, "free");
  assert.match(board.posts("ops/deploys", "incident")[0].replies.at(-1), /No revert: main moved/);
});

test("--revert main: main-push held by someone else: nothing pushed, the incident says why", (t) => {
  const { fx, board, tick } = setup(t);
  tick(mockVerifier(fx));
  fx.merge("feat/bad", { "BROKEN.txt": "x\n" });
  const before = fx.originMain();
  board.label(LOCKS["main-push"], { set: { lock: "claimed", holder: "thr_TRAIN" } });
  const s = tick(mockVerifier(fx), { revert: "main" });
  assert.equal(s.revert.pushed, undefined);
  assert.match(s.revert.reason, /held by thr_TRAIN/);
  assert.equal(fx.originMain(), before);
  assert.match(board.posts("ops/deploys", "incident")[0].replies.at(-1), /No revert: main-push/);
  assert.equal(board.labels(LOCKS["main-push"]).holder, "thr_TRAIN");
});

test("--revert queue: pushed to wip/green-main-revert-<sha> and enqueued p0 on waves/merges in the culprit's lane", (t) => {
  const { fx, board, tick } = setup(t);
  tick(mockVerifier(fx));
  const bad = fx.merge("feat/bad", { "BROKEN.txt": "x\n" }, { lane: "B" });
  const before = fx.originMain();
  const s = tick(mockVerifier(fx), { revert: "queue" });
  assert.equal(s.revert.pushed, "queue");
  assert.equal(fx.originMain(), before, "main itself untouched: the train lands it");
  const branch = `wip/green-main-revert-${bad.sha.slice(0, 10)}`;
  assert.equal(fx.originRef(`refs/heads/${branch}`), s.revert.commit);
  const [root] = board.posts("waves/merges");
  assert.deepEqual(
    (({ status, lane, branch: b, commit, tier, priority, kind, reverts }) => ({ status, lane, branch: b, commit, tier, priority, kind, reverts }))(root.labels),
    { status: "ready", lane: "B", branch, commit: s.revert.commit, tier: "0", priority: "p0", kind: "revert", reverts: bad.sha },
  );
  assert.match(board.posts("ops/deploys", "incident")[0].replies.at(-1), new RegExp(`enqueued as p0 .*#${root.seq}`));
});

const AI_COMMITTER = { GIT_COMMITTER_NAME: "Claude Opus 5.5", GIT_COMMITTER_EMAIL: "noreply@anthropic.com" };

/** A git whose `commit-tree` alone runs as `who`: the runner's identity (git var) stays clean, the revert it makes does not. */
function gitCommittingAs(repo, who) {
  const base = makeGit(repo);
  const as = (args, o = {}) => (args[0] === "commit-tree" ? { ...o, env: { ...o.env, ...who } } : o);
  const git = (args, o = {}) => base(args, as(args, o));
  git.try = (args, o = {}) => base.try(args, as(args, o));
  git.repo = base.repo;
  git.env = base.env;
  return git;
}

test("revert AI guard: a runner whose git identity is AI-attributed makes no revert; nothing checked, locked or pushed", (t) => {
  const { fx, board, state, tick } = setup(t);
  tick(mockVerifier(fx));
  fx.merge("feat/bad", { "BROKEN.txt": "x\n" });
  const before = fx.originMain();
  const git = makeGit(fx.runner, AI_COMMITTER);
  const s = runTick(opts(fx, { revert: "main" }), { git, board, state, verify: mockVerifier(fx), log: () => {}, sleep: () => {} });
  assert.equal(s.status, "red");
  assert.equal(s.revert.pushed, undefined);
  assert.equal(s.revert.commit, undefined, "no revert made, so none checked");
  assert.match(s.revert.reason, /runner's git identity is AI-attributed \(committer: Claude Opus 5\.5 <noreply@anthropic\.com>\): no revert made; AI attribution guard/);
  assert.equal(fx.originMain(), before);
  assert.ok(!board.writes.some((w) => w.label === LOCKS["main-push"]), "main-push never touched");
  assert.match(board.posts("ops/deploys", "incident")[0].replies.at(-1), /No revert: the runner's git identity is AI-attributed/);
});

for (const revert of ["main", "queue"]) {
  test(`revert AI guard: --revert ${revert}: a revert commit carrying an AI committer is scanned and never pushed`, (t) => {
    const { fx, board, state } = setup(t);
    const git = gitCommittingAs(fx.runner, AI_COMMITTER);
    const tick = (verify, o = {}) => runTick(opts(fx, o), { git, board, state, verify, log: () => {}, sleep: () => {} });
    tick(mockVerifier(fx));
    const bad = fx.merge("feat/bad", { "BROKEN.txt": "x\n" });
    const before = fx.originMain();
    const s = tick(mockVerifier(fx), { revert });
    assert.equal(s.status, "red");
    assert.equal(s.revert.pushed, undefined);
    assert.match(s.revert.commit, /^[0-9a-f]{40}$/, "made and checked, then held back");
    assert.match(s.revert.reason, new RegExp(`^1 AI author or committer on the revert ${s.revert.commit.slice(0, 10)} \\(committer: Claude Opus 5\\.5 <noreply@anthropic\\.com>\\): not pushed; AI attribution guard`));
    assert.equal(fx.originMain(), before);
    assert.equal(fx.originRef(`refs/heads/wip/green-main-revert-${bad.sha.slice(0, 10)}`), null);
    assert.equal(board.posts("waves/merges").length, 0);
    assert.ok(!board.writes.some((w) => w.label === LOCKS["main-push"]), "main-push never taken");
    assert.match(board.posts("ops/deploys", "incident")[0].replies.at(-1), /No revert: 1 AI author or committer on the revert/);
  });
}

test("revert AI guard: a scan that cannot run holds the revert, said on the incident, never thrown out of the tick (no duplicate P0)", (t) => {
  const { fx, board, state } = setup(t);
  // git itself works; the scan (wip-common.sh's git log, under git.env) cannot.
  const base = makeGit(fx.runner);
  const git = (args, o) => base(args, o);
  git.try = (args, o) => base.try(args, o);
  git.repo = base.repo;
  git.env = { GIT_DIR: join(fx.root, "no-such-repo.git") };
  const tick = (verify, o = {}) => runTick(opts(fx, o), { git, board, state, verify, log: () => {}, sleep: () => {} });
  tick(mockVerifier(fx));
  fx.merge("feat/bad", { "BROKEN.txt": "x\n" });
  const before = fx.originMain();
  const s = tick(mockVerifier(fx), { revert: "main" });
  assert.equal(s.status, "red");
  assert.equal(s.revert.pushed, undefined);
  assert.match(s.revert.reason, /^AI attribution check failed \(.+\): not pushed$/s);
  assert.equal(fx.originMain(), before);
  assert.ok(!board.writes.some((w) => w.label === LOCKS["main-push"]), "main-push never taken");
  const [inc] = board.posts("ops/deploys", "incident");
  assert.match(inc.replies.at(-1), /No revert: AI attribution check failed/);
  // The incident is on record: the next tick neither files it again nor reverts again.
  tick(mockVerifier(fx), { revert: "main" });
  assert.equal(board.posts("ops/deploys", "incident").length, 1);
  assert.equal(fx.originMain(), before);
});

test("--revert main: a git that does not start holds the revert, said on the incident, main-push free (no duplicate P0)", (t) => {
  // `when`: which call fails to start: the culprit's parent or the merge-tree (making the revert), or main's tip or whether
  // it went on from the one reverted on (after a refused push).
  for (const [when, reason] of [
    ["parent", /^the revert could not be made \(git rev-parse .* failed: .*ENOENT.*\): not pushed$/],
    ["merge-tree", /^the revert could not be made \(git merge-tree .* failed: .*ENOENT.*\): not pushed$/],
    ["ancestor", /^push onto main refused, and where it is now could not be read \(git merge-base --is-ancestor .* failed: .*ENOENT.*\): not pushed$/],
    ["moved", /^push onto main refused, and where it is now could not be read \(git rev-parse .* failed: .*ENOENT.*\): not pushed$/],
  ]) {
    const { fx, board, state } = setup(t);
    const base = makeGit(fx.runner);
    let refused = false;
    const git = Object.assign((args, o) => base(args, o), base, {
      try: (args, o = {}) => {
        const ref = args[0] === "rev-parse" ? args.at(-1) : "";
        const fails = {
          parent: ref.endsWith("^1^{commit}"),
          "merge-tree": args[0] === "merge-tree",
          ancestor: refused && args.includes("--is-ancestor"),
          moved: refused && ref === "refs/remotes/origin/main^{commit}",
        }[when];
        const res = base.try(args, fails ? { ...o, cwd: join(fx.root, "gone") } : o);
        if (args[0] === "push" && res.code !== 0) refused = true;
        return res;
      },
    });
    const tick = (verify, o = {}) => runTick(opts(fx, o), { git, board, state, verify, log: () => {}, sleep: () => {} });
    tick(mockVerifier(fx));
    fx.merge("feat/bad", { "BROKEN.txt": "x\n" });
    let landed = null;
    const v = mockVerifier(fx, {
      onCall: ({ tip }) => {
        // Main moves while the revert is checked, so its push is refused.
        if (["moved", "ancestor"].includes(when) && !landed && spawnSync("git", ["merge-base", "--is-ancestor", tip, "main"], { cwd: fx.origin }).status !== 0) landed = fx.land({ "other-lane.txt": "o\n" });
      },
    });
    const s = tick(v, { revert: "main" });
    assert.equal(s.status, "red", when);
    assert.equal(s.revert.pushed, undefined, when);
    assert.match(s.revert.reason, reason);
    assert.equal(board.labels(LOCKS["main-push"]).lock, "free", `${when}: main-push is not left held`);
    const [inc] = board.posts("ops/deploys", "incident");
    assert.match(inc.replies.at(-1), /No revert: .*ENOENT/);
    refused = false;
    tick(mockVerifier(fx), { revert: "main" });
    assert.equal(board.posts("ops/deploys", "incident").length, 1, `${when}: filed once`);
  }
});

test("revert AI guard: a dry run says what a live run would hold (the runner's identity, or the revert commit)", (t) => {
  for (const [label, makeIt, want] of [
    ["runner", (fx) => makeGit(fx.runner, AI_COMMITTER), /^dry run: the runner's git identity is AI-attributed \(committer: Claude Opus 5\.5 <noreply@anthropic\.com>\): no revert made/],
    ["commit", (fx) => gitCommittingAs(fx.runner, AI_COMMITTER), /^dry run: 1 AI author or committer on the revert [0-9a-f]{10} \(committer: Claude Opus 5\.5 <noreply@anthropic\.com>\): not pushed/],
    ["clean", (fx) => makeGit(fx.runner), /^dry run: nothing pushed$/],
  ]) {
    const fx = fixture(t);
    const inner = new MockBoard();
    const green = fx.originMain();
    fx.merge("feat/bad", { "BROKEN.txt": "x\n" });
    const before = fx.originMain();
    const s = runTick(opts(fx, { dryRun: true, revert: "main", lastGreen: green }), { git: makeIt(fx), board: new DryBoard(inner), state: new MemoryState(), verify: mockVerifier(fx), log: () => {} });
    assert.equal(s.status, "red", label);
    assert.match(s.revert.reason, want, label);
    assert.equal(fx.originMain(), before, label);
    assert.equal(inner.writes.length, 0, label);
  }
});

test("revert refused: a conflicting revert, and one still red (a second culprit), are never pushed", (t) => {
  const { fx, board, tick } = setup(t);
  tick(mockVerifier(fx));
  fx.merge("feat/bad", { "BROKEN.txt": "x\n", "shared.txt": "one\nTWO\nthree\n" });
  fx.merge("feat/clash", { "shared.txt": "one\nTWO-and-more\nthree\n" });
  const before = fx.originMain();
  const s = tick(mockVerifier(fx), { revert: "main" });
  assert.match(s.revert.reason, /conflicts.*shared\.txt/);
  assert.equal(fx.originMain(), before);

  const two = setup(t);
  two.tick(mockVerifier(two.fx));
  two.fx.merge("feat/bad1", { "BROKEN1.txt": "x\n" });
  two.fx.merge("feat/bad2", { "BROKEN2.txt": "x\n" });
  const before2 = two.fx.originMain();
  const s2 = two.tick(mockVerifier(two.fx), { revert: "main" });
  assert.match(s2.revert.reason, /still red with the revert/);
  assert.equal(two.fx.originMain(), before2);
  assert.equal(two.board.labels(LOCKS["main-push"]).lock, "free");
  assert.ok(board);
});

test("dry run: a red main is bisected and its incident and revert written out, but nothing is posted, labelled or pushed", (t) => {
  const fx = fixture(t);
  const inner = new MockBoard();
  const board = new DryBoard(inner);
  const state = new MemoryState();
  const git = makeGit(fx.runner);
  const green = fx.originMain();
  const bad = fx.merge("feat/bad", { "BROKEN.txt": "x\n" });
  const before = fx.originMain();
  const s = runTick(opts(fx, { dryRun: true, revert: "main", lastGreen: green }), { git, board, state, verify: mockVerifier(fx), log: () => {} });
  assert.equal(s.status, "red");
  assert.equal(s.culprit, bad.sha);
  assert.ok(s.incidentPost.body.includes("P0"));
  assert.match(s.revert.reason, /dry run/);
  assert.equal(fx.originMain(), before);
  assert.ok(board.writes.some((w) => w.post === "ops/deploys"));
  assert.equal(inner.writes.length, 0);
});

// ---------------------------------------------------------------------------
// State stores

test("BoardState: writes need the lock this run holds; heartbeat; release frees it with head; --reclaim-own takes back a dead run's", () => {
  const board = new MockBoard();
  let now = 5000;
  const st = new BoardState(board, board.state, "thr_W", { now: () => now });
  assert.equal(st.write({ last_green: "abc" }).ok, false, "not held");
  const got = st.acquire("run_A");
  assert.equal(got.ok, true);
  assert.equal(st.write({ last_green: "abc", culprit: "def" }).ok, true);
  assert.equal(st.write({ culprit: null }).ok, true);
  now = 9000;
  assert.equal(st.heartbeat().ok, true);
  assert.equal(board.labels(board.state).claimed_at, "9000");
  assert.deepEqual(st.read(), { ...Object.fromEntries(STATE_KEYS.map((k) => [k, k === "last_green" ? "abc" : null])), incidents: {} });
  assert.throws(() => st.write({ lock: "free" }), /unknown key/);
  assert.equal(new BoardState(board, board.state, "thr_OTHER").acquire("run_B").ok, false);
  assert.equal(new BoardState(board, board.state, "thr_W").acquire("run_D").ok, false, "same holder, another live run: not taken without --reclaim-own");
  // The same holder's next process (this one died): reclaimed by CAS on the old run.
  const next = new BoardState(board, board.state, "thr_W", { reclaimOwn: true });
  const again = next.acquire("run_C");
  assert.equal(again.ok, true);
  assert.equal(again.recoveredRun, "run_A");
  assert.equal(st.write({ last_green: "zzz" }).ok, false, "the dead run's writes are refused");
  assert.equal(st.heartbeat().ok, false, "and its heartbeat");
  next.release("headsha");
  assert.equal(board.labels(board.state).lock, "free");
  assert.equal(board.labels(board.state).head, "headsha");
  assert.throws(() => new BoardState(board, 424242, "thr_W").read(), /not found/);
});

test("FileState: one holder at a time, atomic writes, a stale lock broken, only its own lock removed", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "green-main-watch-state-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const file = join(dir, "sub", "state.json");
  let now = 1_000_000;
  const a = new FileState(file, "thr_A", { breakStaleMs: 60_000, now: () => now });
  assert.equal(a.acquire("run_1").ok, true);
  assert.equal(a.write({ last_green: "abc" }).ok, true);
  assert.equal(JSON.parse(readFileSync(file, "utf8")).last_green, "abc");
  const b = new FileState(file, "thr_B", { breakStaleMs: 60_000, now: () => now });
  assert.equal(b.acquire("run_2").ok, false);
  b.release();
  assert.ok(existsSync(`${file}.lock`), "someone else's lock is never removed");
  now += 120_000;
  assert.equal(b.acquire("run_2").ok, true, "stale: broken");
  assert.equal(b.read().last_green, "abc");
  now += 30_000;
  assert.equal(b.heartbeat().ok, true);
  assert.equal(JSON.parse(readFileSync(`${file}.lock`, "utf8")).claimed_at, now);
  assert.equal(new FileState(file, "thr_B", { now: () => now }).acquire("run_3").ok, false, "same holder, live run: kept");
  const own = new FileState(file, "thr_B", { reclaimOwn: true, now: () => now });
  assert.equal(own.acquire("run_4").ok, true, "--reclaim-own: a dead run of this holder's");
  own.release();
  assert.ok(!existsSync(`${file}.lock`));
  assert.equal(b.write({ last_green: "x" }).ok, false, "a released state writes nothing");
  const holder = new FileState(file, "thr_C", { now: () => now });
  assert.equal(holder.acquire("run_5").ok, true);
  assert.throws(() => holder.write({ nope: 1 }), /unknown key/);
  holder.release();
});

test("runTick over a FileState end to end: seeded, then red with its culprit, state on disk", (t) => {
  const fx = fixture(t);
  const board = new MockBoard();
  const file = join(fx.root, "state.json");
  const state = new FileState(file, "thr_W");
  const git = makeGit(fx.runner);
  const o = opts(fx);
  assert.equal(runTick(o, { git, board, state, verify: mockVerifier(fx) }).status, "seeded");
  const bad = fx.merge("feat/bad", { "BROKEN.txt": "x\n" });
  assert.equal(runTick(o, { git, board, state, verify: mockVerifier(fx) }).status, "red");
  const disk = JSON.parse(readFileSync(file, "utf8"));
  assert.equal(disk.culprit, bad.sha);
  assert.ok(!existsSync(`${file}.lock`));
});

// ---------------------------------------------------------------------------
// The real verifier, the hub client, the CLI

test("makeSuiteVerifier: runs steps in a throwaway worktree with the verify env; onlyStep; a timeout is infra", (t) => {
  const fx = fixture(t);
  const git = makeGit(fx.runner);
  const good = fx.originMain();
  const bad = fx.merge("feat/bad", { "BROKEN.txt": "x\n" });
  sh(fx.runner, "fetch", "--quiet", "origin");
  const logDir = mkdtempSync(join(fx.root, "vlogs-"));
  const worktree = makeWorktree(git, logDir);
  t.after(() => worktree.dispose());
  process.env.PILL_THREAD_TOKEN = "tok_SECRET";
  t.after(() => delete process.env.PILL_THREAD_TOKEN);
  const steps = [
    { name: "env", cwd: ".", cmd: 'test -z "$PILL_THREAD_TOKEN" && test "$PILL_GREEN_MAIN_TIP" = "$(git rev-parse HEAD)" && test "$CI" = 1' },
    { name: "check", cwd: ".", cmd: "test ! -e BROKEN.txt || { echo broken here; exit 1; }" },
  ];
  const verify = makeSuiteVerifier({ git, worktree, opts: { logDir, steps, suite: [], stepTimeoutMs: 60_000 }, fsOf: () => ({ exists: () => false }) });
  const ok = verify({ tip: good });
  assert.equal(ok.ok, true, readFileSync(ok.logFile, "utf8"));
  assert.deepEqual(ok.steps.map((s) => s.name), ["env", "check"]);
  const red = verify({ tip: bad.sha });
  assert.equal(red.ok, false);
  assert.equal(red.failed, "check");
  assert.match(red.tail, /broken here/);
  assert.equal(red.infra, false);
  assert.deepEqual(verify({ tip: bad.sha, onlyStep: "check" }).steps.map((s) => s.name), ["check"]);
  const slow = makeSuiteVerifier({ git, worktree, opts: { logDir, steps: [{ name: "slow", cwd: ".", cmd: "sleep 5" }], suite: [], stepTimeoutMs: 300 }, fsOf: () => ({ exists: () => false }) });
  const killed = slow({ tip: good });
  assert.equal(killed.ok, false);
  assert.equal(killed.infra, true);
});

function fakeHub(t) {
  const dir = mkdtempSync(join(tmpdir(), "green-main-watch-fakehub-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const logFile = join(dir, "calls.jsonl");
  const js = join(dir, "fake-hub.mjs");
  writeFileSync(
    js,
    `import { appendFileSync, existsSync } from "node:fs";
const args = process.argv.slice(2);
appendFileSync(${JSON.stringify(logFile)}, JSON.stringify(args) + "\\n");
console.log("pill-hub: connecting");
const out = (v) => console.log(JSON.stringify(v));
// The hub's real board.post answer (crates/hub/src/board_cli.rs): {ok, result: {output: {kind: "board", board: {seq, row}}}}.
if (args[1] === "post") out(existsSync(${JSON.stringify(join(dir, "noseq"))}) ? { ok: true, result: { output: { kind: "board", board: {} } } } : { ok: true, result: { output: { kind: "board", board: { seq: 31337, row: "bpo_X" } } } });
else if (args[1] === "read") out({ ok: true, result: { threads: [{ root: { seq: Number(args[2]), body: "", labels: { kind: "green-main-watch", lock: "free" } } }] } });
else if (args[1] === "label" && args.includes("lock=nope")) { out({ ok: false, error: { code: "label_conflict", reason: "lock is free" } }); process.exit(1); }
else out({ ok: true, result: {} });
`,
  );
  const bin = join(dir, "pill-hub");
  writeFileSync(bin, `#!/bin/sh\nexec ${JSON.stringify(process.execPath)} ${JSON.stringify(js)} "$@"\n`);
  chmodSync(bin, 0o755);
  const calls = () => (existsSync(logFile) ? readFileSync(logFile, "utf8").trim().split("\n").map((l) => JSON.parse(l)) : []);
  const noSeqFile = join(dir, "noseq");
  /** From now on board.post answers ok with no seq. */
  const noSeq = (on = true) => (on ? writeFileSync(noSeqFile, "") : rmSync(noSeqFile, { force: true }));
  return { bin, calls, noSeq };
}

test("HubBoard: post/reply/label/read through pill-hub board --json, --as-thread, --project; seq of a post", (t) => {
  const hub = fakeHub(t);
  const board = new HubBoard({ bin: hub.bin, token: "tok_X", project: "prj_P" });
  assert.deepEqual(board.post("ops/deploys", "**P0** body", { kind: "incident", severity: "p0" }), { ok: true, seq: 31337 });
  const p = hub.calls().pop();
  assert.deepEqual(p.slice(0, 4), ["board", "post", "ops/deploys", "**P0** body"]);
  for (const [k, v] of [["--project", "prj_P"], ["--as-thread", "tok_X"]]) assert.equal(p[p.indexOf(k) + 1], v);
  assert.ok(p.includes("--json"));
  assert.deepEqual(p.filter((_, i) => p[i - 1] === "--label"), ["kind=incident", "severity=p0"]);
  assert.deepEqual(board.reply(7, "hi"), { ok: true });
  assert.deepEqual(hub.calls().pop().slice(0, 4), ["board", "reply", "7", "hi"]);
  const refused = board.label(9, { if: { lock: "nope" }, set: { a: "1" }, unset: ["b"] });
  assert.equal(refused.ok, false);
  assert.match(refused.error, /label_conflict/);
  const l = hub.calls().pop();
  for (const [k, v] of [["--set", "a=1"], ["--unset", "b"], ["--if", "lock=nope"]]) assert.equal(l[l.indexOf(k) + 1], v);
  assert.equal(board.readMessage(16400).labels.kind, "green-main-watch");
  assert.equal(seqOf({ ok: true, result: { output: { kind: "board", board: { seq: 16400, row: "bpo_Y" } } } }), 16400, "P1-1: the hub's real answer");
  assert.equal(seqOf({ ok: true, result: { message: { seq: 5 } } }), 5);
  assert.equal(seqOf({ ok: true, result: {} }), null);
  // P1-1: a post the hub took with no seq to read is a failed post.
  hub.noSeq();
  assert.deepEqual(board.post("ops/deploys", "x", {}), { ok: false, error: "board.post returned no seq" });
});

test("CLI: --help, usage errors, a dry run, and a live --once run with a state file filing its incident through pill-hub", (t) => {
  const fx = fixture(t);
  const node = (args, env = {}) => spawnSync(process.execPath, [SCRIPT, ...args], { cwd: fx.runner, encoding: "utf8", env: { ...process.env, ...env } });
  const help = node(["--help"]);
  assert.equal(help.status, 0);
  assert.match(help.stdout, /usage: node pill\/scripts\/green-main-watch\.mjs/);
  assert.equal(node(["--holder", "thr_X"]).status, 2);
  assert.equal(node(["--nope"]).status, 2);

  const dry = node(["--dry-run", "--json", "--verify-cmd", "test ! -e BROKEN.txt", "--log-dir", join(fx.root, "dry-logs")]);
  assert.equal(dry.status, 0, dry.stderr);
  assert.equal(JSON.parse(dry.stdout.trim()).status, "seeded");

  const hub = fakeHub(t);
  const state = join(fx.root, "watch-state.json");
  const live = (extra = []) => node(["--once", "--json", "--holder", "thr_LIVE", "--state-file", state, "--verify-cmd", "test ! -e BROKEN.txt", "--log-dir", join(fx.root, "live-logs"), ...extra], { PILL_HUB_BIN: hub.bin });
  const first = live();
  assert.equal(first.status, 0, first.stderr);
  assert.equal(JSON.parse(first.stdout.trim()).status, "seeded");
  assert.equal(JSON.parse(readFileSync(state, "utf8")).last_green, fx.originMain());
  const bad = fx.merge("feat/bad", { "BROKEN.txt": "x\n" });
  const second = live();
  assert.equal(second.status, 0, second.stderr);
  const s = JSON.parse(second.stdout.trim());
  assert.equal(s.status, "red");
  assert.equal(s.culprit, bad.sha);
  assert.equal(s.incident, 31337);
  const posted = hub.calls().find((c) => c[1] === "post");
  assert.equal(posted[2], "ops/deploys");
  assert.ok(posted.includes(`culprit=${bad.sha}`));
  assert.equal(JSON.parse(readFileSync(state, "utf8")).incident, "31337");
  assert.ok(!existsSync(`${state}.lock`));
  assert.ok(!sh(fx.runner, "worktree", "list").includes("wt-"), "the throwaway worktree is removed");
});

// ---------------------------------------------------------------------------
// Step 4 fix round: one judgement per step, failed posts, seeds, fencing, env

/**
 * Two steps, each red while its own marker is in the tree: `a` (BROKEN_A*) and
 * `b` (BROKEN_B*); `alwaysRed` steps are red everywhere. The full suite runs
 * both and reports every failure (P2-3); `onlyStep` runs one.
 */
function stepVerifier(fx, { steps = ["a", "b"], alwaysRed = [], onCall = null } = {}) {
  const git = makeGit(fx.runner);
  const calls = [];
  const verify = ({ tip, onlyStep = null, onlySteps = null }) => {
    calls.push({ tip, onlyStep, onlySteps });
    if (onCall) onCall({ tip, onlyStep, onlySteps, n: calls.length });
    const names = git(["ls-tree", "--name-only", tip]).split("\n");
    const run = onlyStep ? steps.filter((s) => s === onlyStep) : onlySteps ? steps.filter((s) => onlySteps.includes(s)) : steps;
    const failures = run
      .filter((s) => alwaysRed.includes(s) || names.some((n) => n.startsWith(`BROKEN_${s.toUpperCase()}`)))
      .map((s) => ({ step: s, tail: `${s} red at ${tip.slice(0, 7)}`, infra: false, logFile: null }));
    const out = { ok: failures.length === 0, steps: run.map((name) => ({ name })), failures, skipped: [] };
    return failures.length ? { ...out, failed: failures[0].step, tail: failures[0].tail } : out;
  };
  verify.calls = calls;
  return verify;
}

const incidentsOf = (board) => board.posts("ops/deploys", "incident");

test("P2-1/P2-3 two red steps: each bisected and filed on its own; one fixed resolves only its incident; all green resolves the rest, none orphaned", (t) => {
  const { fx, board, tick } = setup(t);
  tick(stepVerifier(fx));
  const badA = fx.merge("feat/bad-a", { "BROKEN_A.txt": "x\n" });
  const badB = fx.merge("feat/bad-b", { "BROKEN_B.txt": "x\n" });
  const v = stepVerifier(fx);
  const s = tick(v);
  assert.equal(s.status, "red");
  assert.deepEqual(s.results.map((r) => [r.step, r.outcome, r.culprit]), [["a", "red", badA.sha], ["b", "red", badB.sha]], "step a's failure hides nothing: b is judged too");
  const [incA, incB] = incidentsOf(board);
  assert.deepEqual([incA.labels.step, incA.labels.culprit, incB.labels.step, incB.labels.culprit], ["a", badA.sha, "b", badB.sha]);
  let st = board.labels(board.state);
  assert.equal(st["inc.a"], `${incA.seq}|regression|${badA.sha}|`);
  assert.equal(st["inc.b"], `${incB.seq}|regression|${badB.sha}|`);
  assert.deepEqual([st.incident, st.red_step, st.culprit], [String(incA.seq), "a", badA.sha], "legacy keys mirror the first open incident");
  assert.equal(st.red_head, fx.originMain());

  // b is fixed while a stays red: b's incident resolves now; a says still red once and is not bisected again.
  fx.merge("fix/b", { "BROKEN_B.txt": null });
  v.calls.length = 0;
  const s2 = tick(v);
  assert.equal(s2.status, "still-red");
  assert.equal(v.calls.length, 1, "the full suite only: no base check, no bisect");
  assert.equal(incB.labels.status, "resolved");
  assert.equal(incA.labels.status, "open");
  assert.match(incA.replies.at(-1), /still red.*culprit .*not reverted yet\)\.$/);
  assert.equal(incidentsOf(board).length, 2, "no duplicate P0 for a's culprit");
  st = board.labels(board.state);
  assert.equal(st["inc.b"], undefined);
  assert.equal(st["inc.a"], `${incA.seq}|regression|${badA.sha}|`);
  assert.equal(st.last_green, s.last_green, "last_green never moves while a step is red");

  fx.merge("fix/a", { "BROKEN_A.txt": null });
  const s3 = tick(v);
  assert.equal(s3.status, "recovered");
  assert.deepEqual(incidentsOf(board).map((i) => i.labels.status), ["resolved", "resolved"]);
  st = board.labels(board.state);
  assert.equal(st.last_green, fx.originMain());
  for (const k of ["incident", "red_step", "culprit", "revert", "red_head", "inc.a", "inc.b"]) assert.equal(st[k], undefined, k);
});

test("P2-3 a base-red step with its incident open never hides a new regression on another step", (t) => {
  const { fx, board, tick } = setup(t);
  tick(stepVerifier(fx));
  fx.merge("feat/x", { "x.txt": "x\n" });
  const flakyBox = stepVerifier(fx, { alwaysRed: ["a"] });
  assert.equal(tick(flakyBox).status, "base-red");
  const [baseInc] = incidentsOf(board);
  let st = board.labels(board.state);
  assert.equal(st["inc.a"], `${baseInc.seq}|base-red||`);
  assert.equal(st.culprit, undefined, "a culprit-less incident clears culprit");
  const badB = fx.merge("feat/bad-b", { "BROKEN_B.txt": "x\n" });
  const s = tick(flakyBox);
  assert.equal(s.status, "red");
  assert.equal(s.culprit, badB.sha);
  assert.match(baseInc.replies.at(-1), /still red.*red on the last green too/);
  assert.doesNotMatch(baseInc.replies.at(-1), /reverted/, "no revert talk on an incident that never reverts");
  st = board.labels(board.state);
  assert.ok(st["inc.a"] && st["inc.b"]);
  assert.deepEqual([st.red_step, st.culprit], ["a", undefined], "legacy mirrors the first (culprit-less) incident");
});

test("P2-2 a refused incident post: nothing recorded for that step, exit-1 flag set, the next tick at the same head files it again", (t) => {
  const { fx, board, tick } = setup(t);
  tick(stepVerifier(fx));
  const bad = fx.merge("feat/bad-a", { "BROKEN_A.txt": "x\n" });
  const post = board.post.bind(board);
  board.post = () => ({ ok: false, error: "hub unreachable" });
  const s = tick(stepVerifier(fx));
  assert.equal(s.boardWriteFailed, true);
  assert.match(s.notes.join("\n"), /incident post failed: hub unreachable/);
  let st = board.labels(board.state);
  assert.equal(st.red_head, undefined, "a head is never marked handled while its incident is unfiled");
  assert.equal(st["inc.a"], undefined);
  board.post = post;
  const again = tick(stepVerifier(fx));
  assert.equal(again.status, "red");
  assert.equal(again.boardWriteFailed, false);
  assert.equal(again.culprit, bad.sha);
  st = board.labels(board.state);
  assert.equal(st.red_head, fx.originMain());
  assert.equal(incidentsOf(board).length, 1);
});

test("P2-2 --last-green: kept on a red tick, and a no-baseline incident is bisected and superseded at the same head", (t) => {
  const { fx, board, tick } = setup(t);
  fx.merge("feat/ok", { "ok.txt": "1\n" });
  const green = fx.originMain();
  const bad = fx.merge("feat/bad-a", { "BROKEN_A.txt": "x\n" });
  const v = stepVerifier(fx);
  assert.equal(tick(v).status, "no-baseline-red");
  const [nb] = incidentsOf(board);
  assert.equal(nb.labels.culprit, "unknown");
  assert.equal(board.labels(board.state)["inc.a"], `${nb.seq}|no-baseline|unknown|`);
  assert.equal(board.labels(board.state).culprit, undefined);
  assert.equal(board.labels(board.state).red_head, fx.originMain());
  // Same head, now with a seed: the "checked already" short-circuit gives way.
  const s = tick(v, { lastGreen: green });
  assert.equal(s.status, "red");
  assert.equal(s.culprit, bad.sha);
  const st = board.labels(board.state);
  assert.equal(st.last_green, green, "the seed is kept although the tick is red");
  const [, reg] = incidentsOf(board);
  assert.equal(nb.labels.status, "superseded");
  assert.equal(nb.labels.superseded_by, String(reg.seq));
  assert.match(nb.replies.at(-1), new RegExp(`superseded.* by #${reg.seq}`));
  assert.equal(st["inc.a"], `${reg.seq}|regression|${bad.sha}|`);
  // The seed lives in the state now: the next tick needs no flag.
  fx.merge("fix/a", { "BROKEN_A.txt": null });
  assert.equal(tick(v).status, "recovered");
  assert.equal(reg.labels.status, "resolved");
});

test("infra on one step: neither red nor green; the other step is still judged; red_head waits", (t) => {
  const { fx, board, tick } = setup(t);
  tick(stepVerifier(fx));
  const bad = fx.merge("feat/bad-b", { "BROKEN_B.txt": "x\n" });
  const inner = stepVerifier(fx);
  const v = (args) => {
    const r = inner(args);
    if (args.onlySteps?.includes("a") || (!args.onlyStep && !args.onlySteps && args.tip === fx.originMain())) {
      const failures = [{ step: "a", tail: "killed", infra: true, code: 137 }, ...r.failures.filter((f) => f.step !== "a")];
      return { ...r, ok: false, failures, failed: "a", infra: true };
    }
    return r;
  };
  const s = tick(v);
  assert.deepEqual(s.results.map((r) => [r.step, r.outcome]), [["a", "infra-error"], ["b", "red"]]);
  assert.equal(s.status, "red");
  assert.equal(s.culprit, bad.sha);
  const st = board.labels(board.state);
  assert.equal(st.red_head, undefined, "a step not judged this tick: the head is looked at again");
  assert.ok(st["inc.b"]);
  assert.equal(st.last_green, s.last_green);
});

test("P2-3 makeSuiteVerifier: the full suite runs past a red step, skips what needs it, reports every failure; onlyStep stops at the first; beats around each step", (t) => {
  const fx = fixture(t);
  const git = makeGit(fx.runner);
  const logDir = mkdtempSync(join(fx.root, "vlogs-"));
  const worktree = makeWorktree(git, logDir);
  t.after(() => worktree.dispose());
  const steps = [
    { name: "build", cwd: ".", cmd: "false" },
    { name: "uses-build", cwd: ".", cmd: "true", needs: ["build"] },
    { name: "after-build", cwd: ".", cmd: "true", needs: ["uses-build"] },
    { name: "lint", cwd: ".", cmd: "exit 3" },
    { name: "unit", cwd: ".", cmd: "true" },
  ];
  const ran = [];
  const beats = [];
  const runStep = (step) => {
    ran.push(step.name);
    beats.push(`run ${step.name}`);
    return run("sh", ["-c", step.cmd]);
  };
  const verify = makeSuiteVerifier({ git, worktree, opts: { logDir, steps, suite: [], stepTimeoutMs: 60_000 }, fsOf: () => ({ exists: () => false }), runStep });
  const beat = () => beats.push("beat");
  const r = verify({ tip: fx.originMain(), beat });
  assert.equal(r.ok, false);
  assert.deepEqual(ran, ["build", "lint", "unit"], "a red step stops nothing; what needs it (at any depth) is skipped");
  assert.deepEqual(r.failures.map((f) => [f.step, f.code]), [["build", 1], ["lint", 3]]);
  assert.deepEqual(r.skipped, ["uses-build", "after-build"]);
  assert.equal(r.failed, "build");
  assert.deepEqual(beats.filter((b, i) => b.startsWith("run") && (beats[i - 1] !== "beat" || beats[i + 1] !== "beat")), [], "a heartbeat right before and right after every step");
  ran.length = 0;
  const one = verify({ tip: fx.originMain(), onlyStep: "after-build" });
  assert.deepEqual(ran, ["build"], "onlyStep: its needs first, stopped at the first red one");
  assert.deepEqual(one.failures.map((f) => f.step), ["build"]);
  ran.length = 0;
  const retry = verify({ tip: fx.originMain(), onlySteps: ["uses-build", "unit"] });
  assert.deepEqual(ran, ["build", "unit"], "onlySteps: the steps and their needs, as the whole suite: nothing stops it");
  assert.deepEqual(retry.skipped, ["uses-build"], "a step whose need is red is skipped, never counted as passed");
  assert.deepEqual(retry.failures.map((f) => f.step), ["build"]);
  assert.match(retry.logFile, /-retry\.log$/);
  ran.length = 0;
  const none = verify({ tip: fx.originMain(), onlyStep: "not planned here" });
  assert.equal(none.ok, true, "a step not planned at this commit has nothing to run");
  assert.deepEqual(ran, []);
});

test("P1-2 the app step gets Chrome, CI's env and no tokens; e2e: build runs before it", (t) => {
  const fx = fixture(t);
  const git = makeGit(fx.runner);
  const logDir = mkdtempSync(join(fx.root, "vlogs-"));
  const worktree = makeWorktree(git, logDir);
  t.after(() => worktree.dispose());
  const saved = { ...process.env };
  t.after(() => {
    for (const k of Object.keys(process.env)) if (!(k in saved)) delete process.env[k];
    Object.assign(process.env, saved);
  });
  Object.assign(process.env, { CHROME: "/opt/chrome/chrome", PILL_CHROME_BIN: "/opt/chrome/chrome", PILL_THREAD_TOKEN: "tok_SECRET", PILL_HUB_RELEASE_CHECK_MS: "60000", LANG: "en_US.UTF-8" });
  const env = suiteEnv(process.env, { tip: "abc", lastGreen: "def" });
  for (const [k, v] of Object.entries({ CHROME: "/opt/chrome/chrome", PILL_CHROME_BIN: "/opt/chrome/chrome", PILL_HUB_RELEASE_CHECK_MS: "0", LANG: "C.UTF-8", LC_ALL: "C.UTF-8", RUST_BACKTRACE: "1", CARGO_PROFILE_DEV_DEBUG: "line-tables-only", CI: "1", PILL_GREEN_MAIN_TIP: "abc", PILL_GREEN_MAIN_LAST_GREEN: "def" })) assert.equal(env[k], v, k);
  assert.equal(env.PILL_THREAD_TOKEN, undefined);
  delete process.env.CARGO_PROFILE_TEST_DEBUG;
  assert.ok(!("CARGO_PROFILE_TEST_DEBUG" in suiteEnv(process.env)), "left to boat-rust-env.sh, which keeps one already set");
  delete process.env.CHROME;
  delete process.env.PILL_CHROME_BIN;
  assert.equal(suiteEnv(process.env).CHROME, undefined, "unset: the app step finds Chrome itself");
  process.env.CHROME = "/opt/chrome/chrome";

  const order = [];
  const runStep = (step, { env: e }) => {
    order.push([step.name, e.CHROME, e.PILL_HUB_RELEASE_CHECK_MS]);
    return { code: 0, stdout: "", stderr: "" };
  };
  const paths = ["pill/client/app/package.json", "pill/e2e/scripts/offbox-verify.sh"];
  const verify = makeSuiteVerifier({ git, worktree, opts: { logDir, suite: ["app"], stepTimeoutMs: 60_000 }, fsOf: () => ({ exists: (p) => paths.includes(p) }), runStep });
  assert.equal(verify({ tip: fx.originMain() }).ok, true);
  assert.deepEqual(order, [["e2e: build", "/opt/chrome/chrome", "0"], ["client/app: npm test (Chrome)", "/opt/chrome/chrome", "0"]]);
  order.length = 0;
  verify({ tip: fx.originMain(), onlyStep: "client/app: npm test (Chrome)" });
  assert.deepEqual(order.map((o) => o[0]), ["e2e: build", "client/app: npm test (Chrome)"], "a bisect probe builds the release hub first");
});

/** A tree whose steps build: an offbox-verify.sh and a cargo that say what they were asked, and `cargo` failing while `broken` is there. */
function buildTree(t) {
  const root = mkdtempSync(join(tmpdir(), "gmw-e2e-build-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  write(root, {
    "pill/e2e/scripts/offbox-verify.sh": 'echo "$1 node=${PILL_E2E_BUILD_NODE:-unset}"\n',
    "pill/scripts/boat-rust-tools.sh": "",
    "pill/scripts/boat-rust-env.sh": "",
    "pill/crates/node/Cargo.toml": "",
    "bin/cargo": '#!/bin/sh\necho "$(basename "$PWD"): cargo $*"\n[ ! -e ../../../broken ] || exit 101\nmkdir -p target/release && echo "built here" > target/release/pill-node\n',
  });
  chmodSync(join(root, "bin/cargo"), 0o755);
  const paths = ["pill/client/app/package.json", "pill/client/app/tools/run-tests.mjs", "pill/e2e/scripts/offbox-verify.sh", "pill/crates/node/Cargo.toml"];
  const fs = { exists: (p) => paths.includes(p) };
  const beside = join(root, "pill/target/release/pill-node");
  // Through the watcher's own environment, as a step runs: what the box says must get past the allowlist.
  const sh = (suite, name, box = {}) => {
    const { cmd, cwd } = fullSuite(fs, { suite }).find((s) => s.name === name);
    const r = spawnSync("/bin/sh", ["-c", cmd], { cwd: join(root, cwd), encoding: "utf8", env: suiteEnv({ PATH: `${join(root, "bin")}:${process.env.PATH}`, HOME: root, ...box }) });
    return { code: r.status, out: r.stdout.trim(), node: existsSync(beside) ? readFileSync(beside, "utf8").trim() : null };
  };
  return { root, fs, sh };
}

test("M1 e2e: build pill-node makes the real pill-node the browser tests start: not for app-unit alone, and PILL_E2E_BUILD_NODE has the last word", (t) => {
  const { root, fs, sh: step } = buildTree(t);
  const stale = () => write(root, { "pill/target/release/pill-node": "another commit's\n" });
  const node = (suite, box) => (stale(), step(suite, "e2e: build pill-node", box));
  const built = { code: 0, out: "node: cargo build --release --bin pill-node", node: "built here" };
  const not = { code: 0, out: "pill-node not built: the tests that start a real one skip", node: null };
  for (const suite of [null, ["app"], ["app-browser"], ["e2e"], ["app-unit", "app-browser"], ["app-unit", "e2e"], ["app", "app-unit"]]) assert.deepEqual(node(suite), built, String(suite));
  assert.deepEqual(node(["app-unit"]), not, "no test there starts one; and none of another commit is left to be taken for this one's");
  assert.deepEqual(node(["app-unit"], { PILL_E2E_BUILD_NODE: "1" }), built, "the box asks for it");
  assert.deepEqual(node(["app"], { PILL_E2E_BUILD_NODE: "0" }), not, "the box wants none");
  assert.deepEqual(node(["app"], { PILL_E2E_BUILD_NODE: "" }), built, "empty is not set");
  assert.deepEqual(node(["app-unit"], { PILL_E2E_BUILD_NODE: "" }), not, "empty is not set");
  // One that does not build is red, and leaves none there.
  write(root, { broken: "" });
  assert.deepEqual(node(["app"]), { code: 101, out: built.out, node: null });
  // Never in `e2e: build`, whatever the box says: there it would hold up every step that needs that one.
  for (const PILL_E2E_BUILD_NODE of [undefined, "0", "1"]) assert.equal(step(["app"], "e2e: build", PILL_E2E_BUILD_NODE ? { PILL_E2E_BUILD_NODE } : {}).out, "build node=0");

  // Who can start one waits for it; who cannot does not. A commit with no pill-node has no such step.
  const uses = (suite, tree = fs) => fullSuite(tree, { suite }).filter((s) => s.uses).map((s) => [s.name, ...s.uses]);
  assert.deepEqual(uses(null), [["client/app: npm test (Chrome)", "e2e: build pill-node"], ["e2e: pill-e2e --fast (Chrome)", "e2e: build pill-node"]]);
  assert.deepEqual(uses(["app-unit", "app-browser"]), [["client/app: test:browser (Chrome)", "e2e: build pill-node"]]);
  const before = { exists: (p) => fs.exists(p) && !p.startsWith("pill/crates/node/") };
  assert.deepEqual(uses(null, before), []);
  assert.ok(!fullSuite(before).some((s) => s.name === "e2e: build pill-node"));
  assert.equal(slugOf("e2e: build pill-node"), "e2e-build-pill-node", "built-in: plain slug");

  // The other release build: longer than another step may take, and still under the watcher's lock, refreshed only around a step.
  const { stepTimeoutMs, breakStaleLockMin } = parseArgs(["--dry-run"], {});
  const limit = stepTimeoutMs * fullSuite(fs, { suite: ["e2e"] }).find((s) => s.name === "e2e: build").timeoutFactor;
  assert.equal(limit, 135 * 60_000);
  assert.ok(limit < breakStaleLockMin * 60_000);
});

test("P2-5 FileState fenced: a stolen lock refuses heartbeat and write; a watcher whose lock was stolen posts nothing", (t) => {
  const fx = fixture(t);
  const file = join(fx.root, "state.json");
  let now = 1_000;
  const a = new FileState(file, "thr_A", { breakStaleMs: 60_000, now: () => now });
  assert.equal(a.acquire("run_A").ok, true);
  assert.equal(a.write({ last_green: "abc" }).ok, true);
  now += 120_000;
  const b = new FileState(file, "thr_B", { breakStaleMs: 60_000, now: () => now });
  assert.equal(b.acquire("run_B").ok, true, "a's lock looked stale and was broken");
  assert.deepEqual(a.heartbeat(), { ok: false, error: "lock lost" });
  assert.deepEqual(a.write({ last_green: "zzz" }), { ok: false, error: "lock lost" });
  assert.equal(b.read().last_green, "abc");
  a.release();
  assert.equal(JSON.parse(readFileSync(`${file}.lock`, "utf8")).holder, "thr_B", "a never removes b's lock");
  rmSync(`${file}.lock`, { force: true });
  assert.deepEqual(b.heartbeat(), { ok: false, error: "lock lost" }, "a missing lock file is a lost lock");

  // End to end: the lock is stolen while the full suite runs; nothing reaches the board.
  const board = new MockBoard();
  const git = makeGit(fx.runner);
  const st = new FileState(join(fx.root, "s2.json"), "thr_W");
  fx.merge("feat/bad-a", { "BROKEN_A.txt": "x\n" });
  const thief = stepVerifier(fx, { onCall: ({ n }) => n === 1 && writeFileSync(join(fx.root, "s2.json.lock"), JSON.stringify({ holder: "thr_T", run: "run_T", claimed_at: Date.now() })) });
  assert.throws(() => runTick(opts(fx, { lastGreen: sh(fx.runner, "rev-parse", "HEAD") }), { git, board, state: st, verify: thief }), /state lock lost/);
  assert.equal(board.writes.filter((w) => w.post || w.reply).length, 0);
  assert.equal(JSON.parse(readFileSync(join(fx.root, "s2.json.lock"), "utf8")).holder, "thr_T");
});

test("BoardState incidents: inc.<slug> labels within the hub's limits; a write replaces the set; slugs", () => {
  const board = new MockBoard();
  const st = new BoardState(board, board.state, "thr_W");
  st.acquire("run_1");
  const sha = "a".repeat(40);
  board.labels(board.state).revert = sha; // a mirror an older watcher left
  assert.equal(st.write({ incidents: { "rust-pill-workspace-nextest": { seq: 16500, kind: "regression", culprit: sha, revert: "b".repeat(40) }, "e2e-build": { seq: 16501, kind: "base-red" } } }).ok, true);
  const labels = board.labels(board.state);
  assert.equal(labels["inc.rust-pill-workspace-nextest"], `16500|regression|${sha}|${"b".repeat(40)}`);
  assert.equal(labels["inc.e2e-build"], "16501|base-red||");
  assert.equal(labels.revert, undefined, "its label is an incident's now");
  for (const [k, v] of Object.entries(labels)) {
    assert.match(k, /^[a-z][a-z0-9_.-]{0,63}$/, k);
    assert.ok(Buffer.byteLength(v) <= 256, k);
  }
  assert.ok(Object.keys(labels).length <= 32);
  assert.deepEqual(st.read().incidents["e2e-build"], { seq: 16501, kind: "base-red", culprit: null, revert: null });
  assert.equal(st.write({ incidents: { "e2e-build": { seq: 16501, kind: "base-red" } } }).ok, true);
  assert.equal(board.labels(board.state)["inc.rust-pill-workspace-nextest"], undefined, "an incident left out is unset");
  assert.equal(slugOf("rust: pill workspace nextest"), "rust-pill-workspace-nextest");
  assert.equal(slugOf("client/app: npm test (Chrome)"), "client-app-npm-test-chrome");
  assert.match(slugOf("1st step"), /^s-1st-step-[0-9a-f]{6}$/, "sanitized: a hash keeps it apart");
  assert.ok(`inc.${slugOf("x".repeat(200))}`.length <= 64);
  assert.equal(decodeIncident("nope|x"), null);
  assert.deepEqual(legacyOf({}), { incident: null, red_step: null, culprit: null });
  assert.deepEqual(legacyOf({ b: { seq: 2, kind: "flaky", culprit: sha, revert: "r" }, a: { seq: 1, kind: "no-baseline", culprit: "unknown" } }, ["a", "b"]), { incident: 1, red_step: "a", culprit: null });
  assert.deepEqual(legacyOf({ a: { seq: 3, kind: "candidates", culprit: sha, revert: null } }, ["a"]), { incident: 3, red_step: "a", culprit: null }, "an unpinned culprit is never mirrored");
  assert.deepEqual(decodeIncident(`3|candidates|${sha}|`), { seq: 3, kind: "candidates", culprit: sha, revert: null });
  const mended = { seq: 4, kind: "regression", culprit: sha, revert: null, maybeMended: true };
  assert.deepEqual(decodeIncident(encodeIncident(mended)), mended);
});

test("Minors: --interval / --step-timeout must be positive; USAGE warns about --reclaim-own with --once; bisect copy counts probes and the confirm run", (t) => {
  assert.throws(() => parseArgs(["--holder", "h", "--state-seq", "1", "--interval", "0"], {}), /--interval is at least 1 second/);
  assert.throws(() => parseArgs(["--holder", "h", "--state-seq", "1", "--interval", "-5"], {}), /--interval is at least 1 second/);
  assert.throws(() => parseArgs(["--holder", "h", "--state-seq", "1", "--step-timeout", "0"], {}), /--step-timeout is at least 1 second/);
  const help = spawnSync(process.execPath, [SCRIPT, "--help"], { encoding: "utf8" });
  assert.match(help.stdout, /Never pass --reclaim-own to scheduled or overlapping --once ticks/);
  const { fx, board, tick } = setup(t);
  tick(stepVerifier(fx));
  fx.merge("feat/x", { "x.txt": "x\n" });
  fx.merge("feat/bad-a", { "BROKEN_A.txt": "x\n" });
  const s = tick(stepVerifier(fx));
  assert.match(incidentsOf(board)[0].body, new RegExp(`${s.bisect.tested.length} bisect probes? \\+ 1 confirm run`));
});

test("CLI: a live --once run whose incident post comes back with no seq exits 1 and does not mark the head handled", (t) => {
  const fx = fixture(t);
  const hub = fakeHub(t);
  const state = join(fx.root, "watch-state.json");
  const live = () => spawnSync(process.execPath, [SCRIPT, "--once", "--json", "--holder", "thr_LIVE", "--state-file", state, "--verify-cmd", "test ! -e BROKEN.txt", "--log-dir", join(fx.root, "logs")], { cwd: fx.runner, encoding: "utf8", env: { ...process.env, PILL_HUB_BIN: hub.bin } });
  assert.equal(live().status, 0);
  fx.merge("feat/bad", { "BROKEN.txt": "x\n" });
  hub.noSeq();
  const r = live();
  assert.equal(r.status, 1, r.stderr);
  const s = JSON.parse(r.stdout.trim());
  assert.equal(s.boardWriteFailed, true);
  assert.match(s.notes.join("\n"), /board\.post returned no seq/);
  const disk = JSON.parse(readFileSync(state, "utf8"));
  assert.equal(disk.red_head, null);
  assert.deepEqual(disk.incidents, {});
  hub.noSeq(false);
  const ok = live();
  assert.equal(ok.status, 0, ok.stderr);
  assert.equal(JSON.parse(ok.stdout.trim()).incident, 31337);
  assert.equal(JSON.parse(readFileSync(state, "utf8")).incidents["verify-cmd"].seq, 31337);
});

// ---------------------------------------------------------------------------
// Phase 2.4 follow-up: R1 (per-step infra retry), Review 2 notes 1-6, Minors #2 and #7

/**
 * Steps with `needs`, as makeSuiteVerifier runs them: step `x` is red while a
 * top-level file BROKEN_<X>* is in the tree. The whole suite and `onlySteps`
 * run every step, skipping one whose need did not pass; `onlyStep` runs it
 * with its needs and stops at the first red. `kill({ tip, step, onlyStep,
 * onlySteps, n })` true kills a step (infra) on that run.
 */
function depVerifier(fx, { steps = [{ name: "build" }, { name: "app", needs: ["build"] }, { name: "e2e", needs: ["build"] }], kill = () => false, onCall = null } = {}) {
  const git = makeGit(fx.runner);
  const calls = [];
  const verify = ({ tip, onlyStep = null, onlySteps = null }) => {
    const n = calls.push({ tip, onlyStep, onlySteps });
    if (onCall) onCall({ tip, onlyStep, onlySteps, n });
    const names = git(["ls-tree", "--name-only", tip]).split("\n");
    const plan = onlyStep ? stepsFor(steps, onlyStep) : onlySteps ? stepsFor(steps, onlySteps) : steps;
    const failures = [];
    const skipped = [];
    const notPassed = new Set();
    for (const step of plan) {
      if ((step.needs || []).some((d) => notPassed.has(d))) {
        skipped.push(step.name);
        notPassed.add(step.name);
        continue;
      }
      if (kill({ tip, step: step.name, onlyStep, onlySteps, n })) failures.push({ step: step.name, tail: "killed", infra: true, code: 137, signal: "SIGKILL" });
      else if (names.some((f) => f.startsWith(`BROKEN_${step.name.toUpperCase()}`))) failures.push({ step: step.name, tail: `${step.name} red at ${tip.slice(0, 7)}`, infra: false, code: 1 });
      else continue;
      notPassed.add(step.name);
      if (onlyStep) break;
    }
    const out = { ok: failures.length === 0, steps: plan, failures, skipped };
    return failures.length ? { ...out, failed: failures[0].step, tail: failures[0].tail, infra: failures[0].infra } : out;
  };
  verify.calls = calls;
  return verify;
}

test("R1(a) a killed step that passes on its retry: the steps skipped behind it run again with it and are judged; never still-red with nothing red", (t) => {
  const { fx, board, tick } = setup(t);
  tick(depVerifier(fx));
  fx.merge("feat/x", { "x.txt": "x\n" });
  const head = fx.originMain();
  // e2e: build is killed on the full suite only: app and e2e are skipped behind it.
  const v = depVerifier(fx, { kill: ({ step, onlyStep, onlySteps }) => step === "build" && !onlyStep && !onlySteps });
  const s = tick(v);
  assert.deepEqual(v.calls[1].onlySteps, ["build", "app", "e2e"], "one retry run: the killed step and what was skipped behind it");
  assert.equal(v.calls.length, 2);
  assert.equal(s.status, "green", "everything passed in the end");
  assert.equal(board.labels(board.state).last_green, head);
  assert.equal(board.labels(board.state).red_head, undefined);

  // Killed on the full suite, and app is red on the retry: app is judged (bisected and filed), not left skipped.
  const bad = fx.merge("feat/bad-app", { "BROKEN_APP.txt": "x\n" });
  const v2 = depVerifier(fx, { kill: ({ tip, step, onlyStep, onlySteps }) => tip === bad.sha && step === "build" && !onlyStep && !onlySteps });
  const s2 = tick(v2);
  assert.equal(s2.status, "red");
  assert.equal(s2.culprit, bad.sha);
  assert.deepEqual(s2.results.map((r) => [r.step, r.outcome]), [["app", "red"]]);
  assert.equal(board.labels(board.state).red_head, bad.sha, "every step judged: the head is on record");

  // Killed twice: build is infra, app and e2e never ran. Nothing red: infra-error, never still-red, no red_head.
  fx.merge("fix/app", { "BROKEN_APP.txt": null });
  const v3 = depVerifier(fx, { kill: ({ step }) => step === "build" });
  const s3 = tick(v3);
  assert.equal(s3.status, "infra-error");
  assert.deepEqual(s3.results.map((r) => [r.step, r.outcome]), [["build", "infra-error"], ["app", "skipped"], ["e2e", "skipped"]]);
  const st = board.labels(board.state);
  assert.equal(st.red_head, undefined, "skipped behind a killed step: not judged, the head is looked at again");
  assert.equal(st.last_checked, fx.originMain());
  assert.ok(st["inc.app"], "app's incident stays open: app was not seen passing");
});

/**
 * The suite as the real verifier runs it over the tree (makeSuiteVerifier), on
 * the steps of a pill-node built apart: `browser` needs `build` and uses
 * `node`, `unit` needs `build` alone. A step is red while BROKEN_<STEP>* is in
 * the tree; `browser` also with BROKEN_REALNODE*, which only its tests on a
 * real node see: with no `node` built there, it passes. `kill` as depVerifier's;
 * `flake`, asked the same, true turns a step red on that run.
 */
function nodeVerifier(t, fx, { kill = () => false, flake = () => false, more = [] } = {}) {
  const git = makeGit(fx.runner);
  const logDir = mkdtempSync(join(fx.root, "nlogs-"));
  const worktree = makeWorktree(git, logDir);
  t.after(() => worktree.dispose());
  const steps = [{ name: "build" }, { name: "node" }, { name: "unit", needs: ["build"] }, { name: "browser", needs: ["build"], uses: ["node"] }, ...more].map((s) => ({ cwd: ".", cmd: "", ...s }));
  const calls = [];
  let call;
  const runStep = ({ name }, { cwd }) => {
    call.ran.push(name);
    if (kill({ step: name, ...call })) return { code: 137, signal: "SIGKILL", infra: true, stdout: "", stderr: "killed" };
    const broken = (what) => readdirSync(cwd).some((f) => f.startsWith(`BROKEN_${what}`));
    const flaked = flake({ step: name, ...call });
    if (name === "node") call.node = !flaked && !broken("NODE");
    const red = flaked || broken(name.toUpperCase()) || (name === "browser" && call.node && broken("REALNODE"));
    return { code: red ? 1 : 0, stdout: "", stderr: red ? `${name} is red` : "" };
  };
  const inner = makeSuiteVerifier({ git, worktree, opts: { logDir, steps, suite: [], stepTimeoutMs: 60_000 }, fsOf: () => ({ exists: () => false }), runStep });
  const verify = (args) => {
    calls.push((call = { tip: args.tip, onlyStep: args.onlyStep, onlySteps: args.onlySteps, ran: [] }));
    return inner(args);
  };
  return Object.assign(verify, { calls });
}
const outcomesOf = (s) => s.results.map((r) => [r.step, r.outcome]);

test("M2 a pill-node that does not build turns the tick red by itself: every other suite runs and is judged, and main is not green", (t) => {
  const { fx, board, tick } = setup(t);
  assert.equal(tick(nodeVerifier(t, fx)).status, "seeded");
  const green = fx.originMain();
  const bad = fx.merge("feat/bad-node", { "BROKEN_NODE.txt": "x\n" });
  const n1 = fx.merge("feat/n1", { "n1.txt": "x\n" });
  const v = nodeVerifier(t, fx);
  const s = tick(v);
  assert.deepEqual(v.calls[0].ran, ["build", "node", "unit", "browser"], "nothing is held up");
  assert.deepEqual([s.status, s.step, s.culprit], ["red", "node", bad.sha]);
  assert.deepEqual(outcomesOf(s), [["node", "red"]], "nothing skipped, nobody else blamed");
  assert.ok(v.calls.slice(1).every((c) => c.ran.join() === "node"), "its bisect builds pill-node alone");
  assert.match(s.notes.join("\n"), /`browser` passed, but `node` did not, so its tests that want that were skipped$/m);
  assert.ok(!s.notes.some((n) => n.startsWith("`unit`")));
  let st = board.labels(board.state);
  assert.equal(st.last_green, green);
  assert.equal(st.red_head, fx.originMain(), "every step judged");

  // A browser test breaks while pill-node still does not build: told, and pinned on its own commit. It was
  // red without a pill-node, so a pass without one clears the commits before it.
  const badBrowser = fx.merge("feat/bad-browser", { "BROKEN_BROWSER.txt": "x\n" });
  fx.merge("feat/n2", { "n2.txt": "x\n" });
  const s2 = tick(nodeVerifier(t, fx));
  assert.deepEqual(outcomesOf(s2), [["node", "still-red"], ["browser", "red"]]);
  assert.equal(s2.culprit, badBrowser.sha);
  const inc = incidentsOf(board).find((i) => i.labels.step === "browser");
  assert.equal(s2.results.find((r) => r.step === "browser").bisect.candidates, undefined, "pinned");
  assert.equal(inc.labels.candidates, undefined);
  assert.match(inc.body, new RegExp(`its parent \`${n1.sha.slice(0, 10)}\` passed without \`node\` \\(not passing there, nor where \`browser\` was red\\)`));
  assert.match(inc.body, /browser is red/);
  assert.ok(!inc.body.includes("node is red"), "its own output, not pill-node's");
  st = board.labels(board.state);
  assert.equal(st.last_green, green);

  // Both fixed: both resolved, and main green.
  fx.merge("fix/both", { "BROKEN_NODE.txt": null, "BROKEN_BROWSER.txt": null });
  assert.equal(tick(nodeVerifier(t, fx)).status, "recovered");
  assert.equal(inc.labels.status, "resolved");
  assert.equal(board.labels(board.state).last_green, fx.originMain());
});

test("M2 a browser step that passes without a pill-node was checked in part: its incident stays open, and a bisect does not take it for green", (t) => {
  const { fx, board, tick } = setup(t);
  tick(nodeVerifier(t, fx));
  // A test on a real node breaks, with pill-node not building on the commits before it: theirs to be asked, none blamed for sure.
  const nodeBreak = fx.merge("feat/node-break", { "BROKEN_NODE.txt": "x\n" });
  fx.merge("fix/node", { "BROKEN_NODE.txt": null });
  const bad = fx.merge("feat/bad-real-node", { "BROKEN_REALNODE.txt": "x\n" });
  fx.merge("feat/n3", { "n3.txt": "x\n" });
  const s = tick(nodeVerifier(t, fx));
  assert.deepEqual(outcomesOf(s), [["browser", "red"]]);
  assert.equal(s.culprit, bad.sha);
  const atBreak = s.bisect.tested.find((p) => p.sha === nodeBreak.sha);
  if (atBreak) assert.equal(atBreak.red, null, "passed there without a pill-node: neither red nor green");
  const [inc] = incidentsOf(board);

  // pill-node breaks again: browser passes, its broken test skipped. Nothing says it is mended.
  fx.merge("feat/node-break-2", { "BROKEN_NODE.txt": "x\n" });
  const s2 = tick(nodeVerifier(t, fx));
  assert.deepEqual(outcomesOf(s2), [["node", "red"]]);
  assert.equal(inc.labels.status, "open");
  assert.match(s2.notes.join("\n"), new RegExp(`\`browser\` passed, but \`node\` did not.*: #${inc.seq} stays open`));
  // pill-node builds again: browser is seen red still, then mended.
  fx.merge("fix/node-2", { "BROKEN_NODE.txt": null });
  assert.deepEqual(outcomesOf(tick(nodeVerifier(t, fx))).sort(), [["browser", "still-red"], ["node", "resolved"]]);
  fx.merge("fix/real-node", { "BROKEN_REALNODE.txt": null });
  assert.equal(tick(nodeVerifier(t, fx)).status, "recovered");
  assert.equal(inc.labels.status, "resolved");
});

test("M2 a commit before the culprit that passed without a pill-node is a candidate, not cleared", (t) => {
  const { fx, board, tick } = setup(t);
  tick(nodeVerifier(t, fx));
  const real = fx.merge("feat/bad-real-node", { "BROKEN_REALNODE.txt": "x\n", "BROKEN_NODE.txt": "x\n" });
  const mended = fx.merge("fix/node", { "BROKEN_NODE.txt": null });
  const s = tick(nodeVerifier(t, fx), { revert: "main" });
  assert.equal(s.status, "red");
  assert.deepEqual(s.bisect.candidates, [real.sha, mended.sha], "green there would have blamed the mend");
  assert.equal(s.revert, null, "never reverted");
  assert.match(incidentsOf(board)[0].body, /a step it needs or uses failed there/);
});

test("M2 pill-node broken over a long range: a browser regression is pinned in a bisect's few runs, and its revert, not checked in full, is not pushed", (t) => {
  const { fx, board, tick } = setup(t);
  tick(nodeVerifier(t, fx));
  fx.merge("feat/bad-node", { "BROKEN_NODE.txt": "x\n" });
  for (let i = 0; i < 9; i++) fx.merge(`feat/a${i}`, { [`a${i}.txt`]: "x\n" });
  const bad = fx.merge("feat/bad-browser", { "BROKEN_BROWSER.txt": "x\n" });
  for (let i = 0; i < 6; i++) fx.merge(`feat/b${i}`, { [`b${i}.txt`]: "x\n" });
  const v = nodeVerifier(t, fx);
  const s = tick(v, { revert: "main" });
  const res = s.results.find((r) => r.step === "browser");
  assert.deepEqual([res.outcome, res.culprit, res.bisect.range, res.bisect.candidates, res.bisect.skipped], ["red", bad.sha, 17, undefined, undefined]);
  assert.ok(res.bisect.tested.length <= 5, `log2(17) probes, not one a commit: ${res.bisect.tested.length}`);
  const runs = v.calls.filter((c) => c.onlyStep === "browser").length;
  assert.ok(runs <= 8, `the last green, the probes, the confirm run and the revert's: ${runs}`);
  assert.match(res.revert.reason, /`node`, which `browser` uses, is red with the revert .*could not be checked in full, not pushed/);
  assert.equal(incidentsOf(board).find((i) => i.labels.step === "browser").labels.severity, "p0");
});

test("M2 pill-node broken over a long range: a browser step red once is flaky, P1, in a bisect's few runs", (t) => {
  const { fx, board, tick } = setup(t);
  tick(nodeVerifier(t, fx));
  fx.merge("feat/bad-node", { "BROKEN_NODE.txt": "x\n" });
  for (let i = 0; i < 15; i++) fx.merge(`feat/a${i}`, { [`a${i}.txt`]: "x\n" });
  const v = nodeVerifier(t, fx, { flake: ({ step, onlyStep }) => step === "browser" && !onlyStep });
  const s = tick(v);
  assert.deepEqual(outcomesOf(s), [["node", "red"], ["browser", "flaky"]]);
  const runs = v.calls.filter((c) => c.onlyStep === "browser").length;
  assert.ok(runs <= 7, `the last green, the probes and the confirm run: ${runs}`);
  const inc = incidentsOf(board).find((i) => i.labels.step === "browser");
  assert.deepEqual([inc.labels.severity, inc.labels.flaky, inc.labels.candidates], ["p1", "true", undefined]);
  assert.match(inc.body, /It passed without `node` \(not passing there, nor where `browser` was red\)/);
});

test("M2 head red without a pill-node, the bisect's culprit red with one: a pass without one does not clear the commits before it", (t) => {
  const { fx, tick } = setup(t);
  tick(nodeVerifier(t, fx));
  const real = fx.merge("feat/bad-real-node", { "BROKEN_REALNODE.txt": "x\n", "BROKEN_NODE.txt": "x\n" });
  const mended = fx.merge("fix/node", { "BROKEN_NODE.txt": null });
  fx.merge("feat/bad-both", { "BROKEN_NODE.txt": "x\n", "BROKEN_BROWSER.txt": "x\n" });
  const s = tick(nodeVerifier(t, fx), { revert: "main" });
  const res = s.results.find((r) => r.step === "browser");
  assert.deepEqual(res.bisect.candidates, [real.sha, mended.sha], "not the mend alone");
  assert.equal(res.revert, null, "never reverted");
});

test("M2 a culprit red with a pill-node that passes its confirm runs without one is unconfirmed, not flaky", (t) => {
  const { fx, board, tick } = setup(t);
  tick(nodeVerifier(t, fx));
  const real = fx.merge("feat/bad-real-node", { "BROKEN_REALNODE.txt": "x\n" });
  fx.merge("feat/bad-both", { "BROKEN_NODE.txt": "x\n", "BROKEN_BROWSER.txt": "x\n" });
  // pill-node builds there for the probe, and no more after it.
  let built = 0;
  const v = nodeVerifier(t, fx, { flake: ({ step, tip, onlyStep }) => step === "node" && tip === real.sha && onlyStep === "browser" && ++built > 1 });
  const s = tick(v);
  const res = s.results.find((r) => r.step === "browser");
  assert.deepEqual([res.outcome, res.culprit, res.bisect.unconfirmed], ["red", real.sha, true]);
  assert.equal(built, 3, "one probe, two confirm runs");
  assert.match(incidentsOf(board).find((i) => i.labels.step === "browser").body, /passed there without the tests that want it/);
});

test("M2 a pill-node killed while it builds: once more with the browser step behind it; killed again, the browser step still runs", (t) => {
  const { fx, board, tick } = setup(t);
  tick(nodeVerifier(t, fx));
  const green = fx.originMain();
  fx.merge("feat/n0", { "n0.txt": "x\n" });
  const once = nodeVerifier(t, fx, { kill: ({ step, onlySteps }) => step === "node" && !onlySteps });
  assert.equal(tick(once).status, "green");
  assert.deepEqual(once.calls.map((c) => c.ran), [["build", "node", "unit"], ["build", "node", "browser"]], "browser runs once, with the pill-node it wants");

  const head = fx.originMain();
  const bad = fx.merge("feat/bad-browser", { "BROKEN_BROWSER.txt": "x\n" });
  const twice = nodeVerifier(t, fx, { kill: ({ step, onlyStep }) => step === "node" && !onlyStep });
  const s = tick(twice);
  assert.deepEqual(outcomesOf(s), [["node", "infra-error"], ["browser", "red"]]);
  assert.equal(s.culprit, bad.sha);
  const st = board.labels(board.state);
  assert.notEqual(head, green);
  assert.equal(st.last_green, head);
  assert.equal(st.red_head, undefined, "node was not judged: the head is looked at again");
});

test("M2 a red pill-node and a killed build: the browser step runs on the retry, and pill-node keeps the red it had", (t) => {
  const { fx, tick } = setup(t);
  tick(nodeVerifier(t, fx));
  const bad = fx.merge("feat/bad-node", { "BROKEN_NODE.txt": "x\n" });
  const v = nodeVerifier(t, fx, { kill: ({ step, onlyStep, onlySteps }) => step === "build" && !onlyStep && !onlySteps });
  const s = tick(v);
  assert.deepEqual(v.calls.slice(0, 2).map((c) => c.ran), [["build", "node"], ["build", "node", "unit", "browser"]]);
  assert.deepEqual(outcomesOf(s), [["node", "red"]]);
  assert.equal(s.culprit, bad.sha);
});

test("M2 pill-node no longer builds on the last green either (the box changed): a browser regression is still told from it", (t) => {
  const { fx, board, tick } = setup(t);
  tick(nodeVerifier(t, fx));
  const bad = fx.merge("feat/bad-browser", { "BROKEN_BROWSER.txt": "x\n" });
  // Red wherever it is built, whatever the tree.
  const v = nodeVerifier(t, fx);
  const box = (args) => {
    const r = v(args);
    if (!r.steps.some((s) => s.name === "node")) return r;
    const failures = [{ step: "node", tail: "no linker", code: 1, infra: false }, ...r.failures];
    const own = failures.find((f) => f.step === args.onlyStep) || failures[0];
    return { ...r, ok: false, failures, failed: own.step, tail: own.tail, infra: false };
  };
  const s = tick(box);
  assert.deepEqual(outcomesOf(s), [["node", "base-red"], ["browser", "red"]]);
  assert.equal(incidentsOf(board).find((i) => i.labels.step === "browser").labels.culprit, bad.sha);
});

test("M2 a pill-node killed on every run: a browser regression is still bisected, pinned and filed, each commit in one run", (t) => {
  const { fx, board, tick } = setup(t);
  tick(nodeVerifier(t, fx));
  const green = fx.originMain();
  for (let i = 0; i < 3; i++) fx.merge(`feat/a${i}`, { [`a${i}.txt`]: "x\n" });
  const bad = fx.merge("feat/bad-browser", { "BROKEN_BROWSER.txt": "x\n" });
  fx.merge("feat/b0", { "b0.txt": "x\n" });
  const v = nodeVerifier(t, fx, { kill: ({ step }) => step === "node" });
  const s = tick(v, { revert: "main" });
  assert.deepEqual(outcomesOf(s), [["node", "infra-error"], ["browser", "red"]]);
  assert.deepEqual([s.culprit, s.bisect.candidates], [bad.sha, undefined]);
  const [inc] = incidentsOf(board);
  assert.deepEqual([inc.labels.step, inc.labels.severity, inc.labels.culprit], ["browser", "p0", bad.sha]);
  assert.match(s.revert.reason, /`node`, which `browser` uses, was killed with the revert .*could not be checked in full, not pushed/);
  const below = v.calls.filter((c) => c.onlyStep === "browser");
  assert.ok(below.every((c) => c.ran.join() === "build,node,browser"), "never stopped at the killed pill-node");
  // The last green, each probe, the confirm run and the revert's: node's timeout is waited for once in each.
  assert.equal(below.length, 1 + s.bisect.tested.length + 1 + 1);
  const st = board.labels(board.state);
  assert.deepEqual([st.last_green, st.red_head], [green, undefined], "node was not judged: the head is looked at again");
});

test("M2 a pill-node killed twice below head alone: a pass without it is a part, tried twice on the first commit alone, and nobody is blamed for sure", (t) => {
  const { fx, board, tick } = setup(t);
  tick(nodeVerifier(t, fx));
  const green = fx.originMain();
  const n0 = fx.merge("feat/n0", { "n0.txt": "x\n" });
  const bad = fx.merge("feat/bad-real-node", { "BROKEN_REALNODE.txt": "x\n" });
  const v = nodeVerifier(t, fx, { kill: ({ step, tip }) => step === "node" && tip !== bad.sha });
  const s = tick(v, { revert: "main" });
  assert.deepEqual(outcomesOf(s), [["browser", "red"]]);
  assert.deepEqual([s.bisect.candidates, s.revert], [[n0.sha, bad.sha], null]);
  assert.match(incidentsOf(board)[0].body, new RegExp(`could not check it in full: \`${n0.sha.slice(0, 10)}\``));
  const ranAt = (sha) => v.calls.filter((c) => c.tip === sha).map((c) => c.ran);
  assert.deepEqual(ranAt(green), [["build", "node"], ["build", "node", "browser"]]);
  assert.deepEqual(ranAt(n0.sha), [["build", "node", "browser"]], "killed twice on the last green already: one try");
});

test("M2 a pill-node killed on every commit below head, built on head: tried twice on the first probe alone, and the culprit still pinned", (t) => {
  const { fx, board, tick } = setup(t);
  tick(nodeVerifier(t, fx));
  const green = fx.originMain();
  for (let i = 0; i < 7; i++) fx.merge(`feat/a${i}`, { [`a${i}.txt`]: "x\n" });
  const bad = fx.merge("feat/bad-browser", { "BROKEN_BROWSER.txt": "x\n" });
  for (let i = 0; i < 4; i++) fx.merge(`feat/b${i}`, { [`b${i}.txt`]: "x\n" });
  const head = fx.originMain();
  const v = nodeVerifier(t, fx, { kill: ({ step, tip }) => step === "node" && tip !== head && tip !== green });
  const s = tick(v);
  assert.deepEqual(outcomesOf(s), [["browser", "red"]]);
  assert.deepEqual([s.culprit, s.bisect.candidates], [bad.sha, undefined]);
  assert.equal(incidentsOf(board)[0].labels.culprit, bad.sha);
  const probes = v.calls.filter((c) => c.onlyStep === "browser" && c.tip !== green);
  assert.ok(s.bisect.tested.length > 2, "several probes");
  assert.deepEqual(probes[0].ran, ["build", "node"], "the first stops at the killed pill-node, and is run again");
  assert.equal(probes[1].tip, probes[0].tip);
  assert.ok(probes.slice(1).every((c) => c.ran.join() === "build,node,browser"), "none after it does");
  assert.equal(probes.length, 1 + s.bisect.tested.length + 1, "that one more, each probe, the confirm run");
});

test("M2 a pill-node killed once on each commit below head: run again on every one, as none was killed twice", (t) => {
  const { fx, tick } = setup(t);
  tick(nodeVerifier(t, fx));
  for (let i = 0; i < 3; i++) fx.merge(`feat/a${i}`, { [`a${i}.txt`]: "x\n" });
  const bad = fx.merge("feat/bad-real-node", { "BROKEN_REALNODE.txt": "x\n" });
  fx.merge("feat/b0", { "b0.txt": "x\n" });
  const head = fx.originMain();
  const seen = new Set();
  const once = ({ step, tip }) => step === "node" && tip !== head && !seen.has(tip) && !!seen.add(tip);
  const s = tick(nodeVerifier(t, fx, { kill: once }));
  assert.deepEqual([s.culprit, s.bisect.candidates, s.bisect.skipped], [bad.sha, undefined, undefined], "each checked in full");
});

test("M2 a build killed twice for another step: a pill-node killed once is still run again for the browser step, and its culprit pinned", (t) => {
  const { fx, tick } = setup(t);
  tick(nodeVerifier(t, fx));
  for (let i = 0; i < 3; i++) fx.merge(`feat/a${i}`, { [`a${i}.txt`]: "x\n" });
  const bad = fx.merge("feat/bad-both", { "BROKEN_UNIT.txt": "x\n", "BROKEN_REALNODE.txt": "x\n" });
  fx.merge("feat/b0", { "b0.txt": "x\n" });
  const seen = new Set();
  const nodeOnce = ({ step, tip, onlyStep }) => step === "node" && onlyStep === "browser" && !seen.has(tip) && !!seen.add(tip);
  const v = nodeVerifier(t, fx, { kill: (c) => (c.step === "build" && c.onlyStep === "unit") || nodeOnce(c) });
  const s = tick(v);
  assert.deepEqual(outcomesOf(s), [["unit", "infra-error"], ["browser", "red"]]);
  assert.deepEqual(v.calls.filter((c) => c.onlyStep === "unit").map((c) => c.ran), [["build"], ["build"]], "the build, killed twice on one commit");
  const browser = s.results[1];
  assert.deepEqual([browser.culprit, browser.bisect.candidates, browser.bisect.skipped], [bad.sha, undefined, undefined], "each checked in full");
});

test("M2 the browser step itself, or the build it needs, killed twice below head: infra-error still, nothing filed", (t) => {
  for (const what of ["browser", "build"]) {
    const { fx, board, tick } = setup(t);
    tick(nodeVerifier(t, fx));
    fx.merge("feat/bad-browser", { "BROKEN_BROWSER.txt": "x\n" });
    const s = tick(nodeVerifier(t, fx, { kill: ({ step, onlyStep }) => step === "node" || (step === what && !!onlyStep) }));
    assert.deepEqual(outcomesOf(s), [["node", "infra-error"], ["browser", "infra-error"]], what);
    assert.equal(incidentsOf(board).length, 0, what);
  }
});

test("M2 candidates the bisect never ran are told from those it could not check in full", (t) => {
  const { fx, board, tick } = setup(t);
  tick(nodeVerifier(t, fx));
  const real = fx.merge("feat/bad-real-node", { "BROKEN_REALNODE.txt": "x\n", "BROKEN_NODE.txt": "x\n" });
  const quiet = [1, 2, 3].map((i) => fx.merge(`feat/q${i}`, { [`q${i}.txt`]: "x\n" }));
  const mended = fx.merge("fix/node", { "BROKEN_NODE.txt": null });
  fx.merge("feat/bad-both", { "BROKEN_NODE.txt": "x\n", "BROKEN_BROWSER.txt": "x\n" });
  const s = tick(nodeVerifier(t, fx), { revert: "main" });
  const res = s.results.find((r) => r.step === "browser");
  const all = [real, ...quiet, mended].map((m) => m.sha);
  assert.deepEqual([res.culprit, res.bisect.candidates, res.revert], [mended.sha, all, null]);
  const ran = new Set(res.bisect.tested.map((p) => p.sha));
  const named = (shas) => shas.map((sha) => `\`${sha.slice(0, 10)}\``).join(", ");
  const before = all.slice(0, -1);
  const partial = before.filter((sha) => ran.has(sha));
  const notRun = before.filter((sha) => !ran.has(sha));
  assert.ok(partial.length && notRun.length, "both kinds");
  const { body } = incidentsOf(board).find((i) => i.labels.step === "browser");
  assert.ok(body.includes(`could not check it in full: ${named(partial)}; or were not run`), body);
  assert.ok(body.includes(`which clears none of them: ${named(notRun)}.`), body);
  assert.ok(body.includes(`(${partial.length} not checked in full, ${notRun.length} not run)`), body);
  assert.match(body, /run `browser` on those not run/);
});

test("M2 a pinned culprit red with a pill-node, its parent the last green passing without one: not said to be missing in both", (t) => {
  const { fx, board, tick } = setup(t);
  tick(nodeVerifier(t, fx));
  const green = fx.originMain();
  const bad = fx.merge("feat/bad-real-node", { "BROKEN_REALNODE.txt": "x\n" });
  const s = tick(nodeVerifier(t, fx, { flake: ({ step, tip }) => step === "node" && tip === green }));
  assert.deepEqual([s.culprit, s.bisect.candidates], [bad.sha, undefined]);
  const [{ body }] = incidentsOf(board);
  assert.match(body, new RegExp(`its parent \`${green.slice(0, 10)}\` passed without \`node\` \\(not passing there this time, but passing where \`browser\` was red`));
  assert.ok(!body.includes("nor where"), body);
});

test("M2 a browser regression landed while pill-node was broken, and pill-node mended before head: pinned, by a pass without one like its own red run", (t) => {
  const { fx, board, tick } = setup(t);
  tick(nodeVerifier(t, fx));
  const outage = fx.merge("feat/bad-node", { "BROKEN_NODE.txt": "x\n" });
  const bad = fx.merge("feat/bad-browser", { "BROKEN_BROWSER.txt": "x\n" });
  fx.merge("fix/node", { "BROKEN_NODE.txt": null });
  board.addRoot(bad.seq, { status: "merged", lane: "A", branch: "feat/bad-browser" });
  const s = tick(nodeVerifier(t, fx), { revert: "main" });
  assert.deepEqual(outcomesOf(s), [["browser", "red"]]);
  assert.equal(s.culprit, bad.sha);
  assert.deepEqual(s.bisect.skipped, [outage.sha], "no green by head's red run, which had a pill-node");
  assert.equal(s.bisect.candidates, undefined, "the pass before it, without a pill-node as its own red run, clears that commit");
  const [inc] = incidentsOf(board);
  assert.equal(inc.labels.candidates, undefined);
  assert.match(inc.body, /^\*\*P0 green-main-watch:\*\* main went red at /);
  assert.equal(s.revert.pushed, "main", "green in full with it reverted: it was the one");
  const [reply] = board.msgs.get(bad.seq).replies;
  assert.match(reply, /Reverted in `[0-9a-f]{10}`\. Fix it, then enqueue again\.$/, "so its thread has no doubt to tell");
  assert.ok(!board.labels(board.state)["inc.browser"].includes("maybe-mended"));
});

test("M2 two browser regressions in one pill-node outage, the plain one mended: the incident names it and keeps the skipped commits as candidates", (t) => {
  const { fx, board, tick } = setup(t);
  tick(nodeVerifier(t, fx));
  const cut = (sha) => sha.slice(0, 10);
  const n0 = fx.merge("feat/n0", { "n0.txt": "x\n" });
  fx.merge("feat/bad-node", { "BROKEN_NODE.txt": "x\n" });
  const real = fx.merge("feat/bad-real-node", { "BROKEN_REALNODE.txt": "x\n" });
  const plain = fx.merge("feat/bad-browser", { "BROKEN_BROWSER.txt": "x\n" });
  fx.merge("fix/browser", { "BROKEN_BROWSER.txt": null });
  fx.merge("fix/node", { "BROKEN_NODE.txt": null });
  const tip = fx.originMain();
  board.addRoot(plain.seq, { status: "merged", lane: "A", branch: "feat/bad-browser" });
  const s = tick(nodeVerifier(t, fx), { revert: "main" });
  assert.deepEqual(outcomesOf(s), [["browser", "red"]]);
  assert.deepEqual([s.culprit, s.bisect.candidates], [plain.sha, undefined]);
  assert.ok(s.bisect.also.includes(real.sha), "the commit head is red for");
  assert.ok(!s.bisect.also.includes(n0.sha), "passed in full");
  const [inc] = incidentsOf(board);
  assert.equal(inc.labels.also_candidates, s.bisect.also.map(cut).join(","));
  assert.match(inc.body, new RegExp(`\`browser\` was red on head with \`node\` passing, but at \`${cut(plain.sha)}\` without`));
  assert.match(inc.body, new RegExp(`Also candidates: .*\`${cut(real.sha)}\`.* \\(skipped by the bisect, not cleared\\), and any commit after \`${cut(plain.sha)}\``));
  assert.equal(s.revert.pushed, undefined, "its revert mends nothing");
  assert.equal(fx.originMain(), tip);
  // Its merge's thread, and a later tick's reply on the incident, say so too.
  const [reply] = board.msgs.get(plain.seq).replies;
  assert.match(reply, /this merge turned main red.* But `browser` was red on head with `node` passing, and here without: this may be mended already, and what is red on head another commit's \(see the incident\)\. If it is not mended, fix it, then enqueue again\.$/);
  assert.equal(board.labels(board.state)["inc.browser"], `${inc.seq}|regression|${plain.sha}||maybe-mended`);
  fx.merge("feat/more", { "more.txt": "x\n" });
  assert.equal(tick(nodeVerifier(t, fx)).status, "still-red");
  assert.match(inc.replies.at(-1), new RegExp(`still red.*culprit \`${cut(plain.sha)}\`, not reverted yet; it may be mended already, and what is red on head another commit's \\(see the incident\\)\\)\\.$`));
  assert.equal(board.labels(board.state)["inc.browser"], `${inc.seq}|regression|${plain.sha}||maybe-mended`, "kept for the next one");
});

test("M2 a culprit reverted for another step it broke: its browser incident may still be mended, as the revert was not checked on that step", (t) => {
  const { fx, board, tick } = setup(t);
  tick(nodeVerifier(t, fx));
  fx.merge("feat/bad-node", { "BROKEN_NODE.txt": "x\n" });
  const bad = fx.merge("feat/bad-both", { "BROKEN_UNIT.txt": "x\n", "BROKEN_BROWSER.txt": "x\n" });
  fx.merge("fix/node", { "BROKEN_NODE.txt": null });
  const s = tick(nodeVerifier(t, fx), { revert: "main" });
  assert.deepEqual(s.results.map((r) => [r.step, r.culprit, r.revert.pushed, r.revert.step]), [["unit", bad.sha, "main", "unit"], ["browser", bad.sha, "main", "unit"]]);
  const st = board.labels(board.state);
  assert.ok(!st["inc.unit"].includes("maybe-mended"));
  assert.ok(st["inc.browser"].endsWith("|maybe-mended"));
});

test("M2 a merge told its step may be mended already is told once more of one it broke for sure; never the other way round", (t) => {
  const { fx, board, tick } = setup(t);
  const more = [{ name: "visual", needs: ["build"], uses: ["node"] }, { name: "swipe", needs: ["build"] }, { name: "last", needs: ["build"] }];
  tick(nodeVerifier(t, fx, { more }));
  fx.merge("feat/bad-node", { "BROKEN_NODE.txt": "x\n" });
  const late = fx.merge("feat/bad-late", { "BROKEN_BROWSER.txt": "x\n", "BROKEN_VISUAL.txt": "x\n", "BROKEN_SWIPE.txt": "x\n", "BROKEN_LAST.txt": "x\n" });
  fx.merge("fix/node", { "BROKEN_NODE.txt": null });
  board.addRoot(late.seq, { status: "merged" });
  const s = tick(nodeVerifier(t, fx, { more }));
  assert.deepEqual(s.results.map((r) => [r.step, r.culprit]), ["browser", "visual", "swipe", "last"].map((step) => [step, late.sha]));
  const { replies } = board.msgs.get(late.seq);
  assert.equal(replies.length, 2, "nothing new to say of a second that may be mended, nor of a second sure one");
  assert.match(replies[0], /turned main red\*\* \(`browser`.*this may be mended already/);
  assert.match(replies[1], new RegExp(`turned main red\\*\\* \\(\`swipe\`.* #${s.results[2].incident}\\. Fix it, then enqueue again\\.$`));

  const two = setup(t);
  two.tick(nodeVerifier(t, two.fx));
  two.fx.merge("feat/bad-node", { "BROKEN_NODE.txt": "x\n" });
  const both = two.fx.merge("feat/bad-both", { "BROKEN_UNIT.txt": "x\n", "BROKEN_BROWSER.txt": "x\n" });
  two.fx.merge("fix/node", { "BROKEN_NODE.txt": null });
  two.board.addRoot(both.seq, { status: "merged" });
  assert.deepEqual(outcomesOf(two.tick(nodeVerifier(t, two.fx))), [["unit", "red"], ["browser", "red"]]);
  const told = two.board.msgs.get(both.seq).replies;
  assert.equal(told.length, 1, "the sure one came first");
  assert.match(told[0], /\(`unit`.*Fix it, then enqueue again\.$/);
});

test("FileState keeps that an incident may be mended already: read back, through later writes, and in the next tick's reply", (t) => {
  const fx = fixture(t);
  const board = new MockBoard();
  const git = makeGit(fx.runner);
  const unit = new FileState(join(fx.root, "unit.json"), "thr_W");
  assert.ok(unit.acquire("run_1").ok);
  const incidents = {
    browser: { seq: 4, kind: "regression", culprit: "a".repeat(40), revert: null, maybeMended: true },
    unit: { seq: 5, kind: "regression", culprit: "b".repeat(40), revert: null },
  };
  assert.ok(unit.write({ incidents }).ok);
  assert.deepEqual(unit.read().incidents, incidents);
  assert.ok(unit.write({ last_green: "c".repeat(40) }).ok);
  assert.deepEqual(unit.read().incidents, incidents, "a write of another key keeps it");

  const state = new FileState(join(fx.root, "state.json"), "thr_W");
  const tick = () => runTick(opts(fx), { git, board, state, verify: nodeVerifier(t, fx), log: () => {}, sleep: () => {} });
  assert.equal(tick().status, "seeded");
  fx.merge("feat/bad-node", { "BROKEN_NODE.txt": "x\n" });
  fx.merge("feat/bad-browser", { "BROKEN_BROWSER.txt": "x\n" });
  fx.merge("fix/node", { "BROKEN_NODE.txt": null });
  assert.equal(tick().status, "red");
  const [inc] = incidentsOf(board);
  for (const n of [1, 2]) {
    fx.merge(`feat/more-${n}`, { [`more-${n}.txt`]: "x\n" });
    assert.equal(tick().status, "still-red");
    assert.equal(inc.replies.length, n);
    assert.match(inc.replies.at(-1), /still red.*it may be mended already/, `later tick ${n}`);
  }
});

test("M2 the head's own browser regression landed after the culprit: a candidate too, and no commit skipped before a pass in full is", (t) => {
  const { fx, tick } = setup(t);
  tick(nodeVerifier(t, fx));
  for (let i = 0; i < 3; i++) fx.merge(`feat/a${i}`, { [`a${i}.txt`]: "x\n" });
  const cleared = fx.merge("feat/bad-node", { "BROKEN_NODE.txt": "x\n" });
  const full = fx.merge("fix/node", { "BROKEN_NODE.txt": null });
  const plain = fx.merge("feat/bad-both", { "BROKEN_NODE.txt": "x\n", "BROKEN_BROWSER.txt": "x\n" });
  const real = fx.merge("feat/bad-real-node", { "BROKEN_REALNODE.txt": "x\n", "BROKEN_BROWSER.txt": null });
  fx.merge("fix/node-2", { "BROKEN_NODE.txt": null });
  const s = tick(nodeVerifier(t, fx));
  assert.deepEqual([s.culprit, s.bisect.candidates], [plain.sha, undefined]);
  const verdict = (m) => s.bisect.tested.find((p) => p.sha === m.sha)?.red;
  assert.deepEqual([verdict(cleared), verdict(full), verdict(real)], [null, false, null]);
  assert.deepEqual(s.bisect.also, [real.sha]);
});

test("R1(a) recorded only when every skipped step sits behind a really red step", (t) => {
  const { fx, board, tick } = setup(t);
  tick(depVerifier(fx));
  const bad = fx.merge("feat/bad-build", { "BROKEN_BUILD.txt": "x\n" });
  const s = tick(depVerifier(fx));
  assert.equal(s.status, "red");
  assert.equal(s.culprit, bad.sha);
  assert.deepEqual(s.results.map((r) => [r.step, r.outcome]), [["app", "skipped"], ["e2e", "skipped"], ["build", "red"]]);
  assert.equal(board.labels(board.state).red_head, bad.sha, "app and e2e are behind a red build: judged enough");
});

test("R1(b) a killed step whose retry fails in one of its needs stays unknown: its incident stays open, the need is not blamed, red_head waits", (t) => {
  const { fx, board, tick } = setup(t);
  tick(depVerifier(fx));
  const bad = fx.merge("feat/bad-app", { "BROKEN_APP.txt": "x\n" });
  tick(depVerifier(fx));
  const incApp = incidentsOf(board).find((i) => i.labels.step === "app");
  assert.equal(incApp.labels.culprit, bad.sha);
  fx.merge("fix/app", { "BROKEN_APP.txt": null });
  // app is killed on the full suite; on its retry build (which passed on the full suite) fails, so app is skipped.
  const inner = depVerifier(fx, { kill: ({ step, onlyStep, onlySteps }) => step === "app" && !onlyStep && !onlySteps });
  const flip = (args) => {
    const r = inner(args);
    if (!args.onlySteps) return r;
    return { ok: false, steps: r.steps, failures: [{ step: "build", tail: "build red on the retry", infra: false, code: 1 }], skipped: ["app"], failed: "build", tail: "build red on the retry" };
  };
  const s = tick(flip);
  assert.equal(incApp.labels.status, "open", "app was never seen passing: its incident is not resolved");
  assert.deepEqual(s.results.map((r) => [r.step, r.outcome]).sort(), [["app", "skipped"], ["build", "infra-error"]].sort());
  assert.equal(s.status, "infra-error", "nothing red: never still-red");
  assert.equal(incidentsOf(board).length, 1, "build is not bisected or filed on a single flipped run");
  assert.match(s.notes.join("\n"), /`build` passed on the full suite and failed when run again/);
  const st = board.labels(board.state);
  assert.equal(st.red_head, undefined);
  assert.ok(st["inc.app"]);
  // Next tick, all green: app's incident resolves then.
  assert.equal(tick(depVerifier(fx)).status, "recovered");
  assert.equal(incApp.labels.status, "resolved");
});

test("Note 2: a bisect probe where a step it needs fails is skipped, not red: the right culprit, not the build break before it", (t) => {
  const { fx, tick } = setup(t);
  tick(depVerifier(fx));
  fx.merge("feat/n0", { "n0.txt": "x\n" });
  fx.merge("feat/n1", { "n1.txt": "x\n" });
  const buildBreak = fx.merge("feat/build-break", { "BROKEN_BUILD.txt": "x\n" });
  fx.merge("fix/build", { "BROKEN_BUILD.txt": null });
  const bad = fx.merge("feat/bad-app", { "BROKEN_APP.txt": "x\n" });
  fx.merge("feat/n5", { "n5.txt": "x\n" });
  const s = tick(depVerifier(fx));
  assert.equal(s.status, "red");
  assert.equal(s.culprit, bad.sha, `not the build break ${buildBreak.sha.slice(0, 7)}`);
  assert.deepEqual(s.bisect.skipped, [buildBreak.sha]);
  assert.ok(s.bisect.tested.some((p) => p.sha === buildBreak.sha && p.red === null));
});

test("Note 2: a culprit not pinned to one commit (all before it skipped) names its candidates and is never reverted", (t) => {
  const { fx, board, tick } = setup(t);
  tick(depVerifier(fx));
  const before = fx.originMain();
  const buildBreak = fx.merge("feat/build-break", { "BROKEN_BUILD.txt": "x\n" });
  const bad = fx.merge("feat/bad-app-and-fix", { "BROKEN_BUILD.txt": null, "BROKEN_APP.txt": "x\n" });
  board.addRoot(bad.seq, { status: "merged" });
  fx.merge("feat/n", { "n.txt": "x\n" });
  const s = tick(depVerifier(fx), { revert: "main" });
  assert.equal(s.status, "red");
  assert.equal(s.culprit, bad.sha);
  assert.deepEqual(s.bisect.candidates, [buildBreak.sha, bad.sha]);
  const [inc] = incidentsOf(board);
  assert.equal(inc.labels.candidates, [buildBreak.sha, bad.sha].map((c) => c.slice(0, 10)).join(","));
  assert.match(inc.body, /one of 2 commits/);
  assert.match(inc.body, /Nothing reverted/);
  assert.notEqual(sh(fx.origin, "rev-parse", "main^"), before, "sanity");
  assert.ok(fx.has("main", "BROKEN_APP.txt"), "nothing reverted on main");
  assert.equal(board.msgs.get(bad.seq).replies.length, 0, "no merge blamed for sure: no reply on its root");
  assert.equal(board.labels(LOCKS["main-push"]).lock, "free");
  // Minor 2: an unpinned culprit is its own kind: no `culprit` mirrored onto the state, no "not reverted yet" later.
  const st = board.labels(board.state);
  assert.equal(st["inc.app"], `${inc.seq}|candidates|${bad.sha}|`);
  assert.equal(st.incident, String(inc.seq));
  assert.equal(st.culprit, undefined, "the culprit is not known: nothing mirrored");
  assert.equal(st.revert, undefined);
  fx.merge("feat/m", { "m.txt": "x\n" });
  const s2 = tick(depVerifier(fx), { revert: "main" });
  assert.equal(s2.status, "still-red");
  assert.equal(s2.culprit, undefined, "a still-red unpinned incident names no culprit");
  assert.match(inc.replies.at(-1), /still red.*culprit not pinned to one commit \(first seen red on `[0-9a-f]{10}`\): nothing reverted/);
  assert.doesNotMatch(inc.replies.at(-1), /not reverted yet/);
  assert.equal(board.labels(board.state).culprit, undefined);
});

/** A check of `app` on `target` where its need `build` fails, the first `times` confirm-style runs (onlyStep there). */
function needFails(inner, target, times) {
  let n = 0;
  const verify = (args) => {
    const r = inner(args);
    if (!(args.onlyStep === "app" && args.tip === target) || n >= times) return r;
    n++;
    return { ok: false, steps: r.steps, failures: [{ step: "build", tail: "build red on the confirm run", infra: false, code: 1 }], skipped: ["app"], failed: "build", tail: "build red on the confirm run" };
  };
  verify.calls = inner.calls;
  return verify;
}

test("Minor 1: a confirm run where a step it needs fails settles nothing: run once more; red then is a regression (reverted)", (t) => {
  const { fx, board, tick } = setup(t);
  tick(depVerifier(fx));
  const bad = fx.merge("feat/bad-app", { "BROKEN_APP.txt": "x\n" });
  board.addRoot(bad.seq, { status: "merged" });
  const inner = depVerifier(fx);
  const s = tick(needFails(inner, bad.sha, 1), { revert: "main" });
  assert.equal(s.status, "red");
  assert.equal(s.culprit, bad.sha);
  assert.equal(s.bisect.candidates, undefined);
  assert.equal(inner.calls.filter((c) => c.tip === bad.sha && c.onlyStep === "app").length >= 2, true, "confirmed on a second confirm run");
  const [inc] = incidentsOf(board);
  assert.match(inc.body, /\+ 2 confirm runs/);
  assert.equal(s.revert.pushed, "main", "red twice on the step itself: reverted");
  assert.equal(board.labels(board.state)["inc.app"].split("|")[1], "regression");
});

test("Minor 1: a confirm run that passes once more after a need failed is a flake: P1, nothing reverted", (t) => {
  const { fx, board, tick } = setup(t);
  tick(depVerifier(fx));
  const bad = fx.merge("feat/bad-app", { "BROKEN_APP.txt": "x\n" });
  board.addRoot(bad.seq, { status: "merged" });
  const inner = depVerifier(fx);
  let confirms = 0;
  const v = (args) => {
    if (!(args.onlyStep === "app" && args.tip === bad.sha)) return inner(args);
    confirms++;
    if (confirms === 1) return { ok: false, steps: [], failures: [{ step: "build", tail: "build red", infra: false, code: 1 }], skipped: ["app"], failed: "build", tail: "build red" };
    return { ok: true, steps: [], failures: [], skipped: [] };
  };
  const s = tick(v, { revert: "main" });
  assert.equal(confirms, 2);
  assert.equal(s.status, "flaky");
  assert.ok(fx.has("main", "BROKEN_APP.txt"), "flaky: nothing reverted");
  const [inc] = incidentsOf(board);
  assert.equal(inc.labels.severity, "p1");
  assert.equal(inc.labels.flaky, "true");
  assert.match(inc.body, /\+ 2 confirm runs/);
});

test("Minor 1: a need failing on both confirm runs files the culprit unpinned (kind candidates), P0, never reverted", (t) => {
  const { fx, board, tick } = setup(t);
  tick(depVerifier(fx));
  const bad = fx.merge("feat/bad-app", { "BROKEN_APP.txt": "x\n" });
  board.addRoot(bad.seq, { status: "merged" });
  const s = tick(needFails(depVerifier(fx), bad.sha, 2), { revert: "main" });
  assert.equal(s.status, "red");
  assert.deepEqual(s.bisect.candidates, [bad.sha]);
  assert.equal(s.bisect.unconfirmed, true);
  assert.equal(s.revert, null, "never reverted");
  assert.ok(fx.has("main", "BROKEN_APP.txt"), "nothing reverted on main");
  assert.equal(board.labels(LOCKS["main-push"]).lock, "free");
  const [inc] = incidentsOf(board);
  assert.equal(inc.labels.severity, "p0");
  assert.equal(inc.labels.unconfirmed, "true");
  assert.equal(inc.labels.candidates, bad.sha.slice(0, 10));
  assert.match(inc.body, /not confirmed there \(a step it needs failed on 2 confirm runs\)/);
  assert.match(inc.body, /`build`, which `app` needs, failed there/);
  assert.match(inc.body, /Nothing reverted/);
  assert.equal(board.msgs.get(bad.seq).replies.length, 0, "no merge blamed for sure");
  const st = board.labels(board.state);
  assert.equal(st["inc.app"], `${inc.seq}|candidates|${bad.sha}|`);
  assert.equal(st.culprit, undefined);
  assert.equal(st.red_head, bad.sha, "every step judged: on record");
});

test("Note 1: one culprit breaking two steps: the second probes the known culprit and its parent, no second bisect; its incident names the step the revert was checked on", (t) => {
  const { fx, board, tick } = setup(t);
  tick(stepVerifier(fx));
  for (let i = 0; i < 6; i++) fx.merge(`feat/ok-${i}`, { [`ok-${i}.txt`]: "x\n" });
  const bad = fx.merge("feat/bad-both", { "BROKEN_A.txt": "x\n", "BROKEN_B.txt": "x\n" });
  board.addRoot(bad.seq, { status: "merged" });
  fx.merge("feat/after", { "after.txt": "x\n" });
  const v = stepVerifier(fx);
  const s = tick(v, { revert: "main" });
  assert.deepEqual(s.results.map((r) => [r.step, r.outcome, r.culprit]), [["a", "red", bad.sha], ["b", "red", bad.sha]]);
  const b = s.results[1];
  assert.equal(b.bisect.known, true);
  assert.equal(b.bisect.tested.length, 2, "the culprit and its parent");
  // b: last green check, culprit, its parent, confirm. No revert check on b (one revert per culprit).
  assert.equal(v.calls.filter((c) => c.onlyStep === "b").length, 4);
  const [incA, incB] = incidentsOf(board);
  assert.match(incA.replies.at(-1), /Reverted on main in .*\(`a` green on it/);
  assert.match(incB.replies.at(-1), /\(`a` green on it.*It was checked on `a` \(#\d+\), the step this culprit broke first; `b` was not run on it/);
  assert.match(incB.body, new RegExp(`The same culprit broke another step this tick: #${incA.seq}`));
  assert.match(incB.body, /a culprit already found this tick, and its parent/);
  assert.equal(board.msgs.get(bad.seq).replies.length, 1, "one reply on the merge's root");
});

test("Note 3: --revert main with main moving on every push: 3 pushes, the revert made again twice, never a third time it could not push", (t) => {
  const { fx, board, tick } = setup(t);
  tick(mockVerifier(fx));
  fx.merge("feat/bad", { "BROKEN.txt": "x\n" });
  const revertChecks = [];
  let n = 0;
  const v = mockVerifier(fx, {
    onCall: ({ tip }) => {
      if (spawnSync("git", ["merge-base", "--is-ancestor", tip, "main"], { cwd: fx.origin }).status === 0) return;
      revertChecks.push(tip);
      fx.land({ [`lane-${++n}.txt`]: "o\n" });
    },
  });
  const pushes = [];
  const s = runTick(opts(fx, { revert: "main" }), {
    git: (() => {
      const g = makeGit(fx.runner);
      const wrapped = (args, o) => g(args, o);
      wrapped.repo = g.repo;
      wrapped.try = (args, o) => {
        if (args[0] === "push") pushes.push(args.at(-1));
        return g.try(args, o);
      };
      return wrapped;
    })(),
    board,
    state: new BoardState(board, board.state, "thr_WATCH"),
    verify: v,
    log: () => {},
    sleep: () => {},
  });
  assert.equal(s.revert.pushed, undefined);
  assert.match(s.revert.reason, /main kept moving \(3 pushes refused\)/);
  assert.equal(pushes.length, 3);
  assert.equal(revertChecks.length, 3, "the first revert and two re-made ones: no fourth made after the last refused push");
  assert.equal(board.labels(LOCKS["main-push"]).lock, "free");
});

test("Note 4: main-push release is tried again on a refusal while it is ours; not ours any more is nothing to let go", () => {
  const board = new MockBoard();
  const seq = LOCKS["main-push"];
  board.label(seq, { set: { lock: "claimed", holder: "thr_W", run: "run_1", claimed_at: "1" } });
  const label = board.label.bind(board);
  let refuse = 2;
  board.label = (s, change) => (s === seq && change.set?.lock === "free" && refuse-- > 0 ? { ok: false, error: "hub busy" } : label(s, change));
  const slept = [];
  const r = releaseMainPush(board, seq, "thr_W", "abc", "run_1", { sleep: (ms) => slept.push(ms) });
  assert.deepEqual([r.ok, r.tries], [true, 3]);
  assert.deepEqual(slept, [1000, 2000]);
  assert.equal(board.labels(seq).lock, "free");
  assert.equal(board.labels(seq).head, "abc");
  // Always refused: a note, and the lock is said to stay claimed.
  board.label = label;
  board.label(seq, { set: { lock: "claimed", holder: "thr_W", run: "run_2" } });
  board.label = (s, change) => (s === seq && change.set?.lock === "free" ? { ok: false, error: "hub down" } : label(s, change));
  const summary = { notes: [] };
  const bad = releaseMainPush(board, seq, "thr_W", null, "run_2", { summary });
  assert.equal(bad.ok, false);
  assert.match(summary.notes[0], /release refused 3 times \(hub down\)/);
  // Broken as stale by someone else meanwhile: not ours, no retry.
  board.label = label;
  board.label(seq, { set: { lock: "claimed", holder: "thr_TRAIN", run: "run_9" } });
  const notOurs = releaseMainPush(board, seq, "thr_W", null, "run_2", { summary: { notes: [] } });
  assert.deepEqual([notOurs.ok, notOurs.notOurs, notOurs.tries], [true, true, 1]);
  assert.equal(board.labels(seq).holder, "thr_TRAIN");
});

test("Note 5: a no-baseline step skipped behind a red step is rebisected once per baseline and head, not every tick", (t) => {
  const { fx, board, tick } = setup(t);
  fx.merge("feat/ok", { "ok.txt": "1\n" });
  const green = fx.originMain();
  fx.merge("feat/bad-app", { "BROKEN_APP.txt": "x\n" });
  assert.equal(tick(depVerifier(fx)).status, "no-baseline-red");
  const [nb] = incidentsOf(board);
  assert.equal(nb.labels.step, "app");
  // build breaks too: app is skipped behind it from now on, so it cannot be bisected at this head.
  const bb = fx.merge("feat/bad-build", { "BROKEN_BUILD.txt": "x\n" });
  const v = depVerifier(fx);
  const s = tick(v, { lastGreen: green });
  assert.equal(s.status, "red");
  assert.equal(s.culprit, bb.sha);
  let st = board.labels(board.state);
  assert.equal(st.red_head, bb.sha, "app sits behind a red build: on record");
  assert.equal(st.rebisect_at, `${green}..${bb.sha}`);
  assert.equal(st["inc.app"].split("|")[1], "no-baseline", "still open, still no-baseline");
  v.calls.length = 0;
  const again = tick(v);
  assert.equal(again.status, "still-red");
  assert.equal(v.calls.length, 0, "the same baseline and head: nothing run again");
  // build is fixed and app is red: the no-baseline incident is bisected and superseded.
  fx.merge("fix/build", { "BROKEN_BUILD.txt": null });
  const s2 = tick(v);
  assert.equal(s2.status, "red");
  assert.equal(nb.labels.status, "superseded");
  st = board.labels(board.state);
  assert.equal(st.rebisect_at, undefined);
});

test("Note 6: custom --step names that collide under sanitizing or truncation get their own slugs; built-in slugs stay plain", () => {
  assert.notEqual(slugOf("lint: web"), slugOf("lint web"));
  assert.notEqual(slugOf("lint: web"), slugOf("lint-web"));
  assert.equal(slugOf("lint-web"), "lint-web", "a name that is its own slug stays plain");
  const long = "x".repeat(80);
  assert.notEqual(slugOf(`${long}-one`), slugOf(`${long}-two`), "same 56-char prefix, different steps");
  for (const n of [`${long}-one`, "lint: web", "Ünïcode step", "1st step"]) assert.match(`inc.${slugOf(n)}`, /^[a-z][a-z0-9_.-]{0,63}$/, n);
  assert.equal(slugOf("rust: pill workspace nextest"), "rust-pill-workspace-nextest");
  assert.equal(slugOf("e2e: build"), "e2e-build");
  assert.equal(slugOf("verify-cmd"), "verify-cmd");
  assert.notEqual(slugOf("e2e-build"), slugOf("e2e: build"), "a custom name on a built-in's slug is kept apart");
  assert.equal(slugOf("lint: web"), slugOf("lint: web"), "stable");
});

test("Minor #2: CI parity: the hub's gateway end-to-end test and pill-node's doc tests", () => {
  const has = (paths) => ({ exists: (p) => paths.includes(p) });
  const steps = fullSuite(has(["pill/Cargo.toml", "pill/crates/hub/tests/gateway.rs", "pill/crates/node/Cargo.toml"]));
  assert.deepEqual(steps.map((s) => s.name), ["rust: pill workspace nextest", "rust: pill workspace doc tests", "rust: hub gateway end-to-end", "rust: pill-node workspace nextest", "rust: pill-node workspace doc tests"]);
  assert.match(steps[2].cmd, /cargo build --locked -p pill-gateway && cargo test --locked -p pill-hub --test gateway -- --include-ignored --test-threads=1$/);
  assert.equal(steps[2].cwd, "pill");
  assert.match(steps[4].cmd, /boat-rust-env\.sh .*&& cargo test --doc --locked$/);
  assert.equal(steps[4].cwd, "pill/crates/node");
  assert.deepEqual(fullSuite(has(["pill/Cargo.toml", "pill/crates/hub/tests/gateway.rs"]), { suite: ["rust-node"] }), [], "--suite picks");
  for (const s of steps) assert.equal(slugOf(s.name), s.name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, ""), "built-in: plain slugs");
  assert.deepEqual([...needsOf([{ name: "a" }, { name: "b", needs: ["a"] }, { name: "c", needs: ["b"] }], "c")], ["b", "a"]);
});

test("CI parity: pill-node's vault_fill tests in a real Chrome", () => {
  const script = "pill/scripts/ci/vault-fill-chrome.sh";
  const has = (paths) => ({ exists: (p) => paths.includes(p) });
  const steps = fullSuite(has(["pill/crates/node/Cargo.toml", script]), { suite: ["rust-node"] });
  assert.deepEqual(steps.map((s) => s.name), ["rust: pill-node workspace nextest", "rust: pill-node workspace doc tests", "rust: pill-node vault fill (Chrome)"]);
  const step = steps[2];
  assert.equal(step.suite, "rust-node");
  assert.equal(step.needs, undefined, "a bisect probe runs it alone");
  assert.equal(slugOf(step.name), "rust-pill-node-vault-fill-chrome", "built-in: plain slug");
  // CI's rust-node job runs the same command, from the same folder.
  const root = resolve(dirname(SCRIPT), "../..");
  const [, command] = /&& (bash \S+)$/.exec(step.cmd);
  assert.equal(join(step.cwd, command.slice("bash ".length)), script);
  assert.ok(existsSync(join(root, script)));
  const [, job] = /^  rust-node:\n((?:(?: {4}.*)?\n)+)/m.exec(readFileSync(join(root, ".github/workflows/ci.yml"), "utf8"));
  assert.ok(job.includes(`working-directory: ${step.cwd}\n`));
  assert.ok(job.includes(`run: ${command}\n`), command);
});

test("vault-fill-chrome.sh runs every ignored vault_fill test, in CHROME, else PILL_CHROME_BIN", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "vault-fill-chrome-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  // A cargo that says what it was given, and that `ran` tests passed.
  writeFileSync(join(dir, "cargo"), '#!/bin/sh\necho "chrome=$CHROME args=$*"\necho "test result: ok. $RAN passed; 0 failed"\n');
  chmodSync(join(dir, "cargo"), 0o755);
  const run = (env, ran = 1) => spawnSync("bash", [join(dirname(SCRIPT), "ci/vault-fill-chrome.sh")], { encoding: "utf8", env: { PATH: `${dir}:${process.env.PATH}`, RAN: String(ran), ...env } });
  const both = run({ CHROME: "/a/chrome", PILL_CHROME_BIN: "/b/chrome" });
  assert.equal(both.status, 0, both.stderr);
  assert.match(both.stdout, /^chrome=\/a\/chrome args=test --locked --lib vault_fill:: -- --ignored /m);
  assert.match(run({ PILL_CHROME_BIN: "/b/chrome" }).stdout, /^chrome=\/b\/chrome /m);
  assert.match(run({ CHROME: "", PILL_CHROME_BIN: "/b/chrome" }).stdout, /^chrome=\/b\/chrome /m);
  assert.equal(run({ CHROME: "/a/chrome" }, 0).status, 1, "no test ran");
});

test("every built-in step can have an incident open at once, inside the hub's 32 labels a post", () => {
  assert.ok(BUILTIN_STEPS.filter((s) => s !== "verify-cmd").length <= MAX_STEP_INCIDENTS, "a new step wants room: raise MAX_STEP_INCIDENTS");
  const lockLabels = 6; // kind, lock, holder, run, claimed_at, head
  assert.ok(lockLabels + STATE_KEYS.length + MAX_STEP_INCIDENTS <= 32);
});

test("CI parity: the stamped hub's User-Agent test, last of rust-pill, by the name ci.yml and the test file give it", () => {
  const has = (paths) => ({ exists: (p) => paths.includes(p) });
  const file = "pill/crates/hub/tests/fleet/outbound_user_agent.rs";
  const tree = ["pill/Cargo.toml", "pill/crates/hub/tests/gateway.rs"];
  const name = "rust: stamped hub's User-Agent";
  const steps = fullSuite(has([...tree, file]));
  assert.equal(steps.at(-1).name, name, "after every step that wants pill-hub unstamped");
  assert.equal(steps.at(-1).cwd, "pill");
  assert.equal(slugOf(name), "rust-stamped-hub-s-user-agent", "built-in: plain slug");
  assert.ok(!fullSuite(has(tree)).some((s) => s.name === name), "a commit from before the test has no such step");
  assert.deepEqual(fullSuite(has([...tree, file]), { suite: ["rust-node"] }), [], "--suite picks");
  const [, version, asked] = / && PILL_BUILD_VERSION=(\S+) cargo nextest run --locked --no-tests=fail -p pill-hub --test fleet -E 'test\(=(\S+)\)'$/.exec(steps.at(-1).cmd);
  const root = fileURLToPath(new URL("../../..", import.meta.url));
  const ci = readFileSync(join(root, ".github/workflows/ci.yml"), "utf8");
  assert.ok(ci.includes(`PILL_BUILD_VERSION: "${version}"`) && ci.includes(`TEST: ${asked}\n`), "the version and test ci.yml's hub-stamped names");
  assert.ok(readFileSync(join(root, file), "utf8").includes(`async fn ${asked.replace("outbound_user_agent::", "")}()`), "a test there is");
});

test("rust-pill: pill-hub runs apart, in boat-hub-tests.sh's pruned batches; a tree without the script runs the workspace whole", (t) => {
  const has = (paths) => ({ exists: (p) => paths.includes(p) });
  const base = ["pill/Cargo.toml", "pill/.config/nextest.toml"];
  const workspace = "rust: pill workspace nextest";
  const hub = "rust: pill-hub nextest";
  const steps = fullSuite(has([...base, "pill/scripts/boat-hub-tests.sh"]));
  assert.deepEqual(steps.map((s) => s.name), [workspace, hub, "rust: pill workspace doc tests"]);
  assert.ok(steps.every((s) => s.suite === "rust-pill" && s.cwd === "pill" && !s.needs), "one suite, each judged on its own");
  assert.match(steps[0].cmd, / && cargo nextest run --locked --profile boat --no-fail-fast --workspace --exclude pill-hub$/);
  const siblings = "cargo build --locked --profile test -p pill-gateway -p pill-watchdog";
  const examples = "cargo build --locked --profile test -p pill-hub --examples";
  assert.match(steps[1].cmd, /^bash scripts\/boat-rust-tools\.sh .* && sh scripts\/boat-hub-tests\.sh$/);
  assert.ok(steps[1].cmd.endsWith(` && ${siblings} && ${examples} && sh scripts/boat-hub-tests.sh`), "the programs its tests run, and its examples, built first");
  assert.deepEqual(stepsFor(steps, hub).map((s) => s.name), [hub], "a bisect probe runs it alone");
  assert.equal(slugOf(hub), "rust-pill-hub-nextest", "built-in: plain slug");
  assert.deepEqual(fullSuite(has([...base, "pill/scripts/boat-hub-tests.sh"]), { suite: ["rust-node"] }), [], "--suite picks");

  const whole = fullSuite(has(base));
  assert.deepEqual(whole.map((s) => s.name), [workspace, "rust: pill workspace doc tests"]);
  assert.match(whole[0].cmd, / && cargo nextest run --locked --profile boat --no-fail-fast$/, "no script: pill-hub is not left out");

  // The hub step as sh runs it, its Rust setup, cargo and runner faked: the runner gets no preset debug info and the setup's own
  // reaches it, the workspace's JUnit is kept beside the batches', and the step's exit is the runner's.
  const dir = mkdtempSync(join(tmpdir(), "green-main-hub-step-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  mkdirSync(join(dir, "scripts"));
  writeFileSync(join(dir, "scripts/boat-rust-tools.sh"), "");
  writeFileSync(join(dir, "scripts/boat-rust-env.sh"), 'if [ -z "${CARGO_PROFILE_TEST_DEBUG:-}" ]; then export CARGO_PROFILE_TEST_DEBUG=0; fi\n');
  writeFileSync(join(dir, "scripts/boat-hub-tests.sh"), 'echo "debug=$CARGO_PROFILE_TEST_DEBUG"\nexit "$FAKE_EXIT"\n');
  mkdirSync(join(dir, ".local/bin"), { recursive: true });
  writeFileSync(join(dir, ".local/bin/cargo"), '#!/bin/sh\necho "cargo $*" >> "$HOME/cargo.log"\n[ "$*" != "$FAKE_BROKEN" ] || { echo "error: could not compile" >&2; exit 101; }\n');
  chmodSync(join(dir, ".local/bin/cargo"), 0o755);
  const { CARGO_PROFILE_TEST_DEBUG: _debug, ...clean } = process.env;
  const step = (extra) => spawnSync("sh", ["-c", steps[1].cmd], { cwd: dir, env: { ...suiteEnv(clean), HOME: dir, ...extra }, encoding: "utf8" });
  for (const target of ["target", "elsewhere"]) {
    const env = target === "target" ? {} : { CARGO_TARGET_DIR: join(dir, target) };
    delete clean.CARGO_TARGET_DIR;
    const reports = join(dir, target, "nextest/boat");
    const none = step({ ...env, FAKE_EXIT: "0" });
    assert.equal(none.status, 0, `no JUnit yet: ${none.stderr}`);
    mkdirSync(reports, { recursive: true });
    writeFileSync(join(reports, "junit.xml"), "<workspace/>");
    const red = step({ ...env, FAKE_EXIT: "1" });
    assert.equal(red.status, 1, "a failing batch is a red step");
    assert.equal(red.stdout, "debug=0\n");
    assert.deepEqual(readdirSync(reports), ["junit-workspace.xml"]);
    assert.equal(readFileSync(join(reports, "junit-workspace.xml"), "utf8"), "<workspace/>");
  }
  assert.deepEqual(readFileSync(join(dir, "cargo.log"), "utf8").trim().split("\n").slice(-2), [siblings, examples]);
  for (const broken of [siblings, examples]) {
    const red = step({ FAKE_EXIT: "0", FAKE_BROKEN: broken.slice("cargo ".length) });
    assert.notEqual(red.status, 0, `red: ${broken}`);
    assert.equal(red.stdout, "", "no batch ran");
  }
});

test("rust-pill: a gateway broken in a merge is that merge's, though each probe finds the red head's build in the worktree", (t) => {
  // cargo, for the watcher: whatever builds pill-gateway puts this commit's beside the hub's program.
  const home = mkdtempSync(join(tmpdir(), "green-main-home-"));
  t.after(() => rmSync(home, { recursive: true, force: true }));
  mkdirSync(join(home, ".local/bin"), { recursive: true });
  writeFileSync(join(home, ".local/bin/cargo"), '#!/bin/sh\ncase "$*" in *"-p pill-gateway"* | *--workspace*) mkdir -p target/debug && cp gateway.txt target/debug/pill-gateway ;; esac\n');
  chmodSync(join(home, ".local/bin/cargo"), 0o755);
  const { fx, board, git, tick } = setup(t);
  const lastGreen = fx.land({
    ".gitignore": "target\n",
    "pill/Cargo.toml": "",
    "pill/gateway.txt": "good\n",
    "pill/scripts/boat-rust-tools.sh": "",
    "pill/scripts/boat-rust-env.sh": "",
    "pill/scripts/boat-hub-tests.sh": 'grep -q good target/debug/pill-gateway || { echo "the gateway beside the hub is broken"; exit 1; }\n',
  });
  const logDir = mkdtempSync(join(fx.root, "suite-"));
  const worktree = makeWorktree(git, logDir);
  t.after(() => worktree.dispose());
  const limits = {};
  const runStep = (step, { cwd, env, timeoutMs }) => {
    limits[step.name] = timeoutMs;
    return run("sh", ["-c", step.cmd], { cwd, env: { ...env, HOME: home }, replaceEnv: true });
  };
  const { stepTimeoutMs, breakStaleLockMin } = parseArgs(["--dry-run"], {});
  const verify = makeSuiteVerifier({ git, worktree, opts: { logDir, stepTimeoutMs }, fsOf: (dir) => ({ exists: (p) => existsSync(join(dir, p)) }), runStep });
  tick(verify, { lastGreen });
  assert.equal(board.labels(board.state).last_green, lastGreen);
  fx.merge("wip/fine", { "a.txt": "a\n" });
  const bad = fx.merge("wip/breaks-gateway", { "pill/gateway.txt": "bad\n" });
  fx.merge("wip/after", { "b.txt": "b\n" });
  tick(verify);
  const [incident, ...others] = board.posts("ops/deploys", "incident");
  assert.deepEqual(others, []);
  assert.equal(incident.labels.severity, "p0", "a regression, not base-red");
  assert.equal(incident.labels.step, "rust: pill-hub nextest");
  assert.ok(bad.sha.startsWith(incident.labels.culprit), `${incident.labels.culprit} is the merge that broke the gateway`);
  assert.match(incident.body, /the gateway beside the hub is broken/);

  // The hub step gets a longer limit than the workspace's, and one the watcher's lock outlives: it is refreshed only around a step.
  assert.equal(limits["rust: pill workspace nextest"], stepTimeoutMs);
  assert.equal(limits["rust: pill-hub nextest"], stepTimeoutMs * 1.5);
  assert.ok(limits["rust: pill-hub nextest"] < breakStaleLockMin * 60_000);
});

test("CI parity: the hub's tests with the real pill-node run by the script CI runs", () => {
  const script = "pill/scripts/ci/real-node-tests.sh";
  const has = (paths) => ({ exists: (p) => paths.includes(p) });
  const steps = fullSuite(has(["pill/Cargo.toml", "pill/crates/hub/tests/gateway.rs", script]));
  assert.deepEqual(steps.map((s) => s.name), ["rust: pill workspace nextest", "rust: pill workspace doc tests", "rust: hub gateway end-to-end", "rust: hub with the real pill-node"]);
  const step = steps[3];
  assert.equal(step.cwd, "pill");
  assert.equal(step.needs, undefined, "another step's red does not hide it");
  assert.match(step.cmd, /boat-rust-env\.sh .*&& bash scripts\/ci\/real-node-tests\.sh$/);
  assert.equal(slugOf(step.name), "rust-hub-with-the-real-pill-node", "built-in: plain slug");
  assert.deepEqual(fullSuite(has(["pill/Cargo.toml"])).map((s) => s.name), ["rust: pill workspace nextest", "rust: pill workspace doc tests"], "a commit from before the script: nothing to run");
  const root = resolve(dirname(SCRIPT), "../..");
  assert.ok(existsSync(join(root, script)));
  assert.ok(readFileSync(join(root, ".github/workflows/ci.yml"), "utf8").includes("        run: bash scripts/ci/real-node-tests.sh\n"));
});

test("windows-msvc: CI's Windows ratchet is in the default suite; a red one is bisected alone and files its incident", (t) => {
  const script = "pill/scripts/ci/check-windows-msvc.sh";
  const name = "rust: Windows check and clippy (MSVC)";
  const has = (paths) => ({ exists: (p) => paths.includes(p) });
  const steps = fullSuite(has(["pill/crates/node/Cargo.toml", script, "pill/e2e/scripts/offbox-verify.sh"]));
  assert.deepEqual(steps.map((s) => s.suite), ["rust-node", "rust-node", "windows-msvc", "e2e", "e2e", "e2e"], "on by default, before the e2e build");
  const step = steps[2];
  assert.equal(step.name, name);
  assert.equal(step.cwd, ".");
  assert.equal(step.needs, undefined, "a bisect probe runs it alone");
  assert.equal(slugOf(name), "rust-windows-check-and-clippy-msvc", "built-in: plain slug");
  assert.deepEqual(fullSuite(has([script, "pill/Cargo.toml"]), { suite: ["windows-msvc"] }), [step], "--suite picks");
  assert.deepEqual(parseArgs(["--dry-run", "--suite", "windows-msvc"], {}).suite, ["windows-msvc"]);
  assert.deepEqual(fullSuite(has(["pill/Cargo.toml"]), { suite: ["windows-msvc"] }), [], "a commit from before the script: nothing to run");

  // The command and the debug settings are windows-msvc.yml's own.
  const root = resolve(dirname(SCRIPT), "../..");
  const workflow = readFileSync(join(root, ".github/workflows/windows-msvc.yml"), "utf8");
  const [, debug, command] = /^((?:[A-Z_]+=\S+ )*)(bash .+)$/.exec(step.cmd);
  assert.ok(workflow.includes(`run: ${command}\n`), command);
  assert.equal(command, `bash ${script} --clippy`);
  assert.ok(existsSync(join(root, script)));
  for (const pair of debug.trim().split(" ")) assert.ok(workflow.includes(`  ${pair.replace("=", ': "')}"\n`), pair);

  // A tick over the real step, with a stand-in script: green, then three merges of which the second breaks Windows.
  const { fx, board, git, tick } = setup(t);
  const lastGreen = fx.land({ [script]: '[ "$1" = --clippy ] && [ ! -e windows-broken ] || { echo "not green for x86_64-pc-windows-msvc"; exit 1; }\n' });
  const logDir = mkdtempSync(join(fx.root, "suite-"));
  const worktree = makeWorktree(git, logDir);
  t.after(() => worktree.dispose());
  const verify = makeSuiteVerifier({ git, worktree, opts: { logDir, stepTimeoutMs: 60_000 }, fsOf: (dir) => ({ exists: (p) => existsSync(join(dir, p)) }) });
  tick(verify, { lastGreen });
  assert.equal(board.labels(board.state).last_green, lastGreen);
  fx.merge("wip/fine", { "a.txt": "a\n" });
  const bad = fx.merge("wip/breaks-windows", { "windows-broken": "x\n" });
  fx.merge("wip/after", { "b.txt": "b\n" });
  tick(verify);
  const [incident, ...others] = board.posts("ops/deploys", "incident");
  assert.deepEqual(others, []);
  assert.equal(incident.labels.severity, "p0");
  assert.ok(bad.sha.startsWith(incident.labels.culprit), `${incident.labels.culprit} is the merge that broke Windows`);
  assert.match(incident.body, /not green for x86_64-pc-windows-msvc/);
  assert.equal(board.labels(board.state).last_green, lastGreen, "held at the last green commit");
  assert.ok(board.labels(board.state)["inc.rust-windows-check-and-clippy-msvc"]);
});

// Run `n` starts at minute 10n and takes 5; as GitHub's API gives them (seconds, UTC).
const hostedAt = (minute) => new Date(Date.UTC(2026, 11, 31, 0, minute)).toISOString().replace(".000Z", "Z");
const hostedRun = (n, conclusion, over = {}) => ({ id: n, status: "completed", conclusion, run_attempt: 1, created_at: hostedAt(10 * n), run_started_at: hostedAt(10 * n), updated_at: hostedAt(10 * n + 5), head_sha: String(n).padStart(40, "0"), html_url: `https://github.com/o/r/actions/runs/${n}`, ...over });
/** Cancelled as run `n + 1` took its place: it ends just after that one starts. */
const hostedReplaced = (n, over = {}) => hostedRun(n, "cancelled", { updated_at: hostedAt(10 * n + 11), ...over });
/** Not finished: a first attempt, or (`attempt` 2) one run again long after. */
const hostedRunning = (n, attempt = 1) => hostedRun(n, null, { status: "in_progress", run_attempt: attempt, ...(attempt > 1 ? { run_started_at: hostedAt(10 * n + 300), updated_at: hostedAt(10 * n + 301) } : {}) });

test("hosted: the newest run that passed or failed counts; the first red one since a pass; one replaced by another or skipped says nothing", () => {
  const of = (...conclusions) => hostedVerdict(conclusions.map((c, i) => (c === "replaced" ? hostedReplaced(100 - i) : hostedRun(100 - i, c))));
  const ids = (v) => [v.red, v.run.id, v.first?.id ?? null, v.green?.id ?? null];
  assert.deepEqual(ids(of("success", "failure")), [false, 100, null, 100]);
  assert.deepEqual(ids(of("failure", "success")), [true, 100, 100, 99]);
  assert.deepEqual(ids(of("failure", "timed_out", "replaced", "startup_failure", "success", "failure")), [true, 100, 97, 96]);
  assert.deepEqual(ids(of(null, "replaced", "success", "failure")), [false, 98, null, 98], "a push that took a run's place does not make it red");
  assert.deepEqual(ids(of(null, "replaced", "failure", "success")), [true, 98, 98, 97], "nor hides a red one");
  assert.deepEqual(ids(of("failure", "failure")), [true, 100, 99, null], "none that passed among them");
  assert.equal(of("skipped", "replaced"), null);
  assert.equal(of(), null);
});

test("hosted: a run being run again leaves no verdict unless a newer one passed or failed; a first attempt not finished is passed over", () => {
  const ids = (runs) => ((v) => v && [v.red, v.run.id])(hostedVerdict(runs));
  const [pass, fail] = [hostedRun(10, "success"), hostedRun(10, "failure")];
  assert.deepEqual(ids([hostedRunning(12, 2), pass]), [null, 12], "a red run run again: the older pass is not the newest answer");
  assert.deepEqual(ids([hostedRunning(12, 2), fail]), [null, 12], "a green one run again: nor is the older failure");
  assert.deepEqual(ids([{ ...hostedRunning(12, 2), status: "queued" }, pass]), [null, 12]);
  assert.deepEqual(ids([hostedRunning(13), hostedRunning(12, 2), pass]), [null, 12], "with a newer push's run on its way too");
  assert.deepEqual(ids([hostedRunning(12, 2)]), [null, 12]);
  assert.deepEqual(ids([hostedRun(13, "failure"), hostedRunning(12, 2), pass]), [true, 13], "a newer answer stands");
  assert.deepEqual(ids([hostedRun(13, "success"), hostedRunning(12, 2), fail]), [false, 13]);
  assert.deepEqual(ids([hostedRunning(13), pass]), [false, 10]);
  assert.deepEqual(ids([hostedRunning(13), fail]), [true, 10]);
  assert.equal(ids([hostedRunning(13)]), null);

  // Run 12's second attempt, cancelled by push 13: its first answer is gone all the same.
  const again = hostedRun(12, "cancelled", { run_attempt: 2, run_started_at: hostedAt(128), updated_at: hostedAt(131) });
  assert.deepEqual(ids([hostedRunning(13), again, pass]), [null, 12]);
  assert.deepEqual(ids([hostedRun(13, "success"), again, pass]), [false, 13]);
  // Run again to its end, it counts as any other.
  assert.deepEqual(ids([hostedRun(12, "success", { run_attempt: 2 }), fail]), [false, 12]);
  assert.deepEqual(ids([hostedRun(12, "failure", { run_attempt: 2 }), pass]), [true, 12]);
});

test("hosted: a run cancelled for no other one is red (a job out of time); one another run replaced is not", () => {
  const ids = (runs) => ((v) => [v.red, v.run.id, v.first?.id ?? null, v.green?.id ?? null])(hostedVerdict(runs));
  const pass = hostedRun(10, "success");
  const late = hostedRun(12, "cancelled");
  assert.deepEqual(ids([late, pass]), [true, 12, 12, 10]);
  assert.deepEqual(ids([hostedRunning(13), late, pass]), [true, 12, 12, 10], "a push after it ended did not replace it");
  assert.deepEqual(ids([hostedRun(13, "failure"), late, pass]), [true, 13, 12, 10]);
  assert.deepEqual(ids([hostedRunning(13), hostedReplaced(12), pass]), [false, 10, null, 10]);
  assert.deepEqual(ids([hostedRunning(13, 2), hostedRun(14, "success"), hostedReplaced(12), pass].sort((a, b) => b.id - a.id)), [false, 14, null, 14]);
  // An older run run again replaces the newest one just the same.
  const older = hostedRun(11, "success", { run_attempt: 2, run_started_at: hostedAt(123), updated_at: hostedAt(128) });
  assert.deepEqual(ids([late, older]), [false, 11, null, 11]);
});

test("hosted: a GitHub remote's repository; refusals asked again, then an error, never a verdict", () => {
  for (const url of ["https://github.com/pill-tech/pill.git", "https://github.com/pill-tech/pill", "https://x-access-token:t@github.com/pill-tech/pill.git\n", "git@github.com:pill-tech/pill.git", "ssh://git@github.com/pill-tech/pill.git"]) assert.equal(githubRepo(url), "pill-tech/pill", url);
  for (const url of ["", "/tmp/origin.git", "https://example.com/pill-tech/pill.git", "https://github.com.evil.test/a/b", "https://evil.test/github.com/a/b"]) assert.equal(githubRepo(url), null, url);

  const answers = [{ error: "curl: (22) The requested URL returned error: 403" }, { json: { message: "rate limit" } }, { json: { workflow_runs: [hostedRun(1, "success")] } }];
  const urls = [];
  let slept = 0;
  const ask = (tries) => makeHostedRuns({ repo: "o/r", main: "main", tries, sleep: () => slept++, fetchJson: (url) => (urls.push(url), answers[urls.length - 1]) })("windows-smoke.yml");
  assert.deepEqual(ask(4), { runs: [hostedRun(1, "success")] });
  assert.equal(urls.length, 3);
  assert.equal(slept, 2, "a pause between tries alone");
  assert.equal(urls[0], "https://api.github.com/repos/o/r/actions/workflows/windows-smoke.yml/runs?branch=main&event=push&per_page=20");
  urls.length = 0;
  assert.deepEqual(ask(1), { error: "curl: (22) The requested URL returned error: 403" });
});

test("hosted: --hosted-repo is watched on its own main when the remote is a local clone pinned to one commit", (t) => {
  const pinned = { remote: "pinned", main: "pinned-main" };
  assert.equal(hostedTarget(pinned, "/tmp/pinned.git"), null);
  assert.deepEqual(hostedTarget({ ...pinned, hostedRepo: "pill-tech/pill" }, "/tmp/pinned.git"), { repo: "pill-tech/pill", main: "main" });
  assert.deepEqual(hostedTarget({ remote: "origin", main: "trunk" }, "https://github.com/o/r.git"), { repo: "o/r", main: "trunk" }, "the remote's own, as ever");
  assert.deepEqual(hostedTarget({ remote: "origin", main: "main", hostedRepo: "a/b" }, "https://github.com/o/r.git"), { repo: "a/b", main: "main" }, "asked for by name");

  const { fx, board, git, state } = setup(t);
  sh(fx.origin, "branch", "pinned-main", "main");
  sh(fx.runner, "remote", "add", "pinned", fx.origin);
  const o = opts(fx, { ...pinned, hostedRepo: "pill-tech/pill" });
  const urls = [];
  const hostedRuns = makeHostedRuns({ ...hostedTarget(o, fx.origin), fetchJson: (url) => (urls.push(url), { json: { workflow_runs: [hostedRun(2, "failure"), hostedRun(1, "success")] } }) });
  const s = runTick(o, { git, board, state, verify: mockVerifier(fx), hostedRuns, log: () => {}, sleep: () => {} });
  assert.equal(s.status, "seeded");
  assert.deepEqual(urls, HOSTED_WORKFLOWS.map((f) => `https://api.github.com/repos/pill-tech/pill/actions/workflows/${f}/runs?branch=main&event=push&per_page=20`));
  const filed = board.posts("ops/deploys", "incident");
  assert.equal(filed.length, HOSTED_WORKFLOWS.length);
  for (const i of filed) assert.match(i.body, /is red on main at /, "the branch GitHub ran, not the pinned one");
});

test("hosted: a git remote get-url that gives no answer (not started, or exit 128) leaves that tick without them, and the next one asks again; an answer is kept", (t) => {
  const { fx, board, git, state } = setup(t);
  sh(fx.runner, "remote", "set-url", "origin", "https://github.com/o/r.git");
  sh(fx.runner, "config", `url.${fx.origin}.insteadOf`, "https://github.com/o/r.git");
  // Not started (a folder that is not there), then started in one that is no repository: a real exit 128 and no error.
  let down = join(fx.root, "gone");
  let asked = 0;
  // What `insteadOf` rewrites is the fixture's: the address as configured is what a runner's get-url says.
  const flaky = Object.assign((args, o) => git(args, o), git, {
    try: (args, o = {}) => {
      if (args[0] !== "remote") return git.try(args, o);
      asked++;
      return down ? git.try(args, { ...o, cwd: down, env: { ...o.env, GIT_CEILING_DIRECTORIES: fx.root } }) : git.try(["config", "--get", "remote.origin.url"], o);
    },
  });
  const lines = [];
  const made = [];
  const make = (o) => (made.push([o.repo, o.main]), () => ({ runs: [hostedRun(2, "failure"), hostedRun(1, "success")] }));
  const o = opts(fx);
  const hostedRuns = hostedRunsFor(o, { git: flaky, log: (l) => lines.push(l), make });
  const tick = () => runTick(o, { git, board, state, verify: mockVerifier(fx), hostedRuns: hostedRuns(), log: () => {}, sleep: () => {} });
  assert.equal(tick().hosted, undefined);
  assert.deepEqual([asked, made, lines.length], [1, [], 1]);
  assert.match(lines[0], /asked again at the next: git remote get-url origin failed: .*ENOENT/);
  down = join(fx.root, "no-repo");
  mkdirSync(down);
  assert.equal(tick().hosted, undefined);
  assert.deepEqual([asked, made, lines.length], [2, [], 2]);
  assert.match(lines[1], /asked again at the next: git remote get-url origin failed: fatal: not a git repository/);
  assert.equal(board.posts("ops/deploys", "incident").length, 0);
  down = null;
  assert.ok(tick().hosted);
  assert.equal(board.posts("ops/deploys", "incident").length, HOSTED_WORKFLOWS.length);
  tick();
  assert.deepEqual([asked, made, lines.length], [3, [["o/r", "main"]], 2], "settled once git answered");

  // A remote that is not on GitHub is an answer, said once; --hosted-repo needs none.
  const local = hostedRunsFor(o, { git, log: (l) => lines.push(l), make });
  assert.deepEqual([local(), local(), lines.length], [null, null, 3]);
  assert.match(lines[2], /origin is not on GitHub/);
  // So is no such remote (exit 2), asked once.
  let times = 0;
  const counted = Object.assign((args, o) => git(args, o), git, { try: (args, o) => (times++, git.try(args, o)) });
  const none = hostedRunsFor({ ...o, remote: "nope" }, { git: counted, log: (l) => lines.push(l), make });
  assert.equal(git.try(["remote", "get-url", "nope"]).code, 2);
  assert.deepEqual([none(), none(), times, lines.length], [null, null, 1, 4]);
  assert.match(lines[3], /nope is not on GitHub/);
  down = join(fx.root, "gone");
  assert.ok(hostedRunsFor({ ...o, hostedRepo: "a/b" }, { git: flaky, make })());
  assert.deepEqual([asked, made.at(-1)], [3, ["a/b", "main"]]);
});

test("hosted: a red run on main files one P1, blames and reverts nobody, follows each later red run and is resolved by one that passes, at an idle head too", (t) => {
  const { fx, board, git, state } = setup(t);
  const verify = mockVerifier(fx);
  const [smoke, gateway] = HOSTED_WORKFLOWS;
  const label = "inc.github-windows-smoke-yml";
  let answers;
  const tick = (runs, o = {}) => {
    answers = { [smoke]: { runs }, [gateway]: { runs: [hostedRun(1, "success")] } };
    return runTick(opts(fx, { revert: "main", ...o }), { git, board, state, verify, hostedRuns: (file) => answers[file], log: () => {}, sleep: () => {} });
  };
  const filed = () => board.posts("ops/deploys", "incident");
  const green = [hostedRun(10, "success")];
  assert.equal(tick(green).status, "seeded");
  assert.deepEqual(filed(), []);
  const ran = verify.calls.length;

  // The head is idle by the time its Windows run ends: seen all the same.
  const red = [hostedRun(12, "failure"), hostedRun(11, "failure"), ...green];
  const s = tick(red);
  assert.equal(s.status, "idle");
  assert.equal(s.last_green, fx.originMain(), "main's own suite is green: last_green is not held back");
  const [incident, ...others] = filed();
  assert.deepEqual(others, []);
  assert.deepEqual(s.hosted, [{ workflow: smoke, red: true, run: red[0].html_url, incident: incident.seq }, { workflow: gateway, red: false, run: hostedRun(1).html_url, incident: null }]);
  assert.equal(incident.labels.severity, "p1");
  assert.equal(incident.labels.culprit, "unknown");
  assert.equal(incident.labels.step, `github: ${smoke}`);
  assert.equal(incident.labels.red_head, red[0].head_sha);
  assert.equal(incident.labels.last_green, green[0].head_sha);
  for (const run of red.slice(0, 2)) assert.ok(incident.body.includes(run.html_url), "the newest red run and the first");
  assert.equal(board.labels(board.state)[label], `${incident.seq}|hosted|${red[0].head_sha}|`);
  for (const k of ["incident", "red_step", "culprit"]) assert.equal(board.labels(board.state)[k], undefined, `${k} mirrors the suite's own incidents alone`);

  // The same run again says nothing more; a later red one once.
  tick(red);
  assert.deepEqual(board.msgs.get(incident.seq).replies, []);
  const later = [hostedRun(13, "timed_out"), ...red];
  tick(later);
  tick(later);
  assert.equal(board.msgs.get(incident.seq).replies.length, 1);
  assert.match(board.msgs.get(incident.seq).replies[0], /still red.*runs\/13/);

  // The suite passing on a new head does not resolve it, nor does an answer GitHub refused or a cancelled run.
  fx.merge("wip/fine", { "a.txt": "a\n" });
  assert.equal(tick(later).status, "green");
  assert.equal(tick([hostedRunning(15), hostedReplaced(14)]).status, "idle");
  answers[smoke] = { error: "403" };
  const refused = runTick(opts(fx), { git, board, state, verify, hostedRuns: (file) => answers[file], log: () => {}, sleep: () => {} });
  assert.match(refused.notes.join("\n"), /windows-smoke\.yml: its runs on main could not be read \(403\)/);
  assert.equal(incident.labels.status, "open");
  assert.ok(board.labels(board.state)[label]);

  const fixed = [hostedRun(15, "success"), ...later];
  tick(fixed);
  assert.equal(incident.labels.status, "resolved");
  assert.equal(incident.labels.green, fixed[0].head_sha);
  assert.equal(board.labels(board.state)[label], undefined);
  assert.equal(filed().length, 1);
  assert.equal(verify.calls.length, ran + 1, "nothing run here for it but the new head's own suite");
  assert.equal(board.labels(LOCKS["main-push"]).lock, "free");
});

test("hosted: running a red run again keeps its one incident until it ends; running a green one again files none", (t) => {
  const { fx, board, git, state } = setup(t);
  const verify = mockVerifier(fx);
  const [smoke] = HOSTED_WORKFLOWS;
  // GitHub's side: it filters by the address asked, as the API does.
  let runs;
  const fetchJson = (url) => {
    const q = new URL(url).searchParams;
    return { json: { workflow_runs: url.includes(`/${smoke}/`) ? runs.filter((r) => !q.get("status") || r.status === q.get("status")) : [hostedRun(1, "success")] } };
  };
  const hostedRuns = makeHostedRuns({ repo: "o/r", main: "main", fetchJson });
  const tick = (...now) => {
    runs = now;
    return runTick(opts(fx), { git, board, state, verify, hostedRuns, log: () => {}, sleep: () => {} });
  };
  const filed = () => board.posts("ops/deploys", "incident");
  const green = hostedRun(10, "success");
  const note = /windows-smoke\.yml: https:\S+\/runs\/12 was run again and has not passed or failed yet/;

  tick(hostedRun(12, "failure"), green);
  const [incident] = filed();
  assert.match(tick(hostedRunning(12, 2), green).notes.join("\n"), note);
  assert.equal(incident.labels.status, "open");
  tick(hostedRun(12, "failure", { run_attempt: 2 }), green);
  assert.equal(filed().length, 1);
  assert.deepEqual(board.msgs.get(incident.seq).replies, []);
  tick(hostedRunning(12, 3), green);
  tick(hostedRun(12, "success", { run_attempt: 3 }), green);
  assert.equal(incident.labels.status, "resolved");

  // The reverse: green, run again with an older red one behind it.
  const red = hostedRun(11, "failure");
  assert.match(tick(hostedRunning(12, 4), red).notes.join("\n"), note);
  assert.equal(filed().length, 1);

  // A job out of time: told, and not resolved by the next push's run starting.
  tick(hostedRun(14, "cancelled"), green);
  assert.equal(filed().length, 2);
  const late = filed().find((p) => p !== incident);
  assert.match(late.body, /runs\/14\)\. The newest run was cancelled with no later push to take its place: a job ran out of time/);
  tick(hostedRunning(15), hostedRun(14, "cancelled"), green);
  assert.equal(late.labels.status, "open");
  assert.deepEqual(board.msgs.get(late.seq).replies, []);
  tick(hostedRun(15, "cancelled"), hostedRun(14, "cancelled"), green);
  assert.match(board.msgs.get(late.seq).replies[0], /still red.*runs\/15\)\. The newest run was cancelled/);
  tick(hostedRun(16, "success"), hostedRun(15, "cancelled"), green);
  assert.equal(late.labels.status, "resolved");
  assert.equal(filed().length, 2);
});

test("hosted: a refused incident post is a failed tick, filed again at the next; a dry run posts nothing; without hostedRuns nothing is asked", (t) => {
  const { fx, board, git, state } = setup(t);
  const verify = mockVerifier(fx);
  const hostedRuns = () => ({ runs: [hostedRun(2, "failure"), hostedRun(1, "success")] });
  const tick = (over = {}) => runTick(opts(fx), { git, board, state, verify, hostedRuns, log: () => {}, sleep: () => {}, ...over });
  assert.equal(tick({ hostedRuns: null }).hosted, undefined);
  const post = board.post.bind(board);
  board.post = () => ({ ok: false, error: "down" });
  assert.equal(tick().boardWriteFailed, true);
  assert.ok(!board.labels(board.state)["inc.github-windows-smoke-yml"]);
  board.post = post;
  const dry = new DryBoard();
  const said = runTick(opts(fx), { git, board: dry, state: new MemoryState(state.read()), verify, hostedRuns, log: () => {}, sleep: () => {} });
  assert.equal(said.boardWriteFailed, false);
  assert.equal(said.incidentPosts.length, HOSTED_WORKFLOWS.length);
  assert.deepEqual(board.posts("ops/deploys", "incident"), []);
  assert.equal(tick().boardWriteFailed, false);
  assert.equal(board.posts("ops/deploys", "incident").length, HOSTED_WORKFLOWS.length, "one each");
});

test("hosted: each workflow watched is there, runs on main's pushes and on GitHub's Windows; its label is plain", () => {
  const root = resolve(dirname(SCRIPT), "../..");
  for (const file of HOSTED_WORKFLOWS) {
    const text = readFileSync(join(root, ".github/workflows", file), "utf8");
    assert.match(text, /^  push:\n    branches: \[main\]$/m, file);
    assert.match(text, /^    runs-on: windows-/m, file);
    assert.equal(slugOf(`github: ${file}`), `github-${file.replace(".", "-")}`);
  }
});

test("scripts: every pill/scripts node test runs first by default, as the merge train's step; a red one is bisected alone and files its incident; none found is red", (t) => {
  const train = "pill/scripts/pill-merge-train.mjs";
  const name = "pill/scripts: node tests";
  const has = (paths) => ({ exists: (p) => paths.includes(p) });
  const steps = fullSuite(has([train, "pill/Cargo.toml", "pill/crates/node/Cargo.toml", "pill/scripts/ci/check-windows-msvc.sh", "pill/e2e/scripts/offbox-verify.sh"]));
  assert.deepEqual(steps.map((s) => s.suite), ["scripts", "rust-pill", "rust-pill", "rust-node", "rust-node", "windows-msvc", "e2e", "e2e", "e2e"], "on by default, before every build");
  const step = steps[0];
  assert.equal(step.name, name);
  assert.equal(step.cwd, ".");
  assert.equal(step.needs, undefined, "a bisect probe runs it alone");
  assert.equal(slugOf(name), "pill-scripts-node-tests", "built-in: plain slug");
  assert.deepEqual(fullSuite(has([train, "pill/Cargo.toml"]), { suite: ["scripts"] }), [step], "--suite picks");
  assert.deepEqual(fullSuite(has([train]), { suite: ["rust-pill"] }), []);
  assert.deepEqual(parseArgs(["--dry-run", "--suite", "scripts"], {}).suite, ["scripts"]);
  assert.deepEqual(fullSuite(has(["pill/Cargo.toml"]), { suite: ["scripts"] }), [], "a commit from before the merge train: nothing to run");

  // Over this checkout, the files it runs are the ones the merge train's own step names.
  const root = resolve(dirname(SCRIPT), "../..");
  const planned = planVerification([train], treeFs(root), { lane: "A" }).find((s) => s.name === name);
  const listed = run("sh", ["-c", step.cmd.replace(/node --test "\$@"$/, 'echo node --test "$@"')], { cwd: root });
  assert.equal(listed.stdout.trim(), planned.cmd);
  assert.ok(listed.stdout.includes("pill/scripts/tests/green-main-watch.test.mjs"), listed.stdout);

  // A tick over the real step: green, then three merges of which the second adds what a drift guard refuses.
  const { fx, board, git, tick } = setup(t);
  const guard = 'import { existsSync } from "node:fs";\nimport { test } from "node:test";\ntest("drift guard", () => { if (existsSync("undeclared")) throw new Error("undeclared is not in the table"); });\n';
  const lastGreen = fx.land({ [train]: "", "pill/scripts/tests/fine.test.mjs": 'import { test } from "node:test";\ntest("fine", () => {});\n', "pill/scripts/tests/guard.test.mjs": guard });
  const logDir = mkdtempSync(join(fx.root, "suite-"));
  const worktree = makeWorktree(git, logDir);
  t.after(() => worktree.dispose());
  // Under this file's own `node --test`, a nested one that inherits NODE_TEST_CONTEXT runs nothing and passes.
  const runStep = (s, { cwd, env: { NODE_TEST_CONTEXT: _, ...env } }) => run("sh", ["-c", s.cmd], { cwd, env, replaceEnv: true });
  const verify = makeSuiteVerifier({ git, worktree, opts: { logDir, stepTimeoutMs: 60_000 }, fsOf: (dir) => ({ exists: (p) => existsSync(join(dir, p)) }), runStep });
  tick(verify, { lastGreen });
  assert.equal(board.labels(board.state).last_green, lastGreen);
  fx.merge("wip/fine", { "a.txt": "a\n" });
  const bad = fx.merge("wip/undeclared", { undeclared: "x\n" });
  fx.merge("wip/after", { "b.txt": "b\n" });
  tick(verify);
  const [incident, ...others] = board.posts("ops/deploys", "incident");
  assert.deepEqual(others, []);
  assert.equal(incident.labels.severity, "p0");
  assert.ok(bad.sha.startsWith(incident.labels.culprit), `${incident.labels.culprit} is the merge the guard refuses`);
  assert.match(incident.body, /undeclared is not in the table/);
  assert.equal(board.labels(board.state).last_green, lastGreen, "held at the last green commit");
  assert.ok(board.labels(board.state)["inc.pill-scripts-node-tests"]);

  // The tests moved away or renamed: red, not a quiet pass.
  const tip = fx.land({ "pill/scripts/tests/fine.test.mjs": null, "pill/scripts/tests/guard.test.mjs": null });
  git(["fetch", "--quiet", "origin", "main"]);
  const empty = verify({ tip });
  assert.deepEqual(empty.failures.map((f) => [f.step, f.code, f.infra]), [[name, 1, false]]);
  assert.match(empty.tail, /no pill\/scripts\/tests\/\*\.test\.mjs to run/);
});

test("scripts: ci.yml's merge-train-guards runs the drift guards by the names they have, so a rename is red here before it is red in CI", () => {
  const root = resolve(dirname(SCRIPT), "../..");
  const [, job] = /^  merge-train-guards:\n((?:(?: {4}.*)?\n)+)/m.exec(readFileSync(join(root, ".github/workflows/ci.yml"), "utf8"));
  const guards = [.../^ +guards=\((.+)\)$/m.exec(job)[1].matchAll(/"([^"]+)"/g)].map((m) => m[1]);
  const unnamed = ["#54668 #54823 drift guard", "#74862 drift guard"];
  assert.deepEqual(guards, [COMPILED_IN_GUARD.pattern, MOBILE_READS_GUARD.pattern, ...unnamed]);
  // The first two patterns are held to their tests' titles in pill-merge-train.test.mjs; the others have no constant there.
  assert.equal(COMPILED_IN_GUARD.test, MOBILE_READS_GUARD.test);
  assert.ok(job.includes(` ${COMPILED_IN_GUARD.test} | tee `), "in the file they are in");
  const source = readFileSync(join(root, COMPILED_IN_GUARD.test), "utf8");
  for (const title of unnamed) assert.equal(source.split(`\ntest("${title}: `).length - 1, 1, `one test titled ${title}`);
});

test("Minor #7: loop mode prunes verify logs past --log-keep or a week old; other files untouched", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "gmw-logs-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const now = Date.now();
  for (let i = 0; i < 6; i++) {
    const f = join(dir, `verify-${String(i).padStart(2, "0")}-abc.log`);
    writeFileSync(f, "x");
    const at = (now - (6 - i) * 60_000) / 1000;
    utimesSync(f, at, at);
  }
  const old = join(dir, "verify-99-old.log");
  writeFileSync(old, "x");
  utimesSync(old, (now - 8 * 24 * 3600_000) / 1000, (now - 8 * 24 * 3600_000) / 1000);
  writeFileSync(join(dir, "keep-me.txt"), "x");
  mkdirSync(join(dir, "wt-abc"));
  const removed = pruneLogs(dir, { keep: 4, now });
  assert.deepEqual(removed.sort(), ["verify-00-abc.log", "verify-01-abc.log", "verify-99-old.log"]);
  assert.deepEqual(readdirSync(dir).sort(), ["keep-me.txt", "verify-02-abc.log", "verify-03-abc.log", "verify-04-abc.log", "verify-05-abc.log", "wt-abc"]);
  assert.deepEqual(pruneLogs(join(dir, "missing")), []);
  assert.equal(parseArgs(["--dry-run", "--log-keep", "5"], {}).logKeep, 5);
  assert.throws(() => parseArgs(["--dry-run", "--log-keep", "0"], {}), /--log-keep is at least 1/);
});

test("Nit 4: loop-mode pruning that throws (EPERM/EBUSY) is a note, never the end of the watcher", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "gmw-logs-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const now = Date.now();
  for (let i = 0; i < 3; i++) {
    const f = join(dir, `verify-${i}.log`);
    writeFileSync(f, "x");
    utimesSync(f, (now - (3 - i) * 60_000) / 1000, (now - (3 - i) * 60_000) / 1000);
  }
  const lines = [];
  const eperm = () => {
    throw Object.assign(new Error("EPERM: operation not permitted"), { code: "EPERM" });
  };
  assert.throws(() => pruneLogs(dir, { keep: 1, now, rm: eperm }), /EPERM/, "pruneLogs itself still throws");
  assert.deepEqual(pruneLoopLogs(dir, { keep: 1, now, rm: eperm, log: (l) => lines.push(l) }), []);
  assert.match(lines.join("\n"), /note: pruning old logs in .* failed \(EPERM\); the watcher keeps going/);
  assert.equal(readdirSync(dir).length, 3, "nothing removed");
  lines.length = 0;
  assert.deepEqual(pruneLoopLogs(dir, { keep: 1, now, log: (l) => lines.push(l) }).sort(), ["verify-0.log", "verify-1.log"]);
  assert.match(lines[0], /pruned 2 old log files/);
});
