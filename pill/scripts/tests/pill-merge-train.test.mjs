// Offline tests of pill/scripts/pill-merge-train.mjs. Real git in throwaway
// repositories (a bare `origin`, a `dev` clone that makes branches, a
// `runner` clone the train works in) and an in-memory board that keeps the
// hub's compare-and-set rules for `board.label`. No network, no hub.
//
//   node --test pill/scripts/tests/pill-merge-train.test.mjs

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { chmodSync, cpSync, existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { createHash } from "node:crypto";
import { tmpdir } from "node:os";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

import { drawingsIn } from "../../../assets/brand/icon-system/tools/drawings.mjs";
import { importSpecifiers, lex } from "../../client/app/tools/list-unit-tests.mjs";
import * as train from "../pill-merge-train.mjs";
import {
  worktreeHolding,
  isAncestor,
  hasPath,
  askGit,
  advanceRef,
  AGENT_SKILL_PKG,
  CliBoard,
  DEFAULT_MAX_BATCH,
  LOCKHASH_FILE,
  LOCKS,
  GENERATED_PATHS,
  MOBILE_PKG,
  NATIVE_I18N,
  mobileTestReads,
  ICONS_PATH,
  PILL_DEPLOY_SURFACE,
  ENTITLEMENTS_SURFACE,
  ENTITLEMENTS_TEST,
  SIGN_MACOS_SURFACE,
  SIGN_MACOS_TEST,
  PILL_DEPLOY_TEST,
  OFFICE_WASM_SOURCES,
  OFFICE_WASM_SOURCES_TEST,
  touchesAgentSkill,
  touchesOfficeWasm,
  PDF_WASM_PREBUILT,
  PDF_WASM_SOURCES,
  PDF_WASM_SOURCES_TEST,
  touchesPdfWasm,
  SIGN_WINDOWS_SURFACE,
  SIGN_WINDOWS_TEST,
  WINDOWS_DESKTOP_SURFACE,
  WINDOWS_DESKTOP_TEST,
  WINDOWS_KEY_NAMES,
  OFFLINE_SHARDS_SURFACE,
  OFFLINE_SHARDS_TEST,
  CLIENT_LICENSES,
  COMPANION_FONT,
  PDF_FONT_PINS,
  touchesClientLicenses,
  touchesCompanionFont,
  BRAND_DRAWINGS,
  SCRIPT_TESTS_IMPORT,
  BRAND_ICONS,
  BRAND_ICONS_OUTSIDE,
  MOBILE_OTA_COMPAT,
  MOBILE_OLD_APP,
  touchesBrandIcons,
  ROSTER_GEN,
  ROSTER_PATH,
  ROSTER_STEP,
  UsageError,
  acquireLock,
  aiAttribution,
  AI_GUARD_STEP,
  codeSpan,
  abortTailHead,
  STOPPED_OUTCOME,
  stoppedOutcome,
  runnerAiIdentity,
  revParse,
  sharesHistory,
  INLINE_FILES_MAX,
  backoffMs,
  buildVerifyEnv,
  changedFiles,
  failureTail,
  makeVerifier,
  makeWorktree,
  prepareNodeModules,
  sharedKey,
  stepKeys,
  reverifyKeys,
  reverifyOverlap,
  RUNTIME_READS,
  RUNTIME_READS_LEFT_TO_CI,
  runtimeReadersOf,
  runtimeReadTarget,
  cargoTargetTables,
  treeFs,
  unwrappedSrcTests,
  crateOf,
  makeGit,
  mergedRepo,
  otherRepo,
  repoOfUrl,
  mergeTree,
  messagesOf,
  packageName,
  parseArgs,
  plansOwnCrate,
  planVerification,
  priorityRank,
  selectBatch,
  wantsSquash,
  releaseLock,
  resolveCandidate,
  leftoverMarkers,
  rosterRunsOn,
  rosterGuard,
  runBatch,
  sortCandidates,
  touchesIntegrations,
  HOT_MAX_BATCH,
  SANDBOX_TTL_MAX,
  boatWarmScript,
  branchFiles,
  clampTtl,
  gitTreeFs,
  humanSummary,
  isLeafCandidate,
  makeBoatWarmVerifier,
  normalizeLane,
  parseWarmOutput,
  preflightCandidates,
  rowsOf,
  sandboxGone,
  selectDynamicBatch,
  warmEntries,
  warmRef,
  warmStateFile,
  adoptLeafCandidates,
  candidateRef,
  stageWarmJob,
  LEAF_CACHE_MAX,
  siblingPackages,
  DESKTOP_WORKSPACE,
  NODE_WORKSPACE,
  SEPARATE_WORKSPACES,
  TEAR_HOSTS_WORKSPACE,
  lockedPathCrates,
  lockedReach,
  workspaceMembers,
  workspacesUnder,
  MCP_CALL_HELPER,
  hubCallOf,
  neverCompiledIn,
  COMPILED_IN_DIRS,
  CLIENT_HEAP,
  CLIENT_VECTORS,
  docOnlyRust,
  isHubHandoff,
  pushesThroughHub,
  rustWithoutComments,
  stacksOn,
  COMPILED_IN_ELSEWHERE,
  COMPILED_IN_FILES,
  EXCLUDED_CRATES,
  COMPILED_IN_GUARD,
  HUB_WORDS_GUARD,
  compiledInBy,
  FRAME_TEST,
  MOBILE_OUTSIDE_READS,
  MOBILE_READS_GUARD,
  MOBILE_READS_NOT_PLANNED,
  mobileReadersOf,
  isEntryPoint,
  checkDrainerSession,
  drainerThread,
  DEFAULT_ROTATE_AFTER_HOURS,
  DEFAULT_ROTATE_OVER,
  parseJsonc,
  pickTransport,
  run,
} from "../pill-merge-train.mjs";

const SCRIPT = resolve(dirname(fileURLToPath(import.meta.url)), "../pill-merge-train.mjs");

// Hermetic git: no user/system config (signing, hooks, default branch), a fixed identity.
Object.assign(process.env, {
  GIT_CONFIG_GLOBAL: "/dev/null",
  GIT_CONFIG_NOSYSTEM: "1",
  GIT_AUTHOR_NAME: "Test",
  GIT_AUTHOR_EMAIL: "test@example.com",
  GIT_COMMITTER_NAME: "Test",
  GIT_COMMITTER_EMAIL: "test@example.com",
  GIT_TERMINAL_PROMPT: "0",
});
delete process.env.PILL_MERGE_TRAIN_VERIFY_CMD;
delete process.env.PILL_MERGE_TRAIN_HOLDER;
delete process.env.PILL_THREAD;
for (const k of ["ROTATE_OVER", "ROTATE_AFTER_HOURS", "AUTO_ROTATE"]) delete process.env[`PILL_MERGE_TRAIN_${k}`];
// A thread's own tool server (the mcp transport): never reached by a test unless it starts its own.
delete process.env.PILL_TOOLS_AT;
delete process.env.PILL_TOOLS_KEY;

// ---------------------------------------------------------------------------
// Fixtures

const ROSTER_GEN_SRC = `import { readdirSync, existsSync, writeFileSync, mkdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, "../../../plugins/integrations");
const out = resolve(here, "../src/settings/integrations/roster.gen.ts");
const names = existsSync(root) ? readdirSync(root).filter((n) => existsSync(join(root, n, "pill-plugin.json"))).sort() : [];
for (const n of names) JSON.parse((await import("node:fs")).readFileSync(join(root, n, "pill-plugin.json"), "utf8"));
const text = "// generated\\nexport const BUNDLED = " + JSON.stringify(names) + ";\\n";
if (process.argv.includes("--check")) process.exit(existsSync(out) && (await import("node:fs")).readFileSync(out, "utf8") === text ? 0 : 1);
mkdirSync(dirname(out), { recursive: true });
writeFileSync(out, text);
`;

// The real generator also writes icons.gen.ts from each integration's icon.svg: this one does the same.
const ROSTER_ICONS_GEN_SRC = `import { readdirSync, existsSync, readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, "../../../plugins/integrations");
const out = resolve(here, "../src/settings/integrations/roster.gen.ts");
const iconsOut = resolve(here, "../src/settings/integrations/icons.gen.ts");
const names = existsSync(root) ? readdirSync(root).filter((n) => existsSync(join(root, n, "pill-plugin.json"))).sort() : [];
for (const n of names) JSON.parse(readFileSync(join(root, n, "pill-plugin.json"), "utf8"));
const icons = {};
for (const n of names) if (existsSync(join(root, n, "icon.svg"))) icons[n] = readFileSync(join(root, n, "icon.svg"), "utf8").trim();
const text = "// generated\\nexport const BUNDLED = " + JSON.stringify(names) + ";\\n";
const iconText = "// generated\\nexport const ICONS = " + JSON.stringify(icons) + ";\\n";
const same = (f, want) => existsSync(f) && readFileSync(f, "utf8") === want;
if (process.argv.includes("--check")) process.exit(same(out, text) && same(iconsOut, iconText) ? 0 : 1);
mkdirSync(dirname(out), { recursive: true });
writeFileSync(out, text);
writeFileSync(iconsOut, iconText);
`;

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

function fixture(t, { roster = false, icons = false } = {}) {
  const root = mkdtempSync(join(tmpdir(), "pill-merge-train-test-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const origin = join(root, "origin.git");
  const dev = join(root, "dev");
  const runner = join(root, "runner");
  execFileSync("git", ["init", "--quiet", "--bare", "-b", "main", origin]);
  execFileSync("git", ["init", "--quiet", "-b", "main", dev]);
  const base = { "README.md": "readme\n", "shared.txt": "one\ntwo\nthree\n" };
  if (roster) {
    base["pill/client/app/tools/gen-integrations-roster.mjs"] = ROSTER_GEN_SRC;
    base["pill/plugins/integrations/alpha/pill-plugin.json"] = '{"id":"alpha"}\n';
    base[ROSTER_PATH] = '// generated\nexport const BUNDLED = ["alpha"];\n';
  }
  if (icons) {
    base["pill/client/app/tools/gen-integrations-roster.mjs"] = ROSTER_ICONS_GEN_SRC;
    base["pill/plugins/integrations/alpha/pill-plugin.json"] = '{"id":"alpha"}\n';
    base["pill/plugins/integrations/beta/pill-plugin.json"] = '{"id":"beta"}\n';
    base[ROSTER_PATH] = '// generated\nexport const BUNDLED = ["alpha","beta"];\n';
    base[ICONS_PATH] = "// generated\nexport const ICONS = {};\n";
  }
  write(dev, base);
  sh(dev, "add", "-A");
  sh(dev, "commit", "--quiet", "-m", "base");
  sh(dev, "remote", "add", "origin", origin);
  sh(dev, "push", "--quiet", "origin", "main");
  execFileSync("git", ["clone", "--quiet", origin, runner]);
  const fx = {
    root,
    origin,
    dev,
    runner,
    /** A branch off main in `dev`, pushed to origin (unless push: false); its head. */
    branch(name, files, { from = "main", push = true, message } = {}) {
      sh(dev, "checkout", "--quiet", "-B", name, from);
      write(dev, files);
      sh(dev, "add", "-A");
      sh(dev, "commit", "--quiet", "-m", message || `change on ${name}`);
      const head = sh(dev, "rev-parse", "HEAD");
      if (push) sh(dev, "push", "--quiet", "--force", "origin", `${name}:refs/heads/${name}`);
      sh(dev, "checkout", "--quiet", "main");
      return head;
    },
    /** A commit straight onto origin's main (another lane landing). */
    landOnMain(files, message = "another lane") {
      sh(dev, "fetch", "--quiet", "origin", "main");
      sh(dev, "checkout", "--quiet", "-B", "main", "origin/main");
      write(dev, files);
      sh(dev, "add", "-A");
      sh(dev, "commit", "--quiet", "-m", message);
      sh(dev, "push", "--quiet", "origin", "main");
      return sh(dev, "rev-parse", "HEAD");
    },
    originMain: () => sh(origin, "rev-parse", "refs/heads/main"),
    show: (rev, path) => sh(origin, "show", `${rev}:${path}`),
    has: (rev, path) => spawnSync("git", ["cat-file", "-e", `${rev}:${path}`], { cwd: origin }).status === 0,
    log: (rev = "main") => sh(origin, "log", "--first-parent", "--format=%s", rev).split("\n"),
  };
  return fx;
}

class MockBoard {
  constructor(posts) {
    this.msgs = new Map();
    for (const seq of Object.values(LOCKS)) this.msgs.set(seq, { seq, labels: { kind: "merge-lock", lock: "free" } });
    for (const p of posts) this.msgs.set(p.seq, { seq: p.seq, labels: { ...p.labels } });
    this.labelCalls = [];
    this.replies = [];
    this.closed = [];
    this.watched = [];
    this.stale = null;
  }
  readReady() {
    const src = this.stale || [...this.msgs.values()];
    return src.map((m) => ({ seq: m.seq, labels: { ...m.labels } }));
  }
  readMerging(lane) {
    return [...this.msgs.values()].filter((m) => m.labels.status === "merging" && m.labels.lane === lane).map((m) => ({ seq: m.seq, labels: { ...m.labels } }));
  }
  readMessage(seq) {
    const m = this.msgs.get(seq);
    return m ? { seq, labels: { ...m.labels } } : null;
  }
  label(seq, { if: cond = {}, ifUnset = [], set = {}, unset = [] }) {
    this.labelCalls.push({ seq, if: cond, set, unset });
    const m = this.msgs.get(seq);
    if (!m) return { ok: false, error: `no message #${seq}` };
    for (const [k, v] of Object.entries(cond)) if (m.labels[k] !== String(v)) return { ok: false, error: `label ${k} is ${m.labels[k] ?? "unset"}, not ${v}` };
    for (const k of ifUnset) if (k in m.labels) return { ok: false, error: `label ${k} is set` };
    for (const [k, v] of Object.entries(set)) m.labels[k] = String(v);
    for (const k of unset) delete m.labels[k];
    return { ok: true };
  }
  reply(seq, body) {
    this.replies.push({ seq, body });
    return { ok: true };
  }
  closeItem(item, note) {
    this.closed.push({ item, note });
    return { ok: true };
  }
  checkWatchPaths(paths, commit, repo) {
    this.watched.push({ paths, commit, ...(repo ? { repo } : {}) });
    return { ok: true };
  }
  labels(seq) {
    return this.msgs.get(seq).labels;
  }
  writesTo(seq) {
    return this.labelCalls.filter((c) => c.seq === seq);
  }
}

const post = (seq, branch, commit, extra = {}) => ({ seq, labels: { status: "ready", lane: "A", branch, commit, item: `itm_${seq}`, tier: "1", ...extra } });

function opts(fx, extra = {}) {
  return {
    lane: "A",
    maxBatch: 8,
    dryRun: false,
    holder: "thr_TRAIN",
    remote: "origin",
    main: "main",
    verify: true,
    verifyCmd: null,
    reverifyOnMove: "auto",
    logDir: mkdtempSync(join(fx.root, "logs-")),
    warmNodeModules: false,
    pushRetries: 2,
    lockRetries: 0,
    lockWaitMs: 0,
    ...extra,
  };
}

/** Verification that is red while any file named BROKEN* is in the tree. */
function brokenVerifier(fx) {
  const git = makeGit(fx.runner);
  const calls = [];
  const verify = ({ tip, base }) => {
    calls.push({ tip, base });
    const names = git(["ls-tree", "--name-only", tip]).split("\n");
    const bad = names.filter((n) => n.startsWith("BROKEN"));
    return bad.length ? { ok: false, failed: "mock check", tail: `found ${bad.join(",")}`, logFile: null } : { ok: true };
  };
  verify.calls = calls;
  return verify;
}

function deps(fx, board, extra = {}) {
  const lines = [];
  return { git: makeGit(fx.runner), board, verify: brokenVerifier(fx), log: (l) => lines.push(l), sleep: () => {}, lines, ...extra };
}

// ---------------------------------------------------------------------------
// Arguments, queue, parsing

test("parseArgs: lane defaults, validation, dry-run turns verification off", () => {
  for (const lane of ["A", "B", "C"]) assert.equal(parseArgs(["--lane", lane, "--holder", "thr_X"]).maxBatch, DEFAULT_MAX_BATCH[lane]);
  assert.deepEqual([DEFAULT_MAX_BATCH.A, DEFAULT_MAX_BATCH.B, DEFAULT_MAX_BATCH.C, DEFAULT_MAX_BATCH["C-leaf"]], [8, 5, 8, 8]);
  const o = parseArgs(["--lane=b", "--max-batch", "3", "--once", "--holder", "thr_X"]);
  assert.equal(o.lane, "B");
  assert.equal(o.maxBatch, 3);
  assert.equal(o.once, true);
  assert.equal(o.verify, true);
  assert.equal(parseArgs(["--lane", "A", "--dry-run"]).verify, false);
  assert.equal(parseArgs(["--lane", "A", "--dry-run", "--verify"]).verify, true);
  assert.throws(() => parseArgs(["--lane", "D"]), UsageError);
  assert.throws(() => parseArgs([]), UsageError);
  assert.throws(() => parseArgs(["--lane", "A", "--holder", "h", "--max-batch", "0"]), UsageError);
  assert.throws(() => parseArgs(["--lane", "A", "--holder", "h", "--max-batch", "x"]), UsageError);
  assert.throws(() => parseArgs(["--lane", "A", "--holder", "h", "--bogus"]), UsageError);
  assert.throws(() => parseArgs(["--lane", "A", "--board-snapshot", "f.json"]), /read-only/);
});

test("sortCandidates: ready roots of this lane only, p0 > p1 > p2 > unlabelled, then FIFO by seq", () => {
  const posts = [
    { seq: 10, labels: { status: "ready", lane: "A", branch: "a" } },
    { seq: 11, labels: { status: "ready", lane: "A", branch: "b", priority: "p2" } },
    { seq: 12, labels: { status: "ready", lane: "B", branch: "c", priority: "p0" } },
    { seq: 13, labels: { status: "merged", lane: "A", branch: "d", priority: "p0" } },
    { seq: 14, labels: { status: "ready", lane: "a", branch: "e", priority: "P0" } },
    { seq: 9, labels: { status: "ready", lane: "A", branch: "f", priority: "p1" } },
    { seq: 15, labels: { status: "ready", lane: "A" } },
    { seq: 10, labels: { status: "ready", lane: "A", branch: "dup" } },
  ];
  assert.deepEqual(sortCandidates(posts, "A").map((p) => p.seq), [14, 9, 11, 10]);
});

test("messagesOf: reads roots and posts out of a board.read answer however it is wrapped", () => {
  const answer = {
    ok: true,
    result: {
      threads: [{ replies: 0, root: { seq: 15966, labels: { status: "ready", lane: "A" }, body: "x" } }],
      posts: [{ seq: 15970, labels: {}, body: "y" }],
      root: { seq: 15958, labels: { lock: "free" }, body: "lock" },
    },
  };
  assert.deepEqual(messagesOf(answer).map((m) => m.seq).sort(), [15958, 15966, 15970]);
  assert.deepEqual(messagesOf([{ seq: 1, labels: {} }]).map((m) => m.seq), [1]);
});

test("packageName / crateOf: find the crate and its workspace manifest", () => {
  assert.equal(packageName('[workspace]\n\n[package]\nauthors = ["x [y]"]\nname = "pill-desktop"\n'), "pill-desktop");
  assert.equal(packageName('[workspace]\nmembers = ["a"]\n'), null);
  const files = {
    "Cargo.toml": '[workspace]\nmembers = ["crates/*"]\n',
    "crates/harness/Cargo.toml": '[package]\nname = "zeron-harness"\n',
    "pill/Cargo.toml": '[workspace]\nmembers = ["crates/*"]\n',
    "pill/crates/hub/Cargo.toml": '[package]\nname = "pill-hub"\nversion.workspace = true\n',
    "pill/desktop/Cargo.toml": '[workspace]\n\n[package]\nname = "pill-desktop"\n',
  };
  const fs = fakeFs(files);
  assert.deepEqual(crateOf("pill/crates/hub/src/board.rs", fs), { name: "pill-hub", workspace: "pill/Cargo.toml" });
  assert.deepEqual(crateOf("crates/harness/src/lib.rs", fs), { name: "zeron-harness", workspace: "Cargo.toml" });
  assert.deepEqual(crateOf("pill/desktop/src/main.rs", fs), { name: "pill-desktop", workspace: "pill/desktop/Cargo.toml" });
  assert.equal(crateOf("pill/client/app/src/x.ts", fs), null);
});

function fakeFs(files) {
  const dirs = new Map();
  for (const path of Object.keys(files)) {
    const parts = path.split("/");
    for (let i = 1; i <= parts.length; i++) {
      const dir = parts.slice(0, i - 1).join("/") || ".";
      if (!dirs.has(dir)) dirs.set(dir, new Set());
      dirs.get(dir).add(parts[i - 1]);
    }
  }
  return {
    exists: (p) => p in files || dirs.has(p),
    readText: (p) => files[p] ?? null,
    readJson: (p) => (p in files ? JSON.parse(files[p]) : null),
    listDir: (p) => [...(dirs.get(p) || [])].sort(),
  };
}

test("planVerification: path-scoped steps (client build + related tests, integrations, scripts, touched crates only)", () => {
  const fs = fakeFs({
    "pill/client/app/package.json": JSON.stringify({ scripts: { build: "tsc --noEmit -p . && vite build" } }),
    "pill/client/app/test/blocks.test.mjs": 'import x from "../src/thread/blocks.ts";',
    "pill/client/app/test/other.test.mjs": 'import y from "../src/other.ts";',
    "pill/client/app/test/tray.test.mjs": "// tray",
    "pill/client/app/tools/gen-integrations-roster.mjs": "",
    "pill/scripts/audit-integrations.mjs": "",
    "pill/scripts/pill-merge-train.mjs": "",
    "pill/scripts/tests/pill-merge-train.test.mjs": "",
    "pill/scripts/tests/profile-node.sh": "",
    "pill/scripts/boat-rust-env.sh": "",
    "pill/Cargo.toml": "[workspace]\n",
    "pill/crates/hub/Cargo.toml": '[package]\nname = "pill-hub"\n',
    "pill/crates/proto/Cargo.toml": '[package]\nname = "pill-proto"\n',
    "pill/crates/node/Cargo.toml": '[package]\nname = "pill-node"\n',
  });

  assert.deepEqual(planVerification(["docs/x.md", "README.md"], fs), [], "docs need no checks");

  const client = planVerification(["pill/client/app/src/thread/blocks.ts", "pill/client/app/test/tray.test.mjs"], fs);
  assert.deepEqual(client.map((s) => s.name), ["pill/client/app: build", "pill/client/app: node tests (2)"]);
  assert.equal(client[0].cwd, "pill/client/app");
  assert.equal(client[0].cmd, 'NODE_OPTIONS="--max-old-space-size=4096${NODE_OPTIONS:+ $NODE_OPTIONS}" npm run build', "V8's 2 GiB default runs out on client/app");
  assert.equal(client[0].pkg, "pill/client/app");
  assert.equal(client[0].forceCi, false);
  assert.match(client[1].cmd, /test\/blocks\.test\.mjs test\/tray\.test\.mjs$/);
  assert.match(client[1].cmd, /^PILL_DSF_STRICT=1 node --test /, "node tests run DSF-strict, as npm test does");
  assert.doesNotMatch(client[1].cmd, /other\.test/);
  assert.ok(!client.some((s) => s.name.startsWith("rust")), "lane A web change compiles no Rust");

  const lock = planVerification(["pill/client/app/package-lock.json"], fs);
  assert.equal(lock[0].forceCi, true, "a lockfile change asks for a fresh install");

  const integ = planVerification(["pill/plugins/integrations/int-x/pill-plugin.json"], fs);
  assert.deepEqual(integ.map((s) => s.name), ["integrations: offline audit", "integrations: roster.gen.ts check"]);
  assert.match(integ[0].cmd, /audit-integrations\.mjs --offline --require-icons$/, "a missing icon is an error");

  // The roster generator alone: the integrations' checks run, as for a manifest (AMN-3 FU).
  const gen = planVerification([ROSTER_GEN], fs);
  assert.ok(gen.some((s) => s.name === "integrations: offline audit"), gen.map((s) => s.name).join(", "));
  assert.ok(gen.some((s) => s.name === "integrations: roster.gen.ts check"));

  const scripts = planVerification(["pill/scripts/pill-merge-train.mjs", "pill/scripts/profile-node/infn.py"], fs);
  assert.deepEqual(scripts.map((s) => s.name), ["pill/scripts: node tests", "pill/scripts: profile-node.sh"]);

  const rust = planVerification(["pill/crates/hub/src/board.rs", "pill/crates/proto/src/wiki.rs", "pill/crates/hub/tests/x.rs"], fs);
  // A .rs change also runs COMPILED_IN_ELSEWHERE's drift guard on its own (#32818 M2 Step 4 P2-2).
  assert.deepEqual(rust.map((s) => s.name), ["pill/scripts: compiled-in drift guard", "rust: clippy pill-hub,pill-proto", "rust: tests pill-hub,pill-proto"]);
  rust.shift();
  assert.match(rust[0].cmd, /^\. pill\/scripts\/boat-rust-env\.sh && cd pill && cargo clippy --locked -p pill-hub -p pill-proto --all-targets -- -D warnings$/);
  assert.doesNotMatch(rust[1].cmd, /pill-node/, "untouched crates keep their receipts");

  const lockfile = planVerification(["pill/Cargo.lock"], fs);
  assert.deepEqual(lockfile.map((s) => s.name), ["rust: cargo check pill/Cargo.toml"]);
});

test("planVerification: a changed client script that says iframe plans the frame test, one it does not name yet too", () => {
  const app = "pill/client/app";
  const files = {
    [`${app}/package.json`]: JSON.stringify({ scripts: { build: "vite build" } }),
    [`${app}/${FRAME_TEST.test}`]: 'const MAKERS = ["src/Gone.tsx"];',
    [`${app}/src/New.tsx`]: '<iframe src="x" />',
    [`${app}/src/deep/make.mts`]: 'document.createElement("IFRAME")',
    [`${app}/src/plain.ts`]: "export {};",
    [`${app}/src/frame.css`]: "iframe { border: 0 }",
    [`${app}/tools/frame.ts`]: "// iframe",
  };
  const planned = (rels, tree = files) => {
    const step = planVerification(rels.map((r) => `${app}/${r}`), fakeFs(tree)).find((s) => s.name.includes("node tests"));
    return step ? step.cmd.split(" ").filter((w) => w.startsWith("test/")) : [];
  };
  assert.deepEqual(planned(["src/New.tsx"]), [FRAME_TEST.test]);
  assert.deepEqual(planned(["src/plain.ts", "src/deep/make.mts"]), [FRAME_TEST.test], "any one of them, any script, any case");
  assert.deepEqual(planned(["src/plain.ts", "src/frame.css", "tools/frame.ts"]), [], "what the test does not scan");
  assert.deepEqual(planned(["src/Deleted.tsx"]), [], "a deleted file it does not name");
  assert.deepEqual(planned(["src/Gone.tsx"]), [FRAME_TEST.test], "a deleted file it names");
  assert.deepEqual(planned(["src/New.tsx", FRAME_TEST.test]), [FRAME_TEST.test], "once");
  const { [`${app}/${FRAME_TEST.test}`]: _, ...without } = files;
  assert.deepEqual(planned(["src/New.tsx"], without), [], "a package with no such test");
  // The limit on related tests does not drop it.
  const many = Object.fromEntries(Array.from({ length: 30 }, (_, i) => [`${app}/test/a${i}.test.mjs`, 'import "../src/New.tsx"; import "../src/Gone.tsx";']));
  for (const changed of ["src/New.tsx", "src/Gone.tsx"]) {
    const all = planned([changed], { ...files, ...many });
    assert.equal(all.length, 25, changed);
    assert.ok(all.includes(FRAME_TEST.test), all.join(" "));
  }

  // The tree's own: a new file there plans it.
  const root = resolve(dirname(fileURLToPath(import.meta.url)), "../../..");
  if (!existsSync(join(root, app, "package.json"))) return; // not run from a pill checkout
  const tree = treeFs(root);
  const added = `${app}/src/NewFrame.tsx`;
  const steps = planVerification([added], { ...tree, readText: (p) => (p === added ? "<iframe />" : tree.readText(p)) });
  assert.ok(steps.some((s) => s.cmd.includes(FRAME_TEST.test)), steps.map((s) => s.name).join(", "));
});

test("planVerification: a client test kept in src/ that no file in test/ imports is planned as one in test/ is", async () => {
  const { pkg, test: older } = MOBILE_OLD_APP;
  const files = {
    [`${pkg}/package.json`]: JSON.stringify({ scripts: { build: "vite build" } }),
    [`${pkg}/src/shell/updater.test.mjs`]: 'const U = await load("shell/updater");\nconst read = source("App.tsx");',
    [`${pkg}/src/files/deep/save.test.mjs`]: 'readFileSync(new URL("./save.ts", import.meta.url)); readFileSync(new URL("../../theme.ts", import.meta.url));',
    [`${pkg}/src/shell/keys.test.mjs`]: 'await load("shell/keys");',
    [`${pkg}/test/keys.test.mjs`]: '// Its own tests.\nimport "../src/shell/keys.test.mjs";',
    [`${pkg}/test/lists.test.mjs`]: "const tree = {\n  \"test/c.test.mjs\": \"import '../src/shell/updater.test.mjs';\",\n};",
    [`${pkg}/${older}`]: 'await loadMany(["platform/native"]);',
  };
  const planned = (rels, tree = files) => {
    const step = planVerification(rels.map((r) => `${pkg}/${r}`), fakeFs(tree)).find((s) => s.name.includes("node tests"));
    return step ? step.cmd.split(" ").filter((w) => w.endsWith(".test.mjs")) : [];
  };
  assert.deepEqual(unwrappedSrcTests(pkg, fakeFs(files)), ["src/files/deep/save.test.mjs", "src/shell/updater.test.mjs"], "but the one with a wrapper, and the one with its own step");
  // Itself changed. (`lists` names it in full, so is planned for it as for any source.)
  assert.deepEqual(planned(["src/files/deep/save.test.mjs"]), ["src/files/deep/save.test.mjs"]);
  assert.deepEqual(planned(["src/shell/updater.test.mjs"]), ["src/shell/updater.test.mjs", "test/lists.test.mjs"]);
  assert.deepEqual(planned(["src/shell/keys.test.mjs"]), ["test/keys.test.mjs"], "through its wrapper alone, so once");
  assert.deepEqual(planned(["src/shell/gone.test.mjs"]), [], "a deleted one");
  assert.deepEqual(planned([older, "src/platform/native.ts"]), [], "its own step runs it");
  // A source it names, from src/ or from itself.
  assert.deepEqual(planned(["src/App.tsx"]), ["src/shell/updater.test.mjs"]);
  assert.deepEqual(planned(["src/files/deep/save.ts"]), ["src/files/deep/save.test.mjs"]);
  assert.deepEqual(planned(["src/theme.ts"]), ["src/files/deep/save.test.mjs"]);
  assert.deepEqual(planned(["src/shell/theme.ts", "src/shell/update.ts", "src/other/updater.ts", "src/theme.css"]), [], "names like those it names");
  // The limit on related tests does not drop them.
  const many = Object.fromEntries(Array.from({ length: 30 }, (_, i) => [`${pkg}/test/a${i}.test.mjs`, 'import "../src/theme.ts";']));
  const all = planned(["src/theme.ts"], { ...files, ...many });
  assert.equal(all.length, 24);
  assert.ok(all.includes("src/files/deep/save.test.mjs"), all.join(" "));

  // The tree's own: the same as the app's test runner has, read as code there and by its imports' lines here.
  const root = resolve(dirname(fileURLToPath(import.meta.url)), "../../..");
  if (!existsSync(join(root, pkg, "package.json"))) return; // not run from a pill checkout
  const { importSpecifiers, lex } = await import("../../client/app/tools/list-unit-tests.mjs");
  const inSrc = readdirSync(join(root, pkg, "src"), { recursive: true }).filter((f) => f.endsWith(".test.mjs")).map((f) => `src/${f}`);
  const imported = new Set();
  for (const name of readdirSync(join(root, pkg, "test")).filter((n) => n.endsWith(".test.mjs"))) {
    const text = readFileSync(join(root, pkg, "test", name), "utf8");
    if (!text.includes("/src/") || !text.includes(".test.mjs")) continue; // names none of them: not worth the reading
    const { code, literals } = lex(text);
    for (const spec of importSpecifiers(code, literals)) imported.add(join("test", spec));
  }
  const own = unwrappedSrcTests(pkg, treeFs(root));
  assert.deepEqual(own, inSrc.filter((f) => !imported.has(f) && f !== older).sort());
  for (const t of own) {
    const source = [".ts", ".tsx"].map((ext) => t.replace(/\.test\.mjs$/, ext)).filter((f) => existsSync(join(root, pkg, f)));
    for (const changed of [t, ...source]) {
      const steps = planVerification([`${pkg}/${changed}`], treeFs(root));
      assert.ok(steps.some((s) => s.name.includes("node tests") && s.cmd.split(" ").includes(t)), `${changed}: ${steps.map((s) => s.name).join(", ")}`);
    }
  }
});

test("planVerification: a change to what the prebuilt Office WASM is built from runs client-wasm-sources.sh --check (no build)", () => {
  const fs = fakeFs({
    [OFFICE_WASM_SOURCES]: "",
    [OFFICE_WASM_SOURCES_TEST]: "",
    "pill/scripts/boat-rust-env.sh": "",
    "rust-toolchain.toml": "",
    "pill/Cargo.toml": "[workspace]\n",
    "pill/crates/office/Cargo.toml": '[package]\nname = "pill-office"\n',
    "pill/crates/office-wasm/Cargo.toml": '[package]\nname = "pill-office-wasm"\n',
    "pill/crates/hub/Cargo.toml": '[package]\nname = "pill-hub"\n',
  });
  const want = { name: "office: prebuilt client wasm synced", cwd: "pill", cmd: "bash crates/office-wasm/scripts/client-wasm-sources.sh --check", keys: ["office:wasm-sources"] };
  for (const file of [
    "pill/crates/office/src/patch.rs",
    "pill/crates/office/src/assets/blank.xml",
    "pill/crates/office/Cargo.toml",
    "pill/crates/office-wasm/src/api.rs",
    "pill/crates/office-wasm/build.rs",
    "pill/Cargo.toml",
    "pill/Cargo.lock",
    "rust-toolchain.toml",
    "pill/client/app/src/deliverables/office/wasm/SOURCES",
    "pill/client/app/src/deliverables/office/wasm/pill_office_wasm_bg.wasm",
  ]) {
    assert.ok(touchesOfficeWasm([file]), file);
    const steps = planVerification([file], fs);
    assert.deepEqual(steps.filter((s) => s.name === want.name), [want], file);
  }
  for (const file of ["pill/crates/hub/src/board.rs", "pill/client/app/src/deliverables/office/engineProjection.ts", "pill/crates/officex/src/lib.rs", "docs/x.md"]) {
    assert.ok(!touchesOfficeWasm([file]), file);
    assert.ok(!planVerification([file], fs).some((s) => s.name === want.name), file);
  }
  // The check's own change runs its test too, once, beside a test-only change's.
  const own = planVerification([OFFICE_WASM_SOURCES, OFFICE_WASM_SOURCES_TEST], fs);
  assert.deepEqual(
    own.filter((s) => s.name.startsWith("office:") || s.name === "pill/scripts: client-wasm-sources.sh").map((s) => [s.name, s.cmd]),
    [
      ["pill/scripts: client-wasm-sources.sh", "bash pill/scripts/tests/client-wasm-sources.sh"],
      [want.name, want.cmd],
    ],
  );
  // The script alone (its test unchanged) still runs its test.
  assert.ok(planVerification([OFFICE_WASM_SOURCES], fs).some((s) => s.name === "pill/scripts: client-wasm-sources.sh"));
  // A tree without the script (an older main) plans nothing for it.
  const bare = fakeFs({ "pill/Cargo.toml": "[workspace]\n", "pill/crates/office/Cargo.toml": '[package]\nname = "pill-office"\n' });
  assert.ok(!planVerification(["pill/crates/office/src/patch.rs"], bare).some((s) => s.name === want.name));
});

test("planVerification: what the Windows installer is made of runs its test, with no script touched", () => {
  const fs = fakeFs({ [WINDOWS_DESKTOP_TEST]: "" });
  const want = { name: "pill/scripts: build-windows-desktop.sh", cwd: ".", cmd: `bash ${WINDOWS_DESKTOP_TEST}`, keys: ["scripts:build-windows-desktop"] };
  const planned = (files, tree = fs) => planVerification(files, tree).filter((s) => s.name === want.name);
  for (const file of [
    "pill/desktop/windows/installer-hooks.nsh",
    "pill/desktop/windows/SimpChinese.nsh",
    "pill/desktop/tauri.windows.conf.json",
    "pill/desktop/chinese/tauri.windows.json",
    "pill/packaging/WRITTEN_OFFER.txt",
    "pill/scripts/check-windows-crt.py",
    "pill/scripts/windows-files-list.py",
    "pill/scripts/check-nsis-removes.py",
    "pill/scripts/tests/fake-pe.py",
    "pill/crates/hub/src/keys/os_store.rs",
    "pill/desktop/src/device_token.rs",
    "pill/scripts/build-windows-desktop.sh",
    WINDOWS_DESKTOP_TEST,
  ]) {
    assert.deepEqual(planned([file]), [want], file);
  }
  // Each is there: a file moved away would plan nothing, and say nothing.
  for (const path of WINDOWS_DESKTOP_SURFACE) assert.ok(existsSync(new URL(`../../../${path}`, import.meta.url)), path);
  // Every Rust source the test reads is one a change to runs it.
  const sources = [...readFileSync(new URL(`../../../${WINDOWS_DESKTOP_TEST}`, import.meta.url), "utf8").matchAll(/"\$pill\/([^"$]+\.rs)"/g)].map((m) => `pill/${m[1]}`);
  assert.deepEqual([...new Set(sources)].sort(), [...WINDOWS_KEY_NAMES].sort());
  assert.deepEqual(planned(["pill/desktop/windows/installer-hooks.nsh", "pill/scripts/build-windows-desktop.sh"]), [want], "once");
  for (const file of ["pill/desktop/tauri.conf.json", "pill/desktop/tauri.windows.conf.json.md", "pill/desktop/windowsill.nsh", "pill/desktop/src/main.rs"]) assert.deepEqual(planned([file]), [], file);
  assert.deepEqual(planned(["pill/desktop/windows/installer-hooks.nsh"], fakeFs({})), [], "a tree without the test");
});

test("planVerification: what a Windows signing runs, and either pin of the Tauri CLI, runs its test", () => {
  const fs = fakeFs({ [SIGN_WINDOWS_TEST]: "", [WINDOWS_DESKTOP_TEST]: "" });
  const want = { name: "pill/scripts: sign-windows-release.sh", cwd: ".", cmd: `bash ${SIGN_WINDOWS_TEST}`, keys: ["scripts:sign-windows-release"] };
  const planned = (files, tree = fs) => planVerification(files, tree).filter((s) => s.name === want.name);
  for (const file of [
    "pill/scripts/check-nsis-removes.py",
    "pill/scripts/build-release.sh",
    "pill/scripts/build-windows-desktop.sh",
    "pill/desktop/Cargo.toml",
    ".github/workflows/release.yml",
    "pill/desktop/windows/installer-hooks.nsh",
    "pill/desktop/tauri.windows.conf.json",
    "pill/scripts/check-windows-crt.py",
    "pill/scripts/windows-files-list.py",
    "pill/scripts/sign-windows-file.py",
    "pill/scripts/sign-windows-file.ps1",
    "pill/scripts/package.sh",
    "pill/scripts/tests/fake-pe.py",
    "pill/scripts/sign-windows-release.py",
    SIGN_WINDOWS_TEST,
  ]) {
    assert.deepEqual(planned([file]), [want], file);
  }
  const read = (path) => readFileSync(new URL(`../../../${path}`, import.meta.url), "utf8");
  // Each is there: a file moved away would plan nothing, and say nothing.
  for (const path of SIGN_WINDOWS_SURFACE) assert.ok(existsSync(new URL(`../../../${path}`, import.meta.url)), path);
  // The pins are where they are looked for, and every script the test copies is one a change to runs it.
  assert.match(read("pill/scripts/build-release.sh"), /^TAURI_CLI_VERSION=\d/m);
  assert.match(read(".github/workflows/release.yml"), /^ *TAURI_CLI_VERSION: "\d/m);
  const copied = /^cp "\$here"\/\{(.+)\} "\$repo\/pill\/scripts\/"$/m.exec(read(SIGN_WINDOWS_TEST))[1].split(",");
  assert.ok(copied.includes("check-nsis-removes.py"));
  for (const name of copied) assert.deepEqual(planned([`pill/scripts/${name}`]), [want], name);
  assert.deepEqual(planned([".github/workflows/release.yml", "pill/scripts/build-release.sh", "pill/scripts/sign-windows-release.py"]), [want], "once");
  // The other manifests the test copies say nothing it reads, and the sources the desktop installer's test reads are not its.
  for (const path of WINDOWS_KEY_NAMES) assert.ok(!read(SIGN_WINDOWS_TEST).includes(path.replace(/^pill\//, "")), path);
  for (const file of [".github/workflows/ci.yml", "pill/desktop/tauri.conf.json", "pill/scripts/macos-sign.sh", "pill/desktop/src/main.rs", "pill/Cargo.toml", "pill/crates/release/Cargo.toml", "pill/crates/platform/Cargo.toml", ...WINDOWS_KEY_NAMES]) assert.deepEqual(planned([file]), [], file);
  assert.deepEqual(planned(["pill/scripts/check-nsis-removes.py"], fakeFs({})), [], "a tree without the test");
});

test("planVerification: the offline tests' splitter and ci.yml run the test of CI's shards and their gate", () => {
  const fs = fakeFs({ [OFFLINE_SHARDS_TEST]: "" });
  const want = { name: "pill/scripts: offline-tests.sh", cwd: ".", cmd: `bash ${OFFLINE_SHARDS_TEST}`, keys: ["scripts:offline-tests"] };
  const planned = (files, tree = fs) => planVerification(files, tree).filter((s) => s.name === want.name);
  for (const file of ["pill/scripts/ci/offline-tests.sh", ".github/workflows/ci.yml", OFFLINE_SHARDS_TEST]) assert.deepEqual(planned([file]), [want], file);
  // Each is there: a file moved away would plan nothing, and say nothing.
  for (const path of [...OFFLINE_SHARDS_SURFACE, OFFLINE_SHARDS_TEST]) assert.ok(existsSync(new URL(`../../../${path}`, import.meta.url)), path);
  assert.deepEqual(planned([...OFFLINE_SHARDS_SURFACE, OFFLINE_SHARDS_TEST]), [want], "once");
  for (const file of [".github/workflows/release.yml", "pill/scripts/ci/apt-install.sh", "docs/ci.yml"]) assert.deepEqual(planned([file]), [], file);
  assert.deepEqual(planned([".github/workflows/ci.yml"], fakeFs({})), [], "a tree without the test");
});

test("planVerification: a change to pill-pdf-wasm, its prebuilt files or the toolchain pin runs its client-wasm-sources.sh --check (no build)", () => {
  const tree = {
    [PDF_WASM_SOURCES]: "",
    [PDF_WASM_SOURCES_TEST]: "",
    "pill/scripts/boat-rust-env.sh": "",
    "rust-toolchain.toml": "",
    "pill/Cargo.toml": "[workspace]\n",
    "pill/crates/pdf-wasm/Cargo.toml": '[workspace]\nresolver = "2"\n\n[package]\nname = "pill-pdf-wasm"\n',
    "pill/crates/hub/Cargo.toml": '[package]\nname = "pill-hub"\n',
    "pill/client/app/package.json": JSON.stringify({ scripts: { build: "vite build" } }),
  };
  const fs = fakeFs(tree);
  const want = {
    name: "pdf: prebuilt client wasm synced",
    cwd: "pill",
    cmd: "bash crates/pdf-wasm/scripts/client-wasm-sources.sh --check",
    keys: ["pdf:wasm-sources"],
  };
  for (const file of [
    "pill/crates/pdf-wasm/src/api.rs",
    "pill/crates/pdf-wasm/assets/cmaps.bin",
    "pill/crates/pdf-wasm/assets/NOTES.md",
    "pill/crates/pdf-wasm/Cargo.toml",
    "pill/crates/pdf-wasm/Cargo.lock",
    "pill/crates/pdf-wasm/build.rs",
    "rust-toolchain.toml",
    PDF_WASM_SOURCES,
    "pill/crates/pdf-wasm/scripts/sync-client-wasm.sh",
    "pill/crates/pdf-wasm/scripts/verify.sh",
    "pill/crates/pdf-wasm/tests/node_smoke.mjs",
    `${PDF_WASM_PREBUILT}pill_pdf_wasm_bg.wasm`,
    `${PDF_WASM_PREBUILT}pill_pdf_wasm.js`,
    `${PDF_WASM_PREBUILT}pill_pdf_wasm.d.ts`,
    `${PDF_WASM_PREBUILT}SHA256SUMS`,
    `${PDF_WASM_PREBUILT}SOURCES`,
    `${PDF_WASM_PREBUILT}fonts/Inter-Regular.ttf.z`,
  ]) {
    assert.ok(touchesPdfWasm([file]), file);
    assert.ok(touchesPdfWasm(["docs/x.md", file]), `${file}, beside another`);
    assert.deepEqual(planVerification([file], fs).filter((s) => s.name === want.name), [want], file);
  }
  for (const file of [
    "pill/crates/pdf-wasm/CONTRACT.md",
    "pill/crates/pdf-wasm/.gitignore",
    "pill/client/app/src/deliverables/pdf/pdfEditSession.ts",
    "pill/crates/pdf-wasmx/src/lib.rs",
    "pill/Cargo.toml", // the crate is a workspace of its own
    "pill/Cargo.lock",
    "pill/crates/hub/src/board.rs",
    "docs/x.md",
  ]) {
    assert.ok(!touchesPdfWasm([file]), file);
    assert.ok(!planVerification([file], fs).some((s) => s.name === want.name), file);
  }
  assert.ok(!touchesPdfWasm([]));

  // The check's own change runs its test too, its own test alone (unchanged script) as any scripts test.
  const testStep = "pill/scripts: pdf-wasm-sources.sh";
  const own = planVerification([PDF_WASM_SOURCES], fs);
  assert.deepEqual(own.filter((s) => s.name === testStep).map((s) => [s.cwd, s.cmd]), [[".", "bash pill/scripts/tests/pdf-wasm-sources.sh"]]);
  assert.equal(planVerification([PDF_WASM_SOURCES, PDF_WASM_SOURCES_TEST], fs).filter((s) => s.name === testStep).length, 1, "once");
  assert.ok(!planVerification(["pill/crates/pdf-wasm/src/api.rs"], fs).some((s) => s.name === testStep));
  // A tree without the script (an older main) plans nothing for it.
  const bare = fakeFs(Object.fromEntries(Object.entries(tree).filter(([p]) => p !== PDF_WASM_SOURCES)));
  assert.ok(!planVerification(["pill/crates/pdf-wasm/src/api.rs", `${PDF_WASM_PREBUILT}SHA256SUMS`], bare).some((s) => s.name === want.name));

  // Lane A: a prebuilt-only change is checked, and no Rust is compiled for it.
  const laneA = planVerification([`${PDF_WASM_PREBUILT}pill_pdf_wasm_bg.wasm`], fs, { lane: "A" });
  assert.deepEqual(laneA.filter((s) => s.name === want.name), [want]);
  assert.deepEqual(laneA.filter((s) => s.name.startsWith("rust:") || s.keys.some((k) => k.startsWith("rust:")) || /cargo/.test(s.cmd)), []);

  // Warm: with the app's build, beside the crate's own clippy and tests.
  const both = planVerification(["pill/crates/pdf-wasm/src/api.rs", `${PDF_WASM_PREBUILT}pill_pdf_wasm_bg.wasm`], fs);
  const groups = (group) => warmEntries(both).filter((e) => e.group === group).map((e) => e.name);
  assert.deepEqual(groups("rust"), ["rust: clippy pill-pdf-wasm", "rust: tests pill-pdf-wasm"]);
  for (const name of [want.name, "pill/client/app: build"]) assert.ok(groups("other").includes(name), `${name} in ${groups("other").join(", ")}`);
});

test("planVerification: a change to pill-pdf-wasm or its prebuilt files checks its fonts against their publishers' sha256s", () => {
  const want = { name: "pdf: fonts are their publishers'", cwd: ".", cmd: "python3 -I pill/crates/pdf-wasm/scripts/pack-assets.py --check", keys: ["pdf:font-pins"] };
  const fs = fakeFs({ [PDF_FONT_PINS]: "", "pill/crates/pdf-wasm/Cargo.toml": '[workspace]\n\n[package]\nname = "pill-pdf-wasm"\n' });
  for (const file of [PDF_FONT_PINS, "pill/crates/pdf-wasm/assets/stamp-fonts/Carlito-Bold.ttf.z", "pill/crates/pdf-wasm/assets/LICENSE-Vazirmatn.txt", `${PDF_WASM_PREBUILT}SHA256SUMS`]) {
    assert.deepEqual(planVerification([file], fs).filter((s) => s.name === want.name), [want], file);
  }
  assert.ok(!planVerification(["pill/client/app/src/main.tsx", "docs/x.md"], fs).some((s) => s.name === want.name));
  assert.ok(!planVerification([`${PDF_WASM_PREBUILT}SHA256SUMS`], fakeFs({})).some((s) => s.name === want.name), "a tree without the script");
});

test("planVerification: a change to the app's companion font or to what makes it builds it again", () => {
  const want = { name: "client: the companion font is what its script builds", cwd: ".", cmd: "bash pill/scripts/ci/companion-font.sh", keys: ["client:companion-font"] };
  const fs = fakeFs({ [COMPANION_FONT]: "" });
  const fonts = "pill/client/app/public/fonts";
  const tools = "pill/client/app/tools/fonts";
  const made = [COMPANION_FONT, "pill/scripts/ci/setup-uv.sh", `${tools}/instrument-companion.py`, `${tools}/instrument-companion.requirements.txt`, `${fonts}/InstrumentSans-companion.woff2`, `${fonts}/InstrumentSans-latin.woff2`];
  for (const file of made) {
    assert.ok(existsSync(new URL(`../../../${file}`, import.meta.url)), `${file} is no longer there`);
    assert.ok(touchesCompanionFont([file]), file);
    for (const lane of [undefined, "A"]) assert.deepEqual(planVerification([file], fs, { lane }).filter((s) => s.name === want.name), [want], `${file} (lane ${lane})`);
  }
  assert.equal(planVerification(made, fs).filter((s) => s.name === want.name).length, 1, "once");
  for (const file of [`${fonts}/Inter-latin.woff2`, `${tools}/instrument-view-signs.py`, `${tools}/newsreader-metrics.py`, "pill/client/app/test/instrument-companion-browser.test.mjs", "pill/scripts/ci/apt-install.sh"]) {
    assert.ok(!touchesCompanionFont([file]), file);
  }
  assert.ok(!planVerification([`${tools}/instrument-companion.py`], fakeFs({})).some((s) => s.name === want.name), "a tree without the script");
});

test("planVerification: a change to the client's bundled licences or to what they are copies of checks one against the other", async () => {
  const want = { name: "client: bundled licences match their sources", cwd: ".", cmd: "node pill/scripts/client-licenses.mjs --check", keys: ["client:licenses"] };
  const fs = fakeFs({ [CLIENT_LICENSES]: "" });
  // Every file the script reads, by its own list: a new source it learns of must plan the check too.
  const { copies, LICENSES_DIR, STANDARD_TEXTS } = await import("../client-licenses.mjs");
  const sources = [...copies().values()].flat();
  assert.ok(sources.includes("THIRD_PARTY_NOTICES.md") && sources.includes("NOTICE"));
  for (const file of [CLIENT_LICENSES, ...sources, ...[...copies().keys(), ...Object.keys(STANDARD_TEXTS)].map((n) => `${LICENSES_DIR}/${n}`)]) {
    assert.ok(touchesClientLicenses([file]), file);
    assert.deepEqual(planVerification([file], fs).filter((s) => s.name === want.name), [want], file);
  }
  for (const file of ["LICENSE", "pill/client/app/public/fonts/Inter-latin.woff2", "pill/crates/pdf-wasm/assets/SOURCES.txt", "pill/packaging/cua-driver.THIRD_PARTY_NOTICES.md", "docs/NOTICE"]) {
    assert.ok(!touchesClientLicenses([file]), file);
  }
  assert.ok(!planVerification(["NOTICE"], fakeFs({})).some((s) => s.name === want.name), "a tree without the script");
});

test("planVerification: a change to the web app's side of the mobile bridge is held to the apps", () => {
  const want = { name: "mobile web UI: the bridge of the apps it is offered to", cwd: ".", cmd: "node pill/scripts/check-mobile-ota-compat.mjs", keys: ["mobile-ota-compat"] };
  const fs = fakeFs({ [MOBILE_OTA_COMPAT]: "", "pill/mobile/package.json": JSON.stringify({ scripts: { test: "x", "test:vectors": "x" } }) });
  const planned = (files, tree = fs) => planVerification(files, tree).filter((s) => s.name === want.name);
  for (const file of ["pill/client/app/src/platform/native.ts", "pill/client/app/src/files/New.tsx", "pill/client/sync/src/plainWay.ts", MOBILE_OTA_COMPAT]) assert.deepEqual(planned([file]), [want], file);
  for (const file of ["pill/client/app/src/platform/platform.test.mjs", "pill/client/app/src/x.css", "pill/client/app/test/x.mjs", "pill/crates/hub/src/x.rs"]) assert.deepEqual(planned([file]), [], file);
  assert.deepEqual(planned(["pill/client/app/src/platform/native.ts"], fakeFs({})), [], "a tree without it");
});

test("planVerification: what the web app does in an older mobile app is run again when either side of the bridge changes", () => {
  const { pkg, test: path } = MOBILE_OLD_APP;
  const tree = {
    [MOBILE_OTA_COMPAT]: "",
    [`${pkg}/${path}`]: "",
    [`${pkg}/package.json`]: JSON.stringify({ scripts: { build: "x" } }),
    "pill/mobile/package.json": JSON.stringify({ scripts: { test: "x", "test:vectors": "x" } }),
  };
  const [guard, older] = ["mobile web UI: the bridge of the apps it is offered to", "mobile web UI: in an app older than it"];
  const planned = (files, fs = fakeFs(tree)) => planVerification(files, fs).filter((s) => s.name === guard || s.name === older);
  for (const file of [
    `${pkg}/src/platform/native.ts`, `${pkg}/src/platform/index.ts`, `${pkg}/src/platform/New.ts`, `${pkg}/src/files/relayStream.ts`, `${pkg}/src/i18n/t.ts`, `${pkg}/src/shell/mobileOtaBoot.ts`, `${pkg}/src/shell/mobileOtaLogic.ts`,
    "pill/client/sync/src/plainWay.ts",
    `${pkg}/${path}`, `${pkg}/test/ts.mjs`, `${pkg}/tools/list-unit-tests.mjs`, `${pkg}/tools/run-directly.mjs`,
    "pill/mobile/bridge-contract.json", "pill/mobile/ota-compat.json", "pill/mobile/native-shells.json", "pill/mobile/scripts/swift-source.mjs", "pill/mobile/scripts/kotlin-source.mjs", MOBILE_OTA_COMPAT,
  ]) {
    const steps = planned([file]);
    assert.deepEqual(steps.map((s) => s.name).sort(), [older, guard].sort(), file);
    const step = steps.find((s) => s.name === older);
    assert.deepEqual([step.cwd, step.cmd, step.pkg, step.keys], [pkg, `node --test ${path}`, pkg, [`js:${pkg}`]], file);
    assert.ok(step.prepPkgs.includes(pkg), file);
  }
  for (const file of [`${pkg}/src/platform/platform.test.mjs`, `${pkg}/src/thread/x.tsx`, "pill/client/sync/src/client.ts", "pill/client/sync/src/plainWay.test.ts", "pill/mobile/README.md", "pill/mobile/ios/a.swift"]) assert.ok(!planned([file]).some((s) => s.name === older), file);
  // Every file the guard and the test read these by is one of those above.
  const root = resolve(dirname(fileURLToPath(import.meta.url)), "../../..");
  const guardSrc = readFileSync(resolve(root, MOBILE_OTA_COMPAT), "utf8");
  const imports = [...guardSrc.matchAll(/^import .* from "(\.[^"]+)";$/gm)].map((m) => resolve(root, dirname(MOBILE_OTA_COMPAT), m[1]).slice(root.length + 1));
  assert.ok(imports.length >= 4, imports.join());
  for (const file of imports) assert.match(file, MOBILE_OLD_APP.by, file);
  // And every module the test loads the web app by, with all they load in turn: not past the language's own store, which
  // `test/ts.mjs` stands in for (LOCALE_STORE).
  const loaded = new Set();
  const load = (at) => {
    if (loaded.has(at)) return;
    loaded.add(at);
    if (at === `${pkg}/src/i18n/store.ts`) return;
    for (const [, spec] of readFileSync(resolve(root, at), "utf8").matchAll(/^(?:import|export)\s+(?!type\b)[^;"]*?from "(\.[^"]+)";/gm)) {
      const path = resolve(root, dirname(at), spec.replace(/\.js$/, "")).slice(root.length + 1);
      load([`${path}.ts`, `${path}/index.ts`].find((p) => existsSync(resolve(root, p))) ?? assert.fail(`${at}: ${spec}`));
    }
  };
  const [, list] = /await loadMany\(\[([^\]]+)\]/.exec(readFileSync(resolve(root, pkg, path), "utf8"));
  for (const [, name] of list.matchAll(/"([^"]+)"/g)) load(`${pkg}/src/${name}.ts`);
  assert.ok(loaded.has("pill/client/sync/src/plainWay.ts") && loaded.size >= 10, [...loaded].join());
  for (const file of loaded) assert.match(file, MOBILE_OLD_APP.by, file);
  assert.deepEqual(planned([`${pkg}/src/platform/native.ts`], fakeFs({ [`${pkg}/package.json`]: "{}" })), [], "a tree without either");
});

/** The icon audit's own detector: what it calls a drawing, and where it looks. */
const DRAWINGS = resolve(dirname(fileURLToPath(import.meta.url)), "../../../assets/brand/icon-system/tools/drawings.mjs");

test("touchesBrandIcons: hub and node code that draws in any way the icon audit rejects plans the gate, one case a kind", () => {
  const hub = "pill/crates/hub/src/new_page";
  const cases = [
    ["arrow", `${hub}.rs`, 'const CSS: &str = ".more::after { border-right: 2px solid; border-bottom: 2px solid; transform: rotate(45deg) }";', "a chevron"],
    ["arrow", `${hub}.rs`, 'const CSS: &str = ".tip { width: 0; height: 0; border: 4px solid transparent; border-top-color: red }";', "a triangle"],
    ["arrow", `${hub}.rs`, 'format!(".m {{ border-right: 2px solid; border-bottom: 2px solid }} .m {{ transform: rotate(45deg) }}")', "a chevron over two rules, in a format!"],
    ["css", `${hub}.rs`, "const CSS: &str = \".x { mask: url('data:image/svg+xml,%3Cg/%3E') }\";"],
    ["element", `${hub}.rs`, 'const JS: &str = r#"document.createElementNS(NS, "path")"#;'],
    ["markup", `${hub}.rs`, 'const TICK: &str = r#"`<path d="M4 12"/>`"#;'],
    ["shape", "pill/crates/node/src/new_page.rs", 'const TICK: &str = "M4 12l5 5L20 6";'],
    ["svg", "pill/crates/node/src/new_page.rs", 'const MARK: &str = r#"<svg width="8"><use href="x"/></svg>"#;'],
    ["symbol", `${hub}.rs`, 'const SHEET: &str = r#"<symbol id="i-x"><g/></symbol>"#;'],
    ["typed", `${hub}.html`, "<button>\u203a</button>"],
    ["file", `${hub}.svg`, "<svg/>"],
  ];
  for (const [kind, file, text, what = kind] of cases) {
    if (kind !== "file") assert.ok(drawingsIn(file, text).some((d) => d.kind === kind), `${what}: the audit calls it ${kind}`);
    assert.equal(touchesBrandIcons([file], fakeFs({ [file]: text })), true, what);
  }
  // Every kind the detector has, by its own source: a new one needs its case here.
  const kinds = [...readFileSync(DRAWINGS, "utf8").matchAll(/\b(?:add\(|kind: )"([a-z]+)"/g)].map((m) => m[1]);
  assert.deepEqual([...new Set(cases.map(([kind]) => kind))].sort(), [...new Set(kinds)].sort());
  // Nothing drawn, though it speaks of drawings: no gate.
  for (const text of ["// an <svg> with a viewBox\nfn plain() {}", 'const CSS: &str = ".row { border-bottom: 1px solid }";', '#[cfg(test)]\nmod tests {\n const X: &str = "<svg><g/></svg>";\n}']) {
    assert.equal(touchesBrandIcons([`${hub}.rs`], fakeFs({ [`${hub}.rs`]: `fn a() {}\n${text}` })), false, text);
  }
});

test("planVerification: a change to anything the brand icon gate reads runs it, whole", () => {
  const want = { name: "brand icons: every icon and mark as its master", cwd: ".", cmd: "node pill/scripts/check-brand-icons.mjs", keys: ["brand-icons"] };
  const templates = "pill/crates/hub/src/cards/templates.rs";
  const fs = fakeFs({
    [BRAND_ICONS]: "",
    [BRAND_ICONS_OUTSIDE]: JSON.stringify({ file: templates }),
    [templates]: "fn plain() {}",
    "pill/crates/node/src/page.rs": 'const MARK: &str = r#"<svg viewBox="0 0 1 1">"#;',
    "pill/crates/hub/src/board.rs": "fn board() {}",
  });
  const planned = (file, tree = fs) => planVerification([file], tree).filter((s) => s.name === want.name);
  for (const file of [
    "assets/brand/icon-system/ui/home.svg",
    "assets/brand/icon-system/tools/audit-icons.mjs",
    "pill/client/app/src/design/sprite.svg",
    "pill/client/app/src/thread/Gone.tsx",
    "pill/mobile/widgets-brand/x.svg",
    "pill/desktop/ui/index.html",
    "pill/plugins/integrations/exa/icon.svg",
    "pill/crates/hub/src/in_app.rs",
    "pill/crates/hub/stock_views/accounting/close_board/index.html",
    "pill/crates/release-sign/src/pages.rs",
    "pill/scripts/audit-integrations.mjs",
    BRAND_ICONS,
    "pill/crates/node/src/page.rs", // draws
    templates, // drew: its entry in the inventory may be stale now
  ]) {
    assert.deepEqual(planned(file), [want], file);
  }
  for (const file of ["docs/x.md", "pill/crates/hub/src/board.rs", "pill/crates/hub/src/deleted.rs", "pill/crates/proto/src/wiki.rs", "pill/scripts/pill-deploy", "pill/client/sync/src/x.ts"]) {
    assert.deepEqual(planned(file), [], file);
  }
  assert.deepEqual(planned("assets/brand/icon-system/ui/home.svg", fakeFs({})), [], "a tree without the gate");

  // Every place the icon system looks for drawings in, by its own list: a new one there must plan the gate too.
  const list = /^const PLACES = \[(.*)\];$/m.exec(readFileSync(DRAWINGS, "utf8"))[1];
  const places = [...list.matchAll(/["`]([^"`]+)["`]/g)].map((m) => m[1].replace("${APP}", "pill/client/app"));
  assert.ok(places.length >= 9, list);
  for (const place of places) {
    const file = /\.\w+$/.test(place) ? place : `${place}/new.html`;
    assert.ok(touchesBrandIcons([file], { readText: (p) => (p === file ? "<svg></svg>" : null) }), file);
  }
});

test("planVerification: a file outside pill/scripts that its node tests load, by a static or a dynamic import, or run as a program, runs them", async () => {
  const root = resolve(dirname(fileURLToPath(import.meta.url)), "../../..");
  if (!existsSync(join(root, "pill/client/app/package.json"))) return; // not run from a pill checkout
  const { importSpecifiers, lex } = await import("../../client/app/tools/list-unit-tests.mjs");
  // The programs outside pill/scripts a test runs, which no import tells: named here, by the test and its words for it.
  const spawned = [{ by: "pill/scripts/tests/green-main-watch.test.mjs", words: 'spawnSync(process.execPath, ["tools/run-tests.mjs"', file: "pill/client/app/tools/run-tests.mjs" }];
  for (const { by, words, file } of spawned) assert.ok(readFileSync(join(root, by), "utf8").includes(words), `${by} no longer runs ${file}: take it out here`);
  // From each test and each such program, through every file it imports.
  const nodeTests = readdirSync(join(root, "pill/scripts/tests")).filter((n) => n.endsWith(".test.mjs")).map((n) => `pill/scripts/tests/${n}`);
  const loaded = new Set([...nodeTests, ...spawned.map((s) => s.file)]);
  for (const file of loaded) {
    const { code, literals } = lex(readFileSync(join(root, file), "utf8"));
    assert.doesNotMatch(code, /(?:^|[^\w$.])import\s*\(\s*(?!"@L\d+@"\s*\))/, `${file}: import() a path written out in full, or this test cannot follow it`);
    for (const spec of importSpecifiers(code, literals)) {
      if (spec.startsWith(".")) loaded.add(relative(root, resolve(root, dirname(file), spec)).replaceAll("\\", "/"));
    }
  }
  assert.ok(loaded.has("pill/scripts/pill-merge-train.mjs"), [...loaded].join());
  assert.deepEqual([...loaded].filter((f) => !f.startsWith("pill/scripts/")).sort(), [...SCRIPT_TESTS_IMPORT].sort(), "SCRIPT_TESTS_IMPORT is what they load or run");

  const step = "pill/scripts: node tests";
  for (const file of SCRIPT_TESTS_IMPORT) {
    const planned = planVerification([file], treeFs(root)).find((s) => s.name === step);
    assert.ok(planned && nodeTests.every((n) => planned.cmd.includes(n)), file);
  }
  const fs = fakeFs({ "pill/scripts/tests/pill-merge-train.test.mjs": "", [BRAND_ICONS]: "" });
  const names = (file) => planVerification([file], fs).map((s) => s.name);
  assert.deepEqual(names(BRAND_DRAWINGS), ["brand icons: every icon and mark as its master", step]);
  const watcher = fakeFs({ "pill/scripts/tests/green-main-watch.test.mjs": "" });
  for (const tool of ["run-tests", "test-shard"]) {
    const planned = planVerification([`pill/client/app/tools/${tool}.mjs`], watcher).find((s) => s.name === step);
    assert.match(planned?.cmd ?? "", /green-main-watch\.test\.mjs/, `${tool}.mjs alone plans the watcher's tests`);
  }
  assert.deepEqual(names("assets/brand/icon-system/tools/audit-icons.mjs"), ["brand icons: every icon and mark as its master"], "a tool none of them loads");
});

test("planVerification: a change to pill-deploy, macos-sign.sh, boat-rust-env.sh, the entitlements, install.mjs or the suite runs pill-deploy.test.mjs", () => {
  const tree = {
    [PILL_DEPLOY_TEST]: "",
    "pill/e2e/lib/install.mjs": "",
    "pill/e2e/test/args.test.mjs": "",
    "pill/scripts/pill-deploy": "",
    "pill/scripts/macos-sign.sh": "",
    "pill/scripts/boat-rust-env.sh": "",
    "pill/scripts/make-macos-node-app.sh": "",
    "pill/scripts/tests/pill-merge-train.test.mjs": "",
    "pill/Cargo.toml": "[workspace]\n",
    "pill/crates/node/Cargo.toml": '[workspace]\n\n[package]\nname = "pill-node"\n',
    "pill/crates/node/pill-node.entitlements": "",
  };
  const fs = fakeFs(tree);
  const want = "PILL_DEPLOY_TEST_STRICT=1 node --test --test-concurrency=1 --test-timeout=300000 pill/e2e/test/pill-deploy.test.mjs";
  for (const file of ["pill/scripts/pill-deploy", "pill/scripts/macos-sign.sh", "pill/crates/node/pill-node.entitlements", PILL_DEPLOY_TEST, "pill/scripts/boat-rust-env.sh", "pill/e2e/lib/install.mjs"]) {
    assert.ok(PILL_DEPLOY_SURFACE.includes(file), file);
    const steps = planVerification([file], fs);
    assert.deepEqual(steps.map((s) => s.name), ["pill/e2e: pill-deploy.test.mjs"], file);
    assert.equal(steps[0].cmd, want);
    assert.equal(steps[0].cwd, ".");
    assert.deepEqual(steps[0].keys, ["e2e:pill-deploy"]);
  }

  const both = planVerification(["pill/scripts/pill-deploy", "pill/scripts/macos-sign.sh", "pill/scripts/pill-merge-train.mjs"], fs);
  assert.deepEqual(both.map((s) => s.name), ["pill/scripts: node tests", "pill/e2e: pill-deploy.test.mjs"], "planned once beside the scripts' own tests");

  for (const file of ["pill/scripts/make-macos-node-app.sh", "pill/e2e/test/args.test.mjs", "pill/crates/node/src/main.rs"]) {
    assert.ok(!planVerification([file], fs).some((s) => s.name.startsWith("pill/e2e")), `${file} does not run it`);
  }
  const { [PILL_DEPLOY_TEST]: _t, ...noSuite } = tree;
  assert.deepEqual(planVerification(["pill/scripts/pill-deploy"], fakeFs(noSuite)), [], "a tree without the suite plans nothing for it");
});

test("planVerification: pill-dictation-worker's entitlements, or macos-sign.sh, run the signing scripts' test, once, and no crate's", () => {
  const plist = "pill/crates/dictation-worker/pill-dictation-worker.entitlements";
  const tree = {
    [SIGN_MACOS_TEST]: "",
    [plist]: "",
    "pill/scripts/macos-sign.sh": "",
    "pill/scripts/sign-macos-tarballs.sh": "",
    "pill/Cargo.toml": "[workspace]\n",
    "pill/crates/dictation-worker/Cargo.toml": '[package]\nname = "pill-dictation-worker"\n',
  };
  const fs = fakeFs(tree);
  for (const file of [plist, "pill/scripts/macos-sign.sh"]) assert.ok(SIGN_MACOS_SURFACE.includes(file), file);
  for (const files of [[plist], ["pill/scripts/macos-sign.sh"], [plist, "pill/scripts/macos-sign.sh", "pill/scripts/sign-macos-tarballs.sh"]]) {
    const steps = planVerification(files, fs);
    assert.deepEqual(steps.map((s) => [s.name, s.cmd, s.cwd]), [["pill/scripts: sign-macos-tarballs.sh", "bash pill/scripts/tests/sign-macos-tarballs.sh", "."]], files.join(" "));
    assert.deepEqual(steps[0].keys, ["scripts:sign-macos-tarballs"]);
  }
  const { [SIGN_MACOS_TEST]: _t, ...noTest } = tree;
  assert.deepEqual(planVerification([plist], fakeFs(noTest)), [], "a tree without the test plans nothing for it");
  const root = resolve(dirname(fileURLToPath(import.meta.url)), "../../..");
  for (const file of [SIGN_MACOS_TEST, ...SIGN_MACOS_SURFACE]) assert.ok(existsSync(resolve(root, file)), file);
});

test("planVerification: check-macos-signatures.sh, or a plist the entitlements check's test holds to its keys, runs that test, and the signing scripts' for what they sign, once each, and no crate's", () => {
  const signed = [
    "pill/scripts/check-macos-signatures.sh",
    "pill/crates/node/vm/krun/pill-vm-krun.entitlements",
    "pill/crates/node/vm/darwin/pill-vm-darwin.entitlements",
    "pill/packaging/cua-driver.entitlements",
    "pill/crates/node/pill-node.entitlements",
    "pill/crates/dictation-worker/pill-dictation-worker.entitlements",
  ];
  const apps = ["pill/desktop/Pill.entitlements", "pill/mobile/ios/App/App/App.entitlements"];
  const surface = [...signed, ...apps];
  assert.deepEqual([...ENTITLEMENTS_SURFACE], surface);
  assert.deepEqual([...SIGN_MACOS_SURFACE], ["pill/scripts/macos-sign.sh", ...signed]);
  const tree = {
    [ENTITLEMENTS_TEST]: "",
    [SIGN_MACOS_TEST]: "",
    "pill/scripts/check-macos-entitlements.sh": "",
    "pill/Cargo.toml": "[workspace]\n",
    "pill/crates/node/Cargo.toml": '[workspace]\n\n[package]\nname = "pill-node"\n',
    "pill/crates/dictation-worker/Cargo.toml": '[package]\nname = "pill-dictation-worker"\n',
    ...Object.fromEntries(surface.map((file) => [file, ""])),
  };
  const fs = fakeFs(tree);
  const signing = ["pill/scripts: sign-macos-tarballs.sh", "bash pill/scripts/tests/sign-macos-tarballs.sh", ".", ["scripts:sign-macos-tarballs"]];
  const entitlements = ["pill/scripts: check-macos-entitlements.sh", "bash pill/scripts/tests/check-macos-entitlements.sh", ".", ["scripts:check-macos-entitlements"]];
  const plan = (files, at = fs) => planVerification(files, at).map((s) => [s.name, s.cmd, s.cwd, s.keys]);
  for (const files of [...signed.map((file) => [file]), signed, surface]) assert.deepEqual(plan(files), [signing, entitlements], files.join(" "));
  for (const files of [...apps.map((file) => [file]), apps]) assert.deepEqual(plan(files), [entitlements], files.join(" "));
  assert.deepEqual(plan(["pill/scripts/check-macos-entitlements.sh"]), [entitlements], "the script itself, by its name");
  assert.deepEqual(plan(["pill/scripts/check-macos-entitlements.sh", ...surface]), [entitlements, signing], "planned once beside it");
  const { [ENTITLEMENTS_TEST]: _t, ...noTest } = tree;
  assert.deepEqual(plan(surface, fakeFs(noTest)), [signing], "a tree without the test plans nothing for it");
  const root = resolve(dirname(fileURLToPath(import.meta.url)), "../../..");
  for (const file of [ENTITLEMENTS_TEST, ...surface]) assert.ok(existsSync(resolve(root, file)), file);
  const held = /^for n in (.+); do$/m.exec(readFileSync(resolve(root, ENTITLEMENTS_TEST), "utf8"))[1].split(" ").map((n) => `${n.split(":")[0]}.entitlements`);
  assert.deepEqual(surface.filter((file) => file.endsWith(".entitlements")).map((file) => file.split("/").pop()).sort(), held.sort(), "every plist the test holds to its keys");
});

test("planVerification: the desktop's Chinese alone runs the phones' check of it, and never beside all of theirs", () => {
  const root = resolve(dirname(fileURLToPath(import.meta.url)), "../../..");
  const tree = { [`${MOBILE_PKG}/package.json`]: JSON.stringify({ scripts: { test: "node --test scripts/*.test.mjs" } }), [`${MOBILE_PKG}/${NATIVE_I18N.test}`]: "" };
  const fs = fakeFs(tree);
  const ours = (files, at = fs) => planVerification(files, at).filter((s) => s.keys?.includes(`mobile:${MOBILE_PKG}`));
  const want = { name: "pill/mobile: the desktop's Chinese as the phones say it", cwd: "pill/mobile", cmd: "node --test scripts/native-i18n.test.mjs", keys: ["mobile:pill/mobile"] };
  const said = ["pill/desktop/chinese/tauri.macos.json", "pill/desktop/chinese/tauri.windows.json", "pill/desktop/macos/zh-Hans.lproj/InfoPlist.strings", "pill/desktop/windows/TradChinese.nsh", "pill/desktop/src/i18n.rs", "pill/desktop/src/oauth_capture.rs"];
  for (const file of said) assert.deepEqual(ours([file]), [want], file);
  assert.deepEqual(ours(said), [want], "once");
  assert.deepEqual(ours([said[0], "pill/mobile/capacitor.config.ts"]).map((s) => s.name), ["pill/mobile: static checks"], "all of theirs have it");
  for (const file of ["pill/desktop/src/main.rs", "pill/desktop/tauri.conf.json", "pill/desktop/windows/installer-hooks.nsh", "pill/desktop/src/i18n.rs.md"]) assert.deepEqual(ours([file]), [], file);
  assert.deepEqual(ours(said, fakeFs({})), [], "a tree without the check");
  // The real check reads every desktop file it is planned for by name, and needs no node_modules.
  const real = readFileSync(join(root, MOBILE_PKG, NATIVE_I18N.test), "utf8");
  const reads = [...real.matchAll(/read\("\.\.\/(desktop\/[^"]+)"\)/g)].map((m) => `pill/${m[1]}`);
  assert.ok(reads.length >= 2 && reads.every((f) => NATIVE_I18N.by.test(f)), reads.join());
  for (const [, from] of real.matchAll(/^import .* from "([^"]+)";$/gm)) assert.match(from, /^(?:node:|\.)/, from);
});

test("planVerification: a file outside pill/mobile that its checks read runs those checks, on every lane, and never beside all of them", () => {
  const names = MOBILE_OUTSIDE_READS.map(([name]) => `scripts/${name}.test.mjs`);
  const tree = { [`${MOBILE_PKG}/package.json`]: JSON.stringify({ scripts: { test: "node --test 'scripts/*.test.mjs'" } }), ...Object.fromEntries(names.map((n) => [`${MOBILE_PKG}/${n}`, ""])) };
  const fs = fakeFs(tree);
  const ours = (files, at = fs, plan = {}) => planVerification(files, at, plan).filter((s) => s.keys?.includes(`mobile:${MOBILE_PKG}`));
  const step = (...tests) => ({
    name: `pill/mobile: checks that read what changed (${tests.length})`, cwd: "pill/mobile", cmd: `node --test ${tests.map((n) => `scripts/${n}.test.mjs`).join(" ")}`,
    pkg: "pill/mobile", forceCi: false, prepPkgs: ["pill/mobile"], keys: ["mobile:pill/mobile"],
  });
  for (const [file, ...tests] of [
    ["pill/desktop/src/oauth_capture.rs", "oauth-capture-contract"],
    ["pill/desktop/src/offstage.rs", "offstage-contract"],
    ["pill/client/app/src/deliverables/library/nativeStage.ts", "offstage-contract"],
    ["pill/desktop/src/notify.rs", "quick-reply-contract"],
    ["pill/desktop/src/notify/macos.rs", "quick-reply-contract"],
    ["pill/desktop/Info.plist", "transport-rules"],
    ["pill/client/app/src/platform/quickReply.ts", "quick-reply-contract"],
    ["pill/client/app/src/files/download.ts", "file-save-contract"],
    ["pill/client/app/src/thread/RichEditor.tsx", "share-intents-contract"],
    ["pill/client/app/src/platform/native.ts", "clipboard-contract", "file-save-contract", "oauth-capture-contract", "offstage-contract", "ota-compat-guard", "quick-reply-contract", "review-contract", "selection-menu-contract", "share-intents-contract"],
    ["pill/crates/release/keys/root.json", "ota-contract", "store-hardening", "sync-web"],
    ["pill/client/app/public/licenses/NOTICE", "store-hardening"],
    ["fastlane/metadata/android/en-US/title.txt", "store-hardening"],
    ["fastlane/metadata/android/zh-CN/title.txt", "store-hardening"],
  ]) for (const lane of [undefined, "A", "B", "C", "C-leaf"]) assert.deepEqual(ours([file], fs, { lane }), [step(...tests)], `${file} (lane ${lane})`);
  assert.deepEqual(ours(["pill/desktop/Info.plist", "pill/desktop/src/notify.rs"]), [step("quick-reply-contract", "transport-rules")], "one step for them all");
  assert.deepEqual(ours(["pill/desktop/Info.plist", "pill/mobile/capacitor.config.ts"]).map((s) => s.name), ["pill/mobile: static checks"], "all of them have it");
  // Beside the desktop's Chinese, whose own step has the other check of the page.
  assert.deepEqual(ours(["pill/desktop/src/oauth_capture.rs"], fakeFs({ ...tree, [`${MOBILE_PKG}/${NATIVE_I18N.test}`]: "" })).map((s) => s.cmd), ["node --test scripts/native-i18n.test.mjs", "node --test scripts/oauth-capture-contract.test.mjs"]);
  // The rest of the web client and the desktop plan none: a path is exact, a folder what is in it.
  for (const file of ["pill/client/app/src/thread/blocks.ts", "pill/client/app/src/platform/native.tsx", "pill/desktop/src/main.rs", "pill/desktop/src/notify/linux.rs", "pill/crates/release/keys.rs", "docs/pill/desktop/Info.plist"]) {
    assert.deepEqual(mobileReadersOf([file]), [], file);
    assert.deepEqual(ours([file]), [], file);
  }
  assert.deepEqual(ours(["pill/desktop/Info.plist"], fakeFs({ [`${MOBILE_PKG}/package.json`]: "{}" })), [], "a tree without the check");
  assert.deepEqual(ours(["pill/desktop/Info.plist"], fakeFs({ [`${MOBILE_PKG}/scripts/transport-rules.test.mjs`]: "" })), [], "a tree without the package");
});

test("planVerification: a change to a mobile check plans MOBILE_READS_GUARD on its own, and an edit to its table overlaps it", () => {
  const fs = fakeFs({ [MOBILE_READS_GUARD.test]: "" });
  const guard = (files) => planVerification(files, fs).filter((s) => s.keys.includes("scripts:mobile-reads"));
  const want = { name: "pill/scripts: mobile reads drift guard", cwd: ".", cmd: "node --test --test-name-pattern='mobile reads drift guard' pill/scripts/tests/pill-merge-train.test.mjs", keys: ["scripts:mobile-reads"] };
  for (const file of ["pill/mobile/scripts/new.test.mjs", "pill/mobile/scripts/sync-web.mjs", "pill/mobile/scripts/publish-fdroid-repo.sh", "pill/mobile/fdroid/render-site.mjs"]) assert.deepEqual(guard([file]), [want], file);
  // And the modules outside pill/mobile whose imports it follows, where no other step has it.
  for (const file of MOBILE_READS_GUARD.modules) assert.deepEqual(guard([file]), [want], file);
  assert.deepEqual(guard([...MOBILE_READS_GUARD.modules, "pill/mobile/scripts/new.test.mjs"]), [want], "once");
  for (const file of ["pill/mobile/ios/App/App/MainViewController.swift", "pill/mobile/scripts/gen-icons.py", "pill/client/app/src/ui.tsx"]) assert.deepEqual(guard([file]), [], file);
  assert.deepEqual(guard(["pill/mobile/scripts/new.test.mjs", "pill/scripts/pill-merge-train.mjs"]), [], "in the scripts' node tests already");
  assert.deepEqual(planVerification(["pill/mobile/scripts/new.test.mjs"], fakeFs({})), [], "a tree without the guard");
  const check = planVerification(["pill/mobile/scripts/new.test.mjs"], fs);
  const table = planVerification(["pill/scripts/pill-merge-train.mjs"], fs);
  assert.equal(reverifyOverlap(check, table), "scripts:mobile-reads");
  assert.equal(reverifyOverlap(table, check), "scripts:mobile-reads");
  // As COMPILED_IN_GUARD's: the pattern runs the guard and nothing else (matching nothing, it would pass).
  const titles = [...readFileSync(fileURLToPath(import.meta.url), "utf8").matchAll(/^test\(\s*("(?:[^"\\\n]|\\.)*")\s*,/gm)].map((m) => JSON.parse(m[1]));
  assert.equal(titles.filter((t) => new RegExp(MOBILE_READS_GUARD.pattern).test(t)).length, 1);
  assert.ok(!new RegExp(MOBILE_READS_GUARD.pattern).test(GUARD_TITLE));
});

test("mobile reads drift guard: every file outside pill/mobile its static checks name is in MOBILE_OUTSIDE_READS, or left out by name", () => {
  const root = resolve(dirname(fileURLToPath(import.meta.url)), "../../..");
  if (!existsSync(join(root, MOBILE_PKG, "package.json"))) return; // not run from a pill checkout
  const tree = treeFs(root);
  const dir = `${MOBILE_PKG}/scripts`;
  const modules = new Set();
  const found = new Map(readdirSync(join(root, dir)).filter((n) => n.endsWith(".test.mjs")).map((n) => [n.slice(0, -".test.mjs".length), mobileOutsideReads(`${dir}/${n}`, root, modules)]));
  const total = [...found.values()].reduce((n, reads) => n + reads.size, 0);
  assert.ok(found.size > 15 && total > 50, `${found.size} checks name ${total} files outside pill/mobile: is it reading the tree?`);

  const covers = (path, file) => (path.endsWith("/") ? file.startsWith(path) : file === path);
  const planned = new Map(MOBILE_OUTSIDE_READS);
  const leftOut = (name, file) => MOBILE_READS_NOT_PLANNED.some(([n, path]) => n === name && (path === "*" || path === file));
  const missing = [...found].flatMap(([name, reads]) => [...reads]
    .filter((f) => !(planned.get(name) ?? []).some((p) => covers(p, f)) && !leftOut(name, f) && !(NATIVE_I18N.test === `scripts/${name}.test.mjs` && NATIVE_I18N.by.test(f)))
    .map((f) => `${name} -> ${f}`));
  assert.deepEqual(missing, [], "add these to MOBILE_OUTSIDE_READS (or, not worth planning, MOBILE_READS_NOT_PLANNED) in pill-merge-train.mjs");

  // No stale entry: each check is there once, each path in the tree, and still named: by the check, or for what it runs
  // or walks (no literal this scan resolves) by its last part in the check or in the F-Droid page's scripts.
  assert.equal(planned.size, MOBILE_OUTSIDE_READS.length, "one entry per check");
  for (const [name, paths] of MOBILE_OUTSIDE_READS) {
    assert.ok(found.has(name), `${name}.test.mjs is in the tree`);
    assert.equal(new Set(paths).size, paths.length, `${name}: one of each path`);
    const said = [`${dir}/${name}.test.mjs`, ...(name === "store-hardening" ? [`${MOBILE_PKG}/fdroid/render-site.mjs`, `${dir}/publish-fdroid-repo.sh`] : [])].map((f) => readFileSync(join(root, f), "utf8")).join("\n");
    for (const path of paths) {
      assert.ok(!path.startsWith(`${MOBILE_PKG}/`) && existsSync(join(root, path)), `${path} is in the tree, outside pill/mobile`);
      assert.ok([...found.get(name)].some((f) => covers(path, f)) || said.includes(path.replace(/\/$/, "").split("/").at(-1)), `${name} still reads ${path}`);
    }
  }
  for (const [name, path, why] of MOBILE_READS_NOT_PLANNED) {
    assert.ok(path === "*" ? found.get(name)?.size > 0 : found.get(name)?.has(path), `${name} still names ${path}`);
    assert.ok(why.length > 10, path);
  }
  // An import added to a module outside pill/mobile that they load changes what this finds: each plans this guard, alone
  // (MOBILE_READS_GUARD.modules, no stale one) or in the scripts' node tests.
  const plannedBy = (f) => planVerification([f], tree).flatMap((s) => s.keys);
  for (const f of modules) assert.ok(plannedBy(f).some((k) => k === "scripts:mobile-reads" || k === "scripts:node"), `add ${f} to MOBILE_READS_GUARD.modules in pill-merge-train.mjs`);
  for (const f of MOBILE_READS_GUARD.modules) assert.ok(modules.has(f), `no mobile check loads ${f}: take it out of MOBILE_READS_GUARD.modules`);
  // sprite-glyph is the brand icon gate's: it runs it, and is planned for every file the check reads.
  assert.ok(tree.readText("pill/scripts/check-brand-icons.mjs").includes("pill/mobile/scripts/sprite-glyph.test.mjs"));
  for (const f of found.get("sprite-glyph")) assert.ok(touchesBrandIcons([f], tree), f);
});

test("mobileOutsideReads: a read is found whatever its line's comments hold, one in a comment is none, and a tool's own imports count", (t) => {
  const root = mkdtempSync(join(tmpdir(), "pill-merge-train-reads-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const write = (file, text) => (mkdirSync(dirname(join(root, file)), { recursive: true }), writeFileSync(join(root, file), text));
  for (const f of ["desktop/Cargo.toml", "desktop/src/main.rs", "client/app/index.html"]) write(`pill/${f}`, "");
  write("pill/client/app/tools/deep.mjs", "");
  write("pill/client/app/tools/helper.mjs", 'import "./deep.mjs";\n');
  write("pill/scripts/tool.mjs", 'import {\n  help,\n} from "../client/app/tools/helper.mjs";\nread("../desktop/Cargo.toml");\n');
  const check = `${MOBILE_PKG}/scripts/x.test.mjs`;
  const reads = (text) => (write(check, text), [...mobileOutsideReads(check, root)].sort());
  const cargo = ["pill/desktop/Cargo.toml"];
  for (const line of [
    `/* the desktop's */ read("../desktop/Cargo.toml"); // it's`,
    `/* the desktop's */ read('../desktop/Cargo.toml'); // it's`,
    "/* the `desktop */ read(`../desktop/Cargo.toml`); // `",
    `/* 5" */ read("../desktop/Cargo.toml"); // 6"`,
    `assert.match(s, /it's/); read("../desktop/Cargo.toml"); // it's`,
    `const s = "// it's"; read("../desktop/Cargo.toml");`,
  ]) assert.deepEqual(reads(`${line}\n`), cargo, line);
  assert.deepEqual(reads('// read("../desktop/Cargo.toml")\n/* read("../client/app/index.html") */\n'), [], "commented out");
  // A template's start, up to its first `${`, is a folder; what follows a `${…}` is no path of its own.
  assert.deepEqual(reads('const at = `../desktop/${dir}/x`; read("src/main.rs");\n'), ["pill/desktop/src/main.rs"]);
  assert.deepEqual(reads("const at = `${dir}../desktop/Cargo.toml`;\n"), []);
  // What it imports from outside, and that in turn, but not what those read.
  assert.deepEqual(reads('const { x } = await import("../../client/app/tools/helper.mjs");\n'), ["pill/client/app/tools/deep.mjs", "pill/client/app/tools/helper.mjs"]);
  assert.deepEqual(reads('import { x } from "../../scripts/tool.mjs";\n'), ["pill/client/app/tools/deep.mjs", "pill/client/app/tools/helper.mjs", "pill/scripts/tool.mjs"]);
});

// The files outside pill/mobile that a mobile check names, with the modules of pill/mobile's it imports: every string
// in their code (no comment's) that is, from the package or its scripts/, a `../` path to a file; or, under a folder such
// a path names (and any folder named under that), a file. A template counts up to its first `${`, as a folder. Not a file pill/mobile has too, nor what
// is built (dist, node_modules). And what a module it imports from outside imports in turn, though not what that reads.
// A path worked out, or read by a program the check runs, is not seen. The modules from outside go in `outside` too.
function mobileOutsideReads(test, root, outside = new Set()) {
  const at = (p) => lstatSync(join(root, p), { throwIfNoEntry: false });
  const inside = (p) => p === MOBILE_PKG || p.startsWith(`${MOBILE_PKG}/`);
  const skipped = (p) => inside(p) || /(^|\/)(node_modules|dist)(\/|$)/.test(p);
  // Its strings, a template's up to its first `${` (what follows one is none), and the modules it imports.
  const scan = (file) => {
    const { code, literals } = lex(readFileSync(join(root, file), "utf8"));
    const strings = [...code.matchAll(/(`?)"@L(\d+)@"(\$\{)?/g)].flatMap(([, tick, n, cut]) => {
      const { kind, value } = literals[n];
      if (kind === "template" && !tick) return [];
      return kind === "template" && cut ? [value.replace(/[^/]*$/, "")] : [value];
    });
    const imports = importSpecifiers(code, literals).filter((from) => /^\.\.?\//.test(from)).map((from) => normPath(`${dirname(file)}/${from}`));
    return { file, strings, imports };
  };
  const modules = [];
  const out = new Set();
  const loaded = new Set();
  const enter = (file) => {
    if (loaded.has(file) || !at(file)?.isFile()) return;
    loaded.add(file);
    const module = scan(file);
    if (inside(file)) modules.push(module);
    else if (!skipped(file)) {
      out.add(file);
      outside.add(file);
    }
    for (const from of module.imports) enter(from);
  };
  enter(test);
  for (const { file, strings } of modules) {
    const said = new Set(strings.filter((s) => /^[\w./@-]+$/.test(s) && !s.startsWith("/")));
    const folders = new Set();
    const take = (path) => {
      if (skipped(path) || folders.has(path) || out.has(path)) return;
      const stat = path === "" ? null : at(path);
      if (path === "" || stat?.isDirectory()) folders.add(path);
      else if (stat?.isFile()) out.add(path);
    };
    for (const s of said) if (/^\.\.(\/|$)/.test(s)) for (const from of [MOBILE_PKG, dirname(file)]) take(normPath(`${from}/${s}`));
    // A Set's own iteration takes in the folders added on the way.
    for (const folder of folders) for (const s of said) if (!/^\.\.?(\/|$)/.test(s) && !at(`${MOBILE_PKG}/${s}`)) take(normPath(`${folder}/${s}`));
  }
  return out;
}

test("planVerification: any pill/mobile change but Markdown no check reads runs the mobile shell's static checks, as CI does (#26759 P3-4)", () => {
  const root = resolve(dirname(fileURLToPath(import.meta.url)), "../../..");
  const manifest = readFileSync(join(root, MOBILE_PKG, "package.json"), "utf8");
  const tree = {
    [`${MOBILE_PKG}/package.json`]: manifest,
    [`${MOBILE_PKG}/README.md`]: "",
    [`${MOBILE_PKG}/NOTES.md`]: "",
    [`${MOBILE_PKG}/scripts/file-save-contract.test.mjs`]: 'const README = read("README.md");',
    [`${MOBILE_PKG}/scripts/ios-keyboard-accessory.test.mjs`]: 'read("ios/App/App/MainViewController.swift");',
    [`${MOBILE_PKG}/ios/App/App/MainViewController.swift`]: "",
    "pill/client/app/package.json": JSON.stringify({ scripts: { build: "vite build" } }),
  };
  const fs = fakeFs(tree);
  const step = { name: "pill/mobile: static checks", cwd: "pill/mobile", cmd: "npm test && npm run test:vectors", pkg: "pill/mobile", prepPkgs: ["pill/mobile"], keys: ["mobile:pill/mobile"] };
  const want = { ...step, forceCi: false };
  for (const file of [
    "pill/mobile/ios/App/App/MainViewController.swift",
    "pill/mobile/scripts/ios-keyboard-accessory.test.mjs",
    "pill/mobile/android/app/src/main/AndroidManifest.xml",
    "pill/mobile/capacitor.config.ts",
  ]) {
    // `pkg`: the verifier installs its node_modules (two checks read the installed @capacitor/ios's Swift).
    assert.deepEqual(planVerification([file], fs), [want], file);
  }
  for (const file of ["pill/mobile/package.json", "pill/mobile/package-lock.json"]) {
    assert.deepEqual(planVerification([file], fs), [{ ...step, forceCi: true }], `${file} asks for a fresh install`);
  }
  assert.equal(planVerification(["pill/mobile/ios/App/App/MainViewController.swift", "pill/mobile/scripts/swift-source.mjs"], fs).length, 1, "planned once");
  // README.md is contract (two checks read its method table and keyboard note, #38530 N2); other Markdown is not.
  assert.deepEqual(planVerification(["pill/mobile/README.md"], fs), [want], "the README a check reads plans them");
  assert.ok(mobileTestReads("pill/mobile/README.md", fs));
  for (const file of ["pill/mobile/NOTES.md", "pill/mobile/ios/README.md", "pill/mobile/scripts/README.md"]) {
    assert.deepEqual(planVerification([file], fs), [], `${file}: Markdown no check reads plans nothing`);
    assert.equal(mobileTestReads(file, fs), false, file);
  }
  assert.equal(mobileTestReads("pill/client/app/README.md", fs), false, "outside the package");
  const { [`${MOBILE_PKG}/scripts/file-save-contract.test.mjs`]: _r, ...noReader } = tree;
  assert.deepEqual(planVerification(["pill/mobile/README.md"], fakeFs(noReader)), [], "no check reads it, nothing planned");
  // The real package: the checks that read the README still do (else the step above guards nothing).
  const realReads = readdirSync(join(root, MOBILE_PKG, "scripts")).filter((n) => n.endsWith(".test.mjs")).filter((n) => /read\(\s*["'`]README\.md["'`]\s*\)/.test(readFileSync(join(root, MOBILE_PKG, "scripts", n), "utf8")));
  assert.ok(realReads.length > 0, "a real mobile check reads README.md");
  assert.ok(!planVerification(["pill/client/app/src/x.ts"], fs).some((s) => s.name.startsWith(MOBILE_PKG)), "the web app alone does not run them");
  const { [`${MOBILE_PKG}/package.json`]: _m, ...noPkg } = tree;
  assert.deepEqual(planVerification(["pill/mobile/ios/App/App/MainViewController.swift"], fakeFs(noPkg)), [], "no package, no step");

  // The real package: every static test is in `npm test`.
  const scripts = JSON.parse(manifest).scripts;
  assert.match(scripts.test, /^node --test 'scripts\/\*\.test\.mjs'$/);
  assert.match(scripts["test:vectors"], /^node scripts\/gen-push-vectors\.mjs --check$/);
  // CI installs the package and runs the same two on every pull request (scripts-static-lint).
  const ci = readFileSync(join(root, ".github/workflows/ci.yml"), "utf8");
  assert.match(ci, /^\s+npm --prefix pill\/mobile ci --ignore-scripts --no-audit --no-fund$/m);
  assert.match(ci, /^\s+npm --prefix pill\/mobile test$/m);
  assert.match(ci, /^\s+npm --prefix pill\/mobile run test:vectors$/m);
});

test("planVerification: a change to what pill-agent.mjs is built from runs pill/agent-skill's check, as CI does", () => {
  const root = resolve(dirname(fileURLToPath(import.meta.url)), "../../..");
  const manifest = readFileSync(join(root, AGENT_SKILL_PKG, "package.json"), "utf8");
  const tree = {
    [`${AGENT_SKILL_PKG}/package.json`]: manifest,
    "pill/client/sync/package.json": JSON.stringify({ scripts: { build: "tsc -p ." } }),
    "pill/client/app/package.json": JSON.stringify({ scripts: { build: "vite build" } }),
    "pill/Cargo.toml": "[workspace]\n",
    "pill/crates/hub/Cargo.toml": '[package]\nname = "pill-hub"\n',
  };
  const fs = fakeFs(tree);
  // Only its own node_modules: it bundles client/sync's sources, none of its packages.
  const step = { name: "pill/agent-skill: check", cwd: "pill/agent-skill", cmd: "npm test", pkg: "pill/agent-skill", prepPkgs: ["pill/agent-skill"], keys: ["js:pill/agent-skill"] };
  const want = { ...step, forceCi: false };

  // SKILL.md is bundled into pill-agent.mjs (src/mcp.ts imports it), and any other Markdown but the README could be.
  for (const rel of ["src/main.ts", "build.mjs", "pill-agent.mjs", "tsconfig.json", "test/agent.test.mjs", "SKILL.md", "src/HELP.md", "src/README.md"]) {
    assert.deepEqual(planVerification([`pill/agent-skill/${rel}`], fs), [want], rel);
  }
  for (const rel of ["package.json", "package-lock.json"]) {
    assert.deepEqual(planVerification([`pill/agent-skill/${rel}`], fs), [{ ...step, forceCi: true }], `${rel} asks for a fresh install`);
  }
  // client/sync's sources, and the two files esbuild and tsc read for them, beside its own build.
  for (const rel of ["src/frames.ts", "src/pill_link/tunnel.ts", "tsconfig.json", "package.json"]) {
    const plan = planVerification([`pill/client/sync/${rel}`], fs);
    assert.deepEqual(plan.map((s) => s.name), ["pill/client/sync: build", "pill/agent-skill: check"], rel);
    assert.deepEqual(plan[1], want, `${rel}: sync's manifest is not the skill's`);
  }
  assert.equal(planVerification(["pill/client/sync/src/frames.ts", "pill/agent-skill/src/line.ts", "pill/agent-skill/pill-agent.mjs"], fs).filter((s) => s.name === step.name).length, 1, "planned once");

  for (const file of [
    "docs/x.md",
    "pill/agent-skill/README.md",
    "pill/client/app/src/x.ts",
    "pill/client/sync/test/feed.test.ts",
    "pill/client/sync/bench/drive.ts",
    "pill/client/sync/package-lock.json",
    "pill/crates/hub/src/board.rs",
  ]) {
    assert.equal(touchesAgentSkill(file), false, file);
    assert.ok(!planVerification([file], fs).some((s) => s.name === step.name), `${file} does not run it`);
  }
  const { [`${AGENT_SKILL_PKG}/package.json`]: _m, ...noPkg } = tree;
  assert.deepEqual(planVerification(["pill/client/sync/src/frames.ts"], fakeFs(noPkg)).map((s) => s.name), ["pill/client/sync: build"], "no package, no step");

  // Lane A runs it with no Rust, and main moving under one side of it re-verifies the other.
  const laneA = planVerification(["pill/client/sync/src/frames.ts"], fs, { lane: "A" });
  assert.deepEqual(laneA.map((s) => s.name), ["pill/client/sync: build", "pill/agent-skill: check"]);
  assert.deepEqual(warmEntries(laneA).map((e) => [e.name, e.group]), [
    ["pill/client/sync: npm ci", "all"],
    ["pill/client/sync: build", "all"],
    ["pill/agent-skill: npm ci", "all"],
    ["pill/agent-skill: check", "all"],
  ]);
  assert.equal(reverifyOverlap(laneA, planVerification(["pill/agent-skill/src/line.ts"], fs, { lane: "A" })), "js:pill/agent-skill");

  // The real package: its tests, which the branches that change what is bundled run, still compare the built file and
  // hold touchesAgentSkill to esbuild's own list of inputs. They do not run for a change to touchesAgentSkill alone, so
  // it is held here to the files the committed pill-agent.mjs names (esbuild heads each module with its path).
  assert.match(JSON.parse(manifest).scripts.test, /\bnpm run check\b.*\btest\/\*\.test\.mjs/);
  const guard = readFileSync(join(root, AGENT_SKILL_PKG, "test/inputs-coverage.test.mjs"), "utf8");
  // What it imports from the train, in any order: a rename here that forgets it would leave its import unresolved.
  const [, names] = /import\s*\{([^}]*)\}\s*from "\.\.\/\.\.\/scripts\/pill-merge-train\.mjs"/.exec(guard) || assert.fail("the guard imports from the merge train");
  const imported = names.split(",").map((n) => n.trim().split(/\s+as\s+/)[0]).filter(Boolean);
  assert.ok(imported.length > 0, "by name");
  for (const name of imported) assert.ok(name in train, `test/inputs-coverage.test.mjs imports ${name}, which pill-merge-train.mjs does not export`);
  const built = readFileSync(join(root, AGENT_SKILL_PKG, "pill-agent.mjs"), "utf8");
  const bundled = [...built.matchAll(/^\/\/ (\S+\.(?:ts|md))$/gm)].map(([, path]) => join(AGENT_SKILL_PKG, path));
  for (const file of ["pill/agent-skill/SKILL.md", "pill/agent-skill/src/main.ts", "pill/client/sync/src/frames.ts", "pill/client/sync/src/pill_link/tunnel.ts"]) assert.ok(bundled.includes(file), `${file} in ${bundled.join()}`);
  for (const file of bundled) assert.ok(touchesAgentSkill(file), `${file} is built into pill-agent.mjs: touchesAgentSkill must say so`);
  const ci = readFileSync(join(root, ".github/workflows/ci.yml"), "utf8");
  assert.match(ci, /^\s+npm --prefix pill\/agent-skill test$/m);
});

test("pill/agent-skill's check in lane A: the verifier fails a client/sync change that leaves pill-agent.mjs behind, and passes one that rebuilt it", (t) => {
  const fx = fixture(t);
  // Stands in for build.mjs --check: the built file is the source it bundles.
  const check = "const r = (p) => require('fs').readFileSync(p, 'utf8'); process.exit(r('pill-agent.mjs') === r('../client/sync/src/frames.ts') ? 0 : 1)";
  const files = (built) => ({
    "pill/agent-skill/package.json": JSON.stringify({ scripts: { test: `node -e "${check}"` } }),
    "pill/agent-skill/pill-agent.mjs": built,
    "pill/client/sync/package.json": JSON.stringify({ scripts: { build: "true" } }),
    "pill/client/sync/src/frames.ts": "export const VERSION = 2;\n",
  });
  const behind = fx.branch("feat/behind", files("export const VERSION = 1;\n"));
  const rebuilt = fx.branch("feat/rebuilt", files("export const VERSION = 2;\n"));
  const git = makeGit(fx.runner);
  git(["fetch", "--quiet", "origin", "+refs/heads/*:refs/remotes/origin/*"]);
  const base = git(["rev-parse", "origin/main"]).trim();
  const o = opts(fx, { npmCiCmd: "true", warmNodeModules: false, lane: "A" });
  const worktree = makeWorktree(git, o.logDir);
  t.after(() => worktree.dispose());
  const verify = makeVerifier({ git, worktree, opts: o, log: () => {} });
  const only = ["pill/client/sync/src/frames.ts"];
  const red = verify({ tip: behind, base, files: only });
  assert.deepEqual([red.ok, red.failed], [false, "pill/agent-skill: check"], readFileSync(red.logFile, "utf8"));
  const green = verify({ tip: rebuilt, base, files: only });
  assert.equal(green.ok, true, readFileSync(green.logFile, "utf8"));
  assert.deepEqual(green.steps.map((s) => s.name), ["pill/client/sync: build", "pill/agent-skill: check"], "no Rust");
});

// ---------------------------------------------------------------------------
// Git plumbing

test("mergeTree: clean tree, or the conflicted paths", (t) => {
  const fx = fixture(t);
  const a = fx.branch("a", { "shared.txt": "one\nTWO-a\nthree\n" });
  const b = fx.branch("b", { "shared.txt": "one\nTWO-b\nthree\n", "b.txt": "b\n" });
  const c = fx.branch("c", { "c.txt": "c\n" });
  const git = makeGit(fx.runner);
  sh(fx.runner, "fetch", "--quiet", "origin", "+refs/heads/*:refs/remotes/origin/*");
  assert.equal(mergeTree(git, a, c).clean, true);
  const res = mergeTree(git, a, b);
  assert.equal(res.clean, false);
  assert.deepEqual(res.conflicts, ["shared.txt"]);
});

test("resolveCandidate: reviewed commit wins over a moved branch; wip/ fallback; missing reviewed commit is refused", (t) => {
  const fx = fixture(t);
  const reviewed = fx.branch("feat/x", { "x.txt": "1\n" });
  const moved = fx.branch("feat/x", { "x.txt": "2\n" }, { from: "feat/x" });
  const wip = fx.branch("wip/feat/y", { "y.txt": "y\n" });
  const git = makeGit(fx.runner);
  const r1 = resolveCandidate(git, post(1, "feat/x", reviewed.slice(0, 10)), { remote: "origin" });
  assert.equal(r1.ok, true);
  assert.equal(r1.sha, reviewed);
  assert.notEqual(r1.sha, moved);
  assert.match(r1.notes[0], /moved past the reviewed commit/);
  const r2 = resolveCandidate(git, post(2, "feat/y", undefined), { remote: "origin" });
  assert.equal(r2.sha, wip);
  assert.equal(r2.from, "origin/wip/feat/y");
  const r3 = resolveCandidate(git, post(3, "feat/x", "deadbeefdeadbeef"), { remote: "origin" });
  assert.equal(r3.ok, false);
  assert.match(r3.reason, /reviewed commit deadbeefdeadbeef was not found/);
  const r4 = resolveCandidate(git, post(4, "nope", undefined), { remote: "origin" });
  assert.equal(r4.ok, false);
});

// ---------------------------------------------------------------------------
// CAS locks

test("locks: compare-and-set acquire, contention, holder-checked release", () => {
  const board = new MockBoard([]);
  assert.deepEqual(acquireLock(board, LOCKS.A, "thr_1", { now: () => 1000, run: "run_1" }), { ok: true, run: "run_1" });
  assert.deepEqual(board.labels(LOCKS.A), { kind: "merge-lock", lock: "claimed", holder: "thr_1", run: "run_1", claimed_at: "1000" });
  let slept = 0;
  const busy = acquireLock(board, LOCKS.A, "thr_2", { retries: 2, waitMs: 5, sleep: () => slept++ });
  assert.equal(busy.ok, false);
  assert.equal(busy.holder, "thr_1");
  assert.equal(slept, 2);
  assert.equal(releaseLock(board, LOCKS.A, "thr_2", "abc").ok, false, "only the holder releases");
  assert.equal(releaseLock(board, LOCKS.A, "thr_1", "abc", "run_other").ok, false, "only the run that holds it");
  assert.equal(releaseLock(board, LOCKS.A, "thr_1", "abc", "run_1").ok, true);
  assert.deepEqual(board.labels(LOCKS.A), { kind: "merge-lock", lock: "free", head: "abc" });
  assert.deepEqual([LOCKS["main-push"], LOCKS.A, LOCKS.B, LOCKS.C], [15957, 15958, 15959, 15961]);
});

// ---------------------------------------------------------------------------
// Batches

test("the repository of a batch is the one every candidate names, or none", () => {
  const of = (...repos) => mergedRepo(repos.map((repo) => ({ cand: { labels: { repo } } })));
  assert.equal(of("pill-tech/pill", "Pill-Tech/Pill "), "pill-tech/pill");
  for (const none of [of(), of(undefined), of("pill-tech/pill", undefined), of("pill-tech/pill", "acme/web"), of("pill"), of("pill-tech/pill", "pill")]) assert.equal(none, undefined);
  assert.equal(of("pill-tech/pill", "pill-tech/pill.git", "github.com/pill-tech/pill"), "pill-tech/pill", "one repository, however it is spelled");
  assert.equal(of("https://KEY@github.com/acme/web"), "acme/web", "never the key in its address");
  assert.equal(of("acme/web", "https://KEY@github.com/acme/web/pull/7"), "acme/web", "nor what a link into it goes on to");
  assert.equal(of("acme/web", "acme/web/pull/7"), "acme/web", "with its host or without");
  for (const none of [of("n/a"), of("none"), of("pill-tech/pill", "n/a")]) assert.equal(none, undefined, "a word for no repository is not one");
  // An owner that looks like a host stays where the whole name is the checkout's own.
  const own = (...repos) => mergedRepo(repos.map((repo) => ({ cand: { labels: { repo } } })), "group.x/sub/pill");
  assert.equal(own("group.x/sub/pill"), "group.x/sub/pill");
  assert.equal(own("Group.X/sub/pill.git", "https://git.example.com/group.x/sub/pill", "git.example.com/group.x/sub/pill/"), "group.x/sub/pill");
  assert.equal(own("git.example.com/acme/web"), "acme/web", "a host is still cut from any other");
});

test("happy path: stacks clean branches, pushes main fast-forward, labels merged, closes items, frees locks", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  const b = fx.branch("fix/b", { "b.txt": "b\n" });
  const c = fx.branch("fix/c", { "c.txt": "c\n" }, { push: false }); // only in the shared repo: no remote branch
  // The runner shares objects with dev for the local-only branch, as the shared checkout does.
  sh(fx.runner, "fetch", "--quiet", fx.dev, "+refs/heads/fix/c:refs/heads/fix/c");
  const before = fx.originMain();
  const repo = "pill-tech/pill";
  const board = new MockBoard([post(101, "fix/a", a, { repo }), post(103, "fix/c", c, { priority: "p1", repo }), post(102, "fix/b", b, { repo })]);
  const d = deps(fx, board);
  const s = runBatch(opts(fx), d);

  assert.equal(s.status, "merged", d.lines.join("\n"));
  assert.deepEqual(s.merged.map((m) => m.seq), [103, 101, 102], "p1 first, then FIFO");
  assert.equal(s.ejected.length, 0);
  const head = fx.originMain();
  assert.equal(s.head, head);
  assert.equal(sh(fx.origin, "merge-base", "--is-ancestor", before, head), "", "fast-forward of the old main");
  assert.deepEqual(fx.log().slice(0, 3), ["Merge branch 'fix/b' (#102)", "Merge branch 'fix/a' (#101)", "Merge branch 'fix/c' (#103)"]);
  for (const f of ["a.txt", "b.txt", "c.txt"]) assert.ok(fx.has(head, f));
  for (const m of s.merged) {
    assert.deepEqual(board.labels(m.seq).status, "merged");
    assert.equal(board.labels(m.seq).batch_holder, undefined);
    assert.equal(sh(fx.origin, "merge-base", "--is-ancestor", board.labels(m.seq).main_commit, head), "");
  }
  assert.equal(board.labels(102).main_commit, head);
  assert.deepEqual(board.closed.map((c) => c.item).sort(), ["itm_101", "itm_102", "itm_103"]);
  assert.equal(board.replies.length, 3);
  assert.deepEqual(board.watched[0].paths, ["a.txt", "b.txt", "c.txt"]);
  assert.equal(board.watched[0].commit, head);
  assert.equal(board.watched[0].repo, repo);
  assert.deepEqual(board.labels(LOCKS.A), { kind: "merge-lock", lock: "free", head });
  assert.deepEqual(board.labels(LOCKS["main-push"]), { kind: "merge-lock", lock: "free", head });
  assert.equal(d.verify.calls.length, 1, "one green verification, no bisect");
  assert.equal(sh(fx.runner, "for-each-ref", "refs/merge-train"), "", "M6: private fetch refs are deleted");
});

test("lane lock contention: another holder keeps the queue and main untouched", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  const board = new MockBoard([post(101, "fix/a", a)]);
  board.msgs.get(LOCKS.A).labels = { kind: "merge-lock", lock: "claimed", holder: "thr_OTHER" };
  const before = fx.originMain();
  const s = runBatch(opts(fx), deps(fx, board));
  assert.equal(s.status, "lock-busy");
  assert.equal(s.lockHolder, "thr_OTHER");
  assert.equal(board.labels(101).status, "ready");
  assert.equal(board.writesTo(101).length, 0);
  assert.equal(fx.originMain(), before);
  assert.deepEqual(board.labels(LOCKS.A), { kind: "merge-lock", lock: "claimed", holder: "thr_OTHER" }, "never releases a lock it does not hold");
});

test("candidate CAS race: a root another runner claimed first is skipped, the rest merge", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  const b = fx.branch("fix/b", { "b.txt": "b\n" });
  const board = new MockBoard([post(101, "fix/a", a), post(102, "fix/b", b)]);
  board.stale = board.readReady();
  board.msgs.get(101).labels.status = "merging";
  board.msgs.get(101).labels.batch_holder = "thr_OTHER";
  const s = runBatch(opts(fx), deps(fx, board));
  assert.equal(s.status, "merged");
  assert.deepEqual(s.merged.map((m) => m.seq), [102]);
  assert.deepEqual(s.skipped.map((k) => k.seq), [101]);
  assert.equal(board.labels(101).batch_holder, "thr_OTHER", "the other runner's claim is left alone");
  assert.ok(!fx.has(fx.originMain(), "a.txt"));
});

test("conflict with main: ejected with the conflicting files, without stalling the batch", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  const b = fx.branch("fix/b", { "shared.txt": "one\nTWO-b\nthree\n" });
  const c = fx.branch("fix/c", { "c.txt": "c\n" });
  fx.landOnMain({ "shared.txt": "one\nTWO-main\nthree\n" });
  const board = new MockBoard([post(101, "fix/a", a), post(102, "fix/b", b), post(103, "fix/c", c)]);
  const s = runBatch(opts(fx), deps(fx, board));
  assert.equal(s.status, "merged");
  assert.deepEqual(s.merged.map((m) => m.seq), [101, 103]);
  assert.deepEqual(s.ejected.map((e) => [e.seq, e.kind, e.files]), [[102, "conflict", ["shared.txt"]]]);
  assert.match(s.ejected[0].reason, /conflicts with .* \(main\)/);
  assert.equal(board.labels(102).status, "needs-rebase");
  assert.equal(board.labels(102).batch_holder, undefined);
  const reply = board.replies.find((r) => r.seq === 102).body;
  assert.match(reply, /needs-rebase/);
  assert.match(reply, /`shared.txt`/);
  assert.equal(fx.show(fx.originMain(), "shared.txt"), "one\nTWO-main\nthree");
  assert.ok(!board.closed.some((c) => c.item === "itm_102"));
});

test("conflict inside the batch: the later branch is ejected, the earlier one merges", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "shared.txt": "one\nTWO-a\nthree\n" });
  const b = fx.branch("fix/b", { "shared.txt": "one\nTWO-b\nthree\n" });
  const board = new MockBoard([post(101, "fix/a", a), post(102, "fix/b", b)]);
  const s = runBatch(opts(fx), deps(fx, board));
  assert.deepEqual(s.merged.map((m) => m.seq), [101]);
  assert.equal(s.ejected[0].seq, 102);
  assert.match(s.ejected[0].reason, /stacked before it in this batch/);
});

test("auto-bisect: only the culprit is ejected with its failing log; the green branches merge", (t) => {
  const fx = fixture(t);
  const posts = [];
  for (let i = 1; i <= 8; i++) {
    const files = { [`f${i}.txt`]: `${i}\n` };
    if (i === 6) files.BROKEN = "x\n";
    posts.push(post(100 + i, `fix/b${i}`, fx.branch(`fix/b${i}`, files)));
  }
  const board = new MockBoard(posts);
  const d = deps(fx, board);
  const s = runBatch(opts(fx), d);
  assert.equal(s.status, "merged", d.lines.join("\n"));
  assert.deepEqual(s.ejected.map((e) => [e.seq, e.kind]), [[106, "verify"]]);
  assert.match(s.ejected[0].reason, /bisected: first failing prefix is 6 of 8/);
  assert.deepEqual(s.merged.map((m) => m.seq), [101, 102, 103, 104, 105, 107, 108]);
  const head = fx.originMain();
  assert.ok(!fx.has(head, "BROKEN"));
  assert.ok(fx.has(head, "f8.txt"));
  // full (red) + main checked once on the full stack's files + log2(8)=3 prefixes + main on the culprit prefix's
  // files + the rest (green)
  assert.equal(d.verify.calls.length, 7);
  assert.equal(d.verify.calls.filter((c) => c.tip === c.base).length, 2, "main itself checked before blaming");
  assert.equal(board.labels(106).status, "needs-rebase");
  assert.match(board.replies.find((r) => r.seq === 106).body, /found BROKEN/);
});

test("auto-bisect: two culprits are both ejected; one red branch alone is ejected without bisecting", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n", "BROKEN-a": "x\n" });
  const b = fx.branch("fix/b", { "b.txt": "b\n" });
  const c = fx.branch("fix/c", { "c.txt": "c\n", "BROKEN-c": "x\n" });
  const board = new MockBoard([post(101, "fix/a", a), post(102, "fix/b", b), post(103, "fix/c", c)]);
  const s = runBatch(opts(fx), deps(fx, board));
  assert.deepEqual(s.ejected.map((e) => e.seq).sort(), [101, 103]);
  assert.deepEqual(s.merged.map((m) => m.seq), [102]);

  const fx2 = fixture(t);
  const z = fx2.branch("fix/z", { BROKEN: "x\n" });
  const board2 = new MockBoard([post(201, "fix/z", z)]);
  const before = fx2.originMain();
  const d2 = deps(fx2, board2);
  const s2 = runBatch(opts(fx2), d2);
  assert.equal(s2.status, "all-ejected");
  assert.equal(d2.verify.calls.length, 2, "the branch, then main on its files");
  assert.equal(fx2.originMain(), before, "nothing pushed");
  assert.equal(board2.labels(LOCKS["main-push"]).lock, "free");
  assert.equal(board2.writesTo(LOCKS["main-push"]).length, 0, "main-push never taken for an empty batch");
  assert.equal(board2.labels(LOCKS.A).lock, "free");
});

test("roster.gen.ts: regenerated when integrations change, and a conflict only there is resolved by regenerating", (t) => {
  const fx = fixture(t, { roster: true });
  // Both branches add an integration and write the roster themselves: they conflict on roster.gen.ts alone.
  const a = fx.branch("feat/beta", {
    "pill/plugins/integrations/beta/pill-plugin.json": '{"id":"beta"}\n',
    [ROSTER_PATH]: '// generated\nexport const BUNDLED = ["alpha","beta"];\n',
  });
  const b = fx.branch("feat/gamma", {
    "pill/plugins/integrations/gamma/pill-plugin.json": '{"id":"gamma"}\n',
    [ROSTER_PATH]: '// generated\nexport const BUNDLED = ["alpha","gamma"];\n',
  });
  // This one forgets the roster entirely.
  const c = fx.branch("feat/delta", { "pill/plugins/integrations/delta/pill-plugin.json": '{"id":"delta"}\n' });
  const board = new MockBoard([post(101, "feat/beta", a), post(102, "feat/gamma", b), post(103, "feat/delta", c)]);
  const before = fx.originMain();
  const d = deps(fx, board);
  const s = runBatch(opts(fx), d);
  assert.equal(s.status, "merged", d.lines.join("\n"));
  assert.deepEqual(s.merged.map((m) => m.seq), [101, 102, 103]);
  assert.equal(s.ejected.length, 0);
  const head = fx.originMain();
  assert.equal(fx.show(head, ROSTER_PATH), '// generated\nexport const BUNDLED = ["alpha","beta","delta","gamma"];');
  assert.equal(fx.log()[0], "chore(integrations): regenerate roster.gen.ts");
  assert.ok(d.lines.some((l) => /roster: regenerated/.test(l)));
  // M1: no commit main gained carries a conflict marker, not even the merge that conflicted there.
  for (const c of sh(fx.origin, "rev-list", `${before}..${head}`).split("\n")) {
    if (fx.has(c, ROSTER_PATH)) assert.doesNotMatch(fx.show(c, ROSTER_PATH), /<<<<<<<|>>>>>>>/, `conflict markers in ${c}`);
  }
});

const noMarkers = (fx, before, head) => {
  for (const c of sh(fx.origin, "rev-list", `${before}..${head}`).split("\n")) {
    for (const path of GENERATED_PATHS) {
      if (fx.has(c, path)) assert.doesNotMatch(fx.show(c, path), /<<<<<<<|>>>>>>>/, `conflict markers in ${path} at ${c}`);
    }
  }
};

test("icons.gen.ts: a conflict only there is resolved by regenerating (roster untouched)", (t) => {
  const fx = fixture(t, { icons: true });
  // Each branch gives an existing integration an icon and writes icons.gen.ts itself: they conflict on icons.gen.ts alone.
  const a = fx.branch("feat/alpha-icon", {
    "pill/plugins/integrations/alpha/icon.svg": "<svg>a</svg>\n",
    [ICONS_PATH]: '// generated\nexport const ICONS = {"alpha":"<svg>a</svg>"};\n',
  });
  const b = fx.branch("feat/beta-icon", {
    "pill/plugins/integrations/beta/icon.svg": "<svg>b</svg>\n",
    [ICONS_PATH]: '// generated\nexport const ICONS = {"beta":"<svg>b</svg>"};\n',
  });
  const board = new MockBoard([post(101, "feat/alpha-icon", a), post(102, "feat/beta-icon", b)]);
  const before = fx.originMain();
  const d = deps(fx, board);
  const s = runBatch(opts(fx), d);
  assert.equal(s.status, "merged", d.lines.join("\n"));
  assert.deepEqual(s.merged.map((m) => m.seq), [101, 102]);
  assert.equal(s.ejected.length, 0);
  const head = fx.originMain();
  assert.equal(fx.show(head, ICONS_PATH), '// generated\nexport const ICONS = {"alpha":"<svg>a</svg>","beta":"<svg>b</svg>"};');
  assert.equal(fx.show(head, ROSTER_PATH), '// generated\nexport const BUNDLED = ["alpha","beta"];');
  assert.equal(fx.log()[0], "chore(integrations): regenerate icons.gen.ts");
  assert.ok(d.lines.some((l) => /roster: regenerated icons\.gen\.ts in/.test(l)), d.lines.join("\n"));
  noMarkers(fx, before, head);
});

test("roster.gen.ts + icons.gen.ts: a conflict in both is resolved by regenerating both in one commit", (t) => {
  const fx = fixture(t, { icons: true });
  const a = fx.branch("feat/gamma", {
    "pill/plugins/integrations/gamma/pill-plugin.json": '{"id":"gamma"}\n',
    "pill/plugins/integrations/gamma/icon.svg": "<svg>g</svg>\n",
    [ROSTER_PATH]: '// generated\nexport const BUNDLED = ["alpha","beta","gamma"];\n',
    [ICONS_PATH]: '// generated\nexport const ICONS = {"gamma":"<svg>g</svg>"};\n',
  });
  const b = fx.branch("feat/delta", {
    "pill/plugins/integrations/delta/pill-plugin.json": '{"id":"delta"}\n',
    "pill/plugins/integrations/delta/icon.svg": "<svg>d</svg>\n",
    [ROSTER_PATH]: '// generated\nexport const BUNDLED = ["alpha","beta","delta"];\n',
    [ICONS_PATH]: '// generated\nexport const ICONS = {"delta":"<svg>d</svg>"};\n',
  });
  const board = new MockBoard([post(101, "feat/gamma", a), post(102, "feat/delta", b)]);
  const before = fx.originMain();
  const d = deps(fx, board);
  const s = runBatch(opts(fx), d);
  assert.equal(s.status, "merged", d.lines.join("\n"));
  assert.deepEqual(s.merged.map((m) => m.seq), [101, 102]);
  assert.equal(s.ejected.length, 0);
  const head = fx.originMain();
  assert.equal(fx.show(head, ROSTER_PATH), '// generated\nexport const BUNDLED = ["alpha","beta","delta","gamma"];');
  assert.equal(fx.show(head, ICONS_PATH), '// generated\nexport const ICONS = {"delta":"<svg>d</svg>","gamma":"<svg>g</svg>"};');
  assert.equal(fx.log()[0], "chore(integrations): regenerate roster.gen.ts and icons.gen.ts");
  noMarkers(fx, before, head);
});

test("icons.gen.ts + a hand-written file in conflict: still ejected, nothing regenerated into it", (t) => {
  const fx = fixture(t, { icons: true });
  const a = fx.branch("feat/alpha-icon", {
    "pill/plugins/integrations/alpha/icon.svg": "<svg>a</svg>\n",
    [ICONS_PATH]: '// generated\nexport const ICONS = {"alpha":"<svg>a</svg>"};\n',
    "shared.txt": "one\nTWO-a\nthree\n",
  });
  const b = fx.branch("feat/beta-icon", {
    "pill/plugins/integrations/beta/icon.svg": "<svg>b</svg>\n",
    [ICONS_PATH]: '// generated\nexport const ICONS = {"beta":"<svg>b</svg>"};\n',
    "shared.txt": "one\nTWO-b\nthree\n",
  });
  const board = new MockBoard([post(101, "feat/alpha-icon", a), post(102, "feat/beta-icon", b)]);
  const before = fx.originMain();
  const d = deps(fx, board);
  const s = runBatch(opts(fx), d);
  assert.equal(s.status, "merged", d.lines.join("\n"));
  assert.deepEqual(s.merged.map((m) => m.seq), [101]);
  assert.deepEqual(s.ejected.map((e) => [e.seq, e.kind, [...e.files].sort()]), [[102, "conflict", [ICONS_PATH, "shared.txt"].sort()]]);
  assert.equal(board.labels(102).status, "needs-rebase");
  const head = fx.originMain();
  assert.equal(fx.show(head, ICONS_PATH), '// generated\nexport const ICONS = {"alpha":"<svg>a</svg>"};');
  assert.equal(fx.show(head, "shared.txt"), "one\nTWO-a\nthree");
  noMarkers(fx, before, head);
});

test("planVerification: a change to icons.gen.ts alone runs the roster check", () => {
  const fsx = { exists: (p) => p === "pill/client/app/tools/gen-integrations-roster.mjs", readJson: () => null, listDir: () => [], readText: () => null };
  assert.deepEqual(planVerification([ICONS_PATH], fsx).map((s) => s.name), ["integrations: roster.gen.ts check"]);
});

test("roster.gen.ts: left alone when no integration changed", (t) => {
  const fx = fixture(t, { roster: true });
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  const board = new MockBoard([post(101, "fix/a", a)]);
  runBatch(opts(fx), deps(fx, board));
  assert.equal(fx.log()[0], "Merge branch 'fix/a' (#101)");
});

test("main moved under the batch (another lane landed): re-stacked onto it and pushed fast-forward", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  const board = new MockBoard([post(101, "fix/a", a)]);
  let other = null;
  const verify = () => {
    other = fx.landOnMain({ "rust.txt": "lane B\n" }, "lane B landed");
    return { ok: true };
  };
  const s = runBatch(opts(fx), deps(fx, board, { verify }));
  assert.equal(s.status, "merged");
  const head = fx.originMain();
  assert.equal(sh(fx.origin, "merge-base", "--is-ancestor", other, head), "");
  assert.equal(s.base, other);
  assert.ok(fx.has(head, "rust.txt") && fx.has(head, "a.txt"));
  assert.equal(board.labels(101).main_commit, head);
});

test("main moved with a conflict: the now-conflicting branch is ejected at push time", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "shared.txt": "one\nTWO-a\nthree\n" });
  const b = fx.branch("fix/b", { "b.txt": "b\n" });
  const board = new MockBoard([post(101, "fix/a", a), post(102, "fix/b", b)]);
  const verify = () => {
    fx.landOnMain({ "shared.txt": "one\nTWO-other\nthree\n" });
    return { ok: true };
  };
  const s = runBatch(opts(fx), deps(fx, board, { verify }));
  assert.equal(s.status, "merged");
  assert.deepEqual(s.merged.map((m) => m.seq), [102]);
  assert.deepEqual(s.ejected.map((e) => [e.seq, e.files]), [[101, ["shared.txt"]]]);
});

test("failure before the push: claimed roots go back to ready and both locks are free", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  const board = new MockBoard([post(101, "fix/a", a)]);
  const verify = () => {
    throw new Error("runner lost its disk");
  };
  assert.throws(() => runBatch(opts(fx), deps(fx, board, { verify })), /lost its disk/);
  assert.equal(board.labels(101).status, "ready");
  assert.equal(board.labels(101).batch_holder, undefined);
  assert.equal(board.labels(LOCKS.A).lock, "free");
});

test("main-push lock busy: nothing pushed, roots back to ready, lane lock freed", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  const board = new MockBoard([post(101, "fix/a", a)]);
  board.msgs.get(LOCKS["main-push"]).labels = { kind: "merge-lock", lock: "claimed", holder: "thr_LANE_B" };
  const before = fx.originMain();
  assert.throws(() => runBatch(opts(fx, { lockRetries: 2 }), deps(fx, board)), /main-push lock #15957 stayed claimed by thr_LANE_B/);
  assert.equal(fx.originMain(), before);
  assert.equal(board.labels(101).status, "ready");
  assert.equal(board.labels(LOCKS.A).lock, "free");
  assert.equal(board.labels(LOCKS["main-push"]).holder, "thr_LANE_B");
});

test("missing reviewed commit or branch: ejected as missing, the rest merge", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  const board = new MockBoard([post(101, "fix/a", a), post(102, "fix/gone", "0123456789abcdef0123456789abcdef01234567")]);
  const s = runBatch(opts(fx), deps(fx, board));
  assert.deepEqual(s.merged.map((m) => m.seq), [101]);
  assert.deepEqual(s.ejected.map((e) => [e.seq, e.kind]), [[102, "missing"]]);
  assert.equal(board.labels(102).status, "needs-rebase");
});

test("already on main: labelled merged at the current head without a new commit", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  sh(fx.dev, "push", "--quiet", "origin", `${a}:refs/heads/main`);
  const board = new MockBoard([post(101, "fix/a", a)]);
  const s = runBatch(opts(fx), deps(fx, board));
  assert.equal(s.status, "merged");
  assert.equal(fx.originMain(), a);
  assert.equal(board.labels(101).main_commit, a);
});

test("--max-batch caps the batch; the rest stay ready for the next run", (t) => {
  const fx = fixture(t);
  const posts = [1, 2, 3].map((i) => post(100 + i, `fix/m${i}`, fx.branch(`fix/m${i}`, { [`m${i}.txt`]: "x\n" })));
  const board = new MockBoard(posts);
  const s = runBatch(opts(fx, { maxBatch: 2 }), deps(fx, board));
  assert.deepEqual(s.merged.map((m) => m.seq), [101, 102]);
  assert.equal(board.labels(103).status, "ready");
  assert.equal(board.writesTo(103).length, 0);
});

test("dry run: reads queue and lock posts, stacks and plans, writes nothing and pushes nothing", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  const b = fx.branch("fix/b", { "shared.txt": "one\nTWO-b\nthree\n" });
  fx.landOnMain({ "shared.txt": "one\nTWO-main\nthree\n" });
  const board = new MockBoard([post(101, "fix/a", a), post(102, "fix/b", b)]);
  board.msgs.get(LOCKS["main-push"]).labels = { kind: "merge-lock", lock: "claimed", holder: "thr_X" };
  const before = fx.originMain();
  const d = deps(fx, board, { verify: undefined });
  delete d.verify;
  const s = runBatch(opts(fx, { dryRun: true, verify: false }), d);
  assert.equal(s.status, "dry-run");
  assert.deepEqual(s.merged.map((m) => m.seq), [101]);
  assert.deepEqual(s.ejected.map((e) => [e.seq, e.files]), [[102, ["shared.txt"]]]);
  assert.deepEqual(s.locks, {
    "main-push": { seq: 15957, lock: "claimed", holder: "thr_X", head: null, claimed_at: null },
    A: { seq: 15958, lock: "free", holder: null, head: null, claimed_at: null },
  });
  assert.deepEqual(s.plan, []);
  assert.equal(board.labelCalls.length, 0);
  assert.equal(board.replies.length, 0);
  assert.equal(fx.originMain(), before);
});

// ---------------------------------------------------------------------------
// CLI

test("CLI: --help, usage errors, and a --board-snapshot dry run end to end", (t) => {
  const fx = fixture(t);
  const node = (args, cwd = fx.runner) => spawnSync(process.execPath, [SCRIPT, ...args], { cwd, encoding: "utf8", env: { ...process.env, PILL_THREAD: "" } });
  assert.equal(node(["--help"]).status, 0);
  const bad = node(["--lane", "Z"]);
  assert.equal(bad.status, 2);
  assert.match(bad.stderr, /--lane must be A, B, C or C-leaf/);

  const a = fx.branch("fix/a", { "a.txt": "a\n", "pill/scripts/tests/x.sh": "exit 0\n" });
  const snap = join(fx.root, "snapshot.json");
  writeFileSync(
    snap,
    JSON.stringify({
      ok: true,
      result: {
        threads: [
          { root: { seq: 15966, body: "ready", labels: { status: "ready", lane: "A", branch: "fix/a", commit: a.slice(0, 10), item: "itm_X" } } },
          { root: { seq: 15967, body: "lane B", labels: { status: "ready", lane: "B", branch: "fix/b" } } },
          { root: { seq: 15958, body: "lock", labels: { kind: "merge-lock", lane: "A", lock: "free" } } },
          { root: { seq: 15957, body: "lock", labels: { kind: "merge-lock", lock: "free" } } },
        ],
      },
    }),
  );
  const before = fx.originMain();
  const res = node(["--lane", "A", "--dry-run", "--board-snapshot", snap, "--json", "--log-dir", join(fx.root, "cli-logs")]);
  assert.equal(res.status, 0, res.stderr);
  const s = JSON.parse(res.stdout);
  assert.equal(s.status, "dry-run");
  assert.deepEqual(s.queue.map((q) => q.seq), [15966]);
  assert.deepEqual(s.merged.map((m) => [m.seq, m.reviewed]), [[15966, a]]);
  assert.equal(s.locks.A.lock, "free");
  assert.deepEqual(s.plan, ["pill/scripts: x.sh"]);
  assert.equal(fx.originMain(), before);
  assert.equal(node(["--lane", "A", "--board-snapshot", snap]).status, 2, "a snapshot is never written to");
});

test("default verifier: runs the planned steps in a throwaway worktree and ejects on a red step", (t) => {
  const fx = fixture(t);
  const good = fx.branch("fix/good", { "pill/scripts/tests/good.sh": "exit 0\n" });
  const bad = fx.branch("fix/bad", { "pill/scripts/tests/bad.sh": "echo 'assertion failed: bad thing'; exit 1\n" });
  const board = new MockBoard([post(101, "fix/good", good), post(102, "fix/bad", bad)]);
  const d = deps(fx, board);
  delete d.verify;
  const o = opts(fx);
  const s = runBatch(o, d);
  assert.equal(s.status, "merged", d.lines.join("\n"));
  assert.deepEqual(s.merged.map((m) => m.seq), [101]);
  assert.deepEqual(s.ejected.map((e) => [e.seq, e.kind]), [[102, "verify"]]);
  assert.match(board.replies.find((r) => r.seq === 102).body, /assertion failed: bad thing/);
  assert.ok(readFileSync(s.ejected[0].log, "utf8").includes("pill/scripts: bad.sh"));
  assert.equal(sh(fx.runner, "worktree", "list").split("\n").length, 1, "the throwaway worktree is removed");
});

// ---------------------------------------------------------------------------
// Labels seen on the live queue

test("priorityRank / wantsSquash: the label spellings the live queue uses", () => {
  assert.deepEqual(
    [{ priority: "p0" }, { prio: "P0" }, { priority: "p2" }, {}, { prio: "P3" }, { priority: "urgent" }].map(priorityRank),
    [0, 0, 2, 3, 4, 3],
  );
  const posts = [
    { seq: 1, labels: { status: "ready", lane: "C", branch: "a", prio: "P3" } },
    { seq: 2, labels: { status: "ready", lane: "C", branch: "b" } },
    { seq: 3, labels: { status: "ready", lane: "C", branch: "c", prio: "P0" } },
  ];
  assert.deepEqual(sortCandidates(posts, "C").map((p) => p.seq), [3, 2, 1]);
  assert.equal(wantsSquash({ merge_strategy: "squash" }), true);
  assert.equal(wantsSquash({ merge_mode: "squash" }), true);
  assert.equal(wantsSquash({ squash: "required" }), true);
  assert.equal(wantsSquash({ merge_strategy: "merge" }), false);
  assert.equal(wantsSquash({}), false);
});

test("selectBatch: hold labels and unmerged stacks_on wait; a stack inside the batch goes", () => {
  const board = new MockBoard([{ seq: 50, labels: { status: "merged" } }, { seq: 51, labels: { status: "ready", lane: "B" } }]);
  const ready = [
    post(1, "a", "1"),
    post(2, "b", "2", { release_gate: "wait-for-an3" }),
    post(3, "c", "3", { stacks_on: "50" }),
    post(4, "d", "4", { stacks_on: "51" }),
    post(5, "e", "5", { stacks_on: "1" }),
    post(6, "f", "6", { merge_after: "0.1.1-redpill.16" }),
    post(7, "g", "7"),
  ];
  const { batch, deferred } = selectBatch(ready, 4, board);
  assert.deepEqual(batch.map((c) => c.seq), [1, 3, 5, 7]);
  assert.deepEqual(
    deferred.map((d) => [d.seq, d.reason]),
    [
      [2, "held by release_gate=wait-for-an3"],
      [4, "stacks on #51, which is ready"],
      [6, "held by merge_after=0.1.1-redpill.16"],
    ],
  );
  // A full batch stops reading the queue: nothing past it is looked at (or reported as waiting).
  const full = selectBatch(ready, 1, board);
  assert.deepEqual(full.batch.map((c) => c.seq), [1]);
  assert.deepEqual(full.deferred, []);
});

test("squash: one single-parent commit carrying the branch's message", (t) => {
  const fx = fixture(t);
  sh(fx.dev, "checkout", "--quiet", "-B", "fix/s", "main");
  write(fx.dev, { "s1.txt": "1\n" });
  sh(fx.dev, "add", "-A");
  sh(fx.dev, "commit", "--quiet", "-m", "fix(ui): first part");
  write(fx.dev, { "s2.txt": "2\n" });
  sh(fx.dev, "add", "-A");
  sh(fx.dev, "commit", "--quiet", "-m", "fix(ui): second part");
  const s1 = sh(fx.dev, "rev-parse", "HEAD");
  sh(fx.dev, "push", "--quiet", "origin", "fix/s");
  sh(fx.dev, "checkout", "--quiet", "main");
  const one = fx.branch("fix/one", { "o.txt": "o\n" }, { message: "feat(x): the one change\n\nWith a body." });
  const board = new MockBoard([post(101, "fix/s", s1, { merge_strategy: "squash" }), post(102, "fix/one", one, { squash: "required" })]);
  const before = fx.originMain();
  const s = runBatch(opts(fx), deps(fx, board));
  assert.equal(s.status, "merged");
  assert.deepEqual(s.merged.map((m) => m.strategy), ["squash", "squash"]);
  const head = fx.originMain();
  assert.equal(sh(fx.origin, "rev-list", "--count", `${before}..${head}`), "2", "two commits, no merge commits");
  assert.equal(sh(fx.origin, "rev-list", "--merges", "--count", `${before}..${head}`), "0");
  assert.equal(sh(fx.origin, "log", "-1", "--format=%B", head), `feat(x): the one change\n\nWith a body.\n\nmerge-train: lane A, item itm_102, reviewed ${one.slice(0, 10)} (#102)`);
  assert.match(sh(fx.origin, "log", "-1", "--format=%B", `${head}~1`), /^fix\(ui\): first part\n\n\* fix\(ui\): first part\n\* fix\(ui\): second part\n\nmerge-train: /);
  assert.ok(fx.has(head, "s2.txt") && fx.has(head, "o.txt"));
});

// ---------------------------------------------------------------------------
// AI attribution (CONTRIBUTING.md, `no_ai_attribution`; wip-common.sh's patterns)

const AI_TRAILER = "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>";

/**
 * A branch off main in `dev` made of `commits` ({ files, message, author?: [name, email], committer?: [name, email] }),
 * pushed to origin; its head.
 */
function branchOf(fx, name, commits) {
  sh(fx.dev, "checkout", "--quiet", "-B", name, "main");
  for (const c of commits) {
    write(fx.dev, c.files);
    sh(fx.dev, "add", "-A");
    const env = { ...process.env };
    if (c.author) [env.GIT_AUTHOR_NAME, env.GIT_AUTHOR_EMAIL] = c.author;
    if (c.committer) [env.GIT_COMMITTER_NAME, env.GIT_COMMITTER_EMAIL] = c.committer;
    execFileSync("git", ["commit", "--quiet", "-F", "-"], { cwd: fx.dev, input: c.message, env, stdio: ["pipe", "pipe", "pipe"] });
  }
  const head = sh(fx.dev, "rev-parse", "HEAD");
  sh(fx.dev, "push", "--quiet", "--force", "origin", `${name}:refs/heads/${name}`);
  sh(fx.dev, "checkout", "--quiet", "main");
  return head;
}

/** Every author, committer and message line main holds past `from`. */
function mainHistory(fx, from) {
  return sh(fx.origin, "log", "--format=%an <%ae>%n%cn <%ce>%n%B", `${from}..main`);
}

test("aiAttribution: wip-common.sh's trailers and identities, not people called Claude or prose", (t) => {
  const fx = fixture(t);
  const main = sh(fx.dev, "rev-parse", "main");
  const clean = branchOf(fx, "clean", [
    { files: { "a.txt": "a\n" }, message: "fix: a\n\nCo-authored-by: Claude Dupont <claude@dupont.fr>\n", author: ["Claude Coderre", "claude@coderre.ca"] },
    { files: { "b.txt": "b\n" }, message: "chore: roster\n\nroster.gen.ts is generated by gen-roster.mjs from the claude manifest; regenerated by hand.\n", committer: ["Claude", "claude@example.org"] },
    { files: { "c.txt": "c\n" }, message: "fix: c\n\nCo-authored-by: Jane Doe <jane@anthropic.com>\n" },
  ]);
  const git = makeGit(fx.runner);
  sh(fx.runner, "fetch", "--quiet", "origin", "+refs/heads/*:refs/remotes/origin/*");
  assert.deepEqual(aiAttribution(git, `${main}..${clean}`), []);

  const dirty = branchOf(fx, "dirty", [
    { files: { "a.txt": "a\n" }, message: `fix: a\n\n${AI_TRAILER}\n` },
    { files: { "b.txt": "b\n" }, message: "fix: b\n\n🤖 Generated with [Claude Code](https://claude.com/claude-code)\n" },
    { files: { "c.txt": "c\n" }, message: "fix: c\n", author: ["Claude Opus 5.5", "noreply@anthropic.com"] },
    { files: { "d.txt": "d\n" }, message: "fix: d\n", committer: ["claude-code", "dev@example.com"] },
  ]);
  sh(fx.runner, "fetch", "--quiet", "origin", "+refs/heads/*:refs/remotes/origin/*");
  const found = aiAttribution(git, `${main}..${dirty}`);
  const short = (rev) => sh(fx.dev, "rev-parse", rev).slice(0, 12);
  assert.deepEqual(
    found.map((f) => [f.kind, f.commit, f.text]),
    [
      ["trailer", short("dirty~2"), "🤖 Generated with [Claude Code](https://claude.com/claude-code)"],
      ["trailer", short("dirty~3"), AI_TRAILER],
      ["identity", short("dirty"), "committer: claude-code <dev@example.com>"],
      ["identity", short("dirty~1"), "author: Claude Opus 5.5 <noreply@anthropic.com>"],
    ],
  );
  // A range git cannot read is an error, never a clean answer.
  assert.throws(() => aiAttribution(git, `${main}..no-such-ref`), /AI attribution check/);
});

test("merge (non-squash): a branch with an AI trailer or an AI author/committer is ejected; clean ones merge", (t) => {
  const fx = fixture(t);
  const before = fx.originMain();
  const ok = fx.branch("fix/ok", { "ok.txt": "ok\n" });
  const trailer = branchOf(fx, "fix/trailer", [
    { files: { "t1.txt": "1\n" }, message: "fix: first\n" },
    { files: { "t2.txt": "2\n" }, message: `fix: second\n\n${AI_TRAILER}\n` },
  ]);
  const ident = branchOf(fx, "fix/ident", [
    { files: { "i1.txt": "1\n" }, message: "fix: by a tool\n", author: ["Claude (workhorse)", "workhorse@pill.dev"] },
    { files: { "i2.txt": "2\n" }, message: "fix: committed by a tool\n", committer: ["Codex CLI", "codex@openai.com"] },
  ]);
  const board = new MockBoard([post(101, "fix/ok", ok), post(102, "fix/trailer", trailer), post(103, "fix/ident", ident)]);
  const s = runBatch(opts(fx), deps(fx, board));
  assert.equal(s.status, "merged");
  assert.deepEqual(s.merged.map((m) => [m.seq, m.strategy]), [[101, "merge"]]);
  assert.deepEqual(s.ejected.map((e) => [e.seq, e.kind]), [[102, "ai-attribution"], [103, "ai-attribution"]]);
  assert.match(s.ejected[0].reason, /1 AI commit trailer\b.*re-cut it cleanly without AI attribution/);
  assert.deepEqual(s.ejected[0].findings, [`${trailer.slice(0, 12)} ${AI_TRAILER}`]);
  assert.match(s.ejected[1].reason, /2 AI authors or committers/);
  for (const seq of [102, 103]) {
    assert.equal(board.labels(seq).status, "needs-rebase");
    assert.ok(!board.closed.some((c) => c.item === `itm_${seq}`));
  }
  const r102 = board.replies.find((r) => r.seq === 102).body;
  assert.ok(r102.includes(AI_TRAILER) && r102.includes("wip-push.sh") && !r102.includes("--reset-author"));
  const from = before.slice(0, 12);
  assert.ok(r102.includes(`\n3. \`git rebase -i --rebase-merges ${from}\` and mark each named commit \`edit\` (for a merge,`), r102);
  assert.ok(r102.includes("\n4. at each stop run `git commit --amend`, deleting its AI trailer lines, then"), r102);
  const r103 = board.replies.find((r) => r.seq === 103).body;
  // The named commits alone, from where the branch left main: no `--exec` over every commit, whoever wrote it.
  assert.ok(r103.includes(`\n3. \`git rebase -i --rebase-merges ${from}\` and mark each named commit \`edit\` (for a merge,`), r103);
  assert.ok(r103.includes("\n4. at each stop run `git commit --amend --no-edit` (adding `--reset-author` where an AI author is named), then"), r103);
  assert.ok(!r103.includes("--exec"), r103);
  // The head kept and the files checked with no merge in it too: the branch may merge main before this is followed.
  assert.ok(r103.includes("\n2. keep the branch's head from before the rebase: `git update-ref refs/worktree/pre-rebase HEAD`") && r103.includes("\n5. before you push, check that `git diff refs/worktree/pre-rebase HEAD` is empty"), r103);
  assert.ok(r103.includes("committer: Codex CLI <codex@openai.com>"));
  const history = mainHistory(fx, before);
  assert.ok(!/anthropic|openai|claude|codex/i.test(history), history);
  assert.ok(!fx.has(fx.originMain(), "t1.txt") && !fx.has(fx.originMain(), "i1.txt"));
});

test("ejected for AI attribution under a merged main: merges kept, the files checked after, every commit at fault named", (t) => {
  const fx = fixture(t);
  const ai = ["Claude Code", "noreply@anthropic.com"];
  branchOf(fx, "fix/merged", Array.from({ length: 23 }, (_, n) => ({ files: { [`f${n}.txt`]: `${n}\n` }, message: `fix: number ${n}\n`, author: ai })));
  const main = branchOf(fx, "elsewhere", [{ files: { "theirs.txt": "theirs\n" }, message: "fix: someone else's\n" }]);
  sh(fx.dev, "push", "--quiet", "origin", `${main}:refs/heads/main`);
  sh(fx.dev, "checkout", "--quiet", "fix/merged");
  sh(fx.dev, "merge", "--quiet", "--no-ff", "-m", "merge main", main);
  const head = sh(fx.dev, "rev-parse", "HEAD");
  sh(fx.dev, "push", "--quiet", "--force", "origin", "fix/merged:refs/heads/fix/merged");
  sh(fx.dev, "checkout", "--quiet", "main");
  const board = new MockBoard([post(101, "fix/merged", head)]);
  const s = runBatch(opts(fx), deps(fx, board));
  assert.deepEqual(s.ejected.map((e) => [e.seq, e.kind]), [[101, "ai-attribution"]]);
  const body = board.replies.find((r) => r.seq === 101).body;
  // The lead-in fits whatever the steps say, a branch not to be rewritten where it is too.
  assert.ok(body.includes("\nTo fix, on the branch:\n\n1. set your own"), body);
  assert.ok(body.includes(`\n2. keep the branch's head from before the rebase: \`git update-ref refs/worktree/pre-rebase HEAD\`\n3. \`git rebase -i --rebase-merges ${main.slice(0, 12)}\` and mark each named commit \`edit\` (for a merge,`), body);
  assert.ok(body.includes("\n4. at each stop run `git commit --amend --no-edit --reset-author`, then"), body);
  assert.ok(body.includes("\n5. before you push, check that `git diff refs/worktree/pre-rebase HEAD` is empty"), body);
  // Past the 20 shown, by id and what is at fault: only what is named is rewritten.
  assert.match(body, /\(and 3 more: [0-9a-f]{12} author, [0-9a-f]{12} author, [0-9a-f]{12} author\)/);
  for (const sha of sh(fx.dev, "rev-list", "--no-merges", `${main}..${head}`).split("\n")) assert.ok(body.includes(sha.slice(0, 12)), sha);
});

test("ejected for more than 20 AI trailers: an AI author past them is named as one", (t) => {
  const fx = fixture(t);
  const ai = ["Claude Code", "noreply@anthropic.com"];
  // A trailer on each of 21; the first is by an AI author too, and one more has an AI committer alone.
  const head = branchOf(fx, "fix/many", [
    ...Array.from({ length: 21 }, (_, n) => ({ files: { [`f${n}.txt`]: `${n}\n` }, message: `fix: number ${n}\n\n${AI_TRAILER}\n`, ...(n === 20 ? { author: ai } : {}) })),
    { files: { "c.txt": "c\n" }, message: "fix: committed by a tool\n", committer: ai },
  ]);
  const board = new MockBoard([post(101, "fix/many", head)]);
  const s = runBatch(opts(fx), deps(fx, board));
  assert.deepEqual(s.ejected.map((e) => [e.seq, e.kind]), [[101, "ai-attribution"]]);
  const body = board.replies.find((r) => r.seq === 101).body;
  const at = (n) => sh(fx.dev, "rev-parse", `${head}~${n}`).slice(0, 12);
  assert.ok(body.includes("(adding `--reset-author` where an AI author is named)"), body);
  assert.ok(body.includes(`- \`${at(1)} ${AI_TRAILER}\``) && !body.includes(" author: "), body);
  assert.ok(body.includes(`\n- (and 3 more: ${at(21)} trailer, ${at(0)} committer, ${at(1)} author)\n`), body);
});

test("squash: AI trailers (single or multi-commit) and AI identities are refused, not squashed away", (t) => {
  const fx = fixture(t);
  const before = fx.originMain();
  const single = branchOf(fx, "fix/single", [{ files: { "s.txt": "s\n" }, message: `feat: single\n\nBody.\n\n${AI_TRAILER}\n` }]);
  // The squash would list only subjects, dropping this body's trailer: still refused, as wip-push.sh refuses it.
  const multi = branchOf(fx, "fix/multi", [
    { files: { "m1.txt": "1\n" }, message: "feat: multi one\n" },
    { files: { "m2.txt": "2\n" }, message: "feat: multi two\n\nCo-authored-by: Gemini <gemini@google.com>\n" },
  ]);
  // A squash commit is the train's own, yet an AI-authored branch is refused all the same.
  const authored = branchOf(fx, "fix/authored", [{ files: { "a.txt": "a\n" }, message: "feat: authored\n", author: ["copilot-swe-agent[bot]", "198982749+Copilot@users.noreply.github.com"] }]);
  const ok = branchOf(fx, "fix/ok", [{ files: { "ok.txt": "ok\n" }, message: "feat: ok\n\nCo-authored-by: Claude Dupont <claude@dupont.fr>\n", author: ["Claude Coderre", "claude@coderre.ca"] }]);
  const sq = { merge_strategy: "squash" };
  const board = new MockBoard([post(101, "fix/single", single, sq), post(102, "fix/multi", multi, sq), post(103, "fix/authored", authored, sq), post(104, "fix/ok", ok, sq)]);
  const s = runBatch(opts(fx), deps(fx, board));
  assert.equal(s.status, "merged");
  assert.deepEqual(s.merged.map((m) => [m.seq, m.strategy]), [[104, "squash"]]);
  assert.deepEqual(s.ejected.map((e) => [e.seq, e.kind]), [[101, "ai-attribution"], [102, "ai-attribution"], [103, "ai-attribution"]]);
  assert.match(s.ejected[2].reason, /1 AI author or committer\)/);
  assert.equal(sh(fx.origin, "log", "-1", "--format=%B", "main"), `feat: ok\n\nCo-authored-by: Claude Dupont <claude@dupont.fr>\n\nmerge-train: lane A, item itm_104, reviewed ${ok.slice(0, 10)} (#104)`);
  const history = mainHistory(fx, before);
  assert.ok(!/anthropic|gemini|copilot/i.test(history), history);
});

/** A branch on a history of its own, sharing no commit with main, pushed to origin; its head. */
function orphanOf(fx, name, files, { message = `fix: ${name}\n`, author = null } = {}) {
  sh(fx.dev, "checkout", "--quiet", "--orphan", name);
  sh(fx.dev, "rm", "-rf", "--quiet", ".");
  write(fx.dev, files);
  sh(fx.dev, "add", "-A");
  sh(fx.dev, "commit", "--quiet", "-m", message, ...(author ? ["--author", `${author[0]} <${author[1]}>`] : []));
  const head = sh(fx.dev, "rev-parse", "HEAD");
  sh(fx.dev, "push", "--quiet", "origin", name);
  sh(fx.dev, "checkout", "--quiet", "--force", "main");
  return head;
}

test("a root that shares no commit with main is ejected alone, told to replay onto main; the rest of the batch merges", (t) => {
  const fx = fixture(t);
  const before = fx.originMain();
  const ok1 = fx.branch("fix/ok1", { "ok1.txt": "ok\n" });
  const apart = orphanOf(fx, "fix/apart", { "apart.txt": "apart\n" });
  // A squashed one, by an AI: said as unrelated alone, since most of such a history may not be its author's.
  const aiApart = orphanOf(fx, "fix/ai-apart", { "ai.txt": "ai\n" }, { message: `fix: ai\n\n${AI_TRAILER}\n`, author: ["Claude Code", "noreply@anthropic.com"] });
  sh(fx.dev, "checkout", "--quiet", "-B", "fix/on-apart", apart);
  write(fx.dev, { "on.txt": "on\n" });
  sh(fx.dev, "add", "-A");
  sh(fx.dev, "commit", "--quiet", "-m", "fix: on apart");
  const on = sh(fx.dev, "rev-parse", "HEAD");
  sh(fx.dev, "push", "--quiet", "origin", "fix/on-apart");
  sh(fx.dev, "checkout", "--quiet", "main");
  const ok2 = fx.branch("fix/ok2", { "ok2.txt": "ok\n" });
  const posts = () => [post(101, "fix/apart", apart), post(102, "fix/ok1", ok1), post(103, "fix/ai-apart", aiApart, { merge_strategy: "squash" }), post(104, "fix/on-apart", on, { stacks_on: "101" }), post(105, "fix/ok2", ok2)];

  // A dry run says the same and writes nothing.
  const dryBoard = new MockBoard(posts());
  const dry = runBatch(opts(fx, { dryRun: true }), deps(fx, dryBoard));
  assert.equal(dry.status, "dry-run");
  assert.deepEqual(dry.ejected.map((e) => [e.seq, e.kind]), [[101, "unrelated-history"], [103, "unrelated-history"]]);
  assert.equal(dryBoard.replies.length, 0);

  const board = new MockBoard(posts());
  const s = runBatch(opts(fx), deps(fx, board));
  assert.equal(s.status, "merged");
  assert.deepEqual(s.merged.map((m) => m.seq), [102, 105]);
  assert.deepEqual(s.ejected.map((e) => [e.seq, e.kind]), [[101, "unrelated-history"], [103, "unrelated-history"]]);
  assert.deepEqual(s.deferred.map((d) => d.seq), [104], "stacked on it: waits, not at fault");
  assert.deepEqual([101, 102, 103, 104, 105].map((seq) => board.labels(seq).status), ["needs-rebase", "merged", "needs-rebase", "ready", "merged"]);
  assert.ok(fx.has(fx.originMain(), "ok1.txt") && fx.has(fx.originMain(), "ok2.txt") && !fx.has(fx.originMain(), "apart.txt") && !fx.has(fx.originMain(), "ai.txt"));
  assert.equal(board.labels(LOCKS.A).lock, "free");
  for (const seq of [101, 103]) {
    const body = board.replies.find((r) => r.seq === seq).body;
    assert.ok(body.includes(`: shares no commit with ${before.slice(0, 10)} (main), so git cannot merge it.\n\nTo fix, on the branch:\n\n1. the branch shares no commit with origin/main, so do not rewrite it where it is: replay your own changes alone onto it (\`git rebase --onto origin/main <old-base>\``), body);
    assert.ok(!body.includes("rebase -i") && !body.includes("AI attribution on the branch") && !body.includes("Rebase onto `origin/main`"), body);
    assert.ok(body.includes("set the root back to `status=ready` with the new `commit`"), body);
  }
});

test("a batch of one root that shares no commit with main: ejected, not thrown and tried again", (t) => {
  const fx = fixture(t);
  const before = fx.originMain();
  const board = new MockBoard([post(101, "fix/apart", orphanOf(fx, "fix/apart", { "apart.txt": "apart\n" }))]);
  const s = runBatch(opts(fx), deps(fx, board));
  assert.equal(s.status, "all-ejected");
  assert.equal(board.labels(101).status, "needs-rebase");
  assert.equal(fx.originMain(), before);
  assert.equal(runBatch(opts(fx), deps(fx, board)).status, "idle");
});

test("sharesHistory: no shared commit is false, but on a shallow checkout or a git that fails it throws", (t) => {
  const fx = fixture(t);
  const main = fx.landOnMain({ "more.txt": "more\n" });
  const apart = orphanOf(fx, "fix/apart", { "apart.txt": "apart\n" });
  const git = makeGit(fx.dev);
  assert.equal(sharesHistory(git, `${main}~1`, main), true);
  assert.equal(sharesHistory(git, main, apart), false);
  assert.throws(() => sharesHistory(git, main, "no-such-ref"), /merge-base .* failed/);
  // A git that does not start, on that one call: code 1 as well, told apart by its error.
  const unstarted = Object.assign((args, o) => git(args, o), git, { try: (args, o = {}) => git.try(args, { ...o, cwd: join(fx.dev, "gone") }) });
  const res = unstarted.try(["merge-base", main, apart]);
  assert.deepEqual([res.code, res.error?.code], [1, "ENOENT"]);
  assert.throws(() => sharesHistory(unstarted, main, apart), /merge-base .* failed: .*ENOENT/);
  // Cut below main's tip, what a branch shares with it may not be here: never the branch's fault.
  const shallow = join(fx.dev, "..", "shallow");
  sh(fx.dev, "clone", "--quiet", "--depth", "1", "--no-single-branch", pathToFileURL(fx.origin).href, shallow);
  assert.throws(() => sharesHistory(makeGit(shallow), main, apart), /shallow checkout/);
});

/** `git`, but each `git.try` whose args `hit` picks does not start: code 1 with an error, as a real failed spawn. */
function gitUnstarted(git, hit) {
  const wrapped = (args, o) => git(args, o);
  return Object.assign(wrapped, git, {
    try: (args, o = {}) => git.try(args, hit(args) ? { ...o, cwd: join(git.repo, "gone") } : o),
  });
}

/** `git`, but each `git.try` whose args `hit` picks starts and then fails: a real git that cannot read its objects, exit 128 and no error. */
function gitBroken(git, hit) {
  const wrapped = (args, o) => git(args, o);
  return Object.assign(wrapped, git, {
    try: (args, o = {}) => git.try(args, hit(args) ? { ...o, env: { ...o.env, GIT_OBJECT_DIRECTORY: join(git.repo, "gone") } } : o),
  });
}

/** gitUnstarted for each `rev-parse` of a ref `hit` picks. */
const revParseUnstarted = (git, hit) => gitUnstarted(git, (args) => args[0] === "rev-parse" && hit(args.at(-1)));

test("revParse: no such commit is null, but a git that does not start throws", (t) => {
  const fx = fixture(t);
  const git = makeGit(fx.dev);
  const main = git(["rev-parse", "HEAD"]).trim();
  assert.equal(revParse(git, "HEAD"), main);
  assert.equal(revParse(git, "no-such-ref"), null);
  assert.equal(revParse(git, "1".repeat(40)), null);
  const unstarted = revParseUnstarted(git, () => true);
  const res = unstarted.try(["rev-parse", "--verify", "--quiet", "HEAD^{commit}"]);
  assert.deepEqual([res.code, res.stderr, res.error?.code], [1, "", "ENOENT"]);
  assert.throws(() => revParse(unstarted, "HEAD"), /git rev-parse .*HEAD.* failed: .*ENOENT/);
});

test("askGit, isAncestor, hasPath, worktreeHolding: git's no is an answer, but a git that does not start or is killed throws", (t) => {
  const fx = fixture(t);
  const git = makeGit(fx.dev);
  const was = git(["rev-parse", "HEAD"]).trim();
  const main = fx.landOnMain({ "more.txt": "more\n" });
  assert.deepEqual([isAncestor(git, was, main), isAncestor(git, main, was)], [true, false]);
  assert.deepEqual([hasPath(git, main, "more.txt"), hasPath(git, was, "more.txt")], [true, false]);
  assert.equal(worktreeHolding(git, "refs/heads/none"), null);
  const unstarted = gitUnstarted(git, () => true);
  assert.throws(() => isAncestor(unstarted, was, main), /git merge-base --is-ancestor .* failed: .*ENOENT/);
  assert.throws(() => hasPath(unstarted, main, "more.txt"), /git ls-tree .*more\.txt failed: .*ENOENT/);
  assert.throws(() => hasPath(gitBroken(git, () => true), main, "more.txt"), /git ls-tree .*more\.txt failed: fatal: /);
  assert.throws(() => worktreeHolding(unstarted, "refs/heads/main"), /git worktree list .* failed: .*ENOENT/);
  assert.throws(() => askGit({ try: () => ({ code: 137, stdout: "", stderr: "", signal: "SIGKILL" }) }, ["status"]), /git status failed: killed by SIGKILL/);
});

test("gitTreeFs: a read whose git does not start throws, never a file that is not there", (t) => {
  const fx = fixture(t);
  const git = makeGit(fx.dev);
  const fs = gitTreeFs(gitUnstarted(git, () => true), "HEAD");
  for (const read of ["exists", "readText", "readJson", "listDir"]) assert.throws(() => fs[read]("README.md"), /ENOENT/, read);
});

test("gitTreeFs: a git that starts and then fails throws too; only a path that is not there is missing", (t) => {
  const fx = fixture(t);
  const head = fx.branch("fix/x", { "dir/a.txt": "a\n", "dir/é.txt": "e\n", ":odd/b.txt": "b\n" });
  const git = makeGit(fx.dev);
  const broken = gitTreeFs(gitBroken(git, () => true), head);
  for (const read of ["exists", "readText", "readJson", "listDir"]) for (const p of ["dir/a.txt", "nope"]) assert.throws(() => broken[read](p), /git ls-tree .* failed: fatal: /, `${read} ${p}`);
  // cat-file alone failing: its folder's listing tells a file it could not read from one that is not there.
  const noBlobs = gitTreeFs(gitBroken(git, (a) => a[0] === "cat-file"), head);
  for (const read of ["readText", "readJson"]) assert.throws(() => noBlobs[read]("dir/a.txt"), /git cat-file blob .*dir\/a\.txt failed: fatal: /, read);
  assert.equal(noBlobs.readText("dir/nope"), null);

  const fs = gitTreeFs(git, head);
  // What a branch's own files may name: outside the repository, through a file, a name git would read as a pattern.
  for (const p of ["nope", "nope/a", "dir/a.txt/x", "dir/*", "../x", "/abs", ":odd/nope", ":(top)dir"]) {
    assert.deepEqual([fs.exists(p), fs.readText(p), fs.readJson(p), fs.listDir(p)], [false, null, null, []], p);
  }
  assert.deepEqual([fs.exists("dir"), fs.readText("dir"), fs.listDir("dir"), fs.listDir("dir/"), fs.listDir("dir/a.txt")], [true, null, ["a.txt", "é.txt"], ["a.txt", "é.txt"], []]);
  // A file's path with a "/" after it names no file, as in a checkout.
  for (const p of ["dir/a.txt/", "dir/a.txt//", "dir/", "nope/"]) assert.deepEqual([fs.readText(p), fs.readJson(p)], [null, null], p);
  assert.equal(fs.exists("dir/a.txt/"), false);
  assert.deepEqual([fs.exists(":odd/b.txt"), fs.readText(":odd/b.txt"), fs.readText("dir/é.txt"), fs.readText("dir/../dir/a.txt")], [true, "b\n", "e\n", "a\n"]);
  // Asked from a folder below the root, the paths are still the root's.
  mkdirSync(join(fx.dev, "dir"), { recursive: true });
  const below = makeGit(join(fx.dev, "dir"));
  assert.deepEqual([gitTreeFs(below, head).exists("dir/a.txt"), gitTreeFs(below, head).exists("a.txt")], [true, false]);
});

for (const [how, breakGit, says] of [
  ["does not start", gitUnstarted, /ENOENT/],
  ["starts and exits 128", gitBroken, /^git (?:ls-tree|cat-file) .* failed: fatal: /],
]) {
  test(`runBatch boat-warm: a red branch never merges, whichever one of its plan's git reads ${how}`, (t) => {
    const fx = fixture(t);
    const bad = fx.branch("fix/bad", { "pill/scripts/tests/bad.sh": "echo 'red in sandbox'; exit 1\n" });
    const before = fx.originMain();
    const failedOn = [];
    for (let n = 1; ; n++) {
      assert.ok(n < 200, "the plan's reads end");
      const board = new HoldBoard([post(101, "fix/bad", bad, { lane: "B" })]);
      const fake = fakeSandboxes(t);
      board.destroySandbox = (id) => fake.board.destroySandbox(id);
      const d = deps(fx, board, { runJob: (a) => fake.run(a) });
      delete d.verify;
      let reads = 0;
      let failed = null;
      const git = breakGit(d.git, (args) => {
        if (!["cat-file", "ls-tree"].includes(args[0]) || ++reads !== n) return false;
        failed = args.join(" ");
        return true;
      });
      let s = null;
      let thrown = null;
      try {
        s = runBatch(opts(fx, { lane: "B", verifyMode: "boat-warm", stateDir: join(fx.root, `state-${n}`), sandboxTtl: 28_800, sandboxSize: "large" }), { ...d, git });
      } catch (err) {
        thrown = err;
      }
      assert.equal(fx.originMain(), before, `read ${n} (${failed}): main has not moved`);
      for (const lock of [LOCKS.B, LOCKS["main-push"]]) assert.equal(board.labels(lock).lock, "free", `read ${n} (${failed})`);
      if (thrown) {
        assert.match(thrown.message, says, `read ${n} (${failed}) stops the batch`);
        assert.equal(board.labels(101).status, "ready", `read ${n} (${failed})`);
        failedOn.push(failed);
        continue;
      }
      // Checked and found red: with no read failing (the end), or a cat-file of a file that its folder says is not there.
      assert.deepEqual(s.ejected.map((e) => [e.seq, e.kind]), [[101, "verify"]], `read ${n} (${failed})`);
      if (!failed) break;
      assert.ok(breakGit === gitBroken && failed.startsWith("cat-file blob"), `read ${n} (${failed}) stops the batch`);
    }
    assert.ok(failedOn.some((a) => a.startsWith("ls-tree") && a.endsWith("bad.sh")), failedOn.join("\n"));
  });
}

test("a roster-only conflict whose git ls-tree does not start is never ejected: not by the pre-flight, not by its batch", (t) => {
  const fx = fixture(t, { roster: true });
  const beta = fx.branch("feat/beta", { "pill/plugins/integrations/beta/pill-plugin.json": '{"id":"beta"}\n', [ROSTER_PATH]: '// generated\nexport const BUNDLED = ["alpha","beta"];\n' });
  const hard = fx.branch("fix/hard", { "shared.txt": "one\nTWO-b\nthree\n" });
  const main = fx.landOnMain({ "shared.txt": "one\nTWO-main\nthree\n", "pill/plugins/integrations/gamma/pill-plugin.json": '{"id":"gamma"}\n', [ROSTER_PATH]: '// generated\nexport const BUNDLED = ["alpha","gamma"];\n' });
  const git = makeGit(fx.runner);
  git(["fetch", "--quiet", "origin"]);
  const posts = [post(101, "feat/beta", beta), post(102, "fix/hard", hard)];
  // Its `ls-tree` of the generator, or the is-ancestor before it: both are logged, and the next root is still checked.
  for (const hit of [(a) => a[0] === "ls-tree", (a) => a.includes("--is-ancestor") && a.includes(beta)]) {
    const board = new HoldBoard(posts);
    const lines = [];
    const candidates = posts.map((p) => ({ seq: p.seq, labels: { ...p.labels } }));
    const pf = preflightCandidates({ git: gitUnstarted(git, hit), board, base: main, candidates, log: (l) => lines.push(l) });
    assert.deepEqual(pf.ejected.map((e) => e.seq), [102]);
    assert.equal(board.labels(101).status, "ready");
    assert.ok(lines.some((l) => /^preflight #101: git .* failed: .*ENOENT/.test(l)), lines.join("\n"));
  }
  const board = new MockBoard([posts[0]]);
  const d = deps(fx, board);
  assert.throws(() => runBatch(opts(fx), { ...d, git: gitUnstarted(d.git, (a) => a[0] === "ls-tree") }), /git ls-tree .* failed: .*ENOENT/);
  assert.equal(board.labels(101).status, "ready");
  assert.equal(fx.originMain(), main);
  assert.equal(runBatch(opts(fx), deps(fx, board)).status, "merged");
});

test("runBatch: a git rev-parse that does not start stops the batch, its root back to ready, never ejected as missing", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  const before = fx.originMain();
  const board = new MockBoard([post(101, "fix/a", a)]);
  const d = deps(fx, board);
  const git = revParseUnstarted(d.git, (ref) => ref === `${a}^{commit}`);
  assert.throws(() => runBatch(opts(fx), { ...d, git }), /git rev-parse .* failed: .*ENOENT/);
  assert.equal(board.labels(101).status, "ready");
  assert.equal(fx.originMain(), before);
  // The same root merges once git starts again.
  const s = runBatch(opts(fx), deps(fx, board));
  assert.deepEqual([s.status, s.merged.map((m) => m.seq)], ["merged", [101]]);
});

/** `git`, but each `git.try` whose args `hit` picks finds nothing listening at its remote: a real exit 128 and no error, as for a host that does not resolve. */
function remoteDown(git, hit) {
  const wrapped = (args, o) => git(args, o);
  return Object.assign(wrapped, git, {
    try: (args, o) => git.try(hit(args) ? args.map((a) => (a === "origin" ? "http://127.0.0.1:1/x.git" : a)) : args, o),
  });
}

/** `git`, but each `git fetch` of a branch `hit` picks fails as `how` says: not started, out of time, or its remote (`ls-remote` too) not reached. */
function fetchUnanswered(git, how, hit) {
  const is = (args) => args[0] === "fetch" && hit(args.at(-1));
  if (how === "ENOENT") return gitUnstarted(git, is);
  if (how === "unable to access") return remoteDown(git, (args) => is(args) || (args[0] === "ls-remote" && hit(`${args.at(-1)}:`)));
  const wrapped = (args, o) => git(args, o);
  // A real timeout: the remote's side of the fetch sleeps past it.
  const slow = (args) => ["fetch", "--upload-pack=sleep 5; git-upload-pack", ...args.slice(1)];
  return Object.assign(wrapped, git, { try: (args, o = {}) => (is(args) ? git.try(slow(args), { ...o, timeoutMs: 200 }) : git.try(args, o)) });
}

for (const how of ["ENOENT", "ETIMEDOUT", "unable to access"]) {
  test(`runBatch: a branch whose git fetch gets no answer (${how}) waits, never ejected as missing; the rest of the batch merges`, (t) => {
    const fx = fixture(t);
    const a = fx.branch("fix/a", { "a.txt": "a\n" });
    const b = fx.branch("fix/b", { "b.txt": "b\n" });
    const board = new MockBoard([post(101, "fix/a", a), post(102, "fix/b", b), post(103, "fix/c", b, { stacks_on: "101" })]);
    const d = deps(fx, board);
    const s = runBatch(opts(fx), { ...d, git: fetchUnanswered(d.git, how, (ref) => ref.includes("fix/a:")) });
    assert.deepEqual([s.merged.map((m) => m.seq), s.ejected], [[102], []], d.lines.join("\n"));
    assert.deepEqual([board.labels(101).status, board.labels(101).batch_holder, board.labels(103).status], ["ready", undefined, "ready"]);
    assert.match(s.deferred.find((x) => x.seq === 101).reason, new RegExp(`^reviewed commit ${a} was not found; git fetch .* failed: .*${how}`));
    // Once git answers, it merges as any other.
    assert.ok(runBatch(opts(fx), deps(fx, board)).merged.some((m) => m.seq === 101));
  });
}

test("resolveCandidate: a fetch with no answer asks again only where the reviewed commit is not here; with none, no other head takes its place", (t) => {
  const fx = fixture(t);
  const old = fx.branch("fix/a", { "a.txt": "older\n" });
  sh(fx.runner, "fetch", "--quiet", "origin", "fix/a:fix/a");
  const a = fx.branch("fix/a", { "a.txt": "a\n" }, { from: "fix/a" });
  sh(fx.dev, "push", "--quiet", "origin", `${old}:refs/heads/wip/fix/a`);
  const git = makeGit(fx.runner);
  const find = (labels, hit, over = {}) => resolveCandidate(gitUnstarted(git, (x) => x[0] === "fetch" && hit(x.at(-1))), { seq: 101, labels }, { remote: "origin", lane: "A", ...over });
  const first = (ref) => ref.startsWith("+refs/heads/fix/a:");

  const here = find({ branch: "fix/a", commit: old }, () => true);
  assert.deepEqual([here.ok, here.sha], [true, old], "the reviewed commit is here: nothing to fetch");
  const away = find({ branch: "fix/a", commit: a }, () => true);
  assert.deepEqual([away.ok, away.retry], [false, true]);
  for (const hit of [() => true, first]) {
    const open = find({ branch: "fix/a" }, hit);
    assert.deepEqual([open.ok, open.retry], [false, true], "neither the older local head nor wip/'s");
    assert.match(open.reason, /^branch fix\/a was not fetched: git fetch .* failed: .*ENOENT/);
  }
  // The hub will never have it: that stands, though the remote was not heard.
  const hub = { fetchHandoff: () => ({ ok: false, gone: true, error: "no handoff gho_A" }) };
  const handoff = find({ branch: "fix/a", commit: a, handoff: "gho_A" }, () => true, { hub });
  assert.deepEqual([handoff.ok, handoff.retry], [false, undefined]);
  assert.match(handoff.reason, /no handoff gho_A; git fetch .* failed/);
  // A remote that answers that it has no such branch is still a no.
  const gone = find({ branch: "fix/gone", commit: "1".repeat(40) }, () => false);
  assert.deepEqual([gone.ok, gone.retry], [false, undefined]);
});

test("resolveCandidate: a fetch that exits 128 is a missing branch only where the remote says it has none; otherwise it asks again, and no older local head merges", (t) => {
  const fx = fixture(t);
  fx.branch("fix/a", { "a.txt": "older\n" });
  sh(fx.runner, "fetch", "--quiet", "origin", "fix/a:fix/a");
  const a = fx.branch("fix/a", { "a.txt": "a\n" }, { from: "fix/a" });
  const git = makeGit(fx.runner);
  const find = (g, labels) => resolveCandidate(g, { seq: 101, labels }, { remote: "origin", lane: "A" });
  const isFetch = (x) => x[0] === "fetch";
  const isList = (x) => x[0] === "ls-remote";
  const res = remoteDown(git, isFetch).try(["fetch", "--quiet", "origin", "+refs/heads/fix/a:refs/x"]);
  assert.deepEqual([res.code, res.error, res.signal], [128, undefined, null]);

  for (const [how, g] of [
    ["the remote is not reached", remoteDown(git, (x) => isFetch(x) || isList(x))],
    ["the fetch alone fails: the remote has the branch", remoteDown(git, isFetch)],
    ["ls-remote does not start", gitUnstarted(remoteDown(git, isFetch), isList)],
  ]) {
    const open = find(g, { branch: "fix/a" });
    assert.deepEqual([open.ok, open.retry, open.sha], [false, true, undefined], how);
    assert.match(open.reason, /^branch fix\/a was not fetched: git fetch .* failed: fatal: unable to access /, how);
    const away = find(g, { branch: "fix/a", commit: a });
    assert.deepEqual([away.ok, away.retry], [false, true], how);
  }
  // The remote answers that it has no such branch, under either name.
  for (const g of [git, remoteDown(git, isFetch)]) {
    for (const labels of [{ branch: "fix/gone" }, { branch: "fix/gone", commit: "1".repeat(40) }]) {
      const gone = find(g, labels);
      assert.deepEqual([gone.ok, gone.retry], [false, undefined]);
      assert.match(gone.reason, /was (?:not found|found neither on origin)/);
    }
  }
  // With nothing in the way, the remote's head and not the older one here.
  assert.equal(find(git, { branch: "fix/a" }).sha, a);
});

test("a `branch` label git allows no branch (a glob that matches real ones too) is ejected, never waited on; one git could not check waits", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  const git = makeGit(fx.runner);
  assert.equal(git.try(["ls-remote", "--exit-code", "origin", "refs/heads/fix/*"]).code, 0, "ls-remote reads it as a pattern");
  const find = (g, labels) => resolveCandidate(g, { seq: 101, labels }, { remote: "origin", lane: "A" });
  const down = remoteDown(git, (x) => x[0] === "fetch" || x[0] === "ls-remote");
  for (const branch of ["fix/*", "fix/?", "fix/[a]", "fix a", "fix/a..b"]) {
    for (const g of [git, down]) {
      for (const commit of [undefined, "1".repeat(40)]) {
        const r = find(g, { branch, commit });
        assert.deepEqual([r.ok, r.retry], [false, undefined], `${branch}: ${r.reason}`);
      }
    }
  }
  const unchecked = find(gitUnstarted(git, (x) => x[0] === "check-ref-format"), { branch: "fix/*" });
  assert.deepEqual([unchecked.ok, unchecked.retry], [false, true]);

  const board = new MockBoard([post(101, "fix/*", "1".repeat(40)), post(102, "fix/a", a)]);
  const s = runBatch(opts(fx), deps(fx, board));
  assert.deepEqual([s.ejected.map((e) => e.seq), s.deferred, s.merged.map((m) => m.seq)], [[101], [], [102]]);
  assert.equal(board.labels(101).status, "needs-rebase");
});

test("preflightCandidates: a root whose git rev-parse does not start is logged and left to its batch; the rest are checked", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  const b = fx.branch("fix/b", { "shared.txt": "one\nTWO-b\nthree\n" });
  const base = fx.landOnMain({ "shared.txt": "one\nTWO-main\nthree\n" });
  const posts = [post(101, "fix/a", a, { lane: "C" }), post(102, "fix/b", b, { lane: "C" })];
  const board = new HoldBoard(posts);
  const git = makeGit(fx.runner);
  git(["fetch", "--quiet", "origin"]);
  const lines = [];
  const candidates = posts.map((p) => ({ seq: p.seq, labels: { ...p.labels } }));
  const pf = preflightCandidates({ git: revParseUnstarted(git, (ref) => ref === `${a}^{commit}`), board, base, candidates, log: (l) => lines.push(l) });
  assert.deepEqual(pf.ejected.map((e) => e.seq), [102]);
  assert.equal(board.labels(101).status, "ready");
  assert.ok(lines.some((l) => /^preflight #101: git rev-parse .* failed: .*ENOENT/.test(l)), lines.join("\n"));
});

test("a root stacked on one ejected for AI attribution waits for it, back to ready", (t) => {
  const fx = fixture(t);
  const a = branchOf(fx, "fix/a", [{ files: { "a.txt": "a\n" }, message: `fix: a\n\n${AI_TRAILER}\n` }]);
  sh(fx.dev, "checkout", "--quiet", "-B", "fix/b", a);
  write(fx.dev, { "b.txt": "b\n" });
  sh(fx.dev, "add", "-A");
  sh(fx.dev, "commit", "--quiet", "-m", "fix: b on a");
  const b = sh(fx.dev, "rev-parse", "HEAD");
  sh(fx.dev, "push", "--quiet", "origin", "fix/b");
  sh(fx.dev, "checkout", "--quiet", "main");
  const before = fx.originMain();
  const board = new MockBoard([post(101, "fix/a", a), post(102, "fix/b", b, { stacks_on: "101" })]);
  const s = runBatch(opts(fx), deps(fx, board));
  assert.deepEqual(s.ejected.map((e) => [e.seq, e.kind]), [[101, "ai-attribution"]]);
  assert.deepEqual(s.deferred.map((d) => d.seq), [102]);
  assert.equal(board.labels(102).status, "ready");
  assert.equal(fx.originMain(), before);
});

/** `makeGit(repo)` that commits the train's own commits (commit-tree) as `who`: an identity the pre-flight never saw. */
function gitCommittingAs(repo, who) {
  const base = makeGit(repo);
  const as = (args, o = {}) => (args[0] === "commit-tree" ? { ...o, env: { ...o.env, ...who } } : o);
  const git = (args, o = {}) => base(args, as(args, o));
  git.try = (args, o = {}) => base.try(args, as(args, o));
  git.repo = base.repo;
  git.env = base.env;
  return git;
}

test("the push gate: an AI identity on the train's own commits stops the batch, nothing pushed, roots back to ready, a stable step", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  const before = fx.originMain();
  const board = new MockBoard([post(101, "fix/a", a)]);
  const git = gitCommittingAs(fx.runner, { GIT_COMMITTER_NAME: "Claude Opus 5.5", GIT_COMMITTER_EMAIL: "noreply@anthropic.com" });
  const s = runBatch(opts(fx), deps(fx, board, { git }));
  assert.equal(s.status, "ai-attribution");
  assert.equal(s.abort.step, AI_GUARD_STEP);
  assert.match(s.abort.step, /GIT_AUTHOR_\* and GIT_COMMITTER_\*/);
  assert.match(s.abort.tail, /^1 AI author or committer in [0-9a-f]{10}\.\.[0-9a-f]{10}:\n/);
  assert.match(s.abort.tail, /committer: Claude Opus 5\.5 <noreply@anthropic\.com>/);
  assert.deepEqual(s.ejected, []);
  assert.equal(fx.originMain(), before, "main never moved");
  assert.equal(board.labels(101).status, "ready");
  assert.equal(board.labels(LOCKS["main-push"]).lock, "free");
  assert.equal(board.labels(LOCKS.A).lock, "free");
  assert.match(humanSummary(s), /stopped \(ai-attribution\) at AI attribution guard .*: nothing pushed, every root not ejected back to ready/);
  // Without --json the findings show too (Review 2 Minor 1), in the summary and in the log alike.
  assert.match(humanSummary(s), /\n {4}1 AI author or committer in [0-9a-f]{10}\.\.[0-9a-f]{10}:\n {4}[0-9a-f]{12} committer: Claude Opus 5\.5 <noreply@anthropic\.com>/);
  const d = deps(fx, board, { git });
  runBatch(opts(fx), d);
  const stopLine = d.lines.find((l) => l.startsWith("ai-attribution at AI attribution guard"));
  assert.ok(stopLine && stopLine.endsWith(`: ${STOPPED_OUTCOME}`) && !/nothing ejected/.test(stopLine), d.lines.join("\n"));
  assert.ok(d.lines.some((l) => /^ {2}[0-9a-f]{12} committer: Claude Opus 5\.5 <noreply@anthropic\.com>$/.test(l)), d.lines.join("\n"));

  // The same hit next batch (a new tip): the same step, so main()'s backoff key repeats and grows (Review 1 P2-1).
  fx.landOnMain({ "other.txt": "other\n" });
  const again = runBatch(opts(fx), deps(fx, board, { git }));
  assert.equal(again.status, "ai-attribution");
  assert.equal(`${again.status}:${again.abort.step}`, `${s.status}:${s.abort.step}`);
  assert.notEqual(again.abort.tail, s.abort.tail, "the range and findings are in the tail");
  assert.equal(board.labels(101).status, "ready");
});

test("runner pre-flight: an AI runner identity stops before claiming, locking or verifying anything", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  const before = fx.originMain();
  const board = new MockBoard([post(101, "fix/a", a)]);
  let verified = 0;
  const git = makeGit(fx.runner, { GIT_COMMITTER_NAME: "Claude Opus 5.5", GIT_COMMITTER_EMAIL: "noreply@anthropic.com" });
  const s = runBatch(opts(fx, { verify: true }), deps(fx, board, { git, verify: () => (verified++, { ok: true }) }));
  assert.equal(s.status, "ai-attribution");
  assert.equal(s.abort.step, AI_GUARD_STEP);
  assert.equal(s.abort.tail, "runner committer: Claude Opus 5.5 <noreply@anthropic.com>");
  assert.equal(board.labelCalls.length, 0, "no root claimed, no lock taken");
  assert.equal(verified, 0);
  assert.equal(fx.originMain(), before);
  // A dry run says what a live run would do.
  const dry = runBatch(opts(fx, { dryRun: true }), deps(fx, board, { git }));
  assert.equal(dry.status, "dry-run");
  assert.ok(dry.notes.some((n) => n.includes("runner git identity is AI-attributed (committer: Claude Opus 5.5")), dry.notes.join("\n"));
});

test("runnerAiIdentity: GIT_AUTHOR_*/GIT_COMMITTER_* and user.name/user.email, not people called Claude", (t) => {
  const fx = fixture(t);
  assert.deepEqual(runnerAiIdentity(makeGit(fx.runner)), []);
  assert.deepEqual(runnerAiIdentity(makeGit(fx.runner, { GIT_AUTHOR_NAME: "Claude Dupont", GIT_AUTHOR_EMAIL: "claude@dupont.fr", GIT_COMMITTER_NAME: "Claude" })), []);
  assert.deepEqual(
    runnerAiIdentity(makeGit(fx.runner, { GIT_AUTHOR_NAME: "claude-code", GIT_COMMITTER_EMAIL: "198982749+Copilot@users.noreply.github.com" })).map((f) => f.text),
    ["author: claude-code <test@example.com>", "committer: Test <198982749+Copilot@users.noreply.github.com>"],
  );
  // user.name / user.email reach it when the environment leaves them to the config.
  sh(fx.runner, "config", "user.name", "Codex CLI");
  sh(fx.runner, "config", "user.email", "codex@openai.com");
  const env = { GIT_AUTHOR_NAME: undefined, GIT_AUTHOR_EMAIL: undefined, GIT_COMMITTER_NAME: undefined, GIT_COMMITTER_EMAIL: undefined };
  const saved = Object.fromEntries(Object.keys(env).map((k) => [k, process.env[k]]));
  for (const k of Object.keys(env)) delete process.env[k];
  try {
    assert.deepEqual(runnerAiIdentity(makeGit(fx.runner)).map((f) => f.text), ["author: Codex CLI <codex@openai.com>", "committer: Codex CLI <codex@openai.com>"]);
  } finally {
    Object.assign(process.env, saved);
  }
});

test("the re-author reply leaves a merged main's commits alone (Review 1 P2-2 repro)", (t) => {
  const fx = fixture(t);
  const before = fx.originMain();
  // An AI-authored commit, then a merge of main bringing someone else's commit, then a clean one.
  branchOf(fx, "feat", [{ files: { "one.txt": "1\n" }, message: "feat: one\n", author: ["Claude Opus 5.5", "noreply@anthropic.com"] }]);
  sh(fx.dev, "checkout", "--quiet", "main");
  write(fx.dev, { "main.txt": "theirs\n" });
  sh(fx.dev, "add", "-A");
  execFileSync("git", ["commit", "--quiet", "-m", "main: someone else's work"], { cwd: fx.dev, env: { ...process.env, GIT_AUTHOR_NAME: "Other Person", GIT_AUTHOR_EMAIL: "other@example.com" } });
  sh(fx.dev, "push", "--quiet", "origin", "main");
  sh(fx.dev, "checkout", "--quiet", "feat");
  sh(fx.dev, "merge", "--quiet", "--no-edit", "main");
  write(fx.dev, { "two.txt": "2\n" });
  sh(fx.dev, "add", "-A");
  sh(fx.dev, "commit", "--quiet", "-m", "feat: two");
  const tip = sh(fx.dev, "rev-parse", "HEAD");
  sh(fx.dev, "push", "--quiet", "--force", "origin", "feat:refs/heads/feat");
  sh(fx.dev, "checkout", "--quiet", "main");
  assert.notEqual(fx.originMain(), before);

  const board = new MockBoard([post(101, "feat", tip)]);
  const s = runBatch(opts(fx), deps(fx, board));
  assert.deepEqual(s.ejected.map((e) => [e.seq, e.kind]), [[101, "ai-attribution"]]);
  const body = board.replies.find((r) => r.seq === 101).body;
  const told = (re) => body.match(re)?.[1] ?? assert.fail(body);
  const rebase = told(/^3\. `(git rebase -i --rebase-merges [0-9a-f]{12})`/m);
  const amend = told(/^4\. at each stop run `(git commit [^`]+)`, then/m);
  const check = told(/^5\. before you push, check that `(git diff [^` ]+ HEAD)` is empty/m);
  const keep = told(/^2\. keep the branch's head from before the rebase: `(git update-ref [^`]+)`$/m);

  // Follow it as an agent would: its commands as said, `edit` on the one named commit. The branch has moved past
  // the reviewed commit by now: what came after is not a file the rebase lost.
  sh(fx.dev, "checkout", "--quiet", "feat");
  write(fx.dev, { "later.txt": "later\n" });
  sh(fx.dev, "add", "-A");
  sh(fx.dev, "commit", "--quiet", "-m", "feat: later");
  const named = told(/^- `([0-9a-f]{12}) author: /m);
  const todo = join(fx.dev, ".git", "todo.sh");
  writeFileSync(todo, `awk -v at=${named} '$1 == "pick" && index(at, $2) == 1 { sub(/^pick/, "edit") } { print }' "$1" >"$1.new" && mv "$1.new" "$1"\n`);
  const follow = (cmd) => execFileSync("bash", ["-c", cmd], { cwd: fx.dev, encoding: "utf8", env: { ...process.env, GIT_SEQUENCE_EDITOR: `sh '${todo}'`, GIT_EDITOR: "true" }, stdio: ["pipe", "pipe", "pipe"] });
  follow(keep);
  follow(rebase);
  assert.equal(sh(fx.dev, "log", "-1", "--format=%s"), "feat: one", "stopped at the named commit");
  follow(`${amend} && git rebase --continue`);
  assert.equal(sh(fx.dev, "status", "--porcelain=v2", "--branch").match(/^# branch\.head (.*)$/m)[1], "feat", "one stop, then done");
  const log = sh(fx.dev, "log", "--no-merges", "--topo-order", "--format=%s|%an", "origin/main..HEAD").split("\n");
  assert.deepEqual(log, ["feat: later|Test", "feat: two|Test", "feat: one|Test"], "the AI's commit re-authored; main's left out");
  assert.equal(sh(fx.dev, "log", "-1", "--format=%an", "origin/main"), "Other Person");
  sh(fx.dev, "merge-base", "--is-ancestor", "origin/main", "HEAD");
  assert.equal(follow(check), "", "no file changed");
  sh(fx.dev, "checkout", "--quiet", "main");
});

test("the push gate after an ejection: the ejection stands and the stop says so, never 'nothing ejected'", (t) => {
  const fx = fixture(t);
  const before = fx.originMain();
  const ok = fx.branch("fix/ok", { "ok.txt": "ok\n" });
  const bad = branchOf(fx, "fix/bad", [{ files: { "bad.txt": "bad\n" }, message: `fix: bad\n\n${AI_TRAILER}\n` }]);
  const board = new MockBoard([post(101, "fix/ok", ok), post(102, "fix/bad", bad)]);
  const git = gitCommittingAs(fx.runner, { GIT_COMMITTER_NAME: "Claude Opus 5.5", GIT_COMMITTER_EMAIL: "noreply@anthropic.com" });
  const d = deps(fx, board, { git });
  const s = runBatch(opts(fx), d);
  assert.equal(s.status, "ai-attribution");
  assert.deepEqual(s.ejected.map((e) => [e.seq, e.kind]), [[102, "ai-attribution"]]);
  assert.equal(board.labels(102).status, "needs-rebase");
  assert.equal(board.labels(101).status, "ready");
  assert.equal(fx.originMain(), before);
  const stopLine = d.lines.find((l) => l.startsWith("ai-attribution at AI attribution guard"));
  assert.ok(stopLine?.endsWith(`: ${STOPPED_OUTCOME} (1 ejected earlier in the batch stays ejected)`), d.lines.join("\n"));
  assert.ok(!d.lines.some((l) => /nothing ejected/.test(l)), d.lines.join("\n"));
  const human = humanSummary(s);
  assert.match(human, /ejected #102 fix\/bad \(ai-attribution\)/);
  assert.match(human, /stopped \(ai-attribution\) at .*: nothing pushed, every root not ejected back to ready \(1 ejected earlier in the batch stays ejected\)$/m);
});

test("stoppedOutcome: earlier ejections counted in the singular and plural, and as would-be ones on a dry run", () => {
  assert.equal(stoppedOutcome(0), STOPPED_OUTCOME);
  assert.equal(stoppedOutcome(0, true), STOPPED_OUTCOME);
  assert.equal(stoppedOutcome(1), `${STOPPED_OUTCOME} (1 ejected earlier in the batch stays ejected)`);
  assert.equal(stoppedOutcome(2), `${STOPPED_OUTCOME} (2 ejected earlier in the batch stay ejected)`);
  assert.equal(stoppedOutcome(1, true), `${STOPPED_OUTCOME} (1 earlier in the batch would be ejected)`);
  assert.equal(stoppedOutcome(3, true), `${STOPPED_OUTCOME} (3 earlier in the batch would be ejected)`);
  const s = { lane: "A", status: "ai-attribution", dryRun: true, merged: [], ejected: [{ seq: 7, branch: "fix/x", kind: "conflict", reason: "r", files: [] }], skipped: [], abort: { status: "ai-attribution", step: "s", tail: null } };
  assert.match(humanSummary(s), /would eject #7 fix\/x/);
  assert.match(humanSummary(s), /stopped \(ai-attribution\) at s: .* \(1 earlier in the batch would be ejected\)$/m);
});

test("abortTailHead: an ai-attribution stop's findings, capped; nothing for other stops", () => {
  const tail = ["2 AI commit trailers in aaaaaaaaaa..bbbbbbbbbb:", ...Array.from({ length: 12 }, (_, i) => `${String(i).padStart(12, "0")} Co-Authored-By: X`)].join("\n");
  const head = abortTailHead({ status: "ai-attribution", tail });
  assert.equal(head.length, 11);
  assert.equal(head[0], "2 AI commit trailers in aaaaaaaaaa..bbbbbbbbbb:");
  assert.equal(head[10], "(and 3 more)");
  assert.deepEqual(abortTailHead({ status: "ai-attribution", tail: "runner committer: X <x@y>" }), ["runner committer: X <x@y>"]);
  assert.deepEqual(abortTailHead({ status: "base-red", tail: "a\nb" }), []);
  assert.deepEqual(abortTailHead({ status: "ai-attribution", tail: null }), []);
  assert.deepEqual(abortTailHead(null), []);
  // The runner pre-flight's stop prints its finding in the human summary too.
  assert.match(
    humanSummary({ lane: "A", status: "ai-attribution", merged: [], ejected: [], skipped: [], abort: { status: "ai-attribution", step: AI_GUARD_STEP, tail: "runner committer: X <x@y>" } }),
    /: nothing pushed, every root not ejected back to ready\n {4}runner committer: X <x@y>$/,
  );
});

test("codeSpan: a fence longer than any backtick run inside", () => {
  assert.equal(codeSpan("abc123 Co-authored-by: X"), "`abc123 Co-authored-by: X`");
  assert.equal(codeSpan("a `b` c"), "`` a `b` c ``");
  assert.equal(codeSpan("x ``y`` z"), "``` x ``y`` z ```");
});

test("a branch whose changes are on main already (hand-squashed) is marked merged without a commit", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  const landed = fx.landOnMain({ "a.txt": "a\n" }, "fix: a (squashed by hand)");
  const board = new MockBoard([post(101, "fix/a", a)]);
  const s = runBatch(opts(fx), deps(fx, board));
  assert.equal(s.status, "merged");
  assert.equal(s.merged[0].strategy, "already-on-main");
  assert.equal(fx.originMain(), landed, "nothing new pushed");
  assert.equal(board.labels(101).status, "merged");
  assert.equal(board.labels(101).main_commit, landed);
});

test("dry run lists ready roots with no lane label, and what waits", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  const board = new MockBoard([
    post(101, "fix/a", a),
    post(102, "fix/held", a, { release_hold: "12453" }),
    { seq: 103, labels: { status: "ready", branch: "wt/no-lane", commit: a } },
  ]);
  board.readAllReady = () => board.readReady();
  const d = deps(fx, board);
  const s = runBatch(opts(fx, { dryRun: true, verify: false }), d);
  assert.deepEqual(s.unlaned, [{ seq: 103, branch: "wt/no-lane" }]);
  assert.deepEqual(s.deferred.map((x) => x.seq), [102]);
  assert.deepEqual(s.merged.map((m) => m.seq), [101]);
  assert.equal(board.labelCalls.length, 0);
});

// ---------------------------------------------------------------------------
// Step 4 fix round (Review 1 #16059, audit #16070)

const minimalBoard = (posts) => {
  // The review repro's board: no readMerging, no if_unset; CAS on `if` only.
  const msgs = new Map(Object.values(LOCKS).map((seq) => [seq, { seq, labels: { lock: "free" } }]));
  for (const p of posts) msgs.set(p.seq, { seq: p.seq, labels: { ...p.labels } });
  return {
    msgs,
    readReady: () => [...msgs.values()].map((m) => ({ seq: m.seq, labels: { ...m.labels } })),
    readMessage: (seq) => (msgs.has(seq) ? { seq, labels: { ...msgs.get(seq).labels } } : null),
    label(seq, { if: c = {}, set = {}, unset = [] }) {
      const m = msgs.get(seq);
      for (const [k, v] of Object.entries(c)) if (m.labels[k] !== String(v)) return { ok: false, error: "cas" };
      Object.assign(m.labels, set);
      for (const k of unset) delete m.labels[k];
      return { ok: true };
    },
    reply: () => ({ ok: true }),
    closeItem: () => ({ ok: true }),
    checkWatchPaths: () => ({ ok: true }),
  };
};

test("P1-1 red main (the review repro): base-red, nothing ejected, every root back to ready, nothing pushed", (t) => {
  const fx = fixture(t);
  fx.landOnMain({ MAINRED: "x\n" }, "main goes red");
  const posts = ["a", "b", "c"].map((x, i) => post(101 + i, `fix/${x}`, fx.branch(`fix/${x}`, { [`${x}.txt`]: `${x}\n` })));
  const board = minimalBoard(posts);
  const git = makeGit(fx.runner);
  const verify = ({ tip }) => (git(["ls-tree", "--name-only", tip]).split("\n").includes("MAINRED") ? { ok: false, failed: "pre-existing red step", tail: "red on main" } : { ok: true });
  const before = fx.originMain();
  const s = runBatch(
    { lane: "A", maxBatch: 8, dryRun: false, holder: "thr_REPRO", remote: "origin", main: "main", verify: true, verifyCmd: null, reverifyOnMove: false, logDir: mkdtempSync(join(fx.root, "logs-")), warmNodeModules: false, pushRetries: 1, lockRetries: 0, lockWaitMs: 0 },
    { git, board, verify, log: () => {}, sleep: () => {} },
  );
  assert.equal(s.status, "base-red");
  assert.equal(s.baseFailedStep, "pre-existing red step");
  assert.deepEqual(s.ejected, []);
  assert.deepEqual(s.merged, []);
  for (const p of posts) {
    assert.equal(board.msgs.get(p.seq).labels.status, "ready");
    assert.equal(board.msgs.get(p.seq).labels.batch_holder, undefined);
  }
  assert.equal(fx.originMain(), before);
  assert.equal(board.msgs.get(LOCKS.A).labels.lock, "free");
});

test("P1-1 real verifier: main is checked on the branches' files (explicit files, onlyStep), and a red step there ejects nobody", (t) => {
  const fx = fixture(t);
  fx.landOnMain({ "pill/scripts/tests/red.sh": "echo 'red on main'; exit 1\n" }, "a red test on main");
  const a = fx.branch("fix/a", { "pill/scripts/red/a.txt": "a\n" });
  const b = fx.branch("fix/b", { "pill/scripts/red/b.txt": "b\n" });
  const git = makeGit(fx.runner);
  sh(fx.runner, "fetch", "--quiet", "origin");
  const base = sh(fx.runner, "rev-parse", "origin/main");
  const o = opts(fx);
  const worktree = makeWorktree(git, o.logDir);
  t.after(() => worktree.dispose());
  const v = makeVerifier({ git, worktree, opts: o, log: () => {} });
  assert.equal(v({ tip: base, base }).ok, true, "planned from base..base, main checks nothing");
  const onMain = v({ tip: base, base, files: ["pill/scripts/red/a.txt"], onlyStep: "pill/scripts: red.sh" });
  assert.equal(onMain.ok, false);
  assert.equal(onMain.failed, "pill/scripts: red.sh");
  assert.equal(onMain.infra, false);

  const board = new MockBoard([post(101, "fix/a", a), post(102, "fix/b", b)]);
  const d = deps(fx, board);
  delete d.verify;
  const s = runBatch(o, d);
  assert.equal(s.status, "base-red", d.lines.join("\n"));
  assert.equal(s.baseFailedStep, "pill/scripts: red.sh");
  assert.deepEqual(s.ejected, []);
  assert.equal(board.labels(101).status, "ready");
  assert.equal(board.labels(102).status, "ready");
  assert.equal(board.replies.length, 0);
  assert.ok(d.lines.some((l) => /main red at pill\/scripts: red\.sh/.test(l)));
});

test("P1-1 infra: a killed or timed-out check runs once more, then the batch stops with nobody blamed", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  const b = fx.branch("fix/b", { "b.txt": "b\n" });
  const board = new MockBoard([post(101, "fix/a", a), post(102, "fix/b", b)]);
  let calls = 0;
  const dead = () => {
    calls++;
    return { ok: false, failed: "rust: tests pill-hub", infra: true, timedOut: true, code: 137, tail: "Killed" };
  };
  const before = fx.originMain();
  const s = runBatch(opts(fx), deps(fx, board, { verify: dead }));
  assert.equal(s.status, "infra-error");
  assert.equal(calls, 2, "retried once");
  assert.deepEqual(s.ejected, []);
  assert.equal(board.labels(101).status, "ready");
  assert.equal(board.labels(102).status, "ready");
  assert.equal(board.labels(LOCKS.A).lock, "free");
  assert.equal(fx.originMain(), before);

  // A flake: killed once, green on the retry, merges.
  const fx2 = fixture(t);
  const c = fx2.branch("fix/c", { "c.txt": "c\n" });
  const board2 = new MockBoard([post(201, "fix/c", c)]);
  let n = 0;
  const flaky = () => (++n === 1 ? { ok: false, failed: "x", infra: true, signal: "SIGKILL" } : { ok: true });
  assert.equal(runBatch(opts(fx2), deps(fx2, board2, { verify: flaky })).status, "merged");
  assert.equal(n, 2);
});

test("P1-1 infra, real verifier: a timeout and a SIGKILL are reported as infra (and stop the batch)", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  const git = makeGit(fx.runner);
  sh(fx.runner, "fetch", "--quiet", "origin");
  const base = sh(fx.runner, "rev-parse", "origin/main");
  const o = opts(fx, { verifyCmd: "sleep 5", stepTimeoutMs: 300 });
  const worktree = makeWorktree(git, o.logDir);
  t.after(() => worktree.dispose());
  const slow = makeVerifier({ git, worktree, opts: o, log: () => {} })({ tip: a, base });
  assert.equal(slow.ok, false);
  assert.equal(slow.timedOut, true);
  assert.equal(slow.infra, true);
  const killed = makeVerifier({ git, worktree, opts: opts(fx, { verifyCmd: "kill -9 $$" }), log: () => {} })({ tip: a, base });
  assert.equal(killed.ok, false);
  assert.equal(killed.code, 137);
  assert.equal(killed.infra, true);

  const board = new MockBoard([post(101, "fix/a", a)]);
  const d = deps(fx, board);
  delete d.verify;
  const s = runBatch(o, d);
  assert.equal(s.status, "infra-error");
  assert.deepEqual(s.ejected, []);
  assert.equal(board.labels(101).status, "ready");
});

test("P2-1 holder: a live run needs a stable one; a dry run may make one up", () => {
  assert.throws(() => parseArgs(["--lane", "A"]), /stable holder/);
  assert.throws(() => parseArgs(["--lane", "A", "--once"]), UsageError);
  assert.match(parseArgs(["--lane", "A", "--dry-run"]).holder, /^pill-merge-train@/);
  assert.equal(parseArgs(["--lane", "A", "--holder", "thr_H"]).holder, "thr_H");
  process.env.PILL_MERGE_TRAIN_HOLDER = "thr_ENV";
  try {
    assert.equal(parseArgs(["--lane", "A"]).holder, "thr_ENV");
  } finally {
    delete process.env.PILL_MERGE_TRAIN_HOLDER;
  }
  assert.equal(parseArgs(["--lane", "A", "--holder", "h", "--break-stale-lock", "30"]).breakStaleLockMin, 30);
  assert.equal(parseArgs(["--lane", "A", "--holder", "h"]).reverifyOnMove, "auto");
  assert.equal(parseArgs(["--lane", "A", "--holder", "h", "--reverify-on-move"]).reverifyOnMove, "always");
  assert.equal(parseArgs(["--lane", "A", "--holder", "h", "--no-reverify-on-move"]).reverifyOnMove, false);
  assert.equal(parseArgs(["--lane", "A", "--holder", "h", "--git-timeout", "30"]).gitTimeoutMs, 30_000);
});

test("P2-1 / P2-A --reclaim-own: a dead run's lock and only that run's stranded roots come back (one already landed)", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  const b = fx.branch("fix/b", { "b.txt": "b\n" });
  const c = fx.branch("fix/c", { "c.txt": "c\n" });
  // The run that died had pushed fix/a, then never labelled it.
  sh(fx.dev, "push", "--quiet", "origin", `${a}:refs/heads/main`);
  const dead = { status: "merging", batch_holder: "thr_TRAIN", batch_run: "run_dead", claimed_at: "1" };
  const mk = (lockLabels) => {
    const board = new MockBoard([
      post(101, "fix/a", a, dead),
      post(102, "fix/b", b, dead),
      post(103, "fix/c", c),
      post(104, "fix/other", c, { status: "merging", batch_holder: "thr_TRAIN", batch_run: "run_live" }),
      post(105, "fix/other", c, { status: "merging", batch_holder: "thr_SOMEONE" }),
    ]);
    board.msgs.get(LOCKS.A).labels = { kind: "merge-lock", ...lockLabels };
    return board;
  };
  // Without --reclaim-own a lock of our holder but another run is busy: it may be a live lane.
  const busy = mk({ lock: "claimed", holder: "thr_TRAIN", run: "run_dead", claimed_at: "1" });
  assert.equal(runBatch(opts(fx), deps(fx, busy)).status, "lock-busy");
  assert.equal(busy.labels(101).status, "merging");

  const board = mk({ lock: "claimed", holder: "thr_TRAIN", run: "run_dead", claimed_at: "1" });
  const d = deps(fx, board);
  const s = runBatch(opts(fx, { reclaimOwn: true, runId: "run_new" }), d);
  assert.equal(s.status, "merged", d.lines.join("\n"));
  assert.equal(s.recoveredRun, "run_dead");
  assert.deepEqual(s.recovered.sort(), [101, 102]);
  assert.deepEqual(s.merged.map((m) => [m.seq, m.strategy]), [[101, "already-on-main"], [102, "merge"], [103, "merge"]]);
  assert.equal(board.labels(101).status, "merged");
  assert.equal(board.labels(101).batch_run, undefined);
  assert.equal(board.labels(104).status, "merging", "another live run's root is never touched");
  assert.equal(board.labels(104).batch_run, "run_live");
  assert.equal(board.labels(105).status, "merging", "someone else's claim is never touched");
  assert.deepEqual(board.labels(LOCKS.A), { kind: "merge-lock", lock: "free", head: s.head });
  const took = board.writesTo(LOCKS.A).find((w) => w.if.run === "run_dead");
  assert.deepEqual(took.if, { lock: "claimed", holder: "thr_TRAIN", run: "run_dead" }, "taken by CAS on the dead run");
});

test("P2-A a lock taken by hand (no run label) is never reclaimed, even with --reclaim-own", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  const board = new MockBoard([post(101, "fix/a", a)]);
  board.msgs.get(LOCKS.A).labels = { kind: "merge-lock", lock: "claimed", holder: "thr_TRAIN" };
  const s = runBatch(opts(fx, { reclaimOwn: true }), deps(fx, board));
  assert.equal(s.status, "lock-busy");
  assert.deepEqual(board.labels(LOCKS.A), { kind: "merge-lock", lock: "claimed", holder: "thr_TRAIN" });
  assert.equal(board.labels(101).status, "ready");
  const direct = acquireLock(board, LOCKS.A, "thr_TRAIN", { reclaimOwn: true });
  assert.equal(direct.ok, false);
});

test("P2-A the review's shared-holder repro: two runs of one holder never share or free each other's lock", () => {
  const msgs = new Map([[LOCKS["main-push"], { lock: "free" }]]);
  const board = {
    readMessage: (seq) => ({ seq, labels: { ...msgs.get(seq) } }),
    label(seq, { if: c = {}, set = {}, unset = [] }) {
      const m = msgs.get(seq);
      for (const [k, v] of Object.entries(c)) if (m[k] !== String(v)) return { ok: false, error: "label_conflict" };
      Object.assign(m, set);
      for (const k of unset) delete m[k];
      return { ok: true };
    },
  };
  const H = "thr_HIVE";
  const a = acquireLock(board, LOCKS["main-push"], H); // lane A, about to push
  const b = acquireLock(board, LOCKS["main-push"], H); // lane B, same holder, while A holds it
  assert.equal(a.ok, true);
  assert.match(a.run, /^run_\d+_[0-9a-f]{8}$/);
  assert.equal(b.ok, false, "lane B waits");
  assert.equal(b.lockRun, a.run);
  assert.equal(releaseLock(board, LOCKS["main-push"], H, "b-head", b.run).ok, false, "B cannot free A's lock");
  assert.equal(msgs.get(LOCKS["main-push"]).run, a.run);
  // A lost answer: A asking again with its own run keeps it.
  assert.deepEqual(acquireLock(board, LOCKS["main-push"], H, { run: a.run }), { ok: true, run: a.run, reclaimed: true });
  assert.equal(releaseLock(board, LOCKS["main-push"], H, "a-head", a.run).ok, true);
  assert.deepEqual(msgs.get(LOCKS["main-push"]), { lock: "free", head: "a-head" });
  const c = acquireLock(board, LOCKS["main-push"], "thr_OTHER");
  assert.equal(c.ok, true, "free again for anyone");
});

test("P2-A two overlapping runs sharing a holder: neither takes the other's main-push or touches its roots", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  const board = new MockBoard([post(101, "fix/a", a), post(201, "fix/b", a, { lane: "B", status: "merging", batch_holder: "thr_TRAIN", batch_run: "run_B", claimed_at: "1" })]);
  let other = null;
  // Lane B's run (same holder) takes main-push while lane A verifies.
  const verify = () => {
    other = acquireLock(board, LOCKS["main-push"], "thr_TRAIN", { run: "run_B" });
    return { ok: true };
  };
  const before = fx.originMain();
  assert.throws(() => runBatch(opts(fx, { runId: "run_A", lockRetries: 1, reclaimOwn: true }), deps(fx, board, { verify })), /main-push lock #15957 stayed claimed by thr_TRAIN/);
  assert.equal(other.ok, true);
  assert.equal(board.labels(LOCKS["main-push"]).run, "run_B", "A neither took nor freed B's main-push");
  assert.equal(fx.originMain(), before);
  assert.equal(board.labels(101).status, "ready", "A's own root rolled back");
  assert.equal(board.labels(201).status, "merging", "B's root untouched");
  assert.equal(board.labels(201).batch_run, "run_B");
  assert.equal(board.labels(LOCKS.A).lock, "free");
  // Lane A's lock: B (same holder) is refused while A holds it.
  const lockA = acquireLock(board, LOCKS.A, "thr_TRAIN", { run: "run_A2" });
  assert.equal(lockA.ok, true);
  assert.equal(acquireLock(board, LOCKS.A, "thr_TRAIN", { run: "run_B" }).ok, false);
});

test("P2-1 --break-stale-lock: a lock older than the limit is taken from its holder by CAS, with that holder's roots", (t) => {
  const fx = fixture(t);
  const c = fx.branch("fix/c", { "c.txt": "c\n" });
  const NOW = 10 * 3_600_000;
  const mk = (lock) => {
    const board = new MockBoard([post(103, "fix/c", c, { status: "merging", batch_holder: "thr_DEAD", claimed_at: String(NOW - 7_200_000) }), post(105, "fix/c", c)]);
    board.msgs.get(LOCKS.A).labels = { kind: "merge-lock", ...lock };
    return board;
  };
  const stale = { lock: "claimed", holder: "thr_DEAD", claimed_at: String(NOW - 7_200_000) };
  // Not asked to break, a recent claim, or no claimed_at at all: busy.
  for (const [lock, min] of [
    [stale, null],
    [{ ...stale, claimed_at: String(NOW - 60_000) }, 30],
    [{ lock: "claimed", holder: "thr_DEAD" }, 30],
  ]) {
    const board = mk(lock);
    const s = runBatch(opts(fx, { breakStaleLockMin: min }), deps(fx, board, { now: () => NOW }));
    assert.equal(s.status, "lock-busy");
    assert.equal(board.labels(LOCKS.A).holder, "thr_DEAD");
    assert.equal(board.labels(103).status, "merging");
  }
  const board = mk(stale);
  const s = runBatch(opts(fx, { breakStaleLockMin: 30 }), deps(fx, board, { now: () => NOW }));
  assert.equal(s.status, "merged");
  assert.equal(s.recoveredLockFrom, "thr_DEAD");
  assert.equal(s.recoveredRun, null);
  assert.deepEqual(s.recovered, [103]);
  assert.equal(board.labels(103).status, "merged");
  assert.equal(board.labels(LOCKS.A).lock, "free");
  const breaking = board.writesTo(LOCKS.A).find((w) => w.if.holder === "thr_DEAD");
  assert.deepEqual(breaking.if, { lock: "claimed", holder: "thr_DEAD" }, "broken by CAS on the old holder");
});

test("P2-1 git timeouts: every fetch, ls-remote and push carries one, and makeGit forwards it", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  const real = makeGit(fx.runner);
  const calls = [];
  const git = (args, o) => real(args, o);
  git.try = (args, o = {}) => {
    if (["fetch", "ls-remote", "push"].includes(args[0])) calls.push([args[0], o.timeoutMs]);
    return real.try(args, o);
  };
  git.repo = real.repo;
  const board = new MockBoard([post(101, "fix/a", a), post(102, "fix/gone", "1".repeat(40))]);
  const s = runBatch(opts(fx, { gitTimeoutMs: 4321 }), { ...deps(fx, board), git });
  assert.equal(s.status, "merged");
  assert.deepEqual(s.ejected.map((e) => [e.seq, e.kind]), [[102, "missing"]]);
  for (const cmd of ["push", "ls-remote"]) assert.ok(calls.some((c) => c[0] === cmd), cmd);
  assert.ok(calls.filter((c) => c[0] === "fetch").length >= 3);
  for (const c of calls) assert.equal(c[1], 4321, `${c[0]} without the timeout`);
  const hung = real.try(["-c", "alias.zz=!sleep 5", "zz"], { timeoutMs: 200 });
  assert.equal(hung.timedOut, true);
  assert.equal(hung.infra, true);
});

function jsFixture(t) {
  const fx = fixture(t);
  fx.landOnMain(
    {
      "pill/client/app/package.json": JSON.stringify({ name: "app", private: true, scripts: { build: "true" } }) + "\n",
      "pill/client/app/package-lock.json": '{"lockfileVersion":3,"v":1}\n',
      "pill/scripts/tests/other.sh": "exit 0\n",
    },
    "js app",
  );
  return fx;
}

/** A verifier that is red while every one of `bad` is in the tree. */
function treeVerifier(fx, bad = null) {
  const git = makeGit(fx.runner);
  const calls = [];
  const verify = (args) => {
    calls.push(args);
    if (verify.hook) verify.hook(calls.length, args);
    const names = git(["ls-tree", "-r", "--name-only", args.tip]).split("\n");
    return bad && bad.every((f) => names.includes(f)) ? { ok: false, failed: "pill/client/app: build", tail: "TS2305" } : { ok: true };
  };
  verify.calls = calls;
  return verify;
}

test("P2-2 main moved by a disjoint change: pushed without re-verifying", (t) => {
  const fx = jsFixture(t);
  const a = fx.branch("fix/a", { "pill/client/app/src/a.ts": "export const a = 1;\n" });
  const board = new MockBoard([post(101, "fix/a", a)]);
  const verify = treeVerifier(fx);
  verify.hook = (n) => n === 1 && fx.landOnMain({ "pill/scripts/tests/other.sh": "exit 0 # lane B\n" }, "lane B");
  const d = deps(fx, board, { verify });
  const s = runBatch(opts(fx), d);
  assert.equal(s.status, "merged", d.lines.join("\n"));
  assert.equal(verify.calls.length, 1);
  assert.ok(d.lines.some((l) => /disjoint/.test(l)));
});

test("P2-2 main moved by an overlapping change: main-push let go, re-verified, taken again; green pushes, red ejects", (t) => {
  const fx = jsFixture(t);
  const a = fx.branch("fix/a", { "pill/client/app/src/a.ts": "export const a = 1;\n" });
  const board = new MockBoard([post(101, "fix/a", a)]);
  const verify = treeVerifier(fx);
  const lockDuringReverify = [];
  verify.hook = (n) => {
    if (n === 1) fx.landOnMain({ "pill/client/app/src/b.ts": "export const b = 1;\n" }, "lane C touches the app");
    else lockDuringReverify.push(board.labels(LOCKS["main-push"]).lock);
  };
  const d = deps(fx, board, { verify });
  const s = runBatch(opts(fx), d);
  assert.equal(s.status, "merged", d.lines.join("\n"));
  assert.equal(verify.calls.length, 2);
  assert.deepEqual(lockDuringReverify, ["free"], "main-push is not held while verifying");
  assert.ok(d.lines.some((l) => /overlaps this batch's checks \(js:pill\/client\/app\)/.test(l)));
  const head = fx.originMain();
  assert.ok(fx.has(head, "pill/client/app/src/a.ts") && fx.has(head, "pill/client/app/src/b.ts"));
  assert.equal(board.writesTo(LOCKS["main-push"]).filter((w) => w.set.lock === "claimed").length, 2, "taken twice");

  // Red together (b.ts removed an export a.ts needs): main alone is green, so the branch is ejected; nothing pushed.
  const fx2 = jsFixture(t);
  const a2 = fx2.branch("fix/a", { "pill/client/app/src/a.ts": "import { gone } from './b';\n" });
  const board2 = new MockBoard([post(201, "fix/a", a2)]);
  const v2 = treeVerifier(fx2, ["pill/client/app/src/a.ts", "pill/client/app/src/b.ts"]);
  let moved = null;
  v2.hook = (n) => n === 1 && (moved = fx2.landOnMain({ "pill/client/app/src/b.ts": "export {};\n" }, "lane C"));
  const s2 = runBatch(opts(fx2), deps(fx2, board2, { verify: v2 }));
  assert.equal(s2.status, "all-ejected");
  assert.deepEqual(s2.ejected.map((e) => [e.seq, e.kind]), [[201, "verify"]]);
  assert.equal(fx2.originMain(), moved);
  assert.equal(board2.labels(LOCKS["main-push"]).lock, "free");
});

function rustFixture(t) {
  const fx = fixture(t);
  fx.landOnMain(
    {
      // Two workspaces: the root one (zeron-engine) and pill/'s (pill-hub, pill-record).
      "Cargo.toml": '[workspace]\nmembers = ["crates/engine"]\n',
      "crates/engine/Cargo.toml": '[package]\nname = "zeron-engine"\n',
      "crates/engine/src/lib.rs": "\n",
      "pill/Cargo.toml": "[workspace]\n",
      "pill/crates/hub/Cargo.toml": '[package]\nname = "pill-hub"\n',
      "pill/crates/hub/src/lib.rs": "\n",
      "pill/crates/record/Cargo.toml": '[package]\nname = "pill-record"\n',
      "pill/crates/record/src/lib.rs": "\n",
      // The merge train's own tests: a Rust change plans the compiled-in drift guard (scripts:compiled-in).
      "pill/scripts/tests/pill-merge-train.test.mjs": "// the guard\n",
    },
    "two rust workspaces",
  );
  return fx;
}

test("#33453 P2-R2-1 reverifyKeys/reverifyOverlap: the drift guard ties no two Rust plans together, but a table edit to a Rust change", () => {
  const fs = fakeFs({
    "Cargo.toml": "[workspace]\n",
    "crates/engine/Cargo.toml": '[package]\nname = "zeron-engine"\n',
    "pill/Cargo.toml": "[workspace]\n",
    "pill/crates/hub/Cargo.toml": '[package]\nname = "pill-hub"\n',
    "pill/crates/record/Cargo.toml": '[package]\nname = "pill-record"\n',
    "pill/client/app/package.json": JSON.stringify({ scripts: { build: "true" } }),
    "pill/scripts/tests/pill-merge-train.test.mjs": "",
  });
  const plan = (files) => planVerification(files, fs);
  const hub = plan(["pill/crates/hub/src/a.rs"]);
  const engine = plan(["crates/engine/src/lib.rs"]);
  const record = plan(["pill/crates/record/src/lib.rs"]);
  assert.ok(stepKeys(hub).has("scripts:compiled-in") && stepKeys(engine).has("scripts:compiled-in"), "both plan the guard");
  assert.equal(sharedKey(stepKeys(hub), stepKeys(engine)), "scripts:compiled-in", "the overlap stepKeys alone would see");
  assert.deepEqual([...reverifyKeys(hub)], ["rust:pill/Cargo.toml"]);
  // Another workspace: disjoint. The same one: overlaps, by its workspace.
  assert.equal(reverifyOverlap(hub, engine), null);
  assert.equal(reverifyOverlap(hub, record), "rust:pill/Cargo.toml");
  // A Rust change against an edit to what the guard checks against (COMPILED_IN_ELSEWHERE in the script, its
  // test): the guard may go red together, either way round. Against client code: nothing.
  const table = plan(["pill/scripts/pill-merge-train.mjs"]);
  assert.ok(stepKeys(table).has("scripts:node") && !stepKeys(table).has("scripts:compiled-in"));
  assert.equal(reverifyOverlap(hub, table), "scripts:compiled-in");
  assert.equal(reverifyOverlap(table, engine), "scripts:compiled-in");
  assert.equal(reverifyOverlap(hub, plan(["pill/client/app/src/main.ts"])), null);
  // Two table edits share scripts:node as ever.
  assert.equal(reverifyOverlap(table, plan(["pill/scripts/tests/pill-merge-train.test.mjs"])), "scripts:node");
});

test("#33453 P2-R2-1 a Rust batch in one workspace, main moved by Rust in another: disjoint, pushed after one verify", (t) => {
  const fx = rustFixture(t);
  const a = fx.branch("fix/hub", { "pill/crates/hub/src/lib.rs": "pub fn a() {}\n" });
  const board = new MockBoard([post(101, "fix/hub", a)]);
  const verify = treeVerifier(fx);
  verify.hook = (n) => n === 1 && fx.landOnMain({ "crates/engine/src/lib.rs": "pub fn e() {}\n" }, "lane B: the engine");
  const d = deps(fx, board, { verify });
  const s = runBatch(opts(fx), d);
  assert.equal(s.status, "merged", d.lines.join("\n"));
  assert.equal(verify.calls.length, 1, d.lines.join("\n"));
  assert.ok(d.lines.some((l) => /main's move is disjoint from this batch's checks/.test(l)), d.lines.join("\n"));
  assert.ok(!d.lines.some((l) => /scripts:compiled-in/.test(l)));
  const head = fx.originMain();
  assert.ok(fx.has(head, "pill/crates/hub/src/lib.rs") && fx.has(head, "crates/engine/src/lib.rs"));

  // The same workspace: overlaps by it, and is verified again.
  const fx2 = rustFixture(t);
  const b = fx2.branch("fix/hub", { "pill/crates/hub/src/lib.rs": "pub fn a() {}\n" });
  const board2 = new MockBoard([post(201, "fix/hub", b)]);
  const v2 = treeVerifier(fx2);
  v2.hook = (n) => n === 1 && fx2.landOnMain({ "pill/crates/record/src/lib.rs": "pub fn r() {}\n" }, "lane C: pill-record");
  const d2 = deps(fx2, board2, { verify: v2 });
  const s2 = runBatch(opts(fx2), d2);
  assert.equal(s2.status, "merged", d2.lines.join("\n"));
  assert.equal(v2.calls.length, 2);
  assert.ok(d2.lines.some((l) => /overlaps this batch's checks \(rust:pill\/Cargo\.toml\)/.test(l)), d2.lines.join("\n"));
});

function fakeHub(t) {
  const dir = mkdtempSync(join(tmpdir(), "pill-merge-train-fakehub-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const logFile = join(dir, "calls.jsonl");
  const js = join(dir, "fake-hub.mjs");
  writeFileSync(
    js,
    `import { appendFileSync } from "node:fs";
const args = process.argv.slice(2);
appendFileSync(${JSON.stringify(logFile)}, JSON.stringify(args) + "\\n");
console.log("pill-hub: connecting"); // noise before the answer: the last line is the JSON
const at = (k) => (args.includes(k) ? args[args.indexOf(k) + 1] : null);
const out = (v) => console.log(JSON.stringify(v));
if (args[0] === "board" && args[1] === "read") {
  if (args.includes("lane=Z")) out({ ok: true, result: { threads: [], more: true, next_before: 500 } });
  else {
    const pages = { null: [300, true, 300], 300: [200, true, 200], 200: [100, false, null] };
    const [seq, more, next] = pages[at("--before")];
    out({ ok: true, result: { threads: [{ root: { seq, labels: { status: args.includes("status=merging") ? "merging" : "ready", lane: "A", branch: "b" + seq } } }], more, next_before: next } });
  }
} else if (args[0] === "board" && args[1] === "label" && args[2] === "999") {
  out({ ok: false, error: { code: "label_conflict", reason: "lock is claimed, not free" } });
  process.exit(1);
} else out({ ok: true, result: {} });
`,
  );
  const bin = join(dir, "pill-hub");
  writeFileSync(bin, `#!/bin/sh\nexec ${JSON.stringify(process.execPath)} ${JSON.stringify(js)} "$@"\n`);
  chmodSync(bin, 0o755);
  const calls = () => (existsSync(logFile) ? readFileSync(logFile, "utf8").trim().split("\n").map((l) => JSON.parse(l)) : []);
  return { bin, calls };
}

test("P2-3 / M7 CliBoard: --fields seq,labels, every page to the oldest, --as-thread, --project, last-line JSON, failed CAS", (t) => {
  const hub = fakeHub(t);
  const board = new CliBoard({ bin: hub.bin, token: "tok_SECRET", project: "prj_X" });
  assert.deepEqual(board.readReady("A").map((m) => m.seq), [300, 200, 100]);
  const reads = hub.calls();
  assert.equal(reads.length, 3);
  for (const a of reads) {
    assert.deepEqual(a.slice(0, 3), ["board", "read", "waves/merges"]);
    for (const [k, v] of [["--fields", "seq,labels"], ["--project", "prj_X"], ["--as-thread", "tok_SECRET"]]) assert.equal(a[a.indexOf(k) + 1], v, `${k} in ${a}`);
    assert.ok(a.includes("status=ready") && a.includes("lane=A") && a.includes("--json"));
    assert.ok(!a.includes("--view"), "no full bodies");
  }
  assert.equal(reads[0].includes("--before"), false);
  assert.equal(reads[1][reads[1].indexOf("--before") + 1], "300");
  assert.equal(reads[2][reads[2].indexOf("--before") + 1], "200");
  assert.deepEqual(board.readMerging("A").map((m) => m.labels.status), ["merging", "merging", "merging"]);
  assert.throws(() => board.readReady("Z"), /paging did not move back/);

  const conflict = board.label(999, { if: { lock: "free" }, set: { lock: "claimed" } });
  assert.equal(conflict.ok, false);
  assert.match(conflict.error, /label_conflict/);
  assert.deepEqual(board.label(5, { if: { lock: "free" }, set: { lock: "claimed", holder: "h" }, unset: ["head"], ifUnset: ["x"] }), { ok: true });
  const lab = hub.calls().pop();
  assert.deepEqual(lab.slice(0, 3), ["board", "label", "5"]);
  for (const [k, v] of [["--set", "lock=claimed"], ["--unset", "head"], ["--if", "lock=free"], ["--if-unset", "x"]]) assert.equal(lab[lab.indexOf(k) + 1], v);
  assert.equal(lab[lab.indexOf("--set", lab.indexOf("--set") + 1) + 1], "holder=h");
  assert.deepEqual(board.closeItem("itm_1", "merged"), { ok: true });
  const close = hub.calls().pop();
  assert.deepEqual(close.slice(0, 2), ["cmd", "item.close"]);
  assert.deepEqual(JSON.parse(close[2]), { item: "itm_1", proof: { kind: "manual", note: "merged" } });
  board.checkWatchPaths(["a.txt"], "abc");
  assert.deepEqual(JSON.parse(hub.calls().pop()[2]), { paths: ["a.txt"], commit: "abc", project: "prj_X" });
  board.checkWatchPaths(["a.txt"], "abc", "pill-tech/pill");
  assert.deepEqual(JSON.parse(hub.calls().pop()[2]), { paths: ["a.txt"], commit: "abc", repo: "pill-tech/pill", project: "prj_X" });
});

test("P2-4 node_modules: stamped with the lockfile hash; another lockfile (a bisect prefix) installs again", (t) => {
  const root = mkdtempSync(join(tmpdir(), "pill-merge-train-nm-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const repo = join(root, "runner");
  const dir = join(root, "wt");
  const count = join(root, "ci.count");
  write(repo, { "pkg/package-lock.json": "v1\n" });
  write(dir, { "pkg/package-lock.json": "v1\n" });
  const ciCmd = `echo ci >> ${count}; mkdir -p node_modules; touch node_modules/installed`;
  const ci = () => (existsSync(count) ? readFileSync(count, "utf8").trim().split("\n").length : 0);
  const prep = (extra = {}) => prepareNodeModules({ repo, dir, pkg: "pkg", warm: false, ciCmd, env: { PATH: process.env.PATH }, ...extra });
  assert.equal(prep().how, "installed");
  assert.equal(readFileSync(join(dir, "pkg/node_modules", LOCKHASH_FILE), "utf8").trim(), createHash("sha256").update("v1\n").digest("hex"));
  assert.equal(prep().how, "stamped");
  assert.equal(ci(), 1);
  write(dir, { "pkg/package-lock.json": "v2\n" }); // the full stack bumped a dependency
  assert.equal(prep().how, "installed");
  write(dir, { "pkg/package-lock.json": "v1\n" }); // a prefix without the bump
  assert.equal(prep().how, "installed", "not the bumped install");
  assert.equal(prep({ forceCi: true }).how, "installed", "package.json/lockfile touched: always fresh");
  assert.equal(ci(), 4);

  // Through the real verifier across two checkouts (bump, then a prefix without it).
  const fx = jsFixture(t);
  const bump = fx.branch("fix/bump", { "pill/client/app/package-lock.json": '{"lockfileVersion":3,"v":2}\n', "pill/client/app/src/x.ts": "x\n" });
  const other = fx.branch("fix/other", { "pill/client/app/src/y.ts": "y\n" });
  const git = makeGit(fx.runner);
  sh(fx.runner, "fetch", "--quiet", "origin");
  const base = sh(fx.runner, "rev-parse", "origin/main");
  const count2 = join(fx.root, "ci2.count");
  const o = opts(fx, { npmCiCmd: `echo ci >> ${count2}; mkdir -p node_modules`, warmNodeModules: false });
  const worktree = makeWorktree(git, o.logDir);
  t.after(() => worktree.dispose());
  const v = makeVerifier({ git, worktree, opts: o, log: () => {} });
  assert.equal(v({ tip: bump, base }).ok, true);
  assert.equal(v({ tip: other, base }).ok, true);
  assert.equal(v({ tip: other, base }).ok, true);
  assert.equal(readFileSync(count2, "utf8").trim().split("\n").length, 2, "bump installs, the prefix installs again, then it is stamped");
});

test("P2-4 node_modules: a warm link is removed before npm ci, which never touches the runner's install", (t) => {
  const fx = jsFixture(t);
  const other = fx.branch("fix/other", { "pill/client/app/src/y.ts": "y\n" });
  const touch = fx.branch("fix/pkg", { "pill/client/app/package.json": JSON.stringify({ name: "app", private: true, scripts: { build: "true" }, x: 1 }) + "\n" });
  const git = makeGit(fx.runner);
  sh(fx.runner, "fetch", "--quiet", "origin");
  sh(fx.runner, "checkout", "--quiet", "-B", "main", "origin/main");
  const base = sh(fx.runner, "rev-parse", "origin/main");
  const runnerNm = join(fx.runner, "pill/client/app/node_modules");
  write(fx.runner, { "pill/client/app/node_modules/marker": "runner's own\n" });
  const o = opts(fx, { npmCiCmd: "mkdir -p node_modules; touch node_modules/installed", warmNodeModules: true });
  const worktree = makeWorktree(git, o.logDir);
  t.after(() => worktree.dispose());
  const v = makeVerifier({ git, worktree, opts: o, log: () => {} });
  assert.equal(v({ tip: other, base }).ok, true);
  const wtNm = join(worktree.dir, "pill/client/app/node_modules");
  assert.equal(lstatSync(wtNm).isSymbolicLink(), true, "same lockfile, nothing touched: linked warm");
  assert.equal(v({ tip: touch, base }).ok, true);
  assert.equal(lstatSync(wtNm).isSymbolicLink(), false, "package.json touched: the link is gone, a real install");
  assert.ok(existsSync(join(wtNm, "installed")));
  assert.ok(existsSync(join(runnerNm, "marker")), "the runner's install is untouched");
  assert.ok(!existsSync(join(runnerNm, "installed")));
  assert.ok(!existsSync(join(runnerNm, LOCKHASH_FILE)));
});

test("P2-5 / M5 verify env: allowlisted toolchain vars and the train's own, never tokens or git credentials", (t) => {
  const secrets = { PILL_THREAD_TOKEN: "tok", GH_TOKEN: "ghp", GITHUB_TOKEN: "ghs", GIT_ASKPASS: "/askpass", SSH_AUTH_SOCK: "/agent", PILL_HUB_BIN: "/hub", AWS_SECRET_ACCESS_KEY: "aws", ANTHROPIC_API_KEY: "sk", CARGO_REGISTRY_TOKEN: "crates", NODE_AUTH_TOKEN: "npm" };
  const kept = { CARGO_HOME: "/x/cargo", RUSTUP_HOME: "/x/rustup", LC_ALL: "C", npm_config_cache: "/x/npm", PILL_E2E_BUILD_NODE: "0" };
  const env = buildVerifyEnv({ PATH: "/bin", HOME: "/h", ...secrets, ...kept }, { CI: "1", PILL_MERGE_TRAIN_TIP: "abc" });
  for (const k of Object.keys(secrets)) assert.equal(env[k], undefined, k);
  assert.deepEqual(env, { PATH: "/bin", HOME: "/h", ...kept, CI: "1", PILL_MERGE_TRAIN_TIP: "abc" });

  const saved = {};
  for (const [k, v] of Object.entries({ ...secrets, CARGO_HOME: "/x/cargo" })) {
    saved[k] = process.env[k];
    process.env[k] = v;
  }
  t.after(() => {
    for (const [k, v] of Object.entries(saved)) {
      if (v === undefined) delete process.env[k];
      else process.env[k] = v;
    }
  });
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n", "b.txt": "b\n" });
  const git = makeGit(fx.runner);
  sh(fx.runner, "fetch", "--quiet", "origin");
  const base = sh(fx.runner, "rev-parse", "origin/main");
  const out = join(fx.root, "env.txt");
  const o = opts(fx, { verifyCmd: `env > ${out}`, lane: "C" });
  const worktree = makeWorktree(git, o.logDir);
  t.after(() => worktree.dispose());
  assert.equal(makeVerifier({ git, worktree, opts: o, log: () => {} })({ tip: a, base }).ok, true);
  const seen = Object.fromEntries(
    readFileSync(out, "utf8")
      .split(/\n(?=[A-Za-z_][A-Za-z0-9_]*=)/)
      .map((l) => [l.slice(0, l.indexOf("=")), l.slice(l.indexOf("=") + 1).replace(/\n$/, "")]),
  );
  for (const k of Object.keys(secrets)) assert.equal(seen[k], undefined, `${k} leaked`);
  assert.ok(seen.PATH);
  assert.equal(seen.CI, "1");
  assert.equal(seen.CARGO_HOME, "/x/cargo");
  assert.equal(seen.PILL_MERGE_TRAIN_BASE, base);
  assert.equal(seen.PILL_MERGE_TRAIN_TIP, a);
  assert.equal(seen.PILL_MERGE_TRAIN_LANE, "C");
  assert.equal(seen.PILL_MERGE_TRAIN_FILES, "a.txt\nb.txt");
  assert.equal(readFileSync(seen.PILL_MERGE_TRAIN_FILES_FILE, "utf8"), "a.txt\nb.txt\n");
});

test("M1 roster conflict without the generator in the tree is a real conflict", (t) => {
  const fx = fixture(t);
  fx.landOnMain({ [ROSTER_PATH]: "// generated\n[]\n" });
  const a = fx.branch("feat/a", { [ROSTER_PATH]: "// generated\n['a']\n" });
  const b = fx.branch("feat/b", { [ROSTER_PATH]: "// generated\n['b']\n" });
  const board = new MockBoard([post(101, "feat/a", a), post(102, "feat/b", b)]);
  const s = runBatch(opts(fx), deps(fx, board));
  assert.deepEqual(s.ejected.map((e) => [e.seq, e.kind, e.files]), [[102, "conflict", [ROSTER_PATH]]]);
  assert.doesNotMatch(fx.show(fx.originMain(), ROSTER_PATH), /<<<<<<<|>>>>>>>/);
});

test("M2 roster generator failure: bisected to the branch that broke it; on main itself, base-red", (t) => {
  const fx = fixture(t, { roster: true });
  const good = fx.branch("feat/beta", { "pill/plugins/integrations/beta/pill-plugin.json": '{"id":"beta"}\n' });
  const bad = fx.branch("feat/gamma", { "pill/plugins/integrations/gamma/pill-plugin.json": "{ not json\n" });
  const board = new MockBoard([post(101, "feat/beta", good), post(102, "feat/gamma", bad)]);
  const d = deps(fx, board);
  const s = runBatch(opts(fx), d);
  assert.equal(s.status, "merged", d.lines.join("\n"));
  assert.deepEqual(s.ejected.map((e) => [e.seq, e.kind]), [[102, "verify"]]);
  assert.match(s.ejected[0].reason, new RegExp(ROSTER_STEP));
  assert.equal(fx.show(fx.originMain(), ROSTER_PATH), '// generated\nexport const BUNDLED = ["alpha","beta"];');

  const fx2 = fixture(t, { roster: true });
  fx2.landOnMain({ "pill/plugins/integrations/zeta/pill-plugin.json": "{ broken on main\n" });
  const ok = fx2.branch("feat/beta", { "pill/plugins/integrations/beta/pill-plugin.json": '{"id":"beta"}\n' });
  const board2 = new MockBoard([post(201, "feat/beta", ok)]);
  const s2 = runBatch(opts(fx2), deps(fx2, board2));
  assert.equal(s2.status, "base-red");
  assert.equal(s2.baseFailedStep, ROSTER_STEP);
  assert.deepEqual(s2.ejected, []);
  assert.equal(board2.labels(201).status, "ready");

  assert.deepEqual([0, 1, 2, 40].map((n) => backoffMs(60_000, n)), [60_000, 120_000, 240_000, 1_800_000]);
});

// A generated file committed with a conflict marker that the generator does not write again (here the
// roster-only generator never touches icons.gen.ts): regeneration leaves the marker in place.
const MARKED_ICONS = '// generated\n<<<<<<< ours\nexport const ICONS = {"a":1};\n=======\nexport const ICONS = {"b":2};\n>>>>>>> theirs\n';

test("R1-M1 a conflict marker left on main in a generated file the generator skips: base-red, nobody blamed", (t) => {
  const fx = fixture(t, { roster: true });
  fx.landOnMain({ [ICONS_PATH]: MARKED_ICONS }, "bad hand merge");
  const ok = fx.branch("feat/beta", { "pill/plugins/integrations/beta/pill-plugin.json": '{"id":"beta"}\n' });
  const ok2 = fx.branch("feat/gamma", { "pill/plugins/integrations/gamma/pill-plugin.json": '{"id":"gamma"}\n' });
  const board = new MockBoard([post(301, "feat/beta", ok), post(302, "feat/gamma", ok2)]);
  const before = fx.originMain();
  const d = deps(fx, board);
  const s = runBatch(opts(fx), d);
  assert.equal(s.status, "base-red", d.lines.join("\n"));
  assert.equal(s.baseFailedStep, ROSTER_STEP);
  assert.match(s.abort.tail, /conflict markers in .*icons\.gen\.ts/);
  assert.deepEqual(s.ejected, [], "neither branch is blamed for main's marker");
  assert.equal(fx.originMain(), before, "nothing pushed");
  assert.equal(board.labels(301).status, "ready");
  assert.equal(board.labels(302).status, "ready");
  assert.equal(board.labels(LOCKS.A).lock, "free");
});

test("R1-M1 rosterRunsOn / leftoverMarkers: the generator exiting 0 is not enough while a marker is left", (t) => {
  const fx = fixture(t, { roster: true });
  const clean = fx.originMain();
  const marked = fx.landOnMain({ [ICONS_PATH]: MARKED_ICONS }, "bad hand merge");
  sh(fx.runner, "fetch", "--quiet", "origin", "main");
  const git = makeGit(fx.runner);
  const wt = makeWorktree(git, fx.root);
  t.after(() => wt.dispose());
  assert.deepEqual(rosterRunsOn(wt, clean), { ok: true });
  const r = rosterRunsOn(wt, marked);
  assert.equal(r.ok, false, "the generator exits 0 here, but icons.gen.ts keeps main's marker");
  assert.match(r.tail, /conflict markers in .*icons\.gen\.ts/);
  assert.ok(!r.infra, "a marker is a red check, never an infra failure");
  assert.deepEqual(leftoverMarkers(wt.dir), [ICONS_PATH], "roster.gen.ts was written again; icons.gen.ts kept its marker");
  rosterRunsOn(wt, clean);
  assert.deepEqual(leftoverMarkers(wt.dir), []);
});

test("R1-Note the regeneration commit's paths reach the wiki watch-path check", (t) => {
  const fx = fixture(t, { roster: true });
  // Adds an integration without writing the roster: only the train's regeneration commit changes roster.gen.ts.
  const a = fx.branch("feat/beta", { "pill/plugins/integrations/beta/pill-plugin.json": '{"id":"beta"}\n' });
  const board = new MockBoard([post(401, "feat/beta", a)]);
  const d = deps(fx, board);
  const s = runBatch(opts(fx), d);
  assert.equal(s.status, "merged", d.lines.join("\n"));
  assert.equal(fx.log()[0], "chore(integrations): regenerate roster.gen.ts");
  assert.deepEqual(board.watched, [{ paths: ["pill/plugins/integrations/beta/pill-plugin.json", ROSTER_PATH].sort(), commit: fx.originMain() }]);
});

test("touchesIntegrations: a manifest under the integrations, or the roster generator itself", () => {
  assert.equal(ROSTER_GEN, "pill/client/app/tools/gen-integrations-roster.mjs");
  assert.equal(touchesIntegrations([ROSTER_GEN]), true);
  assert.equal(touchesIntegrations(["pill/plugins/integrations/beta/pill-plugin.json"]), true);
  assert.equal(touchesIntegrations(["pill/client/app/brand-icons/x.svg"]), true, "a brand's mark is the generator's to read");
  assert.equal(touchesIntegrations(["pill/client/app/tools/other.mjs", "README.md"]), false);
  assert.equal(touchesIntegrations([]), false);
});

test("AMN-3 FU a change to the roster generator alone regenerates the roster on the stack", (t) => {
  const fx = fixture(t, { roster: true });
  // The generator now writes a second line: only the train's regeneration commit brings roster.gen.ts in step.
  const gen = ROSTER_GEN_SRC.replace('"// generated\\nexport const BUNDLED = "', '"// generated\\n// v2\\nexport const BUNDLED = "');
  assert.notEqual(gen, ROSTER_GEN_SRC, "the generator changed");
  const a = fx.branch("feat/gen", { [ROSTER_GEN]: gen });
  const board = new MockBoard([post(501, "feat/gen", a)]);
  const d = deps(fx, board);
  const s = runBatch(opts(fx), d);
  assert.equal(s.status, "merged", d.lines.join("\n"));
  assert.equal(fx.log()[0], "chore(integrations): regenerate roster.gen.ts");
  assert.equal(fx.show(fx.originMain(), ROSTER_PATH), '// generated\n// v2\nexport const BUNDLED = ["alpha"];');
});

// itm_01MAAGBWY3ZT6P1MJPNHT7TPFS: INT-10 reached main with roster.gen.ts and icons.gen.ts behind its manifests (Lane C
// Batch 127b was stacked by hand, outside this train). Every lane's run regenerates them; any other merge runs the guard.
for (const lane of ["A", "B", "C", "C-leaf"]) {
  test(`roster on every lane: a lane ${lane} batch adding an integration regenerates roster.gen.ts and icons.gen.ts`, (t) => {
    const fx = fixture(t, { icons: true });
    const a = fx.branch("feat/gamma", { "pill/plugins/integrations/gamma/pill-plugin.json": '{"id":"gamma"}\n', "pill/plugins/integrations/gamma/icon.svg": "<svg/>\n" });
    const board = new MockBoard([post(601, "feat/gamma", a, { lane })]);
    const d = deps(fx, board);
    const s = runBatch(opts(fx, { lane, preflightLookahead: 0, adoptLeafFromC: false }), d);
    assert.equal(s.status, "merged", d.lines.join("\n"));
    assert.equal(fx.log()[0], "chore(integrations): regenerate roster.gen.ts and icons.gen.ts");
    assert.equal(fx.show(fx.originMain(), ROSTER_PATH), '// generated\nexport const BUNDLED = ["alpha","beta","gamma"];');
    assert.equal(fx.show(fx.originMain(), ICONS_PATH), '// generated\nexport const ICONS = {"gamma":"<svg/>"};');
  });
}

/** The runner clone with origin fetched, a guard worktree, and `guard(base, tip)`. */
function guardRig(t, fx) {
  sh(fx.runner, "fetch", "--quiet", "origin", "+refs/heads/*:refs/remotes/origin/*");
  const git = makeGit(fx.runner);
  const wt = makeWorktree(git, fx.root);
  t.after(() => wt.dispose());
  return { git, guard: (base, tip) => rosterGuard({ git, worktree: wt, base, tip }) };
}

test("rosterGuard: clean when roster.gen.ts and icons.gen.ts match the plugins, touched or not", (t) => {
  const fx = fixture(t, { icons: true });
  const main = fx.originMain();
  const other = fx.branch("fix/readme", { "README.md": "readme 2\n" });
  const { guard } = guardRig(t, fx);
  const r = guard("origin/main", other);
  assert.equal(r.status, "clean");
  assert.equal(r.ok, true);
  assert.equal(r.touched, false);
  assert.equal(r.commit, other);
  assert.equal(r.base, main);
});

test("rosterGuard: a branch adding an integration without the generated files is drift; the commit writes them", (t) => {
  const fx = fixture(t, { icons: true });
  const tip = fx.branch("feat/gamma", { "pill/plugins/integrations/gamma/pill-plugin.json": '{"id":"gamma"}\n', "pill/plugins/integrations/gamma/icon.svg": "<svg/>\n" });
  const { git, guard } = guardRig(t, fx);
  const r = guard("origin/main", tip);
  assert.equal(r.status, "drift");
  assert.equal(r.ok, false);
  assert.equal(r.touched, true);
  assert.equal(r.inherited, false);
  assert.deepEqual(r.files, ["pill/plugins/integrations/gamma/icon.svg", "pill/plugins/integrations/gamma/pill-plugin.json"]);
  assert.deepEqual(r.generated, [ICONS_PATH, ROSTER_PATH]);
  assert.equal(git(["rev-parse", `${r.commit}^`]).trim(), tip, "one commit on the tip");
  assert.equal(git(["log", "-1", "--format=%s", r.commit]).trim(), "chore(integrations): regenerate roster.gen.ts and icons.gen.ts");
  assert.equal(git(["show", `${r.commit}:${ROSTER_PATH}`]), '// generated\nexport const BUNDLED = ["alpha","beta","gamma"];\n');
  // Re-running the guard on its own commit regenerates nothing: the files it wrote are what the plugins make.
  assert.equal(guard("origin/main", r.commit).status, "clean");
});

// d07ceaed was merged by hand, its checks picked by hand: client/sync's and the web app's, not pill/agent-skill's, which
// the train plans for client/sync/src/frames.ts. pill-agent.mjs was behind on main until 82fa5a56.
test("rosterGuard: lists the checks the train would run on a hand merge, pill/agent-skill's for a client/sync change", (t) => {
  const fx = fixture(t);
  fx.landOnMain({
    "pill/agent-skill/package.json": JSON.stringify({ scripts: { test: "true" } }),
    "pill/client/sync/package.json": JSON.stringify({ scripts: { build: "true" } }),
    "pill/client/sync/src/frames.ts": "export const VERSION = 1;\n",
  }, "packages");
  const tip = fx.branch("feat/frames", { "pill/client/sync/src/frames.ts": "export const VERSION = 2;\n" });
  const { guard } = guardRig(t, fx);
  const r = guard("origin/main", tip);
  assert.equal(r.ok, true, "listed, not run: the exit code is the roster's alone");
  assert.deepEqual(r.checks.map((c) => c.name), ["pill/client/sync: build", "pill/agent-skill: check"]);
  assert.deepEqual(r.checks[1], { name: "pill/agent-skill: check", cwd: "pill/agent-skill", cmd: "npm test" });

  const cli = spawnSync(process.execPath, [SCRIPT, "--roster-guard", "--tip", tip], { cwd: fx.runner, encoding: "utf8", env: { ...process.env, PILL_THREAD: "" } });
  assert.equal(cli.status, 0, cli.stdout + cli.stderr);
  assert.match(cli.stdout, /the train would run 2 check\(s\) on [0-9a-f]{10}\.\.[0-9a-f]{10}; none is run here/);
  assert.match(cli.stdout, /^ {2}pill\/agent-skill: check: \(cd pill\/agent-skill && npm test\)$/m);
});

test("rosterGuard: a drift main already carries is reported (inherited) on a tip that touches no integration", (t) => {
  const fx = fixture(t, { roster: true });
  // A hand merge landed a manifest without the roster: every later tip inherits it.
  fx.landOnMain({ "pill/plugins/integrations/beta/pill-plugin.json": '{"id":"beta"}\n' }, "hand merge");
  const tip = fx.branch("fix/readme", { "README.md": "readme 2\n" });
  const { guard } = guardRig(t, fx);
  const r = guard("origin/main", tip);
  assert.equal(r.status, "drift");
  assert.equal(r.touched, false);
  assert.equal(r.inherited, true);
  assert.deepEqual(r.generated, [ROSTER_PATH]);

  // The tip alone plans nothing: the checks listed are the regenerated commit's, and the line names that range.
  assert.deepEqual(planVerification(["README.md"], gitTreeFs(makeGit(fx.runner), tip)), []);
  assert.deepEqual(r.checks.map((c) => c.name), ["integrations: roster.gen.ts check"]);
  const cli = spawnSync(process.execPath, [SCRIPT, "--roster-guard", "--tip", tip], { cwd: fx.runner, encoding: "utf8", env: { ...process.env, PILL_THREAD: "" } });
  assert.equal(cli.status, 1, cli.stdout + cli.stderr);
  const fixed = /or push ([0-9a-f]{40}),/.exec(cli.stdout)?.[1];
  assert.ok(fixed && fixed !== tip, cli.stdout);
  assert.ok(cli.stdout.includes(`the train would run 1 check(s) on ${r.base.slice(0, 10)}..${fixed.slice(0, 10)}; none is run here`), cli.stdout);
});

test("rosterGuard: the checks are planned from its worktree, as from the commit's tree, not a git process a file", (t) => {
  const fx = fixture(t, { icons: true });
  const tip = fx.branch("feat/gamma", { "pill/plugins/integrations/gamma/pill-plugin.json": '{"id":"gamma"}\n', "pill/scripts/tests/x.test.mjs": "" });
  const { git } = guardRig(t, fx);
  const calls = [];
  const counted = Object.assign((args, o) => (calls.push(args), git(args, o)), { try: (args, o) => (calls.push(args), git.try(args, o)) });
  const wt = makeWorktree(counted, fx.root);
  t.after(() => wt.dispose());
  const r = rosterGuard({ git: counted, worktree: wt, base: "origin/main", tip });
  assert.equal(r.status, "drift");
  assert.deepEqual(calls.filter(([cmd]) => cmd === "ls-tree" || cmd === "cat-file").map((a) => a.at(-1)), [ROSTER_GEN], "the generator's own look alone");
  const want = planVerification(changedFiles(git, r.base, r.commit), gitTreeFs(git, r.commit)).map(({ name, cwd, cmd }) => ({ name, cwd, cmd }));
  assert.ok(want.length > 1, JSON.stringify(want));
  assert.deepEqual(r.checks, want);
});

test("rosterGuard: a failing generator or a leftover conflict marker is an error, never clean", (t) => {
  const fx = fixture(t, { icons: true });
  const badJson = fx.branch("feat/bad", { "pill/plugins/integrations/bad/pill-plugin.json": "{not json\n" });
  const r = guardRig(t, fx).guard("origin/main", badJson);
  assert.equal(r.status, "error");
  assert.equal(r.ok, false);
  assert.match(r.error, /roster regeneration failed/);

  // This generator writes roster.gen.ts alone: a marker a hand merge left in icons.gen.ts stays, and is red.
  const fx2 = fixture(t, { roster: true });
  const marked = fx2.branch("fix/marked", { [ICONS_PATH]: MARKED_ICONS });
  const m = guardRig(t, fx2).guard("origin/main", marked);
  assert.equal(m.status, "error");
  assert.equal(m.ok, false);
  assert.match(m.error, /conflict markers in .*icons\.gen\.ts/);
  assert.ok(m.checks.length > 0, "what the train would run is listed all the same");

  // A worktree that cannot be made is reported as an error too, not thrown.
  const { git } = guardRig(t, fx2);
  const broken = { checkout: () => { throw new Error("no space left"); } };
  const w = rosterGuard({ git, worktree: broken, base: "origin/main", tip: marked });
  assert.deepEqual([w.status, w.ok, w.error, w.checks], ["error", false, "no space left", []]);
});

test("rosterGuard: a checkout that fails once the drift is known is an error that keeps the regenerated commit", (t) => {
  const fx = fixture(t, { icons: true });
  const tip = fx.branch("feat/gamma", { "pill/plugins/integrations/gamma/pill-plugin.json": '{"id":"gamma"}\n' });
  const { git } = guardRig(t, fx);
  const wt = makeWorktree(git, fx.root);
  t.after(() => wt.dispose());
  // The tip is checked out (its plan, then the generator); the regenerated commit is not.
  const full = { checkout: (sha) => { if (sha !== tip) throw new Error("no space left"); return wt.checkout(sha); } };
  const r = rosterGuard({ git, worktree: full, base: "origin/main", tip });
  assert.deepEqual([r.status, r.ok, r.error, r.checks], ["error", false, "no space left", []]);
  assert.notEqual(r.commit, tip);
  assert.equal(git(["rev-parse", `${r.commit}^`]).trim(), tip);
  assert.deepEqual(r.generated, [ROSTER_PATH]);

  // From the command line, by a hook that refuses that checkout: reported, the commit named, nothing moved.
  writeFileSync(join(fx.runner, ".git/hooks/post-checkout"), `#!/bin/sh\n[ "$2" = ${tip} ] || { echo "no space left" >&2; exit 1; }\n`, { mode: 0o755 });
  sh(fx.runner, "branch", "--quiet", "batch", tip);
  const cli = (...args) => spawnSync(process.execPath, [SCRIPT, "--roster-guard", "--tip", "batch", "--fix", ...args], { cwd: fx.runner, encoding: "utf8", env: { ...process.env, PILL_THREAD: "" } });
  const said = cli();
  assert.equal(said.status, 1, said.stdout + said.stderr);
  assert.match(said.stdout, /^roster-guard: FAILED: .*no space left/m);
  assert.match(said.stdout, /^roster-guard: .*roster\.gen\.ts behind the plugins, written again in [0-9a-f]{40}; .*rerun$/m);
  assert.doesNotMatch(said.stdout, /the train would run/);
  const json = JSON.parse(cli("--json").stdout);
  assert.equal(json.status, "error");
  assert.equal(sh(fx.runner, "rev-parse", `${json.commit}^`), tip);
  assert.equal(sh(fx.runner, "rev-parse", "batch"), tip);
});

test("rosterGuard: a base with no merge base with the tip is still reported as a commit SHA", (t) => {
  const fx = fixture(t, { icons: true });
  const tip = fx.branch("fix/readme", { "README.md": "readme 2\n" });
  const { git, guard } = guardRig(t, fx);
  // An unrelated root commit: merge-base fails, and the fallback resolves the ref instead of echoing its name.
  const emptyTree = git(["hash-object", "-w", "-t", "tree", "--stdin"], { input: "" }).trim();
  const orphan = git(["commit-tree", emptyTree, "-m", "orphan"]).trim();
  git(["branch", "--quiet", "orphan", orphan]);
  const r = guard("orphan", tip);
  assert.equal(r.base, orphan);
  assert.match(r.base, /^[0-9a-f]{40}$/);
});

test("rosterGuard: a tree without the roster generator has nothing to check", (t) => {
  const fx = fixture(t);
  const tip = fx.branch("feat/x", { "pill/plugins/integrations/x/pill-plugin.json": '{"id":"x"}\n' });
  const { guard } = guardRig(t, fx);
  const r = guard("origin/main", tip);
  assert.equal(r.status, "no-generator");
  assert.equal(r.ok, true);
  assert.equal(r.touched, true);

  // Its checkout failing is an error too, not thrown.
  const { git } = guardRig(t, fx);
  const broken = { checkout: () => { throw new Error("no space left"); } };
  const w = rosterGuard({ git, worktree: broken, base: "origin/main", tip });
  assert.deepEqual([w.status, w.ok, w.error, w.commit, w.checks], ["error", false, "no space left", tip, []]);
});

test("rosterGuard: a drifted tip is an error, never no-generator, when git does not start; --fix moves nothing it could not ask about", (t) => {
  const fx = fixture(t, { icons: true });
  const tip = fx.branch("feat/gamma", { "pill/plugins/integrations/gamma/pill-plugin.json": '{"id":"gamma"}\n' });
  const { git, guard } = guardRig(t, fx);
  const wt = makeWorktree(git, fx.root);
  t.after(() => wt.dispose());
  const ask = (hit) => rosterGuard({ git: gitUnstarted(git, hit), worktree: wt, base: "origin/main", tip });
  const r = ask((a) => a[0] === "ls-tree");
  assert.deepEqual([r.status, r.ok, r.commit], ["error", false, tip]);
  assert.match(r.error, /git ls-tree .* failed: .*ENOENT/);
  assert.throws(() => ask((a) => a[0] === "merge-base"), /git merge-base .* failed: .*ENOENT/);

  // The branch is checked out in a linked worktree: a listing that did not run is not "checked out nowhere".
  const drift = guard("origin/main", tip);
  assert.equal(drift.status, "drift");
  const linked = join(fx.root, "linked");
  git(["worktree", "add", "--quiet", "-b", "batch", linked, tip]);
  for (const cmd of ["worktree", "symbolic-ref", "rev-parse"]) {
    const fix = advanceRef(gitUnstarted(git, (a) => a[0] === cmd), "batch", tip, drift.commit);
    assert.equal(fix.moved, false, cmd);
    assert.match(fix.why, new RegExp(`git ${cmd} .* failed: .*ENOENT`));
    assert.equal(sh(fx.runner, "rev-parse", "batch"), tip, cmd);
  }
});

test("parseArgs --roster-guard: no lane or holder; --base/--tip/--fix are its alone", () => {
  const o = parseArgs(["--roster-guard", "--base", "origin/main", "--tip=feat/x", "--fix", "--json"]);
  assert.equal(o.rosterGuard, true);
  assert.equal(o.guardBase, "origin/main");
  assert.equal(o.guardTip, "feat/x");
  assert.equal(o.guardFix, true);
  assert.equal(o.lane, null);
  assert.throws(() => parseArgs(["--roster-guard", "--lane", "A"]), /takes no --lane/);
  assert.throws(() => parseArgs(["--lane", "A", "--holder", "h", "--fix"]), /--roster-guard's/);
  assert.throws(() => parseArgs(["--lane", "A", "--holder", "h", "--tip", "HEAD"]), /--roster-guard's/);
  // Lane-only flags beside it are refused, not ignored: `--dry-run --fix` must not move HEAD.
  for (const extra of [["--dry-run"], ["--once"], ["--holder", "h"], ["--max-batch", "2"], ["--verify"], ["--self-test"], ["--interval=5"]]) {
    assert.throws(() => parseArgs(["--roster-guard", ...extra, "--fix"]), (err) => err instanceof UsageError && err.message.includes(`not ${extra[0].split("=")[0]}`), extra.join(" "));
  }
  const all = parseArgs(["--roster-guard", "--base", "b", "--tip", "t", "--fix", "--json", "--repo", ".", "--remote", "up", "--main", "trunk"]);
  assert.deepEqual([all.repo, all.remote, all.main], [".", "up", "trunk"]);
  assert.equal(parseArgs(["--roster-guard", "--help"]).help, true);
});

test("CLI --roster-guard: exit 1 on drift; --fix fast-forwards HEAD (or a branch not checked out) and exits 0", (t) => {
  const fx = fixture(t, { icons: true });
  const tip = fx.branch("feat/gamma", { "pill/plugins/integrations/gamma/pill-plugin.json": '{"id":"gamma"}\n' });
  const node = (args) => spawnSync(process.execPath, [SCRIPT, "--roster-guard", ...args], { cwd: fx.runner, encoding: "utf8", env: { ...process.env, PILL_THREAD: "" } });
  sh(fx.runner, "fetch", "--quiet", "origin", "+refs/heads/*:refs/remotes/origin/*");
  sh(fx.runner, "checkout", "--quiet", "-B", "batch", tip);

  const check = node([]);
  assert.equal(check.status, 1, check.stdout + check.stderr);
  assert.match(check.stdout, /DRIFT: .*roster\.gen\.ts .*behind the plugins; 1 integration file\(s\) changed/);
  assert.equal(sh(fx.runner, "rev-parse", "HEAD"), tip, "a check moves nothing");

  const json = JSON.parse(node(["--json"]).stdout);
  assert.equal(json.status, "drift");

  const fixed = node(["--fix"]);
  assert.equal(fixed.status, 0, fixed.stdout + fixed.stderr);
  assert.match(fixed.stdout, /fixed: .* HEAD -> [0-9a-f]{40}/);
  assert.equal(sh(fx.runner, "rev-parse", "HEAD^"), tip);
  assert.equal(sh(fx.runner, "status", "--porcelain"), "", "the checkout follows HEAD");
  assert.equal(readFileSync(join(fx.runner, ROSTER_PATH), "utf8"), '// generated\nexport const BUNDLED = ["alpha","beta","gamma"];\n');
  const again = node([]);
  assert.equal(again.status, 0, again.stdout + again.stderr);
  assert.match(again.stdout, /roster-guard: clean/);

  // A branch that is not checked out moves by compare-and-set; the checkout stays where it is.
  sh(fx.runner, "branch", "--quiet", "-f", "other", tip);
  const head = sh(fx.runner, "rev-parse", "HEAD");
  const branch = node(["--tip", "other", "--fix"]);
  assert.equal(branch.status, 0, branch.stdout + branch.stderr);
  assert.match(branch.stdout, /refs\/heads\/other -> /);
  assert.equal(sh(fx.runner, "rev-parse", "other^"), tip);
  assert.equal(sh(fx.runner, "rev-parse", "HEAD"), head);

  // A ref the guard cannot move (a remote-tracking one) is left alone: still exit 1, the fixed commit named.
  const remote = node(["--tip", "origin/feat/gamma", "--fix"]);
  assert.equal(remote.status, 1, remote.stdout + remote.stderr);
  assert.match(remote.stdout, /not moved \(origin\/feat\/gamma is not a local branch\); the fixed commit is [0-9a-f]{40}/);

  const usage = node(["--tip", "nope"]);
  assert.equal(usage.status, 2);
});

test("CLI --roster-guard: AI attribution on what main would gain (a hand merge's commits, or the guard's own fixed commit) is exit 1 and moves nothing", (t) => {
  const fx = fixture(t, { icons: true });
  const node = (args, env = {}) => spawnSync(process.execPath, [SCRIPT, "--roster-guard", ...args], { cwd: fx.runner, encoding: "utf8", env: { ...process.env, PILL_THREAD: "", ...env } });
  const AI = { GIT_COMMITTER_NAME: "Claude Opus 5.5", GIT_COMMITTER_EMAIL: "noreply@anthropic.com" };

  // A clean roster, but the hand-made batch carries an AI trailer: no drift, still refused.
  const clean = branchOf(fx, "fix/hand", [{ files: { "hand.txt": "h\n" }, message: `fix: by hand\n\n${AI_TRAILER}\n` }]);
  sh(fx.runner, "fetch", "--quiet", "origin", "+refs/heads/*:refs/remotes/origin/*");
  sh(fx.runner, "checkout", "--quiet", "-B", "batch", clean);
  const r1 = node([]);
  assert.equal(r1.status, 1, r1.stdout + r1.stderr);
  assert.match(r1.stdout, /roster-guard: clean/);
  assert.match(r1.stdout, new RegExp(`AI ATTRIBUTION: 1 AI commit trailer in [0-9a-f]{10}\\.\\.${clean.slice(0, 10)}; not for main`));
  assert.ok(r1.stdout.includes(`  ${clean.slice(0, 12)} ${AI_TRAILER}`), r1.stdout);
  assert.deepEqual(JSON.parse(node(["--json"]).stdout).ai, [{ kind: "trailer", commit: clean.slice(0, 12), text: AI_TRAILER }]);

  // A drift whose fixed commit the guard itself would make as an AI committer: refused, HEAD not moved.
  const tip = fx.branch("feat/gamma", { "pill/plugins/integrations/gamma/pill-plugin.json": '{"id":"gamma"}\n' });
  sh(fx.runner, "fetch", "--quiet", "origin", "+refs/heads/*:refs/remotes/origin/*");
  sh(fx.runner, "checkout", "--quiet", "-B", "batch", tip);
  const r2 = node(["--fix"], AI);
  assert.equal(r2.status, 1, r2.stdout + r2.stderr);
  assert.match(r2.stdout, /DRIFT: .*not moved \(AI attribution on the commits main would gain\); the fixed commit is [0-9a-f]{40}/);
  assert.match(r2.stdout, /AI ATTRIBUTION: 1 AI author or committer in /);
  assert.match(r2.stdout, /committer: Claude Opus 5\.5 <noreply@anthropic\.com>/);
  assert.equal(sh(fx.runner, "rev-parse", "HEAD"), tip, "nothing moved");
  // The same with a person's identity goes through.
  const r3 = node(["--fix"]);
  assert.equal(r3.status, 0, r3.stdout + r3.stderr);
  assert.doesNotMatch(r3.stdout, /AI ATTRIBUTION/);
});

test("CLI --roster-guard --fix: a branch checked out in another linked worktree is refused, never moved under it", (t) => {
  const fx = fixture(t, { icons: true });
  const tip = fx.branch("feat/gamma", { "pill/plugins/integrations/gamma/pill-plugin.json": '{"id":"gamma"}\n' });
  const node = (args) => spawnSync(process.execPath, [SCRIPT, "--roster-guard", ...args], { cwd: fx.runner, encoding: "utf8", env: { ...process.env, PILL_THREAD: "" } });
  sh(fx.runner, "fetch", "--quiet", "origin", "+refs/heads/*:refs/remotes/origin/*");
  const linked = join(mkdtempSync(join(tmpdir(), "pill-roster-linked-")), "wt");
  sh(fx.runner, "worktree", "add", "--quiet", "-b", "drifted", linked, tip);
  t.after(() => spawnSync("git", ["-C", fx.runner, "worktree", "remove", "--force", linked]));
  const head = sh(fx.runner, "rev-parse", "HEAD");

  const r = node(["--tip", "drifted", "--fix"]);
  assert.equal(r.status, 1, r.stdout + r.stderr);
  assert.match(r.stdout, /not moved \(drifted is checked out in .*wt\); the fixed commit is [0-9a-f]{40}/);
  assert.equal(sh(fx.runner, "rev-parse", "drifted"), tip, "the ref stays where the linked checkout is");
  assert.equal(sh(fx.runner, "rev-parse", "HEAD"), head, "the main checkout is untouched");
  assert.equal(sh(linked, "status", "--porcelain"), "", "no staged revert of the regenerated files in the linked worktree");
  assert.equal(sh(linked, "rev-parse", "HEAD"), tip);
});

test("M3 a root stacked on one that left the batch waits (back to ready), at any depth; a conflict or a red check", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "shared.txt": "one\nTWO-a\nthree\n" });
  const child = fx.branch("fix/child", { "child.txt": "c\n" }, { from: "fix/a" });
  const grandchild = fx.branch("fix/grand", { "grand.txt": "g\n" }, { from: "fix/child" });
  const other = fx.branch("fix/other", { "o.txt": "o\n" });
  fx.landOnMain({ "shared.txt": "one\nTWO-main\nthree\n" });
  const board = new MockBoard([post(101, "fix/a", a), post(102, "fix/child", child, { stacks_on: "101" }), post(103, "fix/grand", grandchild, { stacks_on: "#102" }), post(104, "fix/other", other)]);
  const s = runBatch(opts(fx), deps(fx, board));
  assert.deepEqual(s.ejected.map((e) => e.seq), [101]);
  assert.deepEqual(s.deferred.map((d) => d.seq), [102, 103]);
  assert.deepEqual(s.merged.map((m) => m.seq), [104]);
  assert.equal(board.labels(102).status, "ready");
  assert.equal(board.labels(103).status, "ready");
  assert.equal(board.labels(101).status, "needs-rebase");
  assert.ok(!fx.has(fx.originMain(), "child.txt"));

  const fx2 = fixture(t);
  const p = fx2.branch("fix/p", { BROKEN: "x\n" });
  const c = fx2.branch("fix/c", { "c.txt": "c\n" }, { from: "fix/p" });
  const o = fx2.branch("fix/o", { "o.txt": "o\n" });
  const board2 = new MockBoard([post(201, "fix/p", p), post(202, "fix/c", c, { stacks_on: "201" }), post(203, "fix/o", o)]);
  const s2 = runBatch(opts(fx2), deps(fx2, board2));
  assert.deepEqual(s2.ejected.map((e) => [e.seq, e.kind]), [[201, "verify"]]);
  assert.deepEqual(s2.deferred.map((d) => d.seq), [202]);
  assert.deepEqual(s2.merged.map((m) => m.seq), [203]);
  assert.equal(board2.labels(202).status, "ready");
});

test("M4 a branch merged at its reviewed commit says so in its merged reply", (t) => {
  const fx = fixture(t);
  const reviewed = fx.branch("fix/x", { "x.txt": "1\n" });
  fx.branch("fix/x", { "x.txt": "2\n" }, { from: "fix/x" });
  const board = new MockBoard([post(101, "fix/x", reviewed)]);
  runBatch(opts(fx), deps(fx, board));
  assert.match(board.replies.find((r) => r.seq === 101).body, /Merged to `main`[\s\S]*moved past the reviewed commit/);
});

test("M8 a toolchain or cargo config change checks every workspace under it", () => {
  const fs = fakeFs({
    "Cargo.toml": "[workspace]\n",
    "rust-toolchain.toml": "",
    "crates/harness/Cargo.toml": '[package]\nname = "zeron-harness"\n',
    "pill/Cargo.toml": "[workspace]\n",
    "pill/desktop/Cargo.toml": '[workspace]\n\n[package]\nname = "pill-desktop"\n',
    "pill/crates/hub/Cargo.toml": '[package]\nname = "pill-hub"\n',
  });
  const all = ["rust: cargo check Cargo.toml", "rust: cargo check pill/Cargo.toml", "rust: cargo check pill/desktop/Cargo.toml"];
  assert.deepEqual(planVerification(["rust-toolchain.toml"], fs).map((s) => s.name), all);
  assert.deepEqual(planVerification([".cargo/config.toml"], fs).map((s) => s.name), all);
  assert.deepEqual(planVerification(["pill/rust-toolchain"], fs).map((s) => s.name), all.slice(1));
  assert.deepEqual(planVerification(["pill/.cargo/config"], fs).map((s) => s.name), all.slice(1));
});

test("M8 the desktop shell's cargo steps write its placeholders first, when the tree has the script", () => {
  const tree = {
    "Cargo.toml": "[workspace]\n",
    "rust-toolchain.toml": "",
    "pill/Cargo.toml": "[workspace]\n",
    "pill/desktop/Cargo.toml": '[workspace]\n\n[package]\nname = "pill-desktop"\n',
    "pill/desktop/scripts/placeholders.sh": "",
    "pill/scripts/boat-rust-env.sh": "",
  };
  const prep = "bash pill/desktop/scripts/placeholders.sh && ";
  const env = ". pill/scripts/boat-rust-env.sh && ";
  const cmds = (files, fs) => Object.fromEntries(planVerification(files, fs).map((s) => [s.name, s.cmd]));

  const whole = cmds(["rust-toolchain.toml"], fakeFs(tree));
  assert.equal(whole["rust: cargo check pill/desktop/Cargo.toml"], `${env}${prep}cd pill/desktop && cargo check --locked --workspace --all-targets`);
  assert.equal(whole["rust: cargo check Cargo.toml"], `${env}cargo check --locked --workspace --all-targets`);
  assert.equal(whole["rust: cargo check pill/Cargo.toml"], `${env}cd pill && cargo check --locked --workspace --all-targets`);
  for (const ws of ["Cargo.toml", "pill/Cargo.toml"]) assert.doesNotMatch(whole[`rust: cargo check ${ws}`], /placeholders\.sh/);

  const direct = cmds(["pill/desktop/src/main.rs"], fakeFs(tree));
  assert.deepEqual(Object.keys(direct), ["rust: clippy pill-desktop", "rust: tests pill-desktop"]);
  assert.equal(direct["rust: clippy pill-desktop"], `${env}${prep}cd pill/desktop && cargo clippy --locked -p pill-desktop --all-targets -- -D warnings`);
  assert.ok(direct["rust: tests pill-desktop"].startsWith(`${env}${prep}cd pill/desktop && if cargo nextest --version `));

  const { "pill/scripts/boat-rust-env.sh": _env, ...noEnv } = tree;
  assert.ok(cmds(["pill/desktop/src/main.rs"], fakeFs(noEnv))["rust: clippy pill-desktop"].startsWith(`${prep}cd pill/desktop && cargo clippy `), "no Boat env: the prep goes first");

  const { "pill/desktop/scripts/placeholders.sh": _prep, ...noPrep } = tree;
  for (const cmd of [...Object.values(cmds(["rust-toolchain.toml"], fakeFs(noPrep))), ...Object.values(cmds(["pill/desktop/src/main.rs"], fakeFs(noPrep)))]) {
    assert.doesNotMatch(cmd, /placeholders\.sh/, "a tree without the script plans no prep");
  }
});

test("step keys: plans overlap by package, integrations, script and Rust workspace", () => {
  const keys = (steps) => stepKeys(steps);
  const js = keys([{ name: "pill/client/app: build", keys: ["js:pill/client/app"] }]);
  const rustHub = keys([{ name: "rust: clippy pill-hub", keys: ["rust:pill/Cargo.toml"] }]);
  const rustProto = keys([{ name: "rust: tests pill-proto", keys: ["rust:pill/Cargo.toml"] }]);
  assert.equal(sharedKey(js, rustHub), null);
  assert.equal(sharedKey(rustHub, rustProto), "rust:pill/Cargo.toml", "a dependency in the same workspace counts");
  assert.ok(keys([{ name: "pill/client/app: node tests (27)" }]).has("pill/client/app: node tests"));
});

test("m1 a huge changed-files list goes by file only (no E2BIG), and spawn errors reach the failure tail", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  const git = makeGit(fx.runner);
  sh(fx.runner, "fetch", "--quiet", "origin");
  const base = sh(fx.runner, "rev-parse", "origin/main");
  const files = Array.from({ length: 5000 }, (_, i) => `pill/client/app/src/generated/module-${String(i).padStart(5, "0")}.ts`);
  assert.ok(Buffer.byteLength(files.join("\n")) > 128 * 1024, "bigger than one Linux env var may be");
  const out = join(fx.root, "env.txt");
  const count = join(fx.root, "count.txt");
  const o = opts(fx, { verifyCmd: `env > ${out}; wc -l < "$PILL_MERGE_TRAIN_FILES_FILE" > ${count}` });
  const worktree = makeWorktree(git, o.logDir);
  t.after(() => worktree.dispose());
  const res = makeVerifier({ git, worktree, opts: o, log: () => {} })({ tip: a, base, files });
  assert.equal(res.ok, true, res.tail);
  assert.equal(readFileSync(count, "utf8").trim(), "5000");
  const env = readFileSync(out, "utf8");
  assert.match(env, /^PILL_MERGE_TRAIN_FILES_FILE=/m);
  assert.doesNotMatch(env, /^PILL_MERGE_TRAIN_FILES=/m, "too big to pass inline");
  const small = makeVerifier({ git, worktree, opts: o, log: () => {} })({ tip: a, base, files: files.slice(0, 10) });
  assert.equal(small.ok, true);
  assert.match(readFileSync(out, "utf8"), /^PILL_MERGE_TRAIN_FILES=pill\/client/m, "small lists stay inline");
  assert.ok(INLINE_FILES_MAX <= 32 * 1024);

  const e2big = Object.assign(new Error("spawnSync sh E2BIG"), { code: "E2BIG" });
  assert.match(failureTail({ stdout: "", stderr: "", error: e2big }), /spawnSync sh E2BIG/);
  assert.equal(failureTail({ stdout: "out\n", stderr: "err\n" }), "out\nerr");
});

test("P2-B one run id per process: a lost lock release and a leftover own root heal on the next batch", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  const b = fx.branch("fix/b", { "b.txt": "b\n" });
  const c = fx.branch("fix/c", { "c.txt": "c\n" });
  const board = new MockBoard([post(101, "fix/a", a)]);
  // The first batch's releases are lost on the way (a hub hiccup): both locks stay claimed by this run.
  const label = board.label.bind(board);
  let lose = true;
  board.label = (seq, change) => (lose && change.set?.lock === "free" ? { ok: false, error: "connection reset" } : label(seq, change));
  const o = opts(fx, { runId: "run_P" });
  assert.equal(runBatch(o, deps(fx, board)).status, "merged");
  assert.equal(board.labels(LOCKS.A).run, "run_P");
  assert.equal(board.labels(LOCKS["main-push"]).run, "run_P");
  lose = false;
  // And a root of this run was left merging (its roll-back answer lost too).
  board.msgs.set(102, { seq: 102, labels: { ...post(102, "fix/b", b).labels, status: "merging", batch_holder: "thr_TRAIN", batch_run: "run_P" } });
  board.msgs.set(103, { seq: 103, labels: post(103, "fix/c", c).labels });
  const d = deps(fx, board);
  const s = runBatch(o, d);
  assert.equal(s.status, "merged", d.lines.join("\n"));
  assert.deepEqual(s.recovered, [102]);
  assert.deepEqual(s.merged.map((m) => m.seq), [102, 103]);
  assert.ok(d.lines.some((l) => /was already this run's/.test(l)));
  assert.deepEqual(board.labels(LOCKS.A), { kind: "merge-lock", lock: "free", head: s.head });
  assert.deepEqual(board.labels(LOCKS["main-push"]), { kind: "merge-lock", lock: "free", head: s.head });

  // main() pins the id once, before its loop.
  const src = readFileSync(SCRIPT, "utf8");
  const body = src.slice(src.indexOf("function main(argv)"));
  const pin = body.indexOf("opts.runId = opts.runId || newRunId();");
  assert.ok(pin > 0 && pin < body.indexOf("for (;;)"), "runId pinned before the loop");
  assert.ok(!/runBatch\(\{[^}]*runId/.test(body), "never replaced per batch");
});

test("m3 --reclaim-own with a free lane lock: a dead run's root of this holder comes back; a claim made by hand does not", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  const m = fx.branch("fix/m", { "m.txt": "m\n" });
  const mk = () =>
    new MockBoard([
      post(201, "fix/a", a, { status: "merging", batch_holder: "thr_TRAIN", batch_run: "run_DEAD", claimed_at: "1" }),
      post(202, "fix/m", m, { status: "merging", batch_holder: "thr_TRAIN" }),
    ]);
  const plain = mk();
  assert.equal(runBatch(opts(fx), deps(fx, plain)).status, "idle", "not asked: left alone");
  assert.equal(plain.labels(201).status, "merging");
  const board = mk();
  const s = runBatch(opts(fx, { reclaimOwn: true }), deps(fx, board));
  assert.equal(s.status, "merged");
  assert.deepEqual(s.recovered, [201]);
  assert.deepEqual(s.merged.map((x) => x.seq), [201]);
  assert.equal(board.labels(202).status, "merging", "a claim made by hand is never touched");
  assert.equal(board.labels(202).batch_holder, "thr_TRAIN");
  assert.equal(board.labels(LOCKS.A).lock, "free");
});

// ---------------------------------------------------------------------------
// waves/active #32119: lane C-leaf, boat-warm verifier, lookahead pre-flight,
// dynamic batch size, zero-hold-pollution ejections

test("#32119 lanes: C-leaf has its lock and spellings; new flags default, clamp and validate", () => {
  assert.equal(LOCKS["C-leaf"], 32115);
  assert.deepEqual([LOCKS["main-push"], LOCKS.A, LOCKS.B, LOCKS.C], [15957, 15958, 15959, 15961]);
  for (const v of ["C-leaf", "c-leaf", "C-LEAF", " c-Leaf "]) assert.equal(normalizeLane(v), "C-leaf");
  assert.equal(normalizeLane("c"), "C");
  const leaf = parseArgs(["--lane", "c-leaf", "--holder", "thr_X"]);
  assert.equal(leaf.lane, "C-leaf");
  assert.equal(leaf.maxBatch, 8);
  assert.equal(leaf.maxBatchExplicit, false);
  assert.equal(leaf.adoptLeafFromC, true, "C-leaf adopts leaf-only lane C roots by default");
  assert.equal(leaf.preflightLookahead, 10);
  assert.equal(leaf.verifyMode, "local", "existing callers keep the local verifier");
  assert.equal(leaf.sandboxSize, "xlarge");
  assert.equal(leaf.sandboxTtl, 28_800);
  assert.match(leaf.stateDir, /\.pill\/merge-train-state$/);
  assert.equal(leaf.sandboxRoot, null, "the warm script's own default (/workspace, then $HOME/merge-train-warm)");
  assert.equal(parseArgs(["--lane", "C", "--holder", "h", "--sandbox-root", "/srv/train"]).sandboxRoot, "/srv/train");
  assert.equal(parseArgs(["--lane", "c-leaf", "--holder", "h", "--no-adopt-leaf-from-c"]).adoptLeafFromC, false);
  assert.equal(parseArgs(["--lane", "C", "--holder", "h"]).preflightLookahead, 10);
  assert.equal(parseArgs(["--lane", "C", "--holder", "h", "--no-preflight"]).preflightLookahead, 0);
  assert.equal(parseArgs(["--lane", "A", "--holder", "h"]).preflightLookahead, 0, "lanes A and B look ahead only when asked");
  assert.equal(parseArgs(["--lane", "B", "--holder", "h", "--preflight-lookahead=4"]).preflightLookahead, 4);
  const c = parseArgs(["--lane", "C", "--holder", "h", "--max-batch", "3"]);
  assert.deepEqual([c.maxBatch, c.maxBatchExplicit], [3, true]);
  const warm = parseArgs(["--lane", "B", "--holder", "h", "--verify-mode", "boat-warm", "--sandbox-size", "large", "--sandbox-ttl", "99999", "--state-dir", "/tmp/s"]);
  assert.deepEqual([warm.verifyMode, warm.sandboxSize, warm.sandboxTtl, warm.stateDir], ["boat-warm", "large", 28_800, "/tmp/s"]);
  assert.equal(parseArgs(["--lane", "B", "--holder", "h", "--sandbox-ttl", "5"]).sandboxTtl, 600);
  assert.deepEqual([clampTtl(600), clampTtl(1200), clampTtl(28_801), clampTtl("x")], [600, 1200, 28_800, SANDBOX_TTL_MAX]);
  assert.throws(() => parseArgs(["--lane", "B", "--holder", "h", "--verify-mode", "boat"]), /local or boat-warm/);
  assert.throws(() => parseArgs(["--lane", "C", "--holder", "h", "--adopt-leaf-from-c"]), /C-leaf's/);
  assert.throws(() => parseArgs(["--lane", "C", "--holder", "h", "--preflight-lookahead", "-1"]), UsageError);
  assert.throws(() => parseArgs(["--lane", "C-root"]), /A, B, C or C-leaf/);
});

test("#32119 sortCandidates: lane C-leaf roots in any spelling, never lane C ones", () => {
  const posts = [
    { seq: 3, labels: { status: "ready", lane: "c-leaf", branch: "x" } },
    { seq: 1, labels: { status: "ready", lane: "C-leaf", branch: "y" } },
    { seq: 2, labels: { status: "ready", lane: "C", branch: "z" } },
  ];
  assert.deepEqual(sortCandidates(posts, "C-leaf").map((p) => p.seq), [1, 3]);
  assert.deepEqual(sortCandidates(posts, "C").map((p) => p.seq), [2]);
});

test("#32119 isLeafCandidate: integrations, pill-plugin, tear-host, client, scripts, docs and hub tests are leaf; core src, manifests, lockfiles, toolchain and upstream are not", () => {
  const leaf = [
    ["pill/plugins/integrations/int-stripe/pill-plugin.json", "pill/plugins/integrations/int-stripe/icon.svg"],
    ["pill/crates/plugin/src/manifest.rs", "pill/crates/plugin/Cargo.toml"],
    ["pill/crates/hub/tests/integrations_suggest.rs"],
    ["pill/crates/record/tests/replay.rs"],
    ["pill/crates/hub/tests/fixtures/data.json"],
    ["pill/crates/tear-host/src/main.rs"],
    ["pill/crates/office/src/lib.rs"],
    ["pill/client/app/src/x.ts", "pill/scripts/pill-merge-train.mjs"],
    ["docs/x.md", "pill/README.md", "CHANGELOG.md"],
    ["pill/crates/hubcap/src/lib.rs"], // not pill-hub
  ];
  for (const files of leaf) assert.equal(isLeafCandidate(files), true, files.join(", "));
  const core = [
    ["pill/crates/hub/src/board.rs"],
    ["pill/crates/record/src/reduce/job.rs"],
    ["pill/crates/proto/src/rows.rs"],
    ["pill/crates/sync/src/lib.rs"],
    ["pill/crates/git-handoff/src/lib.rs"],
    ["pill/crates/hub/Cargo.toml"],
    ["pill/crates/hub/build.rs"],
    ["pill/crates/hub/assets/fonts/x.ttf"], // include_bytes! into pill-hub
    ["pill/crates/proto/fixtures/x.json"],
    ["pill/crates/hub/benches/b.rs"],
    ["pill/crates/record/examples/e.rs"],
    ["pill/Cargo.lock"],
    ["pill/Cargo.toml"],
    ["Cargo.lock"],
    ["rust-toolchain.toml"],
    ["pill/rust-toolchain"],
    ["pill/.cargo/config.toml"],
    ["crates/harness/src/lib.rs"],
    ["docs/x.md", "pill/crates/hub/src/integrations.rs"], // one core file is enough
  ];
  for (const files of core) assert.equal(isLeafCandidate(files), false, files.join(", "));
  assert.equal(isLeafCandidate([]), false, "nothing changed is not a leaf change");
  assert.equal(isLeafCandidate(null), false);
});

test("#32119 planVerification: C-leaf runs only the touched hub test target while hub/src is untouched; full pill-hub otherwise", () => {
  const fs = fakeFs({
    "pill/Cargo.toml": "[workspace]\n",
    "pill/crates/hub/Cargo.toml": '[package]\nname = "pill-hub"\n',
    "pill/crates/hub/tests/integrations_suggest.rs": "",
    "pill/crates/hub/tests/common/mod.rs": "",
    "pill/crates/plugin/Cargo.toml": '[package]\nname = "pill-plugin"\n',
    "pill/scripts/audit-integrations.mjs": "",
    "pill/scripts/boat-rust-env.sh": "",
    "pill/client/app/tools/gen-integrations-roster.mjs": "",
  });
  const files = ["pill/plugins/integrations/int-x/pill-plugin.json", "pill/crates/plugin/src/catalog.rs", "pill/crates/hub/tests/integrations_suggest.rs"];
  const leaf = planVerification(files, fs, { lane: "C-leaf" });
  assert.deepEqual(leaf.map((s) => s.name), [
    "integrations: offline audit",
    "integrations: roster.gen.ts check",
    "rust: clippy pill-hub,pill-plugin",
    "rust: tests pill-plugin",
    "rust: tests pill-hub (--test integrations_suggest)",
  ]);
  const by = (name) => leaf.find((s) => s.name === name).cmd;
  assert.match(by("rust: clippy pill-hub,pill-plugin"), / && cd pill && cargo clippy --locked -p pill-hub -p pill-plugin --all-targets -- -D warnings$/, "clippy stays whole");
  assert.match(by("rust: tests pill-plugin"), / && cd pill && if cargo nextest --version >\/dev\/null 2>&1; then cargo nextest run --locked -p pill-plugin --no-tests=pass;/);
  assert.match(by("rust: tests pill-hub (--test integrations_suggest)"), / && cd pill && if cargo nextest --version >\/dev\/null 2>&1; then cargo nextest run --locked -p pill-hub --test integrations_suggest --no-tests=pass; else cargo test --locked -p pill-hub --test integrations_suggest; fi$/);
  assert.ok(leaf.every((s) => !/-p pill-hub --no-tests/.test(s.cmd)), "no whole pill-hub suite");

  // The same change on lane C (or with no lane): the whole suites, as before.
  for (const plan of [{ lane: "C" }, undefined]) {
    const whole = planVerification(files, fs, plan);
    assert.deepEqual(whole.filter((s) => s.name.startsWith("rust")).map((s) => s.name), ["rust: clippy pill-hub,pill-plugin", "rust: tests pill-hub,pill-plugin"]);
  }
  // C-leaf with pill-hub's source touched (or a helper module under tests/): the whole pill-hub suite.
  for (const extra of ["pill/crates/hub/src/integrations.rs", "pill/crates/hub/tests/common/mod.rs"]) {
    const touched = planVerification([...files, extra], fs, { lane: "C-leaf" });
    assert.deepEqual(touched.filter((s) => s.name.startsWith("rust")).map((s) => s.name), ["rust: clippy pill-hub,pill-plugin", "rust: tests pill-hub,pill-plugin"], extra);
  }
});

test("C-leaf grouped test binaries: a file of tests/<group>/ runs --test <group> and test_inventory; tests/common/ and fixtures the whole crate", () => {
  const record = "pill/crates/record";
  const tree = {
    "pill/Cargo.toml": "[workspace]\n",
    [`${record}/Cargo.toml`]: '[package]\nname = "pill-record"\n',
    [`${record}/src/lib.rs`]: "",
    [`${record}/tests/common/mod.rs`]: "",
    [`${record}/tests/fixtures/x.json`]: "",
    [`${record}/tests/sized.rs`]: "",
    [`${record}/tests/test_inventory.rs`]: "",
    [`${record}/tests/helper/mod.rs`]: "",
    [`${record}/tests/wiki/main.rs`]: "mod links;\nmod pages;\n",
    [`${record}/tests/wiki/links.rs`]: "",
    [`${record}/tests/wiki/pages.rs`]: "",
    [`${record}/tests/wiki/pages/deep.rs`]: "",
    [`${record}/tests/wiki/golden.json`]: "",
    [`${record}/tests/board/main.rs`]: "mod posts;\n",
    [`${record}/tests/board/posts.rs`]: "",
  };
  const without = (...gone) => Object.fromEntries(Object.entries(tree).filter(([p]) => !gone.some((g) => p === g || p.startsWith(`${g}/`))));
  const plan = (rels, files = tree, lane = "C-leaf") => planVerification(rels.map((r) => `${record}/${r}`), fakeFs(files), { lane }).filter((s) => s.name.startsWith("rust:"));
  const tests = (...args) => plan(...args).map((s) => s.name).filter((n) => n !== "rust: clippy pill-record");
  const scoped = (...targets) => [`rust: tests pill-record (${targets.map((t) => `--test ${t}`).join(" ")})`];
  const whole = ["rust: tests pill-record"];

  // A group's file, its main.rs, and a file in a folder below: that group, and the inventory beside it.
  for (const rel of ["tests/wiki/pages.rs", "tests/wiki/main.rs", "tests/wiki/pages/deep.rs"]) assert.deepEqual(tests([rel]), scoped("test_inventory", "wiki"), rel);
  const step = plan(["tests/wiki/pages.rs"]);
  assert.equal(step[0].name, "rust: clippy pill-record", "clippy stays whole");
  assert.match(step[1].cmd, /cargo nextest run --locked -p pill-record --test test_inventory --test wiki --no-tests=pass; else cargo test --locked -p pill-record --test test_inventory --test wiki; fi$/);
  // Each target once, over two groups and a top-level target.
  assert.deepEqual(tests(["tests/wiki/pages.rs", "tests/wiki/links.rs", "tests/board/posts.rs", "tests/sized.rs"]), scoped("board", "sized", "test_inventory", "wiki"));
  // A top-level one, changed, added or deleted: the inventory too, which names the files that may be binaries of their own.
  assert.deepEqual(tests(["tests/sized.rs"]), scoped("sized", "test_inventory"));
  assert.deepEqual(tests(["tests/stray.rs"], { ...tree, [`${record}/tests/stray.rs`]: "" }), scoped("stray", "test_inventory"), "added beside the groups");
  assert.deepEqual(tests(["tests/sized.rs"], without(`${record}/tests/sized.rs`)), scoped("test_inventory"), "deleted, though the inventory names it");
  assert.deepEqual(tests(["tests/sized.rs", "tests/wiki/sized.rs"], { ...without(`${record}/tests/sized.rs`), [`${record}/tests/wiki/sized.rs`]: "" }), scoped("test_inventory", "wiki"), "moved into a group");
  assert.deepEqual(tests(["tests/test_inventory.rs"]), scoped("test_inventory"));
  assert.deepEqual(tests(["tests/test_inventory.rs", "tests/wiki/main.rs"]), scoped("test_inventory", "wiki"));
  // A crate with no inventory: the group, or the top-level target, alone.
  assert.deepEqual(tests(["tests/sized.rs"], without(`${record}/tests/test_inventory.rs`)), scoped("sized"));
  assert.deepEqual(tests(["tests/wiki/pages.rs"], without(`${record}/tests/test_inventory.rs`)), scoped("wiki"));

  // Every group builds tests/common/, changed or deleted; a fixture, a group's data file, a folder that is no group's
  // (no main.rs) and src/ are no one target's: the whole crate, whatever is beside them.
  for (const rel of ["tests/common/mod.rs", "tests/common/gone.rs", "tests/fixtures/x.json", "tests/wiki/golden.json", "tests/helper/mod.rs", "src/lib.rs"]) {
    assert.deepEqual(tests([rel]), whole, rel);
    assert.deepEqual(tests(["tests/wiki/pages.rs", rel]), whole, `${rel}, with a grouped file`);
  }
  assert.deepEqual(tests(["tests/common/mod.rs"], { ...tree, [`${record}/tests/common/main.rs`]: "" }), whole, "common is never a group");

  // Deleted: a file of a group still there runs the group and the inventory; a group gone whole, the inventory alone.
  assert.deepEqual(tests(["tests/wiki/pages.rs"], without(`${record}/tests/wiki/pages.rs`)), scoped("test_inventory", "wiki"));
  const gone = without(`${record}/tests/wiki`);
  assert.deepEqual(tests(["tests/wiki/main.rs", "tests/wiki/links.rs", "tests/wiki/pages.rs"], gone), scoped("test_inventory"));
  assert.deepEqual(tests(["tests/wiki/pages.rs", "tests/board/posts.rs"], gone), scoped("board", "test_inventory"), "moved to another group");
  assert.deepEqual(tests(["tests/wiki/main.rs"], without(`${record}/tests/wiki`, `${record}/tests/test_inventory.rs`)), [], "nothing of it left to run");
  assert.deepEqual(tests(["tests/wiki/main.rs"], without(`${record}/tests/wiki/main.rs`)), whole, "a group that lost only its main.rs");

  // A target is named as its Cargo.toml names it, and one cargo does not run alone is the whole crate's.
  const toml = (more) => ({ ...tree, [`${record}/Cargo.toml`]: `[package]\nname = "pill-record"\n${more}` });
  assert.deepEqual(tests(["tests/wiki/pages.rs"], toml('\n[[test]]\nname = "pages"\npath = "tests/wiki/main.rs"\n')), scoped("pages", "test_inventory"));
  assert.deepEqual(tests(["tests/wiki/pages.rs"], toml('\n[[test]]\nname = "wiki"\npath = "tests/wiki/main.rs"\nrequired-features = ["x"]\n')), whole);
  assert.deepEqual(tests(["tests/wiki/pages.rs"], toml("autotests = false\n")), whole);

  // Any other lane: the whole suite, as before.
  for (const lane of ["A", "B", "C", null]) assert.deepEqual(tests(["tests/wiki/pages.rs"], tree, lane), whole, String(lane));
});

test("C-leaf grouped test binaries, over a commit's tree: a changed, a deleted and a whole deleted group", (t) => {
  const root = mkdtempSync(join(tmpdir(), "pill-grouped-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const git = (...args) => execFileSync("git", ["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", ...args], { cwd: root, encoding: "utf8" }).trim();
  const files = { "Cargo.toml": '[workspace]\n\n[package]\nname = "pill-x"\n', "tests/test_inventory.rs": "", "tests/wiki/main.rs": "mod pages;\n", "tests/wiki/pages.rs": "", "tests/board/main.rs": "" };
  for (const [rel, text] of Object.entries(files)) {
    mkdirSync(dirname(join(root, "pill/crates/x", rel)), { recursive: true });
    writeFileSync(join(root, "pill/crates/x", rel), text);
  }
  git("init", "-q");
  git("add", ".");
  git("commit", "-qm", "base");
  git("rm", "-q", "pill/crates/x/tests/wiki/pages.rs", "pill/crates/x/tests/board/main.rs");
  git("commit", "-qm", "delete");
  const tries = { try: (args) => { const r = spawnSync("git", args, { cwd: root, encoding: "utf8" }); return { code: r.status, stdout: r.stdout, stderr: r.stderr }; } };
  const changed = ["pill/crates/x/tests/wiki/pages.rs", "pill/crates/x/tests/board/main.rs"];
  for (const [rev, targets] of [["HEAD~1", "--test board --test test_inventory --test wiki"], ["HEAD", "--test test_inventory --test wiki"]]) {
    const names = planVerification(changed, gitTreeFs(tries, rev), { lane: "C-leaf" }).map((s) => s.name);
    assert.ok(names.includes(`rust: tests pill-x (${targets})`), `${rev}: ${names.join("; ")}`);
  }
  const names = planVerification(changed, treeFs(root), { lane: "C-leaf" }).map((s) => s.name);
  assert.ok(names.includes("rust: tests pill-x (--test test_inventory --test wiki)"), names.join("; "));
});

test("#32119 selectDynamicBatch: up to 8 disjoint branches; 5 once two touch hub/src or Cargo.lock; holds still wait", () => {
  const board = { readMessage: () => null };
  const cands = Array.from({ length: 10 }, (_, i) => ({ seq: 100 + i, labels: { status: "ready", lane: "C", branch: `b${i}` } }));
  const filesBy = (map) => (c) => map[c.seq] || [`docs/${c.seq}.md`];
  const asked = [];
  const disjoint = selectDynamicBatch(cands, { maxBatch: 8, board, filesOf: (c) => (asked.push(c.seq), [`docs/${c.seq}.md`]) });
  assert.equal(disjoint.batch.length, 8);
  assert.equal(disjoint.cap, null);
  assert.equal(asked.length, 8);

  const hot = selectDynamicBatch(cands, { maxBatch: 8, board, filesOf: filesBy({ 101: ["pill/crates/hub/src/a.rs"], 106: ["pill/Cargo.lock"] }) });
  assert.deepEqual(hot.batch.map((c) => c.seq), [100, 101, 102, 103, 104]);
  assert.equal(hot.cap.size, HOT_MAX_BATCH);
  assert.deepEqual(hot.cap.hot, [101, 106]);
  assert.match(hot.cap.reason, /2 branches touch hot paths/);

  const one = selectDynamicBatch(cands, { maxBatch: 8, board, filesOf: filesBy({ 101: ["pill/crates/hub/src/a.rs"] }) });
  assert.equal(one.batch.length, 8, "one hot branch alone does not shrink the batch");

  const unknown = selectDynamicBatch(cands, { maxBatch: 8, board, filesOf: () => null });
  assert.equal(unknown.batch.length, 8, "unknown files are not hot");

  const small = [];
  selectDynamicBatch(cands.slice(0, 5), { maxBatch: 8, board, filesOf: (c) => (small.push(c.seq), ["pill/crates/hub/src/a.rs"]) });
  assert.deepEqual(small, [], "a batch already within the hot cap asks for no files");

  const held = cands.map((c, i) => (i === 0 ? { ...c, labels: { ...c.labels, hold: "owner" } } : c));
  const withHold = selectDynamicBatch(held, { maxBatch: 8, hotMaxBatch: 3, board, filesOf: filesBy({ 102: ["pill/crates/hub/src/x.rs"], 103: ["pill/crates/hub/src/y.rs"] }) });
  assert.deepEqual(withHold.batch.map((c) => c.seq), [101, 102, 103]);
  assert.deepEqual(withHold.deferred.map((d) => d.seq), [100]);
});

/** A MockBoard that also records releaseMergeHold, as CliBoard does it. */
class HoldBoard extends MockBoard {
  constructor(posts) {
    super(posts);
    this.holdReleases = [];
  }
  releaseMergeHold(item, seq) {
    this.holdReleases.push({ item, seq });
    return { ok: true, released: [`hld_${seq}`] };
  }
}

test("#32119 preflightCandidates: a hard conflict with main is ejected before any batch; roster-only conflicts, held and clean roots stay; a dry run writes nothing", (t) => {
  const fx = fixture(t, { roster: true });
  const clean = fx.branch("fix/clean", { "clean.txt": "c\n" });
  const hard = fx.branch("fix/hard", { "shared.txt": "one\nTWO-b\nthree\n" });
  const held = fx.branch("fix/held", { "shared.txt": "one\nTWO-h\nthree\n" });
  const roster = fx.branch("feat/beta", { "pill/plugins/integrations/beta/pill-plugin.json": '{"id":"beta"}\n', [ROSTER_PATH]: '// generated\nexport const BUNDLED = ["alpha","beta"];\n' });
  fx.landOnMain({ "shared.txt": "one\nTWO-main\nthree\n", "pill/plugins/integrations/gamma/pill-plugin.json": '{"id":"gamma"}\n', [ROSTER_PATH]: '// generated\nexport const BUNDLED = ["alpha","gamma"];\n' });
  const git = makeGit(fx.runner);
  git(["fetch", "--quiet", "origin"]);
  const base = git(["rev-parse", "origin/main"]).trim();
  const posts = [post(201, "fix/clean", clean, { lane: "C" }), post(202, "fix/hard", hard, { lane: "C" }), post(203, "fix/held", held, { lane: "C", hold: "owner" }), post(204, "feat/beta", roster, { lane: "C" })];
  const cands = posts.map((p) => ({ seq: p.seq, labels: { ...p.labels } }));

  const dryBoard = new HoldBoard(posts);
  const dry = preflightCandidates({ git, board: dryBoard, base, candidates: cands, opts: { dryRun: true }, log: () => {} });
  assert.deepEqual(dry.ejected.map((e) => [e.seq, e.files]), [[202, ["shared.txt"]]]);
  assert.equal(dry.checked, 3, "the held root is not even merged");
  assert.equal(dryBoard.labelCalls.length, 0);
  assert.equal(dryBoard.replies.length, 0);
  assert.equal(dryBoard.holdReleases.length, 0);

  const board = new HoldBoard(posts);
  const lines = [];
  const live = preflightCandidates({ git, board, base, candidates: cands, opts: {}, log: (l) => lines.push(l) });
  assert.deepEqual(live.ejected.map((e) => e.seq), [202]);
  assert.equal(board.labels(202).status, "needs-rebase");
  assert.equal(board.writesTo(202)[0].if.status, "ready", "ejected by CAS from ready only");
  assert.match(board.replies.find((r) => r.seq === 202).body, /shared\.txt[\s\S]*Rebase onto/);
  assert.deepEqual(board.holdReleases, [{ item: "itm_202", seq: 202 }]);
  for (const seq of [201, 203, 204]) assert.equal(board.labels(seq).status, "ready", `#${seq}`);

  // The CAS pins the commit checked: a root re-pointed meanwhile is left for its next turn.
  assert.deepEqual(board.writesTo(202)[0].if, { status: "ready", lane: "C", commit: hard });
  const moved = new HoldBoard(posts);
  moved.msgs.get(202).labels.commit = clean;
  assert.deepEqual(preflightCandidates({ git, board: moved, base, candidates: cands, opts: {}, log: () => {} }).ejected, []);
  assert.equal(moved.labels(202).status, "ready");

  // Stacked on a root not merged yet: left to its batch (which defers it); on a merged one: checked as any other.
  const stacked = (parentStatus) => {
    const b = new HoldBoard([...posts, { seq: 199, labels: { status: parentStatus, lane: "C", branch: "p" } }]);
    const c = cands.map((x) => (x.seq === 202 ? { ...x, labels: { ...x.labels, stacks_on: "#199" } } : x));
    return preflightCandidates({ git, board: b, base, candidates: c, opts: { dryRun: true }, log: () => {} }).ejected.map((e) => e.seq);
  };
  const unreadable = cands.map((x) => (x.seq === 202 ? { ...x, labels: { ...x.labels, depends_on: "itm_01ABC" } } : x));
  assert.deepEqual(preflightCandidates({ git, board: new HoldBoard(posts), base, candidates: unreadable, opts: { dryRun: true }, log: () => {} }).ejected, [], "waits, as its batch has it");
  assert.deepEqual(stacked("ready"), []);
  assert.deepEqual(stacked("merging"), []);
  assert.deepEqual(stacked("merged"), [202]);

  // Claimed by someone else between the read and the CAS: left alone.
  const raced = new HoldBoard(posts);
  raced.msgs.get(202).labels.status = "merging";
  const r = preflightCandidates({ git, board: raced, base, candidates: cands, opts: {}, log: () => {} });
  assert.deepEqual(r.ejected, []);
  assert.equal(raced.labels(202).status, "merging");
  assert.equal(raced.holdReleases.length, 0);
});

test("#32119 runBatch lane C: the lookahead pre-flight ejects a conflicting root beyond the batch; the batch merges", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  const b = fx.branch("fix/b", { "shared.txt": "one\nTWO-b\nthree\n" });
  const c = fx.branch("fix/c", { "c.txt": "c\n" });
  fx.landOnMain({ "shared.txt": "one\nTWO-main\nthree\n" });
  const board = new HoldBoard([post(101, "fix/a", a, { lane: "C" }), post(102, "fix/b", b, { lane: "C" }), post(103, "fix/c", c, { lane: "C" })]);
  const d = deps(fx, board);
  const s = runBatch(opts(fx, { lane: "C", maxBatch: 1, maxBatchExplicit: true }), d);
  assert.equal(s.status, "merged", d.lines.join("\n"));
  assert.deepEqual(s.merged.map((m) => m.seq), [101]);
  assert.deepEqual(s.preflightEjected.map((e) => [e.seq, e.files]), [[102, ["shared.txt"]]]);
  assert.equal(board.labels(102).status, "needs-rebase");
  assert.equal(board.labels(103).status, "ready", "a clean root beyond the batch waits its turn");
  assert.deepEqual(board.holdReleases, [{ item: "itm_102", seq: 102 }]);
  assert.match(humanSummary(s), /pre-flight ejected #102 fix\/b/);
  assert.equal(board.labels(LOCKS.C).lock, "free");
  const sh2 = makeGit(fx.runner);
  for (const ref of [candidateRef("C", 102), candidateRef("C", 101), "refs/merge-train/102"]) assert.equal(sh2.try(["rev-parse", "--verify", "--quiet", ref]).code, 1, `no ${ref} is left behind`);
  assert.equal(candidateRef("C-leaf", 7), "refs/merge-train/C-leaf/7", "fetch refs are per lane");
  assert.equal(candidateRef(null, 7), "refs/merge-train/default/7");

  // --no-preflight (lookahead 0): nothing beyond the batch is touched.
  const fx2 = fixture(t);
  const a2 = fx2.branch("fix/a", { "a.txt": "a\n" });
  const b2 = fx2.branch("fix/b", { "shared.txt": "one\nTWO-b\nthree\n" });
  fx2.landOnMain({ "shared.txt": "one\nTWO-main\nthree\n" });
  const board2 = new HoldBoard([post(101, "fix/a", a2, { lane: "C" }), post(102, "fix/b", b2, { lane: "C" })]);
  const s2 = runBatch(opts(fx2, { lane: "C", maxBatch: 1, maxBatchExplicit: true, preflightLookahead: 0 }), deps(fx2, board2));
  assert.equal(s2.preflightEjected, undefined);
  assert.equal(board2.labels(102).status, "ready");
});

test("#32119 runBatch lane C: dynamic batch caps at 5 when two branches touch pill-hub's source", (t) => {
  const fx = fixture(t);
  const posts = [];
  for (let i = 0; i < 7; i++) {
    const files = i === 1 || i === 3 ? { [`pill/crates/hub/src/m${i}.rs`]: `// ${i}\n` } : { [`docs/d${i}.md`]: `${i}\n` };
    posts.push(post(300 + i, `fix/d${i}`, fx.branch(`fix/d${i}`, files), { lane: "C" }));
  }
  const board = new HoldBoard(posts);
  const d = deps(fx, board);
  const s = runBatch(opts(fx, { lane: "C", preflightLookahead: 0 }), d);
  assert.equal(s.status, "merged", d.lines.join("\n"));
  assert.deepEqual(s.merged.map((m) => m.seq), [300, 301, 302, 303, 304]);
  assert.deepEqual(s.batchCap.hot, [301, 303]);
  assert.equal(board.labels(305).status, "ready");
  assert.equal(board.labels(306).status, "ready");

  // The same queue with --max-batch said outright: no dynamic cap.
  const fx2 = fixture(t);
  const posts2 = [];
  for (let i = 0; i < 7; i++) {
    const files = i === 1 || i === 3 ? { [`pill/crates/hub/src/m${i}.rs`]: `// ${i}\n` } : { [`docs/d${i}.md`]: `${i}\n` };
    posts2.push(post(300 + i, `fix/d${i}`, fx2.branch(`fix/d${i}`, files), { lane: "C" }));
  }
  const s2 = runBatch(opts(fx2, { lane: "C", maxBatch: 7, maxBatchExplicit: true, preflightLookahead: 0 }), deps(fx2, new HoldBoard(posts2)));
  assert.equal(s2.merged.length, 7);
  assert.equal(s2.batchCap, null);
});

test("#32119 runBatch lane C-leaf: adopts leaf-only lane C roots (relabelled while merging), never core ones; its own lock", (t) => {
  const fx = fixture(t);
  const leafC = fx.branch("feat/int-x", { "pill/plugins/integrations/int-x/pill-plugin.json": '{"id":"int-x"}\n' });
  const coreC = fx.branch("fix/hub", { "pill/crates/hub/src/board.rs": "// hub\n" });
  const ownLeaf = fx.branch("docs/y", { "docs/y.md": "y\n" });
  // Main moves on core source after the leaf branch left it: the branch's own changes (not main's) decide.
  fx.landOnMain({ "pill/crates/proto/src/rows.rs": "// moved\n" });
  const board = new HoldBoard([post(401, "feat/int-x", leafC, { lane: "C" }), post(402, "fix/hub", coreC, { lane: "C" }), post(403, "docs/y", ownLeaf, { lane: "C-leaf" })]);
  const d = deps(fx, board);
  const s = runBatch(opts(fx, { lane: "C-leaf" }), d);
  assert.equal(s.status, "merged", d.lines.join("\n"));
  assert.deepEqual(s.merged.map((m) => m.seq).sort(), [401, 403]);
  assert.deepEqual(s.queue.find((q) => q.seq === 401), { seq: 401, branch: "feat/int-x", priority: null, adopted_from: "C" });
  assert.deepEqual(board.writesTo(401)[0].if, { status: "ready", lane: "C" }, "adopted only while still lane C's and ready");
  assert.equal(board.labels(401).status, "merged");
  assert.equal(board.labels(401).lane, "C-leaf");
  assert.equal(board.labels(401).adopted_from, "C");
  assert.deepEqual(board.labels(402), { status: "ready", lane: "C", branch: "fix/hub", commit: coreC, item: "itm_402", tier: "1" }, "a core root is never touched");
  assert.equal(board.writesTo(402).length, 0);
  assert.ok(board.writesTo(LOCKS["C-leaf"]).length >= 2, "C-leaf takes and frees its own lock");
  assert.equal(board.labels(LOCKS["C-leaf"]).lock, "free");
  assert.equal(board.writesTo(LOCKS.C).length, 0, "lane C's lock is left to lane C");

  // --no-adopt-leaf-from-c: only lane C-leaf's own roots.
  const fx2 = fixture(t);
  const l2 = fx2.branch("feat/int-x", { "pill/plugins/integrations/int-x/pill-plugin.json": "{}\n" });
  const board2 = new HoldBoard([post(401, "feat/int-x", l2, { lane: "C" })]);
  const s2 = runBatch(opts(fx2, { lane: "C-leaf", adoptLeafFromC: false }), deps(fx2, board2));
  assert.equal(s2.status, "idle");
  assert.equal(board2.labels(401).status, "ready");
});

test("#32119 an adopted root ejected (or put back) goes back to lane C; its merge-queue hold is let go", (t) => {
  const fx = fixture(t);
  const ok = fx.branch("docs/ok", { "docs/ok.md": "ok\n" });
  const broken = fx.branch("docs/broken", { "BROKEN.md": "x\n" });
  const board = new HoldBoard([post(501, "docs/ok", ok, { lane: "C" }), post(502, "docs/broken", broken, { lane: "C" })]);
  const d = deps(fx, board);
  const s = runBatch(opts(fx, { lane: "C-leaf" }), d);
  assert.equal(s.status, "merged", d.lines.join("\n"));
  assert.deepEqual(s.ejected.map((e) => [e.seq, e.kind]), [[502, "verify"]]);
  const l = board.labels(502);
  assert.deepEqual([l.status, l.lane, l.adopted_from, l.batch_holder], ["needs-rebase", "C", undefined, undefined]);
  assert.deepEqual(board.holdReleases, [{ item: "itm_502", seq: 502 }]);

  // A failure before the push: the adopted root is ready again, on lane C.
  const fx2 = fixture(t);
  const a = fx2.branch("docs/a", { "docs/a.md": "a\n" });
  const board2 = new HoldBoard([post(601, "docs/a", a, { lane: "C" })]);
  board2.msgs.get(LOCKS["main-push"]).labels = { kind: "merge-lock", lock: "claimed", holder: "thr_OTHER" };
  assert.throws(() => runBatch(opts(fx2, { lane: "C-leaf" }), deps(fx2, board2)), /main-push lock/);
  const l2 = board2.labels(601);
  assert.deepEqual([l2.status, l2.lane, l2.adopted_from], ["ready", "C", undefined]);
});

test("#32119 eject() releases the item's merge-queue hold (conflict with main); a board without the method still ejects", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  const b = fx.branch("fix/b", { "shared.txt": "one\nTWO-b\nthree\n" });
  fx.landOnMain({ "shared.txt": "one\nTWO-main\nthree\n" });
  const board = new HoldBoard([post(101, "fix/a", a), post(102, "fix/b", b)]);
  const s = runBatch(opts(fx), deps(fx, board));
  assert.deepEqual(s.ejected.map((e) => e.seq), [102]);
  assert.deepEqual(board.holdReleases, [{ item: "itm_102", seq: 102 }]);

  // releaseMergeHold throwing never blocks an ejection.
  const fx2 = fixture(t);
  const b2 = fx2.branch("fix/b", { "shared.txt": "one\nTWO-b\nthree\n" });
  fx2.landOnMain({ "shared.txt": "one\nTWO-main\nthree\n" });
  const angry = new MockBoard([post(102, "fix/b", b2)]);
  angry.releaseMergeHold = () => {
    throw new Error("hub down");
  };
  const d2 = deps(fx2, angry);
  const s2 = runBatch(opts(fx2), d2);
  assert.equal(s2.status, "all-ejected");
  assert.equal(angry.labels(102).status, "needs-rebase");
  assert.ok(d2.lines.some((l) => /merge-queue hold of itm_102 not released: hub down/.test(l)));

  // A dry run releases nothing.
  const fx3 = fixture(t);
  const b3 = fx3.branch("fix/b", { "shared.txt": "one\nTWO-b\nthree\n" });
  fx3.landOnMain({ "shared.txt": "one\nTWO-main\nthree\n" });
  const dryBoard = new HoldBoard([post(102, "fix/b", b3)]);
  runBatch(opts(fx3, { dryRun: true, verify: false }), deps(fx3, dryBoard));
  assert.equal(dryBoard.holdReleases.length, 0);
});

/** The reads `pill-hub read` answers (`pill_proto::reads`); everything else here is a command. */
const HUB_READS = ["record.rows", "job.output", "sandbox.destroy"];

/**
 * A fake `pill-hub` that keeps the real hub's verbs: a read (`HUB_READS`) only
 * by `pill-hub read <name> <json>`, a command only by `pill-hub cmd <name>
 * <json>`; either the wrong way is refused as the hub refuses it. `handler`
 * (JS source) sees `name`, `body`, `state` (kept in a file) and `out`.
 */
function scriptedHub(t, handler) {
  const dir = mkdtempSync(join(tmpdir(), "pill-merge-train-scripted-hub-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const logFile = join(dir, "calls.jsonl");
  const stateFile = join(dir, "state.json");
  const js = join(dir, "hub.mjs");
  writeFileSync(
    js,
    `import { appendFileSync, existsSync, readFileSync, writeFileSync } from "node:fs";
const args = process.argv.slice(2);
appendFileSync(${JSON.stringify(logFile)}, JSON.stringify(args) + "\\n");
const state = existsSync(${JSON.stringify(stateFile)}) ? JSON.parse(readFileSync(${JSON.stringify(stateFile)}, "utf8")) : {};
const out = (v) => console.log(JSON.stringify(v));
const READS = ${JSON.stringify(HUB_READS)};
const verb = args[0];
const name = args[1];
const body = verb === "cmd" || verb === "read" ? JSON.parse(args[2]) : null;
if (verb === "cmd" && READS.includes(name)) {
  out({ ok: false, error: "\`" + name.replace(".", "_") + "\` is not one of this thread's tools" });
  process.exit(1);
}
if (verb === "read" && !READS.includes(name)) {
  out({ ok: false, error: "no read named " + name });
  process.exit(1);
}
${handler}
writeFileSync(${JSON.stringify(stateFile)}, JSON.stringify(state));
`,
  );
  const bin = join(dir, "pill-hub");
  writeFileSync(bin, `#!/bin/sh\nexec ${JSON.stringify(process.execPath)} ${JSON.stringify(js)} "$@"\n`);
  chmodSync(bin, 0o755);
  const calls = () => (existsSync(logFile) ? readFileSync(logFile, "utf8").trim().split("\n").filter(Boolean).map((l) => JSON.parse(l)) : []);
  const of = (verb, name) => calls().filter((a) => a[0] === verb && a[1] === name).map((a) => JSON.parse(a[2]));
  return { bin, dir, calls, cmds: (name) => of("cmd", name), reads: (name) => of("read", name) };
}

test("#32119 P2-2 CliBoard.releaseMergeHold: reads the item and each hold by id, takes the item off merge-queue holds with wait.remove, never releases a shared hold", (t) => {
  const hub = scriptedHub(
    t,
    `const ITEMS = {
      itm_1: { id: "itm_1", waits_on: [
        { on: { kind: "hold", hold: "hld_q" } },
        { on: { kind: "hold", hold: "hld_owner" } },
        { on: { kind: "hold", hold: "hld_done" }, resolved: { at: 1 } },
        { on: { kind: "hold", hold: "hld_released" } },
        { on: { kind: "item", item: "itm_9" } },
      ] },
      itm_2: { id: "itm_2", waits_on: [{ on: { kind: "hold", hold: "hld_go" } }] },
      itm_3: { id: "itm_3", waits_on: [] },
    };
    const HOLDS = {
      hld_q: { id: "hld_q", reason: "merge-queue: queued status=ready on waves/merges (#101, #102, #103)", state: "active", releases: "manual" },
      hld_owner: { id: "hld_owner", reason: "owner: wait for launch", state: "active" },
      hld_done: { id: "hld_done", reason: "merge-queue: old", state: "active" },
      hld_released: { id: "hld_released", reason: "merge-queue: old", state: "released" },
      hld_go: { id: "hld_go", reason: "merge-queue: member go", state: "active", releases: "go" },
    };
    if (verb === "read" && name === "record.rows") {
      const table = body.collection === "items" ? ITEMS : body.collection === "holds" ? HOLDS : {};
      const row = table[body.id];
      out({ ok: true, result: { rev: 7, collection: body.collection, total: row ? 1 : 0, rows: row ? [row] : [], truncated: false } });
    } else if (verb === "cmd" && name === "wait.remove") {
      if (body.on.hold === "hld_go") { out({ ok: false, error: { code: "refused", reason: "only a member's go releases this" } }); process.exit(1); }
      out({ ok: true, result: { output: { kind: "done" }, revision: 9 } });
    } else out({ ok: true, result: {} });`,
  );
  const board = new CliBoard({ bin: hub.bin, token: "tok", project: "prj_X" });
  assert.deepEqual(board.releaseMergeHold("itm_1", 101), { ok: true, released: ["hld_q"] });
  assert.deepEqual(hub.reads("record.rows"), [
    { collection: "items", id: "itm_1", view: "full" },
    { collection: "holds", id: "hld_q", view: "full" },
    { collection: "holds", id: "hld_owner", view: "full" },
    { collection: "holds", id: "hld_released", view: "full" },
  ], "the item, then each open hold wait by id (never a list of every hold)");
  assert.deepEqual(hub.cmds("wait.remove"), [{ waiter: { kind: "item", item: "itm_1" }, on: { kind: "hold", hold: "hld_q" } }], "the item comes off the shared hold");
  assert.deepEqual(hub.cmds("hold.release"), [], "the hold itself stays for the roots still queued");
  assert.deepEqual(hub.cmds("record.rows"), [], "never a read sent as a command");
  assert.ok(hub.calls().every((a) => a.includes("--as-thread") && a[a.indexOf("--as-thread") + 1] === "tok"), "spoken as the thread");

  const refused = board.releaseMergeHold("itm_2", 5);
  assert.equal(refused.ok, false, "a member-only hold refuses: reported, never thrown");
  assert.match(refused.error, /hld_go: refused: only a member's go releases this/);
  assert.deepEqual(board.releaseMergeHold("itm_3", 6), { ok: true, released: [] }, "no hold wait is fine");
  assert.deepEqual(board.releaseMergeHold("itm_none", 7), { ok: true, released: [] }, "no item row is fine");
  assert.deepEqual(rowsOf({ ok: true, result: { rows: [{ id: "a" }], truncated: false } }), [{ id: "a" }]);
  assert.deepEqual(rowsOf({ ok: true, result: {} }), []);
});

test("#32119 P1-1 CliBoard job helpers keep the hub's real contract: cmd job.start (id from row/op), read record.rows / job.output (chunks) / sandbox.destroy", (t) => {
  const hub = scriptedHub(
    t,
    `if (verb === "cmd" && name === "job.start") {
      out({ ok: true, result: { output: { kind: "created", row: { kind: "job", id: state.opOnly ? "x" : "job_01JOB" } }, revision: 41, op: "job_01JOB" } });
    } else if (verb === "read" && name === "record.rows" && body.collection === "jobs") {
      state.polls = (state.polls || 0) + 1;
      const row = state.polls < 3 ? { id: body.id, state: "running" } : state.red
        ? { id: body.id, state: "failed", exit_code: 1, log: null, output_tail: "test a_sandbox_stopped_or_gone_mid_run_ends_the_job_at_once ... FAILED" }
        : { id: body.id, state: "done", exit_code: 0, sandbox_id: "bx_KEPT" };
      out({ ok: true, result: { rev: 1, collection: "jobs", total: 1, rows: [row], truncated: false } });
    } else if (verb === "read" && name === "job.output") {
      const pages = { 0: [[{ stream: "stdout", text: "MERGE_TRAIN_" }, { stream: "stderr", text: "SYNCED " }], 19], 19: [[{ stream: "stdout", text: "abc\\n" }], 23] };
      const p = pages[body.after];
      out({ ok: true, result: p ? { chunks: p[0], next: p[1], end: 23, dropped: false } : { chunks: [], next: body.after, end: 23, dropped: false } });
    } else if (verb === "read" && name === "sandbox.destroy") {
      out(body.sandbox === "bx_GONE" ? { ok: false, error: "no such sandbox" } : { ok: true, result: { destroyed: body.sandbox } });
    } else out({ ok: true, result: {} });`,
  );
  const sleeps = [];
  const board = new CliBoard({ bin: hub.bin, token: "tok", sleep: (ms) => sleeps.push(ms) });
  const sandbox = { keep: true, ttl_s: 28_800, size: "xlarge", folder: "/tmp/x", reuse_verified: false, timeout_s: 60 };
  const res = board.runSandboxJob({ thread: "thr_TRAIN", command: "bash mt-job-1/run.sh", sandbox, timeoutS: 60, pollMs: 7 });
  assert.deepEqual(res, { ok: true, jobId: "job_01JOB", state: "done", exitCode: 0, output: "MERGE_TRAIN_SYNCED abc\n", sandboxId: "bx_KEPT", hubLog: null, outputTail: null, error: null });
  assert.deepEqual(hub.cmds("job.start"), [{ thread: "thr_TRAIN", command: "bash mt-job-1/run.sh", notify_on_end: false, sandbox }]);
  assert.deepEqual(sleeps, [7, 7], "polled until it ended");
  assert.equal(hub.reads("record.rows").length, 3);
  assert.deepEqual(hub.reads("job.output").map((a) => a.after), [0, 19], "read up to `end`, no more");
  assert.deepEqual(board.jobOutput("job_01JOB", 0), { ok: true, text: "MERGE_TRAIN_SYNCED ", next: 19, more: true, dropped: false });
  assert.deepEqual(board.destroySandbox("bx_KEPT"), { ok: true });
  assert.deepEqual(board.destroySandbox("bx_GONE"), { ok: false, error: "no such sandbox" });
  assert.deepEqual(hub.reads("sandbox.destroy"), [{ sandbox: "bx_KEPT" }, { sandbox: "bx_GONE" }]);
  assert.deepEqual([...hub.cmds("record.rows"), ...hub.cmds("job.output"), ...hub.cmds("sandbox.destroy")], [], "no read is ever sent as a command");
  assert.ok(!hub.calls().some((a) => ["boat", "offbox", "scw-offbox"].includes(a[0])), "never a sandbox CLI");

  // The id is found at `op` too (the row's own id aside).
  writeFileSync(join(hub.dir, "state.json"), JSON.stringify({ opOnly: true }));
  assert.deepEqual(board.startJob({ thread: "thr_TRAIN", command: "true" }), { ok: true, job: "job_01JOB" });

  // A red run: the command's own tail is never the hub's word on the sandbox (P2-1).
  writeFileSync(join(hub.dir, "state.json"), JSON.stringify({ red: true }));
  const red = board.runSandboxJob({ thread: "thr_TRAIN", command: "true", sandbox, timeoutS: 60, pollMs: 1 });
  assert.deepEqual([red.ok, red.state, red.exitCode, red.hubLog, red.error], [false, "failed", 1, null, null]);
  assert.match(red.outputTail, /a_sandbox_stopped_or_gone_mid_run/);
  assert.equal(sandboxGone(red), false);
  assert.equal(sandboxGone({ hubLog: "sandbox bx_1 is gone" }), true);
  assert.equal(sandboxGone({ error: "the sandbox was destroyed" }), true);
  assert.equal(sandboxGone({ output: "a_sandbox_stopped_or_gone_mid_run_ends_the_job_at_once FAILED" }), false);
});

/** A bundle's prerequisites (`-<sha>` header lines). */
function bundlePrereqs(file) {
  const head = readFileSync(file).subarray(0, 4096).toString("latin1");
  return head.split("\n\n")[0].split("\n").filter((l) => /^-[0-9a-f]{40}/.test(l)).map((l) => l.slice(1, 41));
}

/**
 * A stand-in for boat.dev's sandbox jobs, as they are: one work folder per
 * sandbox, kept for its life, each upload unpacked over it (added to, never
 * wiped), the command run there with bash; a kept sandbox's `/workspace` is a
 * directory of its own (PILL_MERGE_TRAIN_WARM_ROOT). `hook(call)` may answer
 * instead (tests of what the hub says).
 */
function fakeSandboxes(t, { tick = null } = {}) {
  const root = mkdtempSync(join(tmpdir(), "pill-merge-train-sandboxes-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  let made = 0;
  const fake = {
    calls: [],
    gone: new Set(),
    destroyed: [],
    failBootstrap: 0,
    roots: new Map(),
    works: new Map(),
    hook: null,
    run(args) {
      const files = readdirSync(args.sandbox.folder, { recursive: true }).map(String).sort();
      const call = { ...args, sandbox: { ...args.sandbox }, files, prereqs: {}, sizes: {} };
      for (const f of files.filter((n) => n.endsWith(".bundle"))) {
        call.prereqs[f.split("/").pop()] = bundlePrereqs(join(args.sandbox.folder, f));
        call.sizes[f.split("/").pop()] = readFileSync(join(args.sandbox.folder, f)).length;
      }
      fake.calls.push(call);
      if (tick) tick(args);
      if (fake.hook) {
        const answer = fake.hook(call);
        if (answer) return answer;
      }
      let id = args.sandbox.sandbox;
      if (args.sandbox.keep) {
        if (fake.failBootstrap > 0) {
          fake.failBootstrap--;
          return { ok: false, jobId: `job_${fake.calls.length}`, state: "failed", exitCode: null, output: "", sandboxId: null, hubLog: "provider refused", error: "provider refused" };
        }
        id = `bx_${++made}`;
        fake.roots.set(id, mkdtempSync(join(root, `${id}-workspace-`)));
        fake.works.set(id, mkdtempSync(join(root, `${id}-work-`)));
      } else if (fake.gone.has(id) || !fake.roots.has(id)) {
        return { ok: false, jobId: `job_${fake.calls.length}`, state: "failed", exitCode: null, output: "", sandboxId: null, hubLog: `sandbox ${id} is gone (expired)`, error: `sandbox ${id} is gone (expired)` };
      }
      const work = fake.works.get(id);
      cpSync(args.sandbox.folder, work, { recursive: true }); // additive, as `tar -x` over the work folder
      const r = spawnSync("bash", ["-c", args.command], { cwd: work, encoding: "utf8", env: { ...process.env, PILL_MERGE_TRAIN_WARM_ROOT: fake.roots.get(id) } });
      const exitCode = r.status;
      return { ok: exitCode === 0, jobId: `job_${fake.calls.length}`, state: exitCode === 0 ? "done" : "failed", exitCode, output: `${r.stdout}${r.stderr}`, sandboxId: args.sandbox.keep ? id : null, hubLog: null, error: null };
    },
    board: {
      destroySandbox(id) {
        fake.destroyed.push(id);
        fake.roots.delete(id);
        return { ok: true };
      },
    },
  };
  return fake;
}

function warmFixture(t, { ttl = 28_800, tickMs = 0 } = {}) {
  const fx = fixture(t);
  const good = fx.branch("fix/good", { "pill/scripts/tests/good.sh": "echo good-ran; exit 0\n" });
  const bad = fx.branch("fix/bad", { "pill/scripts/tests/bad.sh": "echo 'assertion failed: warm'; exit 1\n" });
  const docs = fx.branch("docs/x", { "docs/x.md": "x\n" });
  const gone = fx.branch("fix/gone-name", { "pill/scripts/tests/gone.sh": "echo 'test a_sandbox_stopped_or_gone_mid_run_ends_the_job_at_once ... FAILED'; echo 'sandbox bx_1 is gone'; exit 101\n" });
  const git = makeGit(fx.runner);
  git(["fetch", "--quiet", "origin", "+refs/heads/*:refs/remotes/origin/*"]);
  const base = git(["rev-parse", "origin/main"]).trim();
  let clock = 1_000_000;
  const fake = fakeSandboxes(t, { tick: () => (clock += tickMs) });
  const o = { lane: "C", holder: "thr_TRAIN", logDir: mkdtempSync(join(fx.root, "logs-")), stateDir: join(fx.root, "state"), sandboxSize: "xlarge", sandboxTtl: ttl, stepTimeoutMs: 120_000 };
  const lines = [];
  const make = () => makeBoatWarmVerifier({ git, board: fake.board, opts: o, log: (l) => lines.push(l), runJob: (a) => fake.run(a), now: () => clock });
  const kinds = () => fake.calls.map((c) => (c.sandbox.keep ? "boot" : c.sandbox.sandbox));
  return { fx, git, base, good, bad, docs, gone, fake, o, lines, make, kinds, tick: (ms) => (clock += ms), now: () => clock };
}

const readState = (w) => JSON.parse(readFileSync(warmStateFile(w.o.stateDir, "C"), "utf8"));

test("#32119 makeBoatWarmVerifier: one bootstrap keeps a TTL-bounded sandbox; each check sends its own job folder with an incremental bundle", (t) => {
  const w = warmFixture(t);
  const verify = w.make();
  const r1 = verify({ tip: w.good, base: w.base });
  assert.equal(r1.ok, true, `${w.lines.join("\n")}\n${r1.tail || ""}`);
  assert.deepEqual(w.kinds(), ["boot", "bx_1"]);
  const [boot, check] = w.fake.calls;
  assert.deepEqual(boot.sandbox, { keep: true, ttl_s: 28_800, size: "xlarge", folder: boot.sandbox.folder, reuse_verified: false, timeout_s: 10_800 });
  const bootJob = boot.files.find((f) => /^mt-job-\d+-[0-9a-f]{8}$/.test(f));
  assert.ok(bootJob, boot.files.join(", "));
  assert.deepEqual(boot.files, [bootJob, `${bootJob}/run.sh`, `${bootJob}/seed.bundle`], "only the job's own folder is sent");
  assert.equal(boot.command, `bash ${bootJob}/run.sh`);
  assert.deepEqual(boot.prereqs["seed.bundle"], [], "the seed stands alone: no history, no .git upload");
  assert.equal(boot.thread, "thr_TRAIN");
  // M5: staged under the OS temp folder, never under --log-dir.
  for (const c of [boot, check]) {
    assert.ok(c.sandbox.folder.startsWith(join(tmpdir(), "pill-merge-train-warm-")), c.sandbox.folder);
    assert.ok(!c.sandbox.folder.startsWith(w.o.logDir));
    assert.equal(existsSync(c.sandbox.folder), false, "staging is removed after the job");
  }
  assert.deepEqual(check.sandbox, { sandbox: "bx_1", folder: check.sandbox.folder, reuse_verified: false, timeout_s: 10_800 });
  const checkJob = check.files[0];
  assert.deepEqual(check.files, [checkJob, `${checkJob}/batch.bundle`, `${checkJob}/files.txt`, `${checkJob}/run.sh`, `${checkJob}/step-0.sh`]);
  assert.notEqual(checkJob, bootJob);
  const state1 = readState(w);
  assert.deepEqual([state1.sandboxId, state1.ttlS, state1.createdAt, state1.syncedSha], ["bx_1", 28_800, w.now(), w.good]);
  const seed = w.git(["rev-parse", `${state1.syncedSnap}^`]).trim();
  assert.deepEqual(check.prereqs["batch.bundle"], [seed], "the first check's bundle needs only the seed snapshot");
  assert.ok(check.sizes["batch.bundle"] < boot.sizes["seed.bundle"], `incremental (${check.sizes["batch.bundle"]} < ${boot.sizes["seed.bundle"]} bytes)`);
  assert.match(readFileSync(r1.logFile, "utf8"), /good-ran/);
  assert.equal(w.git(["rev-parse", warmRef("C")]).trim(), state1.syncedSnap);
  assert.equal(w.git(["rev-parse", `${state1.syncedSnap}^{tree}`]).trim(), w.git(["rev-parse", `${w.good}^{tree}`]).trim(), "the snapshot is the tip's tree");
  assert.equal(readFileSync(join(w.fake.roots.get("bx_1"), "train", "pill/scripts/tests/good.sh"), "utf8"), "echo good-ran; exit 0\n");

  const r2 = w.make()({ tip: w.bad, base: w.base });
  assert.deepEqual(w.kinds(), ["boot", "bx_1", "bx_1"], "no second bootstrap");
  assert.deepEqual(w.fake.calls[2].prereqs["batch.bundle"], [state1.syncedSnap]);
  assert.deepEqual([r2.ok, r2.failed, r2.infra], [false, "pill/scripts: bad.sh", false]);
  assert.match(r2.tail, /assertion failed: warm/);
  assert.equal(readState(w).syncedSha, w.bad, "a red check still synced the sandbox");
  assert.ok(!existsSync(join(w.fake.roots.get("bx_1"), "train", "pill/scripts/tests/good.sh")), "the checkout moved to the new tree");
  // Earlier job folders are cleared from the work folder; the newest is kept.
  assert.deepEqual(readdirSync(w.fake.works.get("bx_1")).filter((n) => n.startsWith("mt-job-")), [w.fake.calls[2].files[0]]);

  const r3 = w.make()({ tip: w.docs, base: w.base });
  assert.deepEqual([r3.ok, r3.steps.length, w.fake.calls.length], [true, 0, 3], "nothing to check: no job at all");
});

test("#32119 P1-2 a step is run by its kind from its job's own folder: an older job's npm script in the same work folder never stands in for it", (t) => {
  const fx = fixture(t);
  const head = fx.branch("pkgs", { "pa/x.txt": "a\n", "pb/x.txt": "b\n" });
  const git = makeGit(fx.runner);
  git(["fetch", "--quiet", "origin", "+refs/heads/pkgs:refs/heads/pkgs"]);
  const bundleSrc = join(fx.root, "b.bundle");
  git(["bundle", "create", "--quiet", bundleSrc, "refs/heads/pkgs"]);
  const work = mkdtempSync(join(fx.root, "work-")); // one boat.dev work folder, kept between jobs
  const root = mkdtempSync(join(fx.root, "ws-"));
  const job = (steps, name) => {
    const staging = mkdtempSync(join(fx.root, "staging-"));
    const staged = stageWarmJob({ stagingRoot: staging, bundleFile: bundleSrc, ref: "refs/heads/pkgs", root, entries: warmEntries(steps), stepTimeoutS: 60, npmCiCmd: "echo npm-ran", name });
    cpSync(staging, work, { recursive: true });
    const r = spawnSync("bash", ["-c", staged.command], { cwd: work, encoding: "utf8", env: { ...process.env, PILL_MERGE_TRAIN_WARM_ROOT: root } });
    return { r, parsed: parseWarmOutput(r.stdout) };
  };
  const js = (pkg, name, cmd) => ({ name: `${pkg}: ${name}`, cwd: pkg, pkg, cmd, keys: [`js:${pkg}`] });
  // Job A: npm-0, step-1, npm-2, step-3 (two packages).
  const a = job([js("pa", "build", "true"), js("pb", "build", "true")], "mt-job-1-aaaaaaaa");
  assert.equal(a.r.status, 0, a.r.stdout + a.r.stderr);
  assert.deepEqual([...a.parsed.steps.keys()], [0, 1, 2, 3]);
  // Job B: npm-0, step-1, step-2 (a red node test) in the same work folder, where job A's npm-2 was left.
  const b = job([js("pa", "build", "true"), js("pa", "node tests (1)", "echo 'node test red'; exit 1")], "mt-job-2-bbbbbbbb");
  assert.equal(b.r.status, 1, `job B must be red: ${b.r.stdout}`);
  assert.deepEqual(b.parsed.steps.get(2), { state: "exit", code: 1, secs: b.parsed.steps.get(2).secs, tail: "node test red" });
  assert.equal(b.parsed.end, 1);
  assert.deepEqual(readdirSync(work).filter((n) => n.startsWith("mt-job-")), ["mt-job-2-bbbbbbbb"], "job A's folder was cleared by job B");
});

test("#32119 P2-1 a red step whose output names a gone sandbox is the code's red: no retry, no rotation, never infra", (t) => {
  const w = warmFixture(t);
  assert.equal(w.make()({ tip: w.good, base: w.base }).ok, true);
  const r = w.make()({ tip: w.gone, base: w.base });
  assert.deepEqual([r.ok, r.failed, r.infra, r.code], [false, "pill/scripts: gone.sh", false, 101], w.lines.join("\n"));
  assert.match(r.tail, /a_sandbox_stopped_or_gone_mid_run_ends_the_job_at_once/);
  assert.deepEqual(w.kinds(), ["boot", "bx_1", "bx_1"], "the same sandbox, once");
  assert.deepEqual(w.fake.destroyed, []);

  // The same tail handed back as the hub's `output_tail` of a red run (exit 1, MERGE_TRAIN_END 1): red, not infra.
  w.fake.hook = (call) =>
    call.sandbox.sandbox === "bx_1"
      ? { ok: false, jobId: "job_x", state: "failed", exitCode: 1, output: `MERGE_TRAIN_SYNCED ${"0".repeat(40)}\n=== MERGE_TRAIN_STEP 0 exit 1 3s\ntest a_sandbox_stopped_or_gone_mid_run_ends_the_job_at_once ... FAILED\n=== MERGE_TRAIN_END 1\n`, sandboxId: null, hubLog: null, outputTail: "a_sandbox_stopped_or_gone_mid_run_ends_the_job_at_once FAILED", error: null }
      : null;
  const red = w.make()({ tip: w.bad, base: w.base });
  assert.deepEqual([red.ok, red.infra, red.failed], [false, false, "pill/scripts: bad.sh"]);
  assert.deepEqual(w.kinds(), ["boot", "bx_1", "bx_1", "bx_1"]);
});

test("#32119 P2-3 fails closed: a result missing a planned step, or a red end with nothing to blame, is never green", (t) => {
  const w = warmFixture(t);
  assert.equal(w.make()({ tip: w.good, base: w.base }).ok, true);
  // END 0 and exit 0, but the planned step never reported: infra, not green.
  w.fake.hook = (call) => (call.sandbox.sandbox === "bx_1" ? { ok: true, jobId: "job_y", state: "done", exitCode: 0, output: "=== MERGE_TRAIN_END 0\n", sandboxId: null, hubLog: null, error: null } : null);
  const missing = w.make()({ tip: w.good, base: w.base });
  assert.deepEqual([missing.ok, missing.infra, missing.failed], [false, true, "boat-warm: job"]);
  // END 1 with every reported step green (a group cut short): infra, not green.
  w.fake.hook = (call) => (call.sandbox.sandbox === "bx_1" ? { ok: false, jobId: "job_z", state: "failed", exitCode: 1, output: "=== MERGE_TRAIN_STEP 0 skipped\n=== MERGE_TRAIN_END 1\n", sandboxId: null, hubLog: null, error: null } : null);
  const skipped = w.make()({ tip: w.good, base: w.base });
  assert.deepEqual([skipped.ok, skipped.infra], [false, true]);
});

test("#32119 M2 a short TTL: timeouts never outlast the sandbox, its life is stamped before the bootstrap job, and it rotates at a quarter of its TTL", (t) => {
  const w = warmFixture(t, { ttl: 1800, tickMs: 120_000 });
  const before = w.now();
  assert.equal(w.make()({ tip: w.good, base: w.base }).ok, true, w.lines.join("\n"));
  const [boot, check] = w.fake.calls;
  assert.deepEqual([boot.sandbox.ttl_s, boot.sandbox.timeout_s], [1800, 1800], "the hub refuses ttl_s < timeout_s");
  assert.equal(readState(w).createdAt, before, "stamped before the bootstrap job ran (it took 120s)");
  // 120s gone by the time the check is sent: it may run at most what is left.
  assert.equal(check.sandbox.timeout_s, 1800 - 120);
  // A quarter of 1800s (450s) is the margin: with 720s left it still takes a check, with 400s it rotates.
  w.tick(1800_000 - 240_000 - 720_000);
  w.make()({ tip: w.good, base: w.base });
  assert.equal(w.kinds().at(-1), "bx_1");
  w.tick(200_000);
  w.make()({ tip: w.good, base: w.base });
  assert.deepEqual(w.kinds().slice(-2), ["boot", "bx_2"]);
  assert.deepEqual(w.fake.destroyed, ["bx_1"]);
});

test("#32119 makeBoatWarmVerifier: under 30 minutes of TTL left, the sandbox is destroyed and a new one bootstrapped", (t) => {
  const w = warmFixture(t);
  assert.equal(w.make()({ tip: w.good, base: w.base }).ok, true);
  w.tick((28_800 - 1_700) * 1000);
  assert.equal(w.make()({ tip: w.good, base: w.base }).ok, true, w.lines.join("\n"));
  assert.deepEqual(w.fake.destroyed, ["bx_1"]);
  assert.deepEqual(w.kinds(), ["boot", "bx_1", "boot", "bx_2"]);
  assert.deepEqual([readState(w).sandboxId, readState(w).createdAt], ["bx_2", w.now()]);
  assert.ok(w.lines.some((l) => /1700s left; rotating/.test(l)), w.lines.join("\n"));
  w.tick((28_800 - 1_860) * 1000);
  w.make()({ tip: w.bad, base: w.base });
  assert.equal(w.kinds().at(-1), "bx_2", "with 31 minutes left it is kept");
});

test("#32119 makeBoatWarmVerifier: a sandbox gone mid-life (the hub says so) is dropped and the check runs once more on a new one; twice is infra; out of sync re-bootstraps", (t) => {
  const w = warmFixture(t);
  assert.equal(w.make()({ tip: w.good, base: w.base }).ok, true);
  w.fake.gone.add("bx_1");
  assert.equal(w.make()({ tip: w.good, base: w.base }).ok, true, w.lines.join("\n"));
  assert.deepEqual(w.kinds(), ["boot", "bx_1", "bx_1", "boot", "bx_2"]);
  assert.deepEqual(w.fake.destroyed, ["bx_1"], "the lost one is destroyed, best effort");
  assert.ok(w.lines.some((l) => /sandbox bx_1 is gone; once more/.test(l)), w.lines.join("\n"));
  assert.equal(readState(w).sandboxId, "bx_2");

  w.fake.gone.add("bx_2");
  w.fake.failBootstrap = 1;
  const bad = w.make()({ tip: w.bad, base: w.base });
  assert.deepEqual([bad.ok, bad.infra, bad.failed], [false, true, "boat-warm: sandbox"]);
  assert.match(bad.tail, /bootstrap failed: provider refused/);
  assert.equal(existsSync(warmStateFile(w.o.stateDir, "C")), false, "no state is kept for a sandbox that is not there");

  const w2 = warmFixture(t);
  assert.equal(w2.make()({ tip: w2.good, base: w2.base }).ok, true);
  rmSync(join(w2.fake.roots.get("bx_1"), "train", ".git"), { recursive: true, force: true });
  const again = w2.make()({ tip: w2.bad, base: w2.base });
  assert.equal(again.failed, "pill/scripts: bad.sh", w2.lines.join("\n"));
  assert.deepEqual(w2.kinds(), ["boot", "bx_1", "bx_1", "boot", "bx_2"]);
  assert.ok(w2.lines.some((l) => /out of sync: the bundle did not apply here/.test(l)), w2.lines.join("\n"));
});

test("#32119 makeBoatWarmVerifier drives runBatch: a red branch bisected out in the warm sandbox, the rest merged", (t) => {
  const fx = fixture(t);
  const good = fx.branch("fix/good", { "pill/scripts/tests/good.sh": "exit 0\n" });
  const bad = fx.branch("fix/bad", { "pill/scripts/tests/bad.sh": "echo 'red in sandbox'; exit 1\n" });
  const board = new HoldBoard([post(101, "fix/good", good, { lane: "B" }), post(102, "fix/bad", bad, { lane: "B" })]);
  const fake = fakeSandboxes(t);
  board.destroySandbox = (id) => fake.board.destroySandbox(id);
  const d = deps(fx, board, { runJob: (a) => fake.run(a) });
  delete d.verify;
  const s = runBatch(opts(fx, { lane: "B", verifyMode: "boat-warm", stateDir: join(fx.root, "state"), sandboxTtl: 28_800, sandboxSize: "large" }), d);
  assert.equal(s.status, "merged", d.lines.join("\n"));
  assert.deepEqual(s.merged.map((m) => m.seq), [101]);
  assert.deepEqual(s.ejected.map((e) => [e.seq, e.kind]), [[102, "verify"]]);
  assert.match(board.replies.find((r) => r.seq === 102).body, /red in sandbox/);
  assert.equal(fake.calls.filter((c) => c.sandbox.keep).length, 1, "one bootstrap for the whole bisect");
  assert.equal(fake.calls[0].sandbox.size, "large");
  assert.ok(fake.calls.slice(1).every((c) => c.sandbox.sandbox === "bx_1"));
  assert.ok(fake.calls.length >= 3, "the stack, then its prefixes, each in the same sandbox");
});

test("#32119 boatWarmScript: Rust and the rest run side by side; the first red group stops the other; any step not exiting 0 is red; results in plan order", (t) => {
  const fx = fixture(t);
  const git = makeGit(fx.runner);
  const bundleSrc = join(fx.root, "b.bundle");
  git(["bundle", "create", "--quiet", bundleSrc, "refs/heads/main"]);
  const root = mkdtempSync(join(fx.root, "ws-"));
  const work = mkdtempSync(join(fx.root, "work-"));
  const run = (steps, env = {}) => {
    const staging = mkdtempSync(join(fx.root, "staging-"));
    const entries = warmEntries(steps);
    const staged = stageWarmJob({ stagingRoot: staging, bundleFile: bundleSrc, ref: "refs/heads/main", root, entries, env: { PILL_MERGE_TRAIN_LANE: "C" }, stepTimeoutS: 60 });
    cpSync(staging, work, { recursive: true });
    const started = Date.now();
    const r = spawnSync("bash", ["-c", staged.command], { cwd: work, encoding: "utf8", env: { ...process.env, PILL_MERGE_TRAIN_WARM_ROOT: "", ...env } });
    return { r, entries, secs: (Date.now() - started) / 1000, parsed: parseWarmOutput(r.stdout) };
  };
  const rust = (name, cmd) => ({ name: `rust: ${name}`, cwd: ".", cmd, keys: ["rust:pill/Cargo.toml"] });
  const js = (name, cmd) => ({ name: `pill/scripts: ${name}`, cwd: ".", cmd, keys: ["scripts:node"] });

  const green = run([rust("a", "sleep 2; echo rust-$PILL_MERGE_TRAIN_LANE; test -f README.md"), js("b", "sleep 2; echo js-ok; test -f \"$PILL_MERGE_TRAIN_FILES_FILE\"")]);
  assert.equal(green.r.status, 0, green.r.stdout + green.r.stderr);
  assert.deepEqual(green.entries.map((e) => e.group), ["rust", "other"]);
  assert.ok(green.secs < 3.8, `ran side by side (${green.secs}s)`);
  assert.equal(green.parsed.end, 0);
  assert.deepEqual([...green.parsed.steps.values()].map((s) => [s.state, s.code]), [["exit", 0], ["exit", 0]]);
  assert.match(green.parsed.steps.get(0).tail, /rust-C/);
  assert.match(green.parsed.synced, /^[0-9a-f]{40}$/);
  assert.ok(existsSync(join(root, "train", ".git")), "checked out at <root>/train");

  const red = run([rust("long", "sleep 30"), rust("after", "echo never"), js("bad", "echo 'js broke'; exit 3")]);
  assert.equal(red.r.status, 1, red.r.stdout + red.r.stderr);
  assert.ok(red.secs < 15, `the other group was stopped (${red.secs}s)`);
  assert.equal(red.parsed.end, 1);
  assert.deepEqual(red.parsed.steps.get(2), { state: "exit", code: 3, secs: red.parsed.steps.get(2).secs, tail: "js broke" });
  assert.equal(red.parsed.steps.get(0).state, "cancelled");
  assert.equal(red.parsed.steps.get(1).state, "skipped");

  const seq = run([js("one", "exit 0"), js("two", "exit 5"), js("three", "echo never")]);
  assert.deepEqual(seq.entries.map((e) => e.group), ["all", "all", "all"]);
  assert.deepEqual([...seq.parsed.steps.values()].map((s) => (s.state === "exit" ? s.code : s.state)), [0, 5, "skipped"]);
  assert.equal(seq.parsed.end, 1);

  // A group's result is written whole (a temp file renamed into place), never truncated then filled.
  const script = boatWarmScript({ ref: "refs/heads/main", entries: warmEntries([rust("a", "true"), js("b", "true")]) });
  assert.match(script, /printf '%s\\n' "\$rc" >"\$logs\/rust\.rc\.tmp" && mv -f "\$logs\/rust\.rc\.tmp" "\$logs\/rust\.rc"/);
  assert.doesNotMatch(script, /echo \$\? >/);
  assert.match(script, /run_entry 0 rust '\.' step/);
  assert.doesNotMatch(script, /-f "\$here\/npm-/, "an entry's kind is said, never guessed from the files there");

  const entries = warmEntries([{ name: "pill/client/app: build", cwd: "pill/client/app", pkg: "pill/client/app", forceCi: true, cmd: "npm run build", keys: ["js:pill/client/app"] }, rust("x", "true")]);
  assert.deepEqual(entries.map((e) => [e.name, e.kind, e.group]), [["pill/client/app: npm ci", "npm", "other"], ["pill/client/app: build", "step", "other"], ["rust: x", "step", "rust"]]);
  assert.equal(entries[0].forceCi, true);
});

test("#32119 M6 --sandbox-root: the warm root falls back to $HOME/merge-train-warm when it cannot be made", (t) => {
  const fx = fixture(t);
  const git = makeGit(fx.runner);
  const bundleSrc = join(fx.root, "b.bundle");
  git(["bundle", "create", "--quiet", bundleSrc, "refs/heads/main"]);
  const home = mkdtempSync(join(fx.root, "home-"));
  const staging = mkdtempSync(join(fx.root, "staging-"));
  const staged = stageWarmJob({ stagingRoot: staging, bundleFile: bundleSrc, ref: "refs/heads/main", root: "/proc/pill-merge-train-cannot-be-made", entries: warmEntries([{ name: "pill/scripts: t", cwd: ".", cmd: "pwd", keys: ["scripts:t"] }]) });
  const r = spawnSync("bash", ["-c", staged.command], { cwd: staging, encoding: "utf8", env: { ...process.env, HOME: home, PILL_MERGE_TRAIN_WARM_ROOT: "" } });
  assert.equal(r.status, 0, r.stdout + r.stderr);
  assert.match(r.stdout, new RegExp(`${join(home, "merge-train-warm", "train").replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}`));
  assert.ok(existsSync(join(home, "merge-train-warm", "train", ".git")));
});

test("#32119 M6 the leaf cache is held to one main and to LEAF_CACHE_MAX answers", (t) => {
  const fx = fixture(t);
  const leaf = fx.branch("docs/leaf", { "docs/l.md": "l\n" });
  const git = makeGit(fx.runner);
  const posts = [post(701, "docs/leaf", leaf, { lane: "C" })];
  const cache = new Map();
  for (let i = 0; i < LEAF_CACHE_MAX + 10; i++) cache.set(`k${i}`, { leaf: false });
  const base1 = git(["rev-parse", "origin/main"]).trim();
  const adopted = adoptLeafCandidates({ git, posts, base: base1, cache });
  assert.deepEqual(adopted.map((c) => c.seq), [701]);
  assert.ok(cache.size <= 3, `cleared past the bound (${cache.size})`);
  const kept = cache.size;
  adoptLeafCandidates({ git, posts, base: base1, cache });
  assert.equal(cache.size, kept, "the same main reuses its answers");
  const base2 = fx.landOnMain({ "z.txt": "z\n" });
  git(["fetch", "--quiet", "origin"]);
  adoptLeafCandidates({ git, posts, base: base2, cache });
  assert.ok([...cache.keys()].filter((k) => k.startsWith("701:")).every((k) => k.endsWith(base2)), "a new main starts the cache again");
  assert.equal(git.try(["rev-parse", "--verify", "--quiet", candidateRef("C-leaf", 701)]).code, 1, "its fetch ref is gone");
});

test("#32119 gitTreeFs plans from a commit's tree without a checkout, as treeFs does from a directory", (t) => {
  const fx = fixture(t);
  const head = fx.branch("fix/x", { "pill/scripts/tests/x.sh": "exit 0\n", "pill/client/app/package.json": '{"scripts":{"build":"vite build"}}', "pill/client/app/src/a.ts": "" });
  const git = makeGit(fx.runner);
  git(["fetch", "--quiet", "origin", "fix/x"]);
  const fs = gitTreeFs(git, head);
  assert.equal(fs.exists("pill/scripts/tests/x.sh"), true);
  assert.equal(fs.exists("pill/scripts/tests"), true);
  assert.equal(fs.exists("nope"), false);
  assert.deepEqual(fs.listDir("pill/client/app"), ["package.json", "src"]);
  assert.ok(fs.listDir(".").includes("README.md"));
  assert.deepEqual(fs.readJson("pill/client/app/package.json"), { scripts: { build: "vite build" } });
  assert.equal(fs.readText("missing"), null);
  const files = ["pill/scripts/tests/x.sh", "pill/client/app/src/a.ts"];
  assert.deepEqual(planVerification(files, fs).map((s) => s.name), ["pill/client/app: build", "pill/scripts: x.sh"]);
  assert.deepEqual(branchFiles(git, git(["rev-parse", "origin/main"]).trim(), head).sort(), ["pill/client/app/package.json", "pill/client/app/src/a.ts", "pill/scripts/tests/x.sh"]);
});

test("#32119 M7 a JS package's siblings (tsconfig paths, file: deps) get node_modules before its steps: plan, warm entries and the local verifier", (t) => {
  const fs = fakeFs({
    "pill/client/app/package.json": JSON.stringify({ scripts: { build: "tsc --noEmit -p . && vite build" } }),
    "pill/client/app/tsconfig.json": JSON.stringify({ compilerOptions: { paths: { "@pill/sync": ["../sync/src/index.ts"], "@x/*": ["./src/x/*"] } } }),
    "pill/client/sync/package.json": JSON.stringify({ dependencies: { "@pill/proto": "file:../proto" } }),
    "pill/client/proto/package.json": "{}",
    "pill/client/web/package.json": JSON.stringify({ scripts: { build: "vite build" }, devDependencies: { "@pill/app": "file:../app", gone: "file:../nope" } }),
  });
  assert.deepEqual(siblingPackages("pill/client/app", fs), ["pill/client/proto", "pill/client/sync"], "transitive, deepest first");
  assert.deepEqual(siblingPackages("pill/client/proto", fs), []);
  assert.deepEqual(siblingPackages("pill/client/web", fs), ["pill/client/proto", "pill/client/sync", "pill/client/app"], "file: deps; a missing sibling is skipped");

  const plan = planVerification(["pill/client/app/src/thread/blocks.ts"], fs);
  assert.deepEqual(plan.map((st) => st.name), ["pill/client/app: build"]);
  assert.deepEqual(plan[0].prepPkgs, ["pill/client/proto", "pill/client/sync", "pill/client/app"]);
  assert.deepEqual(warmEntries(plan).map((e) => [e.name, e.kind, e.cwd]), [
    ["pill/client/proto: npm ci", "npm", "pill/client/proto"],
    ["pill/client/sync: npm ci", "npm", "pill/client/sync"],
    ["pill/client/app: npm ci", "npm", "pill/client/app"],
    ["pill/client/app: build", "step", "pill/client/app"],
  ]);
  // Without a tsconfig or file: deps nothing changes.
  const plain = planVerification(["pill/client/proto/src/a.ts"], fakeFs({ "pill/client/proto/package.json": JSON.stringify({ scripts: { build: "tsc" } }) }));
  assert.deepEqual(plain[0].prepPkgs, ["pill/client/proto"]);

  // The local verifier prepares the sibling first: the app's build passes only when sync's node_modules is stamped.
  const fx = fixture(t);
  const head = fx.branch("feat/app", {
    "pill/client/app/package.json": JSON.stringify({ scripts: { build: "node -e \"process.exit(require('fs').existsSync('../sync/node_modules/.merge-train-lockhash') ? 0 : 7)\"" } }),
    "pill/client/app/tsconfig.json": JSON.stringify({ compilerOptions: { paths: { "@pill/sync": ["../sync/src/index.ts"] } } }),
    "pill/client/app/src/a.ts": "export const a = 1;\n",
    "pill/client/sync/package.json": "{}",
  });
  const git = makeGit(fx.runner);
  git(["fetch", "--quiet", "origin", "+refs/heads/*:refs/remotes/origin/*"]);
  const base = git(["rev-parse", "origin/main"]).trim();
  const o = opts(fx, { npmCiCmd: "true", warmNodeModules: false });
  const worktree = makeWorktree(git, o.logDir);
  t.after(() => worktree.dispose());
  const r = makeVerifier({ git, worktree, opts: o, log: () => {} })({ tip: head, base });
  const text = readFileSync(r.logFile, "utf8");
  assert.equal(r.ok, true, text);
  assert.ok(text.indexOf("## pill/client/sync: node_modules installed") < text.indexOf("## pill/client/app: node_modules installed"), text);
});

// ---------------------------------------------------------------------------
// #32689: the thread's own MCP tool server, the /tmp entry point, the warm root said, the warm sandbox's owner,
// JSONC tsconfig, compiled-in crate files.

const MCP_KEY = "tk_MCP_SECRET_never_in_argv";

/**
 * A stand-in for a node's tool server (`crates/node/src/tools.rs`), in a
 * process of its own (CliBoard's calls block this one): the key line first,
 * then JSON-RPC a line each way. It answers as the node and hub do: a
 * result's `content[0].text` (the hub's raw answer), `isError` for a
 * refusal, a JSON-RPC -32601 for a tool it does not know by name (only
 * `tool_run` reaches it), the node's "this thread has no tool named" for one
 * it does not list. Every line it is sent is logged, per connection.
 */
async function mcpServer(t) {
  const dir = mkdtempSync(join(tmpdir(), "pill-merge-train-mcp-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const logFile = join(dir, "lines.jsonl");
  const js = join(dir, "server.cjs");
  writeFileSync(
    js,
    `const net = require("node:net");
const fs = require("node:fs");
const log = (v) => fs.appendFileSync(${JSON.stringify(logFile)}, JSON.stringify(v) + "\\n");
let conn = 0;
const ok = (v) => ({ content: [{ type: "text", text: typeof v === "string" ? v : JSON.stringify(v) }], isError: false });
const refused = (text) => ({ content: [{ type: "text", text }], isError: true });
function answer(name, a) {
  if (name === "board_read") {
    if ((a.labels || []).includes("lane=Z")) return ok({ threads: [], more: true, next_before: 500 });
    const pages = { undefined: [300, true, 300], 300: [200, true, 200], 200: [100, false, null] };
    const [seq, more, next] = pages[a.before];
    return ok({ threads: [{ root: { seq, labels: { status: "ready", lane: "A", branch: "b" + seq } } }], more, next_before: next });
  }
  if (name === "board_label") return a.seq === 999 ? refused("lock is claimed, not free\\n" + JSON.stringify({ reason: "label_conflict" })) : ok({ output: { kind: "done" }, revision: 2 });
  if (name === "board_reply") return ok({ output: { kind: "created" }, revision: 3 });
  if (name === "item_close") return refused("this thread has no tool named item_close");
  if (name === "record_rows" && a.collection === "items") return ok({ rows: [{ id: a.id, waits_on: [{ on: { kind: "hold", hold: "hld_q" } }] }], truncated: false });
  if (name === "record_rows" && a.collection === "holds") return ok({ rows: [{ id: a.id, state: "active", reason: "merge-queue: queued" }] });
  if (name === "job_start") return ok({ output: { kind: "created", row: { kind: "job", id: "job_01MCP" } }, revision: 4, op: "job_01MCP" });
  if (name === "job_output") return ok({ chunks: [{ stream: "stdout", text: "hello " }, { stream: "stderr", text: "world" }], next: 11, end: 11, dropped: false });
  if (name === "sandbox_destroy") return a.sandbox === "bx_REFUSED" ? refused("not this thread's sandbox") : ok({ ok: true });
  return ok({ output: { kind: "done" } });
}
const server = net.createServer((sock) => {
  const id = ++conn;
  let buf = "";
  let keyed = false;
  sock.setEncoding("utf8");
  // A client that exits as soon as it has its answer may reset the line: never this server's end.
  sock.on("error", () => {});
  const send = (v) => sock.write(JSON.stringify(v) + "\\n");
  sock.on("data", (chunk) => {
    buf += chunk;
    let i;
    while ((i = buf.indexOf("\\n")) >= 0) {
      const line = buf.slice(0, i);
      buf = buf.slice(i + 1);
      let msg;
      try {
        msg = JSON.parse(line);
      } catch {
        // Not the tool protocol (a port probe's \`HEAD / HTTP/1.1\`): that connection only is dropped.
        return sock.destroy();
      }
      log({ conn: id, msg });
      if (!keyed) {
        if (msg.key !== ${JSON.stringify(MCP_KEY)}) return sock.destroy();
        keyed = true;
        continue;
      }
      if (msg.method === "initialize") send({ jsonrpc: "2.0", id: msg.id, result: { protocolVersion: "2025-06-18", capabilities: { tools: {} }, serverInfo: { name: "pill" } } });
      else if (msg.method === "tools/call") {
        const { name, arguments: a } = msg.params;
        // Lazy tools: not known by their own name, only through tool_run.
        if (["wait_remove", "wiki_check_watch_paths", "flat_err", "flat_refused"].includes(name)) send({ jsonrpc: "2.0", id: msg.id, error: { code: -32601, message: "unknown tool: " + name } });
        // A flat tool surface: no tool_run either (said as a JSON-RPC error, or as the node's own words).
        else if (name === "tool_run" && msg.params.arguments.name === "flat_err") send({ jsonrpc: "2.0", id: msg.id, error: { code: -32601, message: "unknown tool: tool_run" } });
        else if (name === "tool_run" && msg.params.arguments.name === "flat_refused") send({ jsonrpc: "2.0", id: msg.id, result: refused("this thread has no tool named tool_run") });
        else if (name === "tool_run") send({ jsonrpc: "2.0", id: msg.id, result: msg.params.arguments.name === "item_close" || msg.params.arguments.name === "wait_remove" || msg.params.arguments.name === "wiki_check_watch_paths" ? ok({ output: { kind: "done" }, via: "tool_run" }) : refused("tool_run: no") });
        else send({ jsonrpc: "2.0", id: msg.id, result: answer(name, a) });
      }
    }
  });
});
server.listen(0, "127.0.0.1", () => console.log("PORT " + server.address().port));
`,
  );
  const child = spawn(process.execPath, [js], { stdio: ["ignore", "pipe", "inherit"] });
  t.after(() => child.kill());
  const port = await new Promise((done, fail) => {
    let out = "";
    child.stdout.on("data", (d) => {
      out += d;
      const m = /PORT (\d+)/.exec(out);
      if (m) done(Number(m[1]));
    });
    child.on("exit", (code) => fail(new Error(`the stand-in tool server exited ${code}`)));
  });
  const lines = () => (existsSync(logFile) ? readFileSync(logFile, "utf8").trim().split("\n").filter(Boolean).map((l) => JSON.parse(l)) : []);
  const calls = () => lines().filter((l) => l.msg.method === "tools/call").map((l) => ({ conn: l.conn, name: l.msg.params.name, args: l.msg.params.arguments }));
  return { at: `127.0.0.1:${port}`, lines, calls };
}

test("#32689 pickTransport: auto takes the thread's tool server only with PILL_TOOLS_AT + PILL_TOOLS_KEY and no pill-hub; --transport validates", () => {
  const tools = { PILL_TOOLS_AT: "127.0.0.1:1", PILL_TOOLS_KEY: "k" };
  assert.equal(pickTransport("auto", tools), "mcp");
  assert.equal(pickTransport(undefined, tools), "mcp");
  assert.equal(pickTransport("auto", { ...tools, PILL_HUB_BIN: "/usr/bin/pill-hub" }), "cli", "a pill-hub named wins");
  assert.equal(pickTransport("auto", { ...tools, PILL_HUB_DATA: "/var/pill" }), "cli", "on the hub's own box");
  assert.equal(pickTransport("auto", tools, { bin: "/x/pill-hub" }), "cli", "a binary given to CliBoard");
  assert.equal(pickTransport("auto", { PILL_TOOLS_AT: "127.0.0.1:1" }), "cli", "no key: cli");
  assert.equal(pickTransport("auto", { PILL_TOOLS_AT: " ", PILL_TOOLS_KEY: "k" }), "cli");
  assert.equal(pickTransport("mcp", {}), "mcp");
  assert.equal(pickTransport("CLI", tools), "cli");
  assert.equal(parseArgs(["--lane", "A", "--dry-run"]).transport, "auto");
  assert.equal(parseArgs(["--lane", "A", "--dry-run", "--transport", "MCP"]).transport, "mcp");
  assert.throws(() => parseArgs(["--lane", "A", "--dry-run", "--transport", "ws"]), /--transport must be auto, cli or mcp/);
  assert.throws(() => new CliBoard({ transport: "mcp", env: {} }), (e) => e instanceof UsageError && /PILL_TOOLS_AT and PILL_TOOLS_KEY/.test(e.message));
  assert.equal(new CliBoard({ env: tools }).transport, "mcp");
  assert.equal(new CliBoard({ env: { ...tools, PILL_HUB_DATA: "/d" } }).bin, "pill-hub");
  assert.equal(new CliBoard({ env: { PILL_HUB_BIN: "/opt/pill-hub" } }).bin, "/opt/pill-hub");
});

test("#32689 hubCallOf: CliBoard's pill-hub words become the hub call the hub's own CLI makes", () => {
  assert.deepEqual(hubCallOf(["board", "read", "waves/merges", "--label", "status=ready", "--label", "lane=A", "--fields", "seq,labels", "--limit", "500", "--before", "300", "--project", "prj_X", "--json"]), {
    do: "read",
    name: "board.read",
    args: { channel: "waves/merges", labels: ["status=ready", "lane=A"], fields: ["seq", "labels"], limit: 500, before: 300, project: "prj_X" },
  });
  assert.deepEqual(hubCallOf(["board", "read", "32119", "--view", "full", "--limit", "1", "--json"]).args, { thread: 32119, view: "full", limit: 1 });
  assert.deepEqual(hubCallOf(["board", "label", "5", "--set", "lock=claimed", "--set", "holder=h", "--unset", "head", "--if", "lock=free", "--if-unset", "x", "--json"]), {
    do: "command",
    name: "board.label",
    args: { seq: 5, set: { lock: "claimed", holder: "h" }, unset: ["head"], if_unset: ["x"], if: { lock: "free" } },
  });
  // A reply's body is its third word, whatever it looks like.
  assert.deepEqual(hubCallOf(["board", "reply", "7", "--set looks like an option", "--project", "prj_X", "--json"]), {
    do: "command",
    name: "board.reply",
    args: { thread: 7, body: "--set looks like an option", labels: {}, project: "prj_X" },
  });
  assert.deepEqual(hubCallOf(["cmd", "wait.remove", JSON.stringify({ waiter: { kind: "item", item: "itm_1" } })]), { do: "command", name: "wait.remove", args: { waiter: { kind: "item", item: "itm_1" } } });
  assert.deepEqual(hubCallOf(["read", "record.rows", '{"collection":"jobs"}']), { do: "read", name: "record.rows", args: { collection: "jobs" } });
  assert.throws(() => hubCallOf(["board", "post", "dev/hub", "x"]), /no hub call/);
  assert.throws(() => hubCallOf(["tasks", "run"]), /no hub call/);
});

test("#32689 CliBoard over the thread's MCP tool server: the same calls, the key only in the environment, tool_run only for an unknown tool, a refusal never retried", async (t) => {
  const srv = await mcpServer(t);
  const env = { PATH: process.env.PATH, HOME: process.env.HOME, PILL_TOOLS_AT: srv.at, PILL_TOOLS_KEY: MCP_KEY };
  const spawned = [];
  const board = new CliBoard({ env, project: "prj_X", token: "tok_UNUSED", spawn: (cmd, args, o) => (spawned.push({ cmd, args, env: o.env }), run(cmd, args, o)) });
  assert.equal(board.transport, "mcp");

  // Paged queue reads: board_read with the CLI's own arguments.
  assert.deepEqual(board.readReady("A").map((m) => m.seq), [300, 200, 100]);
  const reads = srv.calls().filter((c) => c.name === "board_read");
  assert.deepEqual(reads.map((c) => c.args.before), [undefined, 300, 200]);
  for (const c of reads) assert.deepEqual({ ...c.args, before: undefined }, { channel: "waves/merges", labels: ["status=ready", "lane=A"], fields: ["seq", "labels"], limit: 500, project: "prj_X", before: undefined });
  assert.throws(() => board.readReady("Z"), /paging did not move back/);

  // CAS label: ok, and a refusal said back once (never through tool_run, never again).
  assert.deepEqual(board.label(5, { if: { lock: "free" }, set: { lock: "claimed", holder: "h" }, unset: ["head"], ifUnset: ["x"] }), { ok: true });
  assert.deepEqual(srv.calls().filter((c) => c.name === "board_label").pop().args, { seq: 5, set: { lock: "claimed", holder: "h" }, unset: ["head"], if_unset: ["x"], if: { lock: "free" }, project: "prj_X" });
  const before = srv.calls().length;
  const conflict = board.label(999, { if: { lock: "free" }, set: { lock: "claimed" } });
  assert.equal(conflict.ok, false);
  assert.match(conflict.error, /label_conflict/);
  assert.deepEqual(srv.calls().slice(before).map((c) => c.name), ["board_label"], "a refusal is the answer: one call, no tool_run");
  assert.deepEqual(board.reply(7, "merged"), { ok: true });

  // A lazy tool (-32601 by its name) goes once more through tool_run; so does one the node does not list.
  assert.deepEqual(board.releaseMergeHold("itm_1", 7), { ok: true, released: ["hld_q"] });
  const tail = srv.calls().slice(-4);
  assert.deepEqual(tail.map((c) => c.name), ["record_rows", "record_rows", "wait_remove", "tool_run"]);
  assert.deepEqual(tail[2].args, { waiter: { kind: "item", item: "itm_1" }, on: { kind: "hold", hold: "hld_q" } });
  assert.deepEqual(tail[3].args, { name: "wait_remove", args: tail[2].args });
  assert.equal(tail[2].conn, tail[3].conn, "the fallback rides the same session");
  assert.deepEqual(board.closeItem("itm_1", "merged"), { ok: true });
  assert.deepEqual(srv.calls().slice(-2).map((c) => c.name), ["item_close", "tool_run"]);
  assert.deepEqual(board.checkWatchPaths(["a.txt"], "abc"), { ok: true });
  assert.deepEqual(srv.calls().pop().args, { name: "wiki_check_watch_paths", args: { paths: ["a.txt"], commit: "abc", project: "prj_X" } });

  // The job helpers: job_start's id, job_output's chunks, sandbox_destroy (a refusal not retried).
  assert.deepEqual(board.startJob({ thread: "thr_T", command: "true", sandbox: { keep: true } }), { ok: true, job: "job_01MCP" });
  assert.deepEqual(srv.calls().pop().args, { thread: "thr_T", command: "true", notify_on_end: false, sandbox: { keep: true } });
  assert.deepEqual(board.jobOutput("job_01MCP", 0), { ok: true, text: "hello world", next: 11, more: false, dropped: false });
  assert.deepEqual(board.destroySandbox("bx_1"), { ok: true });
  const n = srv.calls().length;
  assert.deepEqual(board.destroySandbox("bx_REFUSED"), { ok: false, error: "not this thread's sandbox" });
  assert.deepEqual(srv.calls().slice(n).map((c) => c.name), ["sandbox_destroy"]);

  // Every session opened with the key line, then initialize; the key was never an argument of any process.
  const opened = new Map();
  for (const l of srv.lines()) if (!opened.has(l.conn)) opened.set(l.conn, l.msg);
  assert.ok(opened.size >= 10);
  for (const first of opened.values()) assert.deepEqual(first, { key: MCP_KEY });
  assert.ok(spawned.length >= 10);
  for (const s of spawned) {
    assert.equal(s.cmd, process.execPath);
    assert.deepEqual(s.args, ["-e", MCP_CALL_HELPER]);
    assert.ok(!JSON.stringify(s.args).includes(MCP_KEY), "never in argv");
    assert.equal(s.env.PILL_TOOLS_KEY, MCP_KEY, "only in the environment");
  }
  assert.ok(!srv.lines().some((l) => JSON.stringify(l.msg).includes("tok_UNUSED")), "no --as-thread token over mcp");
  assert.ok(!MCP_CALL_HELPER.includes("curl"), "no curl");
});

test("#32689 CliBoard over mcp: a tool server that is not there is an error, never a hang or a throw", () => {
  const board = new CliBoard({ env: { PATH: process.env.PATH, PILL_TOOLS_AT: "127.0.0.1:9", PILL_TOOLS_KEY: MCP_KEY }, mcpTimeoutMs: 15_000 });
  const res = board.label(5, { set: { a: "b" } });
  assert.equal(res.ok, false);
  assert.match(res.error, /tool server/);
  assert.throws(() => board.readReady("A"), /board read waves\/merges: .*tool server/);
});

test("#32689 entry point: run through a symlink (macOS /tmp -> /private/tmp) the script still runs", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "pill-merge-train-link-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  mkdirSync(join(dir, "real"));
  writeFileSync(join(dir, "real", "x.mjs"), "");
  symlinkSync(join(dir, "real"), join(dir, "tmp"));
  const url = pathToFileURL(join(dir, "real", "x.mjs")).href;
  assert.equal(isEntryPoint(join(dir, "tmp", "x.mjs"), url), true, "through the linked folder");
  assert.equal(isEntryPoint(join(dir, "real", "x.mjs"), url), true);
  assert.equal(isEntryPoint(join(dir, "real", "y.mjs"), url), false, "another file (not there: resolved paths)");
  assert.equal(isEntryPoint(undefined, url), false);
  // The script itself, through a linked folder: --help answers (the bug: nothing, exit 0).
  const linked = join(dir, "scripts-link");
  symlinkSync(dirname(SCRIPT), linked);
  const r = spawnSync(process.execPath, [join(linked, "pill-merge-train.mjs"), "--help"], { encoding: "utf8" });
  assert.equal(r.status, 0, r.stderr);
  assert.match(r.stdout, /^usage: node pill\/scripts\/pill-merge-train\.mjs/);
});

test("#32689 MERGE_TRAIN_ROOT: the warm script says the root it settled on, the runner reads it (never from a step) and logs it", (t) => {
  assert.match(boatWarmScript({ ref: "refs/x" }), /echo "MERGE_TRAIN_ROOT \$ROOT"\nTRAIN="\$ROOT\/train"/);
  const sha = "a".repeat(40);
  assert.equal(parseWarmOutput(`MERGE_TRAIN_ROOT /home/user/merge-train-warm\nMERGE_TRAIN_SYNCED ${sha}\n=== MERGE_TRAIN_END 0\n`).root, "/home/user/merge-train-warm");
  assert.equal(parseWarmOutput(`MERGE_TRAIN_SYNCED ${sha}\n=== MERGE_TRAIN_STEP 0 exit 0 1s\nMERGE_TRAIN_ROOT /evil\n=== MERGE_TRAIN_END 0\n`).root, null, "a step's output never speaks for the script");
  assert.equal(parseWarmOutput("MERGE_TRAIN_ROOT /first\nMERGE_TRAIN_ROOT /second\n").root, "/first");
  assert.equal(parseWarmOutput("").root, null);

  // The runner logs where the sandbox really is: the $HOME fallback, not the configured root.
  const w = warmFixture(t);
  const home = mkdtempSync(join(w.fx.root, "home-"));
  w.o.sandboxRoot = "/proc/pill-merge-train-cannot-be-made";
  // Every job of this sandbox run as boat.dev would (one work folder, added to), leaving the root to the script: the
  // configured one cannot be made, so it falls back under $HOME.
  const work = mkdtempSync(join(w.fx.root, "work-"));
  w.fake.hook = (call) => {
    cpSync(call.sandbox.folder, work, { recursive: true });
    const r = spawnSync("bash", ["-c", call.command], { cwd: work, encoding: "utf8", env: { ...process.env, HOME: home, PILL_MERGE_TRAIN_WARM_ROOT: "" } });
    return { ok: r.status === 0, jobId: "job_x", state: r.status === 0 ? "done" : "failed", exitCode: r.status, output: `${r.stdout}${r.stderr}`, sandboxId: call.sandbox.keep ? "bx_HOME" : null, hubLog: null, error: null };
  };
  const res = w.make()({ tip: w.good, base: w.base });
  assert.equal(res.ok, true, w.lines.join("\n"));
  const ready = w.lines.find((l) => /ready at/.test(l));
  assert.equal(ready, `boat-warm: sandbox bx_HOME ready at ${join(home, "merge-train-warm")}/train`, w.lines.join("\n"));
});

test("#32689 R1 the warm sandbox's owner thread is saved; another thread's (or an unrecorded one) is left alone, never reused or destroyed", (t) => {
  const w = warmFixture(t);
  assert.equal(w.make()({ tip: w.good, base: w.base }).ok, true);
  assert.deepEqual(w.kinds(), ["boot", "bx_1"]);
  assert.equal(readState(w).thread, "thr_TRAIN");

  // The runner comes back under another thread: a new kept sandbox; bx_1 gets no job and no destroy.
  w.o.holder = "thr_OTHER";
  w.lines.length = 0;
  const r = w.make()({ tip: w.good, base: w.base });
  assert.equal(r.ok, true, w.lines.join("\n"));
  assert.deepEqual(w.kinds(), ["boot", "bx_1", "boot", "bx_2"], "no job.start in the foreign sandbox");
  assert.deepEqual(w.fake.destroyed, [], "never destroyed: not this thread's");
  assert.ok(w.fake.calls.slice(2).every((c) => c.thread === "thr_OTHER"));
  assert.match(w.lines.join("\n"), /saved sandbox bx_1 was kept by thr_TRAIN, not thr_OTHER; leaving it to its TTL/);
  assert.deepEqual([readState(w).sandboxId, readState(w).thread], ["bx_2", "thr_OTHER"]);

  // The same thread again: reused, no bootstrap.
  w.make()({ tip: w.good, base: w.base });
  assert.deepEqual(w.kinds().slice(4), ["bx_2"]);

  // A state file from before owners were saved: left alone too.
  const file = warmStateFile(w.o.stateDir, "C");
  const legacy = readState(w);
  delete legacy.thread;
  writeFileSync(file, JSON.stringify(legacy));
  w.lines.length = 0;
  w.make()({ tip: w.good, base: w.base });
  assert.deepEqual(w.kinds().slice(5), ["boot", "bx_3"]);
  assert.deepEqual(w.fake.destroyed, []);
  assert.match(w.lines.join("\n"), /saved sandbox bx_2 was kept by an unrecorded thread/);
  assert.equal(readState(w).thread, "thr_OTHER");
});

test("#32689 R2 parseJsonc: comments and trailing commas (never inside strings); siblingPackages reads a commented tsconfig", () => {
  assert.deepEqual(parseJsonc('{\n  // a comment\n  "a": 1, /* block\n  comment */ "b": [1, 2,],\n}\n'), { a: 1, b: [1, 2] });
  assert.deepEqual(parseJsonc('{"url": "http://x//y", "glob": "src/**/*.ts", "c": "a,}", "q": "say \\"//\\""}'), { url: "http://x//y", glob: "src/**/*.ts", c: "a,}", q: 'say "//"' });
  assert.deepEqual(parseJsonc('\uFEFF{"a": [ {"b": 1 , } , ] }'), { a: [{ b: 1 }] });
  assert.equal(parseJsonc("{not json"), null);
  assert.equal(parseJsonc(null), null);
  const fs = fakeFs({
    "pill/client/app/package.json": "{}",
    "pill/client/app/tsconfig.json": `{
  // the app reaches into sync's sources
  "compilerOptions": {
    "strict": true, /* still */
    "paths": {
      "@pill/sync": ["../sync/src/index.ts"], // trailing comma next
    },
  },
}
`,
    "pill/client/sync/package.json": "{}",
  });
  assert.deepEqual(siblingPackages("pill/client/app", fs), ["pill/client/sync"]);
  const plan = planVerification(["pill/client/app/src/x.ts"], { ...fs, readJson: (p) => (p.endsWith("package.json") ? { scripts: { build: "vite build" } } : null) });
  assert.deepEqual(plan[0].prepPkgs, ["pill/client/sync", "pill/client/app"]);
});

test("#32689 R3 compiled-in files outside src/ (assets, fixtures, templates, migrations, schemas, fonts) plan their crate's clippy and tests; its docs do not", () => {
  const fs = fakeFs({
    "pill/Cargo.toml": "[workspace]\n",
    "pill/crates/hub/Cargo.toml": '[package]\nname = "pill-hub"\n',
    "pill/crates/proto/Cargo.toml": '[package]\nname = "pill-proto"\n',
    "pill/crates/record/Cargo.toml": '[package]\nname = "pill-record"\n',
    "pill/crates/node/Cargo.toml": '[workspace]\n\n[package]\nname = "pill-node"\n',
    "pill/desktop/Cargo.toml": '[workspace]\n\n[package]\nname = "pill-desktop"\n',
    "pill/client/app/package.json": "{}",
  });
  const names = (files, plan = {}) => planVerification(files, fs, plan).map((s) => s.name);
  assert.deepEqual(names(["pill/crates/hub/assets/fonts/Inter.ttf"]), ["rust: clippy pill-hub", "rust: tests pill-hub"]);
  assert.deepEqual(names(["pill/crates/proto/fixtures/wire.json"]), ["rust: clippy pill-proto", "rust: tests pill-proto"]);
  assert.deepEqual(names(["pill/crates/record/migrations/0001_init.sql", "pill/crates/hub/templates/mail.html", "pill/crates/hub/schemas/x.json"]), ["rust: clippy pill-hub,pill-record", "rust: tests pill-hub,pill-record"]);
  assert.deepEqual(names(["pill/crates/node/vm/guest-init.sh"]), ["rust: clippy pill-node", "rust: tests pill-node"], "a crate that is its own workspace");
  assert.match(planVerification(["pill/crates/node/vm/guest-init.sh"], fs)[0].cmd, /^cd pill\/crates\/node && cargo clippy --locked -p pill-node /);
  assert.deepEqual(names(["pill/desktop/tauri.conf.json", "pill/desktop/icons/icon.png"]), ["rust: clippy pill-desktop", "rust: tests pill-desktop"], "tauri-build reads them");
  // A test fixture under tests/ is not a test target: the whole suite, on C-leaf too.
  assert.deepEqual(names(["pill/crates/hub/tests/fixtures/x.json"], { lane: "C-leaf" }), ["rust: clippy pill-hub", "rust: tests pill-hub"]);
  // Docs and git's own files are never compiled in; nor is anything outside a crate.
  assert.deepEqual(names(["pill/crates/hub/README.md", "pill/crates/hub/docs/design.mdx", "pill/crates/hub/.gitignore", "docs/x.png", "pill/scripts/x.txt", "pill/plugins/integrations/x/pill-plugin.json"]).filter((n) => n.startsWith("rust")), []);
  assert.deepEqual(names(["pill/client/app/public/logo.png"]).filter((n) => n.startsWith("rust")), [], "a client asset is no crate's");
  assert.equal(neverCompiledIn("pill/crates/hub/README.md"), true);
  assert.equal(neverCompiledIn("pill/crates/hub/assets/x.ttf"), false);
  // Codesigning entitlements are macos-sign.sh's, not cargo's: the pill-deploy suite alone (its own test above).
  assert.deepEqual(names(["pill/crates/node/pill-node.entitlements"]).filter((n) => n.startsWith("rust")), []);
  // But Pill.app's, which pill-desktop's permissions.rs compiles in (COMPILED_IN_FILES).
  for (const lane of ["A", "B"]) assert.deepEqual(names(["pill/desktop/Pill.entitlements"], { lane }), ["rust: clippy pill-desktop", "rust: tests pill-desktop"], lane);
  assert.equal(neverCompiledIn("pill/desktop/Pill.entitlements"), false);
  // A Markdown file under src/ (include_str! prompts) still plans the crate, as before.
  assert.deepEqual(names(["pill/crates/hub/src/prompts/x.md"]), ["rust: clippy pill-hub", "rust: tests pill-hub"]);
  // One beside lib.rs too, in no compiled-in folder: by src/ alone, which the drift guard goes by as well (plansOwnCrate).
  assert.deepEqual(names(["pill/crates/hub/src/guide.md"]), ["rust: clippy pill-hub", "rust: tests pill-hub"]);
  assert.equal(neverCompiledIn("pill/crates/hub/src/guide.md"), true);
  assert.equal(plansOwnCrate("pill/crates/hub/src/guide.md"), true);
  assert.equal(plansOwnCrate("pill/crates/hub/guide.md"), false, "beside Cargo.toml: COMPILED_IN_FILES names one a crate compiles in");
  // M1 keeps such branches out of C-leaf.
  assert.equal(isLeafCandidate(["pill/crates/hub/assets/fonts/Inter.ttf"]), false);
});

test("#32689 Step 4 P2-1 Markdown under a compiled-in folder (zeron-engine's assets/plugin-guides) plans its crate; docs stay out", () => {
  const fs = fakeFs({
    "Cargo.toml": '[workspace]\nresolver = "2"\nmembers = ["crates/engine"]\n',
    "crates/engine/Cargo.toml": '[package]\nname = "zeron-engine"\n',
    "crates/engine/src/plugins/guides.rs": 'pub const PLUGINS: &str = include_str!("../../assets/plugin-guides/plugins.md");\n',
    "pill/Cargo.toml": "[workspace]\n",
    "pill/crates/hub/Cargo.toml": '[package]\nname = "pill-hub"\n',
    "pill/crates/release/Cargo.toml": '[package]\nname = "pill-release"\n',
  });
  const plan = planVerification(["crates/engine/assets/plugin-guides/plugins.md"], fs);
  assert.deepEqual(plan.map((s) => s.name), ["rust: clippy zeron-engine", "rust: tests zeron-engine"]);
  assert.match(plan[0].cmd, /^cargo clippy --locked -p zeron-engine --all-targets -- -D warnings$/, "the root workspace: no cd");
  assert.match(plan[1].cmd, /^if cargo nextest --version [^]*cargo nextest run --locked -p zeron-engine /);
  for (const f of ["crates/engine/assets/x.md", "pill/crates/hub/prompts/system.md", "pill/crates/hub/templates/mail.mdx", "pill/crates/release/keys/README.md", "pill/crates/hub/fixtures/a.markdown", "pill/crates/hub/schemas/x.md", "pill/crates/hub/migrations/notes.md", "pill/crates/hub/fonts/LICENSE.md"]) {
    assert.equal(neverCompiledIn(f), false, f);
    assert.ok(COMPILED_IN_DIRS.test(f), f);
  }
  for (const f of ["README.md", "crates/engine/README.md", "pill/crates/hub/docs/design.mdx", "docs/guide.mdx", "pill/crates/hub/CHANGELOG.markdown", "pill/crates/node/pill-node.entitlements", "pill/crates/hub/.gitignore"]) assert.equal(neverCompiledIn(f), true, f);
  assert.deepEqual(planVerification(["crates/engine/README.md", "pill/crates/hub/docs/design.mdx"], fs), [], "docs still plan nothing");
  assert.deepEqual(planVerification(["pill/crates/release/keys/README.md"], fs).map((s) => s.name), ["rust: clippy pill-release", "rust: tests pill-release"]);
  // A folder merely named like one (assets-old/, myfixtures/) is not one.
  assert.equal(neverCompiledIn("pill/crates/hub/assets-old/notes.md"), true);
  assert.equal(neverCompiledIn("pill/crates/hub/myfixtures/notes.md"), true);
});

test("#32689 Step 4 M1 hubCallOf: only the options each verb maps, never one with no value, and the last of a repeated option counts (as the hub's CLI)", () => {
  // Unknown options are refused, never dropped (a filter dropped over mcp would widen the read).
  assert.throws(() => hubCallOf(["board", "read", "waves/merges", "--wait", "10m", "--json"]), /--wait is not an option hubCallOf maps/);
  assert.throws(() => hubCallOf(["board", "label", "5", "--set", "a=b", "--view", "full"]), /board label: --view is not an option/);
  assert.throws(() => hubCallOf(["board", "reply", "5", "body", "--fields", "seq"]), /board reply: --fields is not an option/);
  assert.throws(() => hubCallOf(["board", "label", "5", "--notices"]), /--notices is not an option/, "a switch of another verb");
  // A dangling option is refused, as the CLI refuses it.
  assert.throws(() => hubCallOf(["board", "read", "waves/merges", "--limit"]), /--limit needs a value/);
  assert.throws(() => hubCallOf(["board", "label", "5", "--set"]), /--set needs a value/);
  assert.throws(() => hubCallOf(["board", "read", "waves/merges", "stray"]), /unexpected word stray/);
  // Repeated: the last value (single-valued), every value (multi-valued: --label, --set, --by ...).
  assert.deepEqual(hubCallOf(["board", "read", "waves/merges", "--limit", "5", "--limit", "500", "--view", "brief", "--view", "full", "--project", "prj_A", "--project", "prj_B"]).args, { channel: "waves/merges", limit: 500, view: "full", project: "prj_B" });
  assert.deepEqual(hubCallOf(["board", "reply", "7", "x", "--to", "8", "--to", "9"]).args.reply_to, 9);
  assert.deepEqual(hubCallOf(["board", "label", "5", "--set", "a=1", "--set", "b=2", "--if", "lock=free", "--if", "lock=claimed"]).args, { seq: 5, set: { a: "1", b: "2" }, unset: [], if_unset: [], if: { lock: "claimed" } });
  // The read filters the hub's CLI has are mapped, not dropped.
  assert.deepEqual(hubCallOf(["board", "read", "waves/merges", "--by", "me", "--by", "hive-9w6d", "--text", "x", "--mentions", "me", "--re", "#32119", "--notices", "--label", "status=ready"]).args, {
    channel: "waves/merges",
    re: 32119,
    by: ["me", "hive-9w6d"],
    labels: ["status=ready"],
    text: "x",
    mentions: "me",
    notices: true,
  });
  assert.deepEqual(hubCallOf(["board", "reply", "7", "y", "--after", "#40", "--label", "kind=note"]).args, { thread: 7, body: "y", labels: { kind: "note" }, after: 40 });
  // CliBoard's own words still map whole.
  assert.deepEqual(hubCallOf(["board", "read", "waves/merges", "--label", "status=ready", "--fields", "seq,labels", "--limit", "500", "--json"]).args, { channel: "waves/merges", labels: ["status=ready"], fields: ["seq", "labels"], limit: 500 });
});

test("#32689 Step 4 M4 a tool_run fallback that fails (a flat tool surface) still names the tool asked for", async (t) => {
  const srv = await mcpServer(t);
  const env = { PATH: process.env.PATH, PILL_TOOLS_AT: srv.at, PILL_TOOLS_KEY: MCP_KEY };
  const call = (tool) => JSON.parse(run(process.execPath, ["-e", MCP_CALL_HELPER], { input: JSON.stringify({ tool, arguments: { a: 1 }, timeoutMs: 10_000 }), env, replaceEnv: true, timeoutMs: 15_000 }).stdout.trim());
  const err = call("flat_err");
  assert.equal(err.ok, false);
  assert.equal(err.via, "tool_run");
  assert.match(err.error, /^flat_err \(not known by its name; through tool_run\): unknown tool: tool_run$/);
  const refused = call("flat_refused");
  assert.deepEqual([refused.ok, refused.isError, refused.via], [true, true, "tool_run"]);
  assert.match(refused.text, /^flat_refused \(not known by its name; through tool_run\): this thread has no tool named tool_run$/);
  assert.deepEqual(srv.calls().map((c) => c.name), ["flat_err", "tool_run", "flat_refused", "tool_run"], "one fallback each, never more");
  // A direct refusal (no fallback) keeps the hub's own words, unprefixed.
  const board = new CliBoard({ env });
  assert.deepEqual(board.destroySandbox("bx_REFUSED"), { ok: false, error: "not this thread's sandbox" });
  // And over CliBoard, a fallback failure reaches the caller with the tool's name.
  const before = srv.calls().length;
  assert.deepEqual(board.closeItem("itm_1", "x"), { ok: true }, "a fallback that works is unchanged");
  assert.deepEqual(srv.calls().slice(before).map((c) => c.name), ["item_close", "tool_run"]);
});

test("Rust steps run cargo from the workspace's folder, so its .cargo/config.toml applies; never --manifest-path", () => {
  const tree = {
    "Cargo.toml": '[workspace]\nmembers = ["crates/engine"]\n',
    "crates/engine/Cargo.toml": '[package]\nname = "zeron-engine"\n',
    "pill/Cargo.toml": "[workspace]\n",
    "pill/.cargo/config.toml": "",
    "pill/crates/hub/Cargo.toml": '[package]\nname = "pill-hub"\n',
    "pill/crates/node/Cargo.toml": '[workspace]\n\n[package]\nname = "pill-node"\n',
    "pill/desktop/Cargo.toml": '[workspace]\n\n[package]\nname = "pill-desktop"\n',
    "pill/desktop/scripts/placeholders.sh": "",
    "pill/scripts/boat-rust-env.sh": "",
  };
  const env = ". pill/scripts/boat-rust-env.sh && ";
  const prep = "bash pill/desktop/scripts/placeholders.sh && ";
  const plan = (files) => planVerification(files, fakeFs(tree));
  const expected = [
    [["crates/engine/src/lib.rs"], "Cargo.toml", env],
    [["pill/crates/hub/src/lib.rs"], "pill/Cargo.toml", `${env}cd pill && `],
    [["pill/crates/node/src/main.rs"], "pill/crates/node/Cargo.toml", `${env}cd pill/crates/node && `],
    [["pill/desktop/src/main.rs"], "pill/desktop/Cargo.toml", `${env}${prep}cd pill/desktop && `],
  ];
  for (const [files, ws, lead] of expected) {
    const steps = plan(files);
    assert.equal(steps.length, 2, ws);
    for (const s of steps) {
      assert.equal(s.cwd, ".", `${s.name}: the env and prep still run from the root`);
      assert.deepEqual(s.keys, [`rust:${ws}`]);
      assert.ok(s.cmd.startsWith(lead), `${s.name}: ${s.cmd}`);
      assert.doesNotMatch(s.cmd, /--manifest-path/, s.name);
      if (ws === "Cargo.toml") assert.doesNotMatch(s.cmd, /(^|&& )cd /, `${s.name}: the root workspace needs no cd`);
    }
    assert.match(steps[0].cmd, /cargo clippy --locked -p \S+ --all-targets -- -D warnings$/);
    assert.match(steps[1].cmd, /if cargo nextest --version >\/dev\/null 2>&1; then cargo nextest run --locked -p \S+ --no-tests=pass; else cargo test --locked -p \S+; fi$/);
  }
  // The root's toolchain reaches all four (pill-node's three folders down); pill/'s cargo config all but the root's own.
  const checked = (files) => plan(files).map((s) => s.name).sort();
  const checks = expected.map(([, ws]) => `rust: cargo check ${ws}`).sort();
  assert.deepEqual(checked(["rust-toolchain.toml"]), checks);
  assert.deepEqual(checked(["pill/.cargo/config.toml"]), checks.filter((name) => name !== "rust: cargo check Cargo.toml"));
  // Both together: each workspace once.
  const whole = Object.fromEntries(plan(["rust-toolchain.toml", "pill/.cargo/config.toml"]).map((s) => [s.name, s.cmd]));
  assert.deepEqual(whole, Object.fromEntries(expected.map(([, ws, lead]) => [`rust: cargo check ${ws}`, `${lead}cargo check --locked --workspace --all-targets`])));

  // End to end through sh, from a root holding the tree: a stand-in cargo says where it ran and with what,
  // with nextest there and not.
  const root = mkdtempSync(join(tmpdir(), "mt-ws-cwd-"));
  try {
    for (const p of Object.keys(tree)) {
      mkdirSync(join(root, dirname(p)), { recursive: true });
      writeFileSync(join(root, p), p.endsWith(".sh") ? ":\n" : tree[p]);
    }
    const bin = join(root, ".bin");
    mkdirSync(bin);
    const log = join(root, "cargo.log");
    writeFileSync(join(bin, "cargo"), `#!/bin/sh\nif [ "$1 $2" = "nextest --version" ]; then [ -n "$HAS_NEXTEST" ]; exit; fi\nprintf '%s|%s\\n' "$PWD" "$*" >> "${log}"\n`);
    chmodSync(join(bin, "cargo"), 0o755);
    const steps = [...expected.flatMap(([files]) => plan(files)), ...Object.entries(whole).map(([name, cmd]) => ({ name, cmd }))];
    for (const nextest of ["1", ""]) {
      for (const s of steps) {
        assert.equal(spawnSync("sh", ["-n", "-c", s.cmd]).status, 0, `sh -n: ${s.cmd}`);
        rmSync(log, { force: true });
        const r = spawnSync("sh", ["-c", s.cmd], { cwd: root, encoding: "utf8", env: { ...process.env, PATH: `${bin}:${process.env.PATH}`, HAS_NEXTEST: nextest } });
        assert.equal(r.status, 0, `${s.name}: ${r.stderr}`);
        const [line, ...more] = readFileSync(log, "utf8").trim().split("\n");
        assert.deepEqual(more, [], s.name);
        const [cwd, args] = line.split("|");
        const ws = s.cmd.match(/cd (\S+) && (if )?cargo/)?.[1] ?? ".";
        assert.equal(realpathSync(cwd), realpathSync(join(root, ws)), s.name);
        assert.doesNotMatch(args, /manifest-path/);
        if (/rust: tests/.test(s.name)) assert.match(args, nextest ? /^nextest run --locked / : /^test --locked /, s.name);
      }
    }
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("#32818 M2 files beside the crates (pill/harnesses, pill/providers, pill/forges, harness-pins.json, plugins, docs/plugins, sync frames, push vectors) plan the crates that compile them in", () => {
  const fs = fakeFs({
    "Cargo.toml": "[workspace]\n",
    "crates/harness/Cargo.toml": '[package]\nname = "zeron-harness"\n',
    "crates/proto/Cargo.toml": '[package]\nname = "zeron-proto"\n',
    "pill/Cargo.toml": "[workspace]\n",
    "pill/crates/hub/Cargo.toml": '[package]\nname = "pill-hub"\n',
    "pill/crates/node/Cargo.toml": '[package]\nname = "pill-node"\n',
    "pill/crates/record/Cargo.toml": '[package]\nname = "pill-record"\n',
    "pill/crates/proto/Cargo.toml": '[package]\nname = "pill-proto"\n',
    "pill/crates/plugin/Cargo.toml": '[package]\nname = "pill-plugin"\n',
    "pill/scripts/boat-rust-env.sh": "",
  });
  const names = (files, plan = {}) => planVerification(files, fs, plan).map((s) => s.name).filter((n) => n.startsWith("rust"));
  const both = (crates) => [`rust: clippy ${crates}`, `rust: tests ${crates}`];
  // codex.json also reaches the root workspace (zeron-harness's codex_fault_matrix.rs); the rest of the folder does not.
  assert.deepEqual(names(["pill/harnesses/codex.json"]), [...both("zeron-harness"), ...both("pill-hub,pill-node,pill-record")]);
  assert.deepEqual(names(["pill/harnesses/claude-code.json"]), both("pill-hub,pill-node,pill-record"), "only codex.json is exact");
  assert.deepEqual(names(["pill/harnesses/pi/pill.ts"]), both("pill-hub,pill-node,pill-record"), "the whole folder, not only its JSON");
  assert.deepEqual(names(["pill/providers/prices.json"]), both("pill-hub,pill-proto,pill-record"));
  assert.deepEqual(names(["pill/forges/github.json"]), both("pill-hub"));
  assert.deepEqual(names(["pill/mobile/test-vectors/push-e2e-vectors.json"]), both("pill-hub"));
  assert.deepEqual(names(["pill/client/sync/frames/hub-dictation_status.json"]), both("pill-proto"));
  assert.deepEqual(names(["pill/plugins/template-channel/main.mjs"]), both("pill-hub,pill-plugin"));
  assert.deepEqual(names(["pill/plugins/sendblue/pill-plugin.json"]), both("pill-plugin"));
  assert.deepEqual(names(["pill/plugins/integrations/aws/pill-plugin.json"]), both("pill-node"));
  // Markdown compiled in from outside a crate is not a doc to skip (pill-plugin's include_str!("../../../docs/plugins/channel.md")).
  assert.deepEqual(names(["pill/docs/plugins/channel.md"]), both("pill-plugin"));
  // harness-pins.json reaches a second workspace (the root one's zeron-harness): one clippy and one test step each.
  const pins = planVerification(["pill/packaging/harness-pins.json"], fs);
  assert.deepEqual(pins.map((s) => s.name), [...both("zeron-harness"), ...both("pill-hub,pill-node")]);
  assert.match(pins[0].cmd, /^\. pill\/scripts\/boat-rust-env\.sh && cargo clippy --locked -p zeron-harness --all-targets/, "the root workspace: no cd");
  assert.match(pins[2].cmd, /&& cd pill && cargo clippy --locked -p pill-hub -p pill-node --all-targets/);
  // A deleted one still plans them (its consumers no longer build against it).
  assert.deepEqual(names(["pill/forges/forgejo.json"]), both("pill-hub"), "not in the tree: still planned");
  // Another crate's file: its own crate and those that include it, across workspaces too.
  assert.deepEqual(names(["pill/crates/hub/src/tools.rs"]), both("pill-hub,pill-node"));
  assert.deepEqual(names(["crates/proto/src/agent.rs"]), [...both("pill-hub"), ...both("zeron-proto")]);
  // A consumer whose crate is not in this tree is skipped, never guessed (pill-release is not in it here).
  assert.deepEqual(names(["pill/changelog/redpill.json"]), []);
  // Built-in integrations as a whole stay the offline audit's (lane C-leaf): no Rust for a manifest-only change.
  assert.deepEqual(names(["pill/plugins/integrations/int-x/pill-plugin.json"]), []);
  // Nor anything else beside the crates.
  assert.deepEqual(names(["pill/docs/guide.md", "pill/packaging/other.json", "pill/harnesses-old/x.json"]), []);
  // C-leaf: an outside file is never a test target, so its crates run their whole suites.
  assert.deepEqual(names(["pill/harnesses/codex.json", "pill/crates/hub/tests/integrations_suggest.rs"], { lane: "C-leaf" }), [...both("zeron-harness"), ...both("pill-hub,pill-node,pill-record")]);
});

test("#74653 each pill-link vectors file on its own plans the crypto crate's clippy and tests", () => {
  const fs = fakeFs({
    "pill/Cargo.toml": "[workspace]\n",
    "pill/vendor/pill-link/crates/crypto/Cargo.toml": '[package]\nname = "pill-link-crypto"\n',
    "pill/scripts/boat-rust-env.sh": "",
  });
  for (const file of ["vectors.json", "vectors-v2.json", "vectors-v3.json"]) {
    const plan = planVerification([`pill/vendor/pill-link/web/test/${file}`], fs);
    assert.deepEqual(plan.map((s) => s.name), ["rust: clippy pill-link-crypto", "rust: tests pill-link-crypto"], file);
  }
});

test("each pill-link vectors file plans the client tests that read it, on every lane, and no others", () => {
  const web = "vendor/pill-link/web/test";
  const [sync, app] = ["pill/client/sync", "pill/client/app"];
  const fs = fakeFs({
    [`${sync}/package.json`]: JSON.stringify({ scripts: { build: "tsc -p ." } }),
    [`${sync}/test/v1.test.ts`]: `readFileSync(resolve(PILL, "${web}/vectors.json"))`,
    [`${sync}/test/v2.test.ts`]: `readFileSync(resolve(PILL, "${web}/vectors-v2.json"))`,
    [`${sync}/test/v3.test.ts`]: `readFileSync(resolve(PILL, "${web}/vectors-v3.json")); readFileSync(resolve(PILL, "${web}/vectors-v2.json"))`,
    [`${sync}/test/none.test.ts`]: 'import "../src/feed.js";',
    [`${sync}/test/helper.ts`]: `"${web}/vectors-v2.json"`,
    [`${app}/package.json`]: JSON.stringify({ scripts: { build: "vite build" } }),
    [`${app}/tsconfig.json`]: JSON.stringify({ compilerOptions: { paths: { "@pill/sync": ["../sync/src/index.ts"] } } }),
    [`${app}/test/join.test.mjs`]: `new URL("../../../${web}/vectors.json", import.meta.url)`,
    [`${app}/test/widget.test.mjs`]: '"../../../mobile/test-vectors/widget-vectors.json"',
  });
  const step = (pkg, n) => `${pkg}: tests that read pill-link's vectors (${n})`;
  const ran = (plan, pkg) => (plan.find((s) => s.name.startsWith(`${pkg}: tests that read`))?.cmd.match(/\S+\.test\.m?js/g)) ?? [];
  for (const [file, inSync, inApp] of [
    ["vectors.json", ["dist/test/v1.test.js"], ["test/join.test.mjs"]],
    ["vectors-v2.json", ["dist/test/v2.test.js", "dist/test/v3.test.js"], []],
    ["vectors-v3.json", ["dist/test/v3.test.js"], []],
  ]) {
    for (const lane of ["A", "B", "C", "C-leaf"]) {
      const plan = planVerification([`pill/${web}/${file}`], fs, { lane });
      // Built first: the sync tests run from dist/. The app's need no build of it.
      const want = [...(inApp.length ? [step(app, inApp.length)] : []), `${sync}: build`, step(sync, inSync.length)];
      assert.deepEqual(plan.map((s) => s.name), want, `${file} ${lane}`);
      assert.deepEqual(ran(plan, sync), inSync, file);
      assert.deepEqual(ran(plan, app), inApp, file);
      for (const s of plan) assert.deepEqual([s.cwd, s.pkg, s.keys], s.name.startsWith(app) ? [app, app, [`js:${app}`]] : [sync, sync, [`js:${sync}`]], s.name);
      if (inApp.length) assert.deepEqual(plan[0].prepPkgs, [sync, app], "its sibling's node_modules too");
    }
  }
  // Beside a change to the package itself: one build, before the tests.
  assert.deepEqual(planVerification([`pill/${web}/vectors-v3.json`, `${sync}/src/relay.ts`], fs).map((s) => s.name), [`${sync}: build`, step(sync, 1)]);
  assert.deepEqual(planVerification([`pill/${web}/other.json`, "pill/vendor/pill-link/docs/protocol.md"], fs), []);
});

test("the client tests that read pill-link's vectors, in this tree: each version's, with those that start a real hub left out by name", () => {
  const fs = checkoutFs();
  const cmds = (file) => planVerification([`pill/vendor/pill-link/web/test/${file}`], fs, { lane: "A" }).filter((s) => s.name.includes("tests that read pill-link's vectors")).map((s) => s.cmd).join("\n");
  assert.match(cmds("vectors-v3.json"), /dist\/test\/relay-early\.test\.js/);
  assert.match(cmds("vectors-v2.json"), /dist\/test\/pill-link-v2-vectors\.test\.js/);
  assert.match(cmds("vectors-v2.json"), /dist\/test\/relay-early\.test\.js/, "it reads version 2's reply too");
  const v1 = cmds("vectors.json");
  assert.match(v1, /dist\/test\/relay\.test\.js/);
  assert.match(v1, / test\/hub-config\.test\.mjs/);
  // No Rust is built for them: a planned sync test that starts the real hub must say so in its name, or it fails for want of one.
  for (const [, name] of v1.matchAll(/dist\/test\/(\S+)\.test\.js/g)) {
    const text = fs.readText(`pill/client/sync/test/${name}.test.ts`);
    for (const body of text.split(/^(?=test\()/m).slice(1)) {
      if (/\bRealHub\.start\(/.test(body)) assert.ok(body.split("\n", 1)[0].includes(CLIENT_VECTORS.skip), `${name}.test.ts: ${body.split("\n", 1)[0]}`);
    }
  }
});

test("#32818 M2 compiledInBy: exact files and whole folders, sorted, de-duplicated", () => {
  assert.deepEqual(compiledInBy("pill/packaging/harness-pins.json"), ["crates/harness", "pill/crates/hub", "pill/crates/node"]);
  assert.deepEqual(compiledInBy("pill/packaging/harness-pins.json.bak"), [], "an exact path is exact");
  assert.deepEqual(compiledInBy("pill/plugins/template-channel/icon.svg"), ["pill/crates/hub", "pill/crates/plugin"]);
  assert.deepEqual(compiledInBy("pill/client/app/test/fixtures/in-app-blank.json"), ["pill/crates/hub"]);
  assert.deepEqual(compiledInBy("pill/harnesses"), [], "a folder entry names what is in it");
  assert.deepEqual(compiledInBy("pill/crates/hub/src/board.rs"), []);
  for (const [path, crates] of COMPILED_IN_ELSEWHERE) {
    assert.ok(!path.startsWith("/") && !path.includes(".."), path);
    assert.ok(crates.length > 0 && crates.every((c) => !c.endsWith("/")), path);
  }
});

// The drift guard's title, built from COMPILED_IN_GUARD.pattern so the step planVerification plans runs it (and,
// by the self-check below, only it).
const GUARD_TITLE = `#32818 M2 ${COMPILED_IN_GUARD.pattern}: every include_str!/include_bytes!/include! and #[path] in the tree that reaches outside its crate is in COMPILED_IN_ELSEWHERE, nested ones too, every one inside it plans that crate, and every CARGO_MANIFEST_DIR read outside it is in RUNTIME_READS`;

const normPath = (p) => p.split("/").reduce((out, part) => (part === ".." ? out.slice(0, -1) : part === "." || part === "" ? out : [...out, part]), []).join("/");
// A crate folder's COMPILED_IN_ELSEWHERE covers `target`: the file, or the folder an entry names.
const compiledInto = (target, dir) => compiledInBy(target).includes(dir) || compiledInBy(`${target}/`).includes(dir);
// A RUNTIME_READS path covers `target`: the file, a file in the folder it names, or that folder itself.
const readCovers = (path, target) => (path.endsWith("/") ? `${target}/`.startsWith(path) : target === path);
// Whether a runtime read of `target` stays in the crate at `own`: a path in its folder, not in a crate nested there,
// nor that crate's folder, nor one that holds such a crate (`crates`: every crate folder), which is read with it. The
// crate's own folder stays in, nested crates or not: joined with a computed path, it names no folder read whole.
const readStaysIn = (target, own, { crates, crateDirOf }) =>
  target === own || (target.startsWith(`${own}/`) && crateDirOf(`${target}/.`) === own && !crates.some((dir) => dir.startsWith(`${target}/`)));

test(GUARD_TITLE, () => {
  const root = resolve(dirname(fileURLToPath(import.meta.url)), "../../..");
  if (!existsSync(join(root, "pill/crates/hub/Cargo.toml"))) return; // not run from a pill checkout
  const isCrate = (dir) => existsSync(join(root, dir, "Cargo.toml")) && /^\[package\]/m.test(readFileSync(join(root, dir, "Cargo.toml"), "utf8"));
  const crateDirOf = (file) => {
    for (let dir = dirname(file); dir && dir !== "."; dir = dirname(dir)) if (isCrate(dir)) return dir;
    return null;
  };
  const readText = (file) => (existsSync(join(root, file)) && !lstatSync(join(root, file)).isDirectory() ? readFileSync(join(root, file), "utf8") : null);
  const sources = [];
  const crates = [];
  const walk = (dir) => {
    for (const name of readdirSync(join(root, dir))) {
      if (name.startsWith(".") || name === "target" || name === "node_modules") continue;
      const rel = `${dir}/${name}`;
      if (lstatSync(join(root, rel)).isDirectory()) walk(rel);
      else if (name.endsWith(".rs")) sources.push(rel);
      else if (name === "Cargo.toml" && isCrate(dir)) crates.push(dir);
    }
  };
  for (const top of ["crates", "pill"]) if (existsSync(join(root, top))) walk(top);

  // Compiled in: include macros and #[path]s, through #[path]/include! targets for the crate including them.
  const missing = new Set();
  const own = new Map();
  const refs = compiledInScan(sources, { readText, crateDirOf, inCrate: (target, crate) => own.set(target, crate) });
  for (const { src, crate, target, via } of refs) {
    if (!crate || !compiledInto(target, crate)) missing.add(`${src} -> ${target} (${crate || "no crate"}${via.length > 1 ? `, included by ${via.slice(0, -1).join(" <- ")}` : ""})`);
  }
  assert.ok(refs.length > 40, `the scan found ${refs.length} includes outside their crate: is it reading the tree?`);
  assert.deepEqual([...missing], [], "add these to COMPILED_IN_ELSEWHERE in pill-merge-train.mjs");
  // No stale entry: each key is still in the tree, and each names a crate folder that is one.
  for (const [path, crates] of COMPILED_IN_ELSEWHERE) {
    assert.ok(existsSync(join(root, path)), `${path} is in the tree`);
    for (const dir of crates) assert.ok(isCrate(dir), `${dir} is a crate`);
  }
  // And a file its own crate compiles in plans that crate, by the planner's own rules: which files plan a crate
  // (plansOwnCrate), and which crate (crateOf). A ref in a comment or a test's Rust text may name no file.
  assert.ok(own.size > 100, `the scan found ${own.size} includes inside their crate: is it reading the tree?`);
  const tree = treeFs(root);
  const compiled = [...own].filter(([f]) => existsSync(join(root, f)));
  assert.deepEqual(compiled.filter(([f]) => !plansOwnCrate(f)).map(([f]) => f), [], "add these to COMPILED_IN_FILES in pill-merge-train.mjs");
  const elsewhere = compiled.filter(([f, crate]) => crateOf(f, tree)?.name !== crateOf(`${crate}/Cargo.toml`, tree).name);
  assert.deepEqual(elsewhere, [], "crateOf finds another crate for these than the one compiling them in");
  for (const f of COMPILED_IN_FILES) assert.ok(own.has(f), `${f} is still compiled in`);

  // Read at run time: CARGO_MANIFEST_DIR joins outside the crate are planned (COMPILED_IN_ELSEWHERE: the whole
  // crate; RUNTIME_READS: the reading target) or left to CI by name (RUNTIME_READS_LEFT_TO_CI).
  const reads = [];
  for (const src of sources) {
    const text = readText(src);
    // What its crate's tests share (`mod common;`), whose path helpers its own tests call.
    const usesCommon = src.includes("/tests/") && text.includes("common::");
    if (!usesCommon && !text.includes("CARGO_MANIFEST_DIR") && !text.includes("test_files")) continue;
    const own = crateDirOf(src);
    if (!own) continue;
    const common = usesCommon && src.startsWith(`${own}/tests/`) ? (readText(`${own}/tests/common/mod.rs`) ?? readText(`${own}/tests/common.rs`)) : null;
    for (const { path } of runtimeReads(text, common)) {
      const target = normPath(`${own}/${path}`);
      if (readStaysIn(target, own, { crates, crateDirOf })) continue;
      reads.push({ src, own, target });
    }
  }
  assert.ok(crates.length > 40, `the scan found ${crates.length} crates: is it reading the tree?`);
  assert.ok(reads.length > 100, `the scan found ${reads.length} runtime reads outside their crate: is it reading the tree?`);
  const leftToCi = (src, target) => RUNTIME_READS_LEFT_TO_CI.some(([path, readers]) => path === target && (readers === "*" || readers.includes(src)));
  const unmapped = reads
    .filter(({ src, own, target }) => !compiledInto(target, own) && !RUNTIME_READS.some(([path, srcs]) => srcs.includes(src) && readCovers(path, target)) && !leftToCi(src, target))
    .map(({ src, target }) => `${src} -> ${target}`);
  assert.deepEqual([...new Set(unmapped)], [], "add these to RUNTIME_READS (or, read whole, RUNTIME_READS_LEFT_TO_CI) in pill-merge-train.mjs");
  // No stale entry: each reader still reads what it is listed for, and has a target to run in or plans its crate.
  for (const [path, srcs] of RUNTIME_READS) {
    for (const src of srcs) assert.ok(reads.some((r) => r.src === src && readCovers(path, r.target)), `${src} still reads ${path}`);
  }
  for (const [path, readers] of RUNTIME_READS_LEFT_TO_CI) {
    if (readers === "*") assert.ok(reads.some((r) => r.target === path), `something still reads ${path || "the repository"} whole`);
    else for (const src of readers) assert.ok(reads.some((r) => r.src === src && r.target === path), `${src} still reads ${path || "the repository"}`);
  }
  // And each reader runs where it is planned: a target its Cargo.toml has, its module declared (#33453 R1-M-b).
  const problems = [...new Set(RUNTIME_READS.flatMap(([, srcs]) => srcs))].map((src) => readerTargetProblem(src, tree)).filter(Boolean);
  assert.deepEqual(problems, [], "fix runtimeReadTarget, or the reader's entry in RUNTIME_READS");
});

test("#74862 a change to the vendored keepass, which its workspace excludes, plans pill-vault-sync's clippy and tests, not its own", () => {
  const vaultSync = ["rust: clippy pill-vault-sync", "rust: tests pill-vault-sync"];
  const fs = fakeFs({
    "pill/Cargo.toml": '[workspace]\nmembers = ["crates/vault-sync"]\nexclude = ["vendor/keepass"]\n',
    "pill/crates/vault-sync/Cargo.toml": '[package]\nname = "pill-vault-sync"\n',
    "pill/vendor/keepass/Cargo.toml": '[package]\nname = "keepass"\n',
    "pill/vendor/keepass-other/Cargo.toml": '[package]\nname = "keepass-other"\n',
  });
  const rust = (files, lane, tree = fs) => planVerification(files, tree, { lane }).filter((s) => /^rust: (clippy|tests) /.test(s.name));
  const names = (...args) => rust(...args).map((s) => s.name);
  for (const lane of [undefined, "A", "B", "C", "C-leaf"]) {
    for (const file of ["src/format/xml_db/entry.rs", "src/lib.rs", "Cargo.toml", "README.md"]) {
      const steps = rust([`pill/vendor/keepass/${file}`], lane);
      assert.deepEqual(steps.map((s) => s.name), vaultSync, `${file}, lane ${lane}`);
      // From pill/, where pill-vault-sync is a member, and its whole suite, lane C-leaf's too.
      assert.match(steps[0].cmd, /^cd pill && cargo clippy --locked -p pill-vault-sync --all-targets /);
      assert.match(steps[1].cmd, /^cd pill && .*cargo nextest run --locked -p pill-vault-sync --no-tests=pass; else cargo test --locked -p pill-vault-sync; fi$/);
      for (const { cmd } of steps) assert.doesNotMatch(cmd, /keepass/);
    }
    assert.deepEqual(names(["pill/vendor/keepass/PILL.md"], lane), [], "its notes are compiled into nothing");
    assert.deepEqual(names(["pill/vendor/keepass/src/lib.rs", "pill/crates/vault-sync/src/lib.rs"], lane), vaultSync, "both changed: once");
    assert.deepEqual(names(["pill/vendor/keepass-other/src/lib.rs"], lane), ["rust: clippy keepass-other", "rust: tests keepass-other"], "a folder's name, whole");
  }

  // The tree's own: the same, and pill-node, which links it through pill-vault-sync, is still checked off lane A.
  const tree = checkoutFs();
  if (!tree.exists("pill/vendor/keepass/Cargo.toml")) return; // not run from a pill checkout, or upstream has the fix
  for (const lane of ["A", "C"]) {
    const plan = planVerification(["pill/vendor/keepass/src/lib.rs"], tree, { lane }).map((s) => s.name);
    assert.deepEqual(plan.filter((n) => /^rust: (clippy|tests) /.test(n)), vaultSync, `lane ${lane}`);
    assert.equal(plan.includes(`rust: cargo check ${NODE_WORKSPACE}`), lane !== "A", `lane ${lane}`);
  }
});

test("#74862 drift guard: EXCLUDED_CRATES is each crate a workspace excludes that is none of its own, by the member that builds it by path", () => {
  const fs = checkoutFs();
  if (!fs.exists("pill/crates/hub/Cargo.toml")) return; // not run from a pill checkout
  const excludes = (manifest) => {
    const list = /^exclude\s*=\s*\[([^\]]*)\]/m.exec(fs.readText(manifest).replace(/#.*$/gm, ""))?.[1] || "";
    return [...list.matchAll(/"([^"]+)"/g)].map((m) => normPath(`${dirname(manifest)}/${m[1]}`));
  };
  const excluded = workspacesUnder(".", fs).flatMap(excludes);
  assert.ok(excluded.length > 0, "no workspace excludes any: is it reading the tree?");
  const text = (dir) => fs.readText(`${dir}/Cargo.toml`) || "";
  const bare = excluded.filter((dir) => packageName(text(dir)) && !/^\[workspace\]/m.test(text(dir)));
  assert.deepEqual(EXCLUDED_CRATES.map(([dir]) => dir).sort(), bare.sort(), "EXCLUDED_CRATES in pill-merge-train.mjs");
  for (const [dir, testedBy] of EXCLUDED_CRATES) {
    const paths = [...text(testedBy).matchAll(/\bpath\s*=\s*"([^"]+)"/g)].map((m) => normPath(`${testedBy}/${m[1]}`));
    assert.ok(paths.includes(dir), `${testedBy} builds ${dir} by path`);
    const { workspace } = crateOf(`${testedBy}/Cargo.toml`, fs);
    assert.ok(workspaceMembers(workspace, fs).includes(packageName(text(testedBy))), `${testedBy} is a member of ${workspace}`);
    assert.ok(!excluded.includes(testedBy), `${testedBy} is not excluded itself`);
  }
});

test("#33453 M1 COMPILED_IN_GUARD.pattern names exactly one test of this file, the drift guard", () => {
  const source = readFileSync(fileURLToPath(import.meta.url), "utf8");
  // Every test of this file is a top-level test("...") or test(GUARD_TITLE, ...): none is nested or computed else.
  const literal = [...source.matchAll(/^test\(\s*("(?:[^"\\\n]|\\.)*")\s*,/gm)].map((m) => JSON.parse(m[1]));
  const calls = [...source.matchAll(/^test\(/gm)].length;
  assert.ok(literal.length > 100, `${literal.length} titles read: is it reading this file?`);
  assert.equal(calls, literal.length + 1, "each test(...) has a literal title but the guard's");
  assert.equal([...source.matchAll(/^test\(GUARD_TITLE, /gm)].length, 1);
  const pattern = new RegExp(COMPILED_IN_GUARD.pattern);
  // `node --test --test-name-pattern` runs what the pattern matches, and passes when that is nothing (Node 24):
  // so it must match the guard's title, and no other.
  assert.ok(pattern.test(GUARD_TITLE), GUARD_TITLE);
  assert.deepEqual(literal.filter((t) => pattern.test(t)), []);
  assert.doesNotMatch(source, /\bt\.test\(/, "no subtest a pattern could match");
});

// What a Rust source compiles in by path: include_str!/include_bytes!/include! of a literal (raw or not), or of
// concat!(env!("CARGO_MANIFEST_DIR"), ...literals) (`from: "manifest"`), and `#[path = "..."]` modules (`from: "file"`,
// as an include: relative to the source's folder). Another macro inside (env!("OUT_DIR"), a variable) is not a path.
// `source`: Rust compiled as if written in the including crate (include!, #[path]), whose own refs are that crate's.
function compiledInRefs(text) {
  // A string literal: "plain" (group +0), r"raw" (+1) or r#"raw"# (+2).
  const lit = String.raw`(?:"([^"\\]*)"|r"([^"]*)"|r#+"([\s\S]*?)"#+)`;
  const value = (m, at) => m[at] ?? m[at + 1] ?? m[at + 2];
  const refs = [];
  const include = new RegExp(String.raw`include(_str|_bytes)?!\s*\(\s*(?:${lit}|concat!\s*\(\s*env!\s*\(\s*"CARGO_MANIFEST_DIR"\s*\)((?:\s*,\s*${lit})+)\s*,?\s*\))`, "g");
  for (const m of text.matchAll(include)) {
    const source = m[1] === undefined;
    if (m[5] === undefined) refs.push({ from: "file", path: value(m, 2), source });
    else refs.push({ from: "manifest", path: [...m[5].matchAll(new RegExp(lit, "g"))].map((p) => value(p, 1)).join(""), source });
  }
  for (const m of text.matchAll(new RegExp(String.raw`#\[\s*path\s*=\s*${lit}\s*\]`, "g"))) refs.push({ from: "file", path: value(m, 1), source: true, module: true });
  return refs;
}

// Every compiled-in ref of `sources` that reaches outside the crate compiling it: `{ src, crate, target, via }`.
// A source's refs are its own crate's; through a `#[path]` module or include! target outside that crate, the
// target's refs are the including crate's too (CARGO_MANIFEST_DIR is the including crate's; a file-relative
// path stays relative to the target), and so on down. `via`: the chain of files, the source first. A file
// already in the chain is not entered again (a cycle), nor is one inside the crate (its own walk scans it):
// `inCrate`, when given, hears of each of those, and of the crate. A file is inside the nearest crate above it, as
// crateOf has it: one in a crate nested in this one's folder (pill/crates/node/vm/krun) is outside this one.
// A `#[path]` module's own `mod x;` children (no #[path] of their own) are compiled in with it, and theirs in turn:
// rustc treats every #[path] file as a mod.rs, so its children are its siblings (`x.rs`, `x/mod.rs`); a child
// `x.rs`'s are in `x/`. (An include! target's `mod`s, and a `mod` inside an inline `mod a { }`, are not followed.)
function compiledInScan(sources, { readText, crateDirOf, inCrate = () => {} }) {
  const out = [];
  // `modRs`: a module file whose children are its siblings (true), or in the folder named as it (false); null: no module.
  const visit = (file, crate, via, modRs = null) => {
    const text = readText(file);
    if (text == null) return;
    for (const ref of compiledInRefs(text)) {
      const target = normPath(`${ref.from === "manifest" ? crate : dirname(file)}/${ref.path}`);
      if (crate && crateDirOf(target) === crate) {
        inCrate(target, crate); // its own crate's file: crateOf finds it
        continue;
      }
      out.push({ src: file, crate, target, via });
      if (ref.source && target.endsWith(".rs") && !via.includes(target)) visit(target, crate, [...via, target], ref.module ? true : null);
    }
    if (modRs === null) return;
    const dir = modRs || /(^|\/)mod\.rs$/.test(file) ? dirname(file) : file.replace(/\.rs$/, "");
    for (const name of moduleChildren(text)) {
      const child = [`${dir}/${name}.rs`, `${dir}/${name}/mod.rs`].find((f) => readText(f) != null);
      if (!child || (crate && crateDirOf(child) === crate)) continue;
      out.push({ src: file, crate, target: child, via });
      if (!via.includes(child)) visit(child, crate, [...via, child], false);
    }
  };
  for (const src of sources) visit(src, crateDirOf(src), [src]);
  return out;
}

// The modules a Rust file declares by file at its top level: `mod x;` (`pub`, `pub(crate)`, attributes, `r#x` too),
// never one with its own `#[path]`, an inline `mod x { }`, or one inside a block or a comment.
function moduleChildren(text) {
  const code = blankRust(text);
  const names = [];
  let depth = 0;
  let last = 0;
  for (const m of code.matchAll(/((?:#!?\[[^\]]*\]\s*)*)(?:pub(?:\s*\([^)]*\))?\s+)?\bmod\s+(?:r#)?(\w+)\s*;/g)) {
    for (; last < m.index; last++) depth += code[last] === "{" ? 1 : code[last] === "}" ? -1 : 0;
    if (depth === 0 && !/\bpath\s*=/.test(m[1])) names.push(m[2]);
  }
  return names;
}

// Why a RUNTIME_READS reader's tests do not run where the train plans them (null: they do). runtimeReadTarget names
// a cargo target for it, by its Cargo.toml's [[test]]/[[bin]] tables or cargo's own discovery; and a lib or bin
// module is declared by file down from that target's root (`mod usage;` in lib.rs, `mod tests;` in usage/mod.rs),
// so the filter naming it (`--lib usage::tests::`) runs its tests rather than none. Likewise a file of a grouped test
// binary's (tests/<group>/<file>.rs) is declared down from that group's main.rs, or `--test <group>` builds none of it.
function readerTargetProblem(src, fs) {
  const target = runtimeReadTarget(src, fs);
  if (!target) {
    return `${src}: no cargo target of its own runs it (build.rs, tests/common/, autotests/autobins = false, required-features): list what it reads in COMPILED_IN_ELSEWHERE (its crate planned whole) instead of RUNTIME_READS`;
  }
  const rel = src.slice(target.dir.length + 1);
  // `top`: the folder the root's modules are in; `root`: the target's entry file, which declares the first of them.
  let top = "src";
  let root = target.lib !== undefined ? "src/lib.rs" : "src/main.rs";
  const group = /^tests\/[^/]+(?=\/)/.exec(rel)?.[0];
  if (group && fs.exists(`${target.dir}/${group}/main.rs`)) [top, root] = [group, `${group}/main.rs`];
  else if (!rel.startsWith("src/") || rel === "src/lib.rs" || rel === "src/main.rs" || rel.startsWith("src/bin/")) return null;
  if (rel === root) return null;
  const segments = rel.slice(top.length + 1).replace(/\.rs$/, "").replace(/\/mod$/, "").split("/");
  let parent = root;
  for (let i = 0; i < segments.length; i++) {
    const text = fs.readText(`${target.dir}/${parent}`);
    if (text == null || !moduleChildren(text).includes(segments[i])) {
      return `${src}: \`mod ${segments[i]};\` is not declared in ${target.dir}/${parent} (a #[path] module, or none): its filter runs no test of it`;
    }
    const base = `${top}/${segments.slice(0, i + 1).join("/")}`;
    parent = fs.exists(`${target.dir}/${base}.rs`) ? `${base}.rs` : `${base}/mod.rs`;
  }
  return null;
}

// What a Rust source reads at run time from its crate's folder: a `Path::new(env!("CARGO_MANIFEST_DIR"))` or
// `PathBuf::from(...)` and the literal `.join(...)`s after it (a format!'s up to its first `{`, and nothing after
// that), a `concat!(env!("CARGO_MANIFEST_DIR"), ...)` outside an include macro, and a use of a helper in the same
// file that returns one (`fn root() -> PathBuf { Path::new(env!(...)).join("../..") }` as `root().join("x")`,
// `const DIR: &str = concat!(env!(...), "/../..")` as `format!("{DIR}/x")`; one that names a file, `"/../x.json"`,
// where it is defined), and a use of a local bound to one
// (`let root = <one of those>;` as `root.join("x")`, in the block the `let` is in, after it, until a later `let` of
// the same name: bound to a computed path (`dir.join(folder)`), its uses are no path). `path`: relative to the crate folder.
// `common`: the text of the crate's tests/common/mod.rs, if `text` is a test's: a `fn` helper there is followed too,
// as `common::root()` or by the name a `use common::...;` gives it (commonCalls).
// `crate::test_files::source("x")` is read as the join it is, `Path::new(env!("CARGO_MANIFEST_DIR")).join("x")`, in
// each of those places (pill-node's tests use it: a test cross-built for Windows finds its sources where it runs).
function runtimeReads(text, common = null) {
  text = sourceAsJoin(text);
  common = common && sourceAsJoin(common);
  const lit = String.raw`"([^"\\]*)"`;
  const base = String.raw`(?:std::path::)?(?:Path::new|PathBuf::from)\s*\(\s*env!\s*\(\s*"CARGO_MANIFEST_DIR"\s*\)\s*\)`;
  const join1 = String.raw`\s*\.join\s*\(\s*&?(?:${lit}|format!\s*\(\s*${lit}[^)]*\))\s*,?\s*\)`;
  const joins = String.raw`((?:${join1})*)`;
  const joined = (chain) => {
    const parts = [];
    for (const m of (chain || "").matchAll(new RegExp(join1, "g"))) {
      const part = m[1] ?? m[2];
      parts.push(part.split("{")[0]);
      if (part.includes("{")) break; // formatted: what follows is no literal path
    }
    return parts.join("/");
  };
  // Whether a join chain stops short of the whole path: a formatted part, or a computed `.join(...)` after it.
  const partial = (chain, after) => /\{/.test(chain || "") || /^\s*\.join\s*\(/.test(after);
  const reads = [];
  const helpers = [];
  const defs = [];
  const pathFns = (source) => source.matchAll(new RegExp(String.raw`fn\s+(\w+)\s*\(\s*\)\s*->\s*(?:std::path::)?PathBuf\s*\{\s*${base}${joins}\s*(?:\.canonicalize\(\)\.unwrap\(\)\s*)?\}`, "g"));
  for (const m of pathFns(text)) {
    helpers.push({ name: m[1], fn: true, path: joined(m[2]) });
    defs.push([m.index, m.index + m[0].length]);
  }
  for (const m of common ? pathFns(common) : []) {
    for (const name of commonCalls(text, m[1])) helpers.push({ name, fn: true, path: joined(m[2]) });
  }
  for (const m of text.matchAll(new RegExp(String.raw`const\s+(\w+)\s*:\s*&str\s*=\s*concat!\s*\(\s*env!\s*\(\s*"CARGO_MANIFEST_DIR"\s*\)\s*,\s*${lit}\s*\)\s*;`, "g"))) {
    helpers.push({ name: m[1], fn: false, path: m[2] });
    defs.push([m.index, m.index + m[0].length]);
    // One that names a file is read however it is passed (`check_committed(PATH_V2, build)`), not only through format!.
    if (/\/[^/]+\.\w+$/.test(m[2])) reads.push({ at: m.index, path: m[2] });
  }
  const inDef = (at) => defs.some(([from, to]) => at >= from && at < to);
  for (const m of text.matchAll(new RegExp(base + joins, "g"))) if (!inDef(m.index)) reads.push({ at: m.index, path: joined(m[1]) });
  for (const m of text.matchAll(new RegExp(String.raw`concat!\s*\(\s*env!\s*\(\s*"CARGO_MANIFEST_DIR"\s*\)((?:\s*,\s*${lit})+)\s*,?\s*\)`, "g"))) {
    if (inDef(m.index) || /include(?:_str|_bytes)?!\s*\(\s*$/.test(text.slice(Math.max(0, m.index - 40), m.index))) continue;
    reads.push({ at: m.index, path: [...m[1].matchAll(new RegExp(lit, "g"))].map((p) => p[1]).join("") });
  }
  for (const h of helpers) {
    const use = h.fn ? String.raw`(?<![\w.:])(?:self::)?${h.name}\s*\(\s*\)${joins}` : String.raw`format!\s*\(\s*"\{${h.name}\}([^"{]*)`;
    for (const m of text.matchAll(new RegExp(use, "g"))) {
      if (inDef(m.index) || /fn\s+$/.test(text.slice(Math.max(0, m.index - 8), m.index))) continue;
      reads.push({ at: m.index, path: h.fn ? `${h.path}/${joined(m[1])}` : `${h.path}${m[1]}` });
    }
  }
  // Locals: each `let`, in order, with the end of the block it is in; one bound to a crate-folder path keeps it.
  // Its value: a CARGO_MANIFEST_DIR base, a helper's use, or a local bound before it, each with literal joins.
  const roots = [
    // `chain`: the group holding the joins.
    { re: new RegExp(String.raw`^${base}${joins}`), chain: 1, root: () => "" },
    ...helpers.filter((h) => h.fn).map((h) => ({ re: new RegExp(String.raw`^(?:self::)?${h.name}\s*\(\s*\)${joins}`), chain: 1, root: () => h.path })),
    { re: new RegExp(String.raw`^(\w+)${joins}`), chain: 2, root: (r, at) => boundAt(r[1], at) },
  ];
  // Every other binding first (patterns, `for`, closures, match arms, `if let`): each shadows, bound to no path.
  const lets = patternBinders(text);
  for (const m of text.matchAll(/\blet\s+(?:mut\s+)?(\w+)\s*(?::[^=;]+?)?=(?![=>])\s*&?/g)) {
    if (conditionLet(text, m.index)) continue; // `if let x = ...`: patternBinders' (its body's)
    const at = m.index + m[0].length;
    const rest = text.slice(at);
    let path = null;
    for (const { re, chain: group, root } of roots) {
      const r = re.exec(rest);
      if (!r) continue;
      const from = root(r, at);
      const chain = r[group] || "";
      const after = rest.slice(r[0].length);
      // Bound only to a whole literal path: no computed join after it, and no method call on a bare local.
      if (from !== null && !partial(chain, after) && !(chain === "" && /^\s*\./.test(after))) path = chain ? `${from}/${joined(chain)}` : from;
      break;
    }
    // Bound once its initializer ends (`ready`, its `;`): `let root = root.join("x")` reads the outer `root`.
    lets.push({ name: m[1], at: m.index, ready: scanTo(text, at, ";"), end: blockEnd(text, at), path });
  }
  // What `name` holds at `at`: the path of the innermost binding of it in scope there (the latest whose
  // initializer has ended before `at` and whose block holds it), or null.
  function boundAt(name, at) {
    let found = null;
    for (const l of lets) if (l.name === name && l.ready < at && at < l.end && (!found || l.at > found.at)) found = l;
    return found ? found.path : null;
  }
  for (const name of new Set(lets.filter((l) => l.path !== null).map((l) => l.name))) {
    for (const m of text.matchAll(new RegExp(String.raw`(?<![\w.:])${name}((?:${join1})+)`, "g"))) {
      const from = boundAt(name, m.index);
      if (from !== null) reads.push({ at: m.index, path: `${from}/${joined(m[1])}` });
    }
  }
  return reads.sort((a, b) => a.at - b.at).map(({ path }) => ({ path: normRel(path) }));
}
// `text` with each call of its crate's `test_files::source` (however it names it) as the join it makes.
function sourceAsJoin(text) {
  if (!text.includes("test_files")) return text;
  const call = new RegExp(String.raw`(?<![\w.:]|\bfn\s+)(?:${commonCalls(text, "source", "test_files").join("|")})\s*\(`, "g");
  return text.replace(call, () => 'Path::new(env!("CARGO_MANIFEST_DIR")).join(');
}
// How a test's `text` names `fn`, a helper in its crate's tests/common/mod.rs (or another `module`), each as a regex's
// source: by path (`common::root`, `crate::common::root`), and as a `use` brings it in, however its tree is nested (by
// name, `as` another, through `common` itself `as` another, or by `*` unless the text defines a `fn` of that name,
// which wins).
function commonCalls(text, fn, module = "common") {
  const calls = [String.raw`(?:(?:crate|self|super)::)*${module}::${fn}`];
  const code = blankRust(text);
  for (const [, tree] of code.matchAll(/\buse\s+([^;]*);/g)) {
    for (const { path, as } of useLeaves(tree)) {
      const named = new RegExp(String.raw`^(?:(?:crate|self|super)::)*${module}(?:::(\w+|\*))?$`).exec(path);
      if (!named) continue;
      if (named[1] === undefined) {
        if (as) calls.push(`${as}::${fn}`);
      } else if (named[1] === fn) calls.push(as ?? fn);
      else if (named[1] === "*" && !new RegExp(String.raw`\bfn\s+${fn}\b`).test(code)) calls.push(fn);
    }
  }
  return [...new Set(calls)];
}
// What a `use` tree names, each `{ path, as }` (`as`: its new name, or null): `a::{b::c as d, e::{self, *}}` is
// a::b::c as d, a::e and a::e::*.
function useLeaves(tree, prefix = "") {
  const leaves = [];
  for (let at = 0; at < tree.length; at++) {
    const end = scanTo(tree, at, ",");
    const m = /^((?:\w+\s*::\s*)*)(?:\{([^]*)\}|(\w+|\*)(?:\s+as\s+(\w+))?)$/.exec(tree.slice(at, end).trim());
    at = end;
    if (!m) continue; // empty (a trailing comma), or another crate's (`::common`)
    const path = prefix + m[1].replace(/\s/g, "");
    if (m[2] !== undefined) leaves.push(...useLeaves(m[2], path));
    else leaves.push({ path: m[3] === "self" && path ? path.slice(0, -2) : path + m[3], as: m[4] ?? null });
  }
  return leaves;
}
// Where the block holding `from` closes (its `}`), or the text's end: braces in strings, char literals, raw strings
// and comments aside.
function blockEnd(text, from) {
  let depth = 0;
  for (let i = from; i < text.length; i++) {
    const next = skipRust(text, i);
    if (next > i) {
      i = next - 1;
      continue;
    }
    if (text[i] === "{") depth++;
    else if (text[i] === "}") {
      if (depth === 0) return i;
      depth--;
    }
  }
  return text.length;
}
// The first of `stops` at bracket depth 0 from `from` (`;`: a statement's end), or the bracket closing what holds
// `from`, or the text's end: literals and comments aside.
function scanTo(text, from, stops) {
  let depth = 0;
  for (let i = from; i < text.length; i++) {
    const next = skipRust(text, i);
    if (next > i) {
      i = next - 1;
      continue;
    }
    const c = text[i];
    if (depth === 0 && stops.includes(c)) return i;
    if (c === "(" || c === "[" || c === "{") depth++;
    else if (c === ")" || c === "]" || c === "}") {
      if (depth === 0) return i;
      depth--;
    }
  }
  return text.length;
}
// Where the literal or comment at `i` ends (just past it): a "string" (b"bytes" too), r"raw"/r#"raw"# (br too), a
// 'c' char literal (escapes and \u{...} too; `'a` is a lifetime, none), a // line or /* nested */ block comment.
// `i` itself when none starts there.
function skipRust(text, i) {
  const c = text[i];
  if (c === "/" && text[i + 1] === "/") {
    const nl = text.indexOf("\n", i);
    return nl < 0 ? text.length : nl;
  }
  if (c === "/" && text[i + 1] === "*") {
    let depth = 0;
    for (let j = i; j < text.length - 1; j++) {
      if (text[j] === "/" && text[j + 1] === "*") (depth++, j++);
      else if (text[j] === "*" && text[j + 1] === "/") {
        j++;
        if (--depth === 0) return j + 1;
      }
    }
    return text.length;
  }
  if (c === '"') {
    let j = i + 1;
    while (j < text.length && text[j] !== '"') j += text[j] === "\\" ? 2 : 1;
    return Math.min(j + 1, text.length);
  }
  if ((c === "r" || c === "b") && !/\w/.test(text[i - 1] || "")) {
    const raw = /^b?r(#*)"/.exec(text.slice(i, i + 260));
    if (raw) {
      const close = text.indexOf(`"${raw[1]}`, i + raw[0].length);
      return close < 0 ? text.length : close + 1 + raw[1].length;
    }
  }
  if (c === "'") {
    const ch = /^'(?:\\(?:u\{[0-9a-fA-F]{1,6}\}|x[0-9a-fA-F]{2}|.)|[^\\'\n])'/u.exec(text.slice(i, i + 12));
    if (ch) return i + ch[0].length;
  }
  return i;
}
// `text` with its comments and literals blanked out (spaces; newlines kept), offsets unchanged: code to match.
function blankRust(text) {
  let out = "";
  for (let i = 0; i < text.length; ) {
    const next = skipRust(text, i);
    if (next > i) {
      out += text.slice(i, next).replace(/[^\n]/g, " ");
      i = next;
    } else out += text[i++];
  }
  return out;
}
// Whether the `let` at `at` is a condition's (`if let`, `while let`, a let chain's `&& let`): its bindings are its body's.
function conditionLet(text, at) {
  return /(?:\bif|\bwhile|&&)\s*$/.test(text.slice(Math.max(0, at - 16), at));
}
// The names a pattern binds: `(a, mut b)`, `Some(x)`, `Foo { a, b: c }` (a and c), `x @ 1..`, `y: &Path` (y);
// never a type, a variant or constant (capitalized), a path, a field name, or a keyword.
function patternNames(pattern) {
  const parts = [];
  let depth = 0;
  let part = "";
  let typed = false;
  for (let i = 0; i < pattern.length; i++) {
    const c = pattern[i];
    if ("([{".includes(c)) depth++;
    else if (")]}".includes(c)) depth--;
    if (depth === 0 && c === ",") {
      parts.push(part);
      part = "";
      typed = false;
      continue;
    }
    // A type annotation (`x: T`) at depth 0: not the pattern's.
    if (depth === 0 && c === ":" && pattern[i + 1] !== ":" && pattern[i - 1] !== ":") typed = true;
    if (!typed) part += c;
  }
  parts.push(part);
  const keywords = new Set(["mut", "ref", "box", "in", "if", "true", "false", "self", "crate", "super", "dyn", "as", "_"]);
  const names = [];
  for (const m of parts.join(",").matchAll(/(?<![\w.$:])(?:r#)?([a-z_][a-z0-9_]*)\b(?!\s*(?:[({!]|::|:(?!:)))/g)) {
    if (!keywords.has(m[1])) names.push(m[1]);
  }
  return names;
}
// The bindings no `let name = ...` makes, each bound to no path (a shadow): a pattern's (`let (a, b) = ...;` to its
// block's end, from its `;`), a deferred `let x;`'s (likewise), a condition's (`if let`/`while let` and let chains: their body), `for x in` (its
// body), a closure's `|x|` (its body: a block, or the expression up to a `,`, `;` or closing bracket) and a match
// arm's (`Some(x) =>`, its arm). `{ name, at, ready, end, path: null }`, as runtimeReads' lets.
function patternBinders(text) {
  const code = blankRust(text);
  const out = [];
  const bind = (pattern, at, ready, end) => {
    for (const name of patternNames(pattern)) out.push({ name, at, ready, end, path: null });
  };
  // The scope of a body opening at the first `{` at depth 0 from `from`: [that `{`, its block's end].
  const body = (from) => {
    const open = scanTo(code, from, "{");
    return code[open] === "{" ? [open, blockEnd(code, open + 1)] : [from, from];
  };
  for (const m of code.matchAll(/\blet\s+/g)) {
    const from = m.index + m[0].length;
    const eq = scanTo(code, from, "=;");
    // A deferred `let x;` (`let (a, b): (A, B);`): no initializer, so its names shadow from its `;` to its block's
    // end, bound to no path (runtimeReads takes only a `let` with one); never scanned on to a later `=`.
    if (code[eq] === ";") {
      bind(code.slice(from, eq), m.index, eq, blockEnd(code, eq));
      continue;
    }
    if (code[eq] !== "=") continue;
    const pattern = code.slice(from, eq);
    if (conditionLet(code, m.index)) bind(pattern, m.index, ...body(eq + 1));
    // A plain `let name =` (typed, mut) is runtimeReads' own.
    else if (!/^\s*(?:mut\s+)?\w+\s*(?::[^=;]+?)?$/.test(pattern)) bind(pattern, m.index, scanTo(code, eq + 1, ";"), blockEnd(code, eq + 1));
  }
  for (const m of code.matchAll(/\bfor\s+(?!<)([^;{}=]*?)\s+in\s/g)) bind(m[1], m.index, ...body(m.index + m[0].length));
  for (const m of code.matchAll(/(?:^|[(,=:;{]|=>|\bmove|\breturn)\s*\|([^|]*)\|/gm)) {
    if (!m[1].trim()) continue;
    const close = m.index + m[0].length;
    const rest = /^\s*(?:->[^{]*)?/.exec(code.slice(close))[0];
    const open = close + rest.length;
    const end = code[open] === "{" && (rest.includes("->") || /^\s*$/.test(rest)) ? blockEnd(code, open + 1) : scanTo(code, close, ",;");
    bind(m[1], m.index, close - 1, end);
  }
  for (const m of code.matchAll(/=>/g)) {
    // The arm's pattern: back to the `,` or `{` before it at depth 0, or a block arm's `}` before it.
    let depth = 0;
    let from = m.index;
    let seen = false;
    for (; from > 0; from--) {
      const c = code[from - 1];
      if (depth === 0 && (c === "," || c === "{" || c === ";" || (c === "}" && seen))) break;
      if (")]}".includes(c)) depth++;
      else if ("([{".includes(c)) depth--;
      if (depth < 0) break;
      if (/\S/.test(c)) seen = true;
    }
    const pattern = code.slice(from, m.index).replace(/\bif\b[\s\S]*$/, "");
    const after = /^\s*/.exec(code.slice(m.index + 2))[0];
    const open = m.index + 2 + after.length;
    bind(pattern, m.index, m.index, code[open] === "{" ? blockEnd(code, open + 1) : scanTo(code, m.index + 2, ",;"));
  }
  return out;
}
// `a/../b/` as `b`, keeping leading `..`s (a path relative to a crate folder).
function normRel(p) {
  const out = [];
  for (const part of p.split("/")) {
    if (part === "" || part === ".") continue;
    if (part === ".." && out.length > 0 && out[out.length - 1] !== "..") out.pop();
    else out.push(part);
  }
  return out.join("/");
}

test("#32818 M2 Step 4 compiledInRefs: plain, raw and concat! literals, #[path] modules; OUT_DIR and variables are no path", () => {
  const text = [
    'const A: &str = include_str!("../../../harnesses/codex.json");',
    'const B: &[u8] = include_bytes!(r"../../fonts/a.woff2");',
    'const C: &str = include_str!(r#"../x "quoted".json"#);',
    'const D: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../harnesses/", "claude.json"));',
    'const E: &str = include_str!(concat!(',
    '    env!("CARGO_MANIFEST_DIR"),',
    '    "/../../providers/prices.json",',
    '));',
    'include!(concat!(env!("OUT_DIR"), "/embedded.rs"));',
    'const F: &str = include_str!(PATH);',
    '#[path = "../../record/tests/common/mod.rs"]',
    'mod world;',
    '#[cfg(test)] #[ path = r"tests.rs" ] mod tests;',
    'include!("../shared/gen.rs");',
    'include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../wire/src/frames.rs"));',
  ].join("\n");
  assert.deepEqual(compiledInRefs(text), [
    { from: "file", path: "../../../harnesses/codex.json", source: false },
    { from: "file", path: "../../fonts/a.woff2", source: false },
    { from: "file", path: '../x "quoted".json', source: false },
    { from: "manifest", path: "/../../harnesses/claude.json", source: false },
    { from: "manifest", path: "/../../providers/prices.json", source: false },
    { from: "file", path: "../shared/gen.rs", source: true },
    { from: "manifest", path: "/../wire/src/frames.rs", source: true },
    { from: "file", path: "../../record/tests/common/mod.rs", source: true, module: true },
    { from: "file", path: "tests.rs", source: true, module: true },
  ]);
});

test("#33453 M2 compiledInScan: a #[path]/include! target's own includes are the including crate's, and a cycle ends", () => {
  const files = {
    // pill-hub takes pill-record's tests/common/mod.rs as a module (as upgrade_rollback_live_state.rs does).
    "pill/crates/hub/tests/live.rs": '#[path = "../../record/tests/common/mod.rs"]\nmod common;\n',
    "pill/crates/record/tests/common/mod.rs": [
      // Relative to the file itself: the same file whoever includes it.
      'const SEED: &str = include_str!("seed.sql");',
      // CARGO_MANIFEST_DIR is the including crate's: pill-hub's folder when pill-hub compiles this.
      'const PINS: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packaging/pins.json"));',
      // pill-record's own file when pill-record compiles this; pill-hub reaches outside itself for it.
      'const DATA: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../record/data.json"));',
      // A module of a module, from a third crate, whose own refs are pill-hub's in turn.
      '#[path = "../../../proto/src/shared.rs"]\nmod shared;',
    ].join("\n"),
    "pill/crates/proto/src/shared.rs": [
      'const A: &[u8] = include_bytes!("../assets/a.bin");',
      // Back to pill-record's module: a cycle, entered once.
      'include!("../../record/tests/common/mod.rs");',
    ].join("\n"),
  };
  const crates = ["pill/crates/hub", "pill/crates/record", "pill/crates/proto"];
  const crateDirOf = (file) => crates.find((c) => file.startsWith(`${c}/`)) || null;
  const refs = compiledInScan(Object.keys(files), { readText: (f) => files[f] ?? null, crateDirOf });
  const got = refs.map(({ crate, target, via }) => `${crate}: ${target} via ${via.join(" <- ")}`);
  assert.deepEqual(got.filter((r) => r.startsWith("pill/crates/hub:")), [
    "pill/crates/hub: pill/crates/record/tests/common/mod.rs via pill/crates/hub/tests/live.rs",
    "pill/crates/hub: pill/crates/record/tests/common/seed.sql via pill/crates/hub/tests/live.rs <- pill/crates/record/tests/common/mod.rs",
    "pill/crates/hub: pill/packaging/pins.json via pill/crates/hub/tests/live.rs <- pill/crates/record/tests/common/mod.rs",
    "pill/crates/hub: pill/crates/record/data.json via pill/crates/hub/tests/live.rs <- pill/crates/record/tests/common/mod.rs",
    "pill/crates/hub: pill/crates/proto/src/shared.rs via pill/crates/hub/tests/live.rs <- pill/crates/record/tests/common/mod.rs",
    "pill/crates/hub: pill/crates/proto/assets/a.bin via pill/crates/hub/tests/live.rs <- pill/crates/record/tests/common/mod.rs <- pill/crates/proto/src/shared.rs",
    // The cycle back to mod.rs is a ref (it is compiled in once more) but not walked again.
    "pill/crates/hub: pill/crates/record/tests/common/mod.rs via pill/crates/hub/tests/live.rs <- pill/crates/record/tests/common/mod.rs <- pill/crates/proto/src/shared.rs",
  ]);
  // pill-record's own walk: seed.sql and data.json are its own files; its proto module's a.bin is pill-record's
  // too, and the include back into pill-record is its own file again.
  assert.deepEqual(got.filter((r) => r.startsWith("pill/crates/record:")), [
    "pill/crates/record: pill/packaging/pins.json via pill/crates/record/tests/common/mod.rs",
    "pill/crates/record: pill/crates/proto/src/shared.rs via pill/crates/record/tests/common/mod.rs",
    "pill/crates/record: pill/crates/proto/assets/a.bin via pill/crates/record/tests/common/mod.rs <- pill/crates/proto/src/shared.rs",
  ]);
  // A file including itself, or two including each other: each ends.
  const loop = { "a/src/lib.rs": 'include!("../../b/src/x.rs");', "b/src/x.rs": 'include!("../../a/src/lib.rs");\ninclude!("x.rs");' };
  const loopRefs = compiledInScan(["a/src/lib.rs", "b/src/x.rs"], { readText: (f) => loop[f] ?? null, crateDirOf: (f) => f.split("/")[0] });
  // a's walk: x.rs, then x.rs's include of itself (compiled in again, not walked again); its include of lib.rs is a's own.
  assert.deepEqual(loopRefs.map(({ crate, target }) => `${crate}: ${target}`), ["a: b/src/x.rs", "a: b/src/x.rs", "b: a/src/lib.rs"]);
});

test("compiledInScan: a crate nested in another's folder is outside it, and what it compiles in is walked for both", () => {
  const files = {
    "pill/crates/node/src/lib.rs": 'const OWN: &str = include_str!("own.txt");\ninclude!("../vm/krun/src/gen.rs");',
    "pill/crates/node/vm/krun/src/gen.rs": 'const A: &str = include_str!("a.txt");\nconst UP: &str = include_str!("../../notes.txt");',
  };
  const crateDirOf = (file) => ["pill/crates/node/vm/krun", "pill/crates/node"].find((c) => file.startsWith(`${c}/`)) || null;
  const own = [];
  const refs = compiledInScan(Object.keys(files), { readText: (f) => files[f] ?? null, crateDirOf, inCrate: (target, crate) => own.push(`${crate}: ${target}`) });
  assert.deepEqual(refs.map(({ crate, target }) => `${crate}: ${target}`), [
    "pill/crates/node: pill/crates/node/vm/krun/src/gen.rs",
    "pill/crates/node: pill/crates/node/vm/krun/src/a.txt",
    "pill/crates/node/vm/krun: pill/crates/node/vm/notes.txt",
  ]);
  assert.deepEqual(own, [
    "pill/crates/node: pill/crates/node/src/own.txt",
    "pill/crates/node: pill/crates/node/vm/notes.txt",
    "pill/crates/node/vm/krun: pill/crates/node/vm/krun/src/a.txt",
  ]);
});

test("readStaysIn: a runtime read of a nested crate, or of a folder that holds one, is outside the crate", () => {
  const crates = ["crates/node", "crates/node/vm/krun", "crates/node/vm/krun/fw", "crates/node-extra"];
  const crateDirOf = (file) => crates.filter((dir) => file.startsWith(`${dir}/`)).sort((a, b) => b.length - a.length)[0] ?? null;
  const stays = (target, own = "crates/node") => readStaysIn(target, own, { crates, crateDirOf });
  for (const target of ["crates/node", "crates/node/src", "crates/node/src/lib.rs", "crates/node/vm/README.md", "crates/node/vm/kr", "crates/node/gone"]) assert.equal(stays(target), true, target);
  for (const target of ["crates/node/vm", "crates/node/vm/krun", "crates/node/vm/krun/src/lib.rs", "crates/node/vm/krun/fw", "crates", "crates/node-extra", "docs"]) assert.equal(stays(target), false, target);
  assert.equal(stays("crates/node/vm/krun/src", "crates/node/vm/krun"), true, "the nested crate's own");
  assert.equal(stays("crates/node/vm/krun/fw", "crates/node/vm/krun"), false, "and one nested in it");
});

test("#33453 R1-M1 runtimeReads: CARGO_MANIFEST_DIR joins, concat!s and same-file helpers; include macros and computed tails are not", () => {
  const text = [
    'let a = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../client/app/src/route.ts");',
    'let b = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))',
    '    .join("../plugin/tests/fixtures")',
    '    .join("webhook-channel");',
    'let c = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../harnesses/{name}.json")).join("never");',
    'let d = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations").join(folder);',
    'let e = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packaging/Info.plist"));',
    'const F: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../harnesses/codex.json"));',
    'fn pill_dir() -> PathBuf {',
    '    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")',
    '}',
    'const PILL_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");',
    'let g = pill_dir().join("scripts/install.sh");',
    'let h = std::fs::read_to_string(format!("{PILL_DIR}/scripts/allowed_signers"));',
    'let i = other.pill_dir().join("not/ours");',
    'let k = common::pill_dir().join("another/files");',
    'let l = self::pill_dir().join("plugins/sendblue");',
    'let j = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");',
    'const VECTORS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../web/test/vectors.json");',
    'check_committed(VECTORS, build);',
  ].join("\n");
  assert.deepEqual(runtimeReads(text).map((r) => r.path), [
    "../../client/app/src/route.ts",
    "../plugin/tests/fixtures/webhook-channel",
    "../../harnesses",
    "../../plugins/integrations",
    "../../packaging/Info.plist",
    "../../scripts/install.sh",
    "../../scripts/allowed_signers",
    "../../plugins/sendblue",
    "tests/fixtures",
    "../../web/test/vectors.json",
  ]);
});

test("#105494 runtimeReads: a path from `test_files::source(...)` is the crate-folder join it makes, however the file names it", () => {
  const paths = (...lines) => runtimeReads(lines.join("\n")).map((r) => r.path);
  // As each CARGO_MANIFEST_DIR join is: whole, joined on, formatted, from a helper, through a local.
  const text = (from) => [
    `let a = ${from('"../../web/test/vectors.json"')};`,
    `let b = ${from('"../plugin/tests/fixtures"')}`,
    '    .join("webhook-channel");',
    `let c = std::fs::read(${from('format!("../../harnesses/{name}.json")')}).unwrap();`,
    `let d = ${from('"../../plugins/integrations"')}.join(folder);`,
    "fn shop() -> std::path::PathBuf {",
    `    ${from('"../../plugins/shop"')}`,
    "}",
    'let e = shop().join("icon.svg");',
    "fn f() {",
    `    let root = ${from('"../.."')};`,
    '    read(root.join("scripts/install.sh"));',
    "}",
    `let g = ${from('"src/update.rs"')};`,
    `let h = ${from("&rel")};`,
  ];
  const expected = [
    "../../web/test/vectors.json",
    "../plugin/tests/fixtures/webhook-channel",
    "../../harnesses",
    "../../plugins/integrations",
    "../../plugins/shop/icon.svg",
    "../..",
    "../../scripts/install.sh",
    "src/update.rs",
    "",
  ];
  assert.deepEqual(paths(...text((arg) => `Path::new(env!("CARGO_MANIFEST_DIR")).join(${arg})`)), expected);
  for (const [use, name] of [
    ["", "crate::test_files::source"],
    ["", "super::super::test_files::source"],
    ["use crate::test_files;", "test_files::source"],
    ["use crate::test_files::source;", "source"],
    ["use crate::test_files::{ends, source};", "source"],
    ["use crate::test_files::{self, source as at};", "at"],
    ["use crate::test_files as files;", "files::source"],
    ["use crate::test_files::*;", "source"],
  ]) {
    assert.deepEqual(paths(use, ...text((arg) => `${name}(${arg})`)), expected, `${use} ${name}`);
  }
  // As rustfmt breaks a long one.
  assert.deepEqual(paths("let a = crate::test_files::source(", '    "../../plugins/shop/pill-plugin.json",', ");"), ["../../plugins/shop/pill-plugin.json"]);

  // Another `source` is none: not imported, a method, another module's, or the file's own beside a glob.
  const read = 'link.source_state(source("../../s", "ready"));';
  assert.deepEqual(paths(read), []);
  assert.deepEqual(paths("use crate::test_files::ends;", read, 'paths.source("../../a");', 'other::source("../../b");'), []);
  assert.deepEqual(paths("use crate::test_files::*;", "fn source(a: &str, b: &str) -> Source {}", read), []);
  assert.deepEqual(paths("use crate::test_files::source as at;", read), []);
});

test("runtimeReads: a path helper in the crate's tests/common/mod.rs, by path, by name, renamed or by glob; only where the test takes it from there", () => {
  const common = [
    "pub fn pill_dir() -> PathBuf {",
    '    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")',
    "}",
    "pub fn fixture(name: &str) -> PathBuf {",
    '    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)',
    "}",
  ].join("\n");
  const paths = (lines, shared = common) => runtimeReads(lines.join("\n"), shared).map((r) => r.path);
  const read = 'let a = spec(CHANNEL, &pill_dir().join("plugins/telegram"), &dir);';
  const telegram = ["../../plugins/telegram"];
  for (const use of [
    "use common::pill_dir;",
    "use common::{allow, pill_dir, scratch};",
    "use common::{\n    allow, // the host's\n    pill_dir,\n};",
    "use crate::common::pill_dir;",
    "use super::common::{pill_dir};",
    "use common::*;",
    "use common::{self, *};",
    "use crate::{common::pill_dir};",
    "use crate::{\n    common::{allow, pill_dir},\n    other::{thing},\n};",
    "use {common::*, std::path::Path};",
    "use common::{a::{b}, *};",
    "use common::{a::{b}, pill_dir};",
  ]) {
    assert.deepEqual(paths([use, read]), telegram, use);
  }
  // A local bound to it, and joins on that local.
  assert.deepEqual(paths(["use common::*;", "fn f() {", '    let dir = pill_dir().join("plugins/telegram");', '    read(dir.join("icon.svg"));', "}"]), [...telegram, "../../plugins/telegram/icon.svg"]);
  // By path, imported or not; renamed, by its new name alone.
  for (const at of ["common", "crate::common", "super::common"]) assert.deepEqual(paths([`${at}::pill_dir().join("plugins/telegram");`]), telegram, at);
  assert.deepEqual(paths(["use common::pill_dir as root;", 'root().join("plugins/telegram");', 'pill_dir().join("not/ours");']), telegram);
  for (const use of ["use common as shared;", "use crate::common::{self as shared, allow};"]) assert.deepEqual(paths([use, 'shared::pill_dir().join("plugins/telegram");']), telegram, use);
  // Not taken from common: no import, one of something else, one in a comment, another module's, or no common at all.
  for (const use of ["", "use common::{allow, scratch};", "// use common::pill_dir;", "use uncommon::pill_dir;", "use common::my_pill_dir;", "use common::{a::{pill_dir}};", "use common::{a::*};", "use crate::{other::pill_dir, common::allow};", "use ::common::pill_dir;"]) {
    assert.deepEqual(paths([use, read]), [], use);
  }
  assert.deepEqual(paths(["use common::*;", read], null), []);
  // A test's own helper of that name wins over the glob's.
  const local = ["fn pill_dir() -> PathBuf {", '    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")', "}"];
  assert.deepEqual(paths(["use common::*;", ...local, read]), ["../plugins/telegram"]);
});

test("#33453 Step 4 P2-1 lane A compiles no Rust: a runtime-read file plans the guard and its own checks there, the reading targets elsewhere", () => {
  const fs = fakeFs({
    "pill/Cargo.toml": "[workspace]\n",
    "pill/crates/hub/Cargo.toml": '[package]\nname = "pill-hub"\n',
    "pill/crates/hub/src/lib.rs": "",
    "pill/crates/hub/src/sidebar_page_smoke.rs": "",
    "pill/crates/hub/src/custom_plugins.rs": "",
    "pill/crates/hub/src/integrations/tests/planning.rs": "",
    "pill/crates/hub/src/integrations/tests/tools.rs": "",
    "pill/crates/hub/tests/integrations/main.rs": "",
    "pill/crates/hub/tests/integrations/integrations_proxy.rs": "",
    "pill/crates/plugin/Cargo.toml": '[package]\nname = "pill-plugin"\n',
    "pill/crates/plugin/src/lib.rs": "",
    "pill/crates/plugin/tests/schema_validation.rs": "",
    "pill/client/app/package.json": JSON.stringify({ scripts: { build: "true" } }),
    "pill/scripts/audit-integrations.mjs": "",
    "pill/scripts/tests/pill-merge-train.test.mjs": "",
    "pill/scripts/boat-rust-env.sh": "",
  });
  const names = (files, lane) => planVerification(files, fs, { lane }).map((s) => s.name);
  const rust = (files, lane) => names(files, lane).filter((n) => n.startsWith("rust:"));
  const route = ["pill/client/app/src/route.ts"];
  const perplexity = ["pill/plugins/integrations/perplexity/pill-plugin.json"];
  assert.deepEqual(names(route, "A"), ["pill/client/app: build", "pill/scripts: compiled-in drift guard"]);
  assert.deepEqual(names(perplexity, "A"), ["integrations: offline audit", "pill/scripts: compiled-in drift guard"]);
  for (const lane of ["B", "C", "C-leaf", undefined]) {
    assert.deepEqual(rust(route, lane), ["rust: reads pill-hub (--lib sidebar_page_smoke::)"], String(lane));
    assert.deepEqual(rust(perplexity, lane), ["rust: reads pill-hub (--test integrations)", "rust: reads pill-hub (--lib custom_plugins:: integrations::tests::planning:: integrations::tests::tools::)", "rust: reads pill-plugin (--test schema_validation)"], String(lane));
    assert.ok(names(route, lane).includes("pill/scripts: compiled-in drift guard"), String(lane));
  }
  // Its own Rust still plans on lane A (a .rs change is no runtime read): only RUNTIME_READS' steps are off.
  assert.deepEqual(rust(["pill/crates/hub/src/sidebar_page_smoke.rs"], "A"), ["rust: clippy pill-hub", "rust: tests pill-hub"]);

  // Re-verify on lane A: a route.ts batch and main moved by pill-hub's src/ share no key (the guard drops out, and
  // lane A plans route.ts no pill-hub). Planned for lane C, the same pair would.
  const batch = planVerification(route, fs, { lane: "A" });
  const move = planVerification(["pill/crates/hub/src/custom_plugins.rs"], fs, { lane: "A" });
  assert.equal(reverifyOverlap(batch, move), null);
  assert.equal(reverifyOverlap(planVerification(route, fs, { lane: "C" }), planVerification(["pill/crates/hub/src/custom_plugins.rs"], fs, { lane: "C" })), "rust:pill/Cargo.toml");
});

test("#33453 Step 4 M-a runtimeReads: a local bound to a crate-folder path, in its block, after its let, until shadowed", () => {
  const text = [
    "fn a() {",
    '    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations");',
    '    let posthog = std::fs::read_to_string(root.join("posthog/pill-plugin.json"));',
    "    for entry in std::fs::read_dir(&root).unwrap() {",
    // Bound to a computed path: no path, here or below; and the loop's `package` ends with its block.
    "        let package = root.join(entry);",
    '        let text = std::fs::read_to_string(package.join("pill-plugin.json"));',
    '        let brace = "}"; let quote = \'}\';',
    "    }",
    // A local bound to a local; a typed, mut one; one from a helper.
    '    let package = root.join("wacli");',
    '    let manifest: PathBuf = package.join("pill-plugin.json");',
    '    let mut icons = pill_dir().join("plugins/linq");',
    '    let svg = icons.join("icon.svg");',
    // Shadowed by something else: its uses after are no path.
    '    let root = tempdir().path().to_owned();',
    '    let x = root.join("out.json");',
    "}",
    "fn b() {",
    // Another function's `root`: never fn a's.
    '    let y = root.join("never.json");',
    '    let r = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures").join(name);',
    '    let z = r.join("never.json");',
    "}",
    "fn pill_dir() -> PathBuf {",
    '    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")',
    "}",
  ].join("\n");
  assert.deepEqual(runtimeReads(text).map((r) => r.path), [
    "../../plugins/integrations",
    "../../plugins/integrations/posthog/pill-plugin.json",
    "../../plugins/integrations/wacli",
    "../../plugins/integrations/wacli/pill-plugin.json",
    "../../plugins/linq",
    "../../plugins/linq/icon.svg",
    "../fixtures",
  ]);
});

test("#33840 R2-P2-1 runtimeReads: a let is bound once its initializer ends, so a self-rebind reads the outer binding", () => {
  const text = [
    "fn a() {",
    '    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins");',
    // Its initializer's `root` is the outer one: plugins/x, never plugins/x/x.
    '    let root = root.join("x");',
    '    let y = root.join("y.json");',
    // Typed, mut, over lines: still the outer `root` until the let's own `;`.
    '    let mut root: PathBuf = root',
    '        .join("z");',
    '    let w = root.join("w.json");',
    // With a `;` in a block inside it: that `;` is not the let's, so the block's `root` is still the outer one
    // (#34091 R1 m2); after it, `root` is bound to a computed value, no path.
    '    let root = { let x = 1; root.join("blk") };',
    '    let v = root.join("v.json");',
    "}",
  ].join("\n");
  assert.deepEqual(runtimeReads(text).map((r) => r.path), [
    "../../plugins",
    "../../plugins/x",
    "../../plugins/x/y.json",
    "../../plugins/x/z",
    "../../plugins/x/z/w.json",
    "../../plugins/x/z/blk",
  ]);
});

test("#33840 R2-M1 blockEnd: braces and quotes in comments, raw strings, byte strings and char literals neither end nor extend a block", () => {
  const text = [
    "fn a() {",
    '    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures");',
    "    // a stray } and an unpaired \" in a line comment",
    "    /* a block { comment /* nested } */ still in it } */",
    '    let s = r#"a "quoted" } brace"#;',
    '    let b = br"}"; let c = \'\\u{7D}\'; let d = \'"\'; let e = b\'}\';',
    "    fn inner<'a>(x: &'a str) -> &'a str { x }",
    '    let x = root.join("in-scope.json");',
    "}",
    'let y = root.join("out-of-scope.json");',
  ].join("\n");
  assert.equal(blockEnd(text, text.indexOf("let root")), text.lastIndexOf("}"));
  assert.deepEqual(runtimeReads(text).map((r) => r.path), ["../fixtures", "../fixtures/in-scope.json"]);
  // skipRust, piece by piece: each literal or comment is skipped whole, a lifetime is none.
  for (const [piece, len] of [['"a\\"}"x', 6], ['r#"a"}"#x', 8], ['br##"x"#"##x', 11], ["'}'x", 3], ["'\\''x", 4], ["'\\u{1F600}'x", 11], ["// }\nx", 4], ["/* /* } */ } */x", 15]]) {
    assert.equal(skipRust(piece, 0), len, piece);
  }
  assert.equal(skipRust("'a>", 0), 0, "a lifetime");
  assert.equal(skipRust("for\"x\"", 2), 2, "an identifier ending in r is no raw string");
});

test("#33840 R2-M2 runtimeReads: for, closure, if/while let, match arm and destructuring bindings shadow a local in their scope only", () => {
  const text = [
    "fn a() {",
    '    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugins");',
    '    for root in roots() { let x = root.join("for.json"); }',
    '    let after_for = root.join("after-for.json");',
    '    let f = |root: &Path| root.join("closure.json");',
    '    let g = files.iter().map(|(name, root)| root.join(name)).count();',
    '    let h = move |root| { root.join("closure-block.json") };',
    '    call(|root| root.join("closure-arg.json"), root.join("next-arg.json"));',
    '    if let Some(root) = other() { let x = root.join("if-let.json"); }',
    '    if let root = fallback() { root.join("if-let-name.json"); }',
    '    let after_if = root.join("after-if-let.json");',
    '    while let Some(root) = it.next() { root.join("while-let.json"); }',
    '    match pick() { Some(root) => root.join("arm.json"), None => root.join("none-arm.json") };',
    '    match pick() { Pick { root, .. } => { root.join("struct-arm.json"); } _ => {} }',
    // A deferred `let` binds its own name only, from its `;`: not every name up to the next `=` (#34091 R1 m1).
    '    let found; if root.exists() { found = 1; } let n = 2; read(root.join("b.json"));',
    '    { let root; root = other(); root.join("deferred.json"); }',
    '    let after_deferred = root.join("after-deferred.json");',
    '    let (root, n) = pair();',
    '    let z = root.join("tuple.json");',
    "}",
  ].join("\n");
  assert.deepEqual(runtimeReads(text).map((r) => r.path), [
    "../plugins",
    "../plugins/after-for.json",
    "../plugins/next-arg.json",
    "../plugins/after-if-let.json",
    "../plugins/none-arm.json",
    "../plugins/b.json",
    "../plugins/after-deferred.json",
  ]);
  assert.deepEqual(patternNames("(a, mut b): (A, B)"), ["a", "b"]);
  assert.deepEqual(patternNames("Foo { a, b: Some(c), .. } | Bar(ref d)"), ["a", "c", "d"]);
  assert.deepEqual(patternNames("x: &Path, y: HashMap<K, V>"), ["x", "y"]);
  assert.deepEqual(patternNames("n @ 1..=9 | MAX | crate::Kind::A"), ["n"]);
});

test("#33741 R1-M-c compiledInScan: a #[path] module's own mod children are compiled in too, as siblings; an include! target's are not followed", () => {
  const common = "pill/crates/record/tests/common";
  const files = {
    "pill/crates/hub/tests/live.rs": '#[path = "../../record/tests/common/mod.rs"]\nmod common;\ninclude!("../../proto/src/gen.rs");\n',
    [`${common}/mod.rs`]: [
      "pub mod seed;",
      "#[cfg(test)]",
      "mod fixtures;",
      '#[path = "elsewhere.rs"] mod renamed;',
      "mod inline { mod nested; }",
      "// mod commented;",
      "mod missing;",
    ].join("\n"),
    [`${common}/seed.rs`]: 'mod rows;\nconst A: &str = include_str!("seed.sql");',
    [`${common}/seed/rows.rs`]: "",
    [`${common}/fixtures/mod.rs`]: "pub(crate) mod deep;",
    [`${common}/fixtures/deep.rs`]: "",
    [`${common}/elsewhere.rs`]: "",
    [`${common}/nested.rs`]: "",
    [`${common}/commented.rs`]: "",
    "pill/crates/proto/src/gen.rs": "mod not_followed;",
    "pill/crates/proto/src/not_followed.rs": "",
  };
  const crates = ["pill/crates/hub", "pill/crates/record", "pill/crates/proto"];
  const crateDirOf = (file) => crates.find((c) => file.startsWith(`${c}/`)) || null;
  const refs = compiledInScan(Object.keys(files), { readText: (f) => files[f] ?? null, crateDirOf });
  const short = (f) => f.replace(`${common}/`, "common/").replace("pill/crates/", "");
  assert.deepEqual(refs.map(({ crate, target, via }) => `${short(crate)}: ${short(target)} via ${via.map(short).join(" <- ")}`), [
    "hub: proto/src/gen.rs via hub/tests/live.rs",
    "hub: common/mod.rs via hub/tests/live.rs",
    "hub: common/elsewhere.rs via hub/tests/live.rs <- common/mod.rs",
    "hub: common/seed.rs via hub/tests/live.rs <- common/mod.rs",
    "hub: common/seed.sql via hub/tests/live.rs <- common/mod.rs <- common/seed.rs",
    // seed.rs is no mod.rs: its children are in seed/.
    "hub: common/seed/rows.rs via hub/tests/live.rs <- common/mod.rs <- common/seed.rs",
    "hub: common/fixtures/mod.rs via hub/tests/live.rs <- common/mod.rs",
    "hub: common/fixtures/deep.rs via hub/tests/live.rs <- common/mod.rs <- common/fixtures/mod.rs",
  ]);
  assert.deepEqual(moduleChildren(files[`${common}/mod.rs`]), ["seed", "fixtures", "missing"]);
});

test("#33741 R1-M-b runtimeReadTarget names a target by its Cargo.toml tables, and readerTargetProblem checks its module is declared", () => {
  const nodeToml = [
    "[package]",
    'name = "pill-node"',
    "",
    "[lib]",
    'path = "src/lib.rs"',
    "",
    "[[bin]]",
    'name = "pill-node"',
    'path = "src/main.rs"',
    "",
    "[[bin]]",
    'name = "shim" # renamed',
    'path = "./src/bin/pill-shim.rs"',
    "",
    "[[bin]]",
    'name = "fixture"',
    'path = "src/bin/fixture.rs"',
    'required-features = ["fixture"]',
    "",
    "[[test]]",
    'name = "smoke"',
    'path = "tests/live_smoke.rs"',
    "",
    "[target.'cfg(unix)'.dependencies]",
    'name = "not-a-target"',
  ].join("\n");
  assert.deepEqual(cargoTargetTables(nodeToml), {
    test: [{ name: "smoke", path: "tests/live_smoke.rs", features: false }],
    bin: [
      { name: "pill-node", path: "src/main.rs", features: false },
      { name: "shim", path: "src/bin/pill-shim.rs", features: false },
      { name: "fixture", path: "src/bin/fixture.rs", features: true },
    ],
    autotests: undefined,
    autobins: undefined,
  });
  const node = "pill/crates/node";
  const fs = fakeFs({
    [`${node}/Cargo.toml`]: nodeToml,
    [`${node}/src/lib.rs`]: 'pub mod update;\nmod usage;\n#[path = "extra.rs"] mod renamed;\n',
    [`${node}/src/update.rs`]: "",
    [`${node}/src/usage/mod.rs`]: "#[cfg(test)]\nmod tests;\n",
    [`${node}/src/usage/tests.rs`]: "",
    [`${node}/src/undeclared.rs`]: "",
    [`${node}/src/extra.rs`]: "",
    [`${node}/src/main.rs`]: "",
    [`${node}/src/bin/pill-shim.rs`]: "",
    [`${node}/src/bin/fixture.rs`]: "",
    [`${node}/tests/live_smoke.rs`]: "",
    [`${node}/tests/plain.rs`]: "",
    "pill/crates/noauto/Cargo.toml": '[package]\nname = "noauto"\nautotests = false\nautobins = false\n\n[[test]]\nname = "kept"\n',
    "pill/crates/noauto/tests/kept.rs": "",
    "pill/crates/noauto/tests/dropped.rs": "",
    "pill/crates/noauto/src/main.rs": "mod cli;\n",
    "pill/crates/noauto/src/cli.rs": "",
    "pill/crates/noauto/src/bin/tool.rs": "",
  });
  const t = (src) => {
    const got = runtimeReadTarget(src, fs);
    return got && { name: got.crate.name, ...(got.test ? { test: got.test } : got.bin ? { bin: got.bin } : { lib: got.lib }) };
  };
  assert.deepEqual(t(`${node}/tests/live_smoke.rs`), { name: "pill-node", test: "smoke" }, "a [[test]] by its path");
  assert.deepEqual(t(`${node}/tests/plain.rs`), { name: "pill-node", test: "plain" }, "found by cargo");
  assert.deepEqual(t(`${node}/src/bin/pill-shim.rs`), { name: "pill-node", bin: "shim" }, "a [[bin]] by its path");
  assert.deepEqual(t(`${node}/src/main.rs`), { name: "pill-node", bin: "pill-node" });
  assert.deepEqual(t(`${node}/src/usage/tests.rs`), { name: "pill-node", lib: "usage::tests::" });
  assert.equal(t(`${node}/src/bin/fixture.rs`), null, "built only with its required-features");
  assert.deepEqual(t("pill/crates/noauto/tests/kept.rs"), { name: "noauto", test: "kept" }, "a [[test]] by its name, its path cargo's default");
  for (const off of ["tests/dropped.rs", "src/bin/tool.rs", "src/main.rs", "src/cli.rs"]) assert.equal(t(`pill/crates/noauto/${off}`), null, off);

  for (const ok of ["src/update.rs", "src/usage/tests.rs", "src/usage/mod.rs", "src/lib.rs", "tests/plain.rs", "src/bin/pill-shim.rs"]) {
    assert.equal(readerTargetProblem(`${node}/${ok}`, fs), null, ok);
  }
  assert.match(readerTargetProblem(`${node}/src/undeclared.rs`, fs), /`mod undeclared;` is not declared in pill\/crates\/node\/src\/lib\.rs/);
  assert.match(readerTargetProblem(`${node}/src/extra.rs`, fs), /`mod extra;` is not declared/, "a #[path] module's filter is not its file name");
  assert.match(readerTargetProblem(`${node}/src/bin/fixture.rs`, fs), /no cargo target of its own/);
  assert.match(readerTargetProblem("pill/crates/noauto/tests/dropped.rs", fs), /no cargo target of its own/);
});

test("#33453 R1-M1 runtimeReadTarget: a reader's test target, bin, or lib module", () => {
  const fs = fakeFs({
    "pill/Cargo.toml": "[workspace]\n",
    "pill/crates/hub/Cargo.toml": '[package]\nname = "pill-hub"\n',
    "pill/crates/hub/src/lib.rs": "",
    "pill/crates/hub/src/main.rs": "",
    "pill/crates/plugin/Cargo.toml": '[package]\nname = "pill-plugin"\n',
    "pill/crates/plugin/src/lib.rs": "",
    "pill/crates/tool/Cargo.toml": '[package]\nname = "pill-tool"\n',
    "pill/crates/tool/src/main.rs": "",
    "crates/engine/Cargo.toml": '[package]\nname = "zeron-engine"\n',
    "crates/engine/tests/misc/main.rs": "",
    "Cargo.toml": "[workspace]\n",
  });
  const t = (src) => {
    const got = runtimeReadTarget(src, fs);
    if (!got) return null;
    const { crate, dir, ...rest } = got;
    return { name: crate.name, dir, ...rest };
  };
  assert.deepEqual(t("pill/crates/hub/tests/gateway.rs"), { name: "pill-hub", dir: "pill/crates/hub", test: "gateway" });
  assert.deepEqual(t("pill/crates/hub/src/sidebar_page_smoke.rs"), { name: "pill-hub", dir: "pill/crates/hub", lib: "sidebar_page_smoke::" });
  assert.deepEqual(t("pill/crates/hub/src/usage/tests.rs"), { name: "pill-hub", dir: "pill/crates/hub", lib: "usage::tests::" });
  assert.deepEqual(t("pill/crates/hub/src/usage/mod.rs"), { name: "pill-hub", dir: "pill/crates/hub", lib: "usage::" });
  assert.deepEqual(t("pill/crates/hub/src/lib.rs"), { name: "pill-hub", dir: "pill/crates/hub", lib: "" });
  assert.deepEqual(t("pill/crates/hub/src/main.rs"), { name: "pill-hub", dir: "pill/crates/hub", bin: "pill-hub" });
  assert.deepEqual(t("pill/crates/plugin/src/bin/pill-linq.rs"), { name: "pill-plugin", dir: "pill/crates/plugin", bin: "pill-linq" });
  // A crate with no lib: its modules' tests are its bin's.
  assert.deepEqual(t("pill/crates/tool/src/cli/args.rs"), { name: "pill-tool", dir: "pill/crates/tool", bin: "pill-tool" });
  // A test target of a folder; a shared module of none.
  assert.deepEqual(t("crates/engine/tests/misc/pi_resume.rs"), { name: "zeron-engine", dir: "crates/engine", test: "misc" });
  assert.equal(t("pill/crates/plugin/tests/common/mod.rs"), null);
  assert.equal(t("pill/crates/hub/build.rs"), null);
  assert.equal(t("pill/client/app/src/x.rs"), null, "no crate");
});

test("#33453 R1-M1 a file another crate's tests read at run time plans just the reading targets, never clippy or the whole suite", () => {
  const fs = fakeFs({
    "pill/Cargo.toml": "[workspace]\n",
    "pill/crates/hub/Cargo.toml": '[package]\nname = "pill-hub"\n',
    "pill/crates/hub/src/lib.rs": "",
    "pill/crates/hub/src/sidebar_page_smoke.rs": "",
    "pill/crates/hub/src/custom_plugins.rs": "",
    "pill/crates/hub/src/integrations/tests/planning.rs": "",
    "pill/crates/hub/src/integrations/tests/tools.rs": "",
    "pill/crates/hub/tests/integrations/main.rs": "",
    "pill/crates/hub/tests/integrations/integrations_proxy.rs": "",
    "pill/crates/hub/tests/channels/main.rs": "",
    "pill/crates/hub/tests/channels/channels.rs": "",
    "pill/crates/hub/tests/nodes/main.rs": "",
    "pill/crates/hub/tests/nodes/places.rs": "",
    "pill/crates/hub/tests/oauth_broker_cli.rs": "",
    "pill/crates/plugin/Cargo.toml": '[package]\nname = "pill-plugin"\n',
    "pill/crates/plugin/src/lib.rs": "",
    "pill/crates/plugin/src/bin/pill-linq.rs": "",
    "pill/crates/plugin/tests/schema_validation.rs": "",
    "pill/crates/plugin/tests/fixtures/webhook-channel/pill-plugin.json": "{}",
    "pill/client/app/package.json": JSON.stringify({ scripts: { build: "true" } }),
    "pill/scripts/tests/pill-merge-train.test.mjs": "",
    "pill/scripts/boat-rust-env.sh": "",
  });
  const plan = (files, opts) => planVerification(files, fs, opts);
  const names = (files, opts) => plan(files, opts).map((s) => s.name);
  // The app's route.ts: its build, the guard, and pill-hub's lib tests of the one module that reads it.
  const route = plan(["pill/client/app/src/route.ts"]);
  assert.deepEqual(route.map((s) => s.name), ["pill/client/app: build", "pill/scripts: compiled-in drift guard", "rust: reads pill-hub (--lib sidebar_page_smoke::)"]);
  assert.equal(
    route[2].cmd,
    ". pill/scripts/boat-rust-env.sh && cd pill && if cargo nextest --version >/dev/null 2>&1; then cargo nextest run --locked -p pill-hub --lib sidebar_page_smoke:: --no-tests=pass; else cargo test --locked -p pill-hub --lib -- sidebar_page_smoke::; fi",
  );
  assert.deepEqual(route[2].keys, ["rust:pill/Cargo.toml"]);
  // One manifest read by name: its readers' test targets and lib modules, two steps, one per crate kind.
  const perplexity = plan(["pill/plugins/integrations/perplexity/pill-plugin.json"]);
  assert.deepEqual(perplexity.map((s) => s.name).filter((n) => n.startsWith("rust:")), [
    "rust: reads pill-hub (--test integrations)",
    "rust: reads pill-hub (--lib custom_plugins:: integrations::tests::planning:: integrations::tests::tools::)",
    "rust: reads pill-plugin (--test schema_validation)",
  ]);
  assert.match(perplexity.find((s) => s.name.includes("--lib")).cmd, /cargo nextest run --locked -p pill-hub --lib custom_plugins:: integrations::tests::planning:: integrations::tests::tools:: --no-tests=pass; else cargo test --locked -p pill-hub --lib -- custom_plugins:: integrations::tests::planning:: integrations::tests::tools::; fi$/);
  // A bin reads its plugin's folder.
  assert.deepEqual(names(["pill/plugins/linq/pill-plugin.json"]).filter((n) => n.startsWith("rust:")), ["rust: reads pill-plugin (--bin pill-linq)"]);
  assert.match(plan(["pill/plugins/linq/icon.svg"]).at(-1).cmd, /cargo nextest run --locked -p pill-plugin --bin pill-linq --no-tests=pass; else cargo test --locked -p pill-plugin --bin pill-linq; fi$/);
  // pill-plugin's own fixture: pill-plugin whole (its own file), and pill-hub's readers present in the tree, alone.
  assert.deepEqual(names(["pill/crates/plugin/tests/fixtures/webhook-channel/pill-plugin.json"]), [
    "pill/scripts: compiled-in drift guard",
    "rust: clippy pill-plugin",
    "rust: tests pill-plugin",
    "rust: reads pill-hub (--test channels --test nodes)",
  ]);
  // A crate whose whole suite runs already reads no more; a C-leaf scoped one runs each target once.
  assert.deepEqual(names(["pill/crates/hub/src/lib.rs", "pill/client/app/src/route.ts"]).filter((n) => n.startsWith("rust:")), ["rust: clippy pill-hub", "rust: tests pill-hub"]);
  // (oauth_broker_cli.rs, changed here, also reads QuickBooks' manifest.)
  assert.deepEqual(names(["pill/crates/hub/tests/oauth_broker_cli.rs", "pill/crates/plugin/tests/fixtures/webhook-channel/x.json", "pill/plugins/integrations/quickbooks/pill-plugin.json"], { lane: "C-leaf" }), [
    "pill/scripts: compiled-in drift guard",
    "rust: clippy pill-hub,pill-plugin",
    "rust: tests pill-plugin",
    "rust: tests pill-hub (--test oauth_broker_cli)",
    "rust: reads pill-hub (--test channels --test nodes)",
  ]);
  // A reader gone from the tree reads nothing (catalog.ts's reader, integrations/tests/catalog.rs, is not in it here).
  assert.deepEqual(names(["pill/client/app/src/settings/integrations/catalog.ts"]).filter((n) => n.startsWith("rust:")), []);
  // viewHost.ts: its reader in the tree alone (sidebar_page_smoke.rs; sidebar_page_bridge.rs and sidebar_pages.rs are not in it here).
  assert.deepEqual(names(["pill/client/app/src/views/viewHost.ts"]), ["pill/client/app: build", "pill/scripts: compiled-in drift guard", "rust: reads pill-hub (--lib sidebar_page_smoke::)"]);
  // Not a runtime read: the app's other files plan no Rust.
  assert.deepEqual(names(["pill/client/app/src/main.ts"]), ["pill/client/app: build"]);
});

test("a RUNTIME_READS reader in a grouped test binary runs as --test <group>, listed in that group's main.rs", () => {
  const hub = "pill/crates/hub";
  const tree = {
    "pill/Cargo.toml": "[workspace]\n",
    [`${hub}/Cargo.toml`]: '[package]\nname = "pill-hub"\n',
    [`${hub}/src/lib.rs`]: "",
    [`${hub}/tests/common/mod.rs`]: "",
    [`${hub}/tests/test_inventory.rs`]: "",
    [`${hub}/tests/channels/main.rs`]: '#[path = "../common/mod.rs"]\nmod common;\n\nmod channel_send;\nmod nested;\n// mod unlisted;\n',
    [`${hub}/tests/channels/channel_send.rs`]: "",
    [`${hub}/tests/channels/unlisted.rs`]: "",
    [`${hub}/tests/channels/nested/mod.rs`]: "mod deep;\n",
    [`${hub}/tests/channels/nested/deep.rs`]: "",
    [`${hub}/tests/channels/nested/stray.rs`]: "",
  };
  const fs = fakeFs(tree);
  for (const rel of ["main.rs", "channel_send.rs", "nested/mod.rs", "nested/deep.rs"]) {
    const src = `${hub}/tests/channels/${rel}`;
    assert.equal(runtimeReadTarget(src, fs)?.test, "channels", rel);
    assert.equal(readerTargetProblem(src, fs), null, rel);
  }
  assert.match(readerTargetProblem(`${hub}/tests/channels/unlisted.rs`, fs), /`mod unlisted;` is not declared in pill\/crates\/hub\/tests\/channels\/main\.rs/);
  assert.match(readerTargetProblem(`${hub}/tests/channels/nested/stray.rs`, fs), /`mod stray;` is not declared in pill\/crates\/hub\/tests\/channels\/nested\/mod\.rs/);
  assert.match(readerTargetProblem(`${hub}/tests/common/mod.rs`, fs), /no cargo target of its own/);

  // Planned: two readers of one group are one target; on lane A, none; and a group C-leaf runs already, no more.
  const read = "pill/plugins/integrations/x/pill-plugin.json";
  const runtimeReads = [[read, [`${hub}/tests/channels/channel_send.rs`, `${hub}/tests/channels/nested/deep.rs`]]];
  const rust = (files, lane, table = runtimeReads) => planVerification(files, fs, { lane, runtimeReads: table }).filter((s) => s.name.startsWith("rust:"));
  for (const lane of ["B", "C", "C-leaf", undefined]) assert.deepEqual(rust([read], lane).map((s) => s.name), ["rust: reads pill-hub (--test channels)"], String(lane));
  assert.match(rust([read])[0].cmd, /cargo nextest run --locked -p pill-hub --test channels --no-tests=pass; else cargo test --locked -p pill-hub --test channels; fi$/);
  assert.deepEqual(rust([read], "A"), []);
  assert.deepEqual(rust([read, `${hub}/tests/channels/unlisted.rs`], "C-leaf").map((s) => s.name), ["rust: clippy pill-hub", "rust: tests pill-hub (--test channels --test test_inventory)"]);
  // A reader in tests/common/ has no target of its own: its whole crate, never nothing.
  assert.deepEqual(rust([read], "C-leaf", [[read, [`${hub}/tests/common/mod.rs`]]]).map((s) => s.name), ["rust: clippy pill-hub", "rust: tests pill-hub"]);
});

test("#33453 R1-M1 RUNTIME_READS and RUNTIME_READS_LEFT_TO_CI: well formed; runtimeReadersOf by file and folder", () => {
  assert.deepEqual(runtimeReadersOf("pill/client/app/src/sidebar-pages/frame.ts"), ["pill/crates/hub/src/sidebar_page_smoke.rs", "pill/crates/hub/tests/sidebar_page_smoke.rs"]);
  assert.ok(runtimeReadersOf("pill/crates/plugin/tests/fixtures/webhook-channel/bin/run.mjs").includes("pill/crates/hub/tests/channels/channels.rs"), "a folder entry names what is in it");
  assert.deepEqual(runtimeReadersOf("pill/client/app/src/route.tsx"), [], "an exact path is exact");
  for (const [path, srcs] of RUNTIME_READS) {
    assert.ok(!path.startsWith("/") && !path.includes(".."), path);
    assert.ok(srcs.length > 0 && srcs.every((s) => s.endsWith(".rs") && !s.includes("..")), path);
    assert.ok(!compiledInBy(path).length || srcs.every((s) => !compiledInBy(path).some((dir) => s.startsWith(`${dir}/`))), `${path}: COMPILED_IN_ELSEWHERE plans its readers' crate whole already`);
  }
  assert.equal(new Set(RUNTIME_READS.map(([p]) => p)).size, RUNTIME_READS.length, "one entry per path");
  for (const [path, readers, why] of RUNTIME_READS_LEFT_TO_CI) {
    assert.ok(!path.endsWith("/"), `${path}: only the path as read`);
    assert.ok(readers === "*" || (readers.length > 0 && readers.every((s) => s.endsWith(".rs"))), path);
    assert.ok(why.length > 10, path);
  }
});

test("a built-in's manifest change plans the tests that name it, lane A aside; one only mcp_triggers_w3b.rs or _w3c.rs names is left to CI", () => {
  const fs = checkoutFs();
  if (!fs.exists("pill/crates/hub/Cargo.toml")) return; // not run from a pill checkout
  const rust = (file, lane) => planVerification([file], fs, { lane }).filter((s) => s.name.startsWith("rust: ")).map((s) => `${s.name} ${s.cmd}`).join("\n");
  const named = [
    ["integrations/fal-ai", ["fal_ai_integration", "mcp_triggers_w3a"]],
    ["integrations/nextcloud-files", ["nextcloud_files_integration"]],
    ["integrations/zizmor", ["int1_cyber_builtins", "tier_runtime"]],
    ["integrations/gleif", ["legal_global"]],
    ["integrations/pandoc", ["files::", "--test integrations", "schema_validation", "whitespace_flag_bypass"]],
    ["integrations/mustang", ["response_file_expansion", "schema_validation"]],
    ["telegram", ["channel_check::", "channels::", "manifest::", "--test telegram"]],
    ["whatsapp", ["channel_check::", "channels::", "manifest::", "--test whatsapp"]],
  ];
  for (const [folder, readers] of named) {
    const file = `pill/plugins/${folder}/pill-plugin.json`;
    for (const lane of ["B", "C", "C-leaf"]) for (const reader of readers) assert.ok(rust(file, lane).includes(reader), `${folder}, lane ${lane}: ${reader}`);
    assert.equal(rust(file, "A"), "", `${folder}, lane A compiles no Rust`);
  }
  // Sendblue's manifest plans pill-plugin whole (COMPILED_IN_ELSEWHERE); the rest of its folder, the tests that open it.
  for (const name of ["conformance", "host", "schema", "sendblue"]) assert.match(rust("pill/plugins/sendblue/icon.svg", "C-leaf"), new RegExp(`--test ${name}\\b`), name);
  assert.deepEqual(runtimeReadersOf("pill/plugins/integrations/trello/pill-plugin.json"), [], "only mcp_triggers_w3b.rs names it");
});

test("#32818 M2 Step 4 a #[path] module from another crate plans that crate: pill-record's tests/common/ is in pill-hub's upgrade_rollback_live_state.rs", () => {
  assert.deepEqual(compiledInBy("pill/crates/record/tests/common/mod.rs"), ["pill/crates/hub"]);
  const fs = fakeFs({
    "pill/Cargo.toml": "[workspace]\n",
    "pill/crates/hub/Cargo.toml": '[package]\nname = "pill-hub"\n',
    "pill/crates/record/Cargo.toml": '[package]\nname = "pill-record"\n',
    "pill/crates/record/tests/common/mod.rs": "",
  });
  for (const lane of [undefined, "A", "C", "C-leaf"]) {
    const names = planVerification(["pill/crates/record/tests/common/mod.rs"], fs, { lane }).map((s) => s.name);
    // Never scoped to test targets: a tests/common/ file is no target of its own, in either crate.
    assert.deepEqual(names, ["rust: clippy pill-hub,pill-record", "rust: tests pill-hub,pill-record"], String(lane));
  }
});

test("#32818 M2 Step 4 a .rs or Cargo.toml change (or a file COMPILED_IN_ELSEWHERE names) plans COMPILED_IN_GUARD on its own", () => {
  const fs = fakeFs({
    "pill/Cargo.toml": "[workspace]\n",
    "pill/crates/hub/Cargo.toml": '[package]\nname = "pill-hub"\n',
    "pill/crates/gateway/Cargo.toml": '[package]\nname = "pill-gateway"\n',
    "pill/scripts/tests/pill-merge-train.test.mjs": "",
    "pill/scripts/tests/green-main-watch.test.mjs": "",
  });
  const plan = (files, opts) => planVerification(files, fs, opts);
  const guard = (files, opts) => plan(files, opts).filter((s) => s.keys.includes("scripts:compiled-in"));
  // The reviewer's probe: a new include_str! in pill-gateway's src/ plans the guard beside its Rust, on every lane.
  for (const lane of [undefined, "A", "C", "C-leaf"]) {
    assert.deepEqual(plan(["pill/crates/gateway/src/lib.rs"], { lane }).map((s) => s.name), ["pill/scripts: compiled-in drift guard", "rust: clippy pill-gateway", "rust: tests pill-gateway"], String(lane));
  }
  const [step] = guard(["pill/crates/gateway/src/lib.rs"]);
  assert.deepEqual(step, {
    name: "pill/scripts: compiled-in drift guard",
    cwd: ".",
    cmd: `node --test --test-name-pattern='${COMPILED_IN_GUARD.pattern}' ${COMPILED_IN_GUARD.test}`,
    keys: ["scripts:compiled-in"],
  });
  // Its pattern names this file's guard test, and only it.
  assert.equal(COMPILED_IN_GUARD.test, "pill/scripts/tests/pill-merge-train.test.mjs");
  assert.match(GUARD_TITLE, new RegExp(COMPILED_IN_GUARD.pattern), "and only it: the #33453 M1 self-check");
  // A crate's Cargo.toml, the workspace's, a build.rs, a deleted .rs, a file the table names: all plan it.
  for (const f of ["pill/crates/hub/Cargo.toml", "pill/Cargo.toml", "pill/crates/hub/build.rs", "pill/crates/hub/tests/gone.rs", "pill/harnesses/codex.json"]) {
    assert.equal(guard([f]).length, 1, f);
  }
  // Nothing that cannot add an include: Cargo.lock, docs, client code, a manifest the table does not name.
  for (const f of ["pill/Cargo.lock", "pill/crates/hub/README.md", "pill/client/app/src/main.ts", "pill/plugins/integrations/int-x/pill-plugin.json"]) {
    assert.deepEqual(guard([f]), [], f);
  }
  // Once, however many files; and not beside the scripts' node tests, which run it already.
  assert.equal(guard(["pill/crates/hub/src/a.rs", "pill/crates/gateway/src/b.rs", "pill/crates/hub/Cargo.toml"]).length, 1);
  const withScripts = plan(["pill/crates/hub/src/a.rs", "pill/scripts/pill-merge-train.mjs"]);
  assert.deepEqual(withScripts.filter((s) => s.keys.includes("scripts:compiled-in")), []);
  assert.ok(withScripts.some((s) => s.name === "pill/scripts: node tests" && s.cmd.includes("pill-merge-train.test.mjs")));
  // A tree without the merge train's tests: no step to plan.
  const bare = fakeFs({ "pill/Cargo.toml": "[workspace]\n", "pill/crates/hub/Cargo.toml": '[package]\nname = "pill-hub"\n' });
  assert.deepEqual(planVerification(["pill/crates/hub/src/a.rs"], bare).map((s) => s.name), ["rust: clippy pill-hub", "rust: tests pill-hub"]);
});

// A tear-hosts as the tree's: its own workspace, linking pill-proto and pill-files by path, and pill-platform
// through pill-files. Its lock names path crates without a `source`, registry and git ones with one.
const TEAR_HOSTS_TREE = {
  "pill/Cargo.toml": "[workspace]\n",
  "pill/crates/proto/Cargo.toml": '[package]\nname = "pill-proto"\n',
  "pill/crates/files/Cargo.toml": '[package]\nname = "pill-files"\n\n[dependencies]\npill-platform = { path = "../platform" }\n',
  "pill/crates/platform/Cargo.toml": '[package]\nname = "pill-platform"\n',
  "pill/crates/sync/Cargo.toml": '[package]\nname = "pill-sync"\n',
  "pill/crates/hub/Cargo.toml": '[package]\nname = "pill-hub"\n',
  "pill/tear-hosts/Cargo.toml": '[package]\nname = "pill-tear-hosts"\n\n[workspace]\n\n[dependencies]\npill-proto = { path = "../crates/proto" }\npill-files = { path = "../crates/files" }\n',
  "pill/tear-hosts/Cargo.lock": [
    "version = 4\n",
    '[[package]]\nname = "pill-files"\nversion = "0.1.0"\ndependencies = [\n "pill-platform",\n "pill-proto",\n]\n',
    '[[package]]\nname = "pill-platform"\nversion = "0.1.0"\n',
    '[[package]]\nname = "pill-proto"\nversion = "0.1.0"\ndependencies = [\n "serde",\n]\n',
    '[[package]]\nname = "pill-tear-hosts"\nversion = "0.1.0"\n',
    '[[package]]\nname = "serde"\nversion = "1.0.229"\nsource = "registry+https://github.com/rust-lang/crates.io-index"\nchecksum = "00"\n',
    '[[package]]\nname = "tear-host"\nversion = "0.4.0"\nsource = "git+https://github.com/anomalyco/tear?rev=58#58"\n',
  ].join("\n"),
};

test("#54668 a change to a crate pill/tear-hosts links by path plans its cargo check; its own change plans just its clippy and tests", () => {
  const fs = fakeFs(TEAR_HOSTS_TREE);
  const check = `rust: cargo check ${TEAR_HOSTS_WORKSPACE}`;
  const names = (files, lane) => planVerification(files, fs, { lane }).map((s) => s.name);
  const own = (crates) => [`rust: clippy ${crates}`, `rust: tests ${crates}`];

  assert.deepEqual(lockedPathCrates(TEAR_HOSTS_WORKSPACE, fs), ["pill-files", "pill-platform", "pill-proto", "pill-tear-hosts"], "no registry or git crate");
  for (const lane of [undefined, "B", "C", "C-leaf"]) {
    assert.deepEqual(names(["pill/crates/proto/src/wire.rs"], lane), [check, ...own("pill-proto")], `direct, lane ${lane}`);
    assert.deepEqual(names(["pill/crates/platform/src/lib.rs"], lane), [check, ...own("pill-platform")], `transitive, lane ${lane}`);
    assert.deepEqual(names(["pill/crates/sync/src/link.rs", "pill/crates/hub/src/board.rs"], lane), own("pill-hub,pill-sync"), `unrelated, lane ${lane}`);
  }
  // One step however many crates; run from its own folder, as every Rust step, and overlapping tear-hosts' own changes.
  const steps = planVerification(["pill/crates/proto/src/wire.rs", "pill/crates/files/src/lib.rs", "pill/crates/sync/src/link.rs"], fs, { lane: "C" }).filter((s) => s.name === check);
  assert.deepEqual(steps, [{ name: check, cwd: ".", cmd: "cd pill/tear-hosts && cargo check --locked --workspace --all-targets", keys: [`rust:${TEAR_HOSTS_WORKSPACE}`] }]);
  // A file compiled into such a crate from outside it (pill-proto's prices) counts as its change.
  assert.ok(names(["pill/providers/prices.json"], "C").includes(check));
  // The manifest its crates inherit versions from: its lock can go stale. pill/'s own lock is not its.
  assert.deepEqual(names(["pill/Cargo.toml"], "C"), ["rust: cargo check pill/Cargo.toml", check]);
  assert.deepEqual(names(["pill/Cargo.lock"], "C"), ["rust: cargo check pill/Cargo.toml"]);

  // Its own change: clippy and tests as before, never the check too, an upstream crate changed beside it or not.
  for (const file of ["pill/tear-hosts/src/main.rs", "pill/tear-hosts/Cargo.toml", "pill/tear-hosts/Cargo.lock"]) {
    assert.deepEqual(names([file], "C"), own("pill-tear-hosts"), file);
  }
  assert.deepEqual(names(["pill/crates/proto/src/wire.rs", "pill/tear-hosts/src/main.rs"], "C").sort(), [...own("pill-proto"), ...own("pill-tear-hosts")].sort());
  // pill-hub's ask source is compiled into tear-hosts (COMPILED_IN_ELSEWHERE): its clippy and tests, so no check.
  assert.ok(!names(["pill/crates/hub/src/asks.rs"], "C").includes(check));

  // Lane A compiles no Rust for it.
  for (const file of ["pill/crates/proto/src/wire.rs", "pill/providers/prices.json", "pill/Cargo.toml"]) assert.ok(!names([file], "A").includes(check), file);
  // A tree without tear-hosts plans no check of it.
  const { [TEAR_HOSTS_WORKSPACE]: _manifest, ...gone } = TEAR_HOSTS_TREE;
  assert.deepEqual(planVerification(["pill/crates/proto/src/wire.rs", "pill/Cargo.toml"], fakeFs(gone)).map((s) => s.name), ["rust: cargo check pill/Cargo.toml", ...own("pill-proto")]);
  // One with its manifest but no lock names no path crates, so a crate's change plans none; a change to the
  // manifest they inherit from still does, and its --locked then fails on the missing lock.
  const { "pill/tear-hosts/Cargo.lock": _lock, ...unlocked } = TEAR_HOSTS_TREE;
  assert.deepEqual(lockedPathCrates(TEAR_HOSTS_WORKSPACE, fakeFs(unlocked)), []);
  assert.deepEqual(planVerification(["pill/crates/proto/src/wire.rs"], fakeFs(unlocked), { lane: "C" }).map((s) => s.name), own("pill-proto"));
  const loud = planVerification(["pill/Cargo.toml"], fakeFs(unlocked), { lane: "C" });
  assert.deepEqual(loud.map((s) => s.name), ["rust: cargo check pill/Cargo.toml", check]);
  assert.match(loud[1].cmd, /cargo check --locked /);
});

// pill-node and the desktop shell as the tree's: pill-node links pill-proto and its own vm/wire (a member of its
// workspace), and the root workspace's zeron-engine; the shell links pill-release, and pill-proto through it.
const lockOf = (...names) => ["version = 4\n", ...names.map((n) => `[[package]]\nname = "${n}"\nversion = "0.1.0"\n`), '[[package]]\nname = "serde"\nversion = "1.0.229"\nsource = "registry+https://github.com/rust-lang/crates.io-index"\n'].join("\n");
const SEPARATE_TREE = {
  "Cargo.toml": "[workspace]\n",
  "crates/engine/Cargo.toml": '[package]\nname = "zeron-engine"\n',
  "crates/voice/Cargo.toml": '[package]\nname = "zeron-voice"\n',
  "pill/Cargo.toml": "[workspace]\n",
  "pill/crates/proto/Cargo.toml": '[package]\nname = "pill-proto"\n',
  "pill/crates/release/Cargo.toml": '[package]\nname = "pill-release"\n',
  "pill/crates/hub/Cargo.toml": '[package]\nname = "pill-hub"\n',
  "pill/crates/node/Cargo.toml": '[workspace]\n\n[package]\nname = "pill-node"\n',
  "pill/crates/node/Cargo.lock": lockOf("pill-node", "pill-proto", "pill-vm-wire", "zeron-engine"),
  "pill/crates/node/vm/wire/Cargo.toml": '[package]\nname = "pill-vm-wire"\n',
  "pill/desktop/Cargo.toml": '[workspace]\n\n[package]\nname = "pill-desktop"\n',
  "pill/desktop/Cargo.lock": lockOf("pill-desktop", "pill-proto", "pill-release"),
  "pill/desktop/scripts/placeholders.sh": "",
};

test("#54823 a change to a crate pill-node or the desktop shell links by path plans its cargo check, off lane A, unless the clippy planned in its workspace covers it", () => {
  const fs = fakeFs(SEPARATE_TREE);
  const node = `rust: cargo check ${NODE_WORKSPACE}`;
  const desktop = `rust: cargo check ${DESKTOP_WORKSPACE}`;
  const names = (files, lane = "C") => planVerification(files, fs, { lane }).map((s) => s.name);
  const own = (crate) => [`rust: clippy ${crate}`, `rust: tests ${crate}`];

  for (const lane of [undefined, "B", "C", "C-leaf"]) {
    assert.deepEqual(names(["pill/crates/proto/src/wiki.rs"], lane), [node, desktop, ...own("pill-proto")], `both, lane ${lane}`);
    assert.deepEqual(names(["pill/crates/release/src/lib.rs"], lane), [desktop, ...own("pill-release")], `desktop alone, lane ${lane}`);
    assert.deepEqual(names(["crates/engine/src/lib.rs"], lane), [node, ...own("zeron-engine")], `the root workspace's crate, lane ${lane}`);
    assert.deepEqual(names(["pill/crates/hub/src/board.rs", "crates/voice/src/lib.rs"], lane), [...own("pill-hub"), ...own("zeron-voice")], `unrelated, lane ${lane}`);
  }
  // Each from its own folder, the shell's placeholders first, and keyed as its own changes are.
  const step = (name) => planVerification(["pill/crates/proto/src/wiki.rs"], fs, { lane: "C" }).find((s) => s.name === name);
  assert.deepEqual(step(node), { name: node, cwd: ".", cmd: "cd pill/crates/node && cargo check --locked --workspace --all-targets", keys: [`rust:${NODE_WORKSPACE}`] });
  assert.deepEqual(step(desktop), { name: desktop, cwd: ".", cmd: "bash pill/desktop/scripts/placeholders.sh && cd pill/desktop && cargo check --locked --workspace --all-targets", keys: [`rust:${DESKTOP_WORKSPACE}`] });

  // The manifests their crates inherit from: the root one is pill-node's alone. Another workspace's lock is not theirs.
  assert.deepEqual(names(["pill/Cargo.toml"]), ["rust: cargo check pill/Cargo.toml", node, desktop]);
  assert.deepEqual(names(["Cargo.toml"]), ["rust: cargo check Cargo.toml", node]);
  assert.deepEqual(names(["pill/Cargo.lock", "Cargo.lock"]), ["rust: cargo check pill/Cargo.toml", "rust: cargo check Cargo.toml"]);

  // Its own package's change: clippy and tests, no check too (vm/wire, pill-node's other member here, links neither crate).
  assert.deepEqual(names(["pill/crates/node/src/main.rs", "crates/engine/src/lib.rs"]), [...own("pill-node"), ...own("zeron-engine")]);
  assert.deepEqual(names(["pill/desktop/src/main.rs", "pill/crates/release/src/lib.rs"]), [...own("pill-desktop"), ...own("pill-release")]);
  // Another member of pill-node's workspace: its `-p` clippy does not compile pill-node, so the check stays.
  assert.deepEqual(names(["pill/crates/node/vm/wire/src/lib.rs"]), [node, ...own("pill-vm-wire")]);
  // Both changed: every member of this tree's workspace (it has no vm/guest) has its own clippy, so no check.
  assert.deepEqual(names(["pill/crates/node/vm/wire/src/lib.rs", "pill/crates/node/src/main.rs"]), own("pill-node,pill-vm-wire"));

  // Lane A compiles no Rust for them.
  for (const file of ["pill/crates/proto/src/wiki.rs", "pill/Cargo.toml", "Cargo.toml"]) {
    for (const check of [node, desktop]) assert.ok(!names([file], "A").includes(check), `${file}: ${check}`);
  }
  // Main moving under a batch re-verifies it when either side changes what the other checks.
  const batch = planVerification(["pill/crates/proto/src/wiki.rs"], fs, { lane: "C" });
  assert.equal(reverifyOverlap(batch, planVerification(["pill/crates/node/src/main.rs"], fs, { lane: "B" })), `rust:${NODE_WORKSPACE}`);
});

// pill-node's workspace with both its other members, and the links between them in its lock: vm/guest links vm/wire
// and pill-files (so pill-platform, through it), both link pill-proto, and only pill-node links zeron-engine.
const lockWith = (links) => ["version = 4\n", ...Object.entries(links).map(([n, deps]) => `[[package]]\nname = "${n}"\nversion = "0.1.0"\n${deps.length ? `dependencies = [\n${deps.map((d) => ` "${d}",\n`).join("")}]\n` : ""}`)].join("\n");
const NODE_LINKS = {
  "pill-files": ["pill-platform"],
  "pill-node": ["pill-proto", "pill-vm-guest", "pill-vm-wire", "zeron-engine"],
  "pill-platform": [],
  "pill-proto": ["serde 1.0.229"],
  "pill-vm-guest": ["pill-files", "pill-proto 0.1.0", "pill-vm-wire"],
  "pill-vm-wire": ["pill-proto"],
  "zeron-engine": [],
};
const MEMBERS_TREE = {
  ...SEPARATE_TREE,
  "pill/crates/files/Cargo.toml": '[package]\nname = "pill-files"\n',
  "pill/crates/platform/Cargo.toml": '[package]\nname = "pill-platform"\n',
  "pill/crates/node/Cargo.lock": lockWith(NODE_LINKS),
  "pill/crates/node/src/main.rs": "",
  "pill/crates/node/vm/guest/Cargo.toml": '[package]\nname = "pill-vm-guest"\n',
  "pill/crates/node/vm/krun/Cargo.toml": '[workspace]\n\n[package]\nname = "pill-vm-krun"\n',
  "pill/crates/node/vm/krun/krunfw/Cargo.toml": '[workspace]\n\n[package]\nname = "pill-krunfw"\n',
  // Under a nested workspace, but no workspace of its own: still not a member of pill-node's.
  "pill/crates/node/vm/krun/helper/Cargo.toml": '[package]\nname = "krun-helper"\n',
  "pill/crates/node/target/package/x/Cargo.toml": '[package]\nname = "in-target"\n',
  "pill/crates/node/node_modules/y/Cargo.toml": '[package]\nname = "in-node-modules"\n',
  "pill/crates/node/.cache/z/Cargo.toml": '[package]\nname = "in-dot-folder"\n',
};

test("#55424 workspaceMembers and lockedReach: a workspace's own packages, and what they link through its lock", () => {
  const fs = fakeFs(MEMBERS_TREE);
  assert.deepEqual(workspaceMembers(NODE_WORKSPACE, fs), ["pill-node", "pill-vm-guest", "pill-vm-wire"], "no nested workspace's, nor a skipped folder's");
  assert.deepEqual(workspaceMembers(DESKTOP_WORKSPACE, fs), ["pill-desktop"]);
  assert.deepEqual(workspaceMembers("Cargo.toml", fakeFs({ "Cargo.toml": "[workspace]\n", "crates/a/Cargo.toml": '[package]\nname = "a"\n', "pill/Cargo.toml": "[workspace]\n", "pill/crates/b/Cargo.toml": '[package]\nname = "b"\n' })), ["a"], "a virtual workspace at the root");

  assert.deepEqual(lockedReach(NODE_WORKSPACE, ["pill-vm-wire"], fs), ["pill-proto", "serde"]);
  assert.deepEqual(lockedReach(NODE_WORKSPACE, ["pill-vm-guest"], fs), ["pill-files", "pill-platform", "pill-proto", "pill-vm-wire", "serde"], "through others, versions dropped");
  assert.deepEqual(lockedReach(NODE_WORKSPACE, [], fs), []);
  assert.deepEqual(lockedReach(NODE_WORKSPACE, ["not-in-it"], fs), []);
  assert.deepEqual(lockedReach(TEAR_HOSTS_WORKSPACE, ["pill-tear-hosts"], fs), [], "no lock");
  // Several versions of one crate count as one, and a cycle (a dev-dependency back) ends.
  const twice = { "w/Cargo.lock": `${lockWith({ a: ["b 1.0.0"], b: ["a", "c"], c: [] })}\n[[package]]\nname = "b"\nversion = "2.0.0"\ndependencies = [\n "d 1.0.0 (registry+https://example.com/index)",\n]\n` };
  assert.deepEqual(lockedReach("w/Cargo.toml", ["a"], fakeFs(twice)), ["a", "b", "c", "d"]);
});

test("#55424 pill-node's own change keeps its workspace's check while a member not planned links a touched crate", () => {
  const node = `rust: cargo check ${NODE_WORKSPACE}`;
  const NODE = "pill/crates/node/src/main.rs";
  const WIRE = "pill/crates/node/vm/wire/src/lib.rs";
  const GUEST = "pill/crates/node/vm/guest/src/main.rs";
  const PROTO = "pill/crates/proto/src/wiki.rs";
  const ENGINE = "crates/engine/src/lib.rs";
  const planned = (files, tree = MEMBERS_TREE, lane = "C") => planVerification(files, fakeFs(tree), { lane }).filter((s) => s.name === node).length;

  for (const lane of [undefined, "B", "C", "C-leaf"]) {
    for (const [files, want, why] of [
      [[NODE], 0, "alone"],
      [[NODE, ENGINE], 0, "vm/guest and vm/wire do not link zeron-engine"],
      [[NODE, PROTO], 1, "both link pill-proto"],
      [[NODE, WIRE], 1, "vm/guest links vm/wire"],
      [[NODE, GUEST], 0, "vm/wire does not link vm/guest"],
      [[NODE, GUEST, PROTO], 1, "vm/wire is left out"],
      [[NODE, "pill/crates/platform/src/lib.rs"], 1, "vm/guest links it through pill-files"],
      [[NODE, WIRE, "pill/crates/platform/src/lib.rs"], 1, "as above, vm/wire planned"],
      [[NODE, GUEST, "pill/crates/platform/src/lib.rs"], 0, "vm/wire does not"],
      [[NODE, "pill/Cargo.toml"], 1, "both link pill-proto, of that workspace"],
      [[NODE, "Cargo.toml"], 0, "neither links a crate of the root's workspace"],
      [[NODE, "Cargo.toml", "pill/Cargo.toml"], 1, "one of the two reaches them"],
      [[NODE, WIRE, GUEST, PROTO], 0, "every member planned"],
      [[NODE, WIRE, GUEST, "pill/Cargo.toml"], 0, "every member planned, an inherited manifest"],
      // pill-node itself not planned: the whole lock decides, whichever members are.
      [[WIRE], 1, "pill-node links vm/wire"],
      [[WIRE, GUEST, ENGINE], 1, "pill-node links zeron-engine"],
      [[WIRE, "Cargo.toml"], 1, "pill-node links the root workspace's crates"],
    ]) assert.equal(planned(files, MEMBERS_TREE, lane), want, `${files.join(" + ")}, lane ${lane}: ${why}`);
  }
  assert.equal(planned([NODE, PROTO], MEMBERS_TREE, "A"), 0, "lane A compiles no Rust for it");

  // The root Cargo.toml reaches a member left out that links a crate of its workspace, itself or through others.
  for (const via of ["pill-vm-guest", "pill-platform"]) {
    const linked = { ...MEMBERS_TREE, "pill/crates/node/Cargo.lock": lockWith({ ...NODE_LINKS, [via]: [...NODE_LINKS[via], "zeron-engine"] }) };
    assert.equal(planned([NODE, "Cargo.toml"], linked), 1, via);
    assert.equal(planned([NODE, GUEST, "Cargo.toml"], linked), 0, "vm/wire does not link it");
  }
  // No lock to tell by: a changed manifest is taken to reach them, and --locked fails on the missing lock.
  const { "pill/crates/node/Cargo.lock": _lock, ...unlocked } = MEMBERS_TREE;
  assert.equal(planned([NODE, "Cargo.toml"], unlocked), 1);
  assert.equal(planned([NODE, WIRE, GUEST, "Cargo.toml"], unlocked), 0, "every member planned");

  // An inherited workspace's crates come from its own lock, with no walk of its folders; only without one are they listed.
  const PILL_LOCK = "pill/Cargo.lock";
  const locked = { ...MEMBERS_TREE, [PILL_LOCK]: lockOf("pill-files", "pill-hub", "pill-platform", "pill-proto"), "Cargo.lock": lockOf("zeron-engine", "zeron-voice") };
  const listed = (files, tree) => {
    const fs = fakeFs(tree);
    const dirs = [];
    const steps = planVerification(files, { ...fs, listDir: (p) => (dirs.push(p), fs.listDir(p)) }, { lane: "C" }).map((s) => s.name);
    return { steps, outside: dirs.filter((d) => d !== "pill/crates/node" && !d.startsWith("pill/crates/node/")) };
  };
  for (const [manifest, want] of [["pill/Cargo.toml", 1], ["Cargo.toml", 0]]) {
    const byLock = listed([NODE, manifest], locked);
    const byWalk = listed([NODE, manifest], MEMBERS_TREE);
    assert.equal(byLock.steps.filter((n) => n === node).length, want, `${manifest}, by its lock`);
    assert.deepEqual(byLock.steps, byWalk.steps, `${manifest}: the same plan either way`);
    assert.deepEqual(byLock.outside, [], `${manifest}: nothing listed outside pill-node's folder`);
    assert.ok(byWalk.outside.length > 0, `${manifest}: with no lock, its folders are listed`);
  }
  // The lock decides where there is one: here it names no crate that vm/guest or vm/wire links.
  assert.equal(planned([NODE, "pill/Cargo.toml"], { ...locked, [PILL_LOCK]: lockOf("pill-hub") }), 0);

  // A virtual workspace has no package of its own: its members decide.
  const virtual = { ...MEMBERS_TREE, [NODE_WORKSPACE]: "[workspace]\n" };
  assert.equal(planned([PROTO], virtual), 1);
  assert.equal(planned([ENGINE], virtual), 0);
  assert.equal(planned([WIRE, GUEST, PROTO], virtual), 0);
  assert.equal(planned(["pill/Cargo.toml"], virtual), 1);
  assert.equal(planned(["Cargo.toml"], virtual), 0);

  // One package, its own: its clippy covers the workspace, an upstream crate or an inherited manifest changed or not.
  const tears = { ...MEMBERS_TREE, ...TEAR_HOSTS_TREE };
  for (const [manifest, file] of [[DESKTOP_WORKSPACE, "pill/desktop/src/main.rs"], [TEAR_HOSTS_WORKSPACE, "pill/tear-hosts/src/main.rs"]]) {
    for (const other of [PROTO, "pill/Cargo.toml"]) {
      const names = (files) => planVerification(files, fakeFs(tears), { lane: "C" }).map((s) => s.name);
      assert.ok(names([other]).includes(`rust: cargo check ${manifest}`), `${manifest}: ${other}`);
      assert.ok(!names([file, other]).includes(`rust: cargo check ${manifest}`), `${file} + ${other}`);
    }
  }
});

test("#55615 a workspace root's own Cargo.toml or Cargo.lock checks its other members, unless each is planned", () => {
  const WIRE = "pill/crates/node/vm/wire/src/lib.rs";
  const GUEST = "pill/crates/node/vm/guest/src/main.rs";
  const tree = { ...MEMBERS_TREE, ...TEAR_HOSTS_TREE };
  const rust = (files, lane, over = tree) => planVerification(files, fakeFs(over), { lane }).map((s) => s.name).filter((n) => n.startsWith("rust: "));
  const steps = (names) => [`rust: clippy ${names}`, `rust: tests ${names}`];
  const check = (ws) => `rust: cargo check ${ws}`;

  // Lane A too: it plans pill-node's clippy and tests for these files, so the check goes beside them.
  for (const lane of [undefined, "A", "B", "C", "C-leaf"]) {
    for (const own of [NODE_WORKSPACE, "pill/crates/node/Cargo.lock"]) {
      const at = `${own}, lane ${lane}`;
      assert.deepEqual(rust([own], lane), [check(NODE_WORKSPACE), ...steps("pill-node")], at);
      assert.deepEqual(rust([own, WIRE], lane), [check(NODE_WORKSPACE), ...steps("pill-node,pill-vm-wire")], `${at}: vm/guest left out`);
      assert.deepEqual(rust([own, WIRE, GUEST], lane), steps("pill-node,pill-vm-guest,pill-vm-wire"), `${at}: every member planned`);
    }
    // One package: its own clippy and tests are the whole workspace.
    for (const [ws, name] of [[DESKTOP_WORKSPACE, "pill-desktop"], [TEAR_HOSTS_WORKSPACE, "pill-tear-hosts"]]) {
      for (const own of [ws, ws.replace("Cargo.toml", "Cargo.lock")]) assert.deepEqual(rust([own], lane), steps(name), `${own}, lane ${lane}`);
    }
  }
  // A member's own manifest is not its workspace's root: the links decide (pill-node, planned, leaves out vm/wire, which does not link vm/guest).
  assert.deepEqual(rust(["pill/crates/node/src/main.rs", "pill/crates/node/vm/guest/Cargo.toml"], "C"), steps("pill-node,pill-vm-guest"));
  // Any such workspace, not only SEPARATE_WORKSPACES; and a lone package's manifest, with no [workspace], is none.
  const other = {
    "w/Cargo.toml": '[workspace]\nmembers = ["b"]\n\n[package]\nname = "a"\n',
    "w/b/Cargo.toml": '[package]\nname = "b"\n',
    "lone/Cargo.toml": '[package]\nname = "lone"\n',
    "lone/sub/Cargo.toml": '[package]\nname = "sub"\n',
  };
  assert.deepEqual(rust(["w/Cargo.lock"], "C", other), [check("w/Cargo.toml"), ...steps("a")]);
  assert.deepEqual(rust(["lone/Cargo.toml"], "C", other), steps("lone"));
});

test("#55424 workspacesUnder: two folders down, and SEPARATE_WORKSPACES at any depth", () => {
  const PDF_WASM = "pill/crates/pdf-wasm/Cargo.toml";
  const tree = { ...MEMBERS_TREE, ...TEAR_HOSTS_TREE, [PDF_WASM]: '[workspace]\n\n[package]\nname = "pill-pdf-wasm"\n' };
  const fs = fakeFs(tree);
  assert.deepEqual(workspacesUnder(".", fs), ["Cargo.toml", "pill/Cargo.toml", NODE_WORKSPACE, DESKTOP_WORKSPACE, TEAR_HOSTS_WORKSPACE], "neither pdf-wasm nor vm/krun");
  assert.deepEqual(workspacesUnder("pill", fs), ["pill/Cargo.toml", NODE_WORKSPACE, PDF_WASM, DESKTOP_WORKSPACE, TEAR_HOSTS_WORKSPACE], "pill-node once");
  assert.deepEqual(workspacesUnder("crates", fs), []);
  assert.deepEqual(workspacesUnder("pill/crates/no", fs), [], "a folder's name, not a prefix of one");
  // Gone, or a member of another workspace now: not one to check.
  const { [NODE_WORKSPACE]: _node, ...gone } = tree;
  assert.ok(!workspacesUnder(".", fakeFs(gone)).includes(NODE_WORKSPACE));
  assert.ok(!workspacesUnder(".", fakeFs({ ...tree, [NODE_WORKSPACE]: '[package]\nname = "pill-node"\n' })).includes(NODE_WORKSPACE));

  const checks = (file) => planVerification([file], fs, { lane: "C" }).map((s) => s.name).filter((n) => n.startsWith("rust: cargo check ")).map((n) => n.slice("rust: cargo check ".length));
  for (const file of ["rust-toolchain.toml", ".cargo/config.toml"]) assert.deepEqual(checks(file), workspacesUnder(".", fs), file);
  assert.deepEqual(checks("pill/rust-toolchain"), workspacesUnder("pill", fs));
  assert.deepEqual(checks("crates/rust-toolchain.toml"), []);
});

/** The repository this test is in, as planVerification reads it. */
const checkoutFs = () => treeFs(resolve(dirname(fileURLToPath(import.meta.url)), "../../.."));

/** `fs` with the folder `dir` deleted. */
const withoutDir = (fs, dir) => {
  const gone = (p) => p === dir || p.startsWith(`${dir}/`);
  return {
    exists: (p) => !gone(p) && fs.exists(p),
    readText: (p) => (gone(p) ? null : fs.readText(p)),
    readJson: (p) => (gone(p) ? null : fs.readJson(p)),
    listDir: (p) => (gone(p) ? [] : fs.listDir(p).filter((n) => !gone(p === "." ? n : `${p}/${n}`))),
  };
};

/** The drift guard over `fs`; the workspaces it checked. One a branch deleted is passed over, the rest still checked. */
function assertSeparateWorkspaces(fs) {
  const checked = [];
  if (!fs.exists("pill/Cargo.toml")) return checked; // not run from a pill checkout
  for (const { manifest, inherits } of SEPARATE_WORKSPACES) {
    if (!fs.exists(manifest)) continue;
    const check = `rust: cargo check ${manifest}`;
    const plans = (file) => planVerification([file], fs, { lane: "C" }).some((s) => s.name === check);
    const locked = lockedPathCrates(manifest, fs);
    const own = packageName(fs.readText(manifest));
    assert.ok(locked.includes(own), `${own} is not in ${manifest}'s lock`);
    // Its path dependencies outside its own folder. No count or name of them: removing one must not turn main red.
    const deps = [...fs.readText(manifest).matchAll(/^[\w-]+\s*=\s*\{[^}\n]*\bpath\s*=\s*"(\.\.\/[^"]+)"/gm)].map((m) => join(dirname(manifest), m[1]));
    assert.ok(deps.length > 0, `${manifest}: no path dependency found`);
    for (const dir of deps) {
      const name = packageName(fs.readText(`${dir}/Cargo.toml`));
      assert.ok(locked.includes(name), `${name} is not a path crate of ${manifest}'s lock`);
      assert.ok(plans(`${dir}/src/lib.rs`), `${dir}: ${check}`);
    }
    for (const file of inherits) assert.ok(plans(file), `${file}: ${check}`);
    checked.push(manifest);
  }
  // The transitive case (through pill-files), from the lock alone.
  if (fs.exists(TEAR_HOSTS_WORKSPACE) && lockedPathCrates(TEAR_HOSTS_WORKSPACE, fs).includes("pill-platform")) {
    assert.ok(planVerification(["pill/crates/platform/src/lib.rs"], fs, { lane: "C" }).some((s) => s.name === `rust: cargo check ${TEAR_HOSTS_WORKSPACE}`));
  }
  return checked;
}

test("#54668 #54823 drift guard: every path dependency of the tree's separate workspaces is in their lock's path crates, and a change to each plans their check", () => {
  const fs = checkoutFs();
  assert.deepEqual(assertSeparateWorkspaces(fs), fs.exists("pill/Cargo.toml") ? SEPARATE_WORKSPACES.map((w) => w.manifest).filter((m) => fs.exists(m)) : []);
});

test("#55424 the drift guard passes over a separate workspace a branch deleted, and still checks the others", () => {
  const fs = checkoutFs();
  const all = assertSeparateWorkspaces(fs);
  for (const { manifest } of SEPARATE_WORKSPACES) {
    assert.deepEqual(assertSeparateWorkspaces(withoutDir(fs, dirname(manifest))), all.filter((m) => m !== manifest), `without ${manifest}`);
  }
  // It still fails on drift in one that is left: a lock that lost a path crate.
  if (all.includes(NODE_WORKSPACE)) {
    const lock = NODE_WORKSPACE.replace("Cargo.toml", "Cargo.lock");
    const stale = { ...withoutDir(fs, "pill/tear-hosts"), readText: (p) => (p === lock ? lockOf("pill-node") : fs.readText(p)) };
    assert.throws(() => assertSeparateWorkspaces(stale), /is not a path crate of pill\/crates\/node\/Cargo\.toml's lock/);
  }
  assert.deepEqual(assertSeparateWorkspaces(withoutDir(fs, "pill")), [], "not a pill checkout");
});

test("#55424 the tree's own: pill-node's other members keep its check, and a root toolchain change reaches it", () => {
  const fs = checkoutFs();
  const members = ["pill/crates/node/vm/guest", "pill/crates/node/vm/wire"];
  if (![NODE_WORKSPACE, ...members.map((d) => `${d}/Cargo.toml`)].every((p) => fs.exists(p))) return; // not run from a pill checkout, or they are gone
  const planned = (...files) => planVerification(files, fs, { lane: "C" }).some((s) => s.name === `rust: cargo check ${NODE_WORKSPACE}`);
  const NODE = "pill/crates/node/src/main.rs";
  const PROTO = "pill/crates/proto/src/lib.rs";
  const WIRE = "pill/crates/node/vm/wire/src/lib.rs";
  const GUEST = "pill/crates/node/vm/guest/src/main.rs";
  const own = workspaceMembers(NODE_WORKSPACE, fs);
  for (const name of ["pill-node", "pill-vm-guest", "pill-vm-wire"]) assert.ok(own.includes(name), name);
  for (const name of ["pill-vm-krun", "pill-krunfw"]) assert.ok(!own.includes(name), `${name}: a workspace of its own`);
  assert.equal(planned(NODE), false);
  assert.equal(planned(NODE, "crates/engine/src/lib.rs"), false);
  assert.equal(planned(NODE, PROTO), true);
  assert.equal(planned(NODE, WIRE), true);
  assert.equal(planned(NODE, "pill/Cargo.toml"), true);
  assert.equal(planned(NODE, "Cargo.toml"), false);
  assert.equal(planned("Cargo.toml"), true);
  for (const file of [NODE_WORKSPACE, "pill/crates/node/Cargo.lock"]) {
    assert.equal(planned(file), true, file);
    assert.equal(planned(file, WIRE, GUEST), false, `${file}: every member planned`);
  }

  const under = (root) => workspacesUnder(root, fs);
  assert.ok(under(".").includes(NODE_WORKSPACE));
  for (const ws of ["pill/crates/pdf-wasm/Cargo.toml", "pill/crates/node/vm/krun/Cargo.toml", "pill/crates/node/vm/krun/krunfw/Cargo.toml"]) assert.ok(!under(".").includes(ws), ws);
  assert.equal(under("pill").filter((ws) => ws === NODE_WORKSPACE).length, 1);
  assert.ok(!under("crates").includes(NODE_WORKSPACE));
  for (const file of ["rust-toolchain.toml", ".cargo/config.toml", "pill/rust-toolchain"]) assert.equal(planned(file), true, file);
  assert.equal(planned("crates/rust-toolchain.toml"), false);
});

// ---------------------------------------------------------------------------
// Ruleset 30433716: roots published on the hub alone (`handoff=gho_...`, `pushed=no`), main pushed by the hub,
// `depends_on`, comment-only Rust changes, the warm sandbox's incremental target/

/**
 * A board on the thread's tool server: its branch tools, as the hub does them
 * but with git between the fixture's own repositories. `handoffs` maps an id
 * to the commit it carries (in `dev`, never on origin).
 */
class HubGitBoard extends MockBoard {
  constructor(fx, posts, handoffs = {}) {
    super(posts);
    this.fx = fx;
    this.handoffs = handoffs;
    this.hubGit = true;
    this.fetches = [];
    this.pushes = [];
    this.fetchError = null;
    this.pushHook = null;
  }
  fetchHandoff(args) {
    this.fetches.push(args);
    if (this.fetchError) return { ok: false, error: this.fetchError, gone: false };
    const commit = args.handoff ? this.handoffs[args.handoff] : Object.values(this.handoffs).find((c) => c === args.commit);
    if (!commit) return { ok: false, error: `no handoff ${args.handoff} in this project (or it was kept past its 14 days)`, gone: true };
    sh(args.folder, "fetch", "--quiet", "--no-tags", this.fx.dev, `+${commit}:${args.ref}`);
    return { ok: true, commit };
  }
  fetchOrigin({ branch, folder }) {
    sh(folder, "fetch", "--quiet", this.fx.origin, `+refs/heads/${branch}:refs/remotes/origin/${branch}`);
    return { ok: true };
  }
  pushThroughHub(args) {
    this.pushes.push(args);
    assert.equal(sh(args.folder, "rev-parse", `refs/heads/${args.branch}`), args.commit, "published from a local branch at the tip");
    const answer = this.pushHook?.(args, this.pushes.length);
    if (answer) return answer;
    return this.land(args);
  }
  land({ folder, commit, to }) {
    const r = spawnSync("git", ["push", "--quiet", this.fx.origin, `${commit}:refs/heads/${to}`], { cwd: folder, encoding: "utf8" });
    return r.status === 0 ? { ok: true, handoff: "gho_TRAIN" } : { ok: false, final: false, error: `branch_push: ${r.stderr.trim()}` };
  }
}

/** Makes every raw `git push` a test failure: the hub alone pushes. */
function noGitPush(fx) {
  const git = makeGit(fx.runner);
  const real = git.try;
  git.try = (args, o) => {
    assert.notEqual(args[0], "push", "no raw git push");
    return real(args, o);
  };
  return git;
}

const refsOf = (dir) => sh(dir, "for-each-ref", "--format=%(refname)", "refs/heads", "refs/pill", "refs/merge-train").split("\n").filter(Boolean);

test("hub-only handoffs: fetched by id, merged at the reviewed commit and pushed by the hub, with no raw git push and no ref left behind", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" }, { push: false });
  const b = fx.branch("fix/b", { "b.txt": "b\n" }, { push: false });
  const board = new HubGitBoard(fx, [post(101, "fix/a", a, { handoff: "gho_A", pushed: "no" }), post(102, "fix/b", b, { pushed: "no" })], { gho_A: a, gho_B: b });
  const d = deps(fx, board, { git: noGitPush(fx) });
  const s = runBatch(opts(fx), d);
  assert.equal(s.status, "merged", d.lines.join("\n"));
  assert.deepEqual(s.merged.map((m) => [m.seq, m.reviewed]), [[101, a], [102, b]]);
  assert.deepEqual(
    board.fetches.map((f) => [f.handoff, f.branch, f.commit, f.folder, f.ref]),
    [
      ["gho_A", "fix/a", a, fx.runner, "refs/pill/handoffs/merge-train/A/101"],
      [null, "fix/b", b, fx.runner, "refs/pill/handoffs/merge-train/A/102"],
    ],
  );
  assert.equal(board.pushes.length, 1);
  assert.deepEqual([board.pushes[0].to, board.pushes[0].base, board.pushes[0].commit], ["main", s.base, s.head]);
  assert.equal(fx.originMain(), s.head);
  assert.deepEqual(refsOf(fx.runner), ["refs/heads/main"]);
});

test("hub-only handoffs: a reviewed commit already here asks the hub for nothing", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  sh(fx.runner, "fetch", "--quiet", "origin", "fix/a");
  const board = new HubGitBoard(fx, []);
  const r = resolveCandidate(makeGit(fx.runner), post(101, "fix/a", a, { handoff: "gho_A" }), { remote: "origin", lane: "C", hub: board });
  assert.deepEqual([r.ok, r.sha, r.from], [true, a, "commit label"]);
  assert.equal(board.fetches.length, 0);
});

test("hub-only handoffs: one not at the reviewed commit, or that the hub no longer has, is ejected; a hub that fails puts the root back to ready", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" }, { push: false });
  const other = fx.branch("fix/other", { "o.txt": "o\n" }, { push: false });
  const git = makeGit(fx.runner);
  const ask = (labels, handoffs, fetchError = null) => {
    const board = new HubGitBoard(fx, [], handoffs);
    board.fetchError = fetchError;
    return resolveCandidate(git, { seq: 101, labels }, { remote: "origin", lane: "C", hub: board });
  };
  const labels = { branch: "fix/a", commit: a, handoff: "gho_A", pushed: "no" };

  const moved = ask(labels, { gho_A: other });
  assert.equal(moved.ok, false);
  assert.equal(moved.retry, undefined);
  assert.match(moved.reason, new RegExp(`handoff gho_A is at ${other.slice(0, 10)}, not the reviewed commit ${a}`));

  const gone = ask(labels, {});
  assert.deepEqual([gone.ok, gone.retry], [false, undefined]);
  assert.match(gone.reason, /reviewed commit .* was not found; handoff gho_A was not fetched: no handoff gho_A/);

  const down = ask(labels, { gho_A: a }, "the tool server at 127.0.0.1:1 did not answer in 715000ms");
  assert.deepEqual([down.ok, down.retry], [false, true]);
  const noHub = resolveCandidate(git, { seq: 101, labels }, { remote: "origin", lane: "C", hub: new MockBoard([]) });
  assert.deepEqual([noHub.ok, noHub.retry], [false, true]);
  assert.match(noHub.reason, /only be fetched through the hub/);
  // A short `commit` label is matched as the prefix it is.
  assert.equal(ask({ ...labels, commit: a.slice(0, 12) }, { gho_A: a }).sha, a);
  assert.deepEqual(refsOf(fx.runner).filter((r) => r.startsWith("refs/pill/")), []);

  const c = fx.branch("fix/c", { "c.txt": "c\n" });
  const d2 = fx.branch("fix/d", { "d.txt": "d\n" }, { push: false });
  const board = new HubGitBoard(fx, [post(201, "fix/d", d2, { handoff: "gho_D" }), post(202, "fix/c", c), post(203, "fix/e", c, { stacks_on: "201" })]);
  board.fetchError = "the hub is restarting";
  const s = runBatch(opts(fx), deps(fx, board));
  assert.deepEqual(s.merged.map((m) => m.seq), [202]);
  assert.deepEqual(s.ejected, [], "the branch is not at fault");
  assert.deepEqual([board.labels(201).status, board.labels(201).batch_holder, board.labels(203).status], ["ready", undefined, "ready"]);
  assert.match(s.deferred.find((x) => x.seq === 201).reason, /the hub is restarting/);
});

test("hub-only handoffs: roots the hub will refuse every time are ejected with its words, so they stop holding the batch's slots", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" }, { push: false });
  const b = fx.branch("fix/b", { "b.txt": "b\n" }, { push: false });
  const c = fx.branch("fix/c", { "c.txt": "c\n" });
  const board = new HubGitBoard(fx, [post(101, "fix/a", a, { handoff: "gho_A" }), post(102, "fix/b", b, { pushed: "no" }), post(103, "fix/c", c)]);
  const why = "the handoff's base 0123456789ab is not on origin, and no live handoff of this project carries it, so the hub cannot bridge it";
  // The refusal as CliBoard itself reads it.
  const spawn = () => ({ code: 0, stdout: `${JSON.stringify({ ok: true, isError: true, text: why })}\n`, stderr: "" });
  const cli = new CliBoard({ env: { PILL_TOOLS_AT: "127.0.0.1:1", PILL_TOOLS_KEY: "k" }, spawn });
  board.fetchHandoff = (args) => cli.fetchHandoff(args);

  const first = runBatch(opts(fx, { maxBatch: 2 }), deps(fx, board));
  assert.deepEqual(first.ejected.map((e) => e.seq), [101, 102]);
  assert.deepEqual([board.labels(101).status, board.labels(102).status], ["needs-rebase", "needs-rebase"]);
  assert.ok(board.replies.find((r) => r.seq === 101).body.includes(why), "its author is told why");
  const second = runBatch(opts(fx, { maxBatch: 2 }), deps(fx, board));
  assert.deepEqual(second.merged.map((m) => m.seq), [103]);
});

test("hub-only handoffs: roots the hub refused for good are ejected though git cannot reach origin either, so the batch behind them merges; a hub that may yet answer is waited for", (t) => {
  const fx = fixture(t);
  const [a, b, c] = ["a", "b", "c"].map((n) => fx.branch(`fix/${n}`, { [`${n}.txt`]: `${n}\n` }, { push: false }));
  const posts = [post(101, "fix/a", a, { handoff: "gho_A" }), post(102, "fix/b", b, { pushed: "no" }), post(103, "fix/c", c, { handoff: "gho_C" })];
  const board = new HubGitBoard(fx, posts, { gho_C: c });
  const down = remoteDown(makeGit(fx.runner), (args) => args[0] === "fetch" || args[0] === "ls-remote");
  for (const cmd of [["fetch", "origin", "+refs/heads/fix/a:refs/x"], ["ls-remote", "--exit-code", "origin", "refs/heads/fix/a"]]) assert.equal(down.try(cmd).code, 128, cmd[0]);
  const run = () => runBatch(opts(fx, { maxBatch: 2 }), { ...deps(fx, board), git: down });

  board.fetchError = "the hub is restarting";
  const waits = run();
  assert.deepEqual([waits.ejected, waits.deferred.map((x) => x.seq)], [[], [101, 102]]);
  board.fetchError = null;
  const first = run();
  assert.deepEqual([first.ejected.map((e) => e.seq), first.deferred], [[101, 102], []]);
  assert.deepEqual([board.labels(101).status, board.labels(102).status], ["needs-rebase", "needs-rebase"]);
  assert.deepEqual(run().merged.map((m) => m.seq), [103]);
});

test("hub-only handoffs: with no reviewed commit, what the hub does not give is never replaced by a local or remote head of that name", (t) => {
  const fx = fixture(t);
  fx.branch("fix/a", { "a.txt": "older\n" });
  sh(fx.runner, "fetch", "--quiet", "origin", "fix/a:fix/a");
  const git = makeGit(fx.runner);
  const ask = (fetchError) => {
    const board = new HubGitBoard(fx, []);
    board.fetchError = fetchError;
    return resolveCandidate(git, { seq: 101, labels: { branch: "fix/a", handoff: "gho_A" } }, { remote: "origin", lane: "C", hub: board });
  };
  const down = ask("the hub is restarting");
  assert.deepEqual([down.ok, down.retry], [false, true]);
  assert.match(down.reason, /the hub is restarting/);
  const gone = ask(null);
  assert.deepEqual([gone.ok, gone.retry], [false, undefined]);
  assert.match(gone.reason, /no handoff gho_A/);
});

test("isHubHandoff / adoptLeafCandidates: what is on the hub alone, and a hub that did not answer is asked again", () => {
  assert.equal(isHubHandoff({ handoff: "gho_01MB7BPMWRQGFF3MKHZ5AQV4Z0" }), true);
  assert.equal(isHubHandoff({ pushed: "no" }), true);
  for (const l of [{}, { handoff: "none" }, { pushed: "yes" }, undefined]) assert.equal(isHubHandoff(l), false);
  const cache = new Map();
  let asked = 0;
  const git = Object.assign(() => "", { try: () => ({ code: 0, stdout: "", stderr: "" }) });
  const ask = (answer) => adoptLeafCandidates({ git, posts: [post(1, "a", "c1", { lane: "C" })], base: "b", cache, resolve: () => (asked++, answer) });
  ask({ ok: false, retry: true });
  ask({ ok: false });
  ask({ ok: false });
  assert.equal(asked, 2, "only an answer that stands is kept");
});

test("--push-mode: auto is the hub on the thread's tool server, git elsewhere; hub on a board without it claims nothing", (t) => {
  assert.equal(parseArgs(["--lane", "C", "--holder", "h"]).pushMode, "auto");
  assert.equal(parseArgs(["--lane", "C", "--holder", "h", "--push-mode", "GIT"]).pushMode, "git");
  assert.throws(() => parseArgs(["--lane", "C", "--holder", "h", "--push-mode", "ssh"]), /--push-mode must be auto, hub or git/);
  const mcp = new CliBoard({ env: { PILL_TOOLS_AT: "127.0.0.1:1", PILL_TOOLS_KEY: "k" } });
  const cli = new CliBoard({ env: { PILL_HUB_BIN: "/opt/pill-hub" } });
  assert.deepEqual([pushesThroughHub("auto", mcp), pushesThroughHub("auto", cli), pushesThroughHub("git", mcp), pushesThroughHub("hub", cli), pushesThroughHub(undefined, new MockBoard([]))], [true, false, false, true, false]);
  assert.match(cli.fetchHandoff({ handoff: "gho_A", folder: "/r", ref: "refs/pill/handoffs/x" }).error, /--transport mcp/);

  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  const board = new MockBoard([post(101, "fix/a", a)]);
  assert.throws(() => runBatch(opts(fx, { pushMode: "hub" }), deps(fx, board)), /--push-mode hub needs/);
  assert.equal(board.labelCalls.length, 0);
  // Explicit git on a tool server's board pushes with git.
  const hub = new HubGitBoard(fx, [post(101, "fix/a", a)]);
  assert.equal(runBatch(opts(fx, { pushMode: "git" }), deps(fx, hub)).status, "merged");
  assert.equal(hub.pushes.length, 0);
});

test("--push-mode with another --remote: auto pushes there with git and leaves origin alone; hub is refused, as the hub pushes to origin alone", (t) => {
  const mcp = new CliBoard({ env: { PILL_TOOLS_AT: "127.0.0.1:1", PILL_TOOLS_KEY: "k" } });
  assert.deepEqual([pushesThroughHub("auto", mcp, "origin"), pushesThroughHub("auto", mcp, "scratch"), pushesThroughHub("git", mcp, "scratch")], [true, false, false]);
  const args = ["--lane", "C", "--holder", "h", "--remote", "scratch"];
  assert.equal(parseArgs(args).pushMode, "auto");
  assert.throws(() => parseArgs([...args, "--push-mode", "hub"]), (err) => err instanceof UsageError && /pushes to origin alone/.test(err.message));
  assert.throws(() => parseArgs(["--push-mode", "hub", ...args]), UsageError);

  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  const scratch = join(fx.root, "scratch.git");
  execFileSync("git", ["clone", "--quiet", "--bare", fx.origin, scratch]);
  sh(fx.runner, "remote", "add", "scratch", scratch);
  const before = fx.originMain();
  const board = new HubGitBoard(fx, [post(101, "fix/a", a)]);
  assert.throws(() => runBatch(opts(fx, { remote: "scratch", pushMode: "hub" }), deps(fx, board)), /pushes to origin alone/);
  assert.equal(board.labelCalls.length, 0, "refused before anything is claimed");
  const s = runBatch(opts(fx, { remote: "scratch" }), deps(fx, board));
  assert.equal(s.status, "merged");
  assert.equal(board.pushes.length, 0);
  assert.equal(sh(scratch, "rev-parse", "main").trim(), s.head);
  assert.equal(fx.originMain(), before);
});

test("hub push: a move of main is stacked on and pushed again; a lost answer is read from main; a refusal for good is not retried", (t) => {
  const fx = fixture(t);
  const one = (seq, name) => post(seq, `fix/${name}`, fx.branch(`fix/${name}`, { [`${name}.txt`]: `${name}\n` }));

  const moved = new HubGitBoard(fx, [one(101, "a")]);
  moved.pushHook = (args, n) => (n === 1 ? (fx.landOnMain({ "lane-b.txt": "b\n" }), moved.land(args)) : null);
  const s1 = runBatch(opts(fx, { reverifyOnMove: false }), deps(fx, moved, { git: noGitPush(fx) }));
  assert.equal(s1.status, "merged");
  assert.equal(moved.pushes.length, 2);
  assert.ok(fx.has("main", "a.txt") && fx.has("main", "lane-b.txt"));

  const lost = new HubGitBoard(fx, [one(102, "b")]);
  lost.pushHook = (args) => (lost.land(args), { ok: false, final: false, error: "branch_push gho_X: did not answer in time" });
  const d = deps(fx, lost, { git: noGitPush(fx) });
  const s2 = runBatch(opts(fx), d);
  assert.equal(s2.status, "merged");
  assert.equal(lost.pushes.length, 1);
  assert.equal(fx.originMain(), s2.head);
  assert.equal(lost.labels(102).main_commit, s2.head);
  assert.ok(d.lines.some((l) => /its answer was lost/.test(l)));

  const refused = new HubGitBoard(fx, [one(103, "c")]);
  refused.pushHook = () => ({ ok: false, final: true, error: "branch_push gho_X: `main` is a protected branch" });
  const before = fx.originMain();
  assert.throws(() => runBatch(opts(fx), deps(fx, refused)), /hub push origin main failed: .*protected branch/);
  assert.equal(refused.pushes.length, 1);
  assert.equal(fx.originMain(), before);
  assert.deepEqual([refused.labels(103).status, refused.labels(LOCKS["main-push"]).lock, refused.labels(LOCKS.A).lock], ["ready", "free", "free"]);
  assert.deepEqual(refsOf(fx.runner), ["refs/heads/main"]);
});

test("hub push: branches all on main already publish nothing; a checkout whose git cannot fetch main fetches it through the hub", (t) => {
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  fx.landOnMain({ "a.txt": "a\n" });
  const landed = new HubGitBoard(fx, [post(101, "fix/a", a)]);
  assert.equal(runBatch(opts(fx), deps(fx, landed)).status, "merged");
  assert.equal(landed.pushes.length, 0);

  const b = fx.branch("fix/b", { "b.txt": "b\n" }, { push: false });
  const tip = fx.landOnMain({ "c.txt": "c\n" });
  const git = noGitPush(fx);
  const real = git.try;
  git.try = (args, o) => (args[0] === "fetch" ? { code: 128, stdout: "", stderr: "could not read Username" } : real(args, o));
  const board = new HubGitBoard(fx, [post(102, "fix/b", b, { handoff: "gho_B" })], { gho_B: b });
  const s = runBatch(opts(fx), deps(fx, board, { git }));
  assert.equal(s.status, "merged");
  assert.equal(s.base, tip);
});

test("CliBoard's branch tools over mcp: their names, arguments and timeout, and which refusals are for good", () => {
  const answers = [];
  const sent = [];
  const spawn = (_cmd, _args, o) => {
    sent.push({ ...JSON.parse(o.input), outer: o.timeoutMs });
    return { code: 0, stdout: `${JSON.stringify(answers.shift())}\n`, stderr: "" };
  };
  const says = (v) => answers.push({ ok: true, isError: false, text: JSON.stringify(v) });
  const refuses = (text) => answers.push({ ok: true, isError: true, text });
  const board = new CliBoard({ env: { PILL_TOOLS_AT: "127.0.0.1:1", PILL_TOOLS_KEY: "k" }, project: "prj_X", spawn });

  says({ handoff: "gho_A", commit: "c1" });
  assert.deepEqual(board.fetchHandoff({ handoff: "gho_A", branch: "fix/a", commit: "c1", folder: "/r", ref: "refs/pill/handoffs/x" }), { ok: true, commit: "c1" });
  assert.deepEqual([sent[0].tool, sent[0].arguments], ["branch_fetch", { handoff: "gho_A", folder: "/r", ref_name: "refs/pill/handoffs/x" }]);
  assert.ok(sent[0].timeoutMs > 630_000 && sent[0].outer > sent[0].timeoutMs, "outlasts the node's own wait");
  says({ commit: "c1" });
  board.fetchHandoff({ branch: "fix/a", commit: "c1", folder: "/r", ref: "refs/pill/handoffs/x" });
  assert.deepEqual(sent[1].arguments, { branch: "fix/a", commit: "c1", folder: "/r", ref_name: "refs/pill/handoffs/x" });

  const gone = (why) => (refuses(why), board.fetchHandoff({ handoff: "gho_A", folder: "/r", ref: "r" }).gone);
  assert.equal(gone("no handoff gho_A in this project (or it was kept past its 14 days)"), true);
  assert.equal(gone("branch_fetch (not known by its name; through tool_run): no handoff of `fix/a` in this project: publish it first (branch_publish)"), true);
  assert.equal(gone("handoff gho_A's bundle is gone from the hub: publish it again"), true);
  // git_handoff.rs unstacked and past_stack, the git-handoff crate's build_bridge_for, wire.rs: refused again every time.
  assert.equal(gone("the handoff's base 0123456789ab is not on origin, and no live handoff of this project carries it, so the hub cannot bridge it"), true);
  assert.equal(gone("the handoff's prerequisite 0123456789ab is not on origin, and the live handoff that carries it needs ba9876543210, which is neither on origin nor in a live handoff of this project, so the hub cannot bridge it"), true);
  assert.equal(gone("the handoff's base 0123456789ab is not on origin, so the hub cannot bridge it"), true);
  assert.equal(gone("the handoff's base is not on origin, and it is stacked on more than 64 handoffs never pushed, the most the hub joins: push one of those under it (branch_push), or publish it again from a base on origin"), true);
  assert.equal(gone("`98d3320…` is not a commit id: give 7 to 40 hex"), true);
  assert.equal(gone("`fix/a b` is not a branch name Pill hands to Git: it holds a space, a control character or one of `~^:?*[\\`"), true);
  assert.equal(gone("name a handoff: `handoff`, or `branch` (and `commit`)"), true);
  // These may pass, or are this checkout's: asked again.
  assert.equal(gone("the handoff's base is not on origin, and finding the handoffs never pushed it is stacked on took longer than the 20 s the hub gives it: push one of those under it (branch_push), or publish it again from a base on origin"), false);
  assert.equal(gone("the receiver is 900 commits from the handoff's base, past the 500 the hub bridges: run git_fetch with unshallow: true, or start from a newer checkout"), false);
  assert.equal(gone("could not resolve host: github.com (this checkout lacks the base commit 0123456789ab it is built on, which the hub bridges from that repository: a checkout that already holds it fetches this as it is)"), false);
  assert.equal(gone("the machine is offline"), false);
  answers.push({ ok: false, error: "the tool server closed the line" });
  assert.equal(board.fetchHandoff({ handoff: "gho_A", folder: "/r", ref: "r" }).gone, false);

  const push = () => board.pushThroughHub({ folder: "/r", branch: "merge-train/C-run_1", base: "b0", commit: "c9", to: "main", note: "n" });
  sent.length = 0;
  says({ handoff: "gho_T", commit: "c9" });
  says({ handoff: "gho_T", new: "c9", pushed: true });
  assert.deepEqual(push(), { ok: true, handoff: "gho_T" });
  assert.deepEqual(
    sent.map((c) => [c.tool, c.arguments]),
    [
      ["branch_publish", { folder: "/r", branch: "merge-train/C-run_1", base: "b0", item: null, note: "n" }],
      ["branch_push", { handoff: "gho_T", remote_branch: "main" }],
    ],
  );
  says({ handoff: "gho_T", commit: "c8" });
  assert.match(push().error, /at c8, not c9/, "another commit published is never pushed");
  const refusal = (why) => {
    says({ handoff: "gho_T", commit: "c9" });
    refuses(why);
    const r = push();
    return [r.ok, r.final];
  };
  assert.deepEqual(refusal("not a fast-forward: main moved"), [false, false]);
  // The hub's own words (git_handoff.rs): a worker, a Hive a routine capped, a thread that may push nothing.
  const read = new Set();
  // Its code alone: a comment that still says the words would hide that the hub no longer does.
  const source = (file) => (read.add(`pill/crates/${file}`), readFileSync(resolve(dirname(SCRIPT), "../crates", file), "utf8").replace(/^\s*\/\/.*$/gm, ""));
  const src = source("hub/src/git_handoff.rs");
  for (const words of ["this thread pushes wip/<slug> and other unprotected branches alone", "this Hive thread is capped to wip/<slug>", "this thread may push no branch"]) {
    assert.ok(src.includes(words), `the hub no longer says: ${words}`);
    assert.deepEqual(refusal(`\`main\` is a protected branch: ${words}`), [false, true]);
  }
  // Whose branch it is (hive_alone, and the two refusals beside it), as it reads to a worker and to a capped Hive's seat.
  for (const [words, why] of [
    ['"only the Hive {does}"', "`native-v1` is on origin already (at 0123456789ab) and no push of it by your line of work is on record: only the Hive moves it; push to a branch of your own (a new name, or a wip/<slug>)"],
    ["it was moved or made again outside it, so only the Hive replaces or deletes it", "fix/a is not built on your line of work's last push of it: it was moved or made again outside it, so only the Hive replaces or deletes it"],
    ['"this Hive thread is capped as a worker is ({cap}), so only an uncapped Hive {does}"', "this Hive thread is capped as a worker is (routine provenance), so only an uncapped Hive moves it"],
    ["another line of work: this Hive thread is capped as a worker is ({cap})", "fix/a was pushed by thr_2, another line of work: this Hive thread is capped as a worker is (routine provenance)"],
  ]) {
    assert.ok(src.includes(words), `the hub no longer says: ${words}`);
    assert.deepEqual(refusal(why), [false, true], why);
  }
  // A thread in an isolated VM is refused before that, as it publishes.
  const vm = "a thread in an isolated VM publishes and fetches no branch through its machine";
  assert.ok(src.includes(vm), `the hub no longer says: ${vm}`);
  refuses(`${vm}: git would run outside the VM`);
  const unpublished = push();
  assert.deepEqual([unpublished.ok, unpublished.final, /^branch_publish: /.test(unpublished.error)], [false, true, true]);
  const stillSays = (file, all) => {
    const text = source(file);
    for (const words of all) assert.ok(text.includes(words), `${file} no longer says: ${words}`);
  };
  stillSays("hub/src/git_handoff.rs", [
    "no handoff {id} in this project",
    "no handoff of `{b}`",
    "no handoff at {c}",
    "bundle is gone from the hub",
    "bundle on the hub no longer matches",
    "names more than one handoff",
    "name a handoff: `handoff`, or",
    "the handoff's {what} {commit} is not on origin, and no live handoff of this project carries it",
    "the handoff's {what} {commit} is not on origin, and the live handoff that carries it needs",
    'if lost.commit == base { "base" } else { "prerequisite" }',
    "the handoff's base is not on origin, and {why}",
    "it is stacked on took longer than the",
  ]);
  stillSays("git-handoff/src/lib.rs", ["the handoff's base {} is not on origin, so the hub cannot bridge it", "the handoff's prerequisite {} is not on origin, so the hub cannot bridge it"]);
  stillSays("proto/src/wire.rs", ["is not a commit id: give 7 to 40 hex", "is not a branch name Pill hands to Git: it {why}"]);
  assert.deepEqual([...read].sort(), [...HUB_WORDS_GUARD.files].sort(), "HUB_WORDS_GUARD.files is what this test reads: a change to one plans it");
});

test("planVerification: a change to where the hub words its refusals plans HUB_WORDS_GUARD on its own, and an edit to how they are read overlaps it", () => {
  const fs = fakeFs({ [HUB_WORDS_GUARD.test]: "" });
  const guard = (files, plan) => planVerification(files, fs, plan).filter((s) => s.keys.includes("scripts:hub-words"));
  const want = {
    name: "pill/scripts: the hub's refusals as the merge train reads them",
    cwd: ".",
    cmd: `node --test --test-name-pattern='${HUB_WORDS_GUARD.pattern}' pill/scripts/tests/pill-merge-train.test.mjs`,
    keys: ["scripts:hub-words"],
  };
  for (const file of HUB_WORDS_GUARD.files) for (const lane of [undefined, "A", "B", "C", "C-leaf"]) assert.deepEqual(guard([file], { lane }), [want], `${file}, lane ${lane}`);
  assert.deepEqual(guard([...HUB_WORDS_GUARD.files]), [want], "once");
  assert.deepEqual(guard(["pill/crates/hub/src/git_handoff/tests.rs", "pill/crates/hub/src/board.rs", "pill/crates/proto/src/wiki.rs"]), []);
  assert.deepEqual(guard([HUB_WORDS_GUARD.files[0], "pill/scripts/pill-merge-train.mjs"]), [], "in the scripts' node tests already");
  assert.deepEqual(planVerification([HUB_WORDS_GUARD.files[0]], fakeFs({})), [], "a tree without the test");
  // Beside the compiled-in guard's key, which an edit to the scripts overlaps too, this one alone is enough.
  const table = planVerification(["pill/scripts/pill-merge-train.mjs"], fs);
  for (const [a, b] of [[[want], table], [table, [want]]]) assert.equal(reverifyOverlap(a, b), "scripts:hub-words");
  // As COMPILED_IN_GUARD's: the pattern runs that test and nothing else (matching nothing, it would pass).
  const titles = [...readFileSync(fileURLToPath(import.meta.url), "utf8").matchAll(/^test\(\s*("(?:[^"\\\n]|\\.)*")\s*,/gm)].map((m) => JSON.parse(m[1]));
  assert.deepEqual(titles.filter((t) => new RegExp(HUB_WORDS_GUARD.pattern).test(t)).map((t) => t.split(":")[0]), ["CliBoard's branch tools over mcp"]);
  assert.ok(!new RegExp(HUB_WORDS_GUARD.pattern).test(GUARD_TITLE));
});

test("repoOfUrl / otherRepo: the checkout's repository from its remote, and a root that names another", () => {
  for (const url of ["https://github.com/pill-tech/pill.git", "https://x-access-token@github.com/Pill-Tech/pill/", "git@github.com:pill-tech/pill.git", "ssh://git@github.com:22/pill-tech/pill", "gh:pill-tech/pill\n"]) {
    assert.equal(repoOfUrl(url), "pill-tech/pill", url);
  }
  for (const url of ["/srv/git/pill-tech/pill.git", "../pill.git", "file:///srv/git/pill.git", "https://github.com/", "", null, undefined]) assert.equal(repoOfUrl(url), null, String(url));
  assert.equal(otherRepo({ repo: " Pill-Tech/Pill-Link " }, "pill-tech/pill"), "pill-tech/pill-link");
  for (const labels of [{ repo: "Pill-Tech/Pill" }, { repo: "pill" }, { repo: "" }, {}, undefined]) assert.equal(otherRepo(labels, "pill-tech/pill"), null);
  // However the label spells it: with a host or a whole address, with .git, or the bare name.
  for (const [named, ...spellings] of [
    [null, "github.com/pill-tech/pill", "GitHub.com/Pill-Tech/Pill.git", "pill-tech/pill.git", "pill-tech/pill/", "pill.git", "Pill", "https://github.com/pill-tech/pill.git", "https://KEY@github.com/pill-tech/pill", "git@github.com:pill-tech/pill.git"],
    ["pill-tech/pill-link", "github.com/pill-tech/pill-link", "pill-tech/pill-link.git", "https://KEY@github.com/pill-tech/pill-link.git", "git@github.com:pill-tech/pill-link"],
    ["pill-link", "pill-link", " Pill-Link.git "],
    ["pill-router", "pill-router"],
    ["acme/pill", "acme/pill", "github.com/acme/pill"],
    ["group.x/sub/pill", "https://git.example.com/group.x/sub/pill"],
    [null, "the pill repository", "/srv/git/pill-tech/pill-link.git", "https://github.com/"],
    // A link to something in a GitHub repository names that repository.
    [null, "https://github.com/pill-tech/pill/pull/123", "https://github.com/Pill-Tech/Pill/tree/main/", "github.com/pill-tech/pill/pull/123/files", "https://www.github.com/pill-tech/pill/issues?q=is%3Aopen", "https://KEY@github.com/pill-tech/pill#readme", "ssh://git@github.com:22/pill-tech/pill.git"],
    ["pill-tech/pill-link", "https://github.com/pill-tech/pill-link/pull/4#issuecomment-1", "github.com/pill-tech/pill-link/tree/main"],
    // The same link without its host.
    [null, "pill-tech/pill/pull/123", "Pill-Tech/Pill/tree/main/", "pill-tech/pill/blob/main/a.txt#L3", "pill-tech/pill/commit/abc123", "pill-tech/pill/issues/9?x=1"],
    ["pill-tech/pill-link", "pill-tech/pill-link/pull/4", "pill-tech/pill-link/tree/main/src"],
    // A word for no repository names none; any other bare word may be a repository's name.
    [null, "none", "None ", "N/A", "n/a/", "null", "undefined", "-"],
    ["main", "main"],
    ["acme/none", "acme/none"],
    // Not GitHub's word third, nothing after it, or a host first: a whole name, or another host's.
    ["group/sub/pill", "group/sub/pill"],
    ["pill-tech/pill/pull", "pill-tech/pill/pull"],
    ["pill/tree/main", "git.example.com/pill/tree/main"],
    // Another host's may be this deep, and one that only ends or starts as GitHub's is another host.
    ["group/sub/pill", "https://git.example.com/group/sub/pill", "git.example.com/group/sub/pill"],
    ["pill-tech/pill/pull/1", "https://notgithub.com/pill-tech/pill/pull/1", "https://github.com.example.com/pill-tech/pill/pull/1"],
  ]) for (const repo of spellings) assert.equal(otherRepo({ repo }, "pill-tech/pill"), named, repo);
  // An owner that looks like a host is the checkout's own where the whole name is.
  for (const repo of ["group.x/sub/pill", "Group.X/sub/pill.git", "group.x/sub/pill/", "git.example.com/group.x/sub/pill", "https://git.example.com/group.x/sub/pill.git"]) assert.equal(otherRepo({ repo }, "group.x/sub/pill"), null, repo);
  assert.equal(otherRepo({ repo: "group.x/sub/web" }, "group.x/sub/pill"), "sub/web");
  assert.equal(otherRepo({ repo: "pill" }, "pill-tech/pill-link"), "pill", "a bare name is the checkout's own, or another");
  for (const repo of ["pill-tech/pill-link", "pill-link"]) assert.equal(otherRepo({ repo }, null), null, "a checkout that names none holds nobody back");
});

test("repoOfUrl / otherRepo: a long run of slashes costs no more than its length", () => {
  // Retried from each slash, a run this long takes many seconds.
  const run = "/".repeat(100_000);
  const start = performance.now();
  assert.equal(otherRepo({ repo: `pill-tech/pill-link${run}` }, "pill-tech/pill"), "pill-tech/pill-link");
  assert.equal(otherRepo({ repo: `pill-tech/pill${run}x` }, "pill-tech/pill"), null);
  assert.equal(repoOfUrl(`https://github.com/pill-tech/pill.git${run}`), "pill-tech/pill");
  assert.equal(repoOfUrl(`https://github.com/pill-tech/pill${run}x`), null);
  const ms = performance.now() - start;
  assert.ok(ms < 2_000, `${Math.round(ms)} ms`);
});

test("a checkout whose owner looks like a host merges its own root, and has the wiki check that very repository", (t) => {
  const fx = fixture(t);
  const url = "https://git.example.com/group.x/sub/pill.git";
  sh(fx.runner, "remote", "set-url", "origin", url);
  sh(fx.runner, "config", `url.${fx.origin}.insteadOf`, url);
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  const board = new MockBoard([post(101, "fix/a", a, { repo: "group.x/sub/pill" })]);
  const d = deps(fx, board);
  assert.equal(runBatch(opts(fx), d).status, "merged", d.lines.join("\n"));
  assert.deepEqual(board.watched, [{ paths: ["a.txt"], commit: fx.originMain(), repo: "group.x/sub/pill" }]);
});

test("a root whose repo label names another repository stays ready: never fetched, no slot of the batch, and what stacks on it waits", (t) => {
  const fx = fixture(t);
  // The checkout's origin as a runner has it, served from the fixture's.
  const url = "https://github.com/pill-tech/pill.git";
  sh(fx.runner, "remote", "set-url", "origin", url);
  sh(fx.runner, "config", `url.${fx.origin}.insteadOf`, url);
  const link = fx.branch("fix/link", { "l.txt": "l\n" }, { push: false });
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  const b = fx.branch("fix/b", { "b.txt": "b\n" });
  const roots = (lane) => [
    post(101, "fix/link", link, { lane, repo: "pill-tech/pill-link", handoff: "gho_LINK", pushed: "no", priority: "p0" }),
    post(102, "fix/a", a, { lane, repo: "Pill-Tech/pill" }),
    post(103, "fix/b", b, { lane, stacks_on: "101" }),
  ];
  const full = "this full checkout shares no fetched origin commit with the hub; fetch on a machine with origin credentials (git fetch origin) or start from a fresh checkout";
  const queue = (lane) => Object.assign(new HubGitBoard(fx, roots(lane)), { fetchError: full });

  const board = queue("A");
  const d = deps(fx, board);
  const s = runBatch(opts(fx, { maxBatch: 1 }), d);
  assert.equal(s.status, "merged", d.lines.join("\n"));
  assert.deepEqual(s.merged.map((m) => m.seq), [102], "the one slot went to this repository's root");
  assert.deepEqual([s.ejected, board.fetches], [[], []]);
  assert.deepEqual(board.labels(101), roots("A")[0].labels, "left as it was");
  assert.equal(board.replies.filter((r) => r.seq === 101).length, 0);
  assert.deepEqual(s.deferred.find((x) => x.seq === 101), { seq: 101, branch: "fix/link", reason: "repo=pill-tech/pill-link is another repository than this checkout's pill-tech/pill" });
  assert.ok(d.lines.some((l) => l.includes("#101 fix/link: waits (repo=pill-tech/pill-link")));
  const next = runBatch(opts(fx), deps(fx, board));
  assert.deepEqual([next.status, next.merged, board.fetches], ["idle", [], []]);
  assert.match(next.deferred.find((x) => x.seq === 103).reason, /stacks on #101, which is ready/);

  // A checkout whose own repository git did not say holds nobody back: that stops the run before it takes anything.
  const unread = new MockBoard([{ ...roots("A")[0], labels: { ...roots("A")[0].labels, handoff: undefined, pushed: "yes" } }]);
  const was = { ...unread.labels(101) };
  const ud = deps(fx, unread);
  assert.throws(() => runBatch(opts(fx), { ...ud, git: gitUnstarted(ud.git, (x) => x[0] === "config" && x[1] === "--get") }), /git config --get remote\.origin\.url failed: .*ENOENT/);
  assert.deepEqual([unread.labels(101), unread.labels(LOCKS.A).lock], [was, "free"]);

  // C-leaf adopts none from lane C, and its pre-flight looks for none.
  const leaf = queue("C");
  const c = runBatch(opts(fx, { lane: "C-leaf", dryRun: true, verify: false }), deps(fx, leaf));
  assert.ok(!c.queue.some((q) => q.seq === 101), JSON.stringify(c.queue));
  assert.deepEqual(leaf.fetches, []);
});

test("depends_on is stacks_on by another name: it waits alike, is written again as stacks_on, and one that is no #seq waits", (t) => {
  assert.deepEqual([stacksOn({ depends_on: "#50" }), stacksOn({ stacks_on: "51", depends_on: "50" }), stacksOn({ depends_on: "itm_1" }), stacksOn({})], [50, 51, null, null]);
  const fx = fixture(t);
  const a = fx.branch("fix/a", { "a.txt": "a\n" });
  const b = fx.branch("fix/b", { "b.txt": "b\n" }, { from: "fix/a" });
  const c = fx.branch("fix/c", { "c.txt": "c\n" });
  const board = new MockBoard([
    { seq: 50, labels: { status: "needs-rebase" } },
    post(101, "fix/a", a),
    post(102, "fix/b", b, { depends_on: "#101" }),
    post(103, "fix/c", c, { depends_on: "50" }),
    post(104, "fix/c", c, { depends_on: "itm_01ABC" }),
  ]);
  const dry = runBatch(opts(fx, { dryRun: true, verify: false }), deps(fx, board));
  assert.ok(dry.notes.some((n) => n === "#102: depends_on=#101 is read as stacks_on=101"));
  assert.equal(board.labelCalls.length, 0, "a dry run writes nothing");

  // Both labels: stacks_on counts, and a depends_on that says otherwise is noted.
  const both = (on) => runBatch(opts(fx, { dryRun: true, verify: false }), deps(fx, new MockBoard([{ seq: 50, labels: { status: "merged" } }, post(105, "fix/c", c, { stacks_on: "50", depends_on: on })]))).notes;
  assert.deepEqual([both("#50"), both("51")], [[], ["#105: stacks_on=50 counts; depends_on=51 is ignored"]]);

  const s = runBatch(opts(fx), deps(fx, board));
  assert.deepEqual(s.merged.map((m) => m.seq), [101, 102]);
  assert.deepEqual(
    s.deferred.map((d) => [d.seq, d.reason]),
    [
      [103, "stacks on #50, which is needs-rebase"],
      [104, "depends_on=itm_01ABC is no #seq: set stacks_on=<seq>"],
    ],
  );
  assert.deepEqual([board.labels(102).stacks_on, board.labels(103).stacks_on, board.labels(104).stacks_on], ["101", "50", undefined]);
});

test("rustWithoutComments: comments and layout go, and a comment's look-alike in a string, a raw string or a char literal stays", () => {
  const same = (a, b) => assert.equal(rustWithoutComments(a), rustWithoutComments(b), `${a} | ${b}`);
  const differ = (a, b) => assert.notEqual(rustWithoutComments(a), rustWithoutComments(b), `${a} | ${b}`);
  same("/// Old.\nfn a() {}\n", "/// New [`b`].\n///\n/// More.\nfn a() {} // tail\n");
  same("//! Old\n\nuse x;", "//! New\nuse x;");
  same("fn a(/* one /* nested */ still */ x: u8) {}", "fn a( x: u8) {}");
  differ("fn a() {}", "fn b() {}");
  differ('let u = "https://a";', 'let u = "https://b";');
  differ('let u = "a\\" // one";', 'let u = "a\\" // two";');
  differ('let s = r#"\n/// one "quoted"\n"#;', 'let s = r#"\n/// two "quoted"\n"#;');
  differ('let s = br"\\"; // x\nlet t = 1;', 'let s = br"\\"; // x\nlet t = 2;');
  differ("let q = '\"'; // a\nlet z = \"// one\";", "let q = '\"'; // a\nlet z = \"// two\";");
  differ("let q = '\\''; let z = 1;", "let q = '\\''; let z = 2;");
  same("fn f<'a>(x: &'a str) {} // one", "fn f<'a>(x: &'a str) {} // two");
  same("let r#type = 1; // one", "let r#type = 1; // two");
  differ("#[doc = \"one\"] fn a() {}", "#[doc = \"two\"] fn a() {}");
});

test("rustWithoutComments: a file of 1 MB takes time in line with its size (not its square, tens of seconds)", () => {
  const item = (n) => `/// Item ${n}.\npub fn f${n}(a: u8) -> &'static str {\n    // one\n    "a // b"\n}\n\n`;
  let text = "";
  let want = "";
  for (let n = 0; text.length < 1 << 20; n++) {
    text += item(n);
    want += `pub fn f${n}(a: u8) -> &'static str { "a // b" } `;
  }
  const at = performance.now();
  assert.ok(rustWithoutComments(text) === want.trim());
  const ms = performance.now() - at;
  assert.ok(ms < 8_000, `took ${Math.round(ms)} ms`);
});

test("docOnlyRust: changed .rs files whose change is comments; never one added, deleted, with code, or whose derive reads its docs", (t) => {
  const fx = fixture(t);
  const schema = (doc) => `/// ${doc}\n#[derive(Debug, JsonSchema)]\npub struct A;\n`;
  fx.landOnMain({ "a.rs": "/// One.\npub fn a() {}\n", "b.rs": "pub fn b() {}\n", "s.rs": schema("One."), "gone.rs": "// x\n", "n.md": "one\n" });
  const head = fx.branch("docs/x", { "a.rs": "/// Two.\npub fn a() {}\n", "b.rs": "/// Two.\npub fn b2() {}\n", "s.rs": schema("Two."), "gone.rs": null, "new.rs": "// new\n", "n.md": "two\n" });
  const git = makeGit(fx.runner);
  git(["fetch", "--quiet", "origin", "+refs/heads/*:refs/remotes/origin/*"]);
  const base = git(["rev-parse", "origin/main"]).trim();
  const files = changedFiles(git, base, head);
  assert.equal(files.length, 6);
  assert.deepEqual(docOnlyRust(git, base, head, files), ["a.rs"]);
  assert.deepEqual(docOnlyRust(git, base, base, files), [], "nothing changed: nothing is said of it");
});

const RUST_TREE = {
  "pill/Cargo.toml": '[workspace]\nmembers = ["crates/hub", "crates/proto"]\n',
  "pill/crates/hub/Cargo.toml": '[package]\nname = "pill-hub"\n',
  "pill/crates/hub/src/a.rs": "/// One.\npub fn a() {}\n",
  "pill/crates/hub/src/b.rs": "pub fn b() {}\n",
  "pill/crates/proto/Cargo.toml": '[package]\nname = "pill-proto"\n',
  "pill/crates/proto/src/lib.rs": "pub fn p() {}\n",
};

test("planVerification: a crate changed in comments alone gets clippy and cargo doc, not its tests; any code in it brings them back", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "pill-merge-train-docs-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  write(dir, RUST_TREE);
  const [a, b, p] = ["pill/crates/hub/src/a.rs", "pill/crates/hub/src/b.rs", "pill/crates/proto/src/lib.rs"];
  const plan = (files, docOnly, lane = "C") => planVerification(files, treeFs(dir), { lane, docOnly }).filter((s) => s.name.startsWith("rust:"));
  const docs = plan([a, b], [a, b]);
  assert.deepEqual(docs.map((s) => s.name), ["rust: clippy pill-hub", "rust: docs pill-hub"]);
  assert.equal(docs[1].cmd, 'cd pill && cargo doc --no-deps --locked -p pill-hub', "broken links are not denied: main has some");
  assert.deepEqual(plan([a, b], [a]).map((s) => s.name), ["rust: clippy pill-hub", "rust: tests pill-hub"]);
  assert.deepEqual(plan([a, p], [a]).map((s) => s.name), ["rust: clippy pill-hub,pill-proto", "rust: docs pill-hub", "rust: tests pill-proto"]);
  assert.deepEqual(plan([a], undefined).map((s) => s.name), ["rust: clippy pill-hub", "rust: tests pill-hub"], "not told, it is tested");
});

test("a comment-only batch: a red doc check is checked on main with the same plan, and blames the branch only when main passes", (t) => {
  for (const mainRed of [false, true]) {
    const fx = fixture(t);
    // A stand-in cargo: `doc` is red on a broken link; nothing may run a test.
    const bin = join(fx.root, "bin");
    write(bin, { cargo: `#!/bin/sh\ncase "$1" in\n  doc) ! grep -rq BROKEN crates ;;\n  clippy) exit 0 ;;\n  *) echo "cargo $*"; exit 9 ;;\nesac\n` });
    chmodSync(join(bin, "cargo"), 0o755);
    const path = process.env.PATH;
    process.env.PATH = `${bin}:${path}`;
    t.after(() => (process.env.PATH = path));
    fx.landOnMain({ ...RUST_TREE, ...(mainRed ? { "pill/crates/hub/src/c.rs": "/// [`BROKEN`]\npub fn c() {}\n" } : {}) });
    const good = fx.branch("docs/good", { "pill/crates/hub/src/b.rs": "/// Two.\npub fn b() {}\n" });
    const bad = fx.branch("docs/bad", { "pill/crates/hub/src/a.rs": "/// [`BROKEN`]\npub fn a() {}\n" });
    const board = new MockBoard([post(101, "docs/good", good, { lane: "C" }), post(102, "docs/bad", bad, { lane: "C" })]);
    const d = deps(fx, board);
    delete d.verify;
    const s = runBatch(opts(fx, { lane: "C", preflightLookahead: 0 }), d);
    process.env.PATH = path;
    if (mainRed) {
      assert.deepEqual([s.status, s.baseFailedStep, s.ejected], ["base-red", "rust: docs pill-hub", []], d.lines.join("\n"));
      continue;
    }
    assert.equal(s.status, "merged", d.lines.join("\n"));
    assert.deepEqual(s.merged.map((m) => m.seq), [101]);
    assert.deepEqual(s.ejected.map((e) => [e.seq, e.kind]), [[102, "verify"]]);
  }
});

test("warm sandbox: its kept target/ is built incrementally, and low disk drops the incremental folders before a check", (t) => {
  const root = mkdtempSync(join(tmpdir(), "pill-merge-train-warmenv-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const entries = warmEntries([{ name: "rust: x", cwd: ".", cmd: 'echo "inc=$CARGO_INCREMENTAL"', keys: ["rust:x"] }]);
  const script = boatWarmScript({ ref: "refs/x", entries });
  const env = readFileSync(resolve(dirname(SCRIPT), "boat-rust-env.sh"), "utf8");
  assert.ok(script.indexOf("export CARGO_INCREMENTAL=1") < script.indexOf(". pill/scripts/boat-rust-env.sh"), "before the env script, which keeps one already set");
  assert.match(env, /if \[ -z "\$\{CARGO_INCREMENTAL:-\}" \]; then export CARGO_INCREMENTAL=0; fi/);
  assert.doesNotMatch(boatWarmScript({ mode: "bootstrap", ref: "refs/x" }), /CARGO_INCREMENTAL/);

  // The prune lines alone, with a stand-in df.
  const prune = script.split("\n").filter((l) => l.startsWith("free_gib()") || l.startsWith("if [ -d target ]")).join("\n");
  const left = (gib) => {
    write(root, { "target/debug/incremental/a": "x", "target/debug/deps/a": "x", "target/x86/debug/incremental/a": "x", "bin/df": `#!/bin/sh\necho head\necho "d 1 1 ${gib * 1048576} 1% /"\n` });
    chmodSync(join(root, "bin/df"), 0o755);
    const r = spawnSync("bash", ["-uc", prune], { cwd: root, encoding: "utf8", env: { PATH: `${join(root, "bin")}:${process.env.PATH}`, TRAIN: root } });
    assert.equal(r.status === 0 || r.status === 1, true, r.stderr);
    return ["target/debug/incremental", "target/x86/debug/incremental", "target/debug/deps"].map((p) => existsSync(join(root, p)));
  };
  assert.deepEqual(left(40), [true, true, true]);
  assert.deepEqual(left(20), [false, false, true]);
  assert.deepEqual(left(6), [false, false, false]);
});

test("CLIENT_HEAP: 4 GiB for the build, and a caller's own NODE_OPTIONS after it", () => {
  const says = (env) => spawnSync("sh", ["-c", `${CLIENT_HEAP} sh -c 'echo "$NODE_OPTIONS"'`], { encoding: "utf8", env: { PATH: process.env.PATH, ...env } }).stdout.trim();
  assert.equal(says({}), "--max-old-space-size=4096");
  assert.equal(says({ NODE_OPTIONS: "--max-old-space-size=8192" }), "--max-old-space-size=4096 --max-old-space-size=8192");
});

// ---------------------------------------------------------------------------
// The drainer's own session

const DRAINER = "thr_01MB26WQSJK6CM2BDE5REWM2V4";
const HOUR = 3_600_000;
const NOW = 1_800_000_000_000;

// A rotation with a note, sent by the hub's local key while a device is paired: why the record refuses it, and what the
// hub's socket, which `pill-hub cmd` goes through, says in its place. Both from the hub's own source.
const hubSource = (path) => readFileSync(new URL(`../../crates/${path}`, import.meta.url), "utf8");
const DEVICE_ONLY = hubSource("record/src/reduce/direct.rs").match(/pub const DEVICE_ONLY: &str = "([^"]+)";/)?.[1];
const PAIRED_REFUSED = JSON.parse(hubSource("hub/src/socket.rs").match(/\nfn paired_refused\(data: &Path\) -> String \{\s*format!\(("(?:[^"\\]|\\.)*")/)?.[1] ?? "null")?.replace("{}", "/srv/pill");
/** The socket's answer to it (`refused` in crates/hub/src/socket.rs): `error` is a string, the kind is in `rejected`. */
const PAIRED_ANSWER = { ok: false, error: `not allowed: ${PAIRED_REFUSED}`, rejected: { why: "not_allowed", reason: PAIRED_REFUSED } };

/** A board with one thread row, as the record writes it: its rotation state flattened into the row. */
function sessionBoard(row, { rotate = () => ({ ok: true }) } = {}) {
  const calls = [];
  return {
    calls,
    readThread: (id) => {
      calls.push(["readThread", id]);
      return typeof row === "function" ? row() : row;
    },
    rotateThread: (id, o) => {
      calls.push(["rotateThread", id, o]);
      return rotate(o);
    },
    rotations: () => calls.filter((c) => c[0] === "rotateThread"),
  };
}
const threadRow = (used, hours, extra = {}) => ({ id: DRAINER, context: { used, limit: 1_048_576 }, session_started_at: NOW - hours * HOUR, running_since: NOW - 60_000, ...extra });
const check = (board, extra = {}) => checkDrainerSession({ board, threadId: DRAINER, lane: "A", batch: { status: "merged", head: "a".repeat(40), merged: [1, 2, 3] }, rotateOver: 120_000, rotateAfterHours: 12, autoRotate: true, dryRun: false, now: NOW, ...extra });
const summaryOf = (session) => humanSummary({ lane: "A", status: "merged", merged: [], ejected: [], skipped: [], session });

test("session rotation parseArgs: defaults, flags, environment, validation; never automatic in a dry run", (t) => {
  const live = (...args) => parseArgs(["--lane", "A", "--holder", "h", ...args]);
  const of = (o) => [o.rotateOver, o.rotateAfterHours, o.autoRotate];
  assert.deepEqual([DEFAULT_ROTATE_OVER, DEFAULT_ROTATE_AFTER_HOURS], [120_000, 12]);
  assert.deepEqual(of(live()), [120_000, 12, true]);
  assert.deepEqual(of(live("--rotate-over", "90000", "--rotate-after-hours=1.5", "--no-auto-rotate")), [90_000, 1.5, false]);
  assert.deepEqual(of(live("--rotate-over=0", "--rotate-after-hours", "0")), [0, 0, true]);
  assert.equal(parseArgs(["--lane", "A", "--dry-run"]).autoRotate, false);
  assert.equal(parseArgs(["--lane", "A", "--dry-run", "--auto-rotate"]).autoRotate, false);
  for (const flag of ["--rotate-over", "--rotate-after-hours"]) for (const bad of ["-1", "x", "", "12h", "Infinity"]) assert.throws(() => live(flag, bad), (e) => e instanceof UsageError && e.message.startsWith(flag), `${flag} ${bad}`);

  const names = ["PILL_MERGE_TRAIN_ROTATE_OVER", "PILL_MERGE_TRAIN_ROTATE_AFTER_HOURS", "PILL_MERGE_TRAIN_AUTO_ROTATE"];
  t.after(() => names.forEach((k) => delete process.env[k]));
  const env = (...values) => names.forEach((k, i) => (process.env[k] = values[i]));
  env("50000", "6", "0");
  assert.deepEqual(of(live()), [50_000, 6, false]);
  assert.deepEqual(of(live("--rotate-over", "70000", "--rotate-after-hours", "0", "--auto-rotate")), [70_000, 0, true], "a flag wins over the environment");
  env("", " ", "1");
  assert.deepEqual(of(live()), [120_000, 12, true], "blank is unset");
  env("-5", "12", "1");
  assert.throws(() => live(), (e) => e instanceof UsageError && /PILL_MERGE_TRAIN_ROTATE_OVER/.test(e.message));
  assert.equal(parseArgs(["--roster-guard"]).rosterGuard, true, "the roster guard reads none of them");
});

test("session rotation: under both marks nothing is asked; at either one the session is rotated with a handoff", () => {
  const under = sessionBoard(threadRow(119_999, 11.99));
  assert.deepEqual(check(under), { thread: DRAINER, context_used: 119_999, session_age_hours: 11.99, rotate_recommended: false, already_pending: false, rotated: false, reason: null });
  assert.deepEqual(under.calls, [["readThread", DRAINER]]);
  assert.doesNotMatch(summaryOf(check(under)), /session/);

  const tokens = sessionBoard(threadRow(120_000, 1));
  const s = check(tokens);
  assert.deepEqual([s.rotate_recommended, s.rotated, s.reason], [true, true, "context_used 120000 >= 120000"]);
  const [[, id, asked]] = tokens.rotations();
  assert.equal(id, DRAINER);
  assert.equal(asked.includeRecent, true);
  for (const part of ["lane A", "merged 3", "a".repeat(40), "context_used 120000"]) assert.ok(asked.handoff.includes(part), `${part} in ${asked.handoff}`);
  assert.ok(asked.handoff.length < 2000, "the hub cuts a longer one");

  const age = check(sessionBoard(threadRow(10, 12)));
  assert.deepEqual([age.rotated, age.reason], [true, "session_age_hours 12 >= 12"]);
  const both = check(sessionBoard(threadRow(150_777, 30)));
  assert.equal(both.reason, "context_used 150777 >= 120000, session_age_hours 30 >= 12");

  // 0 turns one mark off and leaves the other.
  assert.equal(check(sessionBoard(threadRow(900_000, 1)), { rotateOver: 0 }).rotate_recommended, false);
  assert.equal(check(sessionBoard(threadRow(10, 99)), { rotateAfterHours: 0 }).rotate_recommended, false);
});

test("session rotation: the row's own session_started_at and rotation_pending count, nested ones too, running_since last", () => {
  // The turn began a minute ago, the session 13 hours ago.
  assert.equal(check(sessionBoard(threadRow(10, 13))).rotated, true);
  const nested = { id: DRAINER, running_since: NOW - 60_000, rotation: { session_started_at: NOW - 13 * HOUR } };
  assert.equal(check(sessionBoard(nested)).rotated, true);
  assert.equal(check(sessionBoard({ id: DRAINER, running_since: NOW - 13 * HOUR })).rotated, true);
  // A fresh session: the record drops `context` as it starts.
  const fresh = check(sessionBoard({ id: DRAINER, session_started_at: NOW }));
  assert.deepEqual([fresh.context_used, fresh.session_age_hours, fresh.rotate_recommended], [null, 0, false]);
  const pending = { requested_at: NOW - 1, by: "agent" };
  for (const row of [threadRow(200_000, 1, { rotation_pending: pending }), { ...threadRow(200_000, 1), rotation: { rotation_pending: pending } }]) {
    const board = sessionBoard(row);
    const s = check(board);
    assert.deepEqual([s.rotate_recommended, s.already_pending, s.rotated, board.rotations().length], [true, true, false, 0]);
    assert.match(summaryOf(s), /rotation already pending \(context_used 200000/);
  }
});

test("session rotation: --no-auto-rotate and a dry run only recommend; no thread, no marks or no readThread is a no-op", () => {
  for (const extra of [{ autoRotate: false }, { dryRun: true }]) {
    const board = sessionBoard(threadRow(150_000, 1));
    const s = check(board, extra);
    assert.deepEqual([s.rotate_recommended, s.rotated, board.rotations().length], [true, false, 0]);
    assert.match(summaryOf(s), new RegExp(`\\n {2}session ${DRAINER}: rotation recommended \\(context_used 150000 >= 120000\\)$`));
  }
  const board = sessionBoard(threadRow(900_000, 99));
  for (const threadId of [null, "", "pill-merge-train@box", "thr_not-one", `x${DRAINER}`]) assert.equal(check(board, { threadId }), null);
  assert.equal(check(board, { rotateOver: 0, rotateAfterHours: 0 }), null);
  assert.deepEqual(board.calls, []);
  assert.equal(check(new MockBoard([])), null);
  assert.equal(check(null), null);

  assert.equal(drainerThread("h", { PILL_THREAD: DRAINER }), DRAINER);
  assert.equal(drainerThread("thr_0THER", { PILL_THREAD: DRAINER }), DRAINER, "the thread running it, before the one it holds for");
  assert.equal(drainerThread(DRAINER, {}), DRAINER);
  assert.equal(drainerThread(DRAINER, { PILL_THREAD: "nope" }), DRAINER);
  assert.equal(drainerThread("pill-merge-train@box", {}), null);
});

test("session rotation: a hub that cannot be read, or refuses, is said and never thrown", () => {
  const lines = [];
  const log = (l) => lines.push(l);
  const boom = (why) => () => {
    throw new Error(why);
  };
  const unread = check(sessionBoard(boom("no hub")), { log });
  assert.deepEqual([unread.error, unread.rotate_recommended, unread.rotated], ["no hub", false, false]);
  const refused = check(sessionBoard(threadRow(150_000, 1), { rotate: () => ({ ok: false, error: "not_allowed:\nno" }) }), { log });
  assert.deepEqual([refused.rotated, refused.error], [false, "not_allowed:\nno"]);
  assert.match(summaryOf(refused), /\n {2}session thr_\w+: rotation recommended \(context_used 150000 >= 120000\); not rotated: not_allowed: no$/);
  assert.equal(check(sessionBoard(threadRow(150_000, 1), { rotate: boom("line lost") }), { log }).error, "line lost");
  assert.equal(lines.length, 3);
  const gone = check(sessionBoard(null));
  assert.deepEqual([gone.rotate_recommended, gone.error], [false, undefined], "no such row: nothing to say");
  assert.match(summaryOf(check(sessionBoard(threadRow(150_000, 1)))), /\n {2}session thr_\w+: rotation asked for, its next turn starts fresh \(context_used 150000 >= 120000\)$/);
});

/** The handoff a due rotation leaves for a batch that ended as `batch`. */
function handoffFor(batch) {
  const board = sessionBoard(threadRow(150_000, 1));
  assert.equal(check(board, { batch }).rotated, true);
  const { handoff } = board.rotations()[0][2];
  assert.ok(handoff.length < 2000, "the hub cuts a longer one");
  return handoff;
}

test("session rotation handoff: says how the batch ended, and why a stopped one did", () => {
  const base = "b".repeat(40);
  assert.match(handoffFor({ status: "merged", base, head: "a".repeat(40), merged: [1] }), /: the last batch merged 1; main head a{40}\. .* Next: go on draining lane A of waves\/merges\.$/);
  const stops = {
    "base-red": ["rust: clippy", /Next: get main green at that check, then go on draining lane A/],
    "infra-error": ["rust: nextest", /Next: find what killed that check \(no branch is blamed\), then go on/],
    "ai-attribution": ["AI attribution", /Next: clear the AI attribution the runner's log names, then go on/],
    "main-busy": ["main moved under the batch 3 times", /Next: go on draining/],
  };
  for (const [status, [step, next]] of Object.entries(stops)) {
    const said = handoffFor({ status, base, merged: [], abort: { status, step, tail: "x".repeat(9000), log: null } });
    assert.ok(said.includes(`the last batch ended ${status} at ${step} (merged 0); main head ${base}.`), said);
    assert.match(said, next);
  }
  assert.ok(handoffFor({ status: "infra-error", base, merged: [], abort: { step: `a\n${"z".repeat(5000)}` } }).includes("at a zzz"), "a long step is cut and on one line");
});

test("session rotation handoff: a batch that read no main head says its status alone", () => {
  for (const batch of [{ status: "idle", merged: [] }, { status: "lock-busy", merged: [], lockHolder: "thr_0THER" }, { status: "ai-attribution", merged: [], abort: { step: "AI attribution" } }]) {
    const said = handoffFor(batch);
    assert.doesNotMatch(said, /main head|not read|null|undefined/);
    assert.ok(said.includes(`ended ${batch.status}`), said);
  }
  assert.match(handoffFor({ status: "idle", merged: [] }), /the last batch ended idle \(merged 0\)\. /);
  assert.match(handoffFor({ status: "lock-busy", merged: [], lockHolder: "thr_0THER" }), /ended lock-busy, lane lock held by thr_0THER \(merged 0\)\. /);
});

test("session rotation handoff: a lock whose release failed is named, a sibling lane's may be held", (t) => {
  const clean = handoffFor({ status: "merged", merged: [1] });
  assert.match(clean, /This run holds no board lock\. A sibling lane's runner on this thread may hold its own\./);

  const fx = fixture(t);
  const ready = (branch, file) => post(101, branch, fx.branch(branch, { [file]: "x\n" }));
  const failing = (root, seqs) => {
    const board = new MockBoard([root]);
    const label = board.label.bind(board);
    board.label = (seq, o) => (seqs.includes(seq) && o.set?.lock === "free" ? { ok: false, error: "hub\nwent away" } : label(seq, o));
    const d = deps(fx, board);
    return { s: runBatch(opts(fx), d), lines: d.lines };
  };
  const one = failing(ready("fix/one", "one.txt"), [LOCKS.A]);
  assert.equal(one.s.status, "merged", one.lines.join("\n"));
  assert.deepEqual(one.s.unreleasedLocks, [{ lock: "lane A lock", seq: LOCKS.A, error: "hub\nwent away" }]);
  assert.ok(one.lines.includes("lane A lock: could not release: hub\nwent away"));
  const said = handoffFor(one.s);
  assert.ok(said.includes(`This run may still hold the lane A lock #${LOCKS.A} (release failed: hub went away).`), said);
  assert.doesNotMatch(said, /holds no board lock/);
  assert.ok(humanSummary(one.s).includes(`\n  lane A lock #${LOCKS.A} may still be held, its release failed: hub went away`));

  const both = failing(ready("fix/two", "two.txt"), [LOCKS.A, LOCKS["main-push"]]);
  assert.deepEqual(both.s.unreleasedLocks.map((l) => l.lock), ["main-push lock", "lane A lock"]);
  assert.match(handoffFor(both.s), /the main-push lock #\d+ \(release failed: hub went away\) and the lane A lock #\d+ /);

  const none = failing(ready("fix/three", "three.txt"), []);
  assert.equal(none.s.status, "merged");
  assert.equal("unreleasedLocks" in none.s, false);
});

test("session rotation handoff: a lock a batch could not release is still named by the next ones, until it is let go or another run has it", (t) => {
  const fx = fixture(t);
  const board = new MockBoard([post(101, "fix/one", fx.branch("fix/one", { "one.txt": "x\n" }))]);
  const label = board.label.bind(board);
  let down = true;
  board.label = (seq, o) => (down && seq === LOCKS.A && o.set?.lock === "free" ? { ok: false, error: "hub went away" } : label(seq, o));
  const unreleased = new Map();
  const d = deps(fx, board, { unreleased });
  const batch = () => runBatch(opts(fx, { runId: "run_same" }), d);
  const left = [{ lock: "lane A lock", seq: LOCKS.A, error: "hub went away" }];

  const first = batch();
  assert.deepEqual([first.status, first.unreleasedLocks], ["merged", left], d.lines.join("\n"));
  const idle = batch();
  assert.deepEqual([idle.status, idle.unreleasedLocks], ["idle", left]);
  assert.match(handoffFor(idle), /ended idle \(merged 0\)\. This run may still hold the lane A lock #\d+ \(release failed: hub went away\)\./);

  // The next batch with work takes its own lock back, and this time lets it go.
  down = false;
  board.msgs.set(102, post(102, "fix/two", fx.branch("fix/two", { "two.txt": "x\n" })));
  const second = batch();
  assert.deepEqual([second.status, "unreleasedLocks" in second, unreleased.size], ["merged", false, 0], d.lines.join("\n"));
  assert.match(handoffFor(batch()), /This run holds no board lock\./);

  // Another run has it: not this run's to name any more.
  unreleased.set(LOCKS.A, left[0]);
  Object.assign(board.msgs.get(LOCKS.A).labels, { lock: "claimed", holder: "thr_0THER", run: "run_other", claimed_at: String(Date.now()) });
  board.msgs.set(103, post(103, "fix/three", fx.branch("fix/three", { "three.txt": "x\n" })));
  const busy = batch();
  assert.deepEqual([busy.status, "unreleasedLocks" in busy, unreleased.size], ["lock-busy", false, 0], d.lines.join("\n"));

  // The same for main-push, whose batch stops there.
  board.label(LOCKS.A, { set: { lock: "free" }, unset: ["holder", "run", "claimed_at"] });
  Object.assign(board.msgs.get(LOCKS["main-push"]).labels, { lock: "claimed", holder: "thr_0THER", run: "run_other", claimed_at: String(Date.now()) });
  unreleased.set(LOCKS["main-push"], { lock: "main-push lock", seq: LOCKS["main-push"], error: "hub went away" });
  assert.throws(() => runBatch(opts(fx, { runId: "run_same", lockRetries: 0 }), d), /main-push lock #\d+ stayed claimed by thr_0THER/);
  assert.equal(unreleased.size, 0);
});

test("session rotation: the hub's refusals of a local key's handoff still say what the runner matches", () => {
  for (const [where, said] of Object.entries({ "DEVICE_ONLY, direct.rs": DEVICE_ONLY, "paired_refused, socket.rs": PAIRED_REFUSED })) {
    assert.match(said || "", /^a device is already paired with this hub\b/, where);
  }
  // The socket swaps the one for the other, and answers with the refusal in words.
  const socket = hubSource("hub/src/socket.rs");
  assert.match(socket, /reason == DEVICE_ONLY => Rejected::not_allowed\(paired_refused\(/);
  assert.match(socket, /"error": rejected\.to_string\(\), "rejected": rejected/);
  assert.match(hubSource("proto/src/event.rs"), /#\[error\("not allowed: \{reason\}"\)\]\s*NotAllowed \{/);
});

test("session rotation: a handoff the hub's local key may not leave is dropped, and the rotation asked for again", () => {
  const { error } = PAIRED_ANSWER;
  const lines = [];
  const board = sessionBoard(threadRow(150_000, 1), { rotate: (o) => (o.handoff ? { ok: false, error } : { ok: true }) });
  const s = check(board, { log: (l) => lines.push(l) });
  assert.deepEqual([s.rotated, s.handoff_refused, s.error], [true, error, undefined]);
  assert.equal(board.rotations().length, 2);
  assert.ok(board.rotations()[0][2].handoff);
  assert.deepEqual(board.rotations()[1], ["rotateThread", DRAINER, { includeRecent: true }]);
  assert.equal(lines.length, 1);
  assert.match(lines[0], /local key may not leave a handoff; rotating without one$/);
  assert.match(summaryOf(s), /: rotation asked for without a handoff \(the hub's local key may not leave one\), its next turn starts fresh \(context_used/);

  // The record's own words, where nothing put them in the socket's.
  const raw = sessionBoard(threadRow(150_000, 1), { rotate: (o) => (o.handoff ? { ok: false, error: `not allowed: ${DEVICE_ONLY}` } : { ok: true }) });
  assert.deepEqual([check(raw).rotated, raw.rotations().length], [true, 2]);

  // Refused again: said once more, and not tried a third time.
  const never = sessionBoard(threadRow(150_000, 1), { rotate: (o) => ({ ok: false, error: o.handoff ? error : "not_allowed: archived" }) });
  const n = check(never);
  assert.deepEqual([n.rotated, n.handoff_refused, n.error, never.rotations().length], [false, error, "not_allowed: archived", 2]);

  // Any other refusal is not the note's: one call, no fallback.
  const other = sessionBoard(threadRow(150_000, 1), { rotate: () => ({ ok: false, error: "not_allowed: no" }) });
  const o = check(other);
  assert.deepEqual([o.rotated, "handoff_refused" in o, other.rotations().length], [false, false, 1]);
});

/** A `pill-hub` with one ready root (or none) and one thread row; every call is logged. `localKey`: it refuses a rotation's note, as the socket does. */
function trainHub(t, { root = null, row, refuse = false, localKey = false }) {
  const dir = mkdtempSync(join(tmpdir(), "pill-merge-train-hub-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const logFile = join(dir, "calls.jsonl");
  const bin = join(dir, "pill-hub");
  writeFileSync(
    bin,
    `#!${process.execPath}
const args = process.argv.slice(2);
require("node:fs").appendFileSync(${JSON.stringify(logFile)}, JSON.stringify(args) + "\\n");
const root = ${JSON.stringify(root)};
const out = (v) => console.log(JSON.stringify(v));
if (args[0] === "board" && args[1] === "read") out({ ok: true, result: { threads: root && (args[2] === String(root.seq) || args.includes("status=ready")) ? [{ root }] : [], more: false } });
else if (args[0] === "read" && args[1] === "record.rows") out({ ok: true, result: { rows: [${JSON.stringify(row)}] } });
else if (args[1] === "thread.rotate" && ${refuse}) out({ ok: false, error: { code: "not_allowed", reason: "no" } });
else if (args[1] === "thread.rotate" && ${localKey} && JSON.parse(args[2]).handoff) {
  out(${JSON.stringify(PAIRED_ANSWER)});
  process.exitCode = 1;
}
else out({ ok: true, result: {} });
`,
  );
  chmodSync(bin, 0o755);
  return { bin, calls: () => readFileSync(logFile, "utf8").trim().split("\n").map((l) => JSON.parse(l)) };
}

test("session rotation, the whole runner: asked once after the last lock is given back, by thread.rotate alone; a refusal leaves the batch merged", (t) => {
  for (const refuse of [false, true]) {
    const fx = fixture(t);
    const commit = fx.branch("fix/one", { "docs/one.md": "one\n" });
    const row = { id: DRAINER, context: { used: 150_777, limit: 1_048_576 }, session_started_at: Date.now() - HOUR };
    const hub = trainHub(t, { root: post(101, "fix/one", commit), row, refuse });
    const env = { ...process.env, PILL_THREAD: DRAINER, PILL_HUB_BIN: hub.bin, HOME: fx.root };
    for (const k of ["PILL_THREAD_TOKEN", "PILL_PROJECT"]) delete env[k];
    const r = spawnSync(process.execPath, [SCRIPT, "--lane", "A", "--once", "--no-verify", "--json"], { cwd: fx.runner, encoding: "utf8", env });
    assert.equal(r.status, 0, r.stderr);
    const s = JSON.parse(r.stdout);
    assert.equal(s.status, "merged", r.stderr);
    assert.equal(fx.originMain(), s.head);
    assert.deepEqual([s.session.thread, s.session.context_used, s.session.rotated, s.session.error], [DRAINER, 150_777, !refuse, refuse ? "not_allowed: no" : undefined]);

    const calls = hub.calls();
    const freed = calls.findLastIndex((a) => a[1] === "label" && a[2] === String(LOCKS.A) && a.includes("lock=free") && a[a.indexOf("lock=free") - 1] === "--set");
    const rotate = calls.findIndex((a) => a[1] === "thread.rotate");
    assert.ok(freed >= 0 && rotate > freed, `rotated at ${rotate}, lane freed at ${freed}`);
    assert.equal(calls.findLastIndex((a) => a[0] === "board"), freed, "no board write after the lane lock");
    assert.deepEqual(calls.filter((a) => /^thread\./.test(a[1] || "")).map((a) => a.slice(0, 2)), [["cmd", "thread.rotate"]], "nothing else is asked of a thread");
    const args = JSON.parse(calls[rotate][2]);
    assert.deepEqual([Object.keys(args).sort(), args.thread, args.include_recent], [["handoff", "include_recent", "thread"], DRAINER, true]);
    assert.ok(args.handoff.includes(s.head) && args.handoff.includes("merged 1"), args.handoff);
    assert.deepEqual(JSON.parse(calls.find((a) => a[1] === "record.rows")[2]), { collection: "threads", id: DRAINER, view: "full" });
  }
});

test("session rotation, the whole runner: an idle batch on the hub's own host says so, and rotates without the refused handoff", (t) => {
  const fx = fixture(t);
  const row = { id: DRAINER, context: { used: 150_777, limit: 1_048_576 }, session_started_at: Date.now() - HOUR };
  const hub = trainHub(t, { row, localKey: true });
  const env = { ...process.env, PILL_THREAD: DRAINER, PILL_HUB_BIN: hub.bin, HOME: fx.root };
  for (const k of ["PILL_THREAD_TOKEN", "PILL_PROJECT"]) delete env[k];
  const r = spawnSync(process.execPath, [SCRIPT, "--lane", "A", "--once", "--no-verify", "--json"], { cwd: fx.runner, encoding: "utf8", env });
  assert.equal(r.status, 0, r.stderr);
  const s = JSON.parse(r.stdout);
  assert.deepEqual([s.status, s.session.rotated, s.session.handoff_refused, s.session.error], ["idle", true, PAIRED_ANSWER.error, undefined], r.stderr);
  const asked = hub.calls().filter((a) => a[1] === "thread.rotate").map((a) => JSON.parse(a[2]));
  assert.match(asked[0].handoff, /the last batch ended idle \(merged 0\)\. This run holds no board lock\./);
  assert.deepEqual(asked.slice(1), [{ thread: DRAINER, include_recent: true }]);
});

test("session rotation over mcp: the thread's own thread_rotate tool, with the same arguments", () => {
  assert.deepEqual(hubCallOf(["cmd", "thread.rotate", '{"thread":"thr_X","include_recent":true}']), { do: "command", name: "thread.rotate", args: { thread: "thr_X", include_recent: true } });
  const sent = [];
  const spawn = (_cmd, _args, { input }) => {
    sent.push(JSON.parse(input));
    return { code: 0, stdout: `${JSON.stringify({ ok: true, text: "{}", isError: false })}\n`, stderr: "" };
  };
  const board = new CliBoard({ env: { PILL_TOOLS_AT: "127.0.0.1:1", PILL_TOOLS_KEY: "k" }, spawn });
  assert.deepEqual(board.rotateThread(DRAINER), { ok: true });
  assert.deepEqual(board.rotateThread(DRAINER, { includeRecent: false, handoff: "go on" }), { ok: true });
  assert.deepEqual(sent.map((c) => [c.tool, c.arguments]), [
    ["thread_rotate", { thread: DRAINER, include_recent: true }],
    ["thread_rotate", { thread: DRAINER, include_recent: false, handoff: "go on" }],
  ]);
});
